// SPDX-License-Identifier: GPL-3.0-only

//! Reopen the last approved close as one action, even after switching Spaces.
//! This lives on one AppState, alongside the individual reopen entries. No
//! session data, live views or callbacks are shared between windows.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use elaris_session::spaces::SpaceId;
use elaris_ui::Tx;

use super::folder_close::ClosedFolder;
use super::{AppState, RECENTLY_CLOSED_LIMIT, RecentlyClosedTab};
use crate::browser::folders::Node;
use crate::browser::split::SplitUndo;
use crate::tab::{Tab, TabId, TabSection};
use crate::toast::Toast;

/// Each live Undo can expose at most one history list, even for a larger group.
#[derive(Default)]
pub(super) struct ClosedOverflow {
    pub(super) entries: Vec<RecentlyClosedTab>,
    limit: usize,
}

impl ClosedOverflow {
    pub(super) fn save(&mut self, history: &[RecentlyClosedTab], closing: usize) {
        let kept = RECENTLY_CLOSED_LIMIT.saturating_sub(closing);
        if self.limit != 0 && history.len() > kept {
            self.entries.splice(..0, history[kept..].iter().cloned());
            self.entries.truncate(self.limit);
        }
    }
}

/// Owned by the toast, so expiry and dismissal release the same space as Undo.
pub(super) struct HistoryReservation {
    overflow: Rc<RefCell<ClosedOverflow>>,
    slots: usize,
}

impl Drop for HistoryReservation {
    fn drop(&mut self) {
        let mut overflow = self.overflow.borrow_mut();
        overflow.limit -= self.slots;
        let limit = overflow.limit;
        overflow.entries.truncate(limit);
    }
}

#[derive(Clone)]
pub(super) enum ClosedLayout {
    Folder(Rc<ClosedFolder>),
    Tabs(Rc<ClosedTabs>),
}

/// Tabs closed in one go, shared by the Undo toast and the window's close history.
pub(super) struct ClosedTabs {
    entries: Vec<RecentlyClosedTab>,
    splits: RefCell<Vec<SplitUndo>>,
    active: Cell<Option<TabId>>,
}

impl ClosedLayout {
    fn entries(&self) -> &[RecentlyClosedTab] {
        match self {
            Self::Folder(folder) => &folder.remembered,
            Self::Tabs(tabs) => &tabs.entries,
        }
    }

    // close_approved assigns consecutive orders and returns the newest first.
    fn contains(&self, entry: &RecentlyClosedTab) -> bool {
        let entries = self.entries();
        entries
            .first()
            .and_then(|first| first.order.checked_sub(entry.order))
            .and_then(|offset| entries.get(usize::try_from(offset).ok()?))
            .is_some_and(|closed| closed.is(entry))
    }
}

fn rebind_node(node: Option<Node>, copies: &HashMap<TabId, TabId>) -> Option<Node> {
    match node {
        Some(Node::Tab(id)) => Some(Node::Tab(copies.get(&id).copied().unwrap_or(id))),
        _ => node,
    }
}

impl AppState {
    pub(super) fn remember_layout(&mut self, layout: ClosedLayout) {
        // Each retained layout owns at least one distinct pending entry in
        // the bounded history or the overflow reserved by live Undo actions.
        let overflow = self.closed_overflow.borrow();
        self.closed_layouts.retain(|old| {
            self.recently_closed
                .iter()
                .chain(&overflow.entries)
                .any(|entry| !entry.reopened.get() && old.contains(entry))
        });
        self.closed_layouts.insert(0, layout);
    }

    /// What the Undo toast says once `targets` close, or None when it would only get in the way.
    /// Closing one ordinary tab is too common for a toast each time, and Reopen Closed Tab brings
    /// it back.
    pub(super) fn close_undo_message(&self, targets: &[TabId]) -> Option<String> {
        match targets {
            [] => None,
            [tab] => match self.browser.tab(*tab)?.section() {
                TabSection::Regular => None,
                TabSection::Pinned => Some("Pinned tab closed".to_owned()),
                TabSection::Favourite => Some("Favourite closed".to_owned()),
            },
            _ => Some(format!("{} tabs closed", targets.len())),
        }
    }

