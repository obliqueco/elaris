// SPDX-License-Identifier: GPL-3.0-only
//! Per-tab search requests and asynchronous match counts.

/// Ladybird's current match and optional total, reported asynchronously.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindResult {
    /// Zero-based position of the current match.
    pub current_match_index: u64,
    /// Number of matches, when Ladybird reports it.
    pub total_match_count: Option<u64>,
}

/// Per-tab find state. Request IDs make late engine results harmless after edits or navigation.
#[derive(Debug, Default)]
pub struct FindState {
    pub query: String,
    pub result: Option<FindResult>,
    request_id: u64,
    pending: bool,
}

impl FindState {
    /// Starts a query only when it differs from the current or in-flight query.
    pub fn begin_query(&mut self, query: &str) -> Option<u64> {
        if self.query == query && (self.pending || self.result.is_some()) {
            return None;
        }
        self.query.clear();
        self.query.push_str(query);
        Some(self.begin_request())
    }

    /// Starts a navigation request for the current non-empty query.
    pub fn begin_navigation(&mut self) -> Option<u64> {
        if self.query.is_empty() {
            None
        } else {
            Some(self.begin_request())
        }
    }

    /// Invalidates counts and any outstanding result without forgetting the query.
    pub fn invalidate(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.pending = false;
        self.result = None;
    }

    /// Clears query and result state while leaving request IDs monotonic.
    pub fn clear_query(&mut self) {
        self.invalidate();
        self.query.clear();
    }

    pub fn apply_result(&mut self, request_id: u64, result: FindResult) -> bool {
        if request_id != self.request_id {
            return false;
        }
        self.result = Some(result);
        self.pending = false;
        true
    }

    fn begin_request(&mut self) -> u64 {
        self.request_id = self.request_id.wrapping_add(1);
        self.pending = true;
        self.result = None;
        self.request_id
    }

    pub fn pending(&self) -> bool {
        self.pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn find_state_skips_identical_queries_and_ignores_old_results() {
        let mut find = FindState::default();
        let first = find.begin_query("match").expect("first query starts");
        assert!(find.pending());
        assert_eq!(find.begin_query("match"), None);

        let second = find.begin_query("changed").expect("changed query starts");
        assert!(second > first);
        assert!(!find.apply_result(
            first,
            FindResult {
                current_match_index: 0,
                total_match_count: Some(4),
            }
        ));
        assert!(find.pending());
        assert!(find.apply_result(
            second,
            FindResult {
                current_match_index: 0,
                total_match_count: Some(1),
            }
        ));
        assert_eq!(find.result.unwrap().total_match_count, Some(1));
    }

    #[test]
    fn empty_query_and_navigation_invalidate_count_state_without_losing_tab_identity() {
        let mut find = FindState::default();
        assert_eq!(find.begin_navigation(), None);
        let request = find.begin_query("same").expect("query starts");
        find.apply_result(
            request,
            FindResult {
                current_match_index: 1,
                total_match_count: Some(2),
            },
        );
        assert_eq!(find.query, "same");
        assert!(find.begin_navigation().is_some());
        find.invalidate();
        assert_eq!(find.query, "same");
        assert_eq!(find.result, None);
        assert!(!find.pending());

        find.clear_query();
        assert!(find.query.is_empty());
        assert_eq!(find.begin_navigation(), None);
    }
}
