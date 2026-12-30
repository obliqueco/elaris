// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, tabs::CloseAction};
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::context::ProfileId;
use elaris_core::history::{ArchivedTab, is_history_url};
use elaris_core::settings::SettingsChange;
use elaris_session::internal::InternalPage;
use elaris_ui::Tx;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ArchiveState {
    next: Option<Instant>,
    pending: Vec<Pending>,
    /// Profiles whose last archive write failed. Their tabs are tried after everyone else's.
    failed: HashSet<ProfileId>,
}

/// Tabs of one profile that close once its storage says they are saved.
struct Pending {
    profile: ProfileId,
    tabs: Vec<(TabId, String)>,
    saved: mpsc::Receiver<bool>,
}

impl AppState {
    pub(crate) fn set_archive_hours(&mut self, hours: u16) {
        self.settings.archive_hours = hours;
        self.archive.next = None;
        self.save_setting(SettingsChange::ArchiveHours(hours));
    }

    /// Whether the archive can hold `tab`. It records no container, so a tab of a named one would
    /// come back signed in as someone else.
    fn archivable(&self, tab: &Tab) -> bool {
        self.has_spaces()
            && tab.section() == TabSection::Regular
            && tab.container().is_none()
            && is_history_url(&tab.url)
    }

    fn archive_entry(&self, tab: &Tab) -> Option<ArchivedTab> {
        if !self.archivable(tab) {
            return None;
        }
        Some(ArchivedTab {
            url: tab.url.clone(),
            title: tab.display_title().to_owned(),
            space: self.browser.spaces().get(tab.space())?.name.clone(),
        })
    }

    /// How long a tab of `profile` stays idle before it is archived. None when that profile never
    /// archives, or has no storage open here to save the tab in.
    fn archive_age(&self, profile: ProfileId) -> Option<Duration> {
        self.history_storage(profile)?;
        let hours = self.archive_hours_of(profile);
        (hours > 0).then(|| Duration::from_secs(u64::from(hours) * 3600))
    }

    fn idle_for_archive(&self, tab: &Tab, now: Instant) -> bool {
        self.archivable(tab)
            && tab.folder().is_none()
            && !tab.is_internal()
            && self.browser.selection.active() != Some(tab.id())
            && !self.browser.splits().any(|split| split.contains(tab.id()))
            && !self.tab_selected(tab.id())
            && !tab.busy()
            && !tab.engine.sleep_requested
            && self
                .archive_age(tab.profile())
                .is_some_and(|age| now.saturating_duration_since(tab.last_seen) >= age)
            && self.awake_reasons(tab).is_empty()
    }

    /// Saves each tab in the archive of its own profile. An `automatic` batch leaves the tabs open
    /// for [`Self::poll_archive`] to close once their profile's storage has them.
    pub(super) fn save_archived_tabs(&mut self, ids: &[TabId], automatic: bool) {
        let now = Instant::now();
        let mut batches: HashMap<ProfileId, (Vec<_>, Vec<_>)> = HashMap::new();
        for tab in ids.iter().filter_map(|id| self.browser.tab(*id)) {
            if automatic && !self.idle_for_archive(tab, now) {
                continue;
            }
            if let Some(entry) = self.archive_entry(tab) {
                let (tabs, entries) = batches.entry(tab.profile()).or_default();
                tabs.push((tab.id(), tab.url.clone()));
                entries.push(entry);
            }
        }
        for (profile, (tabs, entries)) in batches {
            let Some(storage) = self.history_storage(profile) else {
                elaris_core::log::warn!(
                    "storage",
                    "profile {} has no open storage for its tab archive",
                    profile.raw()
                );
                continue;
            };
            let (sender, saved) = mpsc::channel();
            // A write that cannot be queued drops its sender, which `poll_archive` reads as failed.
            let _ = storage
                .history()
                .archive(entries, automatic.then_some(sender));
            if automatic {
                self.archive.pending.push(Pending {
                    profile,
                    tabs,
                    saved,
                });
            }
        }
    }

