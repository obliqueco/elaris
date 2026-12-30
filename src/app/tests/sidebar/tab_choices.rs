// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::folders::IncomingTab;
use crate::tab::{TabId, TabSection};
use elaris_ui::{Env, Key, KeyEvent, PhysicalInput, Runtime};

fn choices() -> (Runtime<AppState>, String, TabId) {
    let mut state = AppState::new(Some("https://outside.example/"));
    state.browser.append_deferred_tabs(
        (0..300)
            .map(|i| {
                IncomingTab::fixture(
                    TabSection::Regular,
                    &format!("https://example.org/page/{i}"),
                    &format!("Article {i}"),
                    "Reading",
                )
            })
            .collect(),
    );
    let last = state.browser.tabs().last().unwrap().id();
    let folder = state.browser.folders()[0].id;
    state.browser.set_folder_collapsed(folder, true);
    let mut ui = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    ui.poll = Some(crate::app::poll);
    ui.set_system_reduced_motion(true);
    settle(&mut ui);
    (ui, format!("folder-{}", folder.raw()), last)
}

fn key(ui: &mut Runtime<AppState>, key: Key) {
    ui.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(ui);
}

fn check_window(ui: &Runtime<AppState>, prefix: &str, target: TabId) {
    let rows: Vec<_> = ui
        .elements()
        .into_iter()
        .filter(|node| {
            !node.exiting
                && node.key.as_deref().is_some_and(|key| {
                    key.strip_prefix(prefix)
                        .is_some_and(|s| s.parse::<u64>().is_ok())
                })
        })
        .collect();
    assert!(
        (1..40).contains(&rows.len()),
        "{prefix} mounted {} options",
        rows.len()
    );
    let key = format!("{prefix}{}", target.raw());
    let row = rows
        .iter()
        .find(|row| row.key.as_deref() == Some(&key))
        .unwrap_or_else(|| panic!("{key} must mount"));
    assert!(
        row.visible[3] >= row.rect[3] - 0.5,
        "{key}: {:?} {:?}",
        row.rect,
        row.visible
    );
}

fn search(ui: &mut Runtime<AppState>, header: &str) {
    let [x, y, w, h] = ui.presented(header).unwrap().0;
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    settle(ui);
    press_center(ui, "folder-panel-input");
}

#[test]
fn reverse_ctrl_tab_reveals_an_unmounted_option_and_commits_it_on_release() {
    let (mut ui, _, last) = choices();
    ui.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
    });
    settle(&mut ui);
    check_window(&ui, "quick-tab-", last);
    ui.physical_input(PhysicalInput::Modifiers(Mods::default()));
    settle(&mut ui);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), last);
}

#[test]
fn tab_search_reveals_virtual_rows_and_resets_scroll_after_an_edit() {
    let (mut ui, _, last) = choices();
    ui.set_viewport(crate::ui::theme::WINDOW_MIN_SIZE, 1.0);
    ui.update(crate::ui::tab_switcher::search);
    settle(&mut ui);
    key(&mut ui, Key::Up);
    check_window(&ui, "quick-tab-", last);
    key(&mut ui, Key::Text("org/page/29".into()));
    check_window(&ui, "quick-tab-", ui.state.browser.tabs()[30].id());
    key(&mut ui, Key::Up);
    key(&mut ui, Key::Enter);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), last);
}

#[test]
fn invoking_tab_search_again_reveals_the_first_result_after_wrapping() {
    let (mut ui, _, last) = choices();
    let first = ui.state.browser.active_tab().unwrap().id();
    let open = |state: &mut AppState, tx: &mut elaris_ui::Tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::SearchTabs, tx);
    };
    ui.update(open);
    settle(&mut ui);
    key(&mut ui, Key::Up);
    check_window(&ui, "quick-tab-", last);
    ui.update(open);
    settle(&mut ui);
    check_window(&ui, "quick-tab-", first);
    key(&mut ui, Key::Enter);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), first);
}

#[test]
fn folder_search_reaches_unmounted_tabs_resets_the_scroll_and_tracks_renames() {
    let (mut ui, header, last) = choices();
    search(&mut ui, &header);
    ui.update(|_, tx| tx.scroll_to_instant("folder-panel-list", 0.0, 40_000.0));
    settle(&mut ui);
    check_window(&ui, "folder-panel-tab-", last);
    key(&mut ui, Key::Text("article 29".into()));
    let first = ui.state.browser.tabs()[30].id();
    check_window(&ui, "folder-panel-tab-", first);
    for _ in 0..10 {
        key(&mut ui, Key::Down);
    }
    ui.update(|state, _| state.browser.rename_tab(last, "Article 299 — Read next"));
    settle(&mut ui);
    check_window(&ui, "folder-panel-tab-", last);
    key(&mut ui, Key::Enter);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), last);
}

