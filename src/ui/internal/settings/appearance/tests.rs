// SPDX-License-Identifier: GPL-3.0-only

use crate::tab::TabSection;
use elaris_core::context::ProfileId;
use elaris_session::spaces::SpaceTheme;
use elaris_ui::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::AppState;

fn appearance(width: f32, dark: bool) -> Runtime<AppState> {
    let state = AppState::new_in(
        &crate::profiles::ProfileShared::detached(),
        Some("elaris://settings/appearance"),
    );
    let mut ui = Runtime::new(state, crate::ui::view, (width, 1200.0), Env::new(dark, 1.0));
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    ui
}

fn rect(ui: &Runtime<AppState>, key: &str) -> [f32; 4] {
    ui.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

fn click(ui: &mut Runtime<AppState>, key: &str) {
    click_rect(ui, rect(ui, key));
}

fn switch_rect(ui: &Runtime<AppState>, label: &str) -> [f32; 4] {
    ui.elements()
        .into_iter()
        .find(|e| e.role == "switch" && e.label.as_deref() == Some(label) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {label}"))
        .rect
}

fn click_switch(ui: &mut Runtime<AppState>, label: &str) {
    click_rect(ui, switch_rect(ui, label));
}

fn click_rect(ui: &mut Runtime<AppState>, [x, y, w, h]: [f32; 4]) {
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.016);
    ui.frame(0.016);
}

fn press(ui: &mut Runtime<AppState>, key: Key) {
    ui.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    ui.frame(0.016);
}

#[test]
fn split_material_sliders_keep_their_frames_and_edit_independent_values() {
    let mut ui = appearance(1920.0, true);
    ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    ui.update(|state, _| {
        state.settings.glass_enabled = true;
        state.settings.grain_enabled = true;
        let other = state.browser.open_tab("elaris://bookmarks").unwrap();
        state.place_split_tab(other, 0);
    });
    for _ in 0..5 {
        ui.frame(0.016);
    }
    let frames =
        |ui: &Runtime<AppState>| ["transparency-slider", "grain-slider"].map(|key| rect(ui, key));
    let before = frames(&ui);
    for [x, _, w, h] in before {
        assert!(x > 960.0);
        assert_eq!(
            [w, h],
            [super::theme::PAGE_CONTROL_WIDTH, super::SLIDER_HEIGHT]
        );
    }
    click(&mut ui, "grain-slider");
    press(&mut ui, Key::Right);
    assert_eq!(ui.state.settings.grain, 51);
    click(&mut ui, "transparency-slider");
    press(&mut ui, Key::PageUp);
    assert_eq!(ui.state.settings.tint_opacity, 40);
    assert_eq!(ui.state.settings.grain, 51);
    assert_eq!(frames(&ui), before);
}

#[test]
fn material_slider_endpoints_preserve_the_inverse_tint() {
    let mut ui = appearance(1280.0, false);
    ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    ui.update(|state, _| state.settings.glass_enabled = true);
    ui.frame(0.016);
    click(&mut ui, "transparency-slider");
    press(&mut ui, Key::End);
    assert_eq!(ui.state.settings.tint_opacity, 0);
    press(&mut ui, Key::Home);
    assert_eq!(ui.state.settings.tint_opacity, 100);
}

#[cfg(elaris_ui = "linux")]
#[test]
fn glass_controls_and_search_follow_compositor_support_without_losing_settings() {
    use super::super::{CATEGORIES, search::search};

    let mut ui = appearance(1280.0, false);
    ui.update(|state, _| {
        state.settings.glass_enabled = true;
        state.settings.tint_opacity = 35;
        state.settings.grain_enabled = true;
    });
    for supported in [false, true, false, true] {
        ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, supported);
        ui.frame(0.016);
        ui.frame(0.016);
        for (query, key) in [
            ("blur", "setting-glass"),
            ("transparency", "setting-glass-transparency"),
        ] {
            assert_eq!(ui.find(key).is_some(), supported, "{key}");
            let hits = search(query, &ui.state, CATEGORIES);
            assert_eq!(
                hits.iter().any(|hit| hit.target == key),
                supported,
                "{query}"
            );
        }
        assert!(ui.find("grain-slider").is_some());
        assert!(ui.state.settings.glass_enabled);
        assert_eq!(ui.state.settings.tint_opacity, 35);
    }
    ui.update(|state, _| state.settings.glass_enabled = false);
    ui.frame(0.016);
    assert!(ui.find("setting-glass").is_some());
    assert!(ui.find("transparency-slider").is_none());
}

