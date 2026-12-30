// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::split::Split;
use crate::shortcuts::{Shortcut, dispatch};
use elaris_core::context::{ContainerId, ProfileId};
use std::sync::Arc;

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
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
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
        let work = state
            .browser
            .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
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
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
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
fn a_space_made_after_a_delete_does_not_take_the_deleted_spaces_tabs() {
    let (mut state, _) = window();
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(work, &mut Tx::default());
    state.browser.open_tab("work.test").unwrap();
    state.clear_regular_tabs();
    state.browser.delete_space(work).unwrap();
    let home = state
        .browser
        .create_space("Home", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    assert_ne!(home, work, "a deleted space's id stays unused");
    // Reopening the Work tab finds its space gone, rather than putting it in Home.
    rescue(&mut state);
    assert!(state.browser.tabs().iter().all(|tab| tab.space() != home));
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
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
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

/// Opens a favourite in `space` and closes it for good.
fn close_favourite_in(state: &mut AppState, space: elaris_session::spaces::SpaceId) {
    state.switch_space(space, &mut Tx::default());
    let tab = state.browser.open_tab("fav.test").unwrap();
    state
        .browser
        .move_tab_to(tab, TabSection::Favourite, 0)
        .unwrap();
    state.close_now(tab);
    assert!(state.browser.tab(tab).is_none());
}

fn favourites(state: &AppState) -> Vec<&str> {
    state
        .browser
        .section_tabs(TabSection::Favourite)
        .map(|tab| tab.url.as_str())
        .collect()
}

#[test]
fn a_shared_favourite_reopens_after_the_space_it_closed_in_is_deleted() {
    let (mut state, _) = window();
    let home = state.browser.active_space();
    let default = elaris_core::context::ProfileId::DEFAULT;
    let work = state
        .browser
        .create_space("Work", None, None, default)
        .unwrap();
    close_favourite_in(&mut state, work);
    state.browser.delete_space(work);
    rescue(&mut state);
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(favourites(&state), ["https://fav.test"]);
    assert!(state.recently_closed().is_empty());
}

#[test]
fn a_separate_favourite_reopens_in_its_own_space() {
    let (mut state, _) = window();
    let home = state.browser.active_space();
    let default = elaris_core::context::ProfileId::DEFAULT;
    let work = state
        .browser
        .create_space("Work", None, None, default)
        .unwrap();
    state.browser.set_separate_favourites(true);
    close_favourite_in(&mut state, work);
    state.switch_space(home, &mut Tx::default());
    rescue(&mut state);
    assert_eq!(state.browser.active_space(), work);
    assert_eq!(favourites(&state), ["https://fav.test"]);
}

#[test]
fn a_favourite_no_space_can_show_stays_in_the_closed_list() {
    let (mut state, [first, ..]) = window();
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let work = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.close(first);
    close_favourite_in(&mut state, work);
    state.browser.delete_space(work);
    assert_eq!(state.browser.tabs().len(), 2);

    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 3, "the older tab reopens");
    assert!(urls(&state).contains(&"https://first.test"));
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 3, "no tab opens out of sight");
    assert_eq!(state.recently_closed().len(), 1);

    let work = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    rescue(&mut state);
    assert_eq!(state.browser.active_space(), work);
    assert_eq!(favourites(&state), ["https://fav.test"]);
    assert!(state.recently_closed().is_empty());
}

/// A window with a "Clients" container, and its storage, which must outlive it.
fn window_with_container() -> (
    tempfile::TempDir,
    Arc<crate::profiles::Profiles>,
    AppState,
    ContainerId,
) {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let id = host
        .services(ProfileId::DEFAULT)
        .unwrap()
        .lease()
        .create_container("Clients", "blue")
        .unwrap();
    (root, host, AppState::new(Some("home.test")), id)
}

fn open_client(state: &mut AppState, id: ContainerId, url: &str) -> TabId {
    state.open_in_container(ProfileId::DEFAULT, id, url, &mut Tx::default());
    state.browser.active_tab().unwrap().id()
}

fn delete_container(state: &mut AppState, id: ContainerId) {
    state.container_delete = Some((ProfileId::DEFAULT, id));
    state.delete_container(&mut Tx::default());
    assert_eq!(state.profile_error, None);
}

