// SPDX-License-Identifier: GPL-3.0-only

//! Ordered launch snapshots for ordinary windows. The app owns locking and durable writes.

use crate::session::Session;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct WindowSessions {
    // A staged handoff shares every unaffected window until storage accepts the change.
    windows: BTreeMap<u64, Arc<Session>>,
    last_closed: Option<u64>,
}

impl WindowSessions {
    pub fn snapshot(&self) -> Vec<Session> {
        self.windows
            .values()
            .map(|window| (**window).clone())
            .collect()
    }

    pub fn get(&self, id: u64) -> Option<&Session> {
        self.windows.get(&id).map(Arc::as_ref)
    }

    pub fn remove(&mut self, id: u64) {
        self.windows.remove(&id);
        self.last_closed.take_if(|closed| *closed == id);
    }

    /// Register restored windows before their first live save.
    pub fn seed(&mut self, id: u64, session: Session) {
        self.windows.insert(id, Arc::new(session));
    }

    pub fn close_final(&mut self, id: u64) {
        if self.get(id).is_some_and(Session::has_restorable_tabs) {
            if let Some(previous) = self.last_closed.replace(id).filter(|old| *old != id) {
                self.windows.remove(&previous);
            }
        } else {
            self.remove(id);
        }
    }

    pub fn store(&mut self, id: u64, session: Session) {
        self.replace([(id, Some(session))]);
    }

    /// Stage both sides together. Publish this value only after a successful write.
    pub fn transferred(&self, source: u64, from: &Session, destination: u64, to: &Session) -> Self {
        let mut staged = self.clone();
        staged.replace([
            (source, (!from.is_empty()).then(|| from.clone())),
            (destination, Some(to.clone())),
        ]);
        staged
    }

    /// A blank window must neither evict the final closed window nor reopen beside it.
    fn replace<const N: usize>(&mut self, updates: [(u64, Option<Session>); N]) {
        if let Some(closed) = self
            .last_closed
            .filter(|id| !updates.iter().any(|(key, _)| key == id))
        {
            if !updates
                .iter()
                .any(|(_, session)| session.as_ref().is_some_and(Session::has_restorable_tabs))
            {
                for (id, _) in updates {
                    self.remove(id);
                }
                return;
            }
            self.remove(closed);
        }
        for (id, session) in updates {
            if let Some(session) = session {
                self.seed(id, session);
            } else {
                self.remove(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionTab;

    #[test]
    fn discarded_handoff_keeps_last_closed_and_success_replaces_it() {
        let mut windows = WindowSessions::default();
        let blank = Session::new(vec![], 0);
        let page = Session::new(
            vec![SessionTab {
                url: "https://example.org".into(),
                title: String::new(),
                favicon: None,
                custom_title: None,
                pinned_page: None,
            }],
            0,
        );
        windows.store(1, page.clone());
        windows.close_final(1);
        windows.store(2, blank.clone());
        assert_eq!(windows.snapshot(), std::slice::from_ref(&page));
        let staged = windows.transferred(2, &blank, 3, &page);
        assert_eq!(windows.get(1), Some(&page));
        assert_eq!(staged.get(1), None);
        assert_eq!(staged.get(2), None);
        assert_eq!(staged.get(3), Some(&page));
        assert_eq!(windows.transferred(2, &blank, 3, &blank).snapshot(), [page]);
    }
}
