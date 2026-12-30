// SPDX-License-Identifier: GPL-3.0-only

//! The stack of background players opens, closes and changes order without disturbing the sidebar.

use super::*;
use crate::ui::theme;
use elaris::engine_api::Playback;
use elaris_ui::{Env, Runtime};

/// A window on the last of `pages` tabs, with three background tabs playing, the front one first.
fn window(pages: usize) -> (Runtime<AppState>, Vec<TabId>, TabId) {
    let mut state = AppState::new(Some("notes.example"));
    let playing: Vec<_> = (0..3)
        .map(|_| state.browser.open_tab("music.example").unwrap())
        .collect();
    for _ in 0..pages {
        state.browser.open_tab("page.example").unwrap();
    }
    let active = state.browser.space_tabs().last().unwrap().id();
    state.activate(active);
    let seen = std::time::Instant::now();
    for (age, id) in playing.iter().enumerate() {
        let tab = state.browser.tab_mut(*id).unwrap();
        tab.last_seen = seen - std::time::Duration::from_secs(age as u64);
        tab.playback = Some(Playback {
            playing: true,
            ..Default::default()
        });
    }
    let mut ui = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    ui.poll = Some(crate::app::poll);
    settle(&mut ui);
    (ui, playing, active)
}

fn card(id: TabId) -> String {
    format!("player-card-{}", id.raw())
}

fn top(ui: &Runtime<AppState>, key: &str) -> f32 {
    ui.presented(key).unwrap().0[1]
}

fn rest_on(ui: &mut Runtime<AppState>, id: TabId) {
    let [x, y, _, h] = element_rect(ui, &card(id)).unwrap();
    ui.pointer_move(x + 4.0, y + h / 2.0);
    settle(ui);
}

fn pause(ui: &mut Runtime<AppState>, id: TabId) {
    ui.update(|state, _| {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.playback.as_mut().unwrap().playing = false;
    });
}

#[test]
fn crossing_the_players_leaves_them_stacked_and_in_order() {
    let (mut ui, playing, _) = window(1);
    let stacked = element_rect(&ui, "sidebar-player").unwrap();
    let [x, y, _, h] = element_rect(&ui, &card(playing[0])).unwrap();
    ui.pointer_move(x + 4.0, y + h / 2.0);
    ui.frame(0.05);
    // Pausing the front player before the stack opens doesn't swap it under the pointer either.
    pause(&mut ui, playing[0]);
    ui.frame(0.016);
    assert_eq!(element_rect(&ui, "sidebar-player").unwrap(), stacked);
    assert!(element_rect(&ui, &card(playing[0])).is_some());

    ui.pointer_move(700.0, 300.0);
    settle(&mut ui);
    assert_eq!(element_rect(&ui, "sidebar-player").unwrap(), stacked);
    assert!(element_rect(&ui, &card(playing[0])).is_none());
    assert!(element_rect(&ui, &card(playing[1])).is_some());
}

#[test]
fn a_new_front_player_moves_from_its_place_in_the_open_stack() {
    let (mut ui, playing, _) = window(1);
    let resting = element_rect(&ui, &card(playing[0])).unwrap()[1];
    rest_on(&mut ui, playing[0]);
    pause(&mut ui, playing[0]);
    settle(&mut ui);
    let mut last = top(&ui, &card(playing[1]));
    ui.pointer_move(700.0, 300.0);
    for _ in 0..60 {
        ui.frame(0.016);
        let now = top(&ui, &card(playing[1]));
        assert!(now >= last - 0.5 && now - last < theme::ICON_BUTTON);
        // The paused one goes behind it, never over the buttons below.
        assert!(top(&ui, &format!("player-layer-{}", playing[0].raw())) <= resting + 0.5);
        last = now;
    }
    assert!((last - resting).abs() < 0.5);
}

#[test]
fn opening_the_players_never_scrolls_the_tabs() {
    let (mut ui, playing, active) = window(25);
    let row = format!("tab-{}", active.raw());
    let shown = top(&ui, &row);
    rest_on(&mut ui, playing[0]);
    assert_eq!(top(&ui, &row), shown);
    ui.pointer_move(700.0, 300.0);
    settle(&mut ui);
    assert_eq!(top(&ui, &row), shown);
}

#[test]
fn a_tab_cut_off_while_the_players_are_open_shows_once_they_close() {
    use elaris_core::downloads::{Download, DownloadId, Request};
    let (mut ui, playing, active) = window(25);
    let row = format!("tab-{}", active.raw());
    rest_on(&mut ui, playing[0]);
    ui.update(|state, _| {
        let url = "https://example.com/file.zip";
        let id = DownloadId::next().unwrap();
        let download = Download::pending(id, &Request::new(url), url.to_owned());
        state.browser.seed_download(download);
    });
    settle(&mut ui);
    ui.pointer_move(700.0, 300.0);
    settle(&mut ui);
    let [_, y, _, h] = ui.presented("tabs-scroll").unwrap().0;
    assert!(top(&ui, &row) + element_rect(&ui, &row).unwrap()[3] <= y + h + 0.5);
}

#[test]
fn players_that_end_while_open_leave_nothing_open() {
    let (mut ui, playing, _) = window(1);
    rest_on(&mut ui, playing[0]);
    ui.update(|state, _| {
        for id in &playing {
            state.browser.tab_mut(*id).unwrap().playback = None;
        }
    });
    settle(&mut ui);
    assert!(!ui.state.sidebar.players_open());
}
