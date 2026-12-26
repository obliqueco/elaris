// SPDX-License-Identifier: GPL-3.0-only

//! Desktop defaults for the interface. Rune already follows the desktop colour scheme.

use std::sync::{Mutex, MutexGuard, OnceLock};

use elaris_core::settings::Settings;
use elaris_ui::{DesktopSetting, DesktopSettingWatch, desktop_setting};

/// Hyprland advertises Wayland blur even when its global blur switch is off.
#[derive(Default)]
pub(crate) struct Blur {
    check: Option<(std::path::PathBuf, elaris_ui::Latest<bool>)>,
    pub(crate) disabled: bool,
}

impl Blur {
    pub(crate) fn start(&mut self, waker: elaris_ui::Waker) {
        let (Some(runtime), Some(instance)) = (
            std::env::var_os("XDG_RUNTIME_DIR"),
            std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
        ) else {
            return;
        };
        if std::path::Path::new(&instance).file_name() != Some(instance.as_os_str()) {
            return;
        }
        let socket = std::path::PathBuf::from(runtime)
            .join("hypr")
            .join(instance)
            .join(".socket.sock");
        self.disabled = true;
        self.check = Some((socket, elaris_ui::Latest::new(waker)));
        self.refresh();
    }

    pub(crate) fn refresh(&self) {
        if let Some((socket, check)) = &self.check {
            check.request_opt(socket.clone(), hyprland_blur);
        }
    }

    pub(crate) fn poll(&mut self) -> bool {
        let Some(enabled) = self.check.as_ref().and_then(|(_, check)| check.take()) else {
            return false;
        };
        let disabled = !enabled;
        std::mem::replace(&mut self.disabled, disabled) != disabled
    }
}

fn hyprland_blur(socket: std::path::PathBuf) -> Option<bool> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let timeout = Some(std::time::Duration::from_millis(250));
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    stream
        .write_all(b"j/getoption decoration:blur:enabled")
        .ok()?;
    let mut bytes = Vec::new();
    stream.take(1024).read_to_end(&mut bytes).ok()?;
    let reply: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    reply["bool"]
        .as_bool()
        .or_else(|| reply["int"].as_i64().map(|value| value != 0))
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
