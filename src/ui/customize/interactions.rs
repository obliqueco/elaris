// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::settings::TabLayout;
use elaris_session::spaces::ThemeMode;
use elaris_ui::{Env, Runtime};

fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let Some(open) = state.customize else {
        return el();
    };
    let theme = theme::for_window(state, cx.system_dark());
    el().w_full()
        .h_full()
        .fill(theme.overlay_panel)
        .child(panel(
            open.mixer,
            profile_grain(&state.settings),
            &theme,
            theme::CUSTOMIZE_PADDING,
            |state: &mut AppState, change, tx| {
                tx.motion(theme::CUSTOMIZE_SPRING);
                state.apply_customize(change);
            },
        ))
}

fn runtime(reduced: bool) -> Runtime<AppState> {
    let mut state = AppState::new(None);
    state.open_customize();
    let mut ui = Runtime::new(
        state,
        view,
        (theme::CUSTOMIZE_WIDTH, theme::CUSTOMIZE_HEIGHT),
        Env::new(false, 2.0),
    );
    ui.set_system_reduced_motion(reduced);
    ui.frame(0.016);
    ui.frame(1.0);
    ui
}

fn click(ui: &mut Runtime<AppState>, key: &str) {
    let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.016);
}

fn escape(ui: &mut Runtime<AppState>) {
    ui.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Default::default(),
    });
    ui.frame(0.016);
    assert!(ui.state.customize.is_none());
}

fn open_mixer(ui: &mut Runtime<AppState>) {
    assert!(ui.find("customize-button").is_none());
    ui.update(|state, tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::CustomizeAppearance, tx);
    });
    ui.frame(0.016);
    ui.frame(0.016);
    assert!(ui.state.customize.is_some());
}

#[test]
fn mixer_opens_centred_beside_either_sidebar() {
    use elaris_core::settings::SidebarSide;
    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut state = AppState::new(Some("elaris://newtab"));
        state.set_tab_layout(TabLayout::Vertical);
        state.set_sidebar_side(side);
        let mut ui = Runtime::new(state, crate::ui::view, (1100., 720.), Env::default());
        ui.set_system_reduced_motion(true);
        ui.frame(0.016);
        ui.frame(0.016);
        open_mixer(&mut ui);
        for (width, height) in [(1100., 720.), (1280., 900.)] {
            ui.set_viewport((width, height), 1.0);
            ui.frame(0.016);
            ui.frame(0.016);
            #[cfg(elaris_ui = "macos")]
            let ([x, y, w, h], gap) = (ui.presented("customize-anchor").unwrap().0, 0.);
            #[cfg(not(elaris_ui = "macos"))]
            let ([x, y, w, h], gap) = (
                ui.presented("customize-menu").unwrap().0,
                1. + theme::CUSTOMIZE_ANCHOR_GAP,
            );
            assert_eq!(y + h / 2., height / 2.);
            if side == SidebarSide::Left {
                assert_eq!(super::side(&ui.state), Side::Right);
                assert_eq!(x, ui.state.sidebar.width + gap);
            } else {
                assert_eq!(super::side(&ui.state), Side::Left);
                assert_eq!(x + w, width - ui.state.sidebar.width - gap);
            }
        }
    }
}

#[test]
fn customize_appearance_opens_without_a_toolbar_button_in_both_layouts() {
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        let mut state = AppState::new(Some("elaris://newtab"));
        state.set_tab_layout(layout);
        let mut ui = Runtime::new(state, crate::ui::view, (1100., 720.), Env::default());
        ui.set_system_reduced_motion(true);
        ui.frame(0.016);
        ui.frame(0.016);
        open_mixer(&mut ui);
        if layout == TabLayout::Horizontal {
            let bar = crate::ui::horizontal_tabs::chrome_height(&ui.state);
            assert_eq!(side(&ui.state), Side::Bottom);
            #[cfg(elaris_ui = "macos")]
            assert_eq!(
                ui.presented("customize-anchor").unwrap().0,
                [0., 0., 1100., bar]
            );
            #[cfg(not(elaris_ui = "macos"))]
            {
                let [x, y, w, _] = ui.presented("customize-menu").unwrap().0;
                assert_eq!(x + w / 2., 550.);
                assert_eq!(y, bar + theme::CUSTOMIZE_ANCHOR_GAP);
            }
        }
        #[cfg(not(elaris_ui = "macos"))]
        {
            let [x, y, w, h] = ui.presented("customize-menu").unwrap().0;
            assert!(x + w <= 1100. && y + h <= 720.);
            click(&mut ui, "customize-shuffle");
            assert!(ui.state.space_theme().is_some());
            escape(&mut ui);
            assert_eq!(ui.state.space_theme(), None);
            open_mixer(&mut ui);
            click(&mut ui, "customize-shuffle");
            let roll = ui.state.space_theme().unwrap();
            ui.pointer_move(520., 660.);
            ui.pointer_down(520., 660.);
            ui.pointer_up(520., 660.);
            ui.frame(0.016);
            assert!(ui.state.customize.is_none());
            assert_eq!(ui.state.space_theme(), Some(roll));
        }
    }
}

