// SPDX-License-Identifier: GPL-3.0-only

use super::{Browser, TabId};
use crate::tab::TabSection;
use elaris_core::context::ProfileId;

mod placement;

pub(crate) use elaris_session::split::{DIVIDER, MAX_PANES, PaneDrop, Split, widths};
/// A split as it was before Remove Pane or Exit Split View, for Undo. See
/// [`Browser::split_change`].
#[derive(Clone, Copy)]
pub(crate) struct SplitUndo {
    before: Split,
    after: Option<Split>,
    current: bool,
    active: Option<TabId>,
}

impl SplitUndo {
    /// Replace identities of tabs recreated by Reopen Closed Tab. Earlier closes
    /// may still name them as survivors of an earlier, larger split.
    pub(crate) fn rebind(&mut self, copies: &std::collections::HashMap<TabId, TabId>) {
        for split in std::iter::once(&mut self.before).chain(&mut self.after) {
            for id in split.panes.iter_mut().flatten() {
                if let Some(&copy) = copies.get(id) {
                    *id = copy;
                }
            }
        }
        if let Some(active) = &mut self.active
            && let Some(&copy) = copies.get(active)
        {
            *active = copy;
        }
    }
}

impl Browser {
    /// Restore these as parked splits first. The command activates the chosen
    /// pane only after every tab and every valid split is back in place.
    pub(crate) fn closed_split_undo(&self, before: Split) -> SplitUndo {
        let after = self
            .splits()
            .find(|s| before.tabs().any(|tab| s.contains(tab)))
            .copied();
        SplitUndo {
            before,
            after,
            current: false,
            active: None,
        }
    }

    /// Sets the Maximum panes limit and trims every split down to it.
    pub(crate) fn set_split_view_limit(&mut self, limit: usize) {
        if self.split_view_limit != limit {
            self.split_view_limit = limit;
            self.mark_session_changed();
            self.trim_splits();
        }
    }

    /// Sets the limit of `profile`, one that is not the window's own, and trims its splits.
    pub(crate) fn set_other_split_limit(&mut self, profile: ProfileId, limit: usize) {
        if self.split_limits.insert(profile, limit) != Some(limit) {
            self.trim_splits();
        }
    }

    /// Makes `profile` the window's own, with its own limit, in place of `previous`. Splits of
    /// both keep the panes their own profile allows.
    pub(crate) fn follow_split_limit(
        &mut self,
        previous: ProfileId,
        profile: ProfileId,
        limit: usize,
    ) {
        self.split_limits.insert(previous, self.split_view_limit);
        self.split_limits.remove(&profile);
        self.split_view_limit = limit;
    }

    /// The Maximum panes limit of the profile whose space a split of `tabs` is in.
    pub(crate) fn split_limit(&self, tabs: impl IntoIterator<Item = TabId>) -> usize {
        tabs.into_iter()
            .find_map(|tab| self.tab(tab))
            .map(|tab| match tab.section() {
                TabSection::Favourite => tab.profile(),
                _ => self.space_profile(tab.space()),
            })
            .map_or(self.split_view_limit, |profile| {
                self.profile_split_limit(profile)
            })
            .min(MAX_PANES)
    }

    /// The Maximum panes limit of `profile`, the window's own unless it has another.
    pub(super) fn profile_split_limit(&self, profile: ProfileId) -> usize {
        self.split_limits
            .get(&profile)
            .copied()
            .unwrap_or(self.split_view_limit)
            .min(MAX_PANES)
    }

