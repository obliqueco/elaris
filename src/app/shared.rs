// SPDX-License-Identifier: GPL-3.0-only

//! Copies a profile's shared settings and permissions into the window that belongs to it.

use super::AppState;

impl AppState {
    pub(crate) fn sync_shared_settings(&mut self) -> bool {
        {
            let Some((settings, revision)) =
                self.shared.settings_since(self.shared_settings_revision)
            else {
                return false;
            };
            self.shared_settings_revision = revision;
            if self.settings == settings {
                return false;
            }
            let previous = self.engine_download_directory();
            self.prepare_chrome(&settings);
            self.settings = settings;
            self.browser
                .set_zoom_preferences(self.settings.page_zoom, &self.settings.site_zoom);
            let current = self.engine_download_directory();
            if previous != current {
                self.browser.set_download_directory(current);
            }
            true
        }
    }

    pub(crate) fn sync_shared_permissions(&mut self) -> bool {
        {
            let Some((permissions, revision)) = self
                .shared
                .permissions_since(self.shared_permissions_revision)
            else {
                return false;
            };
            self.shared_permissions_revision = revision;
            if self.permission_store == permissions {
                return false;
            }
            self.permission_store = permissions;
            true
        }
    }
}

impl AppState {
    /// Who this window's engine views belong to. A window without profile services is the default
    /// profile's, which is the only one that exists until profiles can be opened.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn engine_owner(&self) -> crate::engine::Owner {
        crate::engine::Owner {
            profile: self
                ._profile
                .as_ref()
                .map_or(elaris_core::context::ProfileId::DEFAULT, |profile| {
                    profile.id()
                }),
            container: elaris_core::context::ContainerId::DEFAULT,
            private: self.browser.private,
        }
    }
}
