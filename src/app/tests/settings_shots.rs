// SPDX-License-Identifier: GPL-3.0-only

//! Draws browser surfaces and reusable components to PNG for visual review.
//!
//! Ignored by default, since it needs a GPU and writes files:
//!
//! ```sh
//! ELARIS_SETTINGS_SHOTS=/some/dir cargo test --locked settings_screenshots -- --ignored
//! ```
//!
//! `./elaris shots` wraps this, adds `--only` and `--baseline`, and compares with a tolerance (see `shot_diff`).
//! Set `ELARIS_SETTINGS_FONT` to capture the interface in an installed font family.

use super::*;
use elaris_ui::render::{Gpu, Offscreen, Renderer, write_png};

/// Device scale of the captures when `ELARIS_SETTINGS_SCALE` is unset.
const DEFAULT_SCALE: f32 = 2.0;
const SIZES: [(&str, (f32, f32)); 3] = [
    ("wide", (1280.0, 860.0)),
    ("narrow", (640.0, 860.0)),
    (
        "min",
        (crate::ui::WINDOW_MIN_SIZE.0, crate::ui::WINDOW_MIN_SIZE.1),
    ),
];

const WIDE_FONT: &[u8] = include_bytes!("../../../crates/elaris-ui/assets/IBMPlexMono-Regular.ttf");

/// Fractional values such as 1.25 or 1.5 exercise text measurement and pixel snapping.
fn capture_scale() -> f32 {
    std::env::var("ELARIS_SETTINGS_SCALE")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|scale: &f32| *scale >= 1.0)
        .unwrap_or(DEFAULT_SCALE)
}

#[test]
fn modal_actions_follow_the_panel_corners_and_stay_clear_of_content() {
    for (fixture_key, panel, cancel, submit, last) in [
        (
            "reset-settings",
            "reset-settings-dialog",
            "reset-settings-cancel",
            "reset-settings-confirm",
            "dialog-message",
        ),
        (
            "spaces-new",
            "space-creator",
            "space-cancel",
            "space-save",
            "space-profile-options",
        ),
        (
            "spaces-new-shared",
            "space-creator",
            "space-cancel",
            "space-save",
            "space-profile-options",
        ),
        (
            "spaces-delete-named",
            "space-editor",
            "space-cancel",
            "space-delete-confirm",
            "space-delete-message",
        ),
        (
            "spaces-edit",
            "space-editor",
            "space-delete",
            "space-save",
            "space-profile-options",
        ),
    ] {
        for (_, size) in SIZES {
            let mut ui = elaris_ui::Runtime::new(
                fixture(fixture_key),
                crate::ui::view,
                size,
                elaris_ui::Env::new(true, 2.0),
            );
            ui.frame(1.0);
            if fixture_key == "spaces-edit" {
                ui.update(|_, tx| tx.scroll_into_view(last));
                for _ in 0..60 {
                    ui.frame(0.016);
                }
            }
            let elements = ui.elements();
            let find = |key: &str| {
                elements
                    .iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("{fixture_key} missing {key} at {size:?}"))
            };
            let surface = find(panel);
            let [left, top, width, height] = surface.rect;
            let [x, y, w, h] = find(cancel).rect;
            let [sx, sy, sw, sh] = find(submit).rect;
            let inset = x - left;
            let close = |a: f32, b: f32| {
                assert!(
                    (a - b).abs() <= 0.5,
                    "{fixture_key} at {size:?}: {a} != {b}"
                )
            };
            close(w, sw);
            close(y, sy);
            close(h, sh);
            close(sx - x - w, elaris_ui::tok::space::S2);
            close(inset, left + width - sx - sw);
            close(inset, top + height - y - h);
            close(surface.radius, inset + h / 2.0);
            assert!(surface.border_color.is_some());
            let content = find(last);
            if fixture_key.starts_with("spaces-new") {
                let [left, top, width, _] = content.rect;
                let [x, y, w, _] = find("control").rect;
                close(left + width - x - w, y - top);
            }
            assert!(
                content.rect[1] + content.rect[3] <= y - inset + 0.5,
                "{fixture_key} at {size:?}"
            );
        }
    }
}

#[test]
fn ui_copy_uses_sentence_case_and_specific_crash_message() {
    let texts = |state: AppState| -> Vec<String> {
        let mut ui = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(true, 1.0),
        );
        ui.frame(1.0);
        ui.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    };

    let blocked = texts(fixture("page-blocked"));
    assert!(blocked.iter().any(|t| t == "This page was blocked"));

    let crashed = texts(fixture("page-crashed"));
    assert!(crashed.iter().any(|t| t == "This page crashed"));
    assert!(crashed.iter().any(|t| {
        t == "The page process for example.com stopped unexpectedly. Reloading usually brings it back."
    }));
    assert!(!crashed.iter().any(|t| t.contains("Something went wrong")));
    #[cfg(not(feature = "ladybird-bridge"))]
    assert!(crashed.iter().any(|t| t == "UI-only mode"));

    let edit = texts(fixture("library-edit"));
    assert!(edit.iter().any(|t| t == "Edit bookmark"));

    let mut picker_state = AppState::new(Some("https://example.com/"));
    let first = picker_state.browser.active_tab().unwrap().id();
    let second = picker_state
        .browser
        .open_tab("https://pinned.example/")
        .unwrap();
    picker_state
        .browser
        .move_tab_to(second, TabSection::Pinned, 0)
        .unwrap();
    picker_state.browser.activate_tab(first);
    picker_state.begin_split_picker(first, 1);
    let picker = texts(picker_state);
    assert!(picker.iter().any(|t| t == "Pinned tabs"));
}

#[test]
#[ignore = "writes screenshots to $ELARIS_SETTINGS_SHOTS"]
fn settings_screenshots() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("ELARIS_SETTINGS_SHOTS").expect("set ELARIS_SETTINGS_SHOTS to a folder"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let baseline = std::env::var_os("ELARIS_SHOTS_BASELINE").map(std::path::PathBuf::from);
    if let Some(path) = &baseline {
        assert_ne!(
            path.canonicalize().unwrap(),
            dir.canonicalize().unwrap(),
            "write captures outside the reference directory"
        );
    }
    let mut changes = Vec::new();
    let mut captured = 0;
    let scale = capture_scale();
    let font = std::env::var("ELARIS_SETTINGS_FONT").ok();
    if let Some(family) = font.as_deref() {
        // Resolve the requested slot before apply_interface_font appends the default.
        let default = elaris_core::settings::DEFAULT_FONT;
        elaris_ui::text::add_font(WIDE_FONT);
        let _scope = elaris_ui::text::with_fonts(&[], (family, default));
        let fonts = elaris_ui::text::TextSystem::new(&[], (family, default));
        if fonts.resolved_family(elaris_ui::Family::Sans).is_none() {
            eprintln!(
                "warning: could not resolve --font {family:?}, screenshots may use {default}"
            );
        }
    }
    let gpu = Gpu::headless();
    for dark in [false, true] {
        for (key, size_name, size) in cases() {
            let Some((mut runtime, size)) =
                stage(key, size_name, size, dark, scale, font.as_deref())
            else {
                continue;
            };
            let (width, height) = (
                (size.0 * scale).ceil() as u32,
                (size.1 * scale).ceil() as u32,
            );
            let mut renderer = Renderer::new(&gpu.device, elaris_ui::render::OFFSCREEN_FORMAT);
            let target = Offscreen::new(&gpu.device, width, height);
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut runtime);
            let theme = if dark { "dark" } else { "light" };
            let name = format!(
                "{}-{size_name}-{theme}.png",
                key.trim_start_matches("settings-")
            );
            let output = dir.join(&name);
            write_png(&output, width, height, &target.read(&gpu.device)).unwrap();
            if runtime.state.is_mini() {
                crate::app::unregister_window(runtime.state.window_id);
            }
            captured += 1;
            if let Some(path) = &baseline {
                match shot_diff::compare(&path.join(&name), &output, shot_diff::tolerance()) {
                    Ok(None) => {}
                    Ok(Some(difference)) => changes.push(format!(
                        "{name} ({} of {} pixels, up to {} levels; see {})",
                        difference.changed,
                        difference.total,
                        difference.largest,
                        output.with_extension("diff.png").display()
                    )),
                    Err(error) => panic!("cannot compare {name}: {error}"),
                }
            }
        }
    }
    assert!(captured > 0, "no matching surfaces");
    assert!(changes.is_empty(), "changed screenshots: {changes:?}");
}

