// SPDX-License-Identifier: GPL-3.0-only

//! Browsing history events, requests, and the handle that reads cached results.

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, MutexGuard};

use elaris_core::downloads::{Download, DownloadId};
use elaris_core::history::{Cursor, Entry, Page};

use super::history_cache::SharedHistory;
use super::queue::QueueMetrics;
use super::worker::Command;

/// Clears finished downloads. The default clears every saved record.
#[derive(Debug, Default)]
pub(crate) struct DownloadClear {
    /// The whole list when the clear was requested. Downloads added or finished later are kept.
    pub(crate) downloads: Vec<Download>,
    /// Clears downloads started at or after this time, or all of them. Records from older versions
    /// hold whole seconds, so one from this same second counts as older and is kept.
    pub(crate) since: Option<std::time::SystemTime>,
}

#[derive(Debug)]
pub(crate) enum HistoryEvent {
    Page(u64, u64, Result<Page, String>),
    Mutation(u64, Result<HistoryMutation, String>),
}

impl HistoryEvent {
    pub(super) fn window(&self) -> u64 {
        match self {
            Self::Page(window, ..) | Self::Mutation(window, _) => *window,
        }
    }
}

#[derive(Debug)]
pub(crate) enum HistoryMutation {
    /// Removes every visit to each of these addresses.
    Remove(Vec<String>),
    RemoveArchived(Vec<String>),
    Clear,
    /// Removes entries last visited at or after this many microseconds since the Unix epoch.
    ClearSince(i64),
}

pub(crate) struct HistoryHandle {
    pub(super) commands: Sender<Command>,
    pub(super) metrics: Arc<QueueMetrics>,
    pub(super) shared: Arc<SharedHistory>,
}