fn closed_urls(state: &AppState) -> Vec<&str> {
    state
        .recently_closed()
        .iter()
        .map(|entry| entry.url.as_str())
        .collect()
}

#[test]
fn an_unrestorable_address_does_not_block_older_tabs_or_create_an_empty_folder() {
    for in_folder in [false, true] {
        let (mut state, [_, docs, _]) = window();
        state.close(docs);
        let url = "blob:https://example.test/temporary";
        let blob = state.browser.insert_tab(url.into(), ProfileId::DEFAULT);
        if in_folder {
            let folder = state.browser.create_folder(&[blob], "Files").unwrap();
            state.close_folder(folder, &mut Tx::default());
        } else {
            state.close(blob);
        }

        rescue(&mut state);
        assert_eq!(active_url(&state), "https://middle.test");
        assert_eq!(closed_urls(&state), [url]);
        rescue(&mut state);
        assert!(state.browser.folders().is_empty());
        assert_eq!(closed_urls(&state), [url]);
    }
}

#[test]
fn already_open_settings_do_not_block_reopening_an_older_tab() {
    let (mut state, [_, docs, _]) = window();
    state.close(docs);
    let settings = state.browser.open_tab("elaris://settings").unwrap();
    state.close(settings);
    let replacement = state.browser.open_tab("elaris://settings").unwrap();

    rescue(&mut state);
    assert_eq!(active_url(&state), "https://middle.test");
    assert!(state.browser.tab(replacement).is_some());
    assert_eq!(closed_urls(&state), ["elaris://settings"]);
    state.browser.navigate(replacement, "example.test").unwrap();
    rescue(&mut state);
    assert_eq!(active_url(&state), "elaris://settings");
    assert!(state.recently_closed().is_empty());
}

#[test]
fn a_partial_reopen_keeps_the_split_for_a_later_shortcut() {
    for via_toast in [true, false] {
        let mut state = AppState::new(Some("keep.test"));
        let keep = state.browser.active_tab().unwrap().id();
        let page = state.browser.open_tab("plain.test").unwrap();
        let settings = state.browser.open_tab("elaris://settings").unwrap();
        state.browser.split = Split::of(&[page, settings], 0.4);
        state.activate(page);
        state.close_others(keep);
        let replacement = state.browser.open_tab("elaris://settings").unwrap();
        if via_toast {
            undo(&mut state);
        } else {
            rescue(&mut state);
        }
        assert_eq!(closed_urls(&state), ["elaris://settings"]);
        state.browser.navigate(replacement, "new.test").unwrap();
        state.close(replacement);
        rescue(&mut state);
        assert_eq!(active_url(&state), "https://new.test");
        rescue(&mut state);
        assert_eq!(active_url(&state), "https://plain.test");
        let split = state.browser.displayed_split().unwrap();
        let panes: Vec<_> = split
            .tabs()
            .map(|id| state.browser.tab(id).unwrap().url.as_str())
            .collect();
        assert_eq!(panes, ["https://plain.test", "elaris://settings"]);
    }
}

#[test]
fn retrying_a_partial_reopen_respects_exit_split_view() {
    let mut state = AppState::new(Some("first.test"));
    let first = state.browser.active_tab().unwrap().id();
    let keep = state.browser.open_tab("keep.test").unwrap();
    state.browser.open_tab("elaris://settings").unwrap();
    state.browser.split = Split::of(&[first, keep], 0.4);
    state.activate(keep);
    state.close_others(keep);
    let replacement = state.browser.open_tab("elaris://settings").unwrap();

    rescue(&mut state);
    assert_eq!(closed_urls(&state), ["elaris://settings"]);
    let reopened = state.browser.tabs()[0].id();
    assert!(state.browser.displayed_split() == Split::of(&[reopened, keep], 0.4));
    state.exit_split_of(keep, &mut Tx::default());
    assert!(state.browser.splits().next().is_none());

    state.browser.navigate(replacement, "new.test").unwrap();
    rescue(&mut state);
    assert_eq!(active_url(&state), "elaris://settings");
    assert_eq!(state.browser.tabs().len(), 4);
    assert!(state.browser.splits().next().is_none());
}

