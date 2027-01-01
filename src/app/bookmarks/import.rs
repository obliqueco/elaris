// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;

use elaris_core::bookmarks::{Bookmarks, Error};

use super::{BOOKMARKS_LOADING, BookmarkList};
use crate::storage::Storage;

impl BookmarkList {
    /// Prepare without blocking reads or edits. Only a replacement of the live
    /// tree (an edit, reload or another import) requires a new merge.
    pub(in crate::app) fn import<T>(
        &self,
        storage: Option<&Storage>,
        merge: impl Fn(&mut Bookmarks) -> Result<T, Error>,
    ) -> Result<T, String> {
        if storage.is_some() && !self.ready.load(std::sync::atomic::Ordering::Acquire) {
            return Err(BOOKMARKS_LOADING.to_owned());
        }
        loop {
            let base = Arc::clone(&self.current());
            let mut updated = (*base).clone();
            let summary = match merge(&mut updated) {
                Ok(summary) => summary,
                Err(error) => {
                    drop(base);
                    crate::engine::wake_all_windows();
                    return Err(error.to_string());
                }
            };
            let encoded = storage.map(|_| updated.encode_toml());
            let writer = self.writer();
            if !Arc::ptr_eq(&base, &self.current()) {
                self.finish_commit(writer, storage);
                continue;
            }
            drop(base);
            let saved = match (storage, encoded) {
                (Some(storage), Some(encoded)) => storage.save_bookmarks(encoded),
                _ => Ok(()),
            };
            if saved.is_ok() {
                self.publish(updated);
            }
            self.finish_commit(writer, storage);
            return saved.map(|()| summary);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppState;
    use crate::app::tests::bookmarks::visit;
    use elaris_core::bookmarks::BookmarkId;
    use elaris_ui::Tx;
    use std::time::Duration;

    #[test]
    fn details_arriving_during_import_preparation_do_not_restart_the_merge() {
        let mut state = AppState::new(None);
        let url = "https://example.org/";
        let id = state
            .bookmarks()
            .add_link(BookmarkId::BAR, "", url, 1)
            .unwrap();
        let list = state.bookmarks.shared_list();
        visit(&mut state, url, "From tab");
        let window = std::cell::RefCell::new(&mut state);
        list.import(None, |tree| {
            let mut state = window.borrow_mut();
            assert!(!state.poll_bookmark_details(true));
            assert!(state.bookmarks.pending_details.contains_key(url));
            tree.add_link(BookmarkId::OTHER, "Imported", "https://imported.test/", 2)
        })
        .unwrap();
        assert!(state.poll_bookmark_details(false));
        assert_eq!(state.bookmarks().get(id).unwrap().title, "From tab");
        assert_eq!(state.bookmarks().links().count(), 2);
    }

    #[test]
    fn slow_storage_holds_one_details_snapshot_and_releases_it_before_waking() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::storage::Paths::for_profile_root(dir.path());
        let storage = Arc::new(Storage::open(paths.clone()).unwrap());
        let mut state = AppState::new(None);
        let list = state.bookmarks.shared_list();
        list.apply_startup(storage.take_bookmarks().unwrap());
        storage.flush_on_close().unwrap();
        state.storage = Some(storage.clone());
        let first = "https://first.test/";
        let second = "https://second.test/";
        for url in [first, second] {
            state
                .bookmarks()
                .add_link(BookmarkId::BAR, "", url, 1)
                .unwrap();
        }

        // Hold the worker in the explicit save's notification until both polls finish.
        let (wake, events) = std::sync::mpsc::sync_channel(0);
        storage.set_notify(Arc::new(move || {
            let owners = Arc::strong_count(&list.current());
            let _ = wake.send(owners);
        }));
        let encoded = state.bookmarks().encode_toml();
        storage.save_bookmarks(encoded).unwrap();
        visit(&mut state, first, "From tab");
        assert!(state.poll_bookmark_details(true));
        visit(&mut state, second, "From tab");
        assert!(!state.poll_bookmark_details(true));
        assert!(state.bookmarks.pending_details.contains_key(second));
        assert_eq!(storage.queue_metrics().queued, 1);
        let timeout = Duration::from_secs(5);
        events.recv_timeout(timeout).unwrap();
        assert_eq!(events.recv_timeout(timeout).unwrap(), 1);
        assert!(state.poll_bookmark_details(false));
        assert_eq!(events.recv_timeout(timeout).unwrap(), 1);
        storage.flush_on_close().unwrap();
        let saved = std::fs::read_to_string(paths.bookmarks_file).unwrap();
        assert_eq!(saved, state.bookmarks().encode_toml());
        assert!(
            state
                .bookmarks()
                .links()
                .all(|link| link.title == "From tab")
        );
    }

    #[test]
    fn readers_and_tab_details_do_not_wait_for_an_import_save() {
        let mut state = AppState::new(None);
        let url = "https://example.org/";
        let id = state
            .bookmarks()
            .add_link(BookmarkId::BAR, "", url, 1)
            .unwrap();
        let list = state.bookmarks.shared_list();
        let writer = list.writer();
        let tab = visit(&mut state, url, &format!(" {url} "));
        state.browser.restore_favicon(tab, 1, 1, vec![7; 4]);
        assert!(!state.poll_bookmark_details(true));
        state.browser.tab_mut(tab).unwrap().title = "From tab".into();
        assert!(!state.poll_bookmark_details(true));
        state.browser.tab_mut(tab).unwrap().title = "Later".into();
        state.browser.restore_favicon(tab, 1, 1, vec![8; 4]);
        for _ in 0..10 {
            assert!(!state.poll_bookmark_details(true));
        }
        assert_eq!(state.bookmarks.pending_details.len(), 1);
        assert!(state.bookmarks().get(id).unwrap().title.is_empty());
        drop(writer);
        assert!(state.poll_bookmark_details(false));
        assert_eq!(state.bookmarks().get(id).unwrap().title, "From tab");
        assert_eq!(
            state.bookmarks().get(id).unwrap().favicon,
            elaris_core::bookmarks::Favicon::new(1, 1, &[7; 4])
        );
    }

    #[test]
    fn leaving_during_a_commit_hands_details_to_the_original_profile_even_on_failure() {
        use std::sync::{Mutex, mpsc};
        use std::time::Instant;

        for conflict in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let profiles = crate::profiles::Profiles::open(
                crate::storage::Paths::for_profile_root(dir.path()),
            )
            .unwrap();
            let home = profiles
                .services(elaris_core::context::ProfileId::DEFAULT)
                .unwrap();
            let work = profiles.services(profiles.create("Work").unwrap()).unwrap();
            let storage = home.storage();
            let mut state = AppState::new_in(home.shared(), None);
            let list = state.bookmarks.shared_list();
            list.apply_startup(storage.take_bookmarks().unwrap());
            state.storage = Some(storage.clone());
            state._profile = Some(home.clone());
            state.adopt_window_profile();
            state.browser.add_profile(work.id(), None);
            state.represented.insert(work.id(), work.clone());
            let space = state
                .browser
                .create_space("Work", None, None, work.id())
                .unwrap();
            let url = "https://original.test/";
            list.lock().add_link(BookmarkId::BAR, "", url, 1).unwrap();
            storage.flush_on_close().unwrap();

            // Pause the storage worker after the first save has been acknowledged.
            let timeout = Duration::from_secs(5);
            let (release, wait) = mpsc::channel();
            let wait = Mutex::new(Some(wait));
            storage.set_notify(Arc::new(move || {
                if let Some(wait) = wait.lock().unwrap().take() {
                    let _ = wait.recv_timeout(timeout);
                }
            }));
            storage.save_bookmarks(list.lock().encode_toml()).unwrap();
            let edited = "[[bar]]\ntitle = 'External'\nurl = 'https://editor.test/'\n";
            if conflict {
                std::fs::write(storage.bookmarks_path(), edited).unwrap();
            }
            std::thread::scope(|scope| {
                let job = scope.spawn(|| {
                    list.import(Some(storage), |tree| {
                        tree.add_link(BookmarkId::OTHER, "Imported", "https://imported.test/", 2)
                    })
                });
                let deadline = Instant::now() + timeout;
                while storage.queue_metrics().queued == 0 {
                    assert!(Instant::now() < deadline);
                    std::thread::yield_now();
                }
                let tab = visit(&mut state, url, "From tab");
                state.browser.restore_favicon(tab, 1, 1, vec![7; 4]);
                assert!(!state.poll_bookmark_details(true));
                state.browser.focus_space(space);
                state.follow_space_profile();
                assert_eq!(state.window_profile(), work.id());
                assert!(list.departing().contains_key(url));
                assert!(state.bookmarks.pending_details.is_empty());
                release.send(()).unwrap();
                assert_eq!(job.join().unwrap().is_err(), conflict);
                storage.flush_on_close().unwrap();
            });
            assert!(list.departing().is_empty());
            assert_eq!(state.bookmarks().links().count(), 0);
            assert_eq!(list.lock().bar()[0].title, "From tab");
            assert!(list.lock().bar()[0].favicon.is_some());
            let saved = std::fs::read_to_string(storage.bookmarks_path()).unwrap();
            if conflict {
                assert_eq!(saved, edited);
                assert_eq!(list.lock().links().count(), 1);
            } else {
                assert_eq!(saved, list.lock().encode_toml());
                assert_eq!(list.lock().links().count(), 2);
            }
        }
    }

