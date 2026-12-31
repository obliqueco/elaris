// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Runtime};

use super::*;
use crate::tab::{FolderId, TabSection};
use crate::ui::horizontal_tabs;
use elaris_core::settings::TabLayout;

/// Five tabs in the horizontal layout, the middle three in a folder "Work".
fn window() -> (Runtime<AppState>, [TabId; 5], FolderId) {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let rest = [
        "two.example",
        "three.example",
        "four.example",
        "five.example",
    ]
    .map(|url| state.browser.open_tab(url).unwrap());
    let tabs = [first, rest[0], rest[1], rest[2], rest[3]];
    for id in tabs {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.update(crate::engine::TabUpdate::Title("Same width".into()));
    }
    let folder = state.browser.create_folder(&tabs[1..4], "Work").unwrap();
    state.browser.activate_tab(first);
    state.set_tab_layout(TabLayout::Horizontal);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1100.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    settle(&mut runtime);
    (runtime, tabs, folder)
}

/// The chip's key, which the sidebar's header shares.
fn folder_key(folder: FolderId) -> String {
    format!("folder-{}", folder.raw())
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .map(|element| element.rect)
}

fn tab_rect(runtime: &Runtime<AppState>, id: TabId) -> [f32; 4] {
    rect(runtime, &horizontal_tabs::key(id)).expect("the tab is in the strip")
}

fn shown(runtime: &Runtime<AppState>, id: TabId) -> bool {
    rect(runtime, &horizontal_tabs::key(id)).is_some_and(|rect| rect[2] > 1.0)
}

fn click(runtime: &mut Runtime<AppState>, [x, y, width, height]: [f32; 4]) {
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_up(x, y);
    settle(runtime);
}

