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
            &state.customize_color_input,
            |state: &mut AppState| &mut state.customize_color_input,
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

fn press(ui: &mut Runtime<AppState>, key: elaris_ui::Key) {
    ui.key(elaris_ui::KeyEvent {
        key,
        mods: Default::default(),
    });
    ui.frame(0.016);
}

#[test]
fn typed_and_pasted_colours_move_only_the_selected_point() {
    use elaris_ui::Key;

    for input in ["#FF8000", "ff8000", "255, 128, 0", " rgb(255,128,0) "] {
        let mut ui = runtime(true);
        let before = SpaceTheme::default();
        click(&mut ui, "customize-color-1");
        assert_eq!(ui.state.space_theme(), None);
        click(&mut ui, "customize-color-input");
        assert_eq!(ui.state.customize_color_input.draft.selected(), "#C291ED");
        if input.starts_with('#') {
            for ch in input.chars() {
                press(&mut ui, Key::Text(ch.to_string()));
            }
        } else {
            ui.paste(input);
            ui.frame(0.016);
        }
        let mix = ui.state.space_theme().unwrap();
        let point = mix.colors[1];
        assert_eq!((point.hue, point.saturation), (30, 100));
        assert_eq!(point.rgb, Some([255, 128, 0]));
        assert_eq!(entry::code(point), "#FF8000");
        let mut expected = before;
        expected.colors[1] = point;
        assert_eq!(mix, expected);
        press(&mut ui, Key::Enter);
        let [x, y] = mixer::position(point);
        let (cx, cy) = ui.find("customize-color-1").unwrap();
        assert!((cx - x - theme::CUSTOMIZE_PADDING).abs() <= 0.5);
        assert!((cy - y - theme::CUSTOMIZE_PADDING).abs() <= 0.5);
        click(&mut ui, "customize-color-input");
        assert_eq!(ui.state.customize_color_input.draft.selected(), "#FF8000");
        escape(&mut ui);
        assert_eq!(ui.state.space_theme(), None);
    }
}

#[test]
fn invalid_colour_drafts_do_not_replace_the_last_valid_mix() {
    use elaris_ui::{Key, accesskit::Invalid};

    let mut ui = runtime(true);
    click(&mut ui, "customize-color-input");
    ui.paste("#800000");
    ui.frame(0.016);
    let valid = ui.state.space_theme().unwrap();
    assert_eq!(valid.colors[0].rgb, Some([128, 0, 0]));
    press(&mut ui, Key::Enter);
    click(&mut ui, "customize-color-input");
    for input in [
        "#",
        "#abc",
        "12345",
        "#1234zz",
        "#12345678",
        "éabcd",
        "1,2",
        "1,2,",
        "1,2,3,4",
        "rgb(1,2,3",
        "rgba(1,2,3)",
        "256, 0, 0",
        "1,-2,3",
        "0,0,+3",
        "1.5,2,3",
    ] {
        ui.paste(input);
        ui.frame(0.016);
        press(&mut ui, Key::Enter);
        assert_eq!(ui.state.space_theme(), Some(valid), "{input}");
        assert_eq!(ui.state.customize_color_input.draft.selected(), input);
        assert!(ui.accessibility_tree().nodes.iter().any(|(_, n)| {
            n.author_id() == Some("customize-color-input") && n.invalid() == Some(Invalid::True)
        }));
    }
    click(&mut ui, "customize-select-1");
    assert_eq!(ui.state.space_theme(), Some(valid));
    ui.update(|state, _| {
        state.close_customize();
        state.open_customize();
    });
    ui.frame(0.016);
    click(&mut ui, "customize-color-input");
    assert_eq!(ui.state.customize_color_input.draft.selected(), "#800000");
    ui.paste("#FF0000");
    ui.frame(0.016);
    assert_eq!(
        entry::code(ui.state.space_theme().unwrap().colors[0]),
        "#FF0000"
    );
    escape(&mut ui);
    assert_eq!(ui.state.space_theme(), Some(valid));
}

#[test]
fn undo_restores_the_original_wheel_point_even_when_no_theme_was_set() {
    use elaris_ui::{Key, KeyEvent, Mods};

    for change in [
        None,
        Some(Change::Preset(2)),
        Some(Change::Exact([128, 0, 0])),
    ] {
        let mut ui = runtime(true);
        if let Some(change) = change {
            ui.update(|s, _| s.apply_customize(change));
            ui.frame(0.016);
        }
        let original = ui.state.space_theme();
        let code = entry::code(original.unwrap_or_default().colors[0]);
        click(&mut ui, "customize-color-input");
        let undo = |ui: &mut Runtime<AppState>, redo| {
            ui.key(KeyEvent {
                key: Key::Command('z'),
                mods: Mods {
                    cmd: true,
                    shift: redo,
                    ..Default::default()
                },
            });
            ui.frame(0.016);
        };
        press(&mut ui, Key::Text("x".into()));
        undo(&mut ui, false);
        assert_eq!(ui.state.customize_color_input.draft.text, code);
        assert_eq!(ui.state.space_theme(), original);
        ui.update(|s, _| s.apply_customize(Change::Close));
        ui.frame(0.016);
        assert!(ui.state.customize.is_none());
        assert_eq!(ui.state.space_theme(), original);
        ui.update(|s, _| s.open_customize());
        ui.frame(0.016);
        click(&mut ui, "customize-color-input");
        ui.paste("#FF8000");
        ui.frame(0.016);
        let exact = ui.state.space_theme().unwrap();
        assert_eq!(exact.colors[0].rgb, Some([255, 128, 0]));
        undo(&mut ui, false);
        assert_eq!(ui.state.space_theme(), original);
        undo(&mut ui, true);
        assert_eq!(ui.state.space_theme(), Some(exact));
        undo(&mut ui, false);
        ui.update(|s, _| s.apply_customize(Change::Close));
        assert!(ui.state.customize.is_none());
        assert_eq!(ui.state.space_theme(), original);
    }
}

