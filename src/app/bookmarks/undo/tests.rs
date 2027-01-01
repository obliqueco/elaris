// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::toast::Toasts;

fn messages(state: &AppState) -> Vec<&str> {
    let shown = state.toasts.shown.iter();
    shown.map(|shown| shown.toast.message.as_str()).collect()
}

fn press_undo(state: &mut AppState) {
    let shown = state.toasts.shown.last().expect("a toast is up");
    assert!(shown.toast.action.is_some(), "{}", shown.toast.message);
    let id = shown.id;
    Toasts::run_action(state, id, &mut Tx::default());
}

fn seeded() -> (AppState, [BookmarkId; 4]) {
    let mut state = AppState::new(None);
    let ids = state
        .change_bookmarks(|list| {
            let first = list.add_link(BookmarkId::BAR, "First", "https://first.example/", 1)?;
            let folder = list.add_folder(BookmarkId::BAR, "Reading", 2)?;
            let inside = list.add_link(folder, "Inside", "https://inside.example/", 3)?;
            let last = list.add_link(BookmarkId::BAR, "Last", "https://last.example/", 4)?;
            let icon = Favicon::new(1, 1, &[1, 2, 3, 255]).unwrap();
            list.fill_details("https://first.example/", None, Some(&icon));
            list.fill_details("https://inside.example/", None, Some(&icon));
            Ok([first, folder, inside, last])
        })
        .unwrap();
    (state, ids)
}

#[test]
fn undo_returns_a_bookmark_or_folder_with_its_icon_place_and_contents() {
    let (mut state, [first, folder, ..]) = seeded();
    let before = state.bookmarks().clone();
    for (id, message) in [
        (first, "Bookmark removed"),
        (folder, "Folder and 1 bookmark removed"),
    ] {
        state.remove_bookmark_with_toast(id, &mut Tx::default());
        assert!(state.bookmarks().get(id).is_none());
        assert_eq!(messages(&state), [message]);
        press_undo(&mut state);
        assert!(*state.bookmarks() == before);
        assert!(state.toasts.shown.is_empty(), "Undo works once");
    }
}

#[test]
fn undo_returns_a_whole_selection_and_other_windows_see_it() {
    let (mut state, [first, folder, _, last]) = seeded();
    let mut other = AppState::new(None);
    other.bookmarks = BookmarksState::with_list(state.bookmarks.shared_list());
    let before = state.bookmarks().clone();
    state.bookmarks.page.editing_multiple = true;
    for id in [first, folder, last] {
        state.bookmarks.page.select_row(id, Default::default());
    }
    state.confirm_delete_bookmarks(&mut Tx::default());
    assert!(state.bookmarks().bar().is_empty());
    assert_eq!(messages(&state), ["3 items removed"]);
    assert!(other.poll_bookmarks());
    press_undo(&mut state);
    assert!(*state.bookmarks() == before);
    assert!(other.poll_bookmarks());
    assert!(*other.bookmarks() == before);
}

#[test]
fn undo_leaves_a_page_bookmarked_again_alone() {
    let (mut state, [first, ..]) = seeded();
    state.remove_bookmark_with_toast(first, &mut Tx::default());
    state
        .change_bookmarks(|list| {
            list.add_link(BookmarkId::OTHER, "Mine", "https://first.example/", 9)
        })
        .unwrap();
    press_undo(&mut state);
    assert_eq!(messages(&state), ["Already bookmarked again"]);
    let list = state.bookmarks();
    let same = |link: &&Bookmark| link.url() == Some("https://first.example/");
    assert_eq!(list.links().filter(same).count(), 1);
    assert_eq!(
        list.find_url("https://first.example/").unwrap().title,
        "Mine"
    );
}

#[test]
fn a_busy_list_keeps_the_removed_bookmark_within_reach() {
    let (mut state, [first, ..]) = seeded();
    let before = state.bookmarks().clone();
    state.remove_bookmark_with_toast(first, &mut Tx::default());
    let list = state.bookmarks.shared_list();
    let writer = list.writer();
    press_undo(&mut state);
    assert_eq!(messages(&state), [BOOKMARKS_BUSY]);
    drop(writer);
    press_undo(&mut state);
    assert!(*state.bookmarks() == before);
}

#[test]
fn undo_writes_to_the_profile_it_was_removed_from() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = crate::app::tests::bookmarks::with_a_work_tab(&dir);
    let list = work.shared().bookmarks(true);
    let url = "https://work.example/";
    list.change(Some(work.storage()), |list| {
        list.add_link(BookmarkId::OTHER, "Work", url, 5)
    })
    .unwrap();
    work.storage().flush_on_close().unwrap();
    let before = list.lock().clone();
    let resume = work.storage().stall();
    state.remove_tab_bookmark(tab, url, &mut Tx::default());
    let home_space = state.browser.active_space();
    let work_space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(work_space);
    state.follow_space_profile();
    drop(resume);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert_eq!(list.lock().links().count(), 0);
    // The user has moved to a page of the window's own profile.
    state.browser.focus_space(home_space);
    state.follow_space_profile();
    press_undo(&mut state);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert!(*list.lock() == before);
    assert_eq!(state.bookmarks().links().count(), 0);
}

#[test]
fn a_private_window_undoes_without_saving() {
    let mut state = AppState::new_private_window_with_url("https://a.example/");
    let tab = state.browser.active_tab().unwrap().id();
    state.bookmark_tab(tab, false);
    let before = state.bookmarks().clone();
    let url = state.browser.active_tab().unwrap().url.clone();
    state.remove_tab_bookmark(tab, &url, &mut Tx::default());
    assert_eq!(state.bookmarks().links().count(), 0);
    press_undo(&mut state);
    assert!(*state.bookmarks() == before);
    assert!(state.storage.is_none());
}

#[test]
fn undo_after_a_write_conflict_can_retry_after_reload_without_losing_duplicates() {
    use crate::storage::{Paths, Storage};

    let dir = tempfile::tempdir().unwrap();
    let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
    let mut state = AppState::new(None);
    let mut tree = storage.take_bookmarks().unwrap();
    let url = "https://duplicate.test/";
    let first = tree.add_link(BookmarkId::BAR, "First", url, 1).unwrap();
    tree.add_link(BookmarkId::OTHER, "Survivor", url, 2)
        .unwrap();
    storage.save_bookmarks(tree.encode_toml()).unwrap();
    state.bookmarks.shared_list().apply_startup(tree);
    state.storage = Some(storage.clone());
    let mut tx = Tx::default();
    let resume = storage.stall();
    state.remove_bookmark_with_toast(first, &mut tx);
    assert!(state.toasts.shown.is_empty());
    drop(resume);
    storage.flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(messages(&state), ["Bookmark removed"]);
    let external = format!("# edited\n{}", state.bookmarks().encode_toml());
    std::fs::write(storage.bookmarks_path(), &external).unwrap();
    press_undo(&mut state);
    storage.flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(state.bookmarks().links().count(), 1);
    assert_eq!(
        std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
        external
    );
    let retry = state.toasts.shown.last().unwrap();
    assert_eq!(retry.toast.action.as_ref().unwrap().label, "Try Again");
    let retry = retry.id;
    state.reload_bookmark_file(&mut tx);
    Toasts::run_action(&mut state, retry, &mut tx);
    storage.flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    let tree = state.bookmarks();
    assert_eq!(
        tree.links()
            .map(|link| link.title.as_str())
            .collect::<Vec<_>>(),
        ["First", "Survivor"]
    );
    assert_eq!(
        std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
        tree.encode_toml()
    );
}
