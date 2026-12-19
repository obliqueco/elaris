// SPDX-License-Identifier: GPL-3.0-only

//! Clearing browsing history and engine-held site data, cache and download records.

use std::collections::BTreeSet;
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use elaris::engine_api::BrowsingData;
use elaris_core::settings::{BrowsingDataKind, SettingsChange};
use elaris_ui::Tx;

use crate::engine::Engine;
use crate::storage::HistoryMutation;

static QUIT_CLEANUP: Once = Once::new();
static QUIT_CLEANUP_NOTICE: Once = Once::new();

fn clear_once(on_quit: &Once, selected: &BTreeSet<BrowsingDataKind>, clear: impl FnOnce()) {
    if !selected.is_empty() {
        on_quit.call_once(clear);
    }
}

/// How far back Clear Browsing Data reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClearRange {
    LastHour,
    LastDay,
    LastWeek,
    #[default]
    AllTime,
}

impl ClearRange {
    pub(crate) const ALL: [Self; 4] =
        [Self::LastHour, Self::LastDay, Self::LastWeek, Self::AllTime];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::LastHour => "1 hour",
            Self::LastDay => "24 hours",
            Self::LastWeek => "7 days",
            Self::AllTime => "All time",
        }
    }

    /// The earliest time to clear from, or `None` for everything.
    fn since(self, now: SystemTime) -> Option<SystemTime> {
        const HOUR: u64 = 60 * 60;
        let seconds = match self {
            Self::LastHour => HOUR,
            Self::LastDay => 24 * HOUR,
            Self::LastWeek => 7 * 24 * HOUR,
            Self::AllTime => return None,
        };
        now.checked_sub(Duration::from_secs(seconds))
    }
}

/// The open Clear Browsing Data dialog and what it will remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClearDataDialog {
    pub(crate) range: ClearRange,
    pub(crate) history: bool,
    pub(crate) engine: BrowsingData,
}

impl Default for ClearDataDialog {
    fn default() -> Self {
        Self {
            range: ClearRange::default(),
            history: true,
            engine: BrowsingData {
                cache: true,
                site_data: true,
                download_history: false,
            },
        }
    }
}

impl ClearDataDialog {
    pub(crate) fn has_selection(&self) -> bool {
        BrowsingDataKind::ALL
            .into_iter()
            .any(|kind| self.selected(kind))
    }

    pub(crate) fn selected(&self, kind: BrowsingDataKind) -> bool {
        match kind {
            BrowsingDataKind::History => self.history,
            BrowsingDataKind::SiteData => self.engine.site_data,
            BrowsingDataKind::Cache => self.engine.cache,
            BrowsingDataKind::DownloadHistory => self.engine.download_history,
        }
    }

    pub(crate) fn toggle(&mut self, kind: BrowsingDataKind) {
        let value = match kind {
            BrowsingDataKind::History => &mut self.history,
            BrowsingDataKind::SiteData => &mut self.engine.site_data,
            BrowsingDataKind::Cache => &mut self.engine.cache,
            BrowsingDataKind::DownloadHistory => &mut self.engine.download_history,
        };
        *value = !*value;
    }
}

impl super::AppState {
    pub(crate) fn toggle_clear_on_quit(&mut self, kind: BrowsingDataKind) {
        self.sync_shared_settings();
        if !self.settings.clear_on_quit.remove(&kind) {
            self.settings.clear_on_quit.insert(kind);
        }
        self.save_setting(SettingsChange::ClearOnQuit(
            self.settings.clear_on_quit.clone(),
        ));
    }

    pub(crate) fn previous_quit_cleanup_incomplete(&self) -> bool {
        self.storage
            .as_ref()
            .is_some_and(|storage| storage.previous_quit_cleanup_incomplete())
    }

    pub(super) fn report_incomplete_quit_cleanup(&mut self, tx: &mut Tx) {
        if self.previous_quit_cleanup_incomplete() {
            QUIT_CLEANUP_NOTICE.call_once(|| {
                self.toasts
                    .show(tx, "The last browsing data cleanup may not have finished.");
            });
        }
    }