fn cases() -> impl Iterator<Item = (&'static str, &'static str, (f32, f32))> {
    let only = std::env::var("ELARIS_SETTINGS_ONLY").ok();
    let cases = SIZES.into_iter().flat_map(move |(size_name, size)| {
        crate::ui::internal::settings_categories()
            .chain([
                "search-results",
                "empty-results",
                "sites-unmatched",
                "keyboard-unmatched",
                "gallery",
                "gallery-hover",
                "gallery-focus",
                "onboarding-import",
                "onboarding-import-selected",
                "onboarding-result",
                "onboarding-result-repeat",
                "onboarding-result-partial",
                "onboarding-result-denied",
                "onboarding-result-ardia",
                "import-result",
                "import-result-partial",
                "onboarding-look",
                "onboarding-look-horizontal",
                "onboarding-preferences",
                "onboarding-default",
                "onboarding-swipe-left",
                "onboarding-swipe-right",
                "gallery-pages",
                "cheatsheet",
                "tabs",
                "tab-switcher",
                "tab-switcher-search",
                "horizontal-tabs",
                "horizontal-spaces",
                "horizontal-browser-menu",
                "sidebar-browser-menu",
                "sidebar-bookmarks-on",
                "sidebar-bookmarks-collapsed",
                "horizontal-bookmarks",
                "horizontal-bookmarks-menu",
                "horizontal-site-hover",
                "site-shields-summary",
                "site-shields",
                "site-shields-off",
                "horizontal-start",
                "horizontal-empty",
                "horizontal-squeezed",
                "horizontal-compact",
                "horizontal-search",
                "horizontal-focused",
                "horizontal-connected",
                "settings-tab-style",
                "tooltip-toolbar",
                "tooltip-toolbar-space",
                "tooltip-settings",
                "tooltip-settings-space",
                "settings-preview-pinned",
                "settings-preview-empty",
                "settings-preview-compact",
                "settings-preview-sidebar",
                "settings-preview-split",
                "settings-preview-page",
                "settings-preview-layout",
                "horizontal-extensions",
                "horizontal-extensions-hover",
                "horizontal-overflow",
                "address-idle",
                "sidebar-address-idle",
                "sidebar-collapsed",
                "address-loading",
                "sidebar-player",
                "sidebar-player-live",
                "sidebar-player-stack",
                "sidebar-player-stack-hover",
                "sidebar-player-title-hover",
                "settings-space-theme",
                "tab-awake-audio",
                "tab-awake-edits",
                "tab-awake-prompt",
                "tab-awake-title",
                "tab-awake-camera",
                "tab-awake-many",
                "confirm",
                "reset-settings",
                "clear-data",
                "quit",
                "peek",
                "devtools",
                "extension-popup",
                "extension-opening",
                "extension-install",
                "http-authentication",
                "form-suggestions",
                "extension-sidebar",
                "library",
                "library-edit",
                "library-selection",
                "visits",
                "tab-archive",
                "tab-routing",
                "tab-routing-editor",
                "transfers",
                "private",
                "new-tab-default",
                "new-tab-review",
                "mini-private",
                "commands",
                "omnibox-links",
                "commands-inline",
                "split",
                "folders",
                "folders-nested",
                "folders-unloaded",
                "sleeping-tabs",
                "sleeping-tabs-hover",
                "sleeping-favourite-hover",
                "horizontal-sleeping-hover",
                "folders-panel",
                "folders-search",
                "split-menu",
                "context-menu-tab",
                "context-menu-other-tab",
                "context-menu-split",
                "context-menu-folder",
                "context-menu-sidebar",
                "split-drag",
                "split-picker",
                "split-undo",
                "folders-split",
                "tab-name-card",
                "folders-style",
                "page-downloads-empty",
                "page-downloads",
                "library-empty",
                "library-empty-private",
                "library-empty-folder",
                "library-loading",
                "library-unmatched",
                "visits-empty",
                "visits-private",
                "page-downloads-filtered",
                "page-about",
                "page-gallery",
                "page-processes",
                "page-extensions",
                "page-extensions-list",
                "page-extensions-works-in",
                "page-extensions-filter",
                "page-extensions-removal",
                "page-extensions-empty",
                "page-extensions-discover",
                "page-extensions-unmatched",
                "page-extensions-installed",
                "page-extensions-warning",
                "page-extensions-install",
                "page-privacy",
                "page-unknown",
                "page-blocked",
                "page-crashed",
                "profiles",
                "profiles-start-in",
                "profiles-actions",
                "profiles-error",
                "profiles-edit",
                "profiles-new",
                "profiles-delete",
                "containers-tabs",
                "containers-marked",
                "containers-grain",
                "containers-horizontal",
                "containers-editor",
                "containers-space",
                "containers-new-space",
                "containers-new-empty",
                "containers-new-separate",
                "containers-new-everything",
                "containers-reload",
                "containers-tab-menu",
                "containers-link-menu",
                "containers-new-tab-menu",
                "containers-sidebar-menu",
                "containers-settings",
                "spaces",
                "spaces-new",
                "spaces-new-shared",
                "spaces-new-icons",
                "spaces-edit",
                "spaces-delete",
                "spaces-delete-shared",
                "spaces-delete-original",
                "spaces-delete-named",
                "spaces-delete-used",
                "spaces-delete-favourites",
                "spaces-delete-favourites-few",
                "spaces-delete-favourites-all",
                "spaces-swipe",
                "spaces-pull",
                "spaces-pull-part",
            ])
            .map(move |key| (key, size_name, size))
    });
    cases.filter(move |(key, ..)| only.as_deref().is_none_or(|only| key.contains(only)))
}

/// Shows `key` at `size`, settled and in the state its name describes, in the interface font
/// `font` names. `None` where the surface has no such size.
fn stage(
    key: &'static str,
    size_name: &str,
    size: (f32, f32),
    dark: bool,
    scale: f32,
    font: Option<&str>,
) -> Option<(elaris_ui::Runtime<AppState>, (f32, f32))> {
    let size = match (key, size_name) {
        (key, "wide") if key.starts_with("site-shields") => (340.0, 480.0),
        (key, _) if key.starts_with("site-shields") => return None,
        (key, "narrow") if key.starts_with("onboarding-") => crate::ui::theme::SETUP_SIZE,
        ("mini-private", "min") => crate::ui::theme::MINI_WINDOW_MIN_SIZE,
        ("mini-private", "narrow") => crate::ui::theme::MINI_WINDOW_SIZE,
        _ => size,
    };
    let state = if key.starts_with("onboarding-") {
        use crate::app::onboarding::{Step, tests::setup_at, tests::setup_landed};
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        let mut setup = setup_at(match key {
            "onboarding-look" | "onboarding-look-horizontal" => Step::Look,
            "onboarding-preferences" => Step::Preferences,
            "onboarding-default" | "onboarding-swipe-left" | "onboarding-swipe-right" => {
                Step::DefaultBrowser
            }
            _ => Step::Bookmarks,
        });
        if key == "onboarding-look-horizontal" {
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
        }
        if key.ends_with("-selected") {
            setup.selected = Some(setup.sources[1].source);
        }
        if key.starts_with("onboarding-result") {
            setup = setup_landed(state.bookmark_import.show_result(key));
        }
        if key.starts_with("onboarding-swipe-") {
            use elaris_core::settings::SidebarSide;
            setup.finishing = true;
            setup.progress = 0.52;
            state.settings.sidebar_side = if key.ends_with("-right") {
                SidebarSide::Right
            } else {
                SidebarSide::Left
            };
        }
        if setup.step == Step::Bookmarks {
            for logo in setup.sources.iter() {
                logo.load_blocking(logo.source.app().as_deref());
            }
        }
        state.setup = Some(setup);
        state
    } else {
        fixture(key)
    };
    let mut runtime = elaris_ui::Runtime::new(
        state,
        if key.starts_with("gallery") {
            crate::ui::gallery::view
        } else if key.starts_with("site-shields") {
            site_panel
        } else {
            crate::ui::view
        },
        size,
        elaris_ui::Env::new(dark, scale),
    );
    if let Some(font) = font {
        runtime.add_font(WIDE_FONT);
        runtime.update(|state, tx| {
            state.settings.font = font.into();
            state.sync_font(tx);
        });
    }
    if key.starts_with("onboarding-") {
        runtime.add_font(include_bytes!("../../../assets/fonts/allo/AlloVariable.ttf").as_slice());
    }
    if matches!(
        key,
        "horizontal-search" | "horizontal-focused" | "horizontal-start"
    ) {
        runtime.update(|_, tx| tx.focus("omnibox-input", false));
    }
    if key.starts_with("containers-") && size_name == "min" {
        runtime.set_system_reduced_motion(true);
    }
    if key.starts_with("horizontal-") {
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            crate::ui::reveal_active_tab(state, tx);
        });
    }
    let preview = match key {
        "containers-settings" => Some("container-1-5-make-space"),
        "page-extensions-works-in" => Some("extension-works-in-bitwarden@example.com"),
        "settings-preview-empty" => Some("setting-show-tab-strip-when-empty"),
        "settings-preview-pinned" => Some("setting-horizontal-pinned-tabs"),
        "settings-preview-sidebar" => Some("setting-hidden-sidebar"),
        "settings-preview-split" => Some("setting-split-all-titles"),
        "settings-preview-page" => Some("setting-page-style"),
        "settings-space-theme" => Some("setting-grain"),
        _ => None,
    };
    if let Some(target) = preview {
        runtime.frame(0.0);
        runtime.update(|_, tx| {
            tx.scroll_into_view(target);
            match key {
                "settings-preview-empty" => {
                    tx.focus("page-switch-0-show-tab-strip-when-empty", true)
                }
                "settings-preview-sidebar" => tx.focus("page-switch-0-hidden-sidebar", true),
                "settings-preview-split" => tx.focus("page-switch-0-split-all-titles", true),
                _ => {}
            }
        });
    }
    if key == "settings-tab-style" && size_name == "min" {
        runtime.frame(0.0);
        runtime.update(|_, tx| tx.scroll_into_view("setting-horizontal-connected-tabs"));
    }
    if key.starts_with("tab-routing") {
        runtime.frame(0.0);
        runtime.update(|_, tx| {
            tx.scroll_into_view(if key == "tab-routing-editor" {
                "route-save"
            } else {
                "route-github.com"
            })
        });
    }
    if key.starts_with("profiles") {
        runtime.frame(0.0);
        let target = match key {
            "profiles-start-in" if size_name != "min" => "setting-share-settings",
            "profiles" | "profiles-start-in" => "setting-start-in",
            "profiles-delete" => "container-delete-confirm",
            _ => "setting-spaces",
        };
        runtime.update(|_, tx| tx.scroll_into_view(target));
    }
    if matches!(
        key,
        "containers-tab-menu"
            | "containers-link-menu"
            | "containers-new-tab-menu"
            | "containers-sidebar-menu"
    ) {
        let link = key == "containers-link-menu";
        let sidebar = key == "containers-sidebar-menu";
        runtime.frame(0.0);
        runtime.update(|state, _| {
            let tab = state.browser.active_tab().unwrap().id();
            let point = elaris_ui::PointerPress {
                x: if size_name == "wide" { 145.0 } else { 32.0 },
                y: if size_name == "min" { 8.0 } else { 160.0 },
            };
            if link {
                state.page_menu.show_for_capture(
                    tab,
                    point,
                    super::page_menu::link("https://mail.example/"),
                );
            } else if key == "containers-new-tab-menu" {
                state.open_new_tab_menu(point);
            } else {
                state.open_context_menu((!sidebar).then_some(tab), point);
            }
        });
        runtime.frame(0.2);
        let title = if sidebar { "New Tab in" } else { "Open in" };
        if let Some(target) = runtime
            .elements()
            .into_iter()
            .find(|e| e.label.as_deref() == Some(title) && !e.exiting)
            .and_then(|e| e.key)
        {
            runtime.update(|_, tx| tx.scroll_into_view(target));
            runtime.frame(0.2);
            crate::ui::components::menu::open_submenu(
                &mut runtime,
                if link {
                    "page-context-menu"
                } else {
                    "sidebar-context-menu"
                },
                title,
            );
        }
    }
    if key == "context-menu-split" {
        runtime.frame(0.0);
        crate::ui::components::menu::open_submenu(
            &mut runtime,
            "sidebar-context-menu",
            "Split View",
        );
    }
    if key.starts_with("gallery") {
        runtime.set_system_reduced_motion(true);
        runtime.frame(0.0);
        runtime.update(|_, tx| match key {
            "gallery-focus" => tx.focus(crate::ui::gallery::SECONDARY_BUTTON, true),
            "gallery-pages" => tx.scroll_into_view("gallery-internal-pages"),
            _ => tx.focus(crate::ui::gallery::SEARCH, true),
        });
    }
    if key == "tab-switcher" {
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            crate::ui::tab_switcher::cycle_key(
                state,
                &elaris_ui::KeyEvent {
                    key: elaris_ui::Key::Tab,
                    mods: elaris_ui::Mods {
                        ctrl: true,
                        ..Default::default()
                    },
                },
                tx,
            );
        });
    }
    if key == "tab-switcher-search" {
        use elaris_ui::{Key, KeyEvent, Mods, PhysicalInput};
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.frame(0.0);
        runtime.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
        runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
        runtime.key(KeyEvent {
            key: Key::Text("design".into()),
            mods: Mods::default(),
        });
    }
    // Long enough for the layout to settle after the first measurement.
    for _ in 0..90 {
        runtime.frame(0.016);
    }
    if key == "spaces-new-icons" {
        let (x, y) = runtime.find("space-icon-button").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        super::settle(&mut runtime);
    }
    if key.starts_with("folders-") {
        open_folder_panel(&mut runtime, key);
    }
    if matches!(
        key,
        "horizontal-extensions-hover" | "horizontal-site-hover" | "sidebar-player-stack-hover"
    ) {
        let target = match key {
            "sidebar-player-stack-hover" => "sidebar-player",
            "horizontal-site-hover" => "site-controls",
            _ => "toolbar-pinned-extension-bitwarden@example.com",
        };
        let ([x, y, w, h], _) = runtime.presented(target).unwrap();
        runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..30 {
            runtime.frame(0.016);
        }
    }
    if key.starts_with("tooltip-") {
        let target = if key.starts_with("tooltip-toolbar") {
            "toggle-sidebar"
        } else {
            "settings-appearance-nav"
        };
        let ([x, y, w, h], _) = runtime.presented(target).unwrap();
        runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..120 {
            runtime.frame(0.016);
        }
    }
    if key == "sidebar-player-title-hover" {
        let ([x, y, w, h], _) = runtime.presented("player-source").unwrap();
        runtime.pointer_move(x + w / 2.0, y + h * 0.3);
        for _ in 0..60 {
            runtime.frame(0.016);
        }
    }
    if key.starts_with("sleeping-") || key == "horizontal-sleeping-hover" {
        hover_sleeping_tab(&mut runtime, key);
    }
    if key.starts_with("tab-awake-") {
        // The app's poll times the preview.
        runtime.poll = Some(crate::app::poll);
        let id = runtime.state.browser.tabs().last().unwrap().id();
        let ([x, y, w, h], _) = runtime.presented(&format!("tab-{}", id.raw())).unwrap();
        runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..60 {
            runtime.frame(0.016);
        }
    }
    if key == "gallery-hover" {
        let ([x, y, w, h], _) = runtime
            .presented(crate::ui::gallery::PRIMARY_BUTTON)
            .expect("the gallery's primary button");
        runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        for _ in 0..30 {
            runtime.frame(0.016);
        }
    }
    Some((runtime, size))
}

