// SPDX-License-Identifier: GPL-3.0-only

use super::{Browser, Tab, TabId};
use crate::tab::FolderId;

const INDEX_AT: usize = 32;

impl Browser {
    pub(crate) fn tab_slot(&self, id: TabId) -> Option<usize> {
        let last = self.last_tab_slot.get();
        if self.tabs.get(last).is_some_and(|tab| tab.id() == id) {
            return Some(last);
        }
        let slot = self.find_tab_slot(id)?;
        self.last_tab_slot.set(slot);
        Some(slot)
    }

    fn find_tab_slot(&self, id: TabId) -> Option<usize> {
        if self.tabs.len() < INDEX_AT {
            return self.tabs.iter().position(|tab| tab.id() == id);
        }
        self.tab_slots
            .get_or_init(|| {
                self.tabs
                    .iter()
                    .enumerate()
                    .map(|(slot, tab)| (tab.id(), slot))
                    .collect()
            })
            .get(&id)
            .copied()
    }

    /// A split can switch focus and sync views before the enclosing move finishes.
    pub(in crate::browser) fn invalidate_tab_views(&mut self) {
        self.view_slots = None;
        self.extension_tabs_changed = true;
    }

    fn note_incoming_tab(&mut self, tab: &Tab) {
        self.invalidate_tab_views();
        if let Some(due) = tab.player_deadline() {
            self.note_player_deadline(due);
        }
        // A transferred tab or promoted Peek can arrive mid-load.
        if tab.load_progress.resetting {
            self.resetting_loads.insert(tab.id());
        }
    }

    pub(in crate::browser) fn insert_in_order(&mut self, slot: usize, tab: Tab) {
        self.note_incoming_tab(&tab);
        if slot != self.tabs.len() {
            self.tab_slots.take();
        } else if let Some(slots) = self.tab_slots.get_mut() {
            slots.insert(tab.id(), slot);
        }
        self.tabs.insert(slot, tab);
    }

    pub(in crate::browser) fn replace_in_order(&mut self, slot: usize, tab: Tab) -> Tab {
        self.resetting_loads.remove(&self.tabs[slot].id());
        self.note_incoming_tab(&tab);
        let id = tab.id();
        let old = std::mem::replace(&mut self.tabs[slot], tab);
        if let Some(slots) = self.tab_slots.get_mut() {
            slots.remove(&old.id());
            slots.insert(id, slot);
        }
        old
    }

    pub(in crate::browser) fn take_from_order(&mut self, slot: usize) -> Tab {
        let tab = self.tabs.remove(slot);
        self.invalidate_tab_views();
        self.resetting_loads.remove(&tab.id());
        let len = self.tabs.len();
        if len.max(INDEX_AT) < self.tabs.capacity() / 4 {
            self.tabs.shrink_to(2 * len.max(INDEX_AT));
            self.tab_slots.take();
        } else if slot != len || len < INDEX_AT {
            self.tab_slots.take();
        } else if let Some(slots) = self.tab_slots.get_mut() {
            slots.remove(&tab.id());
        }
        tab
    }

