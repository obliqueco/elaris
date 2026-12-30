// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_session::spaces::SpaceTheme;
use elaris_ui::{Env, Key, KeyEvent, Runtime};

fn sidebar_window(state: AppState) -> Runtime<AppState> {
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    window.on_key = Some(crate::shortcuts::on_key);
    window.set_system_reduced_transparency(true);
    settle(&mut window);
    window
}

fn sample(window: &mut Runtime<AppState>) -> [[[u8; 4]; 16]; 3] {
    let image = window.capture_subtree_pixels("window").unwrap();
    let rgba = image.rgba();
    let (pixels, _) = rgba.as_chunks::<4>();
    let x = if window.state.sidebar_on_right() {
        800
    } else {
        80
    };
    [260, 388, 516].map(|y| {
        let start = y * image.size().0 as usize + x;
        pixels[start..start + 16].try_into().unwrap()
    })
}

fn toggle(window: &mut Runtime<AppState>) {
    window.key(KeyEvent {
        key: Key::Command('s'),
        mods: super::super::page_undo::primary(false),
    });
    window.frame(1.0 / 60.0);
}

#[test]
fn the_sidebar_keeps_the_windows_gradient_and_grain_while_floating_and_docking() {
    for (side, count, toolbar) in [(SidebarSide::Left, 3, true), (SidebarSide::Right, 2, false)] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.sidebar_side = side;
        state.settings.collapsed_toolbar = toolbar;
        state.set_space_theme(Some(SpaceTheme {
            count,
            noise: 80,
            ..Default::default()
        }));
        let mut window = sidebar_window(state);
        let docked = sample(&mut window);
        assert_ne!(docked[0], docked[2], "the window has a gradient");
        assert!(
            docked[0].iter().any(|p| p[0].abs_diff(docked[0][0][0]) > 4),
            "the window has grain"
        );
        let page_width = |window: &Runtime<AppState>| window.presented("page-layout").unwrap().0[2];
        let narrow = page_width(&window);

        toggle(&mut window);
        settle(&mut window);
        assert!(window.state.sidebar.collapsed);
        let wide = page_width(&window);
        let edge = if side == SidebarSide::Right {
            958.0
        } else {
            2.0
        };
        window.pointer_move(edge, 320.0);
        window.frame(0.1);
        assert_eq!(sample(&mut window), docked, "{side:?} sliding in");
        settle(&mut window);
        assert!(window.state.sidebar.peeking);
        assert_eq!(sample(&mut window), docked, "{side:?} floating");

        toggle(&mut window);
        window.frame(0.06);
        let during = page_width(&window);
        assert!(narrow < during && during < wide, "the page is still moving");
        assert_eq!(sample(&mut window), docked, "{side:?} docking");

        window.pointer_move(480.0, 320.0);
        settle(&mut window);
        settle(&mut window);
        assert_eq!(page_width(&window), narrow);
        assert!(window.presented("sidebar-tint").is_none());
        assert_eq!(sample(&mut window), docked, "{side:?} landed");
    }
}

#[test]
fn switching_spaces_blends_the_same_colours_in_the_floating_and_docked_sidebar() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.grain_enabled = false;
    let first = state.browser.active_space();
    let second = state
        .browser
        .create_space("Lab", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.set_space_theme(
        second,
        Some(SpaceTheme {
            noise: 0,
            ..Default::default()
        }),
    );
    state.browser.focus_space(first);
    let mut window = sidebar_window(state);
    let switch = |window: &mut Runtime<AppState>| {
        [second, first].map(|id| {
            let before = sample(window);
            window.update(|state, tx| state.switch_space(id, tx));
            window.frame(0.03);
            let early = sample(window);
            window.update(|_, tx| tx.instant());
            window.frame(0.03);
            let interrupted = sample(window);
            settle(window);
            let after = sample(window);
            assert_ne!(before, early);
            assert_ne!(interrupted, after);
            [early, interrupted, after]
        })
    };
    let docked = switch(&mut window);
    toggle(&mut window);
    settle(&mut window);
    window.pointer_move(2.0, 320.0);
    settle(&mut window);
    assert_eq!(switch(&mut window), docked);
    assert!(window.state.sidebar.peeking);
}