#[test]
fn overlapping_colours_are_selectable_and_wheel_edits_only_clear_the_moved_point() {
    use elaris_ui::{
        Key,
        accesskit::{Role, Toggled},
    };

    let mut ui = runtime(true);
    ui.set_full_keyboard_access(true);
    ui.update(|state, tx| {
        state.apply_customize(Change::Exact([128, 0, 0]));
        tx.focus("customize-select-0", true);
    });
    ui.frame(0.016);
    press(&mut ui, Key::Right);
    press(&mut ui, Key::Tab);
    assert!(ui.state.customize_color_input.draft.focused);
    ui.paste("#FF0000");
    ui.frame(0.016);
    let mix = ui.state.space_theme().unwrap();
    assert_eq!(mix.colors[1].rgb, Some([255, 0, 0]));
    assert_eq!(
        mixer::position(mix.colors[0]),
        mixer::position(mix.colors[1])
    );
    let tree = ui.accessibility_tree();
    let node = |key: &str| {
        &tree
            .nodes
            .iter()
            .find(|(_, n)| n.author_id() == Some(key))
            .unwrap()
            .1
    };
    assert_eq!(node("customize-select-0").toggled(), Some(Toggled::False));
    let radio = node("customize-select-1");
    assert_eq!(radio.role(), Role::RadioButton);
    assert_eq!(radio.toggled(), Some(Toggled::True));
    assert_eq!(radio.label(), Some("Edit colour 2: #FF0000"));
    let field = node("customize-color-input");
    assert_eq!(field.role(), Role::TextInput);
    assert_eq!(field.label(), Some("Colour 2, hex or RGB"));
    assert_eq!(field.value(), Some("#FF0000"));
    let (x, y) = ui.find("customize-color-1").unwrap();
    for (offset, expected) in [(4., 1), (17., 0)] {
        ui.pointer_move(x + offset, y);
        ui.pointer_down(x + offset, y);
        ui.pointer_up(x + offset, y);
        ui.frame(0.016);
        assert_eq!(ui.state.space_theme(), Some(mix));
        assert_eq!(ui.state.customize.unwrap().mixer.selected, expected);
    }
    ui.update(|_, tx| tx.focus("customize-color-1", true));
    ui.frame(0.016);
    press(&mut ui, Key::Up);
    assert_eq!(ui.state.space_theme(), Some(mix));
    press(&mut ui, Key::Left);
    let moved = ui.state.space_theme().unwrap();
    assert_eq!(moved.colors[1].hue, 359);
    assert_eq!(moved.colors[1].rgb, None);
    assert_eq!(moved.colors[0], mix.colors[0]);
    click(&mut ui, "customize-select-0");
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_move(x - 90., y + 30.);
    ui.pointer_up(x - 90., y + 30.);
    ui.frame(0.016);
    let dragged = ui.state.space_theme().unwrap();
    assert_eq!(dragged.colors[0].rgb, None);
    assert_eq!(dragged.colors[1..], moved.colors[1..]);
}

#[cfg(not(elaris_ui = "macos"))]
#[test]
fn in_window_colour_entry_is_reachable_and_keeps_the_mix_on_dismissal() {
    use elaris_ui::Key;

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
        ui.set_full_keyboard_access(true);
        ui.frame(0.016);
        open_mixer(&mut ui);
        let [x, y, w, h] = ui.presented("customize-menu").unwrap().0;
        ui.wheel(x + w / 2., y + h / 2., -1000.);
        ui.frame(0.016);
        ui.frame(1.0);
        ui.update(|_, tx| tx.focus("customize-select-0", true));
        ui.frame(0.016);
        press(&mut ui, Key::Right);
        press(&mut ui, Key::Tab);
        assert!(ui.state.customize_color_input.draft.focused);
        ui.paste("255, 128, 0");
        ui.frame(0.016);
        let mix = ui.state.space_theme().unwrap();
        assert_eq!(mix.colors[1].rgb, Some([255, 128, 0]));
        ui.pointer_move(100., 240.);
        ui.pointer_down(100., 240.);
        ui.pointer_up(100., 240.);
        ui.frame(0.016);
        assert!(ui.state.customize.is_none());
        assert_eq!(ui.state.space_theme(), Some(mix));
    }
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
