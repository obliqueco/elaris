// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{SuggestionReply, SuggestionRequest};

/// A window whose profile has no page open still gets its suggestions: the session opens for the
/// request, stays while the user types and closes again.
pub(super) fn session_suggestions(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    let profile = registry.create("Suggestions").unwrap();
    let owner = Owner {
        profile,
        container: ContainerId::DEFAULT,
        private: false,
    };
    let lease = Arc::new(registry.acquire(profile).unwrap());
    let window = engine.owned_by(owner).leased_by(Some(lease));
    let ordinary = engine.owned_by(Owner::DEFAULT);
    let server = CacheServer::start();
    let key = window.session_scope().unwrap().key;
    let mut replies = Vec::new();
    assert!(!is_open(runtime, key));

    for (id, handle, page) in [(1, &window, "own"), (2, &ordinary, "default")] {
        let reply = SuggestionReply::default();
        handle.send(Command::SearchSuggestions(SuggestionRequest {
            id,
            url: Some(server.url(page)),
            more: true,
            reply: reply.clone(),
        }));
        assert!(deliver(runtime, fake).is_empty());
        let mut answer = None;
        pump_until(runtime, "the suggestions to arrive", || {
            answer = reply.take(id);
            answer.is_some()
        });
        assert_eq!(answer.unwrap(), format!("<title>/{page}</title>cached"));
        assert_eq!(server.hits(page), 1);
        replies.push(reply);
    }
    for more in [true, false] {
        assert!(is_open(runtime, key), "the next request needs it");
        window.send(Command::SearchSuggestions(SuggestionRequest {
            id: 0,
            url: None,
            more,
            reply: replies[0].clone(),
        }));
        assert!(deliver(runtime, fake).is_empty());
        runtime.handle_events();
    }
    let settled = Instant::now() + Duration::from_secs(5);
    while is_open(runtime, key) && Instant::now() < settled {
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
    }
    assert!(!is_open(runtime, key), "nothing holds the session open");
}
