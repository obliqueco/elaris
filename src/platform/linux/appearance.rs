// SPDX-License-Identifier: GPL-3.0-only

//! Desktop defaults for the interface. Rune already follows the desktop colour scheme.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use elaris_core::settings::Settings;
use elaris_ui::{DesktopSetting, DesktopSettingWatch, desktop_setting};
use tokio::sync::watch;

/// What the compositor says about how it draws windows. No Wayland protocol tells a window its
/// corner radius, and Hyprland advertises blur even when its global blur switch is off.
pub(crate) struct Compositor {
    changes: Option<watch::Receiver<WindowLook>>,
    look: WindowLook,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WindowLook {
    pub(crate) backdrop: Backdrop,
    /// How round it cuts a window's corners, in logical points. `None` when it can't be asked.
    pub(crate) corner_radius: Option<f32>,
}

/// A compositor that answers questions about its settings.
#[derive(Clone, Debug, PartialEq)]
enum Ipc {
    Hyprland {
        socket: PathBuf,
        query_rounding: bool,
    },
    Umbriel(PathBuf),
}

/// What the desktop says about blur, beyond the support it advertises.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Backdrop {
    /// Not a desktop we can ask, so its advertised support stands.
    #[default]
    Unasked,
    /// The desktop has not answered, or its last answer made no sense.
    Unknown,
    Off,
    On {
        /// Whether it is known to blend windows in encoded sRGB. Linear blending lets far more of
        /// a bright wallpaper through the same tint.
        srgb: bool,
    },
}

fn hyprland_ipc(
    desktop: &str,
    runtime: Option<&OsStr>,
    instance: Option<&OsStr>,
) -> Result<Ipc, Backdrop> {
    let running = desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("Hyprland"));
    if let (Some(runtime), Some(instance)) = (runtime, instance)
        && Path::new(runtime).is_absolute()
        && Path::new(instance).file_name() == Some(instance)
    {
        return Ok(Ipc::Hyprland {
            socket: Path::new(runtime)
                .join("hypr")
                .join(instance)
                .join(".socket.sock"),
            // A nested desktop can inherit the outer compositor's socket.
            query_rounding: desktop.is_empty() || running,
        });
    }
    if running {
        Err(Backdrop::Unknown)
    } else {
        Err(Backdrop::Unasked)
    }
}

fn umbriel_socket(desktop: &str, socket: Option<&OsStr>) -> Option<PathBuf> {
    let socket = Path::new(socket?);
    // A nested session inherits the outer one's socket.
    let running = desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("umbriel"));
    (running && socket.is_absolute()).then(|| socket.to_owned())
}

impl Default for Compositor {
    fn default() -> Self {
        // The first frame can request a backdrop before the native ready hook runs.
        static WATCH: OnceLock<Result<watch::Receiver<WindowLook>, Backdrop>> = OnceLock::new();
        match WATCH.get_or_init(|| {
            if cfg!(test) || elaris_ui::is_headless() {
                return Err(Backdrop::Unasked);
            }
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            if let Some(socket) =
                umbriel_socket(&desktop, std::env::var_os("UMBRIEL_SOCKET").as_deref())
            {
                return Ok(watch_compositor(Ipc::Umbriel(socket)));
            }
            hyprland_ipc(
                &desktop,
                std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
                std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").as_deref(),
            )
            .map(watch_compositor)
        }) {
            Ok(changes) => Self::subscribe(changes.clone()),
            Err(backdrop) => Self {
                changes: None,
                look: WindowLook {
                    backdrop: *backdrop,
                    corner_radius: None,
                },
            },
        }
    }
}

impl Compositor {
    pub(crate) fn subscribe(mut changes: watch::Receiver<WindowLook>) -> Self {
        let look = *changes.borrow_and_update();
        Self {
            changes: Some(changes),
            look,
        }
    }

    pub(crate) fn poll(&mut self) -> bool {
        let Some(changes) = &mut self.changes else {
            return false;
        };
        let look = match changes.has_changed() {
            Ok(false) => return false,
            Ok(true) => *changes.borrow_and_update(),
            Err(_) => WindowLook {
                backdrop: match self.look.backdrop {
                    Backdrop::Unasked => Backdrop::Unasked,
                    _ => Backdrop::Unknown,
                },
                corner_radius: None,
            },
        };
        std::mem::replace(&mut self.look, look) != look
    }