    /// Queues the toast whose Undo reopens `closed`. Call it once the window shows what it will
    /// after the close, so Undo can tell whether the user has moved on.
    pub(super) fn offer_close_undo(
        &mut self,
        message: String,
        closed: Rc<ClosedTabs>,
        reservation: HistoryReservation,
    ) {
        let shown = self.browser.active_tab().map(Tab::id);
        let toast = Toast::new(message).action("Undo", move |state: &mut AppState, tx| {
            state.undo_tabs_close(&closed, Some(shown), tx);
            drop(reservation);
        });
        self.closed_toasts.push(toast);
    }

    /// Closes `targets`, remembering them as one close. A lone tab outside a split needs no
    /// layout of its own unless `offer` says an Undo toast will hold it.
    pub(super) fn close_with_layout(
        &mut self,
        targets: Vec<TabId>,
        started: Instant,
        offer: bool,
    ) -> Option<Rc<ClosedTabs>> {
        if targets.is_empty() {
            return None;
        }
        // Ordinary single-tab closes don't need a set or a layout of their own.
        let ids = (targets.len() > 1).then(|| targets.iter().copied().collect::<HashSet<_>>());
        let active = self.browser.active_tab().map(Tab::id);
        let before: Vec<_> = self
            .browser
            .splits()
            .filter(|split| {
                split.tabs().any(|id| {
                    ids.as_ref()
                        .map_or(id == targets[0], |ids| ids.contains(&id))
                })
            })
            .filter_map(|split| split.compacted(None))
            .collect();
        let entries = self.close_approved(targets, started);
        if entries.is_empty()
            || (!offer && entries.len() == 1 && before.is_empty() && self.closed_layouts.is_empty())
        {
            return None;
        }
        let splits = before
            .into_iter()
            .map(|split| self.browser.closed_split_undo(split))
            .collect();
        let closed = Rc::new(ClosedTabs {
            entries,
            splits: RefCell::new(splits),
            active: Cell::new(active),
        });
        self.remember_layout(ClosedLayout::Tabs(Rc::clone(&closed)));
        Some(closed)
    }

    // A saved neighbour was still open at the time of the close. Following
    // only later closes keeps the walk acyclic even if tabs have moved.
    fn later_sibling(&self, from: &RecentlyClosedTab, to: &RecentlyClosedTab) -> bool {
        if from.order >= to.order || from.section != to.section || from.folder != to.folder {
            return false;
        }
        if from.section != TabSection::Favourite {
            return from.space == to.space;
        }
        from.profile == to.profile
            && (!self.browser.separate_favourites()
                || self.reopen_space(from) == self.reopen_space(to))
    }

    fn sibling_precedes(&self, closed: &RecentlyClosedTab, left: Node, right: Node) -> bool {
        // Many tabs in one group can share a neighbour. The flat tab index
        // follows tree order, but empty folders only appear in the tree.
        if let (Node::Tab(a), Node::Tab(b)) = (left, right) {
            let slot = |id| {
                let index = self.browser.tab_slot(id)?;
                let tab = &self.browser.tabs()[index];
                (tab.section() == closed.section
                    && tab.folder() == closed.folder
                    && self.browser.shows(tab))
                .then_some(index)
            };
            return slot(a).zip(slot(b)).is_some_and(|(a, b)| a < b);
        }
        let mut siblings =
            RecentlyClosedTab::siblings(&self.browser, closed.section, closed.folder, closed.space);
        siblings.any(|node| node == left) && siblings.any(|node| node == right)
    }

