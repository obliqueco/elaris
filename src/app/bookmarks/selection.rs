// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashSet;

use elaris_ui::{Mods, Tx};

use super::{AppState, BookmarkId, Bookmarks, Error, Page, RowList};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionDialog {
    Move(BookmarkId),
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropPosition {
    Above,
    Below,
    Inside,
    FirstChild,
}

impl DropPosition {
    fn destination(
        self,
        bookmarks: &Bookmarks,
        id: BookmarkId,
    ) -> Result<(BookmarkId, usize), Error> {
        match self {
            Self::Inside => Ok((id, usize::MAX)),
            Self::FirstChild => Ok((id, 0)),
            Self::Above | Self::Below => {
                let (parent, index) = bookmarks.parent(id).ok_or(Error::NotFound)?;
                Ok((parent, index + usize::from(self == Self::Below)))
            }
        }
    }
}

impl RowList {
    pub(super) fn prune_selection(&mut self, ids: &[BookmarkId]) {
        if self.selected.is_empty() && self.anchor.is_none() {
            return;
        }
        let visible: HashSet<_> = ids.iter().copied().collect();
        let count = self.selected.len();
        self.selected.retain(|id| visible.contains(id));
        self.anchor = self.anchor.filter(|id| visible.contains(id));
        if count != self.selected.len() {
            self.dialog = None;
        }
    }
}

impl Page {
    pub(crate) fn open_folder(&mut self, id: BookmarkId) {
        self.clear_selection();
        self.folder = id;
        self.search = Default::default();
    }

    pub(crate) fn selected(&self, id: BookmarkId) -> bool {
        self.list.borrow().selected.contains(&id)
    }

    pub(crate) fn selected_count(&self) -> usize {
        self.list.borrow().selected.len()
    }

    pub(crate) fn selection(&self) -> HashSet<BookmarkId> {
        self.list.borrow().selected.clone()
    }

    pub(crate) fn can_open_selection(&self, bookmarks: &Bookmarks) -> bool {
        let list = self.list.borrow();
        !list.selected.is_empty() && bookmarks.selected_urls(&list.selected).next().is_some()
    }

    pub(crate) fn clear_selection(&mut self) {
        let list = self.list.get_mut();
        list.selected.clear();
        list.anchor = None;
        list.dialog = None;
    }

    pub(crate) fn select_all(&mut self) {
        let list = self.list.get_mut();
        if let Some(rows) = &list.rows {
            list.selected.extend(rows.ids.iter().copied());
        }
    }

    pub(crate) fn select_row(&mut self, id: BookmarkId, mods: Mods) -> bool {
        let additive = self.editing_multiple || mods.cmd || mods.ctrl;
        if !additive && !mods.shift {
            self.clear_selection();
            return false;
        }
        let list = self.list.get_mut();
        if !additive {
            list.selected.clear();
        }
        if mods.shift
            && let Some(rows) = &list.rows
            && let Some(anchor) = list.anchor
            && let Some(start) = rows.ids.iter().position(|&item| item == anchor)
            && let Some(end) = rows.ids.iter().position(|&item| item == id)
        {
            list.selected
                .extend(&rows.ids[start.min(end)..=start.max(end)]);
        } else {
            if !list.selected.insert(id) {
                list.selected.remove(&id);
            }
            list.anchor = Some(id);
        }
        true
    }

    pub(crate) fn dialog(&self) -> Option<SelectionDialog> {
        self.list.borrow().dialog
    }

    pub(crate) fn set_dialog(&mut self, dialog: Option<SelectionDialog>) {
        self.list.get_mut().dialog = dialog;
    }
}

impl AppState {
    pub(crate) fn drop_bookmarks(
        &mut self,
        ids: &HashSet<BookmarkId>,
        id: BookmarkId,
        position: DropPosition,
    ) {
        self.change_bookmarks(|bookmarks| {
            let (folder, index) = position.destination(bookmarks, id)?;
            bookmarks.move_many(ids, folder, Some(index))
        });
    }

    pub(crate) fn open_selected_bookmarks(&mut self) {
        self.bookmarks.row_menu = None;
        let ids = self.bookmarks.page.selection();
        let urls: Vec<_> = self
            .bookmarks()
            .selected_urls(&ids)
            .map(str::to_owned)
            .collect();
        let owner = self.bookmark_owner();
        for url in urls {
            if let Err(error) = self.open_tab_as(&url, owner) {
                self.bookmarks.error = Some(error.to_string());
            }
        }
    }

    pub(crate) fn choose_bookmark_destination(&mut self) {
        self.bookmarks.row_menu = None;
        let page = &self.bookmarks.page;
        let folder = self
            .bookmarks()
            .folders_except(&page.selection())
            .into_iter()
            .find(|(_, item)| item.id == page.folder)
            .map_or(BookmarkId::BAR, |(_, item)| item.id);
        self.bookmarks
            .page
            .set_dialog(Some(SelectionDialog::Move(folder)));
    }

    pub(crate) fn move_selected_bookmarks(&mut self) {
        let Some(SelectionDialog::Move(folder)) = self.bookmarks.page.dialog() else {
            return;
        };
        let ids = self.bookmarks.page.selection();
        self.bookmarks.page.set_dialog(None);
        self.change_bookmarks(|bookmarks| bookmarks.move_many(&ids, folder, None));
    }

    pub(crate) fn delete_selected_bookmarks(&mut self, tx: &mut Tx) {
        self.bookmarks.row_menu = None;
        let page = &mut self.bookmarks.page;
        match page.selected_count() {
            0 => {}
            1 => self.confirm_delete_bookmarks(tx),
            _ => page.set_dialog(Some(SelectionDialog::Delete)),
        }
    }

    pub(crate) fn confirm_delete_bookmarks(&mut self, tx: &mut Tx) {
        let ids = self.bookmarks.page.selection();
        self.bookmarks.page.set_dialog(None);
        if self
            .change_bookmarks(|bookmarks| bookmarks.remove_many(&ids))
            .is_some()
        {
            self.bookmarks.page.clear_selection();
            self.toasts.show(
                tx,
                if ids.len() == 1 {
                    "Bookmark removed"
                } else {
                    "Bookmarks removed"
                },
            );
        }
    }
}
