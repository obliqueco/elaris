// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::split::Split;
use crate::shortcuts::{Shortcut, dispatch};

fn rescue(state: &mut AppState) {
    dispatch(state, Shortcut::ReopenClosedTab, &mut Tx::default());
}

fn window() -> (AppState, [TabId; 3]) {
    let mut state = AppState::new(Some("first.test"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("middle.test").unwrap();
    let third = state.browser.open_tab("last.test").unwrap();
    (state, [first, second, third])
}

fn urls(state: &AppState) -> Vec<&str> {
    state
        .browser
        .space_tabs()
        .map(|tab| tab.url.as_str())
        .collect()
}

#[test]
fn reopening_a_pane_preserves_its_live_partner_and_position_across_spaces() {
    let (mut state, [a, b, _]) = window();
    let home = state.browser.active_space();
    let work = state.browser.create_space("Work", None, None).unwrap();
    state.browser.split = Split::of(&[b, a], 0.36);
    state.activate(b);
    state.close(b);
    state.switch_space(work, &mut Tx::default());
    let other = state.browser.open_tab("work.test").unwrap();
    rescue(&mut state);
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(
        urls(&state),
        [
            "https://first.test",
            "https://middle.test",
            "https://last.test"
        ]
    );
    let copy = state.browser.active_tab().unwrap().id();
    assert_ne!(copy, b);
    assert!(state.browser.split == Split::of(&[copy, a], 0.36));
    assert_eq!(state.browser.tab(other).unwrap().space(), work);
}

#[test]
fn clear_again_closes_only_a_lone_silent_active_tab() {
    let (mut state, [a, _, _]) = window();
    state.activate(a);
    state.clear_inactive_tabs();
    assert_eq!(urls(&state), ["https://first.test"]);
    state.browser.tab_mut(a).unwrap().playing_audio = true;
    state.clear_inactive_tabs();
    assert!(state.browser.tab(a).is_some());
    state.browser.tab_mut(a).unwrap().playing_audio = false;
    state.clear_inactive_tabs();
    assert!(state.browser.tab(a).is_none());
    rescue(&mut state);
    assert_eq!(urls(&state), ["https://first.test"]);
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 3);
}

#[test]
fn clear_preserves_a_folder_with_an_active_or_playing_tab() {
    for playing in [false, true] {
        let (mut state, [a, b, c]) = window();
        let folder = state.browser.create_folder(&[a, b], "Group").unwrap();
        state.activate(if playing { c } else { a });
        state.browser.tab_mut(a).unwrap().playing_audio = playing;
        state.clear_inactive_tabs();
        state.clear_inactive_tabs();
        assert_eq!(state.browser.folder_tabs(folder).count(), 2);
        assert_eq!(state.browser.tab(c).is_some(), playing);
    }
}

#[test]
fn clear_inactive_preserves_visible_panes_and_audio_and_undo_restores_the_rest() {
    let (mut state, [a, b, c]) = window();
    let d = state.browser.open_tab("fourth.test").unwrap();
    let e = state.browser.open_tab("fifth.test").unwrap();
    state.browser.split = Split::of(&[a, b], 0.42);
    state.activate(b);
    state.browser.tab_mut(c).unwrap().playing_audio = true;
    state.clear_inactive_tabs();
    assert_eq!(state.browser.visible_tabs(), [Some(a), Some(b)]);
    assert!(state.browser.tab(c).unwrap().playing_audio);
    assert!(state.browser.tab(d).is_none());
    assert!(state.browser.tab(e).is_none());
    state.clear_inactive_tabs();
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 5);
    assert!(state.recently_closed().is_empty());
}

#[test]
fn clear_inactive_keeps_the_whole_background_split_playing_audio() {
    let (mut state, [a, b, c]) = window();
    state.browser.split = Split::of(&[a, b], 0.42);
    state.activate(a);
    state.activate(c);
    state.browser.tab_mut(a).unwrap().playing_audio = true;
    state.clear_inactive_tabs();
    assert_eq!(state.browser.tabs().len(), 3);
    assert_eq!(state.browser.active_tab().unwrap().id(), c);
    state.browser.tab_mut(a).unwrap().playing_audio = false;
    state.clear_inactive_tabs();
    assert_eq!(urls(&state), ["https://last.test"]);
}

#[test]
fn clear_regular_tabs_is_one_undo_even_beyond_the_individual_history_limit() {
    let (mut state, [a, b, c]) = window();
    let folder = state.browser.create_folder(&[a, b], "Group").unwrap();
    state.browser.split = Split::of(&[b, a], 0.42);
    state.activate(b);
    for _ in 0..RECENTLY_CLOSED_LIMIT {
        state.browser.open_tab("another.test").unwrap();
    }
    state.clear_regular_tabs();
    assert!(state.browser.tab(c).is_none());
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), RECENTLY_CLOSED_LIMIT + 3);
    assert_eq!(active_url(&state), "https://middle.test");
    let ids: Vec<_> = state.browser.folder_tabs(folder).map(Tab::id).collect();
    assert_eq!(ids.len(), 2);
    assert!(state.browser.split == Split::of(&[ids[1], ids[0]], 0.42));
    assert!(state.recently_closed().is_empty());
}

