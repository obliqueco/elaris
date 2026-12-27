// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::context::ContextKey;

use super::Runtime;
use crate::engine::{SessionScope, SuggestionReply, SuggestionRequest, wake_all_windows};

/// A window that asks for suggestions, from its first request until it says no more follow.
pub(super) struct Asking {
    session: ContextKey,
    /// The request that still runs.
    request: Option<u64>,
    reply: SuggestionReply,
}

impl Runtime {
    /// Ends the window's earlier request and starts this one in its profile's session. `None` is
    /// the engine's own session.
    pub(super) fn request_suggestions(
        &mut self,
        session: Option<SessionScope>,
        request: SuggestionRequest,
    ) {
        let SuggestionRequest {
            id,
            url,
            more,
            reply,
        } = request;
        let asking = self.suggestions.iter().position(|a| a.reply == reply);
        if let Some(asking) = asking {
            if let Some(earlier) = self.suggestions[asking].request.take() {
                self.ladybird.cancel_search_suggestions(earlier);
            }
            if url.is_some() || !more {
                self.suggestions.swap_remove(asking);
            }
        }
        let Some(url) = url else {
            return;
        };
        let (session, started) = match session {
            Some(scope) => (scope.key, self.bind(scope.key, Some(scope.lease)).map(drop)),
            None => (ContextKey::DEFAULT, Ok(())),
        };
        let started =
            started.and_then(|()| self.ladybird.fetch_search_suggestions(session, &url, id));
        self.suggestions.push(Asking {
            session,
            request: Some(id),
            reply,
        });
        if let Err(error) = started {
            // Without the address, which holds what was typed.
            elaris_core::log::warn!("engine", "cannot ask for search suggestions: {error}");
            self.suggestions_arrived(id, String::new());
        }
    }

    /// Hands an answer to the window that asked for it, unless it has asked again since.
    pub(super) fn suggestions_arrived(&mut self, id: u64, body: String) {
        let mut asking = self.suggestions.iter_mut();
        if let Some(asking) = asking.find(|asking| asking.request == Some(id)) {
            asking.request = None;
            asking.reply.put(id, body);
            wake_all_windows();
        }
    }

    /// Whether a window that is still there asks in this session.
    pub(super) fn suggests_in(&self, key: ContextKey) -> bool {
        let mut asking = self.suggestions.iter();
        asking.any(|asking| asking.session == key && asking.reply.is_awaited())
    }

    /// Drops the windows that closed, and with `closed` those that asked in that session, whose
    /// requests ended with it.
    pub(super) fn forget_suggestions(&mut self, closed: Option<ContextKey>) {
        self.suggestions.retain(|asking| {
            Some(asking.session) != closed
                && (asking.request.is_some() || asking.reply.is_awaited())
        });
    }
}
