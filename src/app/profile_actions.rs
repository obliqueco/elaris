// SPDX-License-Identifier: GPL-3.0-only

//! The list of profiles, which hold the data Spaces keep separate, and removing an unused one.
//!
//! Every operation goes through the process's profiles.

use elaris_core::context::ProfileId;
use elaris_core::profiles::ProfileInfo;
use elaris_ui::Tx;

use super::AppState;
use super::space_delete::EraseRefusal;
use crate::profiles;
use crate::toast::Toast;

impl AppState {
    pub(crate) fn profile_dialog(
        &self,
        action: impl FnOnce(&mut Self, elaris_ui::FileDialogResult, &mut Tx) + 'static,
    ) -> impl FnOnce(&mut Self, elaris_ui::FileDialogResult, &mut Tx) + 'static {
        let owner = self.window_profile();
        move |state, result, tx| {
            if state.window_profile() == owner {
                action(state, result, tx);
            }
        }
    }

    /// Every profile, the default first, as last read. Empty when profiles are not open.
    pub(crate) fn profile_list(&self) -> &[ProfileInfo] {
        &self.profile_directory
    }

    /// Reads the profiles again when any window changed them. Cheap when nothing did.
    pub(crate) fn sync_profile_directory(&mut self) -> bool {
        let revision = profiles::directory_revision();
        if revision == self.profile_directory_revision && !self.profile_directory.is_empty() {
            return self.sync_containers();
        }
        let first_read = revision != self.profile_directory_revision;
        self.profile_directory_revision = revision;
        let listed = match profiles::opened().map(|host| host.list()) {
            Some(Ok(listed)) => listed,
            Some(Err(error)) => {
                // An empty list is read again on every poll.
                if first_read {
                    elaris_core::log::warn!("storage", "could not list the profiles: {error}");
                }
                return self.sync_containers();
            }
            None => return self.sync_containers(),
        };
        let changed = listed != self.profile_directory;
        self.profile_directory = listed;
        changed | self.sync_containers()
    }

    /// The registry's record of this window's own profile.
    pub(crate) fn window_profile_info(&self) -> Option<&ProfileInfo> {
        let own = self.window_profile();
        self.profile_directory
            .iter()
            .find(|profile| profile.id == own)
    }

    /// Whether `id` has an ordinary window open now.
    #[cfg(target_os = "linux")]
    pub(crate) fn profile_has_windows(&self, id: ProfileId) -> bool {
        super::open_windows_of(id) > 0
    }

    /// The profile of the space on screen, which the window's settings, history and data follow.
    pub(crate) fn window_profile(&self) -> ProfileId {
        self.engine_owner().profile
    }

    pub(super) fn report_profile_sharing_issue(&mut self, issue: String, tx: &mut Tx) {
        let toast = Toast::new("Spaces don’t share settings yet");
        self.toasts.show(tx, toast.detail(issue.clone()));
        self.configuration_issue = Some(issue);
    }

    /// Offers to reopen the saved windows `wanted` picks that are not open, if there are any.
    pub(super) fn offer_skipped_windows(
        &mut self,
        message: &'static str,
        detail: &'static str,
        wanted: impl Fn(&elaris_session::Session) -> bool + 'static,
        tx: &mut Tx,
    ) {
        if !self.session_shared().sessions().skipped().any(&wanted) {
            return;
        }
        let offer = Toast::new(message)
            .detail(detail)
            .action("Restore", move |state, tx| {
                let windows = state.reopen_skipped_windows(wanted);
                if windows.is_empty() {
                    state.toasts.show(tx, "Could not reopen the saved windows");
                }
                for window in windows {
                    crate::queue_browser_window(window, None);
                }
            });
        self.toasts.show(tx, offer);
    }

    /// Deletes `id` once nothing holds it. A profile that a space opens new tabs in, that owns
    /// a tab or favourite, open or saved, or that has an open window, says so and stays.
    pub(super) fn remove_profile(&mut self, id: ProfileId) -> Result<(), EraseRefusal> {
        if id == ProfileId::DEFAULT {
            return Err(EraseRefusal::Protected);
        }
        self.publish_spaces();
        // A handle nothing uses would hold the profile's lease and block the deletion.
        self.retire_unused_profiles();
        let result = self.delete_unused_profile(id, || {
            profiles::opened()
                .ok_or(EraseRefusal::Unavailable)?
                .delete(id)
                .map_err(Into::into)
        });
        self.sync_profile_directory();
        result
    }
}
