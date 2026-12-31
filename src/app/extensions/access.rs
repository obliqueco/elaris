// SPDX-License-Identifier: GPL-3.0-only

//! The containers that each extension works in, which the Extensions page lists and changes.

use super::{AppState, REMOVALS};
use crate::engine::Command;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::extension_access::ExtensionAccess;
use elaris_core::settings::SettingsChange;

impl AppState {
    pub(in crate::app) fn copy_profile_extensions(
        &mut self,
        profile: ProfileId,
        container: ContainerId,
    ) {
        let Some(engine) = self.browser.engine() else {
            return;
        };
        let enabled = engine.enabled_extensions();
        self.change_extension_access(|access| {
            let mut changed = false;
            for id in enabled {
                if access.allows(&id, profile, ContainerId::DEFAULT) {
                    changed |= access.set(&id, profile, container, true);
                }
            }
            changed
        });
    }

    pub(crate) fn extension_works_in(
        &self,
        extension: &str,
        (profile, container): (ProfileId, ContainerId),
    ) -> bool {
        self.app_setting(|settings| {
            settings
                .extension_access
                .allows(extension, profile, container)
        })
    }

    pub(crate) fn set_extension_works_in(
        &mut self,
        extension: &str,
        (profile, container): (ProfileId, ContainerId),
        on: bool,
    ) {
        let page = &self.extensions_page;
        if page.list_revision != REMOVALS.get()
            || !page
                .list
                .iter()
                .flatten()
                .any(|item| item.id == extension && !item.removal_pending)
        {
            return;
        }
        self.change_extension_access(|access| access.set(extension, profile, container, on));
    }

    /// Saves what `change` does to the containers that extensions work in, if it changes anything,
    /// and applies it to open pages.
    pub(in crate::app) fn change_extension_access(
        &mut self,
        change: impl FnOnce(&mut ExtensionAccess) -> bool,
    ) {
        self.sync_shared_settings();
        let mut access = self.app_setting(|settings| settings.extension_access.clone());
        if !change(&mut access) {
            return;
        }
        self.save_app_setting(
            SettingsChange::ExtensionAccess(access.clone()),
            |settings| settings.extension_access = access,
        );
        self.sync_extension_access();
    }

    /// Follows the containers that extensions work in, which any window can change.
    pub(in crate::app) fn sync_extension_access(&mut self) -> bool {
        if self.browser.private {
            return false;
        }
        let Some(access) = self.app_setting(|settings| {
            (settings.extension_access != self.browser.extension_access)
                .then(|| settings.extension_access.clone())
        }) else {
            return false;
        };
        self.browser.extension_access = access.clone();
        if let Some(engine) = self.browser.engine() {
            engine
                .application()
                .send(Command::SetExtensionAccess(access));
        }
        true
    }
}
