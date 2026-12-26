// SPDX-License-Identifier: GPL-3.0-only

//! The history snapshot shared with the app, and the helpers that refresh it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use elaris_core::downloads::DownloadId;
use elaris_core::history::{Entry, History};

use super::history::HistoryEvent;

const HISTORY_CACHE_LIMIT: usize = 100;
pub(super) const HISTORY_SEARCH_CACHE_LIMIT: usize = 32;

#[derive(Default)]
pub(super) struct HistorySnapshot {
    pub(super) recent: Vec<Entry>,
    pub(super) frequent: Vec<Entry>,
    pub(super) searches: HashMap<String, Vec<Entry>>,
    pub(super) stale_searches: HashSet<String>,
    pub(super) revision: u64,
}

pub(super) type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(super) struct SharedHistory {
    pub(super) snapshot: RwLock<HistorySnapshot>,
    pub(super) notify: OnceLock<Notify>,
    pub(super) page_revisions: Mutex<HashMap<u64, u64>>,
    pub(super) active_windows: Mutex<std::collections::HashSet<u64>>,
    pub(super) history_events: Mutex<Vec<HistoryEvent>>,
    /// Downloads whose clear reached the disk. Kept while the profile is open, so neither a save
    /// queued with an older list nor launch data applied late can bring them back. One the engine
    /// resumes leaves it.
    pub(super) cleared_downloads: Mutex<HashSet<DownloadId>>,
}

pub(super) fn publish_history(shared: &SharedHistory, event: HistoryEvent) {
    shared
        .history_events
        .lock()
        .expect("history events lock poisoned")
        .push(event);
    notify(shared);
}

pub(super) fn refresh_history(history: &History, shared: &SharedHistory) {
    let recent = history.recent(HISTORY_CACHE_LIMIT).unwrap_or_else(|error| {
        elaris_core::log::warn!("storage", "cannot read recent history: {error}");
        Vec::new()
    });
    let frequent = history
        .frequent(HISTORY_CACHE_LIMIT)
        .unwrap_or_else(|error| {
            elaris_core::log::warn!("storage", "cannot read frequent history: {error}");
            Vec::new()
        });
    {
        let mut snapshot = shared
            .snapshot
            .write()
            .expect("history snapshot lock poisoned");
        snapshot.recent = recent;
        snapshot.frequent = frequent;
        snapshot.stale_searches = snapshot.searches.keys().cloned().collect();
        snapshot.revision = snapshot.revision.wrapping_add(1);
    }
    notify(shared);
}

pub(super) fn update_search_cache(
    history: Option<&History>,
    shared: &SharedHistory,
    query: String,
) {
    {
        let snapshot = shared
            .snapshot
            .read()
            .expect("history snapshot lock poisoned");
        if snapshot.searches.contains_key(&query) && !snapshot.stale_searches.contains(&query) {
            return;
        }
    }
    let matches = match history.map(|history| history.search(&query, HISTORY_CACHE_LIMIT)) {
        Some(Ok(matches)) => matches,
        // Left as it was, so the next request for this query searches again.
        Some(Err(error)) => {
            elaris_core::log::warn!("storage", "cannot search history: {error}");
            return;
        }
        None => Vec::new(),
    };
    let mut snapshot = shared
        .snapshot
        .write()
        .expect("history snapshot lock poisoned");
    // Evict at insertion, so queued searches cannot overfill the cache. Keep the longest
    // useful prefixes for suggestions while the next search is still pending.
    if snapshot.searches.len() >= HISTORY_SEARCH_CACHE_LIMIT
        && !snapshot.searches.contains_key(&query)
        && let Some(evicted) = snapshot
            .searches
            .keys()
            .min_by_key(|earlier| {
                let prefix = query
                    .get(..earlier.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(earlier));
                (prefix, earlier.len())
            })
            .cloned()
    {
        snapshot.searches.remove(&evicted);
        snapshot.stale_searches.remove(&evicted);
    }
    snapshot.stale_searches.remove(&query);
    snapshot.searches.insert(query, matches);
    snapshot.revision = snapshot.revision.wrapping_add(1);
    drop(snapshot);
    notify(shared);
}

pub(super) fn notify(shared: &SharedHistory) {
    if let Some(notify) = shared.notify.get() {
        notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::storage::{HistoryMutation, Paths, Storage, tests::TempDir};
    use elaris_core::paths::Platform;

    #[test]
    fn history_searches_refresh_on_demand_after_visits_and_titles() {
        let temp = TempDir::new();
        let paths = Paths::resolve_with(
            Platform::MacOs,
            Some(&temp.0),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        paths.create_directories().unwrap();
        let storage = Storage::open(paths).unwrap();
        let history = storage.history();
        history
            .record_visit("https://example.com/", "Before")
            .unwrap();
        history.request_search("example").unwrap();
        history.request_search("unused").unwrap();
        storage.flush_on_close().unwrap();

        history
            .update_title("https://example.com/", "After")
            .unwrap();
        storage.flush_on_close().unwrap();
        {
            let snapshot = history.shared.snapshot.read().unwrap();
            assert_eq!(snapshot.searches["example"][0].title, "Before");
            assert!(snapshot.stale_searches.contains("example"));
            assert!(snapshot.stale_searches.contains("unused"));
        }
        assert!(!history.has_search("example"));
        assert_eq!(history.search("example", 10)[0].title, "Before");
        storage.flush_on_close().unwrap();
        assert!(history.has_search("example"));
        assert_eq!(history.search("example", 10)[0].title, "After");
        assert!(!history.has_search("unused"));

        // A request behind a visit must observe that visit, even if the cache is still fresh now.
        history
            .record_visit("https://example.org/", "Another")
            .unwrap();
        history.request_search("example").unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(history.search("example", 10).len(), 2);

        history
            .mutate(
                1,
                HistoryMutation::Remove(vec!["https://example.org/".into()]),
            )
            .unwrap();
        storage.flush_on_close().unwrap();
        assert!(history.search("example", 10).is_empty());
        storage.flush_on_close().unwrap();
        assert_eq!(history.search("example", 10).len(), 1);

        history.mutate(1, HistoryMutation::Clear).unwrap();
        storage.flush_on_close().unwrap();
        assert!(history.search("example", 10).is_empty());
        assert!(history.search("examples", 10).is_empty());
    }

    #[test]
    fn interim_history_results_fold_non_ascii_case_like_the_database() {
        let temp = TempDir::new();
        let paths = Paths::resolve_with(
            Platform::MacOs,
            Some(&temp.0),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        paths.create_directories().unwrap();
        let storage = Storage::open(paths).unwrap();
        let history = storage.history();
        history
            .record_visit("https://example.com/", "École")
            .unwrap();
        history.request_search("é").unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(history.search("école", 10).len(), 1);
        history.request_search("école").unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(history.search("école", 10).len(), 1);
    }

    #[test]
    fn a_failed_history_search_is_not_cached_as_an_empty_result() {
        let temp = TempDir::new();
        let path = temp.0.join("history.sqlite");
        let history = elaris_core::history::History::open(&path).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("DROP TABLE history")
            .unwrap();
        let shared = super::SharedHistory::default();
        super::update_search_cache(Some(&history), &shared, "example".into());
        assert!(
            !shared
                .snapshot
                .read()
                .unwrap()
                .searches
                .contains_key("example")
        );
    }
}