/// Awake and sleeping tabs side by side in every section, with a split of one of each.
fn seed_sleeping_tabs(state: &mut AppState, key: &str) {
    use crate::tab::TabSection;
    let newtab = state.browser.active_tab().unwrap().id();
    let mut open = |title: &str, colour: Option<[u8; 3]>, section, asleep| {
        let url = format!("https://{}.example/", title.to_lowercase());
        let id = state.browser.open_tab(&url).unwrap();
        if section != TabSection::Regular {
            let tabs = state.browser.tabs();
            let end = tabs.iter().filter(|tab| tab.section() == section).count();
            state.browser.move_tab_to(id, section, end).unwrap();
        }
        let tab = state.browser.tab_mut(id).unwrap();
        tab.title = title.into();
        if let Some([r, g, b]) = colour {
            tab.update(crate::engine::TabUpdate::Favicon(Some(
                elaris::engine_api::Favicon {
                    width: 1,
                    height: 1,
                    rgba: vec![r, g, b, 255],
                },
            )));
        }
        tab.asleep = asleep;
        id
    };
    let (blue, red, green) = ([40, 110, 240], [225, 60, 50], [30, 160, 90]);
    open("Mail", Some(blue), TabSection::Favourite, false);
    open("Music", Some(red), TabSection::Favourite, true);
    open("Maps", None, TabSection::Favourite, true);
    open("Calendar", Some(green), TabSection::Pinned, false);
    open("Board", Some(blue), TabSection::Pinned, true);
    open("Guide", Some(red), TabSection::Regular, false);
    open("News", Some(red), TabSection::Regular, true);
    open("Recipes", None, TabSection::Regular, true);
    let left = open("Draft", Some(green), TabSection::Regular, false);
    let right = open("Sources", Some(green), TabSection::Regular, true);
    state.browser.activate_tab(left);
    state.browser.place_split(right, 1);
    state.browser.activate_tab(newtab);
    state.browser.tab_mut(right).unwrap().asleep = true;
    if key.starts_with("horizontal-") {
        state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
    }
}

/// Rests the pointer on a sleeping tab long enough for its tooltip.
fn hover_sleeping_tab(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    let title = match key {
        "sleeping-tabs-hover" | "horizontal-sleeping-hover" => "News",
        "sleeping-favourite-hover" => "Music",
        _ => return,
    };
    let tabs = runtime.state.browser.tabs();
    let id = tabs.iter().find(|tab| tab.title == title).unwrap().id();
    let prefix = match key {
        "sleeping-favourite-hover" => "favourite",
        "horizontal-sleeping-hover" => "horizontal-tab",
        _ => "tab",
    };
    let target = format!("{prefix}-{}", id.raw());
    let ([x, y, w, h], _) = runtime.presented(&target).unwrap();
    runtime.pointer_move(x + w / 2.0, y + h / 2.0);
    for _ in 0..120 {
        runtime.frame(0.016);
    }
}

fn site_panel(state: &AppState, cx: &mut elaris_ui::Cx<AppState>) -> elaris_ui::El {
    use crate::ui::site_permissions::{Panel, content, shell};

    let theme = crate::ui::theme::for_settings(&state.settings, cx.system_dark());
    let mut site = crate::site_controls::SiteControlPresentation::from_state(state);
    site.shields = Some(crate::shields::Site {
        enabled: true,
        excluded: !state.settings.content_blocking.enabled,
        blocked: Some(12),
        picker: true,
        hidden: true,
        logging: true,
        log: vec![
            "Script · ads.example.net".into(),
            "Request · metrics.example.org".into(),
            "Image · pixel.example.com".into(),
        ],
        ..Default::default()
    });
    let panel = Panel {
        switch_drag: &state.switch_drag,
        site: &site,
        page: state.site_controls_page.clone(),
        done: None,
        theme: &theme,
        reduced: true,
    };
    let page = content(cx, &panel, |_: &mut AppState, _, _, _| {});
    elaris_ui::el()
        .w_full()
        .h_full()
        .fill(theme.internal_page)
        .center()
        .child(shell(&theme, true, page))
}

