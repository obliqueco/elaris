// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::context::ContextKey;

use super::Runtime;
use crate::engine::{SessionScope, SuggestionRequest, wake_all_windows};

impl Runtime {
    /// Ends the window's earlier request and starts this one in its profile's session. `None` is
    /// the engine's own session.
    pub(super) fn request_suggestions(
        &mut self,
        session: Option<SessionScope>,
        request: SuggestionRequest,
    ) {
        let SuggestionRequest { id, url, reply } = request;
        let ladybird = &mut self.ladybird;
        self.suggestions.retain(|earlier, (_, waiting)| {
            let replaced = *waiting == reply;
            if replaced {
                ladybird.cancel_search_suggestions(*earlier);
            }
            !replaced
        });
        let Some(url) = url else {
            return;
        };
        let (key, started) = match session {
            Some(scope) => (scope.key, self.bind(scope.key, Some(scope.lease)).map(drop)),
            None => (ContextKey::DEFAULT, Ok(())),
        };
        let started = started.and_then(|()| self.ladybird.fetch_search_suggestions(key, &url, id));
        self.suggestions.insert(id, (key, reply));
        if let Err(error) = started {
            // Without the address, which holds what was typed.
            elaris_core::log::warn!("engine", "cannot ask for search suggestions: {error}");
            self.suggestions_arrived(id, String::new());
        }
    }

    /// Hands an answer to the window that asked for it, unless it has asked again since.
    pub(super) fn suggestions_arrived(&mut self, id: u64, body: String) {
        if let Some((_, reply)) = self.suggestions.remove(&id) {
            reply.put(id, body);
            wake_all_windows();
        }
    }
}
