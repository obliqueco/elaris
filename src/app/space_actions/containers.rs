// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use elaris_session::SpaceCatalog;
use elaris_ui::{AppHandle, Tx};

use super::{AppState, CloseAction, Space, SpaceTarget};
use crate::profiles::ProfileShared;
use crate::tab::{Site, TabId};

const CHANGED: &str = "Couldn’t finish moving Spaces. They changed or a window opened. Try again.";
const BUSY: &str =
    "Couldn’t finish moving Spaces. A window was busy or a tab stayed open. Try again.";

/// Each window moves its own tabs as soon as their pages agree. The shared list keeps its
/// containers until every window has finished, so an unfinished move can be repeated.
pub(super) struct PendingMove {
    shared: Arc<ProfileShared>,
    // A page's unload prompt can switch the window to a different profile.
    initiator: Arc<ProfileShared>,
    catalog: Arc<SpaceCatalog>,
    replies: mpsc::Receiver<u64>,
    moved: HashSet<u64>,
    // Not their handles: those would keep a closed window's unanswered request alive.
    others: HashSet<u64>,
}

impl Drop for PendingMove {
    /// Also runs when the window that asked closes before the others finish.
    fn drop(&mut self) {
        self.shared.moving_spaces.store(false, Ordering::Release);
        for (id, handle) in crate::app::registry::app_handles() {
            if self.others.contains(&id) {
                handle.update(|state, _| state.reload_shared_spaces());
            }
        }
    }
}

struct SpaceMove {
    space: Space,
    site: Site,
    tabs: Vec<TabId>,
}

impl AppState {
    pub(crate) fn container_space_count(&self) -> usize {
        if self.settings.containers_enabled || !self.has_spaces() {
            return 0;
        }
        self.browser.catalog.container_spaces().count()
    }

    pub(crate) fn moving_spaces(&self) -> bool {
        self.session_shared().moving_spaces.load(Ordering::Acquire)
    }

    pub(crate) fn ask_move_spaces(&mut self) {
        if self.container_space_count() > 0 && !self.moving_spaces() {
            self.spaces_ui.move_confirm = Some(self.browser.catalog.clone());
        }
    }

    fn other_windows(&self) -> HashMap<u64, AppHandle<Self>> {
        let mut handles = crate::app::registry::app_handles();
        handles.retain(|&id, _| {
            id != self.window_id
                && !crate::app::is_private_window(id)
                && !crate::app::is_mini_window(id)
        });
        handles
    }

    pub(crate) fn move_spaces_back(&mut self, tx: &mut Tx) {
        let Some(catalog) = self.spaces_ui.move_confirm.take() else {
            return;
        };
        if self.container_space_count() == 0 {
            return;
        }
        for space in catalog.container_spaces() {
            if self.represent_profile(space.profile).is_none() {
                self.toasts.show(
                    tx,
                    format!(
                        "Couldn’t move “{}”. Its profile is unavailable.",
                        space.name
                    ),
                );
                return;
            }
        }
        let shared = self.session_shared();
        if shared.moving_spaces.swap(true, Ordering::AcqRel) {
            return;
        }
        let others = self.other_windows();
        let (send, replies) = mpsc::channel();
        for handle in others.values() {
            let send = send.clone();
            let catalog = catalog.clone();
            handle.update(move |state, _| state.begin_container_move(catalog, send));
        }
        self.spaces_ui.moving = Some(PendingMove {
            shared,
            initiator: Arc::clone(&self.shared),
            catalog: catalog.clone(),
            replies,
            moved: HashSet::new(),
            others: others.into_keys().collect(),
        });
        self.begin_container_move(catalog, send);
        self.poll_container_move(tx);
    }

