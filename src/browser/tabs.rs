// SPDX-License-Identifier: GPL-3.0-only

//! The ordered tab collection: finding tabs, their sections, and their order.

use std::time::{Duration, Instant};

use super::Browser;
use super::Error;
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::context::ProfileId;
use elaris_session::internal::{InternalPage, InternalRoute};

mod index;

impl Browser {
    /// Lets every load bar that was just drawn empty grow toward its progress.
    pub(crate) fn release_load_progress(&mut self) -> bool {
        if self.resetting_loads.is_empty() {
            return false;
        }
        let mut pending = std::mem::take(&mut self.resetting_loads);
        let mut released = false;
        pending.retain(|&id| {
            let Some(tab) = self.tab_mut(id) else {
                return false;
            };
            released |= tab.load_progress.release();
            tab.load_progress.resetting
        });
        self.resetting_loads = pending;
        released
    }

    pub(crate) fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// Whether a website is open in a tab that extensions run in. Tabs asleep or not yet loaded
    /// don't count.
    pub(crate) fn has_open_extension_website(&self, tabs: &[TabId]) -> bool {
        !self.private
            && tabs.iter().filter_map(|&id| self.tab(id)).any(|tab| {
                tab.engine.opened
                    && tab.default_context()
                    && tab.pending_view_reset.is_none()
                    && !tab.load_failed
                    && tab.error.is_none()
                    && tab.crash.is_none()
                    && (tab.committed_url.starts_with("https://")
                        || tab.committed_url.starts_with("http://"))
            })
    }

    #[cfg(test)]
    pub(crate) fn background_player(&self) -> Option<(&Tab, &elaris::engine_api::Playback)> {
        self.background_players().into_iter().next()
    }

    pub(crate) fn background_players(&self) -> Vec<(&Tab, &elaris::engine_api::Playback)> {
        let mut players: Vec<_> = self
            .tabs()
            .iter()
            .filter_map(|tab| tab.player().map(|session| (tab, session)))
            .filter(|(tab, _)| !self.on_screen(tab.id()))
            .collect();
        players.sort_by_key(|(tab, playback)| (playback.playing, tab.last_seen));
        players.reverse();
        players
    }

    pub(super) fn on_screen(&self, id: TabId) -> bool {
        self.selection.active() == Some(id)
            || (self.displayed_split()).is_some_and(|split| split.panes().contains(&Some(id)))
    }

    pub(super) fn note_player_deadline(&mut self, due: Instant) {
        if self.player_due.is_none_or(|pending| due < pending) {
            self.player_due = Some(due);
            self.player_wake = None;
        }
    }

    /// Note visible playback on every poll. Only scan all tabs when a deadline arrives.
    pub(crate) fn poll_players(&mut self, now: Instant, clock: f64) -> (bool, Option<Duration>) {
        let active = self.selection.active();
        let split = self.displayed_split();
        let panes = split.iter().flat_map(|split| split.tabs());
        let others = panes.filter(|&id| Some(id) != active);
        for id in active.into_iter().chain(others) {
            if let Some(tab) = self.tab_mut(id) {
                tab.see_player();
            }
        }

        let Some(due) = self.player_due else {
            return (false, None);
        };
        let (changed, wait) = if now >= due {
            self.settle_players(now)
        } else {
            // Rune rounds wakes to nanoseconds. A wake before the monotonic deadline must rearm.
            if self.player_wake.is_some_and(|wake| wake - clock > 1e-9) {
                return (false, None);
            }
            (false, Some(due - now))
        };
        self.player_due = wait.map(|delay| now + delay);
        self.player_wake = wait.map(|delay| clock + delay.as_secs_f64());
        (changed, wait)
    }

    /// Lists the players whose media has now played long enough. Says whether any did, and how long
    /// until the next one may.
    fn settle_players(&mut self, now: Instant) -> (bool, Option<Duration>) {
        let mut changed = false;
        let mut next: Option<Duration> = None;
        for tab in &mut self.tabs {
            match tab.settle_player(now) {
                Some(Duration::ZERO) => changed = true,
                Some(left) => next = Some(next.map_or(left, |next| next.min(left))),
                None => {}
            }
        }
        (changed, next)
    }

    /// The revision of the open tabs: what the omnibox suggestions read about them, so their
    /// cache can tell when a change needs new suggestions.
    pub(crate) fn tabs_revision(&self) -> u64 {
        self.tabs_revision
    }

    pub(crate) fn tab_membership_revision(&self) -> u64 {
        self.tab_membership_revision
    }

    /// Notes that tabs joined or left the flat list, which is then the newer truth; the tree
    /// catches up.
    pub(super) fn sync_tab_membership(&mut self) {
        if self.folders.is_empty() {
            self.sync_roots_without_folders();
        } else {
            self.relayout();
        }
        self.bump_tab_membership_revision();
    }

    pub(super) fn bump_tab_membership_revision(&mut self) {
        self.tab_membership_revision = self.tab_membership_revision.wrapping_add(1);
        self.bump_tabs_revision();
    }