    /// Makes every split fit its profile's Maximum panes limit. Panes past it leave as normal
    /// tabs, placed right after the split's other tabs in their section, and a split left with
    /// one tab ends. An active tab that leaves the split on screen stays active and shows alone.
    pub(crate) fn trim_splits(&mut self) {
        let mut groups = Vec::new();
        let active_was_shown = self.displayed_split().is_some();
        let current = self.split.take();
        let parked = std::mem::take(&mut self.parked_splits);
        let mut trim = |split: Split| {
            let limit = self.split_limit(split.tabs());
            if split.pane_count <= limit {
                return Some(split);
            }
            let (kept, leaving) = split.trimmed(limit);
            groups.push((split, leaving));
            kept
        };
        let current = current.and_then(&mut trim);
        let parked: Vec<_> = parked.into_iter().filter_map(&mut trim).collect();
        self.split = current;
        self.parked_splits = parked;
        if groups.is_empty() {
            return;
        }
        for (split, leaving) in groups {
            let mut placed = Vec::new();
            for &tab in &leaving {
                let section = self.tab(tab).map(|tab| tab.section());
                // The last tab of the split in this tab's section: kept, or one placed already.
                // With none, the tab stays where it is and the next ones follow it.
                let anchor = split
                    .tabs()
                    .filter(|other| !leaving.contains(other) || placed.contains(other))
                    .filter(|other| self.tab(*other).map(|tab| tab.section()) == section)
                    .max_by_key(|other| self.tab_slot(*other));
                if anchor.is_none_or(|after| self.place_after(tab, after)) {
                    placed.push(tab);
                }
            }
        }
        if active_was_shown && self.displayed_split().is_none() {
            self.park_split();
        }
        self.mark_session_changed();
    }

    /// Puts `split`, whose tabs just arrived from another window, on screen with `shown` focused,
    /// without waking any page: [`Self::activate_tab`] shows it once the move is kept. It is
    /// trimmed to the Maximum panes limit first, so a pane that leaves keeps sleeping as a
    /// normal tab.
    pub(crate) fn receive_split(&mut self, split: Split, shown: TabId) {
        self.split = Some(split);
        self.mark_session_changed();
        if self.selection.active() != Some(shown) {
            self.reset_input();
            self.set_active(shown);
        }
        self.trim_splits();
    }

    /// Moves `id` right after `after` when both sit in the same section of the space on screen,
    /// into `after`'s folder when it has one. True when it moved.
    fn place_after(&mut self, id: TabId, after: TabId) -> bool {
        use super::folders::Node;

        let Some(section) = self.tab(id).map(|tab| tab.section()) else {
            return false;
        };
        if section != crate::tab::TabSection::Favourite {
            // Placing puts a tab in the space on screen, so both must already be there.
            let shown = |id| self.section_tabs(section).any(|tab| tab.id() == id);
            if !shown(id) || !shown(after) {
                return false;
            }
            let parent = self.parent_of(Node::Tab(after));
            let entries = match parent {
                Some(folder) => self
                    .folder(folder)
                    .map_or(&[][..], |found| &found.children[..]),
                None => self.section_root(section),
            };
            let Some(slot) = entries
                .iter()
                .filter(|node| **node != Node::Tab(id))
                .position(|node| *node == Node::Tab(after))
            else {
                return false;
            };
            return self.place_tabs_at(&[id], section, parent, slot + 1).is_ok();
        }
        let Some(index) = self
            .section_tabs(section)
            .filter(|tab| tab.id() != id)
            .position(|tab| tab.id() == after)
        else {
            return false;
        };
        self.move_tab_to(id, section, index + 1).is_ok()
    }

    pub(crate) fn focused_side(&self) -> usize {
        self.displayed_split()
            .and_then(|split| {
                split
                    .panes()
                    .iter()
                    .position(|pane| *pane == self.selection.active())
            })
            .unwrap_or(0)
    }

    pub(crate) fn visible_tabs(&self) -> Vec<Option<TabId>> {
        self.displayed_split().map_or_else(
            || vec![self.selection.active(), None],
            |split| split.panes().to_vec(),
        )
    }

    pub(crate) fn displayed_split(&self) -> Option<Split> {
        self.split.filter(|split| {
            if self.fullscreen_tab().is_some() {
                return false;
            }
            let panes = split.panes();
            panes.contains(&None) || panes.contains(&self.selection.active())
        })
    }

    pub(crate) fn begin_split(&mut self, id: TabId, side: usize) {
        if self.tab(id).is_none() {
            return;
        }
        self.park_split();
        self.split = Some(placement::picker(id, side));
        self.finish_split_placement(id);
    }

    fn finish_split_placement(&mut self, id: TabId) {
        self.release_parked(id);
        self.mark_session_changed();
        self.activate_tab(id);
    }