    /// Whether the window should stay solid without asking the compositor for blur.
    pub(crate) fn blur_disabled(&self) -> bool {
        matches!(self.look.backdrop, Backdrop::Unknown | Backdrop::Off)
    }

    pub(crate) fn srgb(&self) -> bool {
        self.look.backdrop == Backdrop::On { srgb: true }
    }

    pub(crate) fn corner_radius(&self) -> Option<f32> {
        self.look.corner_radius
    }
}

/// Live setting changes need not emit an event. A single worker checks for all windows and wakes
/// them only when the answers change.
fn watch_compositor(ipc: Ipc) -> watch::Receiver<WindowLook> {
    let (sender, changes) = watch::channel(WindowLook {
        backdrop: match ipc {
            Ipc::Hyprland { .. } => Backdrop::Unknown,
            Ipc::Umbriel(_) => Backdrop::Unasked,
        },
        corner_radius: None,
    });
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        while !sender.is_closed() {
            let look = ipc.look(|socket, request| ask(&runtime, socket, request));
            if sender.send_if_modified(|old| std::mem::replace(old, look) != look) {
                crate::engine::wake_all_windows();
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    changes
}

impl Ipc {
    fn look(&self, ask: impl Fn(&Path, &str) -> Option<serde_json::Value>) -> WindowLook {
        match self {
            Self::Hyprland {
                socket,
                query_rounding,
            } => WindowLook {
                backdrop: hyprland_backdrop(|request| ask(socket, request)),
                corner_radius: if *query_rounding {
                    ask(socket, "j/getoption decoration:rounding")
                        .and_then(|option| corner_radius(&option["int"]))
                } else {
                    None
                },
            },
            Self::Umbriel(socket) => WindowLook {
                backdrop: Backdrop::Unasked,
                corner_radius: ask(
                    socket,
                    "{\"cmd\":\"config-get\",\"args\":[\"appearance.corner_radius\"]}\n",
                )
                .and_then(|answer| corner_radius(&answer["ok"]["value"])),
            },
        }
    }
}

fn corner_radius(value: &serde_json::Value) -> Option<f32> {
    let radius = value.as_f64()? as f32;
    (0.0..=1000.0).contains(&radius).then_some(radius)
}

fn hyprland_backdrop(ask: impl Fn(&str) -> Option<serde_json::Value>) -> Backdrop {
    match ask("j/getoption decoration:blur:enabled").and_then(|option| enabled(&option)) {
        None => Backdrop::Unknown,
        Some(false) => Backdrop::Off,
        Some(true) => Backdrop::On {
            srgb: ask("j/getoption render:fp16_sdr_tf")
                .is_some_and(|option| enabled(&option) == Some(false))
                && ask("j/monitors").is_some_and(|monitors| all_sdr(&monitors)),
        },
    }
}

fn enabled(option: &serde_json::Value) -> Option<bool> {
    option["bool"]
        .as_bool()
        .or_else(|| option["int"].as_i64().map(|value| value != 0))
}

/// Hyprland always blends in linear light on HDR monitors, and on others only when
/// `render:fp16_sdr_tf` asks for it.
fn all_sdr(monitors: &serde_json::Value) -> bool {
    const SDR: [&str; 6] = ["srgb", "wide", "edid", "dcip3", "dp3", "adobe"];
    monitors.as_array().is_some_and(|monitors| {
        !monitors.is_empty()
            && monitors.iter().all(|monitor| {
                monitor["colorManagementPreset"]
                    .as_str()
                    .is_some_and(|preset| SDR.contains(&preset))
            })
    })
}

fn ask(
    runtime: &tokio::runtime::Runtime,
    socket: &Path,
    request: &str,
) -> Option<serde_json::Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_millis(250), async {
            let mut stream = tokio::net::UnixStream::connect(socket).await.ok()?;
            stream.write_all(request.as_bytes()).await.ok()?;
            let mut bytes = Vec::new();
            stream.take(1 << 20).read_to_end(&mut bytes).await.ok()?;
            serde_json::from_slice(&bytes).ok()
        })
        .await
        .ok()?
    })
}

struct Appearance {
    font: Option<String>,
    accent: Option<[u8; 3]>,
}

