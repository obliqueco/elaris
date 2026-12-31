// SPDX-License-Identifier: GPL-3.0-only

//! State and storage coordination for the native latest-visited list.

use std::collections::BTreeSet;

use elaris_core::context::ProfileId;
use elaris_core::history::{Cursor, Page};
use elaris_ui::{TextEdit, Tx};

use super::AppState;
use crate::storage::{HistoryEvent, HistoryListRevision, HistoryMutation};
use crate::tab::{Tab, TabId};
use elaris_session::internal::{InternalPage, InternalRoute};

/// The destructive action awaiting confirmation in a modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryConfirm {
    Clear,
    Delete,
}

pub(crate) struct HistoryPage {
    /// The profile whose history the page shows and changes.
    pub(super) owner: ProfileId,
    pub(crate) archive: bool,
    pub(crate) input: TextEdit,
    pub(crate) page: Option<Page>,
    pub(crate) loading: bool,
    pub(crate) load_error: Option<String>,
    pub(crate) action_error: Option<String>,
    pub(crate) confirming: Option<HistoryConfirm>,
    pub(crate) writing: bool,
    pub(crate) active: Option<TabId>,
    pub(crate) previous: Vec<Cursor>,
    /// Addresses ticked for removal on the current page.
    pub(crate) selected: BTreeSet<String>,
    list_revision: Option<HistoryListRevision>,
    request_revision: u64,
}

impl HistoryPage {
    pub(super) fn new(owner: ProfileId) -> Self {
        Self {
            owner,
            archive: false,
            input: TextEdit::default(),
            page: None,
            loading: false,
            load_error: None,
            action_error: None,
            confirming: None,
            writing: false,
            active: None,
            previous: Vec::new(),
            selected: BTreeSet::new(),
            list_revision: None,
            request_revision: 0,
        }
    }

    /// Shows the history of `owner` from now on. Nothing of another profile's stays, and results
    /// still on their way for it no longer match the revision.
    pub(super) fn bind(&mut self, owner: ProfileId) {
        if self.owner != owner {
            *self = Self {
                request_revision: self.request_revision.wrapping_add(1),
                ..Self::new(owner)
            };
        }
    }

    pub(crate) fn request(&mut self) -> u64 {
        self.request_revision = self.request_revision.wrapping_add(1);
        self.loading = true;
        self.load_error = None;
        self.request_revision
    }

    pub(crate) fn receive(&mut self, event: HistoryEvent) -> bool {
        let HistoryEvent::Page(_, revision, result) = event else {
            return false;
        };
        if revision != self.request_revision {
            return false;
        }
        self.loading = false;
        match result {
            Ok(page) => {
                // Another window may have removed a ticked address.
                self.selected
                    .retain(|url| page.entries.iter().any(|row| row.entry.url == *url));
                if self.selected.is_empty() && self.confirming == Some(HistoryConfirm::Delete) {
                    self.confirming = None;
                }
                self.page = Some(page);
            }
            Err(error) => self.load_error = Some(error),
        }
        true
    }
}

impl AppState {
    /// Removes one address from history, including when the request comes from the omnibox.
    pub(crate) fn remove_history_address(&mut self, url: String) {
        let owner = self.omnibox_profile();
        if let Some(storage) = self.history_storage(owner) {
            let sent = storage
                .history()
                .mutate(self.window_id, HistoryMutation::Remove(vec![url]))
                .is_ok();
            if owner == self.history_page.owner {
                self.history_page.writing = sent;
            }
        }
    }

    pub(super) fn active_history_tab(&self) -> Option<TabId> {
        let tab = self.browser.active_tab()?;
        (tab.internal == Some(InternalRoute::Page(InternalPage::History))).then(|| tab.id())
    }

    /// Binds the page to the profile of the history tab on screen, if there is one.
    pub(super) fn bind_history_page(&mut self) {
        if self.browser.private || self.active_history_tab().is_none() {
            return;
        }
        if let Some(owner) = self.browser.active_tab().map(Tab::profile) {
            self.history_page.bind(owner);
        }
    }

    /// Whether what the page holds belongs to the profile of `tab`.
    pub(crate) fn history_page_belongs_to(&self, tab: TabId) -> bool {
        self.browser.private
            || self
                .browser
                .tab(tab)
                .is_none_or(|tab| tab.profile() == self.history_page.owner)
    }

    /// Whether the page shows the window's own profile, the only one Clear Browsing Data clears.
    pub(crate) fn history_page_is_own(&self) -> bool {
        self.browser.private || self.history_page.owner == self.window_profile()
    }

    /// Loads the page's visits. A private window shows none of the saved ones.
    pub(crate) fn request_history_page(&mut self) {
        if self.browser.private {
            return;
        }
        self.bind_history_page();
        let revision = self.history_page.request();
        self.history_page.list_revision = self.history_list_revision();
        let history = &self.history_page;
        let result = self.history_storage(history.owner).is_some_and(|storage| {
            storage
                .history()
                .request_list(
                    self.window_id,
                    revision,
                    &history.input.text,
                    history.previous.last().cloned(),
                    history.archive,
                )
                .is_ok()
        });
        if !result {
            self.history_page.receive(HistoryEvent::Page(
                self.window_id,
                revision,
                Err("Browsing history is unavailable.".into()),
            ));
        }
    }