    pub(crate) fn place_split(&mut self, id: TabId, side: usize) {
        if self.tab(id).is_none() {
            return;
        }
        if self.displayed_split().is_none() {
            let Some(partner) = self.split_partner(id) else {
                self.activate_tab(id);
                return;
            };
            self.begin_split(partner, usize::from(side == 0));
        }
        if let Some(split) = self.split {
            let limit = self.split_limit(split.tabs());
            let Some(placed) = placement::at_side(split, id, side, limit) else {
                return;
            };
            self.split = Some(placed);
        }
        self.finish_split_placement(id);
    }

    /// Split Left and Split Right on a split that is full on screen: moves `id` to its first or
    /// last pane, adding a pane below the Maximum panes limit and replacing that edge's page at it.
    /// Without a split on screen, `id` pairs with the page there as [`Self::place_split`] does.
    pub(crate) fn split_to_edge(&mut self, id: TabId, left: bool) {
        let Some(split) = self.displayed_split() else {
            self.place_split(id, usize::from(!left));
            return;
        };
        if self.tab(id).is_none() {
            return;
        }
        let edge = if left {
            split.panes().first()
        } else {
            split.panes().last()
        };
        // A tab already at that edge keeps the layout, rows included.
        if edge == Some(&Some(id)) {
            self.activate_tab(id);
            return;
        }
        self.split = placement::at_edge(&split, id, left, self.split_limit(split.tabs()));
        self.finish_split_placement(id);
    }

    /// The tab a new split pairs with `id`: the page on screen, or the last one used when `id`
    /// is that page.
    pub(crate) fn split_partner(&self, id: TabId) -> Option<TabId> {
        self.recent_tabs().into_iter().find(|tab| *tab != id)
    }

    /// Opens the link a page menu was opened on in tab `source` in a new tab beside it in split
    /// view. The new tab loads the navigation Ladybird prepared, keeping its referrer and origin
    /// as a middle click does. A page outside the split on screen starts a split of its own.
    pub(crate) fn split_context_link(
        &mut self,
        source: TabId,
        url: String,
        request: u64,
    ) -> Option<TabId> {
        if !self.tab(source).is_some_and(|tab| !tab.is_internal())
            || elaris_session::internal::InternalRoute::is_internal_address(&url)
        {
            return None;
        }
        let in_split = self
            .displayed_split()
            .is_some_and(|split| split.contains(source));
        if !in_split {
            self.begin_split(source, 0);
        }
        let side = self.link_side(source);
        self.send(source, super::ViewCommand::PrepareContext(request));
        // The prepared navigation loads only in the session of the page that prepared it.
        let space = self.opener_space(source).unwrap_or(self.active_space);
        let profile = self.tab(source)?.site();
        let tab = self.insert_tab_in(
            url,
            String::new(),
            false,
            TabSection::Regular,
            (space, profile),
            None,
        );
        if let Some(page) = self.tab_mut(tab) {
            page.engine.pending_load = None;
            page.opener = Some(source);
        }
        self.send(tab, super::ViewCommand::LoadPrepared { source, request });
        self.place_split(tab, side);
        Some(tab)
    }

    /// The pane a page opened from `source` takes in the split on screen: an empty pane, else a
    /// new pane below the Maximum panes limit, else the neighbour of `source`, which stays. A
    /// neighbour in `source`'s own row goes first.
    pub(crate) fn link_side(&self, source: TabId) -> usize {
        self.displayed_split()
            .map_or(1, |split| self.link_side_in(&split, source))
    }

    /// [`Self::link_side`] in `split`.
    pub(super) fn link_side_in(&self, split: &Split, source: TabId) -> usize {
        let limit = self.split_limit(split.tabs());
        let panes = split.panes();
        let at = panes.iter().position(|pane| *pane == Some(source));
        if let Some(empty) = panes.iter().position(Option::is_none) {
            empty
        } else if split.pane_count < limit {
            split.pane_count
        } else {
            let Some(at) = at else { return 1 };
            let row = split
                .row_ranges()
                .into_iter()
                .find(|row| row.contains(&at))
                .unwrap_or(at..at + 1);
            if at + 1 < row.end {
                at + 1
            } else if at > row.start {
                at - 1
            } else if at + 1 < panes.len() {
                at + 1
            } else {
                at.saturating_sub(1)
            }
        }
    }

