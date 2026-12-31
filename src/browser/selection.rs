// SPDX-License-Identifier: GPL-3.0-only

//! Which tab is active, and the order the tabs were last used in.

use super::Browser;
use crate::engine::ViewCommand;
use crate::tab::{Tab, TabId, TabSection};

impl Tab {
    fn awake(&self) -> bool {
        !self.asleep && !self.engine.sleep_requested
    }

    fn dormant_pin(&self) -> bool {
        self.section() != TabSection::Regular
            && (!self.awake() || self.engine.deferred_load && !self.engine.opened)
    }
}

impl Browser {
    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.selection.active().and_then(|id| self.tab(id))
    }

    pub(crate) fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tab_mut(self.selection.active()?)
    }

    pub(crate) fn clear_active_tab(&mut self) {
        self.leave_active_tab();
        self.reset_input();
        if self.selection.active().is_some() || self.split.is_some() {
            self.mark_session_changed();
        }
        self.selection = Default::default();
        self.split = None;
    }

    pub(crate) fn can_follow_close(&self, tab: &Tab) -> bool {
        self.shows(tab)
            && !tab.dormant_pin()
            && !self.splits().any(|split| {
                split.contains(tab.id())
                    && self.shows_all(split)
                    && split
                        .tabs()
                        .any(|id| self.tab(id).is_some_and(Tab::dormant_pin))
            })
    }

    /// The tab to show after `id` sleeps: the first awake tab after it, else the nearest one
    /// before it, as when closing a tab, skipping the tabs split with it. Internal pages count as
    /// awake: they never sleep.
    pub(crate) fn awake_neighbour(&self, id: TabId) -> Option<TabId> {
        self.neighbour_outside_split(id, |tab| tab.awake() && self.can_follow_close(tab))
    }

    /// The first tab after `id` that `wanted` accepts, else the nearest one before it, skipping
    /// the tabs split with `id`.
    pub(crate) fn neighbour_outside_split(
        &self,
        id: TabId,
        wanted: impl Fn(&Tab) -> bool,
    ) -> Option<TabId> {
        let index = self.tab_slot(id)?;
        let group = self.split_members(id);
        let fits = |tab: &Tab| !group.contains(&tab.id()) && self.shows(tab) && wanted(tab);
        self.tabs[index + 1..]
            .iter()
            .find(|tab| fits(tab))
            .or_else(|| self.tabs[..index].iter().rev().find(|tab| fits(tab)))
            .map(Tab::id)
    }

    /// Shows no tab, keeping every tab, their order and their splits: the blank page once the last
    /// awake tab sleeps. Unlike [`Self::clear_active_tab`], the recent tabs stay as they were.
    pub(crate) fn show_no_tab(&mut self) {
        self.leave_active_tab();
        self.reset_input();
        if self.selection.active().is_some() || self.split.is_some() {
            self.mark_session_changed();
        }
        self.selection.hide();
        self.park_split();
        self.sync_engine();
    }

    fn leave_active_tab(&mut self) {
        let Some(id) = self.selection.active() else {
            return;
        };
        let Some(page) = self.tab_mut(id) else {
            return;
        };
        if page.web_fullscreen || page.wants_fullscreen() {
            page.leave_fullscreen();
            self.send(id, ViewCommand::ExitWebFullscreen);
        } else if matches!(page.reader, super::reader::Reader::Pending(_)) {
            self.exit_reader(id);
        }
    }

    pub(super) fn set_active(&mut self, id: TabId) {
        self.focus_extension_sidebar(false);
        if self.selection.active() != Some(id) {
            self.leave_active_tab();
        }
        if self.selection.select(id) {
            self.advance_session_revision();
        }
        self.peek_out(id);
    }

    pub(crate) fn recent_tabs(&self) -> Vec<TabId> {
        self.selection.ordered(self.space_tabs().map(Tab::id))
    }

    /// Shows the tab in the viewport and gives it the page's input. A favourite no space can show
    /// stays hidden, except while its page is asked whether it may close, as it may need an
    /// answer on screen.
    pub(crate) fn activate_tab(&mut self, id: TabId) {
        if !self
            .tab(id)
            .is_some_and(|tab| tab.awaiting_close || self.home_space(tab).is_some())
        {
            return;
        }
        self.reveal_space_of(id);
        let picking = self
            .split
            .is_some_and(|split| split.panes().contains(&None));
        // The split picker takes the tab, even out of a parked split.
        if !picking {
            self.restore_parked_split(id);
        }
        let split_destination = self.split.as_ref().and_then(|split| {
            (!split.panes().contains(&Some(id)))
                .then(|| split.panes().iter().position(Option::is_none))
                .flatten()
        });
        let placed_in_split =
            if let (Some(split), Some(destination)) = (&mut self.split, split_destination) {
                split.panes[destination] = Some(id);
                true
            } else {
                false
            };
        if placed_in_split {
            self.release_parked(id);
            self.mark_session_changed();
        }
        if self.selection.active() != Some(id) {
            self.reset_input();
            self.set_active(id);
        } else {
            self.peek_out(id);
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.engine.deferred_load = false;
        }
        // Internal pages in other visible panes have no engine view to mark them opened.
        if let Some(split) = self.displayed_split() {
            for pane in split.tabs() {
                if let Some(tab) = self.tab_mut(pane).filter(|tab| tab.is_internal()) {
                    tab.engine.deferred_load = false;
                }
            }
        }
        // Tell the engine now: the frame's poll has already run, and an idle window may not
        // poll again until something else wakes it, leaving the page hidden meanwhile.
        self.sync_engine();
    }
}