#[test]
fn customize_describes_the_colours_shown_in_settings() {
    use super::super::{CATEGORIES, search::search};
    use crate::ui::customize::preset;
    use elaris_session::spaces::ThemeMode;

    let mut ui = appearance(1280., false);
    let hits = search("blue", &ui.state, CATEGORIES);
    assert!(hits.iter().any(|hit| hit.target == "setting-space-colours"));
    let check = |ui: &mut Runtime<AppState>, expected: &str| {
        ui.frame(0.016);
        let tree = ui.accessibility_tree();
        let (_, button) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.author_id() == Some("space-colours-customize"))
            .unwrap();
        assert!(button.description().unwrap().contains(expected));
    };
    #[cfg(target_os = "linux")]
    {
        ui.update(|state, _| state.settings.desktop_accent = Some([12, 34, 56]));
        check(&mut ui, "desktop accent");
    }
    let space = ui.state.browser.active_space();
    ui.update(|state, _| {
        state.browser.set_space_color(space, Some("pink".into()));
        state.set_space_theme(themed(30, true));
    });
    check(&mut ui, "Pink accent");
    let mut mix = preset(0, ThemeMode::Auto);
    mix.colors[1].hue = 101;
    ui.update(|state, _| state.set_space_theme(Some(mix)));
    check(&mut ui, "Cloud");
    mix.count = 2;
    ui.update(|state, _| state.set_space_theme(Some(mix)));
    check(&mut ui, "custom mix");
}

#[test]
fn appearance_offers_space_colours_and_glass_without_an_accent_or_themes() {
    for width in [720., 1280.] {
        let mut ui = appearance(width, false);
        ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
        ui.frame(0.016);
        assert!(ui.find("setting-glass").is_some());
        assert!(ui.find("setting-space-colours").is_some());
        if width > 1000. {
            let space = ui.state.browser.active_space();
            assert!(ui.find("space-accent-remove").is_none());
            // An accent picked before this row can still be removed.
            ui.update(|state, _| state.browser.set_space_color(space, Some("pink".into())));
            // The Space's own colours, or the page's, are drawn instead of it.
            ui.update(|state, _| state.set_space_theme(Some(SpaceTheme::default())));
            ui.frame(0.016);
            assert!(ui.find("space-accent-remove").is_none());
            ui.update(|state, _| {
                state.set_space_theme(None);
                state.settings.webpage_themes = true;
            });
            ui.frame(0.016);
            assert!(ui.find("space-accent-remove").is_none());
            ui.update(|state, _| state.settings.webpage_themes = false);
            ui.frame(0.016);
            click(&mut ui, "space-accent-remove");
            assert_eq!(ui.state.browser.spaces().get(space).unwrap().color, None);
            assert!(ui.state.customize.is_none());
            click(&mut ui, "space-colours-customize");
            assert!(ui.state.customize.is_some());
        }
        for key in [
            "setting-accent-colour",
            "setting-theme",
            "setting-theme-file",
            "setting-window-colour",
            "customize-square",
        ] {
            assert!(ui.find(key).is_none(), "{key}");
        }
    }
}

fn themed(noise: u8, noise_only: bool) -> Option<SpaceTheme> {
    Some(SpaceTheme {
        noise,
        noise_only,
        ..SpaceTheme::default()
    })
}

