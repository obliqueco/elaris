// SPDX-License-Identifier: GPL-3.0-only

//! Lists the keys drive keep their choice while the pointer rests on them: rows that come or
//! scroll under it aren't picked until it moves.

use super::*;
use crate::omnibox;
use crate::ui::OMNIBOX_RESULTS;
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::{Env, Mods, Runtime};

fn window(state: AppState, height: f32) -> Runtime<AppState> {
    let size = (960.0, height);
    let mut window = Runtime::new(state, crate::ui::view, size, Env::new(false, 1.0));
    settle(&mut window);
    window
}

/// Draws frames until nothing moves, for two thirds of a second at most.
fn settle(window: &mut Runtime<AppState>) {
    let mut still = 0;
    for _ in 0..20 {
        let moving = window.frame(1.0 / 30.0);
        still = if moving { 0 } else { still + 1 };
        if still == 3 {
            return;
        }
    }
}

fn press(window: &mut Runtime<AppState>, key: Key) {
    window.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(window);
}

fn rect(window: &Runtime<AppState>, key: &str) -> [f32; 4] {
    window
        .presented(key)
        .unwrap_or_else(|| panic!("no {key}"))
        .0
}

fn middle([x, y, width, height]: [f32; 4]) -> (f32, f32) {
    (x + width / 2.0, y + height / 2.0)
}

#[track_caller]
fn assert_picked_and_shown(window: &Runtime<AppState>, index: usize) {
    assert_eq!(window.state.omnibox.selected, index);
    let [_, top, _, height] = rect(window, OMNIBOX_RESULTS);
    let [_, y, _, row] = rect(window, &format!("omnibox-result-{index}"));
    assert!(
        y >= top - 0.5 && y + row <= top + height + 0.5,
        "row {index} is at {y} in a list from {top} to {}",
        top + height
    );
}

/// Opens the command palette over whatever `window` shows.
fn open_palette(window: &mut Runtime<AppState>) {
    window.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::New);
        state.set_omnibox_scope(omnibox::Scope::Commands, tx);
        tx.focus("omnibox-input", false);
    });
    settle(window);
}

#[test]
fn a_resting_pointer_leaves_the_palette_to_the_keys() {
    let mut window = window(AppState::new(Some("https://example.com/")), 640.0);
    open_palette(&mut window);
    let rest = middle(rect(&window, "omnibox-result-3"));
    window.update(|state, _| state.omnibox.close());
    settle(&mut window);
    window.pointer_move(rest.0, rest.1);
    settle(&mut window);

    open_palette(&mut window);
    assert!(!window.state.omnibox.armed(), "nothing is picked yet");
    // The first press lights the first row, and the later ones scroll the list.
    for index in 0..20 {
        press(&mut window, Key::Down);
        assert_picked_and_shown(&window, index);
    }

    press(&mut window, Key::Text("t".into()));
    assert!(window.state.suggestions().len() > 10);
    assert_picked_and_shown(&window, 0);

    window.pointer_move(rest.0 + 1.0, rest.1);
    settle(&mut window);
    assert_picked_and_shown(&window, 3);
}

#[test]
fn another_scope_starts_at_its_first_result() {
    let mut state = AppState::new(Some("https://example.com/"));
    state
        .change_bookmarks(|bookmarks| {
            for index in 0..30 {
                let url = format!("https://example.com/{index}");
                bookmarks.add_link(BookmarkId::BAR, &format!("Link {index}"), &url, index)?;
            }
            Ok(())
        })
        .unwrap();
    // Low enough that even the few results of a search of everything scroll.
    let mut window = window(state, 420.0);
    window.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::New);
        tx.focus("omnibox-input", false);
    });
    settle(&mut window);
    press(&mut window, Key::Text("lin".into()));
    let (x, y) = middle(rect(&window, OMNIBOX_RESULTS));
    window.pointer_move(x, y);
    settle(&mut window);
    assert_ne!(window.state.omnibox.selected, 0);
    press(&mut window, Key::Text("k".into()));

    for scope in [omnibox::Scope::Bookmarks, omnibox::Scope::All] {
        // Up from the first result goes round to the last.
        press(&mut window, Key::Up);
        assert_picked_and_shown(&window, window.state.suggestions().len() - 1);
        press(&mut window, Key::Tab);
        assert_eq!(window.state.omnibox.scope, scope);
        assert_picked_and_shown(&window, 0);
    }
}

#[test]
fn a_resting_pointer_leaves_the_downloads_panel_to_the_keys() {
    let state = AppState::new(Some("https://example.com/"));
    let tab = state.browser.active_tab().unwrap().id();
    for index in 0..6 {
        let path = std::path::PathBuf::from(format!("/tmp/{index}.png"));
        state
            .browser
            .add_saved_file(tab, elaris_core::context::ProfileId::DEFAULT, Ok(path));
    }
    let mut window = window(state, 640.0);
    let row = |window: &Runtime<AppState>, index: usize| {
        let (rows, _) = window.state.browser.download_rows(usize::MAX);
        rect(window, &format!("download-row-{}", rows[index].id.get()))
    };
    let picked = |window: &Runtime<AppState>| window.state.downloads_shelf.selected_index();
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    let rest = middle(row(&window, 3));
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    window.pointer_move(rest.0, rest.1);
    settle(&mut window);

    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    assert_eq!(picked(&window), Some(0));
    press(&mut window, Key::Down);
    assert_eq!(picked(&window), Some(1));

    window.pointer_move(rest.0 + 1.0, rest.1);
    settle(&mut window);
    assert_eq!(picked(&window), Some(3));
}

#[test]
fn a_resting_pointer_leaves_the_shortcuts_panel_to_the_keys() {
    let mut window = window(AppState::new(Some("https://example.com/")), 640.0);
    let toggle = |window: &mut Runtime<AppState>| {
        window.update(crate::ui::toggle_shortcut_cheatsheet);
        settle(window);
    };
    toggle(&mut window);
    let rest = middle(rect(&window, "shortcut-row-3"));
    toggle(&mut window);
    window.pointer_move(rest.0, rest.1);
    settle(&mut window);

    toggle(&mut window);
    assert_eq!(window.state.shortcut_cheatsheet_selected, 0);
    for index in 1..20 {
        press(&mut window, Key::Down);
        assert_eq!(window.state.shortcut_cheatsheet_selected, index);
    }

    let (x, y) = middle(rect(&window, "shortcut-row-17"));
    window.pointer_move(x, y);
    settle(&mut window);
    assert_eq!(window.state.shortcut_cheatsheet_selected, 17);
}