    pub(crate) fn take_extension_tabs_changed(&mut self) -> bool {
        std::mem::take(&mut self.extension_tabs_changed)
    }

    /// Notes a change to the tabs the suggestions read, invalidating any cached suggestions.
    pub(super) fn bump_tabs_revision(&mut self) {
        self.tabs_revision = self.tabs_revision.wrapping_add(1);
    }

    pub(crate) fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.get(self.tab_slot(id)?)
    }

    /// Gives `id` the name `name`; a blank name gives it back its page's title.
    pub(crate) fn rename_tab(&mut self, id: TabId, name: &str) {
        if self
            .tab_mut(id)
            .is_some_and(|tab| tab.set_custom_title(Some(name)))
        {
            self.bump_tabs_revision();
            self.mark_session_changed();
        }
    }

    #[cfg(test)]
    pub(crate) fn restore_favicon(&mut self, id: TabId, width: u32, height: u32, rgba: Vec<u8>) {
        let Some(tab) = self.tab_mut(id) else { return };
        tab.update(crate::engine::TabUpdate::Favicon(Some(
            elaris::engine_api::Favicon {
                width,
                height,
                rgba,
            },
        )));
        self.mark_session_changed();
    }

    /// The tab `offset` places from `id` in the list, wrapping around its ends.
    pub(crate) fn tab_beside(&self, id: TabId, offset: isize) -> Option<TabId> {
        let shown = self.shown_tabs();
        let index = self.tab_slot(id).filter(|&slot| slot < shown.len())?;
        let step = offset.rem_euclid(shown.len() as isize) as usize;
        Some(shown[(index + step) % shown.len()].id())
    }

    /// Moves an open tab to its zero-based position without touching its page or active state.
    #[cfg(test)]
    pub(crate) fn move_tab(&mut self, id: TabId, target_index: usize) -> Result<(), Error> {
        let Some(source_index) = self.tab_slot(id) else {
            return Err(Error::NoSuchTab(id));
        };
        let section = self.tabs[source_index].section();
        let section_index = self.tabs[..source_index]
            .iter()
            .filter(|tab| tab.section() == section)
            .count();
        let section_len = self
            .tabs
            .iter()
            .filter(|tab| tab.section() == section)
            .count();
        if target_index >= section_len {
            return Err(Error::InvalidTabIndex(target_index));
        }
        if target_index == section_index {
            return Ok(());
        }
        self.move_tab_to(id, section, target_index)
    }

    /// Moves a live tab into `section` at its zero-based position without changing its page or
    /// active state. The single tab vector stays grouped in keyboard order: favourites, pinned,
    /// then regular tabs. A tab keeps its folder within its section, at the nearest position
    /// inside it, and leaves it for another section.
    pub(crate) fn move_tab_to(
        &mut self,
        id: TabId,
        section: TabSection,
        target_index: usize,
    ) -> Result<(), Error> {
        let Some(tab) = self.tab(id) else {
            return Err(Error::NoSuchTab(id));
        };
        let folder = tab.folder().filter(|_| tab.section() == section);
        if tab.section() == section && self.index_in_section(id) == Some(target_index) {
            return Ok(());
        }
        self.place_tab(id, section, target_index, folder)
    }

    pub(crate) fn section_tabs(&self, section: TabSection) -> impl Iterator<Item = &Tab> {
        let shown = self.shown_tabs();
        shown[section.range(shown, Tab::section)].iter()
    }

    pub(super) fn settings_for_route(&self, route: &InternalRoute) -> Option<TabId> {
        if route.page() == Some(InternalPage::Settings) {
            self.internal_tab(InternalPage::Settings)
        } else {
            None
        }
    }

    pub(crate) fn internal_tab(&self, page: InternalPage) -> Option<TabId> {
        self.shown_tabs()
            .iter()
            .find(|tab| tab.internal.as_ref().and_then(InternalRoute::page) == Some(page))
            .map(Tab::id)
    }

    /// [`Self::internal_tab`], of the tabs that browse with `profile` outside its containers.
    pub(crate) fn internal_tab_of(&self, page: InternalPage, profile: ProfileId) -> Option<TabId> {
        self.shown_tabs()
            .iter()
            .filter(|tab| tab.profile() == profile && tab.container().is_none())
            .find(|tab| tab.internal.as_ref().and_then(InternalRoute::page) == Some(page))
            .map(Tab::id)
    }

    pub(crate) fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        let slot = self.tab_slot(id)?;
        self.tabs.get_mut(slot)
    }

    /// The tab, or the peek page, with this id: whichever shows a page.
    pub(crate) fn page_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        if self
            .extension_sidebar
            .as_ref()
            .is_some_and(|p| p.page.id() == id)
        {
            return self.extension_sidebar.as_mut().map(|p| p.page.as_mut());
        }
        if self.peek.as_ref().is_some_and(|peek| peek.page.id() == id) {
            return self.peek.as_mut().map(|peek| peek.page.as_mut());
        }
        self.tab_mut(id)
    }
}