#[test]
fn grain_controls_edit_the_active_spaces_own_grain() {
    for noise_only in [false, true] {
        let mut ui = appearance(1280.0, true);
        ui.update(|state, _| {
            state.settings.grain_enabled = true;
            state.settings.grain = 52;
            state.set_space_theme(themed(30, noise_only));
        });
        ui.frame(0.016);
        assert_eq!(ui.state.space_grain(), (true, 30));

        click(&mut ui, "grain-slider");
        assert_eq!(ui.state.space_theme(), themed(50, noise_only));
        press(&mut ui, Key::Right);
        assert_eq!(ui.state.space_theme(), themed(51, noise_only));

        // Off is 0%, where the dial shows it too, and on brings the strength back.
        click_switch(&mut ui, "Grain");
        assert_eq!(ui.state.space_theme(), themed(0, noise_only));
        click_switch(&mut ui, "Grain");
        assert_eq!(ui.state.space_theme(), themed(51, noise_only));

        // Reaching 0% keeps the slider under the pointer.
        click(&mut ui, "grain-slider");
        press(&mut ui, Key::Home);
        assert_eq!(ui.state.space_grain(), (false, 0));
        press(&mut ui, Key::Right);
        assert_eq!(ui.state.space_theme(), themed(1, noise_only));

        assert!(ui.state.settings.grain_enabled);
        assert_eq!(ui.state.settings.grain, 52);
    }
}

