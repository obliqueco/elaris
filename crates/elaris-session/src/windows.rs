// SPDX-License-Identifier: GPL-3.0-only

//! Ordered launch snapshots for ordinary windows. The app owns locking and durable writes.

use crate::session::{Session, encode_with_skipped};
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

#[derive(Clone, Default)]
pub struct WindowSessions {
    pub catalog: Arc<crate::SpaceCatalog>,
    // A staged handoff shares every unaffected window until storage accepts the change.
    windows: BTreeMap<u64, Arc<Session>>,
    /// Saved apart from `windows`, so later launches keep these closed too.
    skipped: Vec<Arc<Session>>,
    last_closed: Option<u64>,
    /// Windows a launch found in place of a lost session file, while it still offers to reopen
    /// them. They are not saved.
    pub offered: Weak<Vec<Session>>,
}

/// Windows to save as one session file, in order, under ids of their own.
impl FromIterator<Session> for WindowSessions {
    fn from_iter<I: IntoIterator<Item = Session>>(windows: I) -> Self {
        Self {
            windows: (0..).zip(windows.into_iter().map(Arc::new)).collect(),
            ..Self::default()
        }
    }
}

impl WindowSessions {
    /// The session file holding these windows, with the skipped ones kept closed.
    pub fn encode(&self) -> std::io::Result<Vec<u8>> {
        encode_with_skipped(
            &self.open().collect::<Vec<_>>(),
            &self.skipped().collect::<Vec<_>>(),
            Arc::clone(&self.catalog),
        )
    }

    pub fn guard_skipped(&mut self, sessions: impl IntoIterator<Item = Session>) {
        self.skipped.extend(sessions.into_iter().map(Arc::new));
    }

    /// Changes to skipped windows must be saved immediately, even when the open tabs are unchanged.
    pub fn differs_only_in_labels_or_selection(&self, other: &Self) -> bool {
        self.catalog == other.catalog
            && self.last_closed == other.last_closed
            && self.skipped == other.skipped
            && self.windows.len() == other.windows.len()
            && std::iter::zip(&self.windows, &other.windows).all(|((id, a), (other_id, b))| {
                id == other_id && (Arc::ptr_eq(a, b) || a.differs_only_in_labels_or_selection(b))
            })
    }

    /// The windows open this run, by their last save.
    pub fn open(&self) -> impl Iterator<Item = &Session> {
        self.windows.values().map(Arc::as_ref)
    }

    /// Saved windows this launch did not reopen, kept so their tabs still count.
    pub fn skipped(&self) -> impl Iterator<Item = &Session> {
        self.skipped.iter().map(Arc::as_ref)
    }

    /// Takes one skipped window that equals `session` out. Whether there was one.
    pub fn take_skipped(&mut self, session: &Session) -> bool {
        let found = self.skipped.iter().position(|saved| **saved == *session);
        found.map(|index| self.skipped.remove(index)).is_some()
    }

    pub fn snapshot(&self) -> Vec<Session> {
        self.windows
            .values()
            .map(|window| (**window).clone())
            .collect()
    }

    pub fn get(&self, id: u64) -> Option<&Session> {
        self.windows.get(&id).map(Arc::as_ref)
    }

    pub fn take_closed(&mut self) -> Option<Session> {
        let id = self.last_closed.take()?;
        self.windows.remove(&id).map(Arc::unwrap_or_clone)
    }

    pub fn take_closed_with_pins(&mut self) -> Option<Session> {
        if !self.get(self.last_closed?)?.has_pins() {
            return None;
        }
        self.take_closed()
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

    /// Drops `profile`'s tabs from every window. Its spaces fall back to the default profile.
    pub fn forget_profile(&mut self, profile: u64) {
        Arc::make_mut(&mut self.catalog).forget_profile(profile);
        for window in self.windows.values_mut().chain(&mut self.skipped) {
            if window.uses_profile(profile) {
                let window = Arc::make_mut(window);
                window.forget_profile(profile);
                window.replace_space_profile(profile);
            }
        }
    }

    /// Takes `profile`'s browsing out of every window, keeping favourites and pinned tabs on
    /// their pinned pages.
    pub fn clear_history(&mut self, profile: u64) {
        for window in self.windows.values_mut().chain(&mut self.skipped) {
            if window.uses_profile(profile) {
                Arc::make_mut(window).clear_history(|_, owner| owner == profile);
            }
        }
    }

    /// Stage both sides together. Publish this value only after a successful write. A
    /// side is None when its window is never saved.
    pub fn transferred(
        &self,
        source: u64,
        from: Option<&Session>,
        destination: u64,
        to: Option<&Session>,
    ) -> Self {
        let mut staged = self.clone();
        staged.replace([
            (source, from.filter(|from| !from.is_empty()).cloned()),
            (destination, to.cloned()),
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
        let staged = windows.transferred(2, Some(&blank), 3, Some(&page));
        assert_eq!(windows.get(1), Some(&page));
        assert_eq!(staged.get(1), None);
        assert_eq!(staged.get(2), None);
        assert_eq!(staged.get(3), Some(&page));
        assert_eq!(
            windows
                .transferred(2, Some(&blank), 3, Some(&blank))
                .snapshot(),
            std::slice::from_ref(&page)
        );
        let to_unsaved = windows.transferred(2, Some(&page), 3, None);
        assert_eq!(to_unsaved.get(2), Some(&page));
        assert_eq!(to_unsaved.get(3), None);
        let from_unsaved = windows.transferred(2, None, 3, Some(&page));
        assert_eq!(from_unsaved.get(2), None);
        assert_eq!(from_unsaved.get(3), Some(&page));
    }
}
