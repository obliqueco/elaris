// SPDX-License-Identifier: GPL-3.0-only

use super::undo::PendingUndo;
use super::{
    AppState, Arc, BOOKMARKS_BUSY, BOOKMARKS_LOADING, BookmarkList, Bookmarks, Error, MutexGuard,
    Ordering, SharedBookmarks, Tx, mpsc,
};
use crate::storage::Storage;

type ResultReceiver = mpsc::Receiver<Result<(), String>>;
pub(super) type Confirmation = Box<dyn FnOnce(&mut AppState, &mut Tx)>;

pub(super) struct PendingEdit {
    result: ResultReceiver,
    local: bool,
    confirm: Option<Confirmation>,
    pub(super) undo: Option<PendingUndo>,
}

impl super::BookmarksState {
    /// Callbacks are attached immediately after a successful submission. Private
    /// and in-memory edits complete inline even if another list is still saving.
    pub(super) fn submitted_edit(&mut self) -> Option<&mut PendingEdit> {
        if self.last_queued {
            self.pending_edits.last_mut()
        } else {
            None
        }
    }

    /// Results and Undo belong to the initiating window, but its editor and page
    /// now belong to a different list.
    pub(super) fn detach_edit(&mut self) {
        self.deferred_open = None;
        self.deferred_close = None;
        for edit in &mut self.pending_edits {
            edit.local = false;
            edit.confirm = None;
        }
    }

    pub(in crate::app) fn switch_list(&mut self, list: SharedBookmarks) {
        self.detach_edit();
        *self = Self {
            pending_edits: std::mem::take(&mut self.pending_edits),
            ..Self::with_list(list)
        };
    }
}

impl BookmarkList {
    pub(super) fn writer(&self) -> MutexGuard<'_, bool> {
        let writer = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.saved
            .wait_while(writer, |pending| *pending)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn try_writer(&self) -> Result<MutexGuard<'_, bool>, &'static str> {
        let writer = match self.writer.try_lock() {
            Ok(writer) => writer,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(BOOKMARKS_BUSY),
        };
        if *writer {
            Err(BOOKMARKS_BUSY)
        } else {
            Ok(writer)
        }
    }

    /// Publish the new revision before readers can see the replacement tree.
    pub(super) fn publish(&self, tree: Bookmarks) {
        let mut current = self.current();
        let previous = std::mem::replace(&mut *current, Arc::new(tree));
        self.revision.fetch_add(1, Ordering::Relaxed);
        drop(current);
        drop(previous);
    }

    /// Validate against a copy. Readers keep seeing the last accepted version until
    /// the worker publishes the new one, even if the initiating window closes.
    pub(super) fn change<T>(
        self: &Arc<Self>,
        storage: Option<&Storage>,
        change: impl FnOnce(&mut Bookmarks) -> Result<T, Error>,
    ) -> Result<(T, Option<ResultReceiver>), String> {
        if storage.is_some() && !self.ready.load(Ordering::Acquire) {
            return Err(BOOKMARKS_LOADING.to_owned());
        }
        let mut writer = self.try_writer()?;
        let current = Arc::clone(&self.current());
        let mut updated = (*current).clone();
        let value = change(&mut updated).map_err(|error| error.to_string())?;
        let Some(storage) = storage else {
            self.publish(updated);
            drop(writer);
            crate::engine::wake_all_windows();
            return Ok((value, None));
        };
        let list = Arc::clone(self);
        let (finished, result) = mpsc::channel();
        storage.save_bookmark_edit(updated, move |saved| {
            let mut writer = list
                .writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *writer = false;
            let saved = saved.map(|tree| list.publish(tree));
            let _ = finished.send(saved);
            let details = list.finish_commit(writer, None);
            list.saved.notify_all();
            details
        })?;
        *writer = true;
        Ok((value, Some(result)))
    }

    /// A departing window cannot poll again. Drain its details before releasing
    /// the writer and return the final snapshot when already on the worker.
    pub(super) fn finish_commit(
        &self,
        writer: MutexGuard<'_, bool>,
        storage: Option<&Storage>,
    ) -> Option<Arc<Bookmarks>> {
        let mut filled = false;
        let snapshot = loop {
            let mut departing = self.departing();
            if departing.is_empty() {
                let snapshot = (filled && storage.is_none()).then(|| Arc::clone(&self.current()));
                drop(writer);
                break snapshot;
            }
            let pending = std::mem::take(&mut *departing);
            drop(departing);
            filled |= self.fill_details(&pending, storage, true) == Some(true);
        };
        // A failed save also unblocks pending details and user edits.
        crate::engine::wake_all_windows();
        snapshot
    }
}

impl AppState {
    pub(in crate::app) fn change_bookmarks<T>(
        &mut self,
        change: impl FnOnce(&mut Bookmarks) -> Result<T, Error>,
    ) -> Result<T, String> {
        self.edit_list(self.bookmarks.shared_list(), self.storage.clone(), change)
    }

    pub(super) fn edit_list<T>(
        &mut self,
        list: SharedBookmarks,
        storage: Option<Arc<Storage>>,
        change: impl FnOnce(&mut Bookmarks) -> Result<T, Error>,
    ) -> Result<T, String> {
        let local = Arc::ptr_eq(&list, &self.bookmarks.list);
        let result = list.change(storage.as_deref(), change);
        if local {
            self.bookmarks.error = result.as_ref().err().cloned();
        }
        let (value, result) = result?;
        self.bookmarks.last_queued = result.is_some();
        if let Some(result) = result {
            self.bookmarks.pending_edits.push(PendingEdit {
                result,
                local,
                confirm: None,
                undo: None,
            });
        } else {
            self.poll_bookmarks();
        }
        Ok(value)
    }

