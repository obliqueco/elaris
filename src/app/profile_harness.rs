// SPDX-License-Identifier: GPL-3.0-only

//! Starts a window of a given profile the way production does, for tests that restart the
//! application against real native sessions. Nothing here is built outside tests.

use super::AppState;
use crate::engine::Engine;
use crate::tab::TabId;

impl AppState {
    pub(crate) fn for_profile(profile: elaris_core::context::ProfileId) -> Self {
        Self::build_inner(None, false, profile)
    }

    /// The engine handle this window sends through: its owner and its profile's lease.
    pub(crate) fn engine_handle(&self, engine: &Engine) -> Engine {
        let lease = self._profile.as_ref().map(|profile| profile.lease());
        engine.owned_by(self.engine_owner()).leased_by(lease)
    }

    /// Waits for the application session file to include this window.
    pub(crate) fn save_session_now(&mut self) -> Result<(), String> {
        self.persist_session();
        let storage = self.session_storage().ok_or("no storage")?;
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