    /// Recreated tabs can also be neighbours and split partners of pending closes.
    pub(super) fn rebind_closed_tabs(
        &mut self,
        copies: &HashMap<TabId, TabId>,
        restored: &[RecentlyClosedTab],
    ) {
        let overflow = self.closed_overflow.borrow();
        let pending: HashMap<_, _> = self
            .recently_closed
            .iter()
            .chain(&overflow.entries)
            .chain(self.closed_layouts.iter().flat_map(ClosedLayout::entries))
            .filter(|entry| !entry.reopened.get())
            .map(|entry| (entry.id, entry))
            .collect();
        for entry in pending.values() {
            entry
                .neighbours
                .set(entry.neighbours.get().map(|node| rebind_node(node, copies)));
        }
        // Propagate the reverse link only as far as the closest live sibling.
        for entry in restored {
            let Some(&copy) = copies.get(&entry.id) else {
                continue;
            };
            for side in 0..2 {
                let mut from = entry;
                while let Some(Node::Tab(id)) = from.neighbours.get()[side]
                    && let Some(&other) = pending.get(&id)
                    && self.later_sibling(from, other)
                {
                    let mut neighbours = other.neighbours.get();
                    // A tab or folder may have moved into the gap between closes.
                    // Keep the rightmost predecessor and the leftmost successor.
                    let candidate = Node::Tab(copy);
                    if let Some(saved) = neighbours[1 - side]
                        && match side {
                            0 => self.sibling_precedes(other, saved, candidate),
                            _ => self.sibling_precedes(other, candidate, saved),
                        }
                    {
                        break;
                    }
                    neighbours[1 - side] = Some(candidate);
                    other.neighbours.set(neighbours);
                    from = other;
                }
            }
        }

        for layout in &mut self.closed_layouts {
            if let ClosedLayout::Tabs(tabs) = layout {
                for split in tabs.splits.borrow_mut().iter_mut() {
                    split.rebind(copies);
                }
                if let Some(&copy) = tabs.active.get().and_then(|id| copies.get(&id)) {
                    tabs.active.set(Some(copy));
                }
            }
        }
    }

    /// The space a closed page reopens in: its own, or for a favourite another of its profile
    /// once its own is gone. None when there is none.
    fn reopen_space(&self, closed: &RecentlyClosedTab) -> Option<SpaceId> {
        let browser = &self.browser;
        if closed.section != TabSection::Favourite {
            return Some(closed.space).filter(|space| browser.spaces().contains(*space));
        }
        closed
            .favourite_space
            .filter(|_| browser.separate_favourites())
            .into_iter()
            .chain([closed.space])
            .find(|space| browser.space_has_profile(*space, closed.profile))
            .or_else(|| browser.last_space_of(closed.profile))
    }

    pub(super) fn enter_reopen_space(&mut self, space: SpaceId, tx: &mut Tx) -> bool {
        if !self.browser.spaces().contains(space) {
            self.toasts.show(tx, "The original Space was deleted");
            // A favourite reopens in another space of its profile.
            let stays = |entry: &RecentlyClosedTab| {
                entry.space != space || entry.section == TabSection::Favourite
            };
            self.recently_closed.retain(stays);
            self.closed_layouts
                .retain(|layout| layout.entries().first().is_some_and(stays));
            return false;
        }
        if self.browser.active_space() != space {
            self.switch_space(space, tx);
        }
        true
    }

    pub(super) fn can_reopen_in(&mut self, closed: &RecentlyClosedTab, space: SpaceId) -> bool {
        self.browser
            .restore_target(&closed.url, space, closed.profile)
            .is_ok()
            && self
                .represent_profile(closed.profile.raw())
                .is_some_and(|profile| self.browser.site(profile, closed.container).is_some())
    }