pub(super) fn fixture(key: &'static str) -> AppState {
    if key.starts_with("import-result") {
        let mut state = fixture("settings-bookmarks");
        state.bookmark_import.show_result(key);
        return state;
    }
    if matches!(
        key,
        "spaces-delete-named" | "spaces-delete-used" | "spaces-delete-original"
    ) {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
        let profile = elaris_core::context::ProfileId::DEFAULT;
        let container = host
            .services(profile)
            .unwrap()
            .lease()
            .create_container("University", "blue")
            .unwrap();
        let mut state = AppState::new(Some("https://news.example/"));
        state.settings.glass_enabled = false;
        let tx = &mut Tx::default();
        if key == "spaces-delete-used" {
            state.open_in_container(profile, container, "https://mail.example/", tx);
        }
        let space = state
            .browser
            .create_space("University", None, None, profile)
            .unwrap();
        state
            .browser
            .set_space_container(space, Some(container.raw()));
        if key == "spaces-delete-original" {
            let home = state.browser.active_space();
            state.browser.rename_space(home, "Personal");
            state.open_space_editor(Some(home), tx);
            state.ask_delete_space(tx);
            return state;
        }
        state.browser.focus_space(space);
        for url in [
            "https://mail.example/",
            "https://library.example/",
            "https://courses.example/",
            "https://calendar.example/",
        ] {
            state.open_in_container(profile, container, url, tx);
        }
        state.open_space_editor(Some(space), tx);
        state.ask_delete_space(tx);
        return state;
    }
    if key.starts_with("containers-")
        || key.starts_with("profiles")
        || key == "page-extensions-works-in"
    {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
        let profile = elaris_core::context::ProfileId::DEFAULT;
        let lease = host.services(profile).unwrap().lease();
        let mut state = AppState::new(Some("https://news.example/"));
        state.settings.containers_enabled = true;
        state.settings.glass_enabled = false;
        let mut tx = elaris_ui::Tx::default();
        if key == "page-extensions-works-in" {
            let university = lease.create_container("University", "blue").unwrap();
            let work = host.create("Work").unwrap();
            state.represent_profile(work.raw()).unwrap();
            state
                .browser
                .rename_space(state.browser.active_space(), "Personal");
            let space = state
                .browser
                .create_space("University", None, None, profile)
                .unwrap();
            state
                .browser
                .set_space_container(space, Some(university.raw()));
            state
                .browser
                .create_space("Work", None, None, work)
                .unwrap();
            state.sync_profile_directory();
            state.containers_changed();
            state
                .open_tab_in_front_as("elaris://extensions", profile)
                .unwrap();
            seed_extensions(&mut state, key);
            state.set_extension_works_in("bitwarden@example.com", (profile, university), true);
            return state;
        }
        if matches!(
            key,
            "containers-marked"
                | "containers-grain"
                | "containers-horizontal"
                | "containers-tab-menu"
                | "containers-settings"
        ) {
            use crate::tab::TabSection;
            state
                .browser
                .rename_space(state.browser.active_space(), "Personal");
            for (name, color, glyph, title) in [
                ("Personal Mail", "blue", "person", "Calendar"),
                ("Work", "purple", "flask", "Pull requests"),
                ("Old Gmail", "green", "star", "Old account"),
                ("School", "orange", "graduation", "University Mail"),
            ] {
                let id = lease
                    .create_styled_container(name, color, Some(glyph))
                    .unwrap();
                if name == "Work" && key != "containers-horizontal" {
                    for i in 0..3 {
                        state.open_in_container(
                            profile,
                            if i == 1 {
                                id
                            } else {
                                elaris_core::context::ContainerId::DEFAULT
                            },
                            "https://example.org/",
                            &mut tx,
                        );
                        let tab = state.browser.active_tab().unwrap().id();
                        state
                            .browser
                            .move_tab_to(tab, TabSection::Favourite, i)
                            .unwrap();
                    }
                }
                state.open_in_container(profile, id, "https://mail.example/", &mut tx);
                let tab = state.browser.active_tab().unwrap().id();
                state.browser.tab_mut(tab).unwrap().title = title.into();
            }
            if key == "containers-grain" {
                state.set_space_theme(Some(elaris_session::spaces::SpaceTheme {
                    noise: 100,
                    ..Default::default()
                }));
            }
            if key == "containers-horizontal" {
                state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
            }
            if key == "containers-settings" {
                state
                    .open_tab_in_front_as("elaris://settings", profile)
                    .unwrap();
                state.show_settings_category("settings-general");
            }
            state.containers_changed();
            return state;
        }
        let extra = if key.ends_with("-menu") || key == "containers-reload" {
            "Old Gmail"
        } else {
            "Personal"
        };
        for (name, color) in [(extra, "green"), ("Work", "blue")] {
            let id = lease.create_container(name, color).unwrap();
            if key == "profiles-delete" && name == extra {
                continue;
            }
            state.open_in_container(profile, id, "https://mail.example/", &mut tx);
            let tab = state.browser.active_tab().unwrap().id();
            state.browser.tab_mut(tab).unwrap().title = "Inbox (12) – Mail".into();
        }
        state.containers_changed();
        match key {
            "containers-link-menu" | "containers-sidebar-menu" | "containers-new-tab-menu" => {
                state
                    .browser
                    .rename_space(state.browser.active_space(), "Personal");
                let office = state
                    .browser
                    .create_space("University", None, None, profile)
                    .unwrap();
                let id = state.browser.active_tab().unwrap().container_id();
                state.browser.set_space_container(office, Some(id.raw()));
                let home = state
                    .browser
                    .tabs()
                    .iter()
                    .find(|t| t.container().is_none())
                    .unwrap()
                    .id();
                state.browser.activate_tab(home);
            }
            "containers-editor" => {
                state.edit_container(profile, None);
                let editor = state.container_editor.as_mut().unwrap();
                editor.name = elaris_ui::TextEdit::new("School");
                editor.color = elaris_core::appearance::AccentColor::Orange;
                editor.icon = Some("graduation".into());
            }
            "containers-space"
            | "containers-new-space"
            | "containers-new-empty"
            | "containers-new-separate"
            | "containers-new-everything"
            | "containers-reload" => {
                let space = state.browser.active_space();
                state.browser.rename_space(space, "Personal");
                state.browser.set_space_icon(space, Some("planet".into()));
                let creating = key.starts_with("containers-new-");
                if !creating {
                    state
                        .browser
                        .create_space("Reading", None, None, profile)
                        .unwrap();
                }
                state.open_space_editor((!creating).then_some(space), &mut tx);
                match key {
                    "containers-new-everything" => state.pick_space_profile(None),
                    "containers-new-separate" | "containers-reload" => {
                        state.pick_space_container(lease.containers().unwrap()[1].id)
                    }
                    _ => {}
                }
                let editor = state.spaces_ui.editor.as_mut().unwrap();
                if key != "containers-new-empty" {
                    editor.name =
                        elaris_ui::TextEdit::new(if creating { "School" } else { "Personal" });
                    editor.icon = Some("graduation".into());
                }
                if key == "containers-reload" {
                    state.save_space_editor(&mut tx);
                }
            }
            "profiles-start-in" | "profiles" | "profiles-actions" | "profiles-error"
            | "profiles-edit" | "profiles-new" | "profiles-delete" => {
                if key == "profiles-start-in" {
                    let office = host.create("Office").unwrap();
                    state.represent_profile(office.raw()).unwrap();
                    let space = state
                        .browser
                        .create_space("Office", None, None, office)
                        .unwrap();
                    state.set_start_space(Some(space));
                    state.sync_profile_directory();
                    state.sync_shared_settings();
                }
                state
                    .open_tab_in_front_as("elaris://settings", profile)
                    .unwrap();
                state.show_settings_category("settings-general");
                let home = state.browser.active_space();
                state.browser.rename_space(home, "Home");
                match key {
                    "profiles-actions" => state.space_actions_menu = Some(home),
                    "profiles-error" => {
                        state.edit_container(profile, None);
                        state.save_container(&mut tx);
                    }
                    "profiles-new" => state.open_space_editor(None, &mut tx),
                    "profiles-edit" => state.open_space_editor(Some(home), &mut tx),
                    "profiles-delete" => {
                        state.container_delete = Some((profile, lease.containers().unwrap()[0].id))
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        return state;
    }
    if key == "mini-private" {
        let opener = AppState::new_private_window();
        let mut state = opener
            .popup_window(opener.browser.active_tab().unwrap().id(), 1)
            .unwrap();
        crate::app::unregister_window(opener.window_id);
        state.window_start = None;
        state.settings.glass_enabled = false;
        state.browser.open_tab("https://example.com/").unwrap();
        let mut tx = elaris_ui::Tx::default();
        state.open_find(&mut tx);
        state.toasts.show(&mut tx, "Link copied");
        return state;
    }
    let route = match key {
        "library-empty-private"
        | "library-empty-folder"
        | "library-loading"
        | "library-unmatched" => "elaris://bookmarks",
        "visits-private" => "elaris://history",
        "page-extensions-unmatched" => "elaris://extensions",
        "new-tab-default" | "new-tab-review" => "elaris://newtab",
        "library" | "library-empty" | "library-selection" | "library-edit" => "elaris://bookmarks",
        "tab-archive" | "visits" | "visits-empty" | "confirm" | "clear-data" => "elaris://history",
        "page-downloads-empty" | "page-downloads" => "elaris://downloads",
        "page-downloads-filtered" => "elaris://downloads?q=report",
        "page-about" => "elaris://about",
        "page-gallery" => "elaris://gallery",
        "page-processes" => "elaris://processes",
        "page-extensions"
        | "page-extensions-list"
        | "page-extensions-filter"
        | "page-extensions-removal"
        | "page-extensions-empty"
        | "page-extensions-warning"
        | "page-extensions-install"
        | "page-extensions-installed"
        | "page-extensions-discover" => "elaris://extensions",
        "page-privacy" => "elaris://privacy",
        "page-unknown" => "elaris://nothing-here",
        "page-blocked" | "page-crashed" => "https://example.com/",
        "sidebar-address-idle" => "google.com",
        "horizontal-browser-menu" | "sidebar-browser-menu" => "https://example.com/",
        "site-shields-summary" | "site-shields" | "site-shields-off" => "https://news.example.com/",
        "http-authentication" => "https://accounts.example.com/",
        "form-suggestions" | "extension-sidebar" | "devtools" => "example.com",
        "peek" | "extension-popup" | "extension-opening" | "extension-install" | "address-idle"
        | "address-loading" => "example.com",
        "private"
        | "transfers"
        | "commands"
        | "omnibox-links"
        | "commands-inline"
        | "folders"
        | "folders-nested"
        | "folders-unloaded"
        | "folders-panel"
        | "folders-search"
        | "sleeping-tabs"
        | "sleeping-tabs-hover"
        | "sleeping-favourite-hover"
        | "horizontal-sleeping-hover"
        | "folders-split"
        | "tab-name-card"
        | "folders-style"
        | "spaces"
        | "spaces-new"
        | "spaces-new-shared"
        | "spaces-new-icons"
        | "spaces-edit"
        | "spaces-delete"
        | "spaces-delete-shared"
        | "spaces-delete-favourites"
        | "spaces-delete-favourites-few"
        | "spaces-delete-favourites-all"
        | "spaces-swipe"
        | "spaces-pull"
        | "spaces-pull-part" => "elaris://newtab",
        _ => "elaris://settings",
    };
    // Running the whole suite must show the same layout and data as --only. Seeded
    // bookmarks otherwise leak into later captures on this thread.
    let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), Some(route));
    // Glass over an empty offscreen target only greys the window.
    state.settings.glass_enabled = false;
    match key {
        "new-tab-default" => state.default_browser_banner = Some(DefaultBrowserBanner::Offer),
        "new-tab-review" => state.default_browser_banner = Some(DefaultBrowserBanner::Review),
        "page-gallery" => state.gallery = crate::ui::internal::Gallery::rune_only(),
        "site-shields-summary" | "site-shields" | "site-shields-off" => {
            state.settings.content_blocking.enabled = key != "site-shields-off";
            if key == "site-shields" {
                state.site_controls_page = crate::site_controls::SiteControlsPage::Shields;
            }
            let tab = state.browser.active_tab().unwrap().id();
            state
                .browser
                .tab_mut(tab)
                .unwrap()
                .update(crate::engine::TabUpdate::NavigationCommitted(route.into()));
        }
        "gallery" => state.settings_search.insert("tabs"),
        "cheatsheet" => state.shortcut_cheatsheet_open = true,
        "quit" => state.quit_confirmation = true,
        "extension-sidebar" => {
            let id = state.browser.active_tab().unwrap().id();
            let (engine, fake) = crate::engine::Engine::fake();
            state.browser.connect(engine);
            fake.updates
                .send(crate::engine::Update::ExtensionSidebarOpen(
                    id,
                    1,
                    "Reading list".into(),
                ))
                .unwrap();
            state.browser.poll();
        }
        "form-suggestions" => {
            use elaris::engine_api::{DatalistSuggestion, FormPicker};
            let id = state.browser.active_tab().unwrap().id();
            state.browser.set_window_focus(true);
            state.browser.set_viewport_focus(true);
            let picker = FormPicker::Datalist {
                x: 36,
                y: 80,
                minimum_width: 220,
                height: 32,
                rows: ["London", "Lisbon", "Lyon"]
                    .into_iter()
                    .enumerate()
                    .map(|(index, city)| DatalistSuggestion {
                        id: index as u32,
                        value: city.into(),
                        label: String::new(),
                        highlighted: index == 0,
                    })
                    .collect(),
            };
            let mut polled = crate::browser::Polled::default();
            polled.form_pickers.push((id, Some((1, picker))));
            crate::ui::form_picker::poll(&mut state, &mut polled, &mut elaris_ui::Tx::default());
        }
        "http-authentication" => {
            let id = state.browser.active_tab().unwrap().id();
            state
                .browser
                .page_mut(id)
                .unwrap()
                .update(crate::engine::TabUpdate::Authentication(Some(
                    elaris::engine_api::AuthenticationRequest {
                        request_id: 1,
                        origin: "https://accounts.example.com".into(),
                        cross_site: false,
                    },
                )));
        }
        "extension-install" => {
            let id = state.browser.active_tab().expect("a tab").id();
            state.browser.page_mut(id).expect("the tab").extension_prompt =
                Some(elaris::ladybird::ExtensionPrompt {
                    token: 1,
                    kind: elaris::ladybird::ExtensionPromptKind::Install,
                    message: "Add \u{201c}uBlock Origin\u{201d}?\nVersion 1.77.4\n\nIt can:\n\nWebsites\n\u{2022} Read and change every website you visit, including what you type\n\u{2022} Read and change your local files and other pages\n\nBrowser and data\n\u{2022} See, block, and change what websites load\n\u{2022} Look up the addresses of websites\n\u{2022} See your open tabs\n\u{2022} See the pages you visit\n\u{2022} Change your privacy settings\n\nOther\n\u{2022} Add menu items\n\u{2022} Schedule tasks\n\u{2022} Save its own data\n\u{2022} Save unlimited data\n\nLadybird can\u{2019}t verify this extension. Add it only if you trust its source.".into(),
                });
        }
        "confirm" => state.history_page.confirming = Some(crate::app::HistoryConfirm::Clear),
        "reset-settings" => {
            state.show_settings_category("settings-advanced");
            state.settings_reset_confirm = true;
        }
        "clear-data" => state.open_clear_data(),
        "devtools" => {
            use elaris::engine_api::devtools::Event;
            state.sidebar.collapsed = true;
            let id = state.browser.active_tab().unwrap().id();
            state.browser.toggle_devtools(id, false);
            let tab = state.browser.tab_mut(id).unwrap();
            tab.title = "Viewport test".into();
            let grid = (0..400 * 800)
                .flat_map(|i| match (i % 400, i / 400) {
                    (x, y) if x % 100 == 0 || y % 100 == 0 => [145, 181, 201, 255],
                    (x, y) if x % 20 == 0 || y % 20 == 0 => [210, 226, 235, 255],
                    _ => [239, 246, 249, 255],
                })
                .collect();
            tab.surface.gpu = None;
            tab.surface.pixels.set(400, 800, grid);
            let t = tab.devtools.as_mut().unwrap();
            t.responsive.enabled = true;
            t.receive(1, Event::Reset);
            t.receive(
                1,
                serde_json::from_str(
                    r##"{"kind":"tree","nodes":[
                {"id":1,"name":"#document","type":"document"},
                {"id":2,"parent":1,"name":"HTML","type":"element","attributes":{"lang":"en"}},
                {"id":3,"parent":2,"name":"HEAD","type":"element"},
                {"id":4,"parent":2,"name":"BODY","type":"element","attributes":{"class":"grid"}},
                {"id":5,"parent":4,"name":"MAIN","type":"element"}
            ]}"##,
                )
                .unwrap(),
            );
            t.receive(1, Event::Styles { node: 4, value: serde_json::json!([
                {"rule":{"selectors":["body.grid"],"declarations":[
                    {"name":"margin","value":"0"}, {"name":"background-size","value":"20px 20px"},
                    {"name":"min-height","value":"100vh"}
                ]}}
            ]) });
        }
        "peek" => {
            state.browser.peek = Some(crate::browser::peek::PeekState {
                extension: None,
                page: Box::new(crate::tab::Tab::new(
                    crate::tab::TabId::next(),
                    "https://preview.example/".into(),
                )),
                source: state.browser.active_tab().unwrap().id(),
                origin: [120., 100.],
            })
        }
        "extension-popup" | "extension-opening" => {
            let mut page = crate::tab::Tab::new(crate::tab::TabId::next(), "about:blank".into());
            page.zoom_override = Some(100);
            state.browser.peek = Some(crate::browser::peek::PeekState {
                extension: Some(crate::browser::peek::ExtensionPopup {
                    name: "Example extension".into(),
                    preferred: [320.0, 280.0],
                    bounds: None,
                    ready: key == "extension-popup",
                }),
                page: Box::new(page),
                source: state.browser.active_tab().unwrap().id(),
                origin: [0.0; 2],
            });
            if key == "extension-opening" {
                state.peek_presentation.open_extension(0.0);
                crate::ui::peek::advance(&mut state, 0.2, &mut elaris_ui::Tx::default());
            }
        }
        "sidebar-player"
        | "sidebar-player-live"
        | "sidebar-player-stack"
        | "sidebar-player-stack-hover"
        | "sidebar-player-title-hover" => {
            let active = state.browser.active_tab().unwrap().id();
            let live = key.ends_with("live");
            if key.starts_with("sidebar-player-stack") {
                for (url, title) in [
                    ("https://live.example.org/", "Live from the Barbican"),
                    ("https://video.example.org/", "A walk through Kyoto"),
                ] {
                    let id = state.browser.open_tab(url).unwrap();
                    let tab = state.browser.tab_mut(id).unwrap();
                    tab.title = title.into();
                    tab.set_playback(Some(elaris::engine_api::Playback {
                        artist: "Example".into(),
                        playing: true,
                        ..Default::default()
                    }));
                }
            }
            let id = state
                .browser
                .open_tab("https://radio.example.org/")
                .unwrap();
            let tab = state.browser.tab_mut(id).unwrap();
            tab.title = "Radio".into();
            if key.starts_with("sidebar-player-stack") {
                let logo = (0..16)
                    .flat_map(|y| {
                        (0..16).flat_map(move |x| {
                            if x >= 5 && x + 2 * (y - 8_i32).abs() <= 12 {
                                [255; 4]
                            } else {
                                [220, 30, 45, 255]
                            }
                        })
                    })
                    .collect();
                tab.favicon = Some(elaris_ui::Pixels::from_rgba(16, 16, logo));
            }
            tab.set_playback(Some(elaris::engine_api::Playback {
                activation: 1,
                title: if live {
                    "Live from the Barbican".into()
                } else if key.ends_with("title-hover") {
                    String::new()
                } else {
                    "Sunset Lover".into()
                },
                artist: if live {
                    "Radio".into()
                } else {
                    "Petit Biscuit".into()
                },
                playing: !live,
                previous: !live,
                next: !live,
                elapsed: (!live).then_some(83.0),
                duration: (!live).then_some(237.0),
            }));
            if !live {
                let pixels = (0..32)
                    .flat_map(|y| {
                        (0..32).flat_map(move |x| {
                            if (x - 21_i32).pow(2) + (y - 10_i32).pow(2) < 20 {
                                [255, 235, 176, 255]
                            } else if y > 26 - x / 3 {
                                [85, 43, 65, 255]
                            } else {
                                [241, 105 + y as u8 * 4, 105, 255]
                            }
                        })
                    })
                    .collect();
                tab.artwork = Some(elaris_ui::Pixels::from_rgba(32, 32, pixels));
            }
            state.browser.activate_tab(active);
        }
        // Set up from the bits Ladybird sends, so the labels are the ones a real tab gets.
        _ if key.starts_with("tab-awake-") => {
            let (url, title, blockers) = match key {
                "tab-awake-audio" => ("https://radio.example.org/", "Radio", 0),
                "tab-awake-edits" => ("https://forms.example.org/", "Application form", 1 << 13),
                "tab-awake-prompt" => ("https://maps.example.org/", "Maps", 1 << 14),
                "tab-awake-title" => ("https://mail.example.org/", "(3) Inbox", 1 << 15),
                "tab-awake-camera" => ("https://meet.example.org/", "Team call", 1 << 18),
                _ => (
                    "https://chat.example.org/",
                    "Team chat",
                    (1 << 11) | (1 << 13) | (1 << 15) | (1 << 16) | (1 << 17),
                ),
            };
            let id = state.browser.open_tab(url).unwrap();
            let tab = state.browser.tab_mut(id).unwrap();
            tab.title = title.into();
            tab.playing_audio = matches!(key, "tab-awake-audio" | "tab-awake-many");
            tab.kept_awake = elaris_memory_saver::AwakeReason::from_ladybird(blockers);
        }
        "sidebar-collapsed" => state.sidebar.collapsed = true,
        "sidebar-address-idle" => {
            state.set_address_bar(elaris_core::settings::AddressBarPosition::Sidebar);
        }
        "address-idle" | "address-loading" => {
            state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
            if key == "address-loading" {
                let id = state.browser.active_tab().unwrap().id();
                state.browser.tab_mut(id).unwrap().load_progress.value = 0.6;
            }
        }
        "horizontal-squeezed" => {
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            for route in [
                "elaris://history",
                "elaris://bookmarks",
                "https://example.org",
                "elaris://downloads",
                "elaris://extensions",
                "elaris://about",
            ]
            .into_iter()
            .cycle()
            .take(17)
            {
                state.browser.open_tab(route).unwrap();
            }
        }
        "horizontal-browser-menu" | "sidebar-browser-menu" => {
            if key.starts_with("horizontal-") {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            }
            let other = state
                .browser
                .create_space("Work", None, None, state.browser.active_profile())
                .unwrap();
            state.browser.set_space_icon(other, Some("folder".into()));
            state.open_keyed_dropdown("toolbar-menu");
            state.open_menu_submenu = Some(("browser-menu-space".into(), 0));
        }
        "horizontal-spaces" => {
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            let other = state
                .browser
                .create_space("Elaris", None, None, state.browser.active_profile())
                .unwrap();
            state.browser.set_space_icon(other, Some("flask".into()));
            state.browser.focus_space(other);
            state.browser.open_tab("elaris://settings").unwrap();
            state.open_keyed_dropdown("toolbar-spaces");
        }
        "horizontal-start" | "horizontal-empty" => {
            state.discard_startup_tab();
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            state.set_horizontal_connected_tabs(true);
            if key == "horizontal-empty" {
                state.discard_startup_tab();
            }
        }
        "tabs"
        | "tab-switcher"
        | "tab-switcher-search"
        | "horizontal-tabs"
        | "sidebar-bookmarks-on"
        | "sidebar-bookmarks-collapsed"
        | "horizontal-bookmarks"
        | "horizontal-bookmarks-menu"
        | "horizontal-site-hover"
        | "horizontal-compact"
        | "horizontal-search"
        | "horizontal-focused"
        | "horizontal-connected"
        | "horizontal-extensions"
        | "horizontal-extensions-hover"
        | "horizontal-overflow" => {
            use crate::tab::TabSection;
            let settings = state.browser.active_tab().unwrap().id();
            for (route, section) in [
                ("elaris://history", TabSection::Pinned),
                ("elaris://bookmarks", TabSection::Favourite),
                ("elaris://about", TabSection::Favourite),
            ] {
                let id = state.browser.open_tab(route).unwrap();
                state.browser.move_tab_to(id, section, 0).unwrap();
            }
            if key == "tab-switcher-search" {
                state.sidebar.collapsed = true;
                for (url, title) in [
                    ("https://docs.example.org/design", "Component guidelines"),
                    ("https://design.example.org", "Design system"),
                    ("https://calendar.example.org", "Design review"),
                ] {
                    let id = state.browser.open_tab(url).unwrap();
                    state.browser.tab_mut(id).unwrap().title = title.into();
                }
            }
            if key.starts_with("sidebar-bookmarks-") {
                seed_bookmarks(&mut state);
                state.toggle_bookmarks_bar();
                state.sidebar.collapsed = key == "sidebar-bookmarks-collapsed";
            }
            if key.starts_with("horizontal-") {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
                state.set_compact_tabs(key == "horizontal-compact");
                if key.starts_with("horizontal-bookmarks") {
                    seed_bookmarks(&mut state);
                    state.toggle_bookmarks_bar();
                    if key == "horizontal-bookmarks-menu" {
                        use elaris_core::bookmarks::BookmarkId;
                        let mut bookmarks = state.bookmarks();
                        let ids: Vec<_> = bookmarks.bar().iter().map(|item| item.id).collect();
                        for id in ids {
                            bookmarks
                                .move_to(id, BookmarkId::OTHER, usize::MAX)
                                .unwrap();
                        }
                        bookmarks
                            .add_folder(BookmarkId::OTHER, "Imported from Safari", 0)
                            .unwrap();
                        drop(bookmarks);
                        state.bookmarks.open_folders.push(BookmarkId::OTHER);
                    }
                }
                state.set_horizontal_connected_tabs(
                    key == "horizontal-connected" || key.starts_with("horizontal-extensions"),
                );
                seed_extensions(&mut state, key);
                state.set_extension_pinned("bitwarden@example.com", true);
                for (section, label) in [
                    (TabSection::Pinned, "Design"),
                    (TabSection::Regular, "Reading"),
                ] {
                    let id = state.browser.open_tab("https://example.org").unwrap();
                    state.browser.move_tab_to(id, section, 1).unwrap();
                    let folder = state.browser.create_folder(&[id], label).unwrap();
                    state.toggle_folder(folder);
                }
                state.browser.open_tab("elaris://downloads").unwrap();
                if key == "horizontal-overflow" {
                    for i in 0..18 {
                        state
                            .browser
                            .open_tab(&format!("https://example.org/{i}"))
                            .unwrap();
                    }
                }
            }
            state.browser.activate_tab(settings);
            if key.starts_with("horizontal-extensions") {
                let id = state.browser.open_tab("https://example.org/").unwrap();
                state.browser.activate_tab(id);
                state.browser.tab_mut(id).unwrap().extensions =
                    Some(vec![std::sync::Arc::new(crate::tab::TabExtensionButton {
                        id: "bitwarden@example.com".into(),
                        name: "Bitwarden Password Manager".into(),
                        enabled: true,
                        serial: 1,
                        icon: None,
                    })]);
                if key == "horizontal-extensions" {
                    state.open_toolbar_extensions();
                }
            }
            if matches!(key, "horizontal-search" | "horizontal-focused") {
                state.open_omnibox(crate::omnibox::Mode::New);
                if key == "horizontal-search" {
                    state.omnibox.input.insert("hi");
                }
            }
        }
        "page-downloads" | "page-downloads-filtered" => {
            seed_downloads(&state);
        }
        "library-empty"
        | "page-downloads-empty"
        | "page-about"
        | "page-privacy"
        | "page-unknown" => (),
        "page-blocked" => {
            let id = state.browser.active_tab().unwrap().id();
            let tab = state.browser.tab_mut(id).unwrap();
            tab.update(crate::engine::TabUpdate::NavigationCommitted(
                "https://example.com/".into(),
            ));
            tab.update(crate::engine::TabUpdate::LoadError(
                "Elaris Shields blocked this page.".into(),
            ));
        }
        "page-crashed" => {
            let id = state.browser.active_tab().unwrap().id();
            state
                .browser
                .tab_mut(id)
                .unwrap()
                .update(crate::engine::TabUpdate::Crashed(Some(
                    elaris::engine_api::Crash {
                        url: "https://example.com/".into(),
                        out_of_memory: false,
                    },
                )));
        }
        "page-processes" => seed_processes(&mut state),
        "page-extensions"
        | "page-extensions-install"
        | "page-extensions-list"
        | "page-extensions-filter"
        | "page-extensions-removal" => seed_extensions(&mut state, key),
        "page-extensions-installed" => {
            seed_extensions(&mut state, "page-extensions-list");
            let page = state.browser.active_tab().unwrap().id();
            let website = state.browser.open_tab("https://example.com/").unwrap();
            let tab = state.browser.tab_mut(website).unwrap();
            tab.engine.opened = true;
            tab.update(crate::engine::TabUpdate::NavigationCommitted(
                "https://example.com/".into(),
            ));
            state.browser.activate_tab(page);
            state.suggest_reloading_tabs("Reader View", &[website], &mut elaris_ui::Tx::default());
        }
        "page-extensions-empty" => state.extensions_page.list = Some(Vec::new()),
        "page-extensions-warning" => {
            state.extensions_page.list = Some(Vec::new());
            let tab = state.browser.active_tab().unwrap().id();
            let page = state.browser.tab_mut(tab).unwrap();
            let review = page.extension_review.get_or_insert_default();
            review.packages.push_back("notes.xpi".into());
            review.install_warning = true;
        }
        "page-extensions-unmatched" => {
            state.extensions_page.list = Some(Vec::new());
            let catalog = &mut state.extensions_page.catalog;
            catalog.open = true;
            catalog.input.text = "zzzz".into();
            catalog.query = "zzzz".into();
        }
        "page-extensions-discover" => {
            state.extensions_page.list = Some(Vec::new());
            let catalog = &mut state.extensions_page.catalog;
            catalog.open = true;
            for (name, author, summary) in [
                (
                    "uBlock Origin",
                    "Raymond Hill",
                    "An efficient blocker. Easy on CPU and memory.",
                ),
                (
                    "Bitwarden Password Manager",
                    "Bitwarden",
                    "Securely store, share, and autofill passwords and passkeys anywhere.",
                ),
                (
                    "Dark Reader",
                    "Dark Reader Ltd",
                    "Dark mode for every website.",
                ),
            ] {
                catalog.results.push(serde_json::from_value(serde_json::json!({
                    "guid": name, "name": {"en-US":name}, "authors":[{"name":author}],
                    "summary":{"en-US":summary},
                    "current_version":{"version":"1.0","file":{"status":"public","url":"","hash":""}}
                })).unwrap());
            }
        }
        "library" => seed_bookmarks(&mut state),
        "library-empty-private" | "visits-private" => state.browser.private = true,
        "library-empty-folder" => {
            seed_bookmarks(&mut state);
            let folder = state
                .change_bookmarks(|bookmarks| {
                    bookmarks.add_folder(elaris_core::bookmarks::BookmarkId::BAR, "Later", 0)
                })
                .unwrap();
            state.bookmarks.page.open_folder(folder);
        }
        "library-loading" => state.set_bookmarks_ready(false),
        "library-unmatched" => {
            seed_bookmarks(&mut state);
            state.bookmarks.page.search.text = "zzzz".into();
        }
        "library-edit" => {
            seed_bookmarks(&mut state);
            let id = state.bookmarks().links().next().unwrap().id;
            state.edit_bookmark(id, crate::app::BookmarkEditorOrigin::Page);
        }
        "library-selection" => {
            seed_bookmarks(&mut state);
            let bookmarks = state.bookmarks();
            state.bookmarks.page.refresh(
                &bookmarks,
                state.bookmarks_revision(),
                bookmarks.roots()[0],
                "",
            );
            drop(bookmarks);
            state.bookmarks.page.select_all();
        }
        "visits" => seed_history(&mut state),
        "tab-archive" => {
            seed_history(&mut state);
            state.history_page.archive = true;
            for row in &mut state.history_page.page.as_mut().unwrap().entries {
                row.space = Some("Work".into());
            }
        }
        "settings-preview-page" => state.show_settings_category("settings-appearance"),
        "settings-space-theme" => {
            state.show_settings_category("settings-appearance");
            state.set_space_theme(Some(elaris_session::spaces::SpaceTheme::default()));
        }
        "settings-preview-compact" | "settings-preview-empty" => {
            state.set_layout_preset(if key == "settings-preview-compact" {
                elaris_core::settings::LayoutPresetId::Compact
            } else {
                elaris_core::settings::LayoutPresetId::Dynamic
            });
            state.show_settings_category("settings-layout");
        }
        "settings-preview-layout" => {
            state
                .settings
                .set_accent_color(elaris_core::appearance::AccentColor::Purple);
            state.settings.pinned_tabs_grid = true;
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::CompactToolbar);
            state.show_settings_category("settings-layout");
        }
        "settings-preview-sidebar" | "settings-preview-split" => {
            state.show_settings_category("settings-layout");
        }
        "settings-tab-style" | "settings-preview-pinned" => {
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            state.show_settings_category("settings-layout");
        }
        "tab-routing" | "tab-routing-editor" => {
            state.show_settings_category("settings-layout");
            state
                .browser
                .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
                .unwrap();
            state.settings.archive_hours = 24;
            if key == "tab-routing-editor" {
                state.edit_link_route(None, &mut Tx::default());
                state.route_editor.input.replace_text("figma.com");
                state.route_editor.space = "Work".into();
                state.route_editor.scope = ".";
            }
            state.settings.link_routes = vec![
                ("github.com".into(), "Work".into()),
                ("*".into(), String::new()),
            ];
        }
        "visits-empty" => {
            state.history_page.page = Some(elaris_core::history::Page {
                entries: vec![],
                next: None,
                today: String::new(),
                yesterday: String::new(),
                next_midnight: u64::MAX,
            })
        }
        "transfers" => state.downloads_open = true,
        "private" => state.browser.private = true,
        "omnibox-links" => {
            use elaris_core::bookmarks::BookmarkId;
            state
                .change_bookmarks(|bookmarks| {
                    let url = "https://www.youtube.com/watch?v=example&list=design&start_radio=1";
                    bookmarks.add_link(BookmarkId::BAR, url, url, 0)?;
                    bookmarks.add_link(
                        BookmarkId::BAR,
                        "YouTube",
                        "https://www.youtube.com/",
                        1,
                    )?;
                    bookmarks.add_link(
                        BookmarkId::BAR,
                        "Designing for contrast — YouTube",
                        "https://www.youtube.com/watch?v=contrast",
                        2,
                    )?;
                    Ok(())
                })
                .unwrap();
            state.open_omnibox(crate::omnibox::Mode::New);
            state.omnibox.input.replace_text("https://www.youtube.com/");
            state.omnibox.selection_moved = true;
        }
        "commands" | "commands-inline" => {
            if key == "commands-inline" {
                state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
            }
            state.open_omnibox(crate::omnibox::Mode::New);
            state.omnibox.input.insert(">");
            state.omnibox_edited();
            state.omnibox.selection_moved = true;
        }
        "split" => {
            let first = state.browser.active_tab().unwrap().id();
            let second = state.browser.open_tab("elaris://bookmarks").unwrap();
            state.browser.place_split(first, 0);
            state.browser.place_split(second, 1);
        }
        "spaces"
        | "spaces-new"
        | "spaces-new-shared"
        | "spaces-new-icons"
        | "spaces-edit"
        | "spaces-delete"
        | "spaces-delete-shared"
        | "spaces-delete-favourites"
        | "spaces-delete-favourites-few"
        | "spaces-delete-favourites-all"
        | "spaces-swipe"
        | "spaces-pull"
        | "spaces-pull-part" => {
            let home = state.browser.spaces().first();
            let dir = tempfile::tempdir().unwrap();
            let registry = elaris_core::profiles::ProfileRegistry::open(
                elaris_core::paths::Paths::for_profile_root(dir.path()),
            )
            .unwrap();
            let owner = registry.create("Work").unwrap();
            state.profile_directory = registry.list().unwrap();
            state.browser.add_profile(owner, None);
            let work = state
                .browser
                .create_space("Work", Some("blue".into()), None, owner)
                .unwrap();
            let reading = state
                .browser
                .create_space(
                    "Reading",
                    Some("green".into()),
                    None,
                    elaris_core::context::ProfileId::DEFAULT,
                )
                .unwrap();
            state.browser.open_tab("elaris://history").unwrap();
            state.browser.set_space_icon(work, Some("planet".into()));
            state.browser.set_space_icon(reading, Some("flask".into()));
            state.browser.focus_space(work);
            for route in ["elaris://bookmarks", "elaris://downloads", "elaris://about"] {
                state.browser.open_tab(route).unwrap();
            }
            state.browser.focus_space(reading);
            state.browser.open_tab("elaris://settings").unwrap();
            state.browser.focus_space(work);
            let tx = &mut elaris_ui::Tx::default();
            match key {
                "spaces-new" | "spaces-new-shared" | "spaces-new-icons" => {
                    state.open_space_editor(None, tx);
                    if key != "spaces-new-shared" {
                        state.pick_space_profile(None);
                    }
                }
                "spaces-edit" => state.open_space_editor(Some(work), tx),
                "spaces-delete" | "spaces-delete-shared" => {
                    let target = if key == "spaces-delete" { work } else { home };
                    state.browser.focus_space(target);
                    state.open_space_editor(Some(target), tx);
                    state.ask_delete_space(tx);
                }
                "spaces-delete-favourites"
                | "spaces-delete-favourites-few"
                | "spaces-delete-favourites-all" => {
                    state.browser.rename_space(home, "Personal");
                    let sites = [
                        ("https://mail.example/", "Inbox"),
                        ("https://calendar.example/", "Calendar"),
                        ("https://code.example/reviews", "Reviews"),
                        ("https://code.example/issues", "Issues"),
                        ("https://chat.example/", "Chat"),
                        ("https://docs.example/", "Documents"),
                        ("https://music.example/", "Music"),
                        ("https://news.example/", "News"),
                    ];
                    let count = if key.ends_with("few") { 2 } else { sites.len() };
                    for (url, title) in &sites[..count] {
                        state
                            .browser
                            .restore_tab_into(
                                url,
                                title,
                                true,
                                crate::tab::TabSection::Favourite,
                                work,
                                owner,
                            )
                            .unwrap();
                    }
                    state.open_space_editor(Some(work), tx);
                    state.ask_delete_space(tx);
                    if key.ends_with("all") {
                        state.show_all_stranded_favourites(tx);
                    }
                }
                "spaces-swipe" => state.spaces_ui.set_position_for_capture(0.45),
                "spaces-pull" | "spaces-pull-part" => {
                    state.browser.focus_space(reading);
                    let pull = if key == "spaces-pull" { 0.09 } else { 0.05 };
                    state.spaces_ui.set_position_for_capture(pull);
                }
                _ => {}
            }
        }
        "folders" => {
            use crate::tab::TabSection;
            // A pinned folder, an open folder, and a collapsed one that still shows its active tab.
            let docs = state.browser.open_tab("elaris://history").unwrap();
            state
                .browser
                .move_tab_to(docs, TabSection::Pinned, 0)
                .unwrap();
            state.browser.create_folder(&[docs], "Docs").unwrap();
            let reading = [
                state.browser.open_tab("elaris://bookmarks").unwrap(),
                state.browser.open_tab("elaris://about").unwrap(),
            ];
            state.browser.create_folder(&reading, "Reading").unwrap();
            let work = [
                state.browser.open_tab("elaris://settings").unwrap(),
                state.browser.open_tab("elaris://downloads").unwrap(),
            ];
            let folder = state.browser.create_folder(&work, "Work").unwrap();
            state.browser.set_folder_collapsed(folder, true);
            state.browser.activate_tab(work[0]);
        }
        "folders-nested" => {
            use crate::tab::TabSection;
            // An empty pinned folder, three levels of regular folders, and an empty one inside.
            state
                .browser
                .create_empty_folder(TabSection::Pinned, None, "Later")
                .unwrap();
            let research = [
                state.browser.open_tab("elaris://bookmarks").unwrap(),
                state.browser.open_tab("elaris://about").unwrap(),
            ];
            let outer = state.browser.create_folder(&research, "Research").unwrap();
            let papers = state
                .browser
                .create_empty_folder(TabSection::Regular, Some(outer), "Papers")
                .unwrap();
            let drafts = state
                .browser
                .create_empty_folder(TabSection::Regular, Some(papers), "Drafts")
                .unwrap();
            let history = state.browser.open_tab("elaris://history").unwrap();
            state.browser.move_into_folder(&[history], drafts);
            state
                .browser
                .create_empty_folder(TabSection::Regular, Some(papers), "Empty")
                .unwrap();
            state.browser.activate_tab(history);
        }
        "folders-unloaded" => {
            // Unload All slept the folder's pages and closed it; opening it again wakes none.
            let pages = [
                state.browser.open_tab("https://mail.example.org/").unwrap(),
                state.browser.open_tab("https://news.example.com/").unwrap(),
                state.browser.open_tab("https://docs.example.net/").unwrap(),
            ];
            for tab in pages {
                let found = state.browser.tab_mut(tab).unwrap();
                found.asleep = true;
                found.title = found
                    .url
                    .trim_start_matches("https://")
                    .trim_end_matches('/')
                    .into();
            }
            state.browser.create_folder(&pages, "Inbox").unwrap();
            let newtab = state.browser.tabs()[0].id();
            state.browser.activate_tab(newtab);
        }
        "sleeping-tabs"
        | "sleeping-tabs-hover"
        | "sleeping-favourite-hover"
        | "horizontal-sleeping-hover" => seed_sleeping_tabs(&mut state, key),
        "folders-panel" | "folders-search" => {
            // A closed folder with five pages, two of them asleep, used in this order.
            let pages = [
                ("https://docs.example.net/guide", "Getting started guide"),
                ("https://mail.example.org/inbox", "Inbox"),
                ("https://news.example.com/", "Morning news"),
                ("https://docs.example.net/api", "API reference"),
                ("https://board.example.io/sprint", "Sprint board"),
            ]
            .map(|(url, title)| {
                let tab = state.browser.open_tab(url).unwrap();
                state.browser.tab_mut(tab).unwrap().title = title.into();
                tab
            });
            for tab in [pages[2], pages[3]] {
                state.browser.tab_mut(tab).unwrap().asleep = true;
            }
            let folder = state.browser.create_folder(&pages, "Research").unwrap();
            state.browser.set_folder_collapsed(folder, true);
            for tab in [pages[3], pages[2], pages[4], pages[0], pages[1]] {
                state.browser.activate_tab(tab);
            }
            let newtab = state.browser.tabs()[0].id();
            state.browser.activate_tab(newtab);
        }
        "context-menu-tab"
        | "context-menu-other-tab"
        | "context-menu-split"
        | "context-menu-folder"
        | "context-menu-sidebar" => {
            let active = state.browser.open_tab("https://example.com/").unwrap();
            let other = state.browser.open_tab("https://example.org/").unwrap();
            let filed = state.browser.open_tab("https://example.net/").unwrap();
            let folder = state.browser.create_folder(&[filed], "Reading").unwrap();
            state.browser.activate_tab(active);
            if key == "context-menu-split" {
                state.browser.split = crate::browser::split::Split::of(&[active, other], 0.5);
            }
            let point = elaris_ui::PointerPress { x: 60.0, y: 60.0 };
            match key {
                "context-menu-folder" => state.open_folder_menu(folder, point),
                "context-menu-sidebar" => state.open_context_menu(None, point),
                "context-menu-other-tab" => state.open_context_menu(Some(other), point),
                _ => state.open_context_menu(Some(active), point),
            }
        }
        "split-menu" | "split-drag" | "split-undo" => {
            use crate::browser::split::{PaneDrop, Split};
            let first = state.browser.active_tab().unwrap().id();
            let second = state.browser.open_tab("elaris://bookmarks").unwrap();
            let third = state.browser.open_tab("elaris://history").unwrap();
            state.set_split_view_limit(3);
            state.browser.split = Split::of(&[first, second, third], 0.5);
            state.browser.activate_tab(second);
            match key {
                "split-menu" => state.pane_menu = Some(second),
                "split-drag" => {
                    state.pane_drag = Some(crate::ui::viewport::PaneDrag {
                        from: 2,
                        tab: third,
                        target: Some((0, PaneDrop::Before)),
                        onto: Some(first),
                    });
                    state.pane_drag_card.set([300.0, 500.0]);
                }
                _ => {
                    let toast = crate::toast::Toast::new("Removed from split")
                        .icon(&crate::ui::icons::SPLIT_VIEW)
                        .action("Undo", |_, _| {});
                    state.toasts.show(&mut elaris_ui::Tx::default(), toast);
                }
            }
        }
        "folders-split" => {
            use crate::browser::split::{MAX_PANES, Split};
            use crate::tab::TabSection;
            // A three-pane split with a row below, inside a subfolder, beside an empty folder.
            let tabs = [
                state.browser.open_tab("elaris://bookmarks").unwrap(),
                state.browser.open_tab("elaris://history").unwrap(),
                state.browser.open_tab("elaris://about").unwrap(),
            ];
            let outer = state.browser.create_folder(&tabs, "Project").unwrap();
            let inner = state
                .browser
                .create_empty_folder(TabSection::Regular, Some(outer), "Side by side")
                .unwrap();
            state.browser.move_into_folder(&tabs, inner);
            state
                .browser
                .create_empty_folder(TabSection::Regular, None, "Later")
                .unwrap();
            state.set_split_view_limit(3);
            let mut split = Split::of(&tabs, 0.5).unwrap();
            let mut rows = [0; MAX_PANES];
            rows[2] = 1;
            split.rows = Some(rows);
            state.browser.split = Some(split);
            state.browser.activate_tab(tabs[1]);
        }
        "tab-name-card" => {
            // A favourite shows only its icon, so its name field opens in a card under it.
            let tab = state.browser.open_tab("elaris://history").unwrap();
            state
                .browser
                .move_tab_to(tab, crate::tab::TabSection::Favourite, 0)
                .unwrap();
            state.start_tab_rename(tab, &mut elaris_ui::Tx::default());
        }
        "folders-style" => {
            use crate::tab::TabSection;
            use elaris_session::folder_style::{FolderColor, FolderIcon};
            // Each mix of icon and colour, nested, with the picker open on the coloured folder.
            let mail = state.browser.open_tab("elaris://history").unwrap();
            state
                .browser
                .move_tab_to(mail, TabSection::Pinned, 0)
                .unwrap();
            let pinned = state.browser.create_folder(&[mail], "Inbox").unwrap();
            state
                .browser
                .set_folder_icon(pinned, Some(FolderIcon::Home));
            let work = [
                state.browser.open_tab("elaris://bookmarks").unwrap(),
                state.browser.open_tab("elaris://about").unwrap(),
            ];
            let outer = state.browser.create_folder(&work, "Work").unwrap();
            state.browser.set_folder_icon(outer, Some(FolderIcon::Work));
            state
                .browser
                .set_folder_color(outer, Some(FolderColor::Blue));
            let dev = state
                .browser
                .create_empty_folder(TabSection::Regular, Some(outer), "Dev")
                .unwrap();
            state.browser.set_folder_color(dev, Some(FolderColor::Teal));
            state
                .browser
                .create_empty_folder(TabSection::Regular, None, "Later")
                .unwrap();
            state.folder_style_picker = Some((dev, elaris_ui::PointerPress { x: 140.0, y: 160.0 }));
        }
        "split-picker" => {
            let first = state.browser.active_tab().unwrap().id();
            state.browser.open_tab("elaris://bookmarks").unwrap();
            state.browser.open_tab("elaris://history").unwrap();
            state.browser.activate_tab(first);
            state.begin_split_picker(first, 1);
        }
        "search-results" => state.settings_search.text = "tab".into(),
        "empty-results" => state.settings_search.text = "zzzz".into(),
        "sites-unmatched" => {
            state.show_settings_category("settings-sites");
            state
                .settings
                .site_zoom
                .insert("https://example.com".into(), 125);
            state.site_filter.text = "zzzz".into();
        }
        "keyboard-unmatched" => {
            state.show_settings_category("settings-keyboard");
            state.shortcut_filter.text = "zzzz".into();
        }
        key if key.starts_with("tooltip-") => {
            state.show_settings_category("settings-general");
            if key.ends_with("-space") {
                state.set_space_theme(Some(elaris_session::spaces::SpaceTheme {
                    colors: [elaris_session::spaces::ThemePoint {
                        hue: 150,
                        saturation: 100,
                    }; 3],
                    intensity: 80,
                    ..Default::default()
                }));
            }
        }
        _ => state.show_settings_category(key),
    }
    state
}

