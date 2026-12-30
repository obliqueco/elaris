// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Browser, Error, FolderId, MAX_FOLDER_DEPTH, Node, TREE_SECTIONS, Tab, TabId, TabSection,
    root_index,
};

impl Browser {
    /// Whether `folder` may move into `parent` (the root when `None`) in its own section.
    pub(crate) fn can_move_folder_into(&self, folder: FolderId, parent: Option<FolderId>) -> bool {
        self.folder_section(folder)
            .is_some_and(|section| self.can_move_folder_to(folder, section, parent))
    }

    /// Whether `folder` may move into `parent`, or `section`'s root when `None`: pinned or
    /// regular, never into itself or a folder inside it, nor past [`MAX_FOLDER_DEPTH`]. A private
    /// window keeps folders in its regular tabs.
    pub(crate) fn can_move_folder_to(
        &self,
        folder: FolderId,
        section: TabSection,
        parent: Option<FolderId>,
    ) -> bool {
        if self.folder(folder).is_none()
            || !TREE_SECTIONS.contains(&section)
            || (self.private && section != TabSection::Regular)
        {
            return false;
        }
        let Some(parent) = parent else {
            return true;
        };
        self.folder_section(parent) == Some(section)
            && !self.folder_within(parent, folder)
            && self.folder_depth(parent) + self.folder_height(folder) <= MAX_FOLDER_DEPTH
    }

    /// Whether a new folder may go inside `parent`.
    pub(crate) fn can_add_subfolder(&self, parent: FolderId) -> bool {
        self.folder_depth(parent) < MAX_FOLDER_DEPTH
    }

    /// How many tabs `node` holds in the tree.
    fn node_tab_count(&self, node: Node) -> usize {
        match node {
            Node::Tab(_) => 1,
            Node::Folder(folder) => self.folder(folder).map_or(0, |folder| {
                folder
                    .children
                    .iter()
                    .map(|child| self.node_tab_count(*child))
                    .sum()
            }),
        }
    }

    /// How many of `section`'s tabs come before `node` in the tree walk.
    fn tabs_before(&self, section: TabSection, node: Node) -> usize {
        fn walk(browser: &Browser, nodes: &[Node], node: Node, count: &mut usize) -> bool {
            for child in nodes {
                if *child == node {
                    return true;
                }
                match child {
                    Node::Tab(_) => *count += 1,
                    Node::Folder(folder) => {
                        if let Some(folder) = browser.folder(*folder)
                            && walk(browser, &folder.children, node, count)
                        {
                            return true;
                        }
                    }
                }
            }
            false
        }
        let mut count = 0;
        walk(self, self.section_root(section), node, &mut count);
        count
    }

    /// The entry slot in `parent` nearest to `index` among the tabs in `section`'s tree, which
    /// leaves out whatever is being moved. An index inside
    /// a subfolder goes to its nearer edge, a tie to the start; an index outside `parent` goes
    /// to its nearer end.
    fn slot_for_index(&self, section: TabSection, parent: Option<FolderId>, index: usize) -> usize {
        let mut position =
            parent.map_or(0, |parent| self.tabs_before(section, Node::Folder(parent)));
        let sizes: Vec<usize> = self
            .container(section, parent)
            .iter()
            .map(|node| self.node_tab_count(*node))
            .collect();
        for (slot, size) in sizes.iter().enumerate() {
            if index <= position {
                return slot;
            }
            if index < position + size {
                return if index - position <= position + size - index {
                    slot
                } else {
                    slot + 1
                };
            }
            position += size;
        }
        sizes.len()
    }

    /// Takes `node` out of the tree, wherever it is.
    pub(super) fn detach(&mut self, node: Node) {
        for root in self
            .folder_roots
            .iter_mut()
            .chain(self.parked_roots.values_mut().flatten())
        {
            root.retain(|child| *child != node);
        }
        for folder in &mut self.folders {
            folder.children.retain(|child| *child != node);
        }
    }

    /// Rebuilds the tree after a move. A tab on screen that moved into a collapsed folder peeks
    /// out of it, so the move never hides the page in view.
    pub(super) fn folders_changed(&mut self) {
        let on_screen: Vec<(TabId, Option<FolderId>)> = self
            .visible_tabs()
            .into_iter()
            .flatten()
            .map(|tab| (tab, self.tab(tab).and_then(Tab::folder)))
            .collect();
        self.relayout();
        for (tab, was) in on_screen {
            if self.tab(tab).and_then(Tab::folder) != was {
                self.peek_tab_out(tab);
            }
        }
        self.bump_tabs_revision();
        self.mark_session_changed();
    }

    /// `folder` and the folders around it, nearest first.
    fn chain(&self, folder: Option<FolderId>) -> Vec<FolderId> {
        let mut folders = Vec::new();
        let mut at = folder;
        while let Some(id) = at {
            folders.push(id);
            at = self.parent_of(Node::Folder(id));
        }
        folders
    }

    /// Whether tab `id` may move to `section`, and why not.
    pub(crate) fn check_section(&self, id: TabId, section: TabSection) -> Result<(), Error> {
        let tab = self.tab(id).ok_or(Error::NoSuchTab(id))?;
        if self.private && section != TabSection::Regular {
            return Err(Error::PrivateSection);
        }
        if section == TabSection::Favourite && self.last_space_of(tab.profile()).is_none() {
            return Err(Error::Address(
                "To favourite this tab, create a Space with its container",
            ));
        }
        Ok(())
    }

