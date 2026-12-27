// SPDX-License-Identifier: GPL-3.0-only

//! One window's request for search suggestions, and where the engine leaves the answer. The answer
//! goes straight to the window that asked, so no other window or profile can receive what was typed.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// Asks for the search suggestions at an address. It replaces the request its reply still waits
/// for, so a window never has two running; without an address it only ends that one.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
pub(crate) struct SuggestionRequest {
    pub(crate) id: u64,
    pub(crate) url: Option<String>,
    /// The user is still typing, so the session stays open for the next request. Opening one
    /// starts a process, and closing it holds up the engine.
    pub(crate) more: bool,
    pub(crate) reply: SuggestionReply,
}

/// Holds the newest answer until its window reads it.
#[derive(Clone, Default)]
pub(crate) struct SuggestionReply(Arc<Mutex<Option<(u64, String)>>>);

impl SuggestionReply {
    /// Leaves the body answering request `id`, which is empty when the request failed.
    #[cfg_attr(not(any(test, feature = "ladybird-bridge")), allow(dead_code))]
    pub(crate) fn put(&self, id: u64, body: String) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, body));
    }

    /// Whether the window that asked is still there to read an answer.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn is_awaited(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    /// Takes the answer to request `id`. One to any other request is dropped.
    pub(crate) fn take(&self, id: u64) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .filter(|(answered, _)| *answered == id)
            .map(|(_, body)| body)
    }
}

/// Two replies are equal when they are the same window's.
impl PartialEq for SuggestionReply {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for SuggestionReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SuggestionReply")
    }
}