#[test]
fn right_sidebar_and_compact_tabs_keep_the_mixer_reachable() {
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        let mut state = AppState::new(Some("elaris://newtab"));
        state.set_tab_layout(layout);
        if layout == TabLayout::Vertical {
            state.set_sidebar_side(elaris_core::settings::SidebarSide::Right);
        } else {
            state.set_compact_tabs(true);
        }
        let mut ui = Runtime::new(
            state,
            crate::ui::view,
            theme::WINDOW_MIN_SIZE,
            Env::default(),
        );
        ui.set_system_reduced_motion(true);
        for _ in 0..3 {
            ui.frame(0.016);
        }
        open_mixer(&mut ui);
        #[cfg(not(elaris_ui = "macos"))]
        {
            let [x, y, w, h] = ui.presented("customize-menu").unwrap().0;
            assert!(
                x >= 0.0 && x + w <= theme::WINDOW_MIN_SIZE.0 && y + h <= theme::WINDOW_MIN_SIZE.1
            );
            ui.wheel(x + w / 2., y + h / 2., -1000.);
            ui.frame(0.016);
            ui.frame(1.0);
            click(&mut ui, "customize-intensity");
            assert_eq!(ui.state.space_theme().unwrap().intensity, 50);
        }
    }
}

#[test]
fn only_an_active_colour_mix_selects_a_preset() {
    use elaris_ui::accesskit::Toggled;

    let mut ui = runtime(true);
    let sorbet = "customize-preset-5";
    let checked = |ui: &Runtime<AppState>| {
        ui.accessibility_tree()
            .nodes
            .iter()
            .find(|(_, node)| node.author_id() == Some(sorbet))
            .unwrap()
            .1
            .toggled()
    };
    assert_eq!(checked(&ui), Some(Toggled::False));
    click(&mut ui, sorbet);
    assert_eq!(checked(&ui), Some(Toggled::True));
    ui.update(|state, _| {
        state.apply_customize(Change::Reset);
        state.close_customize();
        state.open_customize();
    });
    ui.frame(0.016);
    assert_eq!(checked(&ui), Some(Toggled::False));
}

#[test]
fn colour_count_modes_dice_and_cancel() {
    let mut ui = runtime(true);
    click(&mut ui, "customize-preset-0");
    assert_eq!(ui.state.space_theme().unwrap().count, 1);
    click(&mut ui, "customize-plus");
    let pair = ui.state.space_theme().unwrap();
    assert_eq!(pair.count, 2);
    click(&mut ui, "customize-plus");
    assert_eq!(ui.state.space_theme().unwrap().colors[2], pair.colors[1]);
    click(&mut ui, "customize-minus");
    assert_eq!(
        ui.state.space_theme().unwrap().colors[..2],
        pair.colors[..2]
    );
    click(&mut ui, "customize-Dark");
    assert!(theme::for_window(&ui.state, false).dark);
    click(&mut ui, "customize-Light");
    assert!(!theme::for_window(&ui.state, true).dark);
    click(&mut ui, "customize-System");
    click(&mut ui, "customize-shuffle");
    let roll = ui.state.space_theme().unwrap();
    assert_eq!(roll.mode, ThemeMode::Auto);
    assert_ne!(roll.colors[0], pair.colors[0]);
    ui.state.apply_customize(Change::Close);
    ui.state.open_customize();
    ui.state.apply_customize(Change::Reset);
    assert_eq!(ui.state.space_theme(), None);
    ui.state.apply_customize(Change::Cancel);
    assert_eq!(ui.state.space_theme(), Some(roll));
}

