// SPDX-License-Identifier: GPL-3.0-only

//! Owner-thread contract. Commands describe browser intent, updates report observed
//! state. The renderer publishes directly into the target supplied with each view.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use elaris_core::context::{ContextKey, ProfileId};
use elaris_core::downloads::{DownloadId, Status, Update as DownloadUpdate};

use super::{Command, Update};

pub(super) struct Startup {
    pub profile: PathBuf,
    pub download_directory: Option<PathBuf>,
    /// For the engine's own session. Every other one goes by `cookie_sessions`.
    pub options: elaris::ladybird::StartupOptions,
    pub cookie_sessions: CookieSessions,
    pub interrupted: Interrupted,
}

/// The sessions that open with the cookies their profile saved: those a window restored tabs
/// for, and those already open once this run. Shared by every backend of a run, so a session's
/// cookies survive a restart, and one the run never opened does not bring back an earlier run's.
#[derive(Clone, Default)]
pub(super) struct CookieSessions(Arc<Mutex<HashSet<ContextKey>>>);

impl CookieSessions {
    pub fn insert(&self, key: ContextKey) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key);
    }

    pub fn contains(&self, key: ContextKey) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&key)
    }
}

/// Each transfer's identifier and last report, by its session and Ladybird's number.
type InterruptedTransfers = HashMap<(ContextKey, u64), (DownloadId, DownloadUpdate)>;

/// The transfers that ended with an engine and that the next one can resume from the records their
/// session saved, by that session and Ladybird's number. Shared by every backend of a run, so a
/// resumed transfer keeps the identifier its row already has.
#[derive(Clone, Default)]
pub(super) struct Interrupted(Arc<Mutex<InterruptedTransfers>>);

impl Interrupted {
    /// Notes the last report of a transfer that ended with its engine. Private ones are not saved.
    pub fn insert(&self, key: ContextKey, id: DownloadId, last: &DownloadUpdate) {
        if !last.private && last.can_resume {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((key, last.native_id()), (id, last.clone()));
        }
    }

    /// The identifier of the transfer that `restored` carries on, once. Ladybird reuses the number
    /// of a transfer it never saved, so anything else using the number ends the wait for it.
    pub fn take(&self, key: ContextKey, restored: &DownloadUpdate) -> Option<DownloadId> {
        let (id, last) = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(key, restored.native_id()))?;
        (restored.status == Status::Paused
            && restored.source_url == last.source_url
            && restored.destination == last.destination)
            .then_some(id)
    }

    /// Ends the wait for the transfer that had a number a new one has been given.
    pub fn forget(&self, key: ContextKey, native: u64) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(key, native));
    }

    /// Ends every wait on a session that has reported all it restored, so the address and path of
    /// a transfer it could not restore are not kept. Other sessions may still have to open.
    pub fn settle(&self, key: ContextKey) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(session, _), _| *session != key);
    }

    /// Ends every wait on a deleted profile, whose sessions will never open to settle them.
    pub fn forget_profile(&self, profile: ProfileId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(session, _), _| {
                !matches!(session, ContextKey::Persistent(owner, _) if *owner == profile)
            });
    }
}

pub(super) trait Backend: Sized {
    /// The only backend handle used across threads. Replaced on restart.
    type Waker: Send + 'static;
    fn wake(waker: &Self::Waker);

    /// The optional warning reports a rejected download directory.
    fn launch(options: &Startup) -> Result<(Self, Option<String>), String>;
    #[cfg(test)]
    fn start(
        profile: PathBuf,
        download_directory: Option<PathBuf>,
    ) -> Result<(Self, Option<String>), String> {
        Self::launch(&Startup {
            profile,
            download_directory,
            options: Default::default(),
            cookie_sessions: CookieSessions::default(),
            interrupted: Interrupted::default(),
        })
    }
    fn waker(&mut self) -> Result<Self::Waker, String>;
    fn apply(&mut self, command: Command) -> Option<Update>;
    /// Wait for work, returning immediately for already pending events.
    fn wait(&mut self) -> Result<(), String>;
    fn handle_events(&mut self) -> Vec<Update>;
    #[cfg(target_os = "macos")]
    fn public_download_progress(&self) -> elaris_core::downloads::PublicProgress;
    /// Release views before their application and session.
    fn close(self);
}