#[test]
fn closing_panes_in_succession_relinks_new_ids_without_duplicate_tabs() {
    let (mut state, [a, b, c]) = window();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b, c], 0.5);
    state.activate(b);
    state.close(b);
    state.close(c);
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 2);
    rescue(&mut state);
    let tabs: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(tabs.len(), 3);
    assert!(state.browser.split == Split::of(&tabs, 0.5));
    assert_eq!(active_url(&state), "https://middle.test");
}

#[test]
fn a_changed_partner_is_never_pulled_out_of_another_space_or_split() {
    for moved in [false, true] {
        let (mut state, [a, b, c]) = window();
        state.browser.split = Split::of(&[a, b], 0.5);
        state.close(b);
        let work = state.browser.create_space("Work", None, None).unwrap();
        if moved {
            assert!(state.browser.move_tab_to_space(a, work));
        } else {
            state.browser.split = Split::of(&[a, c], 0.4);
        }
        rescue(&mut state);
        assert_eq!(active_url(&state), "https://middle.test");
        if moved {
            assert_eq!(state.browser.tab(a).unwrap().space(), work);
            assert!(state.browser.splits().next().is_none());
        } else {
            assert!(
                state
                    .browser
                    .splits()
                    .any(|split| Some(*split) == Split::of(&[a, c], 0.4))
            );
        }
    }
}

#[test]
fn a_deleted_space_does_not_leak_its_tabs_into_the_active_space() {
    let (mut state, [a, b, _]) = window();
    state.close(b);
    let work = state.browser.create_space("Work", None, None).unwrap();
    state.switch_space(work, &mut Tx::default());
    state.browser.open_tab("gone.test").unwrap();
    state.clear_regular_tabs();
    state.browser.delete_space(work).unwrap();
    rescue(&mut state);
    assert_eq!(urls(&state), ["https://first.test", "https://last.test"]);
    rescue(&mut state);
    assert_eq!(active_url(&state), "https://middle.test");
    assert!(state.browser.tab(a).is_some());
}

#[test]
fn undo_is_local_to_one_window_and_never_serializes_private_history() {
    let mut private = AppState::new_private_window_with_url("https://secret.test/");
    private.browser.open_tab("https://more.test/").unwrap();
    private.clear_regular_tabs();
    let mut normal = AppState::new(Some("normal.test"));
    rescue(&mut normal);
    assert_eq!(urls(&normal), ["https://normal.test"]);
    assert!(private.session_persistence_blocked());
    assert!(private.session_snapshot().tabs.is_empty());
    rescue(&mut private);
    assert_eq!(private.browser.tabs().len(), 2);
    assert!(private.session_persistence_blocked());
}

#[test]
fn reopen_does_not_share_close_history_with_another_profile() {
    use crate::storage::Paths;
    let root = tempfile::tempdir().unwrap();
    let profiles = crate::profiles::Profiles::open(Paths::for_profile_root(root.path())).unwrap();
    let work = profiles.create("Work").unwrap();
    let services = profiles.services(work).unwrap();
    let mut window = AppState::new_in(services.shared(), Some("https://work.test/"));
    window._profile = Some(services);
    let mut normal = AppState::new(Some("normal.test"));
    assert_ne!(window.window_profile(), normal.window_profile());
    window.browser.open_tab("second.test").unwrap();
    window.clear_regular_tabs();
    rescue(&mut normal);
    assert_eq!(urls(&normal), ["https://normal.test"]);
    rescue(&mut window);
    assert_eq!(urls(&window), ["https://work.test/", "https://second.test"]);
}

#[test]
fn closing_other_tabs_rejoins_the_original_split_without_cloning_the_kept_pane() {
    let (mut state, [a, b, c]) = window();
    state.browser.split = Split::of(&[a, b], 0.44);
    state.activate(b);
    state.close_others(b);
    assert_eq!(urls(&state), ["https://middle.test"]);
    rescue(&mut state);
    assert_eq!(
        urls(&state),
        [
            "https://first.test",
            "https://middle.test",
            "https://last.test"
        ]
    );
    assert_eq!(state.browser.active_tab().unwrap().id(), b);
    assert!(state.browser.split == Split::of(&[state.browser.tabs()[0].id(), b], 0.44));
    assert!(state.browser.tab(c).is_none());
}

#[test]
fn shortcut_reopens_an_ordinary_tab_in_its_original_space_and_slot() {
    let (mut state, [_, b, _]) = window();
    let home = state.browser.active_space();
    state.close(b);
    let work = state.browser.create_space("Work", None, None).unwrap();
    state.switch_space(work, &mut Tx::default());
    state.browser.open_tab("work.test").unwrap();

    let event = KeyEvent {
        key: Key::Command('t'),
        mods: elaris_ui::Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        },
    };
    assert!(crate::shortcuts::on_key(
        &mut state,
        &event,
        &mut Tx::default()
    ));
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(active_url(&state), "https://middle.test");
    assert_eq!(
        urls(&state),
        [
            "https://first.test",
            "https://middle.test",
            "https://last.test"
        ]
    );
    assert!(state.recently_closed().is_empty());
    assert_eq!(state.browser.space_tab_count(work), 1);
}