    pub(in crate::browser) fn apply_tab_order(
        &mut self,
        order: impl ExactSizeIterator<Item = (TabId, Option<FolderId>)>,
    ) {
        debug_assert_eq!(self.tabs.len(), order.len());
        // Switching spaces can change the shown prefix even when no slots move.
        self.invalidate_tab_views();
        for (slot, (id, folder)) in order.enumerate() {
            let displaced = self.tabs[slot].id();
            if displaced != id {
                let from = self
                    .tab_slot(id)
                    .expect("the new order contains only open tabs");
                self.tabs.swap(from, slot);
                if let Some(slots) = self.tab_slots.get_mut() {
                    slots.insert(id, slot);
                    slots.insert(displaced, from);
                }
            }
            self.tabs[slot].set_folder(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::TabSection;
    use elaris_core::context::ProfileId;

    fn filled() -> Browser {
        let mut browser = Browser::default();
        for i in 0..2 * INDEX_AT {
            browser.open_tab(&format!("tab-{i}.example")).unwrap();
        }
        check(&mut browser);
        browser
    }

    fn check(browser: &mut Browser) {
        for slot in 0..browser.tabs.len() {
            let id = browser.tabs[slot].id();
            assert_eq!(browser.tab_slot(id), Some(slot));
            assert_eq!(browser.tab(id).unwrap().id(), id);
            assert_eq!(browser.tab_mut(id).unwrap().id(), id);
        }
    }

    #[test]
    fn slots_follow_folders_spaces_and_window_transfers() {
        let mut browser = filled();
        let first = browser.tabs[1].id();
        let last = browser.tabs.last().unwrap().id();
        let storage = browser.tabs.as_ptr();
        let folder = browser.create_folder(&[last, first], "Group").unwrap();
        assert_eq!(browser.tabs.as_ptr(), storage);
        assert_eq!(browser.tab(first).unwrap().folder(), Some(folder));
        check(&mut browser);
        browser.move_tab_to(last, TabSection::Favourite, 0).unwrap();
        check(&mut browser);
        let work = browser
            .create_space("Work", None, None, ProfileId::DEFAULT)
            .unwrap();
        assert!(browser.move_tab_to_space(first, work));
        check(&mut browser);
        browser.focus_space(work);
        check(&mut browser);

        let other = crate::profiles::other_profile_id();
        browser.add_profile(other, None);
        let copies = browser.reopen_space_tabs(work, other, &[first]).unwrap();
        assert!(browser.tab(first).is_none());
        let first = copies[&first];
        check(&mut browser);

        let mut destination = filled();
        browser
            .transfer_tab(&mut destination, first, TabSection::Regular, 2)
            .unwrap();
        assert!(browser.tab(first).is_none());
        assert_eq!(destination.tabs[2].id(), first);
        check(&mut browser);
        check(&mut destination);
    }

    #[test]
    fn deferred_groups_can_splice_into_an_indexed_window() {
        use crate::browser::folders::IncomingTab;
        let mut browser = filled();
        let first = browser.tabs[0].id();
        browser.append_deferred_tabs(vec![
            IncomingTab::fixture(TabSection::Pinned, "https://a.example/", "A", "Group"),
            IncomingTab::fixture(TabSection::Regular, "https://b.example/", "B", ""),
        ]);
        assert_eq!(browser.tabs[1].id(), first);
        assert!(browser.tabs[0].folder().is_some());
        check(&mut browser);
    }

    #[test]
    fn relayout_ignores_stale_duplicate_and_misplaced_entries_in_place() {
        use crate::browser::folders::Node;
        let mut browser = filled();
        let closed = browser.tabs.last().unwrap().id();
        browser.close_tab(closed);
        let tab = browser.tabs[3].id();
        let work = browser
            .create_space("Work", None, None, ProfileId::DEFAULT)
            .unwrap();
        let parked = browser.tabs[5].id();
        assert!(browser.move_tab_to_space(parked, work));
        let expected = browser.folder_roots.clone();
        browser.folder_roots[0].push(Node::Tab(tab));
        browser.folder_roots[1].extend([Node::Tab(tab), Node::Tab(closed), Node::Tab(parked)]);
        let root = browser.folder_roots[1].as_ptr();
        browser.relayout();
        assert_eq!(browser.folder_roots, expected);
        assert_eq!(browser.folder_roots[1].as_ptr(), root);
        assert_eq!(
            browser.space_root(TabSection::Regular, work),
            [Node::Tab(parked)]
        );
        check(&mut browser);
    }

    #[test]
    fn closing_most_tabs_releases_excess_storage() {
        let mut browser = filled();
        for i in 0..6 * INDEX_AT {
            browser.open_tab(&format!("more-{i}.example")).unwrap();
        }
        let capacity = browser.tabs.capacity();
        while browser.tabs.len() > INDEX_AT {
            browser.close_tab(browser.tabs.last().unwrap().id());
        }
        assert!(browser.tabs.capacity() <= capacity / 2);
        check(&mut browser);
    }

    #[test]
    fn slots_follow_appends_and_closes_across_the_index_threshold() {
        let mut browser = filled();
        let added = browser.open_tab("added.example").unwrap();
        check(&mut browser);
        browser.close_tab(added);
        assert!(browser.tab(added).is_none());
        while browser.tabs.len() >= INDEX_AT {
            let id = browser.tabs[2].id();
            browser.close_tab(id);
            assert!(browser.tab(id).is_none());
            check(&mut browser);
        }
        assert!(browser.tab_slots.get().is_none());
        browser.open_tab("one-more.example").unwrap();
        check(&mut browser);
    }
}