    #[test]
    fn departing_windows_combine_pending_titles_and_icons_during_a_commit() {
        let url = "https://tab.test/";
        let profile = crate::profiles::ProfileShared::detached();
        let mut first = AppState::new_in(&profile, None);
        let mut second = AppState::new_in(&profile, None);
        let list = first.bookmarks.shared_list();
        list.lock().add_link(BookmarkId::BAR, "", url, 1).unwrap();
        let writer = list.writer();
        visit(&mut first, url, "From tab");
        let tab = visit(&mut second, url, "");
        second.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
        for state in [&mut first, &mut second] {
            assert!(!state.poll_bookmark_details(true));
            state.flush_bookmark_details();
            assert!(state.bookmarks.pending_details.is_empty());
        }
        let snapshot = list.finish_commit(writer, None).unwrap();
        assert_eq!(snapshot.bar()[0].title, "From tab");
        assert!(snapshot.bar()[0].favicon.is_some());
        assert!(list.departing().is_empty());
    }

    #[test]
    fn shutdown_flushes_deferred_tab_details_after_the_first_batch() {
        let _registry = crate::app::tests::session_registry_guard();
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::storage::Paths::for_profile_root(dir.path());
        let storage = Arc::new(Storage::open(paths.clone()).unwrap());
        let first = "https://first.test/";
        let second = "https://second.test/";
        let mut state = AppState::new(None);
        let list = state.bookmarks.shared_list();
        list.apply_startup(storage.take_bookmarks().unwrap());
        state.storage = Some(storage);
        for url in [first, second] {
            state
                .bookmarks()
                .add_link(BookmarkId::BAR, "", url, 1)
                .unwrap();
        }
        visit(&mut state, first, "First page");
        assert!(state.poll_bookmark_details(true));
        // Keep the first snapshot shared even if the storage worker finishes early.
        let snapshot = Arc::clone(&list.current());
        let tab = visit(&mut state, second, "From tab");
        state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
        assert!(!state.poll_bookmark_details(true));
        assert!(state.bookmarks.pending_details.contains_key(second));
        crate::app::shut_down(&mut state, &mut Tx::default());

        assert!(snapshot.bar()[1].title.is_empty());
        let saved = std::fs::read_to_string(paths.bookmarks_file).unwrap();
        let tree = Bookmarks::decode_toml(&saved, None).unwrap();
        assert_eq!(tree.bar()[0].title, "First page");
        assert_eq!(tree.bar()[1].title, "From tab");
        assert!(tree.bar()[1].favicon.is_some());
    }