/// Transfers in every state, with long names and a failure, as the Downloads page meets them.
fn seed_downloads(state: &AppState) {
    use elaris_core::downloads::{Download, DownloadId, Request, Status};
    const MB: u64 = 1 << 20;
    for (name, status, done, total, error) in [
        (
            "Quarterly report 2026 — final draft for the board meeting (v3).pdf",
            Status::Completed,
            4 * MB,
            Some(4 * MB),
            None,
        ),
        (
            concat!("elaris-", env!("ELARIS_BUILD_VERSION"), "-macos-arm64.dmg"),
            Status::Downloading,
            61 * MB,
            Some(148 * MB),
            None,
        ),
        (
            "dataset-export.csv",
            Status::Downloading,
            12 * MB,
            None,
            None,
        ),
        (
            "holiday-photos.zip",
            Status::Paused,
            310 * MB,
            Some(900 * MB),
            None,
        ),
        (
            "invoice-2026-11.pdf",
            Status::Failed,
            0,
            Some(MB / 2),
            Some("The server closed the connection."),
        ),
        (
            "notes.txt",
            Status::Completed,
            3 * 1024,
            Some(3 * 1024),
            None,
        ),
        (
            "screenshot-2026-12-13.png",
            Status::Completed,
            2 * MB,
            Some(2 * MB),
            None,
        ),
    ] {
        let url = format!("https://files.example.com/{name}");
        let mut download = Download::pending(
            DownloadId::next().unwrap(),
            &Request::new(&url),
            url.clone(),
        );
        download.filename = name.into();
        download.status = status;
        download.bytes_downloaded = done;
        download.total_bytes = total;
        download.error = error.map(str::to_owned);
        download.destination = Some(format!("/Users/me/Downloads/{name}").into());
        state.browser.seed_download(download);
    }
}

