// SPDX-License-Identifier: GPL-3.0-only

//! Serialize session mutations with enqueueing, so a delayed writer cannot publish stale state.
//! The map of windows belongs to one profile, so a profile's session file lists only its windows.

use crate::profiles::ProfileShared;
use crate::storage::Storage;
use elaris_session::Session;
use elaris_session::WindowSessions;

fn persist(shared: &ProfileShared, storage: &Storage, change: impl FnOnce(&mut WindowSessions)) {
    let mut windows = shared.sessions();
    change(&mut windows);
    if let Err(error) = storage.save_sessions_for_launch(windows.snapshot(), true) {
        elaris_core::log::error!("storage", "cannot save window sessions: {error}");
    }
}

pub(super) fn seed_window_session(shared: &ProfileShared, id: u64, session: Session) {
    shared.sessions().seed(id, session);
}

pub(super) fn store_window_session(
    shared: &ProfileShared,
    id: u64,
    session: Session,
    storage: &Storage,
) {
    persist(shared, storage, |windows| windows.store(id, session));
}

pub(super) fn remove_window_session(shared: &ProfileShared, id: u64, storage: &Storage) {
    persist(shared, storage, |windows| windows.remove(id));
}

pub(super) fn save_closed_final_session(shared: &ProfileShared, id: u64, storage: &Storage) {
    persist(shared, storage, |windows| windows.close_final(id));
}
