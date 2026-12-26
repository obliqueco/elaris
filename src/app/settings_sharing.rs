// SPDX-License-Identifier: GPL-3.0-only

//! Settings the user has every profile share, and the dialog that picks them.

use std::collections::BTreeSet;

use elaris_core::shared_settings::SettingsGroup;

use super::AppState;

impl AppState {
    /// A private window never decides what other profiles get.
    pub(crate) fn can_share_settings(&self) -> bool {
        !self.browser.private
    }

    pub(crate) fn shares_settings(&self, group: SettingsGroup) -> bool {
        self.shared.sharing().shares(group)
    }

    /// The groups every profile shares now. Empty while sharing is off.
    pub(crate) fn shared_groups(&self) -> BTreeSet<SettingsGroup> {
        self.shared.sharing().groups()
    }

    /// Asks which groups to share, starting from the ones shared now, or all of them while sharing
    /// is off. Nothing changes before [`Self::save_sharing`].
    pub(crate) fn edit_sharing(&mut self) {
        if !self.can_share_settings() {
            return;
        }
        let mut groups = self.shared_groups();
        if groups.is_empty() {
            groups.extend(SettingsGroup::ALL);
        }
        self.sharing_editor = Some(groups);
    }

    pub(crate) fn toggle_shared_group(&mut self, group: SettingsGroup) {
        if let Some(groups) = &mut self.sharing_editor
            && !groups.remove(&group)
        {
            groups.insert(group);
        }
    }

    pub(crate) fn select_all_shared_groups(&mut self) {
        if let Some(groups) = &mut self.sharing_editor {
            groups.extend(SettingsGroup::ALL);
        }
    }

    pub(crate) fn close_sharing_editor(&mut self) {
        self.sharing_editor = None;
    }

    pub(crate) fn save_sharing(&mut self) {
        if let Some(groups) = self.sharing_editor.take_if(|groups| !groups.is_empty()) {
            self.share_settings(groups);
        }
    }

    /// Gives every profile its own settings back.
    pub(crate) fn stop_sharing(&mut self) {
        self.share_settings(BTreeSet::new());
    }

    fn share_settings(&mut self, groups: BTreeSet<SettingsGroup>) {
        if !self.can_share_settings() {
            return;
        }
        // A change made in another window counts before this one's settings become the shared ones.
        self.sync_shared_settings();
        let performance = self.shares_settings(SettingsGroup::Performance);
        self.shared.sharing().choose(groups, &self.settings);
        if let Err(error) = self.shared.save_sharing(self.storage.as_deref()) {
            self.configuration_issue = Some(error);
        }
        self.sync_shared_settings();
        // Who decides on the app's one spare renderer changes with the performance group.
        if self.shares_settings(SettingsGroup::Performance) == performance {
            return;
        }
        let keep = if self.can_set_spare_renderer() {
            self.settings.keep_spare_renderer
        } else {
            self.app_setting(|settings| settings.keep_spare_renderer)
        };
        self.browser.set_spare_renderer(keep);
    }
}