fn drag(runtime: &mut Runtime<AppState>, id: TabId, to: [f32; 2]) {
    let from = tab_rect(runtime, id);
    let (x, y) = (from[0] + 12.0, from[1] + from[3] / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    // Two steps, so the drag starts before it reaches its target.
    runtime.pointer_move((x + to[0]) / 2.0, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_move(to[0], to[1]);
    runtime.frame(1.0 / 60.0);
    assert!(runtime.state.tab_drag.is_dragging());
    runtime.pointer_up(to[0], to[1]);
    settle(runtime);
}

#[test]
fn an_open_folder_is_a_chip_before_its_tabs_and_a_closed_one_the_chip_alone() {
    let (mut runtime, tabs, folder) = window();
    let chip = rect(&runtime, &folder_key(folder)).expect("the chip shows");
    assert_eq!(chip[3], crate::ui::theme::HORIZONTAL_TAB_HEIGHT);
    let [first, second, fourth, fifth] = [0, 1, 3, 4].map(|index| tab_rect(&runtime, tabs[index]));
    assert!(first[0] + first[2] <= chip[0] && chip[0] + chip[2] <= second[0]);
    assert!(fourth[0] < fifth[0]);

    click(&mut runtime, chip);
    assert!(runtime.state.browser.folder(folder).unwrap().collapsed);
    assert!(rect(&runtime, &folder_key(folder)).is_some());
    for tab in &tabs[1..4] {
        assert!(!shown(&runtime, *tab), "a closed folder hides its tabs");
    }
    let chip = rect(&runtime, &folder_key(folder)).unwrap();
    assert!(chip[0] + chip[2] <= tab_rect(&runtime, tabs[4])[0]);

    click(&mut runtime, chip);
    assert!(!runtime.state.browser.folder(folder).unwrap().collapsed);
    assert!(shown(&runtime, tabs[2]));
}

#[test]
fn a_subfolder_is_its_own_chip_inside_its_parents_run() {
    let (mut runtime, tabs, folder) = window();
    let mut inner = None;
    runtime.update(|state, _| inner = state.browser.create_folder(&tabs[2..4], "Inner"));
    let inner = inner.unwrap();
    assert_eq!(
        runtime
            .state
            .browser
            .folder(inner)
            .map(|found| found.section),
        Some(TabSection::Regular)
    );
    settle(&mut runtime);
    let outer = rect(&runtime, &folder_key(folder)).unwrap();
    let chip = rect(&runtime, &folder_key(inner)).expect("the subfolder's chip shows");
    let second = tab_rect(&runtime, tabs[1]);
    let third = tab_rect(&runtime, tabs[2]);
    assert!(outer[0] < second[0] && second[0] < chip[0] && chip[0] < third[0]);

    click(&mut runtime, chip);
    assert!(shown(&runtime, tabs[1]));
    assert!(!shown(&runtime, tabs[2]) && !shown(&runtime, tabs[3]));
    assert!(rect(&runtime, &folder_key(inner)).is_some());
}

#[test]
fn dropping_between_a_folders_tabs_puts_a_tab_in_and_past_its_end_takes_it_out() {
    let (mut runtime, tabs, folder) = window();
    let second = tab_rect(&runtime, tabs[1]);
    let after_second = [second[0] + second[2] * 0.8, second[1] + second[3] / 2.0];
    drag(&mut runtime, tabs[4], after_second);
    assert_eq!(
        runtime.state.browser.tab(tabs[4]).unwrap().folder(),
        Some(folder)
    );
    assert_eq!(
        order(&runtime),
        [tabs[0], tabs[1], tabs[4], tabs[2], tabs[3]]
    );

    let last = tab_rect(&runtime, tabs[3]);
    let past = [last[0] + last[2] + 40.0, last[1] + last[3] / 2.0];
    drag(&mut runtime, tabs[2], past);
    assert_eq!(runtime.state.browser.tab(tabs[2]).unwrap().folder(), None);
    assert_eq!(
        order(&runtime),
        [tabs[0], tabs[1], tabs[4], tabs[3], tabs[2]]
    );
}

fn order(runtime: &Runtime<AppState>) -> Vec<TabId> {
    runtime
        .state
        .browser
        .tabs()
        .iter()
        .map(|tab| tab.id())
        .collect()
}

#[test]
fn activating_a_tab_in_a_closed_folder_opens_the_folder() {
    let (mut runtime, tabs, folder) = window();
    runtime.update(|state, _| state.toggle_folder(folder));
    settle(&mut runtime);
    assert!(!shown(&runtime, tabs[2]));
    runtime.update(|state, _| state.activate(tabs[2]));
    settle(&mut runtime);
    assert!(!runtime.state.browser.folder(folder).unwrap().collapsed);
    assert!(shown(&runtime, tabs[1]) && shown(&runtime, tabs[2]));
}

#[test]
fn horizontal_folder_panel_fits_a_short_window() {
    let mut state = AppState::new(Some("elaris://about"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.settings.bookmarks_bar = elaris_core::settings::BookmarksBar::Hidden;
    state.set_compact_tabs(false);
    let mut tabs = Vec::new();
    for url in [
        "elaris://history",
        "elaris://bookmarks",
        "elaris://downloads",
        "elaris://settings",
        "elaris://extensions",
        "elaris://about",
        "elaris://history",
        "elaris://bookmarks",
    ] {
        tabs.push(state.browser.open_tab(url).unwrap());
    }
    let folder = state
        .browser
        .create_folder(&tabs, "Research")
        .expect("folder created");
    state.browser.set_folder_collapsed(folder, true);
    let mut runtime = Runtime::new(state, crate::ui::view, (640.0, 360.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::app::poll);
    settle(&mut runtime);
    let chip = rect(&runtime, &folder_key(folder)).expect("folder chip shows");
    runtime.pointer_move(chip[0] + chip[2] / 2.0, chip[1] + chip[3] / 2.0);
    for _ in 0..60 {
        runtime.frame(0.016);
        runtime.update(|state, tx| {
            crate::ui::poll_folder_panel(state, tx.clock(), tx);
        });
    }
    let [_, py, _, ph] = runtime
        .presented("folder-panel")
        .expect("folder panel opens")
        .0;
    assert!(
        py + ph <= 360.0,
        "folder panel bottom ({}) passed the 360 px window",
        py + ph
    );
}
