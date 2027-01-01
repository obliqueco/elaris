// SPDX-License-Identifier: GPL-3.0-only

//! The toast after removing bookmarks, whose Undo puts them back in the list they came from, even
//! once the window shows another profile.

use std::rc::Rc;
use std::sync::Weak;

use super::*;
use crate::toast::Toast;
use elaris_core::bookmarks::Removed;

#[cfg(test)]
mod tests;

pub(super) enum PendingUndo {
    Offer(Rc<Undo>),
    Restore(Rc<Undo>),
}

pub(super) struct Undo {
    removed: Removed,
    owner: ProfileId,
    list: Weak<BookmarkList>,
    reload: u64,
}

fn message(removed: &Removed) -> String {
    let mut items = removed.items();
    let count = items.len();
    if count != 1 {
        let kind = if items.all(|item| !item.is_folder()) {
            "bookmarks"
        } else {
            "items"
        };
        return format!("{count} {kind} removed");
    }
    fn links(item: &Bookmark) -> usize {
        usize::from(!item.is_folder()) + item.children().iter().map(links).sum::<usize>()
    }
    match items.next() {
        Some(folder) if folder.is_folder() => match links(folder) {
            0 => "Folder removed".to_owned(),
            1 => "Folder and 1 bookmark removed".to_owned(),
            inside => format!("Folder and {inside} bookmarks removed"),
        },
        _ => "Bookmark removed".to_owned(),
    }
}

impl AppState {
    /// Confirms that `removed` left the bookmarks of `owner`, offering to put them back.
    pub(super) fn show_bookmarks_removed(
        &mut self,
        removed: Removed,
        owner: ProfileId,
        list: &SharedBookmarks,
        tx: &mut Tx,
    ) {
        let undo = Rc::new(Undo {
            removed,
            owner,
            list: Arc::downgrade(list),
            reload: list.reload_revision.load(Ordering::Relaxed),
        });
        if let Some(edit) = self.bookmarks.submitted_edit() {
            edit.undo = Some(PendingUndo::Offer(undo));
        } else {
            self.offer_bookmark_undo(undo, None, tx);
        }
    }

    pub(super) fn offer_bookmark_undo(
        &mut self,
        undo: Rc<Undo>,
        error: Option<String>,
        tx: &mut Tx,
    ) {
        let (message, label) = match error {
            Some(error) => (error, "Try Again"),
            None => (message(&undo.removed), "Undo"),
        };
        let toast = Toast::new(message).action(label, move |state: &mut Self, tx| {
            match state.undo_bookmark_removal(&undo) {
                Ok(count) => {
                    if let Some(edit) = state.bookmarks.submitted_edit() {
                        edit.undo = Some(PendingUndo::Restore(undo));
                    }
                    state.after_save(tx, move |state, tx| {
                        if count == 0 {
                            state.toasts.show(tx, "Already bookmarked again");
                        } else {
                            tx.animated();
                        }
                    });
                }
                Err(error) => state.offer_bookmark_undo(undo, Some(error), tx),
            }
        });
        self.toasts.show(tx, toast);
    }

    fn undo_bookmark_removal(&mut self, undo: &Undo) -> Result<usize, String> {
        let unavailable = || PROFILE_UNAVAILABLE.to_owned();
        if !self.browser.private {
            self.represent_profile(undo.owner.raw())
                .ok_or_else(unavailable)?;
        }
        let owner = self
            .other_services(undo.owner)
            .map_err(|()| unavailable())?;
        let list = match &owner {
            Some(owner) => owner.shared().bookmarks(true),
            None => self.bookmarks.shared_list(),
        };
        let reloaded = !std::ptr::eq(undo.list.as_ptr(), Arc::as_ptr(&list))
            || list.reload_revision.load(Ordering::Relaxed) != undo.reload;
        let storage = match owner {
            Some(owner) => Some(owner.storage().clone()),
            None => self.storage.clone(),
        };
        self.edit_list(list, storage, |bookmarks| {
            Ok(bookmarks.restore(&undo.removed, reloaded))
        })
    }
}