#[test]
fn a_tab_of_a_deleted_container_does_not_block_older_closes() {
    let (_root, _host, mut state, id) = window_with_container();
    let docs = state.browser.open_tab("docs.test").unwrap();
    state.close(docs);
    let client = open_client(&mut state, id, "https://client.test");
    state.close(client);
    delete_container(&mut state, id);

    rescue(&mut state);
    assert_eq!(active_url(&state), "https://docs.test");
    let open = state.browser.tabs().len();
    // Erased containers leave nothing behind for a second Undo.
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), open);
    assert!(closed_urls(&state).is_empty());
    assert!(!state.toasts.shown.is_empty());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_group_reopens_without_its_tabs_of_a_deleted_container() {
    let (_root, _host, mut state, id) = window_with_container();
    let home = state.browser.active_tab().unwrap().id();
    let docs = state.browser.open_tab("docs.test").unwrap();
    state.close(docs);
    let first = open_client(&mut state, id, "https://client.test");
    let plain = state
        .browser
        .open_tab_as("plain.test", ProfileId::DEFAULT)
        .unwrap();
    let last = open_client(&mut state, id, "https://invoice.test");
    state.activate(home);
    state.close_others(home);
    assert!(
        [first, plain, last]
            .iter()
            .all(|tab| state.browser.tab(*tab).is_none())
    );
    delete_container(&mut state, id);

    rescue(&mut state);
    assert_eq!(urls(&state), ["https://home.test", "https://plain.test"]);
    rescue(&mut state);
    assert_eq!(active_url(&state), "https://docs.test");
    assert_eq!(state.browser.tabs().len(), 3);
    assert!(closed_urls(&state).is_empty());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_folder_of_a_deleted_container_is_neither_rebuilt_empty_nor_in_the_way() {
    let (_root, _host, mut state, id) = window_with_container();
    let docs = state.browser.open_tab("docs.test").unwrap();
    state.close(docs);
    let client = open_client(&mut state, id, "https://client.test");
    let folder = state.browser.create_folder(&[client], "Clients").unwrap();
    state.close_folder(folder, &mut Tx::default());
    let undo = state.toasts.shown.last().unwrap().id;
    delete_container(&mut state, id);

    crate::toast::Toasts::run_action(&mut state, undo, &mut Tx::default());
    assert!(state.browser.folders().is_empty());
    rescue(&mut state);
    assert_eq!(active_url(&state), "https://docs.test");
    assert!(state.browser.folders().is_empty());
    assert!(closed_urls(&state).is_empty());
    crate::app::unregister_window(state.window_id);
}

/// Damaged storage can be repaired, so what it keeps from reopening stays in the closed list even
/// when the group was larger than the list.
#[test]
fn pages_left_out_of_a_large_group_stay_in_the_closed_list() {
    let (_root, _host, mut state, id) = window_with_container();
    let home = state.browser.active_tab().unwrap().id();
    open_client(&mut state, id, "https://first.test");
    for _ in 0..RECENTLY_CLOSED_LIMIT {
        state
            .browser
            .open_tab_as("plain.test", ProfileId::DEFAULT)
            .unwrap();
    }
    // At the end of the list, past what the closed list holds.
    let site = state.browser.site(ProfileId::DEFAULT, id).unwrap();
    let space = state.browser.active_space();
    state
        .browser
        .restore_tab_into("last.test", "", true, TabSection::Regular, space, site)
        .unwrap();
    state.activate(home);
    state.close_others(home);
    let lease = Arc::clone(state.browser.profile_lease(ProfileId::DEFAULT).unwrap());
    damage_container(&lease, id);
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), RECENTLY_CLOSED_LIMIT + 1);
    let mut left = closed_urls(&state);
    left.sort();
    assert_eq!(left, ["https://first.test", "https://last.test"]);
    crate::app::unregister_window(state.window_id);
}

/// Runs the close toast's Undo, after showing what closing queued as the next frame does.
fn undo(state: &mut AppState) {
    let id = close_toast(state).expect("closing offers Undo").0;
    crate::toast::Toasts::run_action(state, id, &mut Tx::default());
}

fn close_toast(state: &mut AppState) -> Option<(u64, String)> {
    state.show_closed_toasts(&mut Tx::default());
    let shown = state.toasts.shown.last()?;
    assert!(shown.toast.action.is_some());
    Some((shown.id, shown.toast.message.clone()))
}

