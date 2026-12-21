// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, tabs::CloseAction};
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::history::{ArchivedTab, is_history_url};
use elaris_core::settings::SettingsChange;
use elaris_ui::Tx;
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ArchiveState {
    next: Option<Instant>,
    pending: Option<Pending>,
}

struct Pending {
    tabs: Vec<(TabId, String)>,
    saved: mpsc::Receiver<bool>,
}

impl AppState {
    pub(crate) fn set_archive_hours(&mut self, hours: u16) {
        self.settings.archive_hours = hours;
        self.archive.next = None;
        self.save_setting(SettingsChange::ArchiveHours(hours));
    }

    fn archive_entry(&self, tab: &Tab) -> Option<ArchivedTab> {
        if !self.has_spaces() || tab.section() != TabSection::Regular || !is_history_url(&tab.url) {
            return None;
        }
        Some(ArchivedTab {
            url: tab.url.clone(),
            title: tab.display_title().to_owned(),
            space: self.browser.spaces().get(tab.space())?.name.clone(),
        })
    }

    fn idle_for_archive(&self, tab: &Tab, now: Instant) -> bool {
        let hours = self.settings.archive_hours;
        hours > 0
            && self.has_spaces()
            && tab.section() == TabSection::Regular
            && now.saturating_duration_since(tab.last_seen)
                >= Duration::from_secs(u64::from(hours) * 3600)
            && tab.folder().is_none()
            && !tab.is_internal()
            && is_history_url(&tab.url)
            && self.browser.selection.active() != Some(tab.id())
            && !self.browser.splits().any(|split| split.contains(tab.id()))
            && !self.tab_selected(tab.id())
            && !tab.busy()
            && self.awake_reasons(tab).is_empty()
            && !tab.engine.sleep_requested
    }

    pub(super) fn save_archived_tabs(&mut self, ids: &[TabId], automatic: bool) {
        let Some(storage) = &self.storage else { return };
        let now = Instant::now();
        let (targets, entries): (Vec<_>, Vec<_>) = ids
            .iter()
            .filter_map(|id| self.browser.tab(*id))
            .filter(|tab| !automatic || self.idle_for_archive(tab, now))
            .filter_map(|tab| Some(((tab.id(), tab.url.clone()), self.archive_entry(tab)?)))
            .unzip();
        if entries.is_empty() {
            return;
        }
        let (sender, saved) = mpsc::channel();
        if storage
            .history()
            .archive(entries, automatic.then_some(sender))
            .is_ok()
            && automatic
        {
            self.archive.pending = Some(Pending {
                tabs: targets,
                saved,
            });
        }
    }

    pub(super) fn poll_archive(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        if let Some(pending) = self.archive.pending.take() {
            match pending.saved.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.archive.pending = Some(pending);
                    tx.wake_after(Duration::from_millis(100));
                    return false;
                }
                Ok(true) => {
                    let ids: Vec<_> = pending
                        .tabs
                        .into_iter()
                        .filter_map(|(id, url)| {
                            let tab = self.browser.tab(id)?;
                            (tab.url == url && self.idle_for_archive(tab, now)).then_some(id)
                        })
                        .collect();
                    if !ids.is_empty() && self.closing_tabs.is_empty() {
                        let count = ids.len();
                        self.close_with_layout(ids, now);
                        self.sync_find_tab();
                        let message = if count == 1 {
                            "Archived 1 inactive tab".to_owned()
                        } else {
                            format!("Archived {count} inactive tabs")
                        };
                        self.toasts.show(
                            tx,
                            crate::toast::Toast::new(message).action(
                                "View archive",
                                |state, tx| {
                                    super::open_history(state, tx);
                                    state.history_page.archive = true;
                                    state.clear_history_search(tx);
                                },
                            ),
                        );
                        return true;
                    }
                }
                _ => {
                    self.toasts
                        .show(tx, "Couldn’t save the tab archive. Tabs left open.");
                    return true;
                }
            }
        }
        if self.settings.archive_hours == 0 || !self.has_spaces() || self.storage.is_none() {
            return false;
        }
        let next = self.archive.next.get_or_insert(now);
        if *next <= now {
            *next = now + Duration::from_secs(60);
            if self.closing_tabs.is_empty() {
                let mut candidates = self
                    .browser
                    .tabs()
                    .iter()
                    .filter(|tab| self.idle_for_archive(tab, now));
                if let Some(first) = candidates.next() {
                    let ids = std::iter::once(first)
                        .chain(candidates.filter(|tab| tab.space() == first.space()))
                        .map(Tab::id)
                        .collect();
                    self.begin_close(ids, CloseAction::Archive);
                }
            }
        }
        tx.wake_after(self.archive.next.unwrap().saturating_duration_since(now));
        false
    }
}