    /// Why `closed` cannot reopen now.
    fn cannot_reopen_message(&self, closed: &RecentlyClosedTab) -> &'static str {
        match self.reopen_space(closed) {
            None => "To reopen this favourite, create a Space with its container",
            Some(space) => self
                .browser
                .restore_target(&closed.url, space, closed.profile)
                .err()
                .unwrap_or("The closed page’s containers are unavailable"),
        }
    }

    /// The newest close that can reopen: where it is in the closed list, its layout, and the space
    /// it reopens in. One that cannot reopen stays in the list without blocking older ones. A page
    /// whose space was deleted counts, so that the user is told.
    fn next_close(&mut self) -> Option<(usize, Option<ClosedLayout>, SpaceId)> {
        for (at, entry) in self.recently_closed.clone().iter().enumerate() {
            let layout = self
                .closed_layouts
                .iter()
                .find(|layout| layout.contains(entry))
                .cloned();
            if entry.section != TabSection::Favourite && self.reopen_space(entry).is_none() {
                return Some((at, layout, entry.space));
            }
            let group = layout
                .as_ref()
                .map_or(std::slice::from_ref(entry), ClosedLayout::entries);
            let space = group
                .iter()
                .filter(|closed| !closed.reopened.get())
                .find_map(|closed| {
                    let space = self.reopen_space(closed)?;
                    self.can_reopen_in(closed, space).then_some(space)
                });
            if let Some(space) = space {
                return Some((at, layout, space));
            }
        }
        None
    }

    pub(crate) fn reopen_last_close(&mut self, tx: &mut Tx) -> bool {
        if self.recently_closed.is_empty() {
            return false;
        }
        // Don't fill an unrelated pane picker with a restored page.
        if self.has_split_picker() {
            self.toasts
                .show(tx, "Finish choosing a split pane before reopening tabs");
            return false;
        }
        let Some((at, layout, space)) = self.next_close() else {
            let latest = &self.recently_closed[0];
            let message = self.cannot_reopen_message(latest);
            self.toasts.show(tx, message);
            return false;
        };
        if !self.enter_reopen_space(space, tx) {
            return false;
        }
        // Undo removes the layout on success. A partial reopen still needs it.
        match layout {
            Some(ClosedLayout::Folder(closed)) => self.undo_folder_close(&closed, true, tx),
            Some(ClosedLayout::Tabs(closed)) => self.undo_tabs_close(&closed, None, tx),
            None => self.reopen_recently_closed(at).is_some(),
        }
    }

    /// Reopens what is still closed of `closed`, in its original space. The toast passes the tab
    /// it left on screen as `shown`, and takes the screen back only while that tab still has it;
    /// the shortcut always shows what it reopened.
    fn undo_tabs_close(
        &mut self,
        closed: &Rc<ClosedTabs>,
        shown: Option<Option<TabId>>,
        tx: &mut Tx,
    ) -> bool {
        let left: Vec<_> = closed
            .entries
            .iter()
            .filter(|entry| !entry.reopened.get())
            .collect();
        let Some(first) = left.first() else {
            self.toasts.show(tx, "Already reopened");
            return false;
        };
        let current = self.browser.active_tab().map(Tab::id);
        let space = left.iter().find_map(|entry| {
            let space = self.reopen_space(entry)?;
            self.can_reopen_in(entry, space).then_some(space)
        });
        if space.is_none() && self.browser.spaces().contains(first.space) {
            // Stay in the space on screen when nothing can come back to the other one.
            let message = self.cannot_reopen_message(first);
            self.toasts.show(tx, message);
            return false;
        }
        let space = space.unwrap_or(first.space);
        if !self.enter_reopen_space(space, tx) {
            return false;
        }
        let picking = self.has_split_picker();
        let on_screen = self.browser.active_tab().map(Tab::id);
        let mut copies = HashMap::with_capacity(left.len());
        let mut first = None;
        let mut missed = false;
        for entry in left {
            if let Some(copy) = self.restore_closed_entry(entry, &copies) {
                copies.insert(entry.id, copy);
                first.get_or_insert(copy);
                entry.reopened.set(true);
            } else {
                missed = true;
            }
        }
        if !missed {
            self.closed_layouts.retain(
                |layout| !matches!(layout, ClosedLayout::Tabs(other) if Rc::ptr_eq(other, closed)),
            );
        } else {
            self.toasts
                .show(tx, "Some closed pages could not be reopened");
        }
        self.give_back_closed(&closed.entries);
        let Some(first) = first else { return false };
        // Rebinding also changes this close's own IDs when it stays in the history.
        let active = closed.active.get();
        self.rebind_closed_tabs(&copies, &closed.entries);
        // A retry may supply a missing pane, but must leave rebuilt splits alone.
        closed.splits.borrow_mut().retain_mut(|undo| {
            undo.rebind(&copies);
            !self.browser.undo_split_change(*undo)
        });
        // Keep focus on a surviving pane only when its original split
        // was actually rebuilt. Unrelated tabs are not part of this undo.
        let was_active = active.and_then(|id| {
            copies.get(&id).copied().or_else(|| {
                self.browser
                    .splits()
                    .any(|s| s.contains(id) && copies.values().any(|copy| s.contains(*copy)))
                    .then_some(id)
            })
        });
        let show = match shown {
            None => Some(was_active.unwrap_or(first)),
            // Activating would drop the copy into an open split picker.
            Some(shown) if shown == current && !picking => {
                was_active.or_else(|| on_screen.is_none().then_some(first))
            }
            Some(_) => None,
        };
        if let Some(show) = show {
            self.omnibox.close();
            self.activate(show);
        }
        tx.animated();
        true
    }

    pub(super) fn reserve_closed_history(&self, closing: usize) -> HistoryReservation {
        let slots = closing.min(RECENTLY_CLOSED_LIMIT);
        self.closed_overflow.borrow_mut().limit += slots;
        HistoryReservation {
            overflow: Rc::clone(&self.closed_overflow),
            slots,
        }
    }

    /// A missed page may already be in the history or its overflow. Each close
    /// has a unique order, shared by all copies of its entry.
    pub(super) fn give_back_closed(&mut self, group: &[RecentlyClosedTab]) {
        let mut overflow = self.closed_overflow.borrow_mut();
        let mut entries = std::mem::take(&mut self.recently_closed);
        entries.append(&mut overflow.entries);
        entries.retain(|entry| !entry.reopened.get());
        // Groups are already newest first, including those larger than the history.
        entries.extend(
            group
                .iter()
                .filter(|entry| !entry.reopened.get())
                .take(RECENTLY_CLOSED_LIMIT)
                .cloned(),
        );
        entries.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.order));
        entries.dedup_by_key(|entry| entry.order);
        let mut entries = entries.into_iter();
        self.recently_closed = entries.by_ref().take(RECENTLY_CLOSED_LIMIT).collect();
        let limit = overflow.limit;
        overflow.entries.extend(entries.take(limit));
    }

    /// Reopens an individual history entry without duplicating it at folder Undo.
    pub(crate) fn reopen_recently_closed(&mut self, index: usize) -> Option<TabId> {
        let closed = self.recently_closed.get(index)?.clone();
        let tab = self.restore_closed_entry(&closed, &HashMap::new())?;
        self.recently_closed.remove(index).reopened.set(true);
        self.rebind_closed_tabs(&HashMap::from([(closed.id, tab)]), &[closed]);
        self.omnibox.close();
        self.activate(tab);
        Some(tab)
    }

    fn reopen_neighbours(
        &self,
        closed: &RecentlyClosedTab,
        copies: &HashMap<TabId, TabId>,
    ) -> [Option<Node>; 2] {
        let overflow = self.closed_overflow.borrow();
        std::array::from_fn(|side| {
            let mut from = closed;
            loop {
                let node = rebind_node(from.neighbours.get()[side], copies);
                let Some(Node::Tab(id)) = node else {
                    return node;
                };
                let Some(other) = self
                    .recently_closed
                    .iter()
                    .chain(&overflow.entries)
                    .find(|entry| entry.id == id && self.later_sibling(from, entry))
                else {
                    return node;
                };
                from = other;
            }
        })
    }

    fn restore_closed_entry(
        &mut self,
        closed: &RecentlyClosedTab,
        copies: &HashMap<TabId, TabId>,
    ) -> Option<TabId> {
        let space = self.reopen_space(closed)?;
        if self.browser.active_space() != space {
            return None;
        }
        // It reopens in the profile it browsed with, when that profile can still open here.
        let profile = self.represent_profile(closed.profile.raw())?;
        let site = self.browser.site(profile, closed.container)?;
        let section = closed.section;
        let parent = closed.folder.filter(|&folder| {
            self.browser.folder_section(folder) == Some(section)
                && self.browser.folder_space(folder) == space
        });
        let slot = if parent == closed.folder {
            let [previous, next] = self.reopen_neighbours(closed, copies);
            let mut slot = closed.slot;
            for (index, node) in
                RecentlyClosedTab::siblings(&self.browser, section, parent, space).enumerate()
            {
                if Some(node) == next {
                    slot = index;
                    break;
                }
                if Some(node) == previous {
                    slot = index + 1;
                }
            }
            slot
        } else {
            usize::MAX
        };
        let tab = self
            .browser
            .restore_tab_into(
                &closed.url,
                &closed.title,
                true,
                closed.section,
                space,
                site,
            )
            .ok()?;
        let reopened = self.browser.tab_mut(tab)?;
        if closed.pinned_page.is_some() {
            reopened.set_pinned_page(closed.pinned_page.clone());
        }
        reopened.set_favicon(closed.favicon.clone());
        reopened.set_custom_title(closed.custom_title.as_deref());
        if section == TabSection::Favourite {
            let last = self.browser.section_tabs(section).count().saturating_sub(1);
            if self
                .browser
                .move_tab_to(tab, section, slot.min(last))
                .is_err()
            {
                self.browser.close_tab(tab);
                return None;
            }
            if !self.browser.separate_favourites()
                && let Some(reopened) = self.browser.tab_mut(tab)
            {
                reopened.set_favourite_space(closed.favourite_space);
            }
        } else {
            let _ = self.browser.place_tabs_at(&[tab], section, parent, slot);
        }
        Some(tab)
    }
}