    /// Scrolls the history tab on screen to its top, wherever it was left.
    pub(super) fn scroll_history_to_top(&self, tx: &mut Tx) {
        let Some(tab) = self
            .active_history_tab()
            .and_then(|tab| self.browser.tab(tab))
        else {
            return;
        };
        tab.forget_page_scroll();
        tx.scroll_to_instant(crate::ui::internal::content_key(tab.id()), 0.0, 0.0);
    }

    /// Loads the page again from its newest visit, with nothing ticked.
    pub(super) fn restart_history_page(&mut self, tx: &mut Tx) {
        self.history_page.previous.clear();
        self.history_page.selected.clear();
        self.history_page.page = None;
        self.request_history_page();
        self.scroll_history_to_top(tx);
    }

    pub(crate) fn toggle_archive(&mut self, tx: &mut Tx) {
        if self.browser.private || self.history_page.writing {
            return;
        }
        self.history_page.archive = !self.history_page.archive;
        self.clear_history_search(tx);
    }

    pub(crate) fn history_search_changed(&mut self, tx: &mut Tx) {
        self.history_page.previous.clear();
        self.history_page.page = None;
        self.history_page.action_error = None;
        self.history_page.selected.clear();
        self.request_history_page();
        tx.instant();
        self.scroll_history_to_top(tx);
    }

    pub(crate) fn clear_history_search(&mut self, tx: &mut Tx) {
        self.history_page.input.replace_text(String::new());
        self.history_search_changed(tx);
        tx.focus(crate::ui::HISTORY_SEARCH, false);
    }

    pub(crate) fn move_history_page(&mut self, older: bool, tx: &mut Tx) {
        if self.history_page.loading || self.history_page.writing {
            return;
        }
        if older {
            let Some(next) = self
                .history_page
                .page
                .as_ref()
                .and_then(|page| page.next.clone())
            else {
                return;
            };
            self.history_page.previous.push(next);
        } else if self.history_page.previous.pop().is_none() {
            return;
        }
        self.history_page.page = None;
        self.history_page.selected.clear();
        self.request_history_page();
        tx.instant();
        self.scroll_history_to_top(tx);
    }

    pub(crate) fn mutate_history(&mut self, mutation: HistoryMutation) {
        if self.browser.private
            || !self
                .active_history_tab()
                .is_some_and(|tab| self.history_page_belongs_to(tab))
            || self.history_page.writing
            || (matches!(mutation, HistoryMutation::Clear)
                && self.history_page.confirming != Some(HistoryConfirm::Clear))
        {
            return;
        }
        self.history_page.confirming = None;
        self.history_page.action_error = None;
        if matches!(mutation, HistoryMutation::Clear)
            && let Err(error) = self.clear_saved_history(self.history_page.owner)
        {
            self.history_page.action_error = Some(format!("Could not clear saved tabs: {error}"));
            return;
        }
        let mutation = match mutation {
            HistoryMutation::Remove(urls) if self.history_page.archive => {
                HistoryMutation::RemoveArchived(urls)
            }
            other => other,
        };
        self.history_page.writing = self
            .history_storage(self.history_page.owner)
            .is_some_and(|storage| storage.history().mutate(self.window_id, mutation).is_ok());
        if !self.history_page.writing {
            self.history_page.action_error =
                Some("Could not save changes to browsing history.".into());
        }
    }

    pub(crate) fn toggle_history_selection(&mut self, url: &str) {
        let selected = &mut self.history_page.selected;
        if !selected.remove(url) {
            selected.insert(url.to_owned());
        }
    }

    /// Removes every ticked address.
    pub(crate) fn delete_selected_history(&mut self) {
        if !self.history_page.selected.is_empty() {
            let urls = self.history_page.selected.iter().cloned().collect();
            self.mutate_history(HistoryMutation::Remove(urls));
        }
    }

