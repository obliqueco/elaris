// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn split_session_restores_placement_ratio_and_focused_tab() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    state
        .browser
        .move_tab_to(third, TabSection::Favourite, 0)
        .unwrap();
    state.browser.place_split(second, 0);
    state.browser.set_viewport([1008.0, 600.0]);
    state.browser.resize_split(0, 625.0);
    state.activate(first);

    let json = serde_json::to_string(&state.session_snapshot()).unwrap();
    let session: Session = serde_json::from_str(&json).unwrap();
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    let split = restored.browser.split.unwrap();
    let left = restored.browser.tab(split.panes[0].unwrap()).unwrap();
    let right = restored.browser.tab(split.panes[1].unwrap()).unwrap();
    assert_eq!(left.url, "https://two.example");
    assert_eq!(right.url, "https://one.example");
    assert_eq!(split.dividers[0], 0.625);
    assert_eq!(restored.browser.focused_side(), 1);
    assert_eq!(restored.session_snapshot(), session);
}

#[test]
fn closing_a_new_tab_returns_to_a_restored_split_with_a_visible_internal_pin() {
    let mut previous = AppState::new(Some("elaris://settings"));
    let pin = previous.browser.active_tab().unwrap().id();
    previous
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let peer = previous.browser.open_tab("elaris://history").unwrap();
    previous.browser.begin_split(pin, 0);
    previous.browser.place_split(peer, 1);

    let mut state = AppState::new(None);
    state.restore_session(&previous.session_snapshot());
    let split = state.browser.displayed_split().unwrap();
    assert_eq!(active_url(&state), "elaris://history");
    let new = state.open_tab_in_front("elaris://newtab").unwrap();
    state.close(new);
    assert_eq!(state.browser.visible_tabs(), split.panes());
}

#[test]
fn split_session_keeps_its_group_when_a_nonmember_tab_is_active() {
    let mut state = AppState::new(Some("one.example"));
    let left = state.browser.active_tab().unwrap().id();
    let right = state.browser.open_tab("two.example").unwrap();
    let other = state.browser.open_tab("three.example").unwrap();
    state.browser.place_split(left, 0);
    state.browser.place_split(right, 1);
    state.activate(other);

    let session = state.session_snapshot();
    let mut restored = AppState::new(None);
    restored.restore_session(&session);

    let restored_other = restored.browser.active_tab().unwrap().id();
    assert_ne!(restored_other, other);
    assert_eq!(
        restored.browser.tab(restored_other).unwrap().url,
        "https://three.example"
    );
    let split = restored.browser.split.unwrap();
    let left = split.panes[0].unwrap();
    let right = split.panes[1].unwrap();
    assert_eq!(
        restored.browser.tab(left).unwrap().url,
        "https://one.example"
    );
    assert_eq!(
        restored.browser.tab(right).unwrap().url,
        "https://two.example"
    );
    restored.activate(right);
    assert_eq!(restored.browser.visible_tabs(), [Some(left), Some(right)]);
}

#[test]
fn every_split_and_a_blank_page_survive_a_restart() {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let two = state.browser.open_tab("two.example").unwrap();
    let three = state.browser.open_tab("three.example").unwrap();
    let four = state.browser.open_tab("four.example").unwrap();
    state.browser.place_split(one, 0);
    state.browser.place_split(two, 1);
    state.activate(three);
    state.browser.place_split(four, 1);
    state.browser.show_no_tab();

    let session = state.session_snapshot();
    assert!(session.blank);
    assert_eq!(session.parked_splits.len(), 2);
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.active_tab().map(|tab| tab.id()), None);

    let url = |state: &AppState, id: TabId| state.browser.tab(id).unwrap().url.clone();
    for pair in [
        ["https://one.example", "https://two.example"],
        ["https://three.example", "https://four.example"],
    ] {
        let tab = restored
            .browser
            .tabs()
            .iter()
            .find(|tab| tab.url == pair[0])
            .unwrap()
            .id();
        restored.activate(tab);
        let shown: Vec<_> = restored
            .browser
            .visible_tabs()
            .into_iter()
            .flatten()
            .map(|id| url(&restored, id))
            .collect();
        assert_eq!(shown, pair);
    }
}