    /// Adds an empty pane for the split picker, at the end of the last row or in a new row
    /// below, unless one already waits for a tab.
    pub(crate) fn add_split_pane(&mut self, below: bool) -> bool {
        let Some(before) = self.split else {
            return false;
        };
        if before.pane_count >= self.split_limit(before.tabs()) || before.panes().contains(&None) {
            return false;
        }
        let added = if below {
            before.grown_below()
        } else {
            before.grown()
        };
        self.split = Some(added);
        self.added_pane = Some((added, before));
        self.mark_session_changed();
        true
    }

    pub(crate) fn cancel_split_picker(&mut self, side: usize) {
        let added = self.added_pane.take();
        let Some(split) = &mut self.split else { return };
        let count = split.panes().len();
        if split.panes().get(side) != Some(&None) {
            return;
        }
        if count == 2 {
            self.exit_split(None);
        } else {
            let before = *split;
            split.remove_pane(side);
            if let Some((after, original)) = added
                && after == before
                && side + 1 == count
            {
                *split = original;
            }
            self.mark_session_changed();
        }
    }

    pub(crate) fn swap_split(&mut self) {
        if let Some(split) = &mut self.split {
            split.panes.swap(0, 1);
            self.mark_session_changed();
        }
    }

    /// Swaps `id`'s pane with the next one, or the one before when it is last, in the split
    /// holding it, on screen or put away.
    pub(crate) fn swap_split_of(&mut self, id: TabId) {
        let Some(split) = self
            .split
            .iter_mut()
            .chain(&mut self.parked_splits)
            .find(|split| split.contains(id))
        else {
            return;
        };
        let count = split.panes().len();
        let Some(at) = split.panes().iter().position(|pane| *pane == Some(id)) else {
            return;
        };
        split
            .panes
            .swap(at, if at + 1 < count { at + 1 } else { at - 1 });
        self.mark_session_changed();
    }

    /// The tab of the pane `step` places after the active one in the split on screen, wrapping
    /// around and skipping an empty pane.
    pub(crate) fn pane_tab_after(&self, step: isize) -> Option<TabId> {
        let split = self.displayed_split()?;
        let tabs: Vec<_> = split.tabs().collect();
        let at = tabs
            .iter()
            .position(|tab| Some(*tab) == self.selection.active())?;
        let next = (at as isize + step).rem_euclid(tabs.len() as isize) as usize;
        (next != at).then(|| tabs[next])
    }

    /// Swaps the active pane of the split on screen with the one `step` places from it in its
    /// row, so Move Left and Move Right never jump to another row. True when it moved.
    pub(crate) fn move_active_pane(&mut self, step: isize) -> bool {
        let at = self.focused_side();
        let Some(to) = self
            .displayed_split()
            .filter(|split| split.panes().get(at) == Some(&self.selection.active()))
            .and_then(|split| split.row_neighbor(at, step))
        else {
            return false;
        };
        self.move_pane(at, to, PaneDrop::Swap)
    }

    /// Gives the panes of the split on screen even widths.
    pub(crate) fn even_split(&mut self) {
        if let Some(split) = &mut self.split
            && !split.is_even()
        {
            split.dividers.fill(0.0);
            self.mark_session_changed();
        }
    }

    /// Drops pane `from` of the split on screen on pane `to`. True when the layout changed.
    pub(crate) fn move_pane(&mut self, from: usize, to: usize, drop: PaneDrop) -> bool {
        let Some(moved) = self
            .displayed_split()
            .and_then(|split| split.moved(from, to, drop))
        else {
            return false;
        };
        self.split = Some(moved);
        self.mark_session_changed();
        true
    }

    /// Ends the split holding `id`, on screen or put away.
    pub(crate) fn exit_split_of(&mut self, id: TabId) {
        if self.split.is_some_and(|split| split.contains(id)) {
            self.exit_split(None);
        } else if let Some(index) = self
            .parked_splits
            .iter()
            .position(|split| split.contains(id))
        {
            self.parked_splits.remove(index);
            self.mark_session_changed();
        }
    }