#[test]
fn closing_other_tabs_offers_one_undo_that_restores_them_in_place() {
    let (mut state, [a, b, c]) = window();
    let folder = state.browser.create_folder(&[a], "Group").unwrap();
    state.browser.restore_favicon(c, 1, 1, vec![9, 8, 7, 255]);
    state.browser.rename_tab(c, "Mine");
    state.activate(c);
    let before = urls(&state)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    state.close_others(b);
    assert_eq!(urls(&state), ["https://middle.test"]);
    assert_eq!(close_toast(&mut state).unwrap().1, "2 tabs closed");
    undo(&mut state);
    assert_eq!(urls(&state), before);
    assert_eq!(state.browser.folder_tabs(folder).count(), 1);
    let back = state.browser.active_tab().unwrap();
    assert_eq!(back.url, "https://last.test");
    assert_eq!(back.custom_title(), Some("Mine"));
    assert_eq!(back.favicon_data.as_ref().unwrap().rgba(), [9, 8, 7, 255]);
    assert!(state.recently_closed().is_empty());
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 3);
}

#[test]
fn a_missed_sibling_does_not_push_a_reopened_tab_past_the_kept_tab() {
    for in_folder in [false, true] {
        let (mut state, [a, b, c]) = window();
        if in_folder {
            state.browser.create_folder(&[a, b, c], "Group").unwrap();
        }
        let blob = "blob:https://first.test/temporary";
        state.browser.tab_mut(a).unwrap().url = blob.to_owned();
        state.close_others(c);
        undo(&mut state);
        assert_eq!(urls(&state), ["https://middle.test", "https://last.test"]);
        assert_eq!(closed_urls(&state), [blob]);
    }
}

#[test]
fn independent_closes_keep_sibling_order_in_either_undo_order() {
    for section in [TabSection::Pinned, TabSection::Favourite] {
        for count in [2, 3] {
            for oldest_first in [true, false] {
                let (mut state, tabs) = window();
                for (slot, &id) in tabs[..count].iter().enumerate() {
                    state.browser.move_tab_to(id, section, slot).unwrap();
                }
                state.close_now(tabs[0]);
                let first = close_toast(&mut state).unwrap().0;
                state.close_now(tabs[1]);
                let second = close_toast(&mut state).unwrap().0;
                let (first, second) = if oldest_first {
                    (first, second)
                } else {
                    (second, first)
                };
                crate::toast::Toasts::run_action(&mut state, first, &mut Tx::default());
                let new = state.browser.open_tab("new.test").unwrap();
                state.browser.move_tab_to(new, section, 0).unwrap();
                crate::toast::Toasts::run_action(&mut state, second, &mut Tx::default());
                assert_eq!(
                    urls(&state),
                    [
                        "https://new.test",
                        "https://first.test",
                        "https://middle.test",
                        "https://last.test",
                    ]
                );
            }
        }
    }
}

#[test]
fn three_independent_closes_keep_their_order_across_pending_siblings() {
    for section in [TabSection::Pinned, TabSection::Favourite] {
        for order in [
            [0, 2, 1],
            [0, 1, 2],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let (mut state, tabs) = window();
            let regular = state.browser.open_tab("regular.test").unwrap();
            state.activate(regular);
            for (slot, tab) in tabs.into_iter().enumerate() {
                state.browser.move_tab_to(tab, section, slot).unwrap();
            }
            let actions = tabs.map(|tab| {
                state.close_now(tab);
                close_toast(&mut state).unwrap().0
            });
            let mut expected = vec![
                "https://first.test",
                "https://middle.test",
                "https://last.test",
            ];
            for (step, index) in order.into_iter().enumerate() {
                crate::toast::Toasts::run_action(&mut state, actions[index], &mut Tx::default());
                // With C back first, A must find C through B even if slot zero has changed.
                if step == 0 && index == 2 {
                    let new = state.browser.open_tab("new.test").unwrap();
                    state.browser.move_tab_to(new, section, 0).unwrap();
                    expected.insert(0, "https://new.test");
                }
            }
            let actual: Vec<_> = state
                .browser
                .section_tabs(section)
                .map(|tab| tab.url.as_str())
                .collect();
            assert_eq!(actual, expected, "{section:?} undo order {order:?}");
        }
    }
}