#[test]
fn each_space_remembers_its_own_grain() {
    let mut state = AppState::new(None);
    let first = state.browser.active_space();
    state.set_space_theme(themed(70, false));
    state.set_space_grain_enabled(false);

    let second = state
        .browser
        .create_space("Second", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.browser.focus_space(second);
    assert_eq!(state.browser.active_space(), second);
    state.set_space_theme(themed(20, false));
    state.set_space_grain_enabled(false);
    state.set_space_grain_enabled(true);
    assert_eq!(state.space_grain(), (true, 20));

    // Previewing another strength, then cancelling, keeps the one to bring back.
    state.set_space_grain_enabled(false);
    state.open_customize();
    state.apply_customize(crate::ui::customize::Change::Noise(60));
    state.apply_customize(crate::ui::customize::Change::Cancel);
    assert_eq!(state.space_grain(), (false, 0));
    state.set_space_grain_enabled(true);
    assert_eq!(state.space_grain(), (true, 20));

    // A space whose grain was never turned off here starts from the profile's strength.
    let third = state
        .browser
        .create_space("Third", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.browser.focus_space(third);
    for (profile, expected) in [(45, 45), (0, SpaceTheme::default().noise)] {
        state.set_space_theme(themed(0, false));
        state.settings.grain = profile;
        state.set_space_grain_enabled(true);
        assert_eq!(state.space_grain(), (true, expected));
    }

    state.browser.focus_space(first);
    assert_eq!(state.space_grain(), (false, 0));
    state.set_space_grain_enabled(true);
    assert_eq!(state.space_grain(), (true, 70));
}

#[test]
fn customize_and_appearance_share_a_themed_spaces_grain() {
    use crate::ui::customize::Change;

    let mut state = AppState::new(None);
    state.set_space_theme(themed(10, false));
    state.open_customize();
    state.apply_customize(Change::Noise(64));
    assert_eq!(state.space_grain(), (true, 64));

    // Neither Escape nor the mixer's older copy may undo the edit made in Appearance.
    state.grain_owner().set_grain(&mut state, 35);
    state.apply_customize(Change::Cancel);
    assert_eq!(state.space_theme(), themed(35, false));
    state.open_customize();
    assert_eq!(state.customize.unwrap().mixer.theme, themed(35, false));
}

#[test]
fn grain_stays_the_profiles_without_a_space_theme_or_with_webpage_themes() {
    use crate::engine::TabUpdate;

    let mut state = AppState::new(Some("https://one.example/"));
    let tab = state.browser.active_tab().unwrap().id();
    let grain = |state: &mut AppState, strength| {
        state.set_space_grain_enabled(false);
        assert!(!state.settings.grain_enabled);
        state.set_space_grain_enabled(true);
        state.grain_owner().set_grain(state, strength);
        assert!(state.settings.grain_enabled);
        assert_eq!(state.settings.grain, strength);
    };
    grain(&mut state, 33);
    assert_eq!(state.space_theme(), None);

    let saved = themed(12, false);
    state.set_space_theme(saved);
    state
        .browser
        .tab_mut(tab)
        .unwrap()
        .update(TabUpdate::ThemeColor(Some([0, 0, 255])));
    state.set_webpage_themes(true);
    assert!(state.space_theme().is_some());
    grain(&mut state, 44);
    assert!(!(super::SPACE_THEME.visible)(&state));
    state.set_webpage_themes(false);
    assert_eq!(state.space_theme(), saved);
}

#[test]
fn a_removed_grain_owner_cannot_restore_a_theme_or_write_the_profile() {
    let mut state = AppState::new(None);
    state.set_space_theme(themed(70, false));
    let owner = state.grain_owner();
    let profile = state.settings.grain;
    state.set_space_theme(None);
    owner.set_grain(&mut state, 70);
    assert_eq!(state.space_theme(), None);
    assert_eq!(state.settings.grain, profile);
}

#[test]
fn switching_spaces_cancels_grain_on_the_original_owner() {
    use crate::shortcuts::{Shortcut, dispatch};

    for theme in [themed(70, false), None] {
        let mut ui = appearance(1280.0, true);
        let first = ui.state.browser.active_space();
        ui.update(|state, _| {
            state.settings.grain_enabled = true;
            state.settings.grain = if theme.is_some() { 52 } else { 70 };
            state.set_space_theme(theme);
            let second = state
                .browser
                .create_space("Second", None, None, ProfileId::DEFAULT)
                .unwrap();
            state.browser.set_space_theme(second, themed(20, true));
        });
        ui.frame(0.016);
        let profile = ui.state.settings.grain;
        let [x, y, _, h] = rect(&ui, "grain-slider");
        let x = x + super::SLIDER_KNOB / 2.0 + super::SLIDER_TRAVEL * 0.4;
        ui.pointer_move(x, y + h / 2.0);
        ui.pointer_down(x, y + h / 2.0);
        ui.frame(0.016);
        assert_eq!(ui.state.space_grain(), (true, 40));

        ui.update(|state, tx| dispatch(state, Shortcut::NextSpace, tx));
        ui.frame(0.016);
        ui.frame(0.016);
        ui.pointer_up(x, y + h / 2.0);
        ui.frame(0.016);
        assert_eq!(ui.state.space_theme(), themed(20, true));
        assert_eq!(ui.state.browser.spaces().get(first).unwrap().theme, theme);
        assert_eq!(ui.state.settings.grain, profile);
    }
}

#[test]
fn cancelling_a_grain_drag_keeps_the_strength_to_turn_back_on_at() {
    let mut ui = appearance(1280.0, true);
    ui.update(|state, _| {
        state.set_space_theme(themed(70, false));
        state.set_space_grain_enabled(false);
    });
    ui.frame(0.016);
    let [x, y, w, h] = rect(&ui, "grain-slider");
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.frame(0.016);
    assert_eq!(ui.state.space_grain(), (true, 50));
    press(&mut ui, Key::Escape);
    ui.pointer_up(x + w / 2.0, y + h / 2.0);
    ui.frame(0.016);
    assert_eq!(ui.state.space_grain(), (false, 0));
    ui.update(|state, _| state.set_space_grain_enabled(true));
    assert_eq!(ui.state.space_grain(), (true, 70));
}

fn themed_glass() -> Runtime<AppState> {
    let mut ui = appearance(1280.0, true);
    ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    ui.update(|state, _| {
        state.settings.glass_enabled = false;
        state.settings.tint_opacity = 20;
        state.set_space_theme(themed(24, false));
    });
    ui.frame(0.016);
    ui.frame(0.016);
    ui
}

fn alpha(ui: &Runtime<AppState>) -> f32 {
    crate::ui::theme::for_window(&ui.state, true).window.a
}

#[test]
fn transparency_and_glass_change_a_themed_spaces_window() {
    let mut ui = themed_glass();
    let mut other = ui.state.browser.active_space();
    ui.update(|state, _| {
        other = state
            .browser
            .create_space("Second", None, None, ProfileId::DEFAULT)
            .unwrap();
        state.browser.set_space_theme(other, themed(24, false));
    });
    click(&mut ui, "transparency-slider");
    let mut last = 1.0;
    for (key, transparency) in [(Key::Home, 0), (Key::Right, 1), (Key::End, 100)] {
        press(&mut ui, key);
        assert_eq!(ui.state.glass_owner().transparency(&ui.state), transparency);
        assert!(alpha(&ui) < last, "{transparency}");
        last = alpha(&ui);
    }
    assert!(last < 0.2, "{last}");

    let clear = ui.state.space_theme().unwrap();
    click_switch(&mut ui, "Glass");
    assert_eq!(alpha(&ui), 1.0);
    assert!(ui.find("transparency-slider").is_none());
    click_switch(&mut ui, "Glass");
    assert_eq!(alpha(&ui), last);
    assert_eq!(ui.state.space_theme(), Some(clear));

    // Neither the profile nor another space follows.
    assert!(!ui.state.settings.glass_enabled);
    assert_eq!(ui.state.settings.tint_opacity, 20);
    let other = ui.state.browser.spaces().get(other).unwrap();
    assert_eq!(other.theme, themed(24, false));
}

#[test]
fn grain_and_glass_switches_leave_each_other_alone() {
    let mut ui = themed_glass();
    let look = |ui: &Runtime<AppState>| {
        let mix = ui.state.space_theme().unwrap();
        (mix.noise, mix.glass, mix.intensity)
    };
    assert_eq!(look(&ui), (24, true, 68));
    click_switch(&mut ui, "Grain");
    assert_eq!(look(&ui), (0, true, 68));
    click_switch(&mut ui, "Glass");
    assert_eq!(look(&ui), (0, false, 68));
    // Grain comes back at its own strength, on a solid window and on glass.
    click_switch(&mut ui, "Grain");
    assert_eq!(look(&ui), (24, false, 68));
    click_switch(&mut ui, "Grain");
    click_switch(&mut ui, "Glass");
    click(&mut ui, "transparency-slider");
    assert_eq!(look(&ui), (0, true, 50));
    click_switch(&mut ui, "Grain");
    assert_eq!(look(&ui), (24, true, 50));
    click(&mut ui, "grain-slider");
    assert_eq!(look(&ui), (50, true, 50));
}

#[test]
fn a_switch_dragged_while_changing_space_leaves_both_spaces_alone() {
    use crate::shortcuts::{Shortcut, dispatch};

    for (name, redraw_before_release) in [
        ("Glass", false),
        ("Glass", true),
        ("Grain", false),
        ("Grain", true),
    ] {
        let mut ui = themed_glass();
        let first = ui.state.browser.active_space();
        ui.update(|state, _| {
            let second = state
                .browser
                .create_space("Second", None, None, ProfileId::DEFAULT)
                .unwrap();
            state.browser.set_space_theme(second, themed(20, false));
            // Favourites are shared, so this page stays under the pointer in both spaces.
            let settings = state.browser.active_tab().unwrap().id();
            state
                .browser
                .move_tab_to(settings, TabSection::Favourite, 0)
                .unwrap();
            state.browser.focus_space(second);
            state.browser.activate_tab(settings);
            state.browser.focus_space(first);
        });
        ui.frame(0.016);
        ui.frame(0.016);
        let [x, y, w, h] = switch_rect(&ui, name);
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_move(x - w, y);
        ui.frame(0.016);
        ui.update(|state, tx| dispatch(state, Shortcut::NextSpace, tx));
        if redraw_before_release {
            ui.frame(0.016);
            ui.frame(0.016);
            switch_rect(&ui, name);
        }
        assert_ne!(ui.state.browser.active_space(), first);
        ui.pointer_up(x - w, y);
        ui.frame(0.016);
        let first = ui.state.browser.spaces().get(first).unwrap().theme;
        let case = format!("{name}, redraw_before_release={redraw_before_release}");
        assert_eq!(first, themed(24, false), "{case}");
        assert_eq!(ui.state.space_theme(), themed(20, false), "{case}");
    }
}

#[test]
fn a_grain_only_theme_leaves_glass_to_the_profile() {
    let mut ui = themed_glass();
    ui.update(|state, _| state.set_space_theme(themed(24, true)));
    ui.frame(0.016);
    click_switch(&mut ui, "Glass");
    assert!(ui.state.settings.glass_enabled);
    click(&mut ui, "transparency-slider");
    press(&mut ui, Key::End);
    assert_eq!(ui.state.settings.tint_opacity, 0);
    assert_eq!(ui.state.space_theme(), themed(24, true));
}

#[test]
fn customize_and_appearance_share_a_themed_spaces_transparency() {
    use crate::ui::customize::Change;

    let mut state = AppState::new(None);
    let shown = |state: &AppState| state.glass_owner().transparency(state);
    state.set_space_theme(themed(24, false));
    state.open_customize();
    for strength in [0, 35, 100] {
        state.apply_customize(Change::Intensity(strength));
        assert_eq!(shown(&state), 100 - strength);
    }
    state.apply_customize(Change::Cancel);
    assert_eq!(state.space_theme(), themed(24, false));

    // An edit made in Appearance shows in Customize, and its older copy can't undo it.
    state.open_customize();
    state.glass_owner().set_transparency(&mut state, 58);
    state.apply_customize(Change::Cancel);
    state.open_customize();
    let intensity = |state: &AppState| state.customize.unwrap().mixer.theme.unwrap().intensity;
    assert_eq!((shown(&state), intensity(&state)), (58, 42));

    // Picking other colours keeps glass off.
    state.glass_owner().set_glass(&mut state, false);
    state.open_customize();
    state.apply_customize(Change::Preset(1));
    let solid = state.space_theme();
    assert!(!solid.unwrap().glass);

    // The slider brings it back, and Escape returns to the solid look.
    state.apply_customize(Change::Close);
    state.open_customize();
    state.apply_customize(Change::Intensity(30));
    assert!(state.space_theme().unwrap().glass);
    assert_eq!(shown(&state), 70);
    state.apply_customize(Change::Cancel);
    assert_eq!(state.space_theme(), solid);
}

#[test]
fn a_themed_transparency_drag_is_cancelled_on_its_own_space() {
    use crate::shortcuts::{Shortcut, dispatch};

    for switch in [false, true] {
        let mut ui = themed_glass();
        let first = ui.state.browser.active_space();
        ui.update(|state, _| {
            let second = state
                .browser
                .create_space("Second", None, None, ProfileId::DEFAULT)
                .unwrap();
            state.browser.set_space_theme(second, themed(20, false));
        });
        ui.frame(0.016);
        let [x, y, w, h] = rect(&ui, "transparency-slider");
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.frame(0.016);
        assert_eq!(ui.state.space_theme().unwrap().intensity, 50);
        // The control is rebuilt for each step, and the drag must follow it.
        ui.pointer_move(x + super::SLIDER_TRAVEL * 0.25, y);
        ui.frame(0.016);
        assert_eq!(ui.state.space_theme().unwrap().intensity, 25);
        if switch {
            ui.update(|state, tx| dispatch(state, Shortcut::NextSpace, tx));
            ui.frame(0.016);
            ui.frame(0.016);
            assert_eq!(ui.state.space_theme(), themed(20, false));
        } else {
            press(&mut ui, Key::Escape);
        }
        ui.pointer_up(x, y);
        ui.frame(0.016);
        let theme = ui.state.browser.spaces().get(first).unwrap().theme;
        assert_eq!(theme, themed(24, false));
        assert_eq!(ui.state.settings.tint_opacity, 20);
    }
}

#[test]
fn the_space_theme_button_sits_level_with_its_heading_and_caption() {
    use crate::ui::theme;

    for width in [1280.0, 420.0, theme::WINDOW_MIN_SIZE.0] {
        let mut ui = appearance(width, true);
        if width == theme::WINDOW_MIN_SIZE.0 {
            ui.update(|state, _| state.sidebar.width = theme::SIDEBAR_MAX_WIDTH);
            ui.frame(1.0);
            ui.frame(0.0);
        }
        let names = |e: &elaris_ui::ElementInfo, name| {
            e.label.as_deref().or(e.text.as_deref()) == Some(name)
        };
        let title = |ui: &Runtime<AppState>| {
            let elements = ui.elements();
            let found = elements
                .iter()
                .find(|e| e.role == "heading" && names(e, "Window effects"));
            let card = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("settings-section-Window effects"));
            (found.unwrap().rect, card.unwrap().rect)
        };
        let (plain, plain_card) = title(&ui);
        ui.update(|state, _| state.set_space_theme(themed(30, false)));
        for _ in 0..5 {
            ui.frame(0.016);
        }
        let (heading, card) = title(&ui);
        let moved = (heading[1] - card[1]) - (plain[1] - plain_card[1]);
        assert!(moved.abs() <= 1.0, "{width}: the heading moved {moved}");

        let header = rect(&ui, "setting-space-theme");
        let elements = ui.elements();
        let [x, y, w, h] = elements
            .iter()
            .find(|e| e.role == "button" && e.label.as_deref() == Some("Remove Space Theme"))
            .unwrap()
            .rect;
        let (above, below) = (y - header[1], header[1] + header[3] - (y + h));
        assert!(below >= 12.0 && above >= 12.0, "{width}: {above} {below}");
        assert!(x + w <= header[0] + header[2] - 12.0, "{width}");
        if width > 1000.0 {
            assert!((above - below).abs() <= 1.0, "{above} {below}");
        } else {
            assert!(y > heading[1] + heading[3] + 12.0, "under the caption");
        }
    }
}

#[test]
fn ui_scale_resizes_the_interface_and_resets_on_a_fractional_display() {
    let shared = crate::profiles::ProfileShared::detached();
    let state = AppState::new_in(&shared, Some("elaris://settings/appearance"));
    let mut other = AppState::new_in(&shared, Some("https://example.com"));
    let mut ui = Runtime::new(
        state,
        crate::ui::view,
        (1536.0, 864.0),
        Env::new(false, 1.25),
    );
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    let sidebar = |ui: &Runtime<AppState>| rect(ui, "sidebar")[2] * ui.input_scale();
    let original = sidebar(&ui);
    for percent in [85, 125, 100] {
        click(&mut ui, "ui-scale-field");
        let label = format!("{percent}%");
        let option = ui
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.label.as_deref() == Some(&label))
            .unwrap();
        click_rect(&mut ui, option.rect);
        assert_eq!(ui.state.settings.ui_scale, percent);
        assert_eq!(ui.window_scale(), 1.25);
        assert_eq!(ui.state.browser.display_scale(), 1.25);
        assert!((sidebar(&ui) - original * f32::from(percent) / 100.0).abs() < 1.0);
        assert!(other.sync_shared_settings());
        assert_eq!(other.settings.ui_scale, percent);
        assert_eq!(other.settings.page_zoom, 100);
    }
}

#[test]
fn ui_scale_can_be_reset_at_the_minimum_window_size_in_both_tab_layouts() {
    for layout in elaris_core::settings::TabLayout::ALL {
        let mut ui = appearance(1280.0, false);
        ui.set_viewport(crate::ui::theme::WINDOW_MIN_SIZE, 1.0);
        ui.update(|state, _| {
            state.set_tab_layout(layout);
            state.set_ui_scale(125);
        });
        for _ in 0..5 {
            ui.frame(0.016);
        }
        ui.update(|_, tx| tx.scroll_into_view("ui-scale-field"));
        for _ in 0..5 {
            ui.frame(0.016);
        }
        click(&mut ui, "ui-scale-field");
        click(&mut ui, "ui-scale-item5");
        assert_eq!(ui.state.settings.ui_scale, 100, "{layout:?}");
    }
}