fn seed_bookmarks(state: &mut AppState) {
    use elaris_core::bookmarks::BookmarkId;
    state
        .change_bookmarks(|bookmarks| {
            let work = bookmarks.add_folder(BookmarkId::BAR, "Work", 0)?;
            for (index, (title, url)) in [
                ("Linear — Elaris", "https://linear.app/elaris"),
                ("GitHub — obliqueco/elaris", "https://github.com/obliqueco/elaris"),
                ("Design review notes", "https://docs.example.com/design-review"),
            ]
            .into_iter()
            .enumerate()
            {
                bookmarks.add_link(work, title, url, index as u64)?;
            }
            for (index, (title, url)) in [
                ("The Rust Programming Language", "https://doc.rust-lang.org/book/"),
                ("Ladybird Browser", "https://ladybird.org"),
                ("A very long bookmark title that keeps going to check that truncation behaves in a narrow window", "https://example.com/a/very/long/path/that/also/keeps/going"),
                ("MDN Web Docs", "https://developer.mozilla.org"),
            ]
            .into_iter()
            .enumerate()
            {
                bookmarks.add_link(BookmarkId::BAR, title, url, index as u64)?;
            }
            Ok(())
        })
        .unwrap();
}

fn seed_extensions(state: &mut AppState, key: &str) {
    use elaris::ladybird::{ExtensionPermissions, ExtensionPrompt, ExtensionPromptKind};
    let extension = |id: &str, name: &str, version: &str| elaris::ladybird::InstalledExtension {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        enabled: true,
        copyable: true,
        loaded: true,
        update_pending: false,
        removal_pending: false,
        has_options: true,
        private_browsing_allowed: false,
        private_browsing_refused: false,
        load_error: None,
        can_review: false,
        permissions: Some(vec![
            ExtensionPermissions {
                heading: "Websites".into(),
                lines: vec!["Read and change every website you visit".into()],
            },
            ExtensionPermissions {
                heading: "Browser and data".into(),
                lines: vec!["See your open tabs".into(), "Save its own data".into()],
            },
        ]),
    };
    let mut disabled = extension("notes@example.com", "Page Notes", "0.9.2");
    disabled.enabled = false;
    disabled.copyable = false;
    disabled.loaded = false;
    let mut stuck = extension(
        "theme@example.com",
        "Dark Reader With A Very Long Name That Keeps Going",
        "4.9.118",
    );
    stuck.update_pending = true;
    stuck.has_options = false;
    stuck.permissions = None;
    state.extensions_page.list = Some(vec![
        extension(
            "bitwarden@example.com",
            "Bitwarden Password Manager",
            "2026.11.1",
        ),
        disabled,
        stuck,
    ]);
    let pixels = (0..32)
        .flat_map(|y| {
            (0..32).flat_map(move |x| {
                if (x - 16_i32).pow(2) + (y - 16_i32).pow(2) < 200 {
                    [38, 104, 230, 255]
                } else {
                    [0, 0, 0, 0]
                }
            })
        })
        .collect();
    state.extensions_page.installed_icons =
        Some(std::sync::Arc::new(std::collections::HashMap::from([(
            "bitwarden@example.com".into(),
            elaris_ui::Pixels::from_rgba(32, 32, pixels),
        )])));
    state
        .extensions_page
        .expanded
        .insert("bitwarden@example.com".into());
    if matches!(key, "page-extensions-list" | "page-extensions-filter") {
        state.extensions_page.expanded.clear();
        state.set_address_pin("bitwarden@example.com", "Bitwarden Password Manager", true);
        let mut reader = extension("reader@example.com", "Reader View", "3.2");
        reader.private_browsing_allowed = true;
        let mut review = extension("focus@example.com", "Focus Mode", "1.2");
        review.loaded = false;
        review.can_review = true;
        state
            .extensions_page
            .list
            .as_mut()
            .unwrap()
            .extend([reader, review]);
        if key == "page-extensions-filter" {
            state.extensions_page.filter = crate::app::ExtensionFilter::Attention;
            state.open_keyed_dropdown("extensions-filter");
        }
    }
    if key == "page-extensions-removal" {
        state.extensions_page.removing = Some("bitwarden@example.com".into());
    }
    if key == "page-extensions-install" {
        let id = state.browser.active_tab().expect("a tab").id();
        state.browser.page_mut(id).expect("the tab").extension_prompt = Some(ExtensionPrompt {
            token: 1,
            kind: ExtensionPromptKind::Install,
            message: "Add \u{201c}Page Notes\u{201d}?\nVersion 0.9.2\n\nIt can:\n\nWebsites\n\u{2022} Read and change every website you visit\n\nOther\n\u{2022} Save its own data\n\nLadybird can\u{2019}t verify this extension. Add it only if you trust its source.".into(),
        });
    }
}