    pub(super) fn clear_browsing_data_on_quit(&mut self) {
        self.sync_shared_settings();
        let selected = &self.settings.clear_on_quit;
        clear_once(&QUIT_CLEANUP, selected, || {
            let storage = self.storage.as_deref();
            if let Some(storage) = storage
                && let Err(error) = storage.mark_quit_cleanup_pending()
            {
                elaris_core::log::warn!("storage", "could not mark quit cleanup pending: {error}");
            }

            let history = selected.contains(&BrowsingDataKind::History);
            let engine_data = BrowsingData {
                cache: selected.contains(&BrowsingDataKind::Cache),
                site_data: selected.contains(&BrowsingDataKind::SiteData),
                download_history: selected.contains(&BrowsingDataKind::DownloadHistory),
            };
            let mut failures = Vec::new();
            if (engine_data.cache || engine_data.site_data || engine_data.download_history)
                && let Err(error) = Engine::clear_on_quit(engine_data)
            {
                failures.push(error);
            }
            if history || engine_data.download_history {
                let cleared = storage
                    .ok_or_else(|| "browsing data storage is unavailable".to_owned())
                    .and_then(|storage| {
                        storage.clear_on_quit(history, engine_data.download_history)
                    });
                if let Err(error) = cleared {
                    failures.push(error);
                }
            }

            if failures.is_empty() {
                if let Some(storage) = storage
                    && let Err(error) = storage.mark_quit_cleanup_complete()
                {
                    elaris_core::log::warn!(
                        "storage",
                        "could not mark quit cleanup complete: {error}"
                    );
                }
            } else {
                elaris_core::log::warn!(
                    "storage",
                    "browsing data cleanup on quit was incomplete: {}",
                    failures.join("; ")
                );
            }
        });
    }

    pub(crate) fn open_clear_data(&mut self) {
        self.clear_data = Some(ClearDataDialog::default());
        self.clear_data_status = None;
    }

    pub(crate) fn update_clear_data(&mut self, update: impl FnOnce(&mut ClearDataDialog)) {
        if let Some(dialog) = &mut self.clear_data {
            update(dialog);
        }
    }

    /// Clears what the dialog selected and closes it.
    pub(crate) fn confirm_clear_data(&mut self, tx: &mut Tx) {
        let Some(dialog) = self.clear_data.take() else {
            return;
        };
        if !dialog.has_selection() {
            return;
        }
        let since = dialog.range.since(SystemTime::now());
        if dialog.engine.download_history
            && let Some(storage) = &self.storage
        {
            storage.clear_startup_download_history(since);
        }
        let failed = if dialog.history {
            let mutation = since.map_or(HistoryMutation::Clear, |since| {
                HistoryMutation::ClearSince(unix_micros(since))
            });
            let queued = self
                .storage
                .as_ref()
                .is_some_and(|storage| storage.history().mutate(self.window_id, mutation).is_ok());
            self.clear_data_pending = queued;
            !queued
        } else {
            false
        };
        self.browser.clear_browsing_data(since, dialog.engine);
        self.clear_data_status = failed.then(|| "Could not clear browsing history.".into());
        if !dialog.history {
            self.toasts.show(tx, "Browsing data cleared");
        }
    }
}

fn unix_micros(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
        .min(i64::MAX as u128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_quit_hooks_clear_once_and_only_when_opted_in() {
        let on_quit = Once::new();
        let mut passes = 0;
        clear_once(&on_quit, &BTreeSet::new(), || passes += 1);
        assert_eq!(passes, 0);
        let selected = BTreeSet::from([BrowsingDataKind::History]);
        for _ in 0..3 {
            clear_once(&on_quit, &selected, || passes += 1);
        }
        assert_eq!(passes, 1);
    }

    #[test]
    fn ranges_reach_back_from_now_and_all_time_has_no_start() {
        let now = UNIX_EPOCH + Duration::from_secs(30 * 24 * 60 * 60);
        assert_eq!(
            ClearRange::LastHour.since(now),
            Some(now - Duration::from_secs(3600))
        );
        assert_eq!(
            ClearRange::LastWeek.since(now),
            Some(now - Duration::from_secs(7 * 24 * 3600))
        );
        assert_eq!(ClearRange::AllTime.since(now), None);
    }

    #[test]
    fn the_dialog_needs_something_selected() {
        let mut dialog = ClearDataDialog::default();
        assert!(dialog.has_selection());
        dialog.history = false;
        dialog.engine = BrowsingData::default();
        assert!(!dialog.has_selection());
    }
}