#[test]
fn dragging_across_the_field_keeps_the_original_stop_and_wave_and_noise_are_independent() {
    let mut ui = runtime(true);
    let (x, y) = ui.find("customize-color-0").unwrap();
    let (cx, cy) = ui.find("customize-field").unwrap();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.016);
    assert_eq!(ui.state.customize.unwrap().mixer.dragging, Some(0));
    ui.pointer_move(cx + 80., cy - 55.);
    ui.frame(0.016);
    ui.pointer_move(cx + 130., cy);
    ui.pointer_up(cx + 130., cy);
    ui.frame(0.016);
    let mix = ui.state.space_theme().unwrap();
    assert_eq!(ui.state.customize.unwrap().mixer.dragging, None);
    assert_eq!(mix.colors[0].hue, 64);
    assert_eq!(mix.colors[0].saturation, 100);
    assert_eq!(mix.colors[1..], SpaceTheme::default().colors[1..]);
    click(&mut ui, "customize-intensity");
    assert_eq!(
        ui.state.space_theme(),
        Some(SpaceTheme {
            intensity: 50,
            ..mix
        })
    );
    let (x, y) = ui.find("customize-noise").unwrap();
    ui.pointer_move(x + 18., y);
    ui.pointer_down(x + 18., y);
    ui.pointer_up(x + 18., y);
    ui.frame(0.016);
    assert_eq!(
        ui.state.space_theme(),
        Some(SpaceTheme {
            intensity: 50,
            noise: 83,
            ..mix
        })
    );
}

#[test]
fn turning_only_the_dial_preserves_the_profile_background() {
    let mut ui = runtime(true);
    let original = theme::for_window(&ui.state, false).digest();
    let (x, y) = ui.find("customize-noise").unwrap();
    ui.pointer_move(x, y - 18.);
    ui.pointer_down(x, y - 18.);
    ui.pointer_up(x, y - 18.);
    ui.frame(0.016);
    assert_eq!(ui.state.space_theme(), None);
    assert!(ui.state.settings.grain_enabled);
    assert_eq!(ui.state.settings.grain, 50);
    assert_eq!(theme::for_window(&ui.state, false).digest(), original);
    click(&mut ui, "customize-preset-3");
    assert_ne!(theme::for_window(&ui.state, false).digest(), original);
    assert_eq!(ui.state.space_theme().unwrap().noise, 50);
    escape(&mut ui);
    assert!(!ui.state.settings.grain_enabled);
    assert_eq!(ui.state.settings.grain, 40);
}

fn dial_percent(ui: &Runtime<AppState>) -> u8 {
    ui.accessibility_tree()
        .nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some("customize-noise"))
        .unwrap()
        .1
        .numeric_value()
        .unwrap() as u8
}

#[test]
fn escape_preserves_another_windows_grain_edits() {
    for edit in [None, Some(Change::Preset(1)), Some(Change::Noise(45))] {
        crate::profiles::ProfileShared::reset_test_windows();
        let mut ui = runtime(true);
        let mut other = AppState::new_in(&ui.state.shared, None);
        if let Some(change) = edit {
            ui.state.apply_customize(change);
        }
        other.sync_shared_settings();
        other.set_grain_enabled(true);
        other.set_grain(72);
        ui.update(|state, _| assert!(state.sync_shared_settings()));
        ui.frame(0.016);
        escape(&mut ui);
        other.sync_shared_settings();
        assert_eq!(profile_grain(&other.settings), 72, "{edit:?}");
    }
}

#[test]
fn noise_drag_previews_each_step_and_saves_on_release() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let profile = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let storage = profile.storage();
    let mut ui = runtime(true);
    let (x, y) = ui.find("customize-noise").unwrap();
    ui.pointer_move(x, y - 18.);
    ui.pointer_down(x, y - 18.);
    for (dx, dy, percent) in [(0., -18., 50), (18., -18., 67), (18., 0., 83)] {
        ui.pointer_move(x + dx, y + dy);
        ui.frame(0.016);
        assert_eq!(dial_percent(&ui), percent);
    }
    assert!(!storage.config_changed_since(0));
    // Releasing in the centre keeps the last valid angle.
    ui.pointer_up(x, y);
    ui.frame(0.016);
    assert!(!storage.config_changed_since(2));
    storage.flush_on_close().unwrap();
    let saved = elaris_core::config::load_or_create(&profile.paths().config_file).unwrap();
    assert_eq!(profile_grain(&saved.settings), 83);

    ui.pointer_down(x, y - 18.);
    ui.frame(0.016);
    assert_eq!(dial_percent(&ui), 50);
    escape(&mut ui);
    storage.flush_on_close().unwrap();
    let saved = elaris_core::config::load_or_create(&profile.paths().config_file).unwrap();
    assert!(!saved.settings.grain_enabled);
    assert_eq!(saved.settings.grain, 40);
}