    /// Closes the automatic batches that are saved. Returns whether anything changed.
    fn finish_archived(&mut self, now: Instant, tx: &mut Tx) -> bool {
        let mut closing = Vec::new();
        let mut owners = Vec::new();
        let mut failed = false;
        for pending in std::mem::take(&mut self.archive.pending) {
            match pending.saved.try_recv() {
                Err(TryRecvError::Empty) => self.archive.pending.push(pending),
                Ok(true) => {
                    self.archive.failed.remove(&pending.profile);
                    let before = closing.len();
                    closing.extend(pending.tabs.into_iter().filter_map(|(id, url)| {
                        let tab = self.browser.tab(id)?;
                        (tab.url == url && self.idle_for_archive(tab, now)).then_some(id)
                    }));
                    if closing.len() > before {
                        owners.push(pending.profile);
                    }
                }
                Ok(false) | Err(TryRecvError::Disconnected) => {
                    self.archive.failed.insert(pending.profile);
                    failed = true;
                }
            }
        }
        let close = !closing.is_empty() && self.closing_tabs.is_empty();
        if close {
            let count = closing.len();
            self.close_with_layout(closing, now, false);
            self.sync_find_tab();
            let message = if count == 1 {
                "Archived 1 inactive tab".to_owned()
            } else {
                format!("Archived {count} inactive tabs")
            };
            self.toasts.show(
                tx,
                crate::toast::Toast::new(message)
                    .action("View archive", move |state: &mut AppState, tx: &mut Tx| {
                        state.view_archive(&owners, tx)
                    }),
            );
        }
        if failed {
            self.toasts
                .show(tx, "Couldn’t save the tab archive. Tabs left open.");
        }
        close || failed
    }

    /// Opens the archive tabs of `owners` went to: the one of the space on screen when it is among
    /// them, else the first.
    pub(super) fn view_archive(&mut self, owners: &[ProfileId], tx: &mut Tx) {
        let active = self.browser.active_profile();
        let owner = owners.iter().copied().find(|owner| *owner == active);
        if let Some(owner) = owner
            .or_else(|| owners.first().copied())
            .filter(|owner| *owner != active)
        {
            self.dismiss_find();
            self.omnibox.close();
            // The profile may have closed here along with its last tab.
            let opened = self.represent_profile(owner.raw()).and_then(|owner| {
                self.open_tab_in_front_as(InternalPage::History.address(), owner)
                    .ok()
            });
            if opened.is_none() {
                self.toasts.show(tx, "This tab’s container is unavailable.");
                return;
            }
            self.bind_history_page();
        } else {
            super::open_history(self, tx);
        }
        self.history_page.archive = true;
        self.clear_history_search(tx);
    }

    pub(super) fn poll_archive(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        let changed = self.finish_archived(now, tx);
        if !self.archive.pending.is_empty() {
            tx.wake_after(Duration::from_millis(100));
            return changed;
        }
        if changed {
            return true;
        }
        if !self.has_spaces()
            || !self
                .browser
                .profiles()
                .any(|profile| self.archive_age(profile).is_some())
        {
            return false;
        }
        let next = self.archive.next.get_or_insert(now);
        if *next <= now {
            *next = now + Duration::from_secs(60);
            if self.closing_tabs.is_empty() {
                let idle: Vec<&Tab> = self
                    .browser
                    .tabs()
                    .iter()
                    .filter(|tab| self.idle_for_archive(tab, now))
                    .collect();
                let first = idle
                    .iter()
                    .min_by_key(|tab| self.archive.failed.contains(&tab.profile()));
                if let Some(first) = first {
                    let ids = idle
                        .iter()
                        .filter(|tab| tab.space() == first.space())
                        .map(|tab| tab.id())
                        .collect();
                    self.begin_close(ids, CloseAction::Archive);
                }
            }
        }
        tx.wake_after(self.archive.next.unwrap().saturating_duration_since(now));
        false
    }
}
