// SPDX-License-Identifier: GPL-3.0-only

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use elaris_core::bookmarks::{Bookmark, BookmarkId, Bookmarks};

use super::Page;

impl Page {
    fn cached_rows(&self, revision: u64) -> Option<Rc<Rows>> {
        let list = self.list.borrow();
        let rows = list.rows.as_ref()?;
        (rows.revision == revision
            && rows.query == self.search.text.trim()
            && rows.requested == self.folder)
            .then(|| Rc::clone(rows))
    }

    pub(crate) fn rows(&self, tree: &Bookmarks, revision: u64) -> Rc<Rows> {
        if let Some(rows) = self.cached_rows(revision) {
            return rows;
        }
        let query = self.search.text.trim();
        let folder = tree
            .get(self.folder)
            .filter(|folder| folder.is_folder())
            .unwrap_or(tree.roots()[0]);
        self.refresh(tree, revision, folder, query)
    }

    pub(crate) fn refresh(
        &self,
        tree: &Bookmarks,
        revision: u64,
        folder: &Bookmark,
        query: &str,
    ) -> Rc<Rows> {
        let rows = Rc::new(Rows::new(tree, revision, self.folder, folder, query));
        let mut list = self.list.borrow_mut();
        list.prune_selection(&rows.ids);
        list.rows = Some(Rc::clone(&rows));
        rows
    }
}

pub(crate) struct Rows {
    revision: u64,
    query: String,
    requested: BookmarkId,
    open: usize,
    pub(crate) folders: Vec<Folder>,
    pub(crate) ids: Vec<BookmarkId>,
    pub(crate) key_version: u64,
    hits: Vec<(usize, usize)>,
}

pub(crate) struct Folder {
    pub(crate) id: BookmarkId,
    pub(crate) depth: usize,
    parent: Option<usize>,
    slot: usize,
}

impl Rows {
    fn new(
        tree: &Bookmarks,
        revision: u64,
        requested: BookmarkId,
        folder: &Bookmark,
        query: &str,
    ) -> Self {
        let ids: Vec<_> = if query.is_empty() {
            folder.children().iter().map(|item| item.id).collect()
        } else {
            tree.search(query).into_iter().map(|item| item.id).collect()
        };
        let mut keys = DefaultHasher::new();
        ids.hash(&mut keys);
        let mut rows = Self {
            revision,
            query: query.to_owned(),
            requested,
            open: 0,
            folders: Vec::new(),
            ids,
            key_version: keys.finish(),
            hits: Vec::new(),
        };
        for (slot, root) in tree.roots().into_iter().enumerate() {
            rows.visit(root, slot, None, folder.id);
        }
        rows
    }

    pub(crate) fn open_id(&self) -> BookmarkId {
        self.folders[self.open].id
    }