#[test]
fn noise_dial_syncs_with_profile_grain_settings_and_cancels_cleanly() {
    use elaris_ui::{Key, KeyEvent};
    let mut ui = runtime(true);
    let key = |ui: &mut Runtime<AppState>, k| {
        ui.update(|_, tx| tx.focus("customize-noise", true));
        ui.frame(0.016);
        ui.key(KeyEvent {
            key: k,
            mods: Default::default(),
        });
        ui.frame(1.0);
    };

    // With grain off and no space theme, the dial reflects 0%.
    assert_eq!(dial_percent(&ui), 0);

    // Another window's change supersedes the first dial edit.
    key(&mut ui, Key::Right);
    let mut other = AppState::new_in(&ui.state.shared, None);
    other.set_grain(65);
    ui.update(|state, tx| {
        assert!(state.sync_shared_settings());
        tx.instant();
    });
    ui.frame(0.016);
    assert_eq!(dial_percent(&ui), 65);

    // Adjusting the dial updates the profile grain setting directly without creating a space theme.
    key(&mut ui, Key::Right);
    assert_eq!(ui.state.space_theme(), None);
    assert!(ui.state.settings.grain_enabled);
    assert_eq!(ui.state.settings.grain, 66);
    assert_eq!(dial_percent(&ui), 66);

    // Dragging/stepping to 0% turns grain off while keeping the remembered intensity.
    key(&mut ui, Key::Home);
    assert_eq!(ui.state.space_theme(), None);
    assert!(!ui.state.settings.grain_enabled);
    assert_eq!(ui.state.settings.grain, 66);
    assert_eq!(dial_percent(&ui), 0);

    escape(&mut ui);
    assert_eq!(profile_grain(&ui.state.settings), 65);

    // Once a space colour theme is active, the dial edits only the space's noise.
    ui.update(|state, _| {
        state.set_grain_enabled(true);
        state.set_grain(30);
        state.open_customize();
    });
    ui.frame(0.016);
    click(&mut ui, "customize-preset-1");
    assert_eq!(ui.state.space_theme().unwrap().noise, 30);
    key(&mut ui, Key::Right);
    assert_eq!(ui.state.space_theme().unwrap().noise, 31);
    assert_eq!(ui.state.settings.grain, 30);
}

#[test]
fn presets_spring_unless_motion_is_reduced() {
    for reduced in [false, true] {
        let mut ui = runtime(reduced);
        let x = |ui: &Runtime<AppState>| ui.presented("customize-color-0").unwrap().0[0];
        let from = x(&ui);
        click(&mut ui, "customize-preset-2");
        ui.frame(0.032);
        let during = x(&ui);
        ui.frame(1.0);
        let to = x(&ui);
        assert!(to - from > 100.);
        assert_eq!(during == to, reduced);
    }
}

#[test]
fn keyboard_adjusts_colour_and_each_slider_independently() {
    use elaris_ui::{Key, KeyEvent};
    let mut ui = runtime(true);
    let mut adjust = |control: &str, key| {
        ui.update(|_, tx| tx.focus(control, true));
        ui.frame(0.016);
        ui.key(KeyEvent {
            key,
            mods: Default::default(),
        });
        ui.frame(0.016);
    };
    adjust("customize-color-0", Key::Right);
    adjust("customize-color-0", Key::Down);
    adjust("customize-noise", Key::Right);
    adjust("customize-intensity", Key::Left);
    let mut expected = SpaceTheme::default();
    expected.colors[0].hue += 1;
    expected.colors[0].saturation -= 1;
    expected.noise += 1;
    expected.intensity -= 1;
    assert_eq!(ui.state.space_theme(), Some(expected));
}