fn desktop() -> MutexGuard<'static, Appearance> {
    static DESKTOP: Mutex<Appearance> = Mutex::new(Appearance {
        font: None,
        accent: None,
    });
    DESKTOP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn start() {
    static WATCHES: OnceLock<[DesktopSettingWatch; 2]> = OnceLock::new();
    WATCHES.get_or_init(|| {
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|s| s.split(':').any(|name| name.eq_ignore_ascii_case("KDE")));
        let (namespace, key) = if kde {
            ("org.kde.kdeglobals.General", "font")
        } else {
            ("org.gnome.desktop.interface", "font-name")
        };
        [
            desktop_setting(namespace, key, move |value| {
                if let Some(font) = value.as_str().and_then(|s| font_family(s, kde)) {
                    desktop().font = Some(font);
                    crate::engine::wake_all_windows();
                }
            }),
            desktop_setting("org.freedesktop.appearance", "accent-color", |value| {
                desktop().accent = accent(value);
                crate::engine::wake_all_windows();
            }),
        ]
    });
}

pub(crate) fn sync(settings: &mut Settings) -> bool {
    if !settings.follow_desktop_accent && !settings.follow_desktop_font {
        return false;
    }
    desktop().apply(settings)
}

impl Appearance {
    fn apply(&self, settings: &mut Settings) -> bool {
        let mut changed = false;
        if settings.follow_desktop_font
            && let Some(font) = &self.font
            && settings.font != *font
        {
            settings.font.clone_from(font);
            changed = true;
        }
        if settings.follow_desktop_accent && settings.desktop_accent != self.accent {
            settings.desktop_accent = self.accent;
            changed = true;
        }
        changed
    }
}

fn accent(value: DesktopSetting) -> Option<[u8; 3]> {
    let DesktopSetting::DoubleTriple(rgb) = value else {
        return None;
    };
    if !rgb.iter().all(|v| (0.0..=1.0).contains(v)) {
        return None;
    }
    let [r, g, b] = rgb.map(|v| (v * 255.0).round() as u8);
    Some([r, g, b])
}