/// A browser process, two sites (one shared by two tabs) and a spare, as the engine reports them.
fn seed_processes(state: &mut AppState) {
    use elaris_core::processes::{Overview, Process, ProcessTab};
    let process = |id: u64, kind: &str, site: &str, cpu: f64, mib: u64| Process {
        id,
        pid: 4000 + id as i64,
        kind: kind.into(),
        private: false,
        title: None,
        site: site.into(),
        owner: None,
        cpu,
        memory: mib * 1024 * 1024,
        spare: false,
        tabs: Vec::new(),
        frames: Vec::new(),
        contexts: Vec::new(),
    };
    let tab = state.browser.active_tab().unwrap().id();
    let mut mail = process(2, "WebContent", "mail.example.com", 3.2, 412);
    mail.tabs = vec![ProcessTab {
        view: tab.raw(),
        title: "Inbox (3) — Mail".into(),
    }];
    let mut spare = process(5, "WebContent", "", 0.0, 38);
    spare.spare = true;
    state.task_manager.overview = Some(Overview::new(vec![
        process(1, "Browser", "", 1.4, 186),
        process(3, "WebContent", "doc.rust-lang.org", 0.4, 96),
        process(4, "RequestServer", "", 0.1, 44),
        mail,
        spare,
    ]));
}