#[test]
fn folder_search_matches_the_title_shown_after_a_rename() {
    let (mut ui, header, last) = choices();
    search(&mut ui, &header);
    key(&mut ui, Key::Text("moonrise".into()));
    assert!(ui.presented("folder-panel-empty").is_some());
    ui.update(|state, _| state.browser.rename_tab(last, "Moonrise"));
    settle(&mut ui);
    check_window(&ui, "folder-panel-tab-", last);
    key(&mut ui, Key::Enter);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), last);
}

#[test]
fn split_choices_reach_the_last_tab_without_building_the_entire_folder() {
    let (mut ui, _, last) = choices();
    ui.update(|state, tx| state.add_split_pane(false, tx));
    settle(&mut ui);
    key(&mut ui, Key::End);
    check_window(&ui, "split-choice-", last);
    key(&mut ui, Key::Enter);
    assert!(ui.state.browser.visible_tabs().contains(&Some(last)));
}

#[test]
fn a_split_choice_follows_the_tab_when_an_earlier_candidate_closes() {
    let (mut ui, _, _) = choices();
    let first = ui.state.browser.tabs()[1].id();
    let second = ui.state.browser.tabs()[2].id();
    ui.update(|state, tx| state.add_split_pane(false, tx));
    settle(&mut ui);
    key(&mut ui, Key::Down);
    ui.update(|state, _| state.browser.close_tab(first));
    settle(&mut ui);
    key(&mut ui, Key::Enter);
    assert!(ui.state.browser.visible_tabs().contains(&Some(second)));
}

#[test]
fn losing_the_selected_split_choice_does_not_open_its_neighbour() {
    let (mut ui, _, last) = choices();
    ui.set_viewport((1440.0, 820.0), 1.0);
    let second = ui.state.browser.tabs()[2].id();
    ui.update(|state, tx| state.add_split_pane(false, tx));
    settle(&mut ui);
    key(&mut ui, Key::Down);
    assert!(enter_hint(&ui));
    ui.update(|state, _| state.browser.close_tab(second));
    settle(&mut ui);
    assert!(!enter_hint(&ui));
    key(&mut ui, Key::Enter);
    assert!(ui.state.has_split_picker());
    key(&mut ui, Key::End);
    assert!(enter_hint(&ui));
    key(&mut ui, Key::Enter);
    assert!(ui.state.browser.visible_tabs().contains(&Some(last)));
}

fn enter_hint(ui: &Runtime<AppState>) -> bool {
    ui.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref() == Some("Enter") && e.visible[2] > 0.0)
}

#[test]
fn an_empty_split_picker_only_offers_new_tab_on_enter_if_it_started_empty() {
    for started_empty in [true, false] {
        let mut state = AppState::new(Some("https://first.example/"));
        if !started_empty {
            state.browser.open_tab("second.example").unwrap();
        }
        let mut ui = Runtime::new(state, crate::ui::view, (1440.0, 820.0), Env::default());
        ui.poll = Some(crate::app::poll);
        ui.set_system_reduced_motion(true);
        settle(&mut ui);
        ui.update(|state, tx| state.add_split_pane(false, tx));
        settle(&mut ui);
        if !started_empty {
            let only = ui.state.split_selection.unwrap();
            ui.update(|state, _| state.browser.close_tab(only));
            settle(&mut ui);
        }
        assert!(ui.state.has_split_picker());
        assert_eq!(ui.state.split_candidates().count(), 0);
        assert_eq!(enter_hint(&ui), started_empty);
        key(&mut ui, Key::Enter);
        assert_eq!(ui.state.has_split_picker(), !started_empty);
        assert_eq!(
            ui.state.browser.tabs().len(),
            if started_empty { 2 } else { 1 }
        );
    }
}

#[test]
fn a_short_split_picker_keeps_its_list_and_footer_in_the_empty_pane() {
    let (mut ui, _, _) = choices();
    ui.set_viewport(crate::ui::theme::WINDOW_MIN_SIZE, 1.0);
    ui.update(|state, tx| state.add_split_pane(true, tx));
    settle(&mut ui);
    let elements = ui.elements();
    let find = |key| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
    };
    let picker = find(crate::ui::viewport::PICKER);
    let list = find("split-picker-results");
    assert!(list.visible[3] >= 46.0);
    assert!(
        picker.visible[3] >= picker.rect[3] - 0.5,
        "{:?} {:?}",
        picker.rect,
        picker.visible
    );
    let footer = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("Cancel"))
        .unwrap();
    assert!(footer.visible[3] >= footer.rect[3] - 0.5);
}