    // Window-local Space ids repeat. Use the catalog key to find each window's own tabs.
    fn container_moves(&self, catalog: &SpaceCatalog) -> Option<Vec<SpaceMove>> {
        if self.session_persistence_blocked()
            || self.spaces_ui.editor.is_some()
            || !self.closing_tabs.is_empty()
        {
            return None;
        }
        let mut moves = Vec::new();
        for entry in catalog.container_spaces() {
            let Some(space) = self
                .browser
                .spaces()
                .all()
                .iter()
                .find(|s| s.catalog_id == entry.catalog_id)
            else {
                continue;
            };
            if space.profile != entry.profile
                || (space.default_container.is_some()
                    && space.default_container != entry.default_container)
                || self.space_edit_refusal(space.id).is_some()
            {
                return None;
            }
            let profile = self.browser.profile_by_raw(entry.profile)?;
            let site = Site::from(profile);
            let tabs = self
                .browser
                .space_tab_targets(space.id, &SpaceTarget::Existing(site.clone()))
                .map(|(_, tab)| tab)
                .collect();
            moves.push(SpaceMove {
                space: space.clone(),
                site,
                tabs,
            });
        }
        Some(moves)
    }

    // A cancelled unload or a closing window drops its sender without replying.
    fn begin_container_move(&mut self, catalog: Arc<SpaceCatalog>, send: mpsc::Sender<u64>) {
        self.publish_spaces();
        self.sync_space_catalog();
        if self.browser.catalog.entries() == catalog.entries()
            && let Some(moves) = self.container_moves(&catalog)
        {
            let tabs = moves.into_iter().flat_map(|space| space.tabs).collect();
            self.begin_close(tabs, CloseAction::MoveSpaces(catalog, send));
        }
    }

    pub(in crate::app) fn finish_container_move(
        &mut self,
        catalog: &SpaceCatalog,
        approved: &[TabId],
        send: &mpsc::Sender<u64>,
    ) {
        if self.move_container_tabs(catalog, approved) && send.send(self.window_id).is_err() {
            self.reload_shared_spaces();
        }
    }

    fn move_container_tabs(&mut self, catalog: &SpaceCatalog, approved: &[TabId]) -> bool {
        self.publish_spaces();
        self.sync_space_catalog();
        if self.browser.catalog.entries() != catalog.entries() {
            return false;
        }
        let Some(moves) = self
            .container_moves(catalog)
            .filter(|moves| moves.iter().flat_map(|space| &space.tabs).eq(approved))
        else {
            return false;
        };
        for SpaceMove { space, site, tabs } in moves {
            if !tabs.is_empty() {
                let Some(copies) = self.browser.reopen_space_tabs(space.id, site, &tabs) else {
                    return false;
                };
                self.rebind_reloaded_tabs(&copies);
                if self.browser.active_space() == space.id {
                    crate::ui::dismiss_tab_preview(self);
                    self.refresh_active_page();
                }
            }
            // New tabs here must not use the container while other windows are still moving.
            // Change the published copy too, or the next save would share this early.
            self.browser.set_space_container(space.id, None);
            if let Some((published, _)) = &mut self.spaces_ui.published {
                published.set_default_container(space.id, None);
            }
        }
        true
    }

    fn reload_shared_spaces(&mut self) {
        self.publish_spaces();
        self.browser.catalog = Arc::clone(&self.session_shared().sessions().catalog);
        self.load_catalog_spaces(self.browser.active_profile(), false);
    }

    pub(in crate::app) fn poll_container_move(&mut self, tx: &mut Tx) -> bool {
        let Some(pending) = &mut self.spaces_ui.moving else {
            return false;
        };
        loop {
            match pending.replies.try_recv() {
                Ok(window) => {
                    pending.moved.insert(window);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    tx.wake_after(Duration::from_millis(50));
                    return false;
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        let pending = self.spaces_ui.moving.take().unwrap();
        self.publish_spaces();
        let windows = self.other_windows();
        if pending.moved.len() != pending.others.len() + 1 {
            self.toasts.show(tx, BUSY);
        } else if pending.initiator.read_settings(|s| s.containers_enabled) != Some(false)
            || pending.shared.sessions().catalog.entries() != pending.catalog.entries()
            || windows.keys().any(|id| !pending.moved.contains(id))
        {
            self.toasts.show(tx, CHANGED);
        } else {
            // Include saved Spaces outside this window's limit.
            Arc::make_mut(&mut pending.shared.sessions().catalog).reset_containers();
        }
        self.reload_shared_spaces();
        self.persist_session();
        true
    }
}
