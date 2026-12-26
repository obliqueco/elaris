// SPDX-License-Identifier: GPL-3.0-only

//! Serialize session mutations with enqueueing, so a delayed writer cannot publish stale state.
//! Every window's session lives in one map, saved in the default profile's storage, whatever
//! profiles its spaces and tabs browse with.

use crate::profiles::ProfileShared;
use crate::storage::Storage;
use elaris_session::Session;
use elaris_session::WindowSessions;
use elaris_session::internal::InternalPage;

fn persist(shared: &ProfileShared, storage: &Storage, change: impl FnOnce(&mut WindowSessions)) {
    let mut windows = shared.sessions();
    change(&mut windows);
    if let Err(error) = storage.save_sessions_for_launch(&windows) {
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

/// `session` without its favourites and pinned tabs, nor the folders that held only them.
fn without_pins(session: &Session) -> Session {
    let mut session = session.clone();
    let held = [session.favourites.clone(), session.pinned.clone()].concat();
    let launched = session.launched.take();
    session.retain_tabs(|index, _| !held.contains(&index));
    session.launched = launched;
    let mut kept = 0;
    let places: Vec<_> = session
        .folders
        .iter()
        .map(|folder| {
            (folder.pinned != Some(true)).then(|| {
                kept += 1;
                kept - 1
            })
        })
        .collect();
    session.folders.retain(|folder| folder.pinned != Some(true));
    for folder in &mut session.folders {
        folder.parent = folder
            .parent
            .and_then(|parent| places.get(parent).copied()?);
    }
    session
}

/// What stays of a saved window once another window has its pins, if that is more than an empty
/// page.
pub(super) fn beside_pins(session: &Session) -> Option<Session> {
    let rest = without_pins(session);
    let page =
        |url: &str| !matches!(url, "" | "about:blank") && url != InternalPage::NewTab.address();
    let real = !rest.folders.is_empty() || rest.tabs.iter().any(|tab| page(&tab.url));
    real.then_some(rest)
}

/// The saved windows a launch that opened a link in `opened` keeps for the next launch. A saved
/// window an earlier launch of that link opened, still as that launch left it, is replaced.
pub(super) fn kept_beside(saved: Vec<Session>, opened: &Session) -> Vec<Session> {
    let mut saved = saved;
    let opened = without_pins(opened);
    if let Some(index) = saved.iter().position(|window| {
        window.launched.is_some()
            && window.launched == opened.launched
            && window.same_but_launch_page(&opened)
    }) {
        saved.remove(index);
    }
    saved
}