impl HistoryHandle {
    pub(crate) fn archive(
        &self,
        tabs: Vec<elaris_core::history::ArchivedTab>,
        done: Option<std::sync::mpsc::Sender<bool>>,
    ) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as i64;
        self.send(Command::Archive(tabs, now, done))
    }

    pub(crate) fn record_visit(&self, url: &str, title: &str) -> Result<(), String> {
        self.send(Command::RecordVisit(url.to_owned(), title.to_owned()))
    }

    /// Merges another browser's history: `(url, title, last visited in µs, visit count)`.
    pub(crate) fn import(&self, visits: Vec<(String, String, i64, i64)>) -> Result<usize, String> {
        let (done, result) = std::sync::mpsc::channel();
        self.send(Command::ImportHistory(visits, done))?;
        result
            .recv()
            .map_err(|_| "history storage worker has stopped".to_owned())?
    }

    pub(crate) fn update_title(&self, url: &str, title: &str) -> Result<(), String> {
        self.send(Command::UpdateTitle(url.to_owned(), title.to_owned()))
    }

    pub(crate) fn request_search(&self, query: &str) -> Result<(), String> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(());
        }
        self.send(Command::Search(query.to_owned()))
    }

    #[cfg(test)]
    pub(crate) fn recent(&self, limit: usize) -> Vec<Entry> {
        self.shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned")
            .recent
            .iter()
            .take(limit)
            .cloned()
            .collect()
    }

    pub(crate) fn frequent(&self, limit: usize) -> Vec<Entry> {
        self.shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned")
            .frequent
            .iter()
            .take(limit)
            .cloned()
            .collect()
    }

    /// The cached results for `query`. Until its own search returns, the results of the longest
    /// earlier query it extends, narrowed to `query`, so the list doesn't empty on each keystroke.
    /// Matching folds case the way the real search does, with `to_lowercase`.
    pub(crate) fn search(&self, query: &str, limit: usize) -> Vec<Entry> {
        let query = query.trim();
        let snapshot = self
            .shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned");
        if let Some(entries) = snapshot.searches.get(query) {
            let entries = entries.iter().take(limit).cloned().collect();
            let stale = snapshot.stale_searches.contains(query);
            drop(snapshot);
            if stale && let Err(error) = self.request_search(query) {
                elaris_core::log::warn!("storage", "cannot refresh history search: {error}");
            }
            return entries;
        }
        let needle = query.to_lowercase();
        let Some((_, entries)) = snapshot
            .searches
            .iter()
            .filter(|(earlier, _)| needle.starts_with(&earlier.to_lowercase()))
            .max_by_key(|(earlier, _)| earlier.len())
        else {
            return Vec::new();
        };
        entries
            .iter()
            .filter(|entry| {
                entry.url.to_lowercase().contains(&needle)
                    || entry.title.to_lowercase().contains(&needle)
            })
            .take(limit)
            .cloned()
            .collect()
    }

    /// Whether the worker has answered `query` itself since the last history change.
    pub(crate) fn has_search(&self, query: &str) -> bool {
        let snapshot = self
            .shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned");
        snapshot.searches.contains_key(query.trim())
            && !snapshot.stale_searches.contains(query.trim())
    }

    pub(crate) fn revision(&self) -> u64 {
        self.shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned")
            .revision
    }

    #[cfg(test)]
    pub(crate) fn request_page(
        &self,
        window: u64,
        revision: u64,
        query: &str,
        after: Option<Cursor>,
    ) -> Result<(), String> {
        self.request_list(window, revision, query, after, false)
    }

    pub(crate) fn request_list(
        &self,
        window: u64,
        revision: u64,
        query: &str,
        after: Option<Cursor>,
        archive: bool,
    ) -> Result<(), String> {
        self.shared
            .page_revisions
            .lock()
            .expect("history page revisions poisoned")
            .insert(window, revision);
        self.shared
            .active_windows
            .lock()
            .expect("history window registry poisoned")
            .insert(window);
        self.send(Command::HistoryPage(
            window,
            revision,
            query.to_owned(),
            after,
            archive,
        ))
    }

    pub(crate) fn mutate(&self, window: u64, mutation: HistoryMutation) -> Result<(), String> {
        self.shared
            .active_windows
            .lock()
            .expect("history window registry poisoned")
            .insert(window);
        self.send(Command::HistoryMutation(window, mutation))
    }

    /// Clears visits since a time in microseconds since the Unix epoch, or everything. The answer
    /// comes from the returned receiver, which disconnects when the worker is gone.
    pub(crate) fn clear(&self, since: Option<i64>) -> Receiver<Result<(), String>> {
        let (finished, answer) = mpsc::channel();
        if let Err(error) = self.send(Command::ClearHistory(since, finished)) {
            elaris_core::log::error!("storage", "{error}");
        }
        answer
    }

    pub(crate) fn forget_window(&self, window: u64) {
        self.shared
            .page_revisions
            .lock()
            .expect("history page revisions poisoned")
            .remove(&window);
        self.shared
            .active_windows
            .lock()
            .expect("history window registry poisoned")
            .remove(&window);
        self.shared
            .history_events
            .lock()
            .expect("history events lock poisoned")
            .retain(|event| event.window() != window);
    }

    /// Downloads to drop from the live list, because their saved records are gone.
    pub(crate) fn cleared_downloads(&self) -> MutexGuard<'_, HashSet<DownloadId>> {
        self.shared
            .cleared_downloads
            .lock()
            .expect("cleared downloads lock poisoned")
    }

    pub(crate) fn take_events(&self, window: u64) -> Vec<HistoryEvent> {
        let mut events = self
            .shared
            .history_events
            .lock()
            .expect("history events lock poisoned");
        let mut owned = Vec::new();
        let mut remaining = Vec::new();
        for event in events.drain(..) {
            if event.window() == window {
                owned.push(event);
            } else {
                remaining.push(event);
            }
        }
        *events = remaining;
        owned
    }

    fn send(&self, command: Command) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, command)
            .map_err(|_| "history storage worker has stopped".to_owned())
    }
}