    /// Runs `edit` on the split holding `id`, and returns what puts it back as it was: the split
    /// before, what the edit left of it, and whether it was the current split. None when no split
    /// holds `id` or the edit left it as it was.
    pub(crate) fn split_change(
        &mut self,
        id: TabId,
        edit: impl FnOnce(&mut Self),
    ) -> Option<SplitUndo> {
        let before = *self.splits().find(|split| split.contains(id))?;
        let current = self.split == Some(before);
        let active = self.selection.active();
        edit(self);
        let after = self
            .splits()
            .find(|split| before.tabs().any(|tab| split.contains(tab)))
            .copied();
        (after != Some(before)).then_some(SplitUndo {
            before,
            after,
            current,
            active,
        })
    }

    /// Puts back the split `undo` saved, unless its tabs moved on since: one closed, joined
    /// another split, left this space, or the split changed or no longer fits the pane limit.
    /// A split shown now stays shown. True when it did.
    pub(crate) fn undo_split_change(&mut self, undo: SplitUndo) -> bool {
        let SplitUndo {
            before,
            after,
            current,
            active,
        } = undo;
        if !self.shows_all(&before) || before.panes().len() > self.split_limit(before.tabs()) {
            return false;
        }
        let parked = after.and_then(|after| self.parked_splits.iter().position(|s| *s == after));
        let in_current = after.is_some() && self.split == after;
        if after.is_some() && !in_current && parked.is_none() {
            return false;
        }
        let elsewhere = self
            .splits()
            .any(|split| Some(*split) != after && before.tabs().any(|tab| split.contains(tab)));
        if elsewhere {
            return false;
        }
        if in_current {
            self.split = Some(before);
        } else if let Some(index) = parked {
            self.parked_splits.remove(index);
        }
        if in_current {
            if let Some(active) = active.filter(|id| current && before.contains(*id)) {
                self.activate_tab(active);
            }
        } else if current {
            self.park_split();
            self.split = Some(before);
            if let Some(active) = active.filter(|id| before.contains(*id)) {
                self.activate_tab(active);
            }
        } else {
            self.parked_splits.push(before);
        }
        self.mark_session_changed();
        true
    }

    /// Takes `id` out of the split holding it. The split stays while two tabs remain. When `id`
    /// was the active page of the split on screen, the pane that takes its place becomes active;
    /// otherwise the active tab is kept.
    pub(crate) fn remove_from_split(&mut self, id: TabId) {
        self.remove_from_split_showing(id, None);
    }

    /// [`Self::remove_from_split`], making `next` active instead when it is one of the panes left.
    pub(super) fn remove_from_split_showing(&mut self, id: TabId, next: Option<TabId>) {
        self.release_parked(id);
        let Some(mut split) = self.split.filter(|split| split.contains(id)) else {
            return;
        };
        let shown = self.selection.active() == Some(id) && self.displayed_split().is_some();
        let count = split.pane_count.min(MAX_PANES);
        let at = split.panes[..count]
            .iter()
            .position(|pane| *pane == Some(id))
            .unwrap_or(0);
        split.remove_pane(at);
        let remaining = split.tabs().count();
        self.split = (remaining >= 2).then_some(split);
        self.mark_session_changed();
        if shown {
            let (before, after) = split.panes().split_at(at);
            let beside = after.iter().chain(before.iter().rev()).flatten().next();
            let next = next.filter(|next| split.contains(*next));
            if let Some(next) = next.or(beside.copied()) {
                self.activate_tab(next);
            }
        }
    }

    pub(crate) fn exit_split(&mut self, keep: Option<TabId>) {
        if self.split.take().is_some() {
            self.mark_session_changed();
        }
        if let Some(id) = keep {
            self.activate_tab(id);
        }
    }

    /// Puts the split away without its empty panes, to come back when one of its tabs is shown.
    pub(crate) fn park_split(&mut self) {
        if let Some(split) = self.split.take() {
            self.parked_splits.extend(split.compacted(None));
            self.mark_session_changed();
        }
    }

