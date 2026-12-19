// SPDX-License-Identifier: GPL-3.0-only

//! Starts a window of a given profile the way production does, for tests that restart the
//! application against real native sessions. Nothing here is built outside tests.

use std::sync::Arc;

use super::AppState;
use crate::engine::Engine;
use crate::profiles::ProfileServices;
use crate::tab::TabId;

impl AppState {
    /// A window of `services`' profile, started as production starts one: the profile's own
    /// storage, its saved session taken and the first window restored from it.
    pub(crate) fn for_profile(services: &Arc<ProfileServices>) -> Self {
        let mut state = Self::new_in(services.shared(), None);
        state.storage = Some(Arc::clone(services.storage()));
        state._profile = Some(Arc::clone(services));
        let initial = services
            .storage()
            .take_sessions()
            .unwrap_or_default()
            .into_iter()
            .next();
        state.last_saved_session.clone_from(&initial);
        state.open_start_page(None, initial.as_ref());
        state
    }

    /// The engine handle this window sends through: its owner and its profile's lease.
    pub(crate) fn engine_handle(&self, engine: &Engine) -> Engine {
        let lease = self._profile.as_ref().map(|profile| profile.lease());
        engine.owned_by(self.engine_owner()).leased_by(lease)
    }

    /// Saves the window's session and waits for the profile's storage to write it.
    pub(crate) fn save_session_now(&mut self) -> Result<(), String> {
        self.persist_session();
        let storage = self.storage.as_ref().ok_or("no storage")?;
        storage.flush_on_close()
    }

    /// Shows each page tab in turn, so every restored tab that was left to load on first use has
    /// opened its view in the engine.
    pub(crate) fn wake_tabs(&mut self) {
        self.browser.set_viewport([800.0, 600.0]);
        for (tab, _) in self.page_tabs() {
            self.browser.activate_tab(tab);
            self.browser.poll();
        }
    }

    /// The window's page tabs, the ones that open views.
    pub(crate) fn page_tabs(&self) -> Vec<(TabId, String)> {
        self.browser
            .tabs()
            .iter()
            .filter(|tab| !tab.is_internal())
            .map(|tab| (tab.id(), tab.url.clone()))
            .collect()
    }
}
