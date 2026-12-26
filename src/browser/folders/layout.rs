// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Browser, Folder, FolderId, HashMap, MAX_FOLDER_DEPTH, Node, SpaceId, TREE_SECTIONS, TabId,
    TabSection, root_index,
};

impl Browser {
    /// Rebuilds folders and restores flat order from the tree after the window's tabs changed.
    /// Entries for closed tabs, tabs now in another section, missing folders, or a folder seen
    /// twice drop out; a folder left out of the tree, with what it holds, is forgotten. A tab the tree lacks joins
    /// the root just past where its flat neighbour before it sits, so new tabs keep their place
    /// and no tab is lost.
    pub(crate) fn relayout(&mut self) {
        let first = self.spaces.first();
        for tab in &mut self.tabs {
            if !self.spaces.contains(tab.space()) {
                tab.set_space(first);
            }
        }
        // Every space's roots are rebuilt together, so one that lost or gained a tab is
        // brought up to date wherever it is parked.
        let active = self.active_space;
        let mut roots = std::mem::take(&mut self.parked_roots);
        roots.insert(active, std::mem::take(&mut self.folder_roots));
        let space_ids: Vec<SpaceId> = self.spaces.all().iter().map(|space| space.id).collect();
        self.folder_slots.take();
        let mut pool: HashMap<FolderId, Folder> = std::mem::take(&mut self.folders)
            .into_iter()
            .map(|folder| (folder.id, folder))
            .collect();
        let mut kept_folders = Vec::with_capacity(pool.len());
        let mut tracked = vec![false; self.tabs.len()];
        for space in &space_ids {
            let space_roots = roots.entry(*space).or_default();
            for section in TREE_SECTIONS {
                let index = root_index(section).unwrap_or_default();
                self.clean_folder_nodes(
                    &mut space_roots[index],
                    (section, *space),
                    1,
                    &mut pool,
                    &mut tracked,
                    &mut kept_folders,
                );
            }
        }
        roots.retain(|space, _| space_ids.contains(space));
        self.folders = kept_folders;
        // A tab peeks only from the folders around it, so one that left or closed stops.
        for at in 0..self.folders.len() {
            let id = self.folders[at].id;
            let peeking = std::mem::take(&mut self.folders[at].peeking);
            let kept = peeking
                .into_iter()
                .filter(|tab| self.node_holds(Node::Folder(id), *tab))
                .collect();
            self.folders[at].peeking = kept;
        }

        let mut flat = Vec::with_capacity(self.tabs.len());
        for (position, tab) in self.tabs.iter().enumerate() {
            let Some(root) = root_index(tab.section()) else {
                flat.push((tab.id(), None));
                continue;
            };
            if tracked[position] {
                continue;
            }
            let previous = self.tabs[..position]
                .iter()
                .rev()
                .find(|other| other.section() == tab.section() && other.space() == tab.space());
            let space_roots = roots.entry(tab.space()).or_default();
            let at = previous
                .and_then(|previous| {
                    space_roots[root]
                        .iter()
                        .rposition(|node| self.node_holds(*node, previous.id()))
                })
                .map_or(0, |at| at + 1);
            space_roots[root].insert(at, Node::Tab(tab.id()));
        }

        // The active space comes first, then the others in switcher order.
        let ranked = std::iter::once(&active).chain(space_ids.iter().filter(|id| **id != active));
        for space in ranked {
            let Some(space_roots) = roots.get(space) else {
                continue;
            };
            for section in TREE_SECTIONS {
                let index = root_index(section).unwrap_or_default();
                self.flatten(&space_roots[index], None, &mut flat);
            }
        }
        self.apply_tab_order(flat.into_iter());
        self.folder_roots = roots.remove(&active).unwrap_or_default();
        self.parked_roots = roots;
        // Favourites of the profile on screen lead; the others wait behind every tab.
        self.resort();
    }

    /// [`Self::relayout`] for a window with no folders: the roots are just the flat list, so
    /// rebuilding them costs one pass and moves no tab. Callers keep the flat list in section
    /// order, and with no folder left every tab already has none.
    pub(in crate::browser) fn sync_roots_without_folders(&mut self) {
        for root in &mut self.folder_roots {
            root.clear();
        }
        self.parked_roots.clear();
        for slot in 0..self.tabs.len() {
            let tab = &self.tabs[slot];
            self.append_root_tab(tab.id(), tab.section(), tab.space());
        }
    }

    pub(in crate::browser) fn append_root_tab(
        &mut self,
        id: TabId,
        section: TabSection,
        space: SpaceId,
    ) {
        let Some(root) = root_index(section) else {
            return;
        };
        let roots = if space == self.active_space {
            &mut self.folder_roots
        } else {
            self.parked_roots.entry(space).or_default()
        };
        roots[root].push(Node::Tab(id));
    }

    fn flatten(
        &self,
        nodes: &[Node],
        folder: Option<FolderId>,
        flat: &mut Vec<(TabId, Option<FolderId>)>,
    ) {
        for node in nodes {
            match node {
                Node::Tab(id) => flat.push((*id, folder)),
                Node::Folder(id) => {
                    if let Some(inner) = self.folder(*id) {
                        self.flatten(&inner.children, Some(*id), flat);
                    }
                }
            }
        }
    }

    pub(super) fn node_holds(&self, node: Node, tab: TabId) -> bool {
        match node {
            Node::Tab(id) => id == tab,
            Node::Folder(folder) => self.folder(folder).is_some_and(|folder| {
                folder
                    .children
                    .iter()
                    .any(|child| self.node_holds(*child, tab))
            }),
        }
    }

    /// Keeps the entries of `nodes` that still belong in `root` at `depth`, moving each kept
    /// folder from `pool` to `kept` so none is visited twice.
    fn clean_folder_nodes(
        &self,
        nodes: &mut Vec<Node>,
        root: (TabSection, SpaceId),
        depth: usize,
        pool: &mut HashMap<FolderId, Folder>,
        tracked: &mut [bool],
        kept: &mut Vec<Folder>,
    ) {
        nodes.retain(|&node| match node {
            Node::Tab(id) => {
                let Some(slot) = self.tab_slot(id) else {
                    return false;
                };
                let tab = &self.tabs[slot];
                if tracked[slot] || (tab.section(), tab.space()) != root {
                    return false;
                }
                tracked[slot] = true;
                true
            }
            Node::Folder(id) => {
                let Some(mut folder) = pool.remove(&id) else {
                    return false;
                };
                if folder.section != root.0 || depth > MAX_FOLDER_DEPTH {
                    return false;
                }
                let mut children = std::mem::take(&mut folder.children);
                let slot = kept.len();
                kept.push(folder);
                self.clean_folder_nodes(&mut children, root, depth + 1, pool, tracked, kept);
                kept[slot].children = children;
                true
            }
        });
    }
}