#[test]
fn a_split_arranged_by_hand_keeps_its_rows_across_a_restart() {
    use crate::browser::split::{PaneDrop, Split};

    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let two = state.browser.open_tab("two.example").unwrap();
    let three = state.browser.open_tab("three.example").unwrap();
    state.browser.split = Split::of(&[one, two, three], 0.5);
    state.activate(one);
    assert!(state.browser.move_pane(2, 0, PaneDrop::Above));

    let session = state.session_snapshot();
    assert_eq!(session.split.as_ref().unwrap().rows, [1, 2]);
    let mut restored = AppState::new(None);
    restored.browser.split_view_limit = 3;
    restored.restore_session(&session);
    let split = restored.browser.split.unwrap();
    assert_eq!(split.row_ranges(), [0..1, 1..3]);
    let urls: Vec<_> = split
        .tabs()
        .map(|id| restored.browser.tab(id).unwrap().url.clone())
        .collect();
    assert_eq!(
        urls,
        [
            "https://three.example",
            "https://one.example",
            "https://two.example"
        ]
    );
}

#[test]
fn a_saved_split_over_the_pane_limit_restores_its_last_panes_as_normal_tabs() {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let two = state.browser.open_tab("two.example").unwrap();
    let three = state.browser.open_tab("three.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.place_split(one, 0);
    state.browser.place_split(two, 1);
    state.browser.place_split(three, 2);
    state.activate(two);
    let session = state.session_snapshot();
    assert_eq!(session.split.as_ref().unwrap().additional, [2]);

    let mut restored = AppState::new(None);
    restored.set_split_view_limit(2);
    restored.restore_session(&session);
    let url = |id: TabId| restored.browser.tab(id).unwrap().url.clone();
    let split = restored.browser.split.unwrap();
    assert_eq!(
        split.tabs().map(url).collect::<Vec<_>>(),
        ["https://one.example", "https://two.example"]
    );
    assert_eq!(restored.browser.tabs().len(), 3);
    assert_eq!(restored.browser.tabs()[2].url, "https://three.example");
    assert!(
        restored
            .session_snapshot()
            .split
            .unwrap()
            .additional
            .is_empty()
    );
}

#[test]
fn an_open_add_pane_picker_keeps_the_split_in_the_session() {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let two = state.browser.open_tab("two.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.place_split(one, 0);
    state.browser.place_split(two, 1);
    assert!(state.browser.add_split_pane(false));

    let split = state.session_snapshot().split.unwrap();
    assert_eq!((split.left, split.right), (0, 1));
    assert!(split.additional.is_empty());
}

#[test]
fn a_parked_split_saves_and_restores_every_member() {
    let mut state = AppState::new(Some("one.example"));
    state.browser.split_view_limit = 4;
    let one = state.browser.active_tab().unwrap().id();
    state.browser.begin_split(one, 0);
    for (side, url) in ["two.example", "three.example", "four.example"]
        .into_iter()
        .enumerate()
    {
        let tab = state.browser.open_tab(url).unwrap();
        state.browser.place_split(tab, side + 1);
    }
    let other = state.browser.open_tab("five.example").unwrap();
    state.activate(other);
    state.browser.park_split();

    let session = state.session_snapshot();
    assert_eq!(session.parked_splits.len(), 1);
    assert_eq!(session.parked_splits[0].additional.len(), 2);
    let mut restored = AppState::new(None);
    restored.browser.split_view_limit = 4;
    restored.restore_session(&session);
    assert_eq!(restored.browser.parked_splits[0].tabs().count(), 4);
}