    pub(crate) fn open_folder<'a>(&self, tree: &'a Bookmarks) -> &'a Bookmark {
        self.folder(tree, self.open).unwrap_or(tree.roots()[0])
    }

    pub(crate) fn title(&self, tree: &Bookmarks) -> String {
        if !self.query.is_empty() {
            return "Search results".to_owned();
        }
        let mut path = Some(String::new());
        self.locate(tree, self.open, &mut path);
        path.unwrap_or_default()
    }

    fn visit(&mut self, folder: &Bookmark, slot: usize, parent: Option<usize>, open: BookmarkId) {
        let index = self.folders.len();
        if folder.id == open {
            self.open = index;
        }
        self.folders.push(Folder {
            id: folder.id,
            depth: parent.map_or(0, |i| self.folders[i].depth + 1),
            parent,
            slot,
        });
        for (slot, child) in folder.children().iter().enumerate() {
            if !self.query.is_empty() && self.ids.get(self.hits.len()) == Some(&child.id) {
                self.hits.push((index, slot));
            }
            if child.is_folder() {
                self.visit(child, slot, Some(index), open);
            }
        }
    }

    fn locate<'a>(
        &self,
        tree: &'a Bookmarks,
        index: usize,
        path: &mut Option<String>,
    ) -> Option<&'a Bookmark> {
        let entry = self.folders.get(index)?;
        let folder = match entry.parent {
            Some(parent) => self
                .locate(tree, parent, path)?
                .children()
                .get(entry.slot)?,
            None => tree.roots()[entry.slot],
        };
        if folder.id != entry.id || !folder.is_folder() {
            return None;
        }
        if let Some(path) = path {
            if !path.is_empty() {
                path.push_str(" › ");
            }
            path.push_str(folder.label());
        }
        Some(folder)
    }

    pub(crate) fn folder<'a>(&self, tree: &'a Bookmarks, index: usize) -> Option<&'a Bookmark> {
        self.locate(tree, index, &mut None).or_else(|| {
            tree.get(self.folders.get(index)?.id)
                .filter(|f| f.is_folder())
        })
    }

    pub(crate) fn item<'a>(
        &self,
        tree: &'a Bookmarks,
        index: usize,
    ) -> Option<(&'a Bookmark, Option<String>)> {
        let id = *self.ids.get(index)?;
        let mut path = (!self.query.is_empty()).then(String::new);
        let (parent, slot) = self.hits.get(index).copied().unwrap_or((self.open, index));
        if let Some(folder) = self.locate(tree, parent, &mut path)
            && let Some(item) = folder.children().get(slot)
            && item.id == id
        {
            return Some((item, path));
        }
        let item = tree.get(id)?;
        let path = path.map(|_| {
            tree.path(id)
                .iter()
                .map(|f| f.label())
                .collect::<Vec<_>>()
                .join(" › ")
        });
        Some((item, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_keys_change_with_the_results_not_the_search_text() {
        let mut tree = Bookmarks::default();
        for name in ["alpha", "beta"] {
            tree.add_link(BookmarkId::BAR, name, "https://example.org", 0)
                .unwrap();
        }
        let mut page = Page::default();
        page.search.replace_text("al");
        let first = page.rows(&tree, 1);
        page.search.replace_text("alpha");
        assert_eq!(page.rows(&tree, 1).key_version, first.key_version);
        page.search.replace_text("beta");
        assert_ne!(page.rows(&tree, 1).key_version, first.key_version);
    }

    #[test]
    fn folder_rows_and_search_hits_follow_their_ids_through_moves_and_removals() {
        let mut tree = Bookmarks::default();
        let root = tree.add_folder(BookmarkId::BAR, "Work", 0).unwrap();
        let sub = tree.add_folder(root, "Links", 0).unwrap();
        let alpha = tree
            .add_link(sub, "Alpha", "https://example.org/a", 0)
            .unwrap();
        tree.add_link(sub, "Not a match", "https://elsewhere.test/", 0)
            .unwrap();
        let beta = tree
            .add_link(root, "Beta", "https://example.org/b", 0)
            .unwrap();
        let gamma = tree
            .add_link(BookmarkId::OTHER, "Gamma", "https://example.org/c", 0)
            .unwrap();
        let mut page = Page {
            folder: sub,
            ..Page::default()
        };
        let unfiltered = page.rows(&tree, 1);
        assert_eq!(unfiltered.title(&tree), "Bookmarks Bar › Work › Links");
        assert_eq!(unfiltered.ids.len(), 2);
        assert_eq!(unfiltered.item(&tree, 0).unwrap().0.id, alpha);
        assert!(unfiltered.item(&tree, 0).unwrap().1.is_none());
        assert!(Rc::ptr_eq(&unfiltered, &page.rows(&tree, 1)));
        page.search.replace_text("  example.ORG ");
        let filtered = page.rows(&tree, 1);
        assert_eq!(filtered.ids, [alpha, beta, gamma]);
        assert_eq!(filtered.hits.len(), filtered.ids.len());
        assert_eq!(filtered.title(&tree), "Search results");
        let path = |tree: &Bookmarks, index| filtered.item(tree, index).unwrap().1.unwrap();
        assert_eq!(path(&tree, 0), "Bookmarks Bar › Work › Links");
        assert_eq!(path(&tree, 1), "Bookmarks Bar › Work");
        assert_eq!(path(&tree, 2), "Other Bookmarks");
        tree.move_to(sub, BookmarkId::OTHER, 1).unwrap();
        assert_eq!(filtered.folder(&tree, 2).unwrap().id, sub);
        assert_eq!(unfiltered.item(&tree, 0).unwrap().0.id, alpha);
        assert_eq!(path(&tree, 0), "Other Bookmarks › Links");
        let moved = page.rows(&tree, 2);
        assert_eq!(moved.ids, [beta, gamma, alpha]);
        assert_ne!(moved.key_version, filtered.key_version);
        assert_eq!(
            moved.item(&tree, 2).unwrap().1.as_deref(),
            Some("Other Bookmarks › Links")
        );
        tree.remove(sub).unwrap();
        assert!(moved.item(&tree, 2).is_none());
        assert!(filtered.folder(&tree, 2).is_none());
        page.search.clear();
        let remaining = page.rows(&tree, 3);
        assert_eq!(remaining.open_id(), BookmarkId::BAR);
        assert_eq!(remaining.ids, [root]);
    }
}