#[test]
fn undo_respects_a_pin_moved_between_closes() {
    for mirrored in [false, true] {
        let (mut state, [a, b, c]) = window();
        let moved = state.browser.open_tab("moved.test").unwrap();
        let regular = state.browser.open_tab("regular.test").unwrap();
        state.activate(regular);
        let mut pins = [a, b, c, moved];
        if mirrored {
            pins.reverse();
        }
        for (slot, pin) in pins.into_iter().enumerate() {
            state
                .browser
                .move_tab_to(pin, TabSection::Pinned, slot)
                .unwrap();
        }
        state.close_now(a);
        let first = close_toast(&mut state).unwrap().0;
        state.close_now(b);
        state
            .browser
            .move_tab_to(moved, TabSection::Pinned, usize::from(mirrored))
            .unwrap();
        state.close_now(c);
        let last = close_toast(&mut state).unwrap().0;

        for action in [first, last] {
            crate::toast::Toasts::run_action(&mut state, action, &mut Tx::default());
        }
        let mut expected = [
            "https://first.test",
            "https://moved.test",
            "https://last.test",
        ];
        if mirrored {
            expected.reverse();
        }
        let pins: Vec<_> = state
            .browser
            .section_tabs(TabSection::Pinned)
            .map(|tab| tab.url.as_str())
            .collect();
        assert_eq!(pins, expected);
        assert_eq!(closed_urls(&state), ["https://middle.test"]);
    }
}

#[test]
fn only_closes_that_lose_more_than_one_ordinary_tab_offer_undo() {
    let (mut state, [a, b, _]) = window();
    state.close(a);
    assert!(close_toast(&mut state).is_none());
    for (section, message) in [
        (TabSection::Pinned, "Pinned tab closed"),
        (TabSection::Favourite, "Favourite closed"),
    ] {
        let tab = state.browser.open_tab("kept.test").unwrap();
        state.browser.move_tab_to(tab, section, 0).unwrap();
        let page = state.browser.tab(tab).unwrap().pinned_page().cloned();
        state.activate(b);
        state.close_now(tab);
        assert_eq!(close_toast(&mut state).unwrap().1, message);
        undo(&mut state);
        let back = state.browser.section_tabs(section).next().unwrap();
        assert_eq!(back.pinned_page().cloned(), page);
        assert_eq!(active_url(&state), "https://middle.test");
    }
}

#[test]
fn the_toast_and_the_shortcut_never_reopen_a_tab_twice() {
    let (mut state, [a, ..]) = window();
    state.close_others(a);
    let (toast, _) = close_toast(&mut state).unwrap();
    rescue(&mut state);
    assert_eq!(state.browser.tabs().len(), 3);
    crate::toast::Toasts::run_action(&mut state, toast, &mut Tx::default());
    assert_eq!(state.browser.tabs().len(), 3);
    let last = &state.toasts.shown.last().unwrap().toast;
    assert_eq!(last.message, "Already reopened");

    // One of them comes back alone first.
    let a = state.browser.tabs()[0].id();
    state.close_others(a);
    let (toast, _) = close_toast(&mut state).unwrap();
    state.reopen_recently_closed(0).unwrap();
    crate::toast::Toasts::run_action(&mut state, toast, &mut Tx::default());
    assert_eq!(state.browser.tabs().len(), 3);
    assert!(state.recently_closed().is_empty());
}

#[test]
fn a_group_in_overflow_tracks_individually_reopened_panes() {
    let (mut state, [_, b, c]) = window();
    let keep = state.browser.open_tab("keep.test").unwrap();
    state.browser.split = Split::of(&[b, c], 0.4);
    state.activate(b);
    state.close_others(keep);
    let (toast, _) = close_toast(&mut state).unwrap();
    state.reopen_recently_closed(0).unwrap();

    // Displace both remaining panes, then bring just the first one back into history.
    for _ in 0..RECENTLY_CLOSED_LIMIT {
        let newer = state.browser.open_tab("new.test").unwrap();
        state.close(newer);
    }
    rescue(&mut state);
    let index = RECENTLY_CLOSED_LIMIT - 1;
    assert_eq!(state.recently_closed()[index].id, b);
    let middle = state.reopen_recently_closed(index).unwrap();
    state.activate(keep);
    crate::toast::Toasts::run_action(&mut state, toast, &mut Tx::default());
    assert_eq!(state.browser.active_tab().unwrap().id(), middle);
    let split = state.browser.displayed_split().unwrap();
    let last = split.tabs().nth(1).unwrap();
    assert_eq!(state.browser.tab(last).unwrap().url, "https://last.test");
    assert!(Some(split) == Split::of(&[middle, last], 0.4));
}