    /// Opens a page behind the active one, in the profile whose history lists it.
    fn open_from_history(&mut self, url: &str, owner: ProfileId) -> Result<TabId, String> {
        self.open_tab_as(url, owner)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn open_history_entry(&mut self, url: &str, background: bool, tx: &mut Tx) {
        let Some(tab) = self
            .active_history_tab()
            .filter(|tab| self.history_page_belongs_to(*tab))
        else {
            return;
        };
        // A private window has one profile, whatever the page last showed.
        let owner = if self.browser.private {
            self.browser.active_profile()
        } else {
            self.history_page.owner
        };
        let mods = tx.mods();
        let result = if background || mods.cmd {
            self.open_from_history(url, owner).map(|opened| {
                if !background && mods.shift {
                    self.activate(opened);
                }
            })
        } else if self.history_page.archive {
            let destination = self
                .history_page
                .page
                .as_ref()
                .and_then(|page| page.entries.iter().find(|row| row.entry.url == url))
                .and_then(|row| row.space.as_deref())
                .and_then(|name| {
                    self.browser.spaces().all().iter().find(|space| {
                        space.name == name && self.browser.space_has_profile(space.id, owner)
                    })
                })
                .map(|space| space.id);
            if let Some(id) = destination {
                self.switch_space(id, tx);
            }
            self.open_tab_in_front_as(url, owner)
                .map(|_| ())
                .map_err(|error| error.to_string())
        } else {
            self.browser
                .navigate(tab, url)
                .map_err(|error| error.to_string())
        };
        if let Err(error) = result {
            self.history_page.action_error = Some(error);
        } else if self.active_history_tab().is_none() {
            tx.focus(crate::ui::viewport::focus_key(&self.browser), false);
        }
    }

    fn history_list_revision(&self) -> Option<HistoryListRevision> {
        self.history_storage(self.history_page.owner)
            .map(|storage| storage.history().list_revision())
    }

    pub(super) fn poll_history_page(&mut self, tx: &mut Tx) -> bool {
        self.bind_history_page();
        let active = self.active_history_tab();
        let switched = active != self.history_page.active;
        let mut changed = switched;
        if switched {
            self.history_page.active = active;
            self.history_page.confirming = None;
            self.history_page.selected.clear();
        }
        for (profile, storage) in self.history_storages() {
            changed |= self
                .browser
                .forget_cleared_downloads(profile, &mut storage.history().cleared_downloads());
        }
        let events: Vec<_> = self
            .history_storages()
            .flat_map(|(profile, storage)| {
                let events = storage.history().take_events(self.window_id);
                events.into_iter().map(move |event| (profile, event))
            })
            .collect();
        for (profile, event) in events {
            // A result for a profile the page no longer shows is announced, never shown there.
            let shown = self.browser.private || profile == self.history_page.owner;
            match event {
                HistoryEvent::Mutation(_, result) => {
                    changed = true;
                    if shown {
                        self.history_page.writing = false;
                    }
                    match result {
                        Ok(HistoryMutation::Clear | HistoryMutation::ClearSince(_)) => {
                            if shown {
                                self.restart_history_page(tx);
                            }
                            self.toasts.show(tx, "Browsing history cleared");
                        }
                        Ok(
                            ref removed @ (HistoryMutation::Remove(ref urls)
                            | HistoryMutation::RemoveArchived(ref urls)),
                        ) => {
                            if shown {
                                if let Some(page) = &mut self.history_page.page {
                                    page.entries.retain(|row| !urls.contains(&row.entry.url));
                                }
                                for url in urls {
                                    self.history_page.selected.remove(url);
                                }
                                self.request_history_page();
                                tx.animated();
                            }
                            let message = if matches!(removed, HistoryMutation::RemoveArchived(_)) {
                                "Removed from tab archive"
                            } else if urls.len() == 1 {
                                "History entry removed"
                            } else {
                                "History entries removed"
                            };
                            self.toasts.show(tx, message);
                        }
                        Err(error) => {
                            if !shown {
                                self.toasts
                                    .show(tx, "Could not save changes to browsing history.");
                            } else {
                                self.history_page.action_error = Some(error);
                            }
                        }
                    }
                }
                page if shown => changed |= self.history_page.receive(page),
                _ => {}
            }
        }
        if active.is_none() || self.browser.private {
            return changed;
        }
        let previous = self.history_page.list_revision;
        let current = self.history_list_revision();
        let removed = previous
            .zip(current)
            .is_some_and(|(old, new)| old.removals != new.removals);
        if removed {
            self.history_page.page = None;
        }
        if switched || removed || (!self.history_page.loading && previous != current) {
            self.request_history_page();
            return true;
        }
        if !self.history_page.loading
            && self.history_page.load_error.is_none()
            && let Some(page) = &self.history_page.page
        {
            use std::time::{Duration, SystemTime, UNIX_EPOCH};
            let midnight = UNIX_EPOCH + Duration::from_secs(page.next_midnight);
            match midnight.duration_since(SystemTime::now()) {
                Ok(delay) => tx.wake_after(delay),
                Err(_) => {
                    self.request_history_page();
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::history::History;

    #[test]
    fn stale_results_cannot_replace_the_active_search() {
        let db = History::open(std::path::Path::new(":memory:")).unwrap();
        db.record_visit("https://example.org/", "Example").unwrap();
        let mut state = HistoryPage::new(ProfileId::DEFAULT);
        let initial = state.request();
        assert!(state.loading);
        state.input.replace_text("missing");
        let newer = state.request();
        assert!(!state.receive(HistoryEvent::Page(
            1,
            initial,
            db.page("", None).map_err(|e| e.to_string())
        )));
        assert!(state.loading);
        assert!(state.page.is_none());
        assert!(state.receive(HistoryEvent::Page(
            1,
            newer,
            db.page("missing", None).map_err(|e| e.to_string())
        )));
        assert!(state.page.unwrap().entries.is_empty());
        assert!(!state.loading);
    }
}