    #[test]
    fn edits_and_reload_report_a_busy_import_and_keep_the_draft_for_retry() {
        use crate::app::bookmarks::{BOOKMARKS_BUSY, BookmarkEditorOrigin};

        let dir = tempfile::tempdir().unwrap();
        let paths = crate::storage::Paths::for_profile_root(dir.path());
        let storage = Arc::new(Storage::open(paths).unwrap());
        let mut state = AppState::new(Some("https://new.test/"));
        let list = state.bookmarks.shared_list();
        list.apply_startup(storage.take_bookmarks().unwrap());
        state.storage = Some(storage);
        let id = list
            .lock()
            .add_link(BookmarkId::BAR, "Old", "https://old.test/", 1)
            .unwrap();
        let mut tx = Tx::default();
        state.poll_bookmarks();
        std::thread::scope(|scope| {
            let (ready, locked) = std::sync::mpsc::channel();
            let (release, done) = std::sync::mpsc::channel();
            let list = list.clone();
            scope.spawn(move || {
                let _writer = list.writer();
                ready.send(()).unwrap();
                let _ = done.recv_timeout(Duration::from_secs(5));
            });
            locked.recv().unwrap();
            state.bookmark_active_tab_with_toast(&mut tx);
            assert_eq!(
                state.toasts.shown.last().unwrap().toast.message,
                BOOKMARKS_BUSY
            );
            assert_eq!(state.bookmarks().links().count(), 1);
            state.toasts.shown.clear();
            state.bookmarks.error = None;
            state.edit_bookmark(id, BookmarkEditorOrigin::Page);
            state
                .bookmarks
                .editor
                .as_mut()
                .unwrap()
                .title
                .replace_text("Draft");
            state.save_bookmark_editor();
            assert_eq!(state.bookmarks.error.as_deref(), Some(BOOKMARKS_BUSY));
            state.remove_bookmark_with_toast(id, &mut tx);
            assert_eq!(
                state.toasts.shown.last().unwrap().toast.message,
                BOOKMARKS_BUSY
            );
            state.bookmarks.error = None;
            state.reload_bookmark_file(&mut tx);
            assert_eq!(state.bookmarks.error.as_deref(), Some(BOOKMARKS_BUSY));
            assert_eq!(state.bookmarks().get(id).unwrap().title, "Old");
            assert_eq!(state.bookmarks.editor.as_ref().unwrap().title.text, "Draft");
            assert!(!state.poll_bookmarks());
            assert_eq!(state.bookmarks.error.as_deref(), Some(BOOKMARKS_BUSY));
            release.send(()).unwrap();
        });
        assert!(state.poll_bookmarks());
        assert!(state.bookmarks.error.is_none());
        assert!(!state.poll_bookmarks());
        state.save_bookmark_editor();
        state.storage.as_ref().unwrap().flush_on_close().unwrap();
        assert!(state.poll_bookmark_edit(&mut tx));
        assert!(state.bookmarks.error.is_none());
        assert!(state.bookmarks.editor.is_none());
        state.reload_bookmark_file(&mut tx);
        assert_eq!(state.bookmarks().bar()[0].title, "Draft");
    }

    #[test]
    fn import_retries_when_a_window_edits_during_the_merge() {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::storage::Paths::for_profile_root(dir.path());
        let storage = Storage::open(paths.clone()).unwrap();
        let list = Arc::new(BookmarkList::default());
        list.apply_startup(storage.take_bookmarks().unwrap());
        let added = list
            .import(Some(&storage), |bookmarks| {
                if bookmarks.bar().is_empty() {
                    list.change(Some(&storage), |current| {
                        current.add_link(BookmarkId::BAR, "Manual", "https://manual.test/", 1)
                    })
                    .unwrap();
                }
                bookmarks.add_link(BookmarkId::OTHER, "Imported", "https://imported.test/", 2)
            })
            .unwrap();
        let saved = std::fs::read_to_string(paths.bookmarks_file).unwrap();
        let live = list.lock();
        assert_eq!(live.bar()[0].title, "Manual");
        assert_eq!(live.get(added).unwrap().title, "Imported");
        assert_eq!(live.encode_toml(), saved);
    }
}