    /// Moves a tab to `index` among `section`'s other tabs, in `folder`, without touching its
    /// page or active state. The position moves to the nearest one inside `folder`, or the
    /// nearest outside every subfolder. A folder in another section, or any folder among
    /// favourites, is ignored. Membership changes apply even when the position stays the same.
    pub(crate) fn place_tab(
        &mut self,
        id: TabId,
        section: TabSection,
        index: usize,
        folder: Option<FolderId>,
    ) -> Result<(), Error> {
        self.check_section(id, section)?;
        let others = self
            .section_tabs(section)
            .filter(|tab| tab.id() != id)
            .count();
        if index > others {
            return Err(Error::InvalidSectionIndex(index));
        }
        let folder = folder.filter(|folder| self.folder_section(*folder) == Some(section));
        self.detach(Node::Tab(id));
        let space = self.active_space;
        if let Some(tab) = self.tab_mut(id) {
            tab.set_section(section);
            if section != TabSection::Favourite {
                tab.set_space(space);
            }
        }
        if section == TabSection::Favourite {
            let source = self.tab_slot(id).unwrap_or(0);
            let mut tab = self.take_from_order(source);
            if tab.favourite_space().is_none() {
                self.keep_favourite_in(&mut tab, space);
            }
            // The favourites on screen lead the list, so their index is the list's.
            self.insert_in_order(index, tab);
            if !self.shows(&self.tabs[index]) {
                self.remove_from_split(id);
            }
        } else {
            let slot = self.slot_for_index(section, folder, index);
            self.container_mut(section, folder)
                .insert(slot, Node::Tab(id));
        }
        self.folders_changed();
        self.reconcile_visible_selection();
        Ok(())
    }

    /// Puts `tabs`, in order, at entry `slot` of `parent` (the root when `None`) in `section`,
    /// with `slot` counted without them. Used where a drop names an exact place, such as beside
    /// an empty folder, which a tab index cannot.
    pub(crate) fn place_tabs_at(
        &mut self,
        tabs: &[TabId],
        section: TabSection,
        parent: Option<FolderId>,
        slot: usize,
    ) -> Result<(), Error> {
        if let Some(missing) = tabs.iter().find(|id| self.tab(**id).is_none()) {
            return Err(Error::NoSuchTab(*missing));
        }
        if self.private && section != TabSection::Regular {
            return Err(Error::PrivateSection);
        }
        if root_index(section).is_none()
            || parent.is_some_and(|parent| self.folder_section(parent) != Some(section))
        {
            return Err(Error::InvalidSectionIndex(slot));
        }
        for tab in tabs {
            self.detach(Node::Tab(*tab));
            let space = self.active_space;
            if let Some(tab) = self.tab_mut(*tab) {
                tab.set_section(section);
                tab.set_space(space);
            }
        }
        let container = self.container_mut(section, parent);
        let slot = slot.min(container.len());
        container.splice(slot..slot, tabs.iter().map(|tab| Node::Tab(*tab)));
        self.folders_changed();
        Ok(())
    }

    /// Moves `folder` whole to entry `slot` of `parent` (the root when `None`) in its own
    /// section, counted without it; a slot past the end appends.
    pub(crate) fn move_folder(
        &mut self,
        folder: FolderId,
        parent: Option<FolderId>,
        slot: usize,
    ) -> bool {
        self.folder_section(folder)
            .is_some_and(|section| self.move_folder_to(folder, section, parent, slot))
    }

    /// [`Self::move_folder`] into `section`, which may be the other one. Every folder and tab
    /// inside moves with it, and tabs entering Pinned are pinned on their current page, as a
    /// single tab is. Refuses what [`Self::can_move_folder_to`] refuses.
    pub(crate) fn move_folder_to(
        &mut self,
        folder: FolderId,
        section: TabSection,
        parent: Option<FolderId>,
        slot: usize,
    ) -> bool {
        if !self.can_move_folder_to(folder, section, parent) {
            return false;
        }
        if self.folder_section(folder) != Some(section) {
            let within = self.subtree(folder);
            for inner in &mut self.folders {
                if within.contains(inner.id) {
                    inner.section = section;
                }
            }
            for tab in &mut self.tabs {
                if tab.folder().is_some_and(|inner| within.contains(inner)) {
                    tab.set_section(section);
                }
            }
        }
        let was = self.chain(self.parent_of(Node::Folder(folder)));
        self.detach(Node::Folder(folder));
        let container = self.container_mut(section, parent);
        let slot = slot.min(container.len());
        container.insert(slot, Node::Folder(folder));
        self.folders_changed();
        // A tab on screen inside peeks out of each collapsed folder the move put around it.
        let gained: Vec<FolderId> = self
            .chain(parent)
            .into_iter()
            .filter(|id| !was.contains(id))
            .collect();
        let on_screen: Vec<TabId> = self
            .visible_tabs()
            .into_iter()
            .flatten()
            .filter(|tab| self.node_holds(Node::Folder(folder), *tab))
            .collect();
        for id in gained {
            for &tab in &on_screen {
                self.reveal(id, tab);
            }
        }
        true
    }

    /// Puts `tab`, just opened from `source`, at the end of `source`'s folder when that is a
    /// regular one. Pinned folders keep what was pinned, so tabs opened from them stay outside.
    pub(crate) fn join_source_folder(&mut self, tab: TabId, source: TabId) {
        let Some(folder) = self
            .tab(source)
            .filter(|source| source.section() == TabSection::Regular)
            .and_then(Tab::folder)
        else {
            return;
        };
        if self.tab(tab).map(Tab::section) != Some(TabSection::Regular) {
            return;
        }
        self.move_into_folder(&[tab], folder);
    }
}