fn font_family(description: &str, kde: bool) -> Option<String> {
    if description.len() > 1024 || description.chars().any(char::is_control) {
        return None;
    }
    if kde {
        let (family, _) = description.split_once(',')?;
        let family = family.trim();
        return (!family.is_empty()).then(|| family.to_owned());
    }
    let mut words: Vec<_> = description.split_whitespace().collect();
    while words.last()?.starts_with(['@', '#']) {
        words.pop();
    }
    let size = words.pop()?.parse::<f64>().ok()?;
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    while words.len() > 1 && pango_style(words.last()?) {
        words.pop();
    }
    let families = words
        .join(" ")
        .split(',')
        .map(str::trim)
        .filter(|family| !family.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    (!families.is_empty()).then_some(families)
}

fn pango_style(word: &str) -> bool {
    matches!(
        word.replace('-', "").to_ascii_lowercase().as_str(),
        "thin"
            | "ultralight"
            | "extralight"
            | "light"
            | "semilight"
            | "demilight"
            | "book"
            | "regular"
            | "normal"
            | "medium"
            | "semibold"
            | "demibold"
            | "bold"
            | "ultrabold"
            | "extrabold"
            | "heavy"
            | "black"
            | "ultraheavy"
            | "ultrablack"
            | "extrablack"
            | "ultracondensed"
            | "extracondensed"
            | "condensed"
            | "semicondensed"
            | "semiexpanded"
            | "expanded"
            | "extraexpanded"
            | "ultraexpanded"
            | "italic"
            | "oblique"
            | "roman"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::appearance::Accent;
    use elaris_core::appearance::AccentColor;
    use elaris_core::config;

    #[test]
    fn hyprland_needs_a_valid_socket_even_when_wayland_advertises_blur() {
        let runtime = Some(OsStr::new("/run/user/1000"));
        let instance = Some(OsStr::new("instance"));
        for (dir, name) in [
            (None, instance),
            (Some(OsStr::new("")), instance),
            (Some(OsStr::new("relative")), instance),
            (runtime, None),
            (runtime, Some(OsStr::new(""))),
            (runtime, Some(OsStr::new(".."))),
            (runtime, Some(OsStr::new("other/instance"))),
        ] {
            assert_eq!(
                hyprland_ipc("wlroots:hYpRlAnD:other", dir, name),
                Err(Backdrop::Unknown)
            );
            assert_eq!(hyprland_ipc("KDE", dir, name), Err(Backdrop::Unasked));
        }
    }

    #[test]
    fn an_inherited_hyprland_socket_still_answers_blur_but_not_rounding() {
        use serde_json::json;
        let runtime = Some(OsStr::new("/run/user/1000"));
        let instance = Some(OsStr::new("instance"));
        for (desktop, expected) in [
            ("KDE", None),
            ("", Some(12.0)),
            ("wlroots:hYpRlAnD", Some(12.0)),
        ] {
            let ipc = hyprland_ipc(desktop, runtime, instance).unwrap();
            let look = ipc.look(|socket, request| {
                assert_eq!(
                    socket,
                    Path::new("/run/user/1000/hypr/instance/.socket.sock")
                );
                match request {
                    "j/getoption decoration:blur:enabled" => Some(json!({ "bool": false })),
                    "j/getoption decoration:rounding" if expected.is_some() => {
                        Some(json!({ "int": 12 }))
                    }
                    _ => panic!("unexpected request for {desktop}: {request}"),
                }
            });
            assert_eq!(look.backdrop, Backdrop::Off);
            assert_eq!(look.corner_radius, expected);
        }
    }

    #[test]
    fn hyprland_blur_is_trusted_only_as_far_as_it_answers() {
        use serde_json::{Value, json};
        let monitors = |presets: &[&str]| -> Value {
            presets
                .iter()
                .map(|preset| json!({ "colorManagementPreset": preset }))
                .collect()
        };
        let on = |transfer: Value, monitors: Value| {
            hyprland_backdrop(|request| match request {
                "j/getoption decoration:blur:enabled" => Some(json!({ "bool": true })),
                "j/getoption render:fp16_sdr_tf" => Some(transfer.clone()),
                _ => Some(monitors.clone()),
            })
        };
        let encoded = json!({ "int": 0 });
        assert_eq!(
            on(encoded.clone(), monitors(&["srgb", "wide"])),
            Backdrop::On { srgb: true }
        );
        for (transfer, monitors) in [
            (encoded.clone(), monitors(&["srgb", "hdr"])),
            (encoded.clone(), monitors(&["hdredid"])),
            (encoded.clone(), monitors(&["future"])),
            (encoded.clone(), json!([])),
            (encoded, json!([{}])),
            (json!({ "int": 1 }), monitors(&["srgb"])),
            (json!({}), monitors(&["srgb"])),
        ] {
            assert_eq!(on(transfer, monitors), Backdrop::On { srgb: false });
        }

        let asked = std::cell::Cell::new(0);
        let off = hyprland_backdrop(|_| {
            asked.set(asked.get() + 1);
            Some(json!({ "int": 0 }))
        });
        assert_eq!((off, asked.get()), (Backdrop::Off, 1));
        assert_eq!(hyprland_backdrop(|_| None), Backdrop::Unknown);
    }

    #[test]
    fn window_corners_come_from_the_compositor_that_draws_them() {
        use serde_json::{Value, json};
        let radius = |ipc: Ipc, answer: Value| {
            ipc.look(|socket, request| {
                assert_eq!(socket, Path::new("/run/socket"));
                (request.contains("rounding") || request.contains("corner_radius"))
                    .then(|| answer.clone())
            })
            .corner_radius
        };
        let hyprland = || Ipc::Hyprland {
            socket: "/run/socket".into(),
            query_rounding: true,
        };
        let umbriel = || Ipc::Umbriel("/run/socket".into());
        let reply = |value: Value| json!({ "ok": { "override": false, "value": value } });
        assert_eq!(radius(hyprland(), json!({ "int": 12 })), Some(12.0));
        assert_eq!(radius(hyprland(), json!({ "int": 0 })), Some(0.0));
        assert_eq!(radius(umbriel(), reply(json!(20))), Some(20.0));
        for unusable in [json!(-1), json!("20"), json!(1e9), json!(null)] {
            assert_eq!(radius(hyprland(), json!({ "int": unusable })), None);
            assert_eq!(radius(umbriel(), reply(unusable)), None);
        }
        let error = json!({ "err": "unknown config key: appearance.corner_radius" });
        assert_eq!(radius(umbriel(), error), None);
        // Its advertised blur support stands.
        assert_eq!(umbriel().look(|_, _| None), WindowLook::default());
    }

    #[test]
    fn umbriel_is_asked_only_in_its_own_session() {
        let socket = Some(OsStr::new("/run/user/1000/umbriel.sock"));
        assert_eq!(
            umbriel_socket("wlroots:Umbriel", socket).as_deref(),
            socket.map(Path::new)
        );
        assert_eq!(umbriel_socket("Hyprland", socket), None);
        assert_eq!(umbriel_socket("umbriel", None), None);
        assert_eq!(
            umbriel_socket("umbriel", Some(OsStr::new("umbriel.sock"))),
            None
        );
    }

    #[test]
    fn one_watcher_updates_multiple_windows_when_the_socket_disappears() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::UnixListener;

        let test = async {
            let directory = tempfile::tempdir().unwrap();
            let socket = directory.path().join("hypr.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            let mut changes = watch_compositor(Ipc::Hyprland {
                socket,
                query_rounding: true,
            });
            let mut windows = [
                Compositor::subscribe(changes.clone()),
                Compositor::subscribe(changes.clone()),
            ];
            let (mut stream, _) = listener.accept().await.unwrap();
            drop(listener);
            const REQUEST: &[u8] = b"j/getoption decoration:blur:enabled";
            let mut request = [0; REQUEST.len()];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(&request, REQUEST);
            stream.write_all(br#"{"bool":true}"#).await.unwrap();
            drop(stream);
            for expected in [Backdrop::On { srgb: false }, Backdrop::Unknown] {
                changes.changed().await.unwrap();
                for window in &mut windows {
                    assert!(window.poll());
                    assert_eq!(window.look.backdrop, expected);
                    assert!(!window.poll());
                }
            }
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(5), test)
                    .await
                    .unwrap()
            });
    }

    #[test]
    fn reads_family_lists_without_pango_styles_or_qfont_metadata() {
        for (description, family) in [
            ("Adwaita Sans 11", "Adwaita Sans"),
            (
                "Noto Sans, Cantarell Semi-Bold Italic 10.5 @wght=650 #kern",
                "Noto Sans, Cantarell",
            ),
            ("Arial Black, 12", "Arial Black"),
        ] {
            assert_eq!(font_family(description, false).as_deref(), Some(family));
        }
        assert_eq!(
            font_family("Noto Sans,10,-1,5,50,0,0,0,0,0", true).as_deref(),
            Some("Noto Sans")
        );
        for invalid in ["", "12", "Sans", "Sans 0", "Sans NaN", "Sans\nSerif 11"] {
            assert_eq!(font_family(invalid, false), None);
        }
    }

    #[test]
    fn an_unset_or_invalid_accent_is_not_clamped_to_a_colour() {
        assert_eq!(
            accent(DesktopSetting::DoubleTriple([0., 0.5, 1.])),
            Some([0, 128, 255])
        );
        for invalid in [-1., 1.1, f64::NAN] {
            assert_eq!(
                accent(DesktopSetting::DoubleTriple([1., invalid, 0.])),
                None
            );
        }
    }

    #[test]
    fn desktop_defaults_follow_changes_but_never_replace_explicit_choices() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let mut settings = config::load_or_create(&path).unwrap().settings;
        let rgb = [20, 120, 200];
        let mut desktop = Appearance {
            font: Some("Cantarell".into()),
            accent: Some(rgb),
        };
        assert!(desktop.apply(&mut settings));
        assert!(!desktop.apply(&mut settings));
        assert_eq!(settings.font, "Cantarell");
        assert_eq!(settings.accent(), Accent::Desktop(rgb));

        assert!(settings.set_font("Cantarell"));
        desktop.font = Some("Adwaita Sans".into());
        desktop.accent = None;
        assert!(desktop.apply(&mut settings));
        assert_eq!(settings.font, "Cantarell");
        assert_eq!(settings.accent(), Accent::Named(AccentColor::Blue));
        assert!(settings.set_accent_color(AccentColor::Blue));
        desktop.accent = Some(rgb);
        assert!(!desktop.apply(&mut settings));

        let mut explicit = config::parse("[appearance]\nfont = 'Inter'\naccent = 'blue'")
            .unwrap()
            .settings;
        assert!(!desktop.apply(&mut explicit));
        assert_eq!(explicit.font, "Inter");
        assert_eq!(explicit.accent(), Accent::Named(AccentColor::Blue));
    }
}