#[test]
fn undo_returns_to_the_original_space_without_stealing_the_screen() {
    let (mut state, [a, _, c]) = window();
    state.activate(c);
    state.close_others(a);
    let home = state.browser.active_space();
    let work = state
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(work, &mut Tx::default());
    let other = state.browser.open_tab("work.test").unwrap();
    state.activate(other);
    undo(&mut state);
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(urls(&state).len(), 3);
    assert_eq!(active_url(&state), "https://first.test");
    assert_eq!(state.browser.tab(other).unwrap().space(), work);
}

#[test]
fn undoing_a_large_close_gives_back_the_older_history_it_pushed_out() {
    let (mut state, [a, b, _]) = window();
    state.close(b);
    let before = state.recently_closed().to_vec();
    for _ in 0..RECENTLY_CLOSED_LIMIT + 2 {
        state.browser.open_tab("another.test").unwrap();
    }
    state.close_others(a);
    assert!(
        !state
            .recently_closed()
            .iter()
            .any(|entry| entry.is(&before[0]))
    );
    undo(&mut state);
    assert_eq!(state.recently_closed(), before);
}

#[test]
fn an_ordinary_close_displaces_the_oldest_history_while_pin_undo_is_live() {
    let (mut state, [pin, ordinary, _]) = window();
    for n in 0..RECENTLY_CLOSED_LIMIT {
        let old = state.browser.open_tab(&format!("old{n}.test")).unwrap();
        state.close(old);
    }
    let mut expected = state.recently_closed().to_vec();
    expected.pop();
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    state.close_now(pin);
    state.close(ordinary);
    undo(&mut state);
    assert_eq!(state.recently_closed()[0].url, "https://middle.test");
    assert_eq!(&state.recently_closed()[1..], expected);
}

#[test]
fn only_live_pin_actions_hold_displaced_history() {
    let (mut state, _) = window();
    for n in 0..RECENTLY_CLOSED_LIMIT * 4 {
        let pin = state.browser.open_tab(&format!("pin{n}.test")).unwrap();
        state
            .browser
            .move_tab_to(pin, TabSection::Pinned, 0)
            .unwrap();
        state.close_now(pin);
        close_toast(&mut state).unwrap();
    }
    let live = state.toasts.shown.len();
    assert_eq!(state.closed_overflow.borrow().entries.len(), live);
    let oldest = state.toasts.shown[0].id;
    assert!(state.toasts.dismiss(oldest));
    assert_eq!(state.closed_overflow.borrow().entries.len(), live - 1);
    for _ in 1..live {
        undo(&mut state);
    }
    assert!(state.closed_overflow.borrow().entries.is_empty());
    assert_eq!(state.recently_closed().len(), RECENTLY_CLOSED_LIMIT);
    let newest = RECENTLY_CLOSED_LIMIT * 4 - live;
    for (offset, entry) in state.recently_closed().iter().enumerate() {
        assert_eq!(entry.url, format!("https://pin{}.test", newest - offset));
    }
}

#[test]
fn a_page_that_stays_closes_nothing_and_offers_no_undo() {
    use crate::engine::{Engine, Update};
    for approved in [false, true] {
        let (mut state, [a, b, c]) = window();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        for tab in [a, b, c] {
            state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        }
        state.close_others(a);
        for (tab, answer) in [(b, true), (c, approved)] {
            assert!(close_toast(&mut state).is_none());
            fake.updates
                .send(Update::CloseDecision(tab, answer))
                .unwrap();
            let polled = state.browser.poll();
            state.poll_tab_close(&polled, &mut Tx::default());
        }
        assert_eq!(state.browser.tabs().len(), if approved { 1 } else { 3 });
        assert_eq!(close_toast(&mut state).is_some(), approved);
    }
}

#[test]
fn undoing_a_close_in_a_private_window_keeps_it_private() {
    let mut state = AppState::new_private_window_with_url("https://a.example/");
    let first = state.browser.active_tab().unwrap().id();
    state.browser.open_tab("https://b.example/").unwrap();
    state.browser.open_tab("https://c.example/").unwrap();
    state.close_others(first);
    undo(&mut state);
    assert_eq!(state.browser.tabs().len(), 3);
    assert!(state.browser.private && state.storage.is_none());
}