    pub(super) fn after_save(
        &mut self,
        tx: &mut Tx,
        confirm: impl FnOnce(&mut Self, &mut Tx) + 'static,
    ) {
        if let Some(edit) = self.bookmarks.submitted_edit() {
            edit.confirm = Some(Box::new(confirm));
        } else {
            confirm(self, tx);
        }
    }

    pub(super) fn close_editor_after_input(
        &mut self,
        tx: &mut Tx,
        apply: impl FnOnce(&mut Self, &mut Tx) + 'static,
    ) {
        if tx.input_waiting() {
            self.bookmarks.deferred_close = Some(Box::new(apply));
        } else {
            apply(self, tx);
        }
    }

    pub(in crate::app) fn poll_bookmark_edit(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        // Ctrl+D can start another save while the previous editor still owns queued input.
        // Dismiss it before either a newly completed save or a delayed opening runs.
        if !tx.input_waiting()
            && let Some(close) = self.bookmarks.deferred_close.take()
        {
            close(self, tx);
            changed = true;
        }
        let mut index = 0;
        while index < self.bookmarks.pending_edits.len() {
            let result = match self.bookmarks.pending_edits[index].result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    index += 1;
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Bookmarks storage worker has stopped".to_owned())
                }
            };
            let edit = self.bookmarks.pending_edits.remove(index);
            changed = true;
            match result {
                Ok(()) => {
                    if let Some(confirm) = edit.confirm {
                        confirm(self, tx);
                    }
                    if let Some(PendingUndo::Offer(undo)) = edit.undo {
                        self.offer_bookmark_undo(undo, None, tx);
                    }
                }
                Err(error) => {
                    if edit.local {
                        self.bookmarks.error = Some(error.clone());
                    }
                    if let Some(PendingUndo::Restore(undo)) = edit.undo {
                        self.offer_bookmark_undo(undo, Some(error), tx);
                    } else {
                        self.toasts.show(tx, error);
                    }
                }
            }
        }
        if tx.input_waiting() {
            if self.bookmarks.deferred_close.is_some() || self.bookmarks.deferred_open.is_some() {
                tx.wake_after(std::time::Duration::ZERO);
            }
        } else if let Some(apply) = self.bookmarks.deferred_open.take() {
            apply(self, tx);
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::BookmarkEditorOrigin;
    use crate::storage::Paths;
    use elaris_core::bookmarks::BookmarkId;

    #[test]
    fn a_stalled_edit_keeps_readers_on_the_last_save_and_a_conflict_keeps_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
        let mut state = AppState::new(None);
        let list = state.bookmarks.shared_list();
        let mut tree = storage.take_bookmarks().unwrap();
        let id = tree
            .add_link(BookmarkId::BAR, "Old", "https://original.test/", 1)
            .unwrap();
        storage.save_bookmarks(tree.encode_toml()).unwrap();
        list.apply_startup(tree);
        state.storage = Some(storage.clone());
        let mut tx = Tx::default();
        state.edit_bookmark(id, BookmarkEditorOrigin::Page);
        state
            .bookmarks
            .editor
            .as_mut()
            .unwrap()
            .title
            .replace_text("Draft");
        let resume = storage.stall();
        state.save_bookmark_editor_with_toast(&mut tx);
        assert!(!state.poll_bookmark_edit(&mut tx));
        assert!(state.toasts.shown.is_empty());
        assert_eq!(list.lock().get(id).unwrap().title, "Old");
        assert_eq!(
            list.change(Some(&storage), |tree| tree.remove(id))
                .unwrap_err(),
            BOOKMARKS_BUSY
        );
        state.reload_bookmark_file(&mut tx);
        assert_eq!(state.bookmarks.error.as_deref(), Some(BOOKMARKS_BUSY));
        let external = "[[bar]]\ntitle = 'External'\nurl = 'https://external.test/'\n";
        std::fs::write(storage.bookmarks_path(), external).unwrap();
        drop(resume);
        storage.flush_on_close().unwrap();
        assert!(state.poll_bookmark_edit(&mut tx));
        assert!(
            state
                .bookmarks
                .error
                .as_ref()
                .unwrap()
                .contains("changed on disk")
        );
        assert_eq!(state.bookmarks.editor.as_ref().unwrap().title.text, "Draft");
        assert_eq!(list.lock().get(id).unwrap().title, "Old");
        assert_eq!(
            std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
            external
        );
    }

    #[test]
    fn a_window_leaving_during_an_edit_commits_it_and_its_pending_details_before_flush() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
        let mut state = AppState::new(None);
        let list = state.bookmarks.shared_list();
        let mut tree = storage.take_bookmarks().unwrap();
        let url = "https://original.test/";
        tree.add_link(BookmarkId::BAR, "", url, 1).unwrap();
        list.apply_startup(tree);
        state.storage = Some(storage.clone());
        let resume = storage.stall();
        let mut tx = Tx::default();
        state.add_bookmark_folder(BookmarkId::BAR, &mut tx);
        crate::app::tests::bookmarks::visit(&mut state, url, "From tab");
        assert!(!state.poll_bookmark_details(true));
        state.flush_bookmark_details();
        assert!(list.departing().contains_key(url));
        drop(state);
        drop(resume);
        storage.flush_on_close().unwrap();
        assert!(list.departing().is_empty());
        let tree = list.lock();
        assert_eq!(tree.bar()[0].title, "From tab");
        assert!(tree.bar()[1].is_folder());
        assert_eq!(
            std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
            tree.encode_toml()
        );
    }
}