fn seed_history(state: &mut AppState) {
    use elaris_core::history::{Entry, Page, PageEntry};
    let entries = [
        (
            "2026-12-13",
            "14:32",
            "Elaris — a fast, private browser",
            "https://elaris.example/",
        ),
        (
            "2026-12-13",
            "13:05",
            "The Rust Programming Language",
            "https://doc.rust-lang.org/book/",
        ),
        (
            "2026-12-13",
            "09:12",
            "Inbox (3) — Mail",
            "https://mail.example.com/u/0/#inbox",
        ),
        (
            "2026-12-12",
            "21:48",
            "Weather in Edinburgh this week",
            "https://weather.example.com/edinburgh",
        ),
        (
            "2026-12-12",
            "17:20",
            "How to pack a suitcase — a very long article title that should truncate cleanly",
            "https://blog.example.org/packing",
        ),
        (
            "2026-12-07",
            "11:02",
            "Ladybird Browser",
            "https://ladybird.org",
        ),
    ];
    state.history_page.page = Some(Page {
        entries: entries
            .into_iter()
            .enumerate()
            .map(|(index, (date, time, title, url))| PageEntry {
                space: None,
                entry: Entry {
                    url: url.into(),
                    title: title.into(),
                    last_visited: 1_800_000_000_000_000 - index as i64 * 3_600_000_000,
                    visit_count: 1 + index as u64,
                },
                date: date.into(),
                time: time.into(),
            })
            .collect(),
        next: None,
        today: "2026-12-13".into(),
        yesterday: "2026-12-12".into(),
        next_midnight: u64::MAX,
    });
}

/// Opens the "Research" folder's panel by resting the pointer on it, then for the search shot
/// clicks its field and types a query.
fn open_folder_panel(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    let Some(folder) = runtime
        .state
        .browser
        .folders()
        .iter()
        .find(|folder| folder.name == "Research")
        .map(|folder| folder.id)
    else {
        return;
    };
    let ([x, y, w, h], _) = runtime
        .presented(&format!("folder-{}", folder.raw()))
        .unwrap();
    runtime.pointer_move(x + w / 2.0, y + h / 2.0);
    settle_folder_panel(runtime);
    if key == "folders-search"
        && let Some(([x, y, w, h], _)) = runtime.presented("folder-panel-input")
    {
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.016);
        runtime.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Text("docs".into()),
            mods: elaris_ui::Mods::default(),
        });
        settle_folder_panel(runtime);
    }
}

fn settle_folder_panel(runtime: &mut elaris_ui::Runtime<AppState>) {
    for _ in 0..60 {
        runtime.frame(0.016);
        // Only the panel's poll: the app's would open the new tab's address field.
        runtime.update(|state, tx| {
            crate::ui::poll_folder_panel(state, tx.clock(), tx);
        });
    }
}