#[test]
fn undo_stays_put_when_no_closed_page_can_reopen() {
    let (mut state, [a, b, c]) = window();
    for tab in [b, c] {
        let tab = state.browser.tab_mut(tab).unwrap();
        tab.set_profile(crate::profiles::other_profile_id());
    }
    state.close_others(a);
    let work = state
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(work, &mut Tx::default());
    undo(&mut state);
    assert_eq!(state.browser.active_space(), work);
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(state.recently_closed().len(), 2);
}

#[test]
fn undo_shows_the_tab_that_was_active_when_another_cannot_reopen() {
    let (_root, _host, mut state, id) = window_with_container();
    let home = state.browser.active_tab().unwrap().id();
    open_client(&mut state, id, "https://client.test");
    let active = state
        .browser
        .open_tab_as("active.test", ProfileId::DEFAULT)
        .unwrap();
    state.activate(active);
    state.close_others(home);
    let lease = Arc::clone(state.browser.profile_lease(ProfileId::DEFAULT).unwrap());
    damage_container(&lease, id);
    undo(&mut state);
    assert_eq!(closed_urls(&state), ["https://client.test"]);
    assert_eq!(active_url(&state), "https://active.test");
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_page_a_large_undo_cannot_reopen_stays_ahead_of_older_history() {
    let (_root, _host, mut state, id) = window_with_container();
    let home = state.browser.active_tab().unwrap().id();
    for _ in 0..RECENTLY_CLOSED_LIMIT {
        let old = state
            .browser
            .open_tab_as("older.test", ProfileId::DEFAULT)
            .unwrap();
        state.close(old);
    }
    for _ in 0..RECENTLY_CLOSED_LIMIT + 1 {
        state
            .browser
            .open_tab_as("plain.test", ProfileId::DEFAULT)
            .unwrap();
    }
    // The last in the list closes first, so the closed list no longer holds it.
    let site = state.browser.site(ProfileId::DEFAULT, id).unwrap();
    let space = state.browser.active_space();
    state
        .browser
        .restore_tab_into("last.test", "", true, TabSection::Regular, space, site)
        .unwrap();
    state.activate(home);
    state.close_others(home);
    let lease = Arc::clone(state.browser.profile_lease(ProfileId::DEFAULT).unwrap());
    damage_container(&lease, id);
    undo(&mut state);
    let left = closed_urls(&state);
    assert_eq!(left.len(), RECENTLY_CLOSED_LIMIT);
    assert_eq!(left[0], "https://last.test");
    assert!(left[1..].iter().all(|url| *url == "https://older.test"));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn undo_stays_put_and_says_why_when_a_closed_address_cannot_reopen() {
    let (mut state, [a, b, c]) = window();
    for tab in [b, c] {
        state.close(tab);
    }
    for _ in 0..2 {
        let url = "blob:https://example.test/temporary";
        state.browser.insert_tab(url.into(), ProfileId::DEFAULT);
    }
    state.close_others(a);
    let work = state
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(work, &mut Tx::default());
    undo(&mut state);
    assert_eq!(state.browser.active_space(), work);
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(state.recently_closed().len(), 4);
    let shown = &state.toasts.shown.last().unwrap().toast.message;
    assert_ne!(shown, "The closed page’s containers are unavailable");
}

#[test]
fn a_close_that_finishes_in_another_space_still_undoes_in_its_own() {
    use crate::engine::{Engine, Update};
    let (mut state, [a, b, c]) = window();
    let home = state.browser.active_space();
    let work = state
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    for tab in [b, c] {
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    }
    state.close_others(a);
    state.switch_space(work, &mut Tx::default());
    let current = state.browser.open_tab("work.test").unwrap();
    state.activate(current);
    for tab in [b, c] {
        fake.updates.send(Update::CloseDecision(tab, true)).unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut Tx::default());
    }
    assert_eq!(state.browser.active_tab().unwrap().id(), current);
    assert_eq!(state.browser.space_tab_count(home), 1);
    undo(&mut state);
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(state.browser.space_tab_count(home), 3);
    assert_eq!(state.browser.space_tab_count(work), 1);
}