    /// Puts the current split away once one of its tabs no longer shows in the active space.
    pub(crate) fn park_hidden_split(&mut self) {
        if self.split.is_some_and(|split| !self.shows_all(&split)) {
            self.park_split();
        }
    }

    /// Whether every tab of `split` shows in the active space.
    pub(super) fn shows_all(&self, split: &Split) -> bool {
        split
            .tabs()
            .all(|id| self.tab(id).is_some_and(|tab| self.shows(tab)))
    }

    /// Brings back the parked split that holds `id`, parking the split it replaces. A split with
    /// a tab the active space does not show stays put away, and `id` shows alone.
    pub(super) fn restore_parked_split(&mut self, id: TabId) {
        if self.split.is_some_and(|split| split.contains(id)) {
            return;
        }
        let Some(index) = self
            .parked_splits
            .iter()
            .position(|split| split.contains(id))
        else {
            return;
        };
        if !self.shows_all(&self.parked_splits[index]) {
            return;
        }
        let split = self.parked_splits.remove(index);
        self.park_split();
        self.split = Some(split);
        self.mark_session_changed();
    }

    /// Takes `id` out of the parked splits, forgetting one it leaves with a single tab.
    pub(super) fn release_parked(&mut self, id: TabId) {
        let Some(index) = self
            .parked_splits
            .iter()
            .position(|split| split.contains(id))
        else {
            return;
        };
        match self.parked_splits[index].compacted(Some(id)) {
            Some(split) => self.parked_splits[index] = split,
            None => {
                self.parked_splits.remove(index);
            }
        }
        self.mark_session_changed();
    }

    /// Every split the window keeps: the current one, shown or not, then the parked ones.
    pub(crate) fn splits(&self) -> impl Iterator<Item = &Split> {
        self.split.iter().chain(&self.parked_splits)
    }

    /// The tabs split with `id`, itself included, in pane order; only `id` outside a split.
    pub(crate) fn split_members(&self, id: TabId) -> Vec<TabId> {
        self.splits()
            .find(|split| split.contains(id))
            .map_or_else(|| vec![id], |split| split.tabs().collect())
    }

    /// The rows that `rows` make once their tabs all sit in one place: a split they hold every tab
    /// of is one row, where its first tab is.
    pub(crate) fn joined_rows(&self, rows: &[Vec<TabId>]) -> Vec<Vec<TabId>> {
        let mut joined: Vec<Vec<TabId>> = Vec::new();
        for row in rows {
            if joined.iter().any(|other| other.contains(&row[0])) {
                continue;
            }
            let split = self.split_members(row[0]);
            let whole = split
                .iter()
                .all(|tab| rows.iter().any(|row| row.contains(tab)));
            joined.push(if whole { split } else { row.clone() });
        }
        joined
    }

    /// Whether `card`, the tabs a drag of `id` carries, still move as one: `id` alone, or the
    /// split `id` is in, pane for pane in the card's order. A config reload lowering the pane
    /// limit can break a split up, and a pane drop can reorder it.
    pub(crate) fn carries(&self, id: TabId, card: &[TabId]) -> bool {
        if card.len() <= 1 {
            return card == [id];
        }
        self.split_members(id) == card
    }

    /// Moves the divider to `left`, within the panes' minimum widths. True when this move
    /// newly pinned the divider against one of those limits.
    pub(crate) fn resize_split(&mut self, index: usize, left: f32) -> bool {
        let width = self.window.viewport[0];
        let Some(split) = &mut self.split else {
            return false;
        };
        let Some(&before) = split.dividers.get(index) else {
            return false;
        };
        let arrived = split.resize(width, index, left);
        if before != split.dividers[index] {
            self.release_sidebar_resize();
            self.mark_session_changed();
        }
        arrived
    }

    /// Puts divider `index` back where it was in `before`, the split a cancelled drag started
    /// from. This writes the stored split rather than the displayed one, so entering fullscreen
    /// mid-drag still restores the split that fullscreen hides.
    pub(crate) fn restore_split_divider(&mut self, before: &Split, index: usize) {
        if let Some(split) = &mut self.split
            && split.restore_divider(before, index)
        {
            self.release_sidebar_resize();
            self.mark_session_changed();
        }
    }
}
