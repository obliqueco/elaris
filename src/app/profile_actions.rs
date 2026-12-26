// SPDX-License-Identifier: GPL-3.0-only

//! Creating, renaming, deleting and opening windows of profiles, from Settings.
//!
//! Every operation goes through the process's profiles.

use elaris_core::context::ProfileId;
use elaris_core::profiles::ProfileInfo;
use elaris_core::settings::ProfileSwitchMode;
use elaris_ui::Tx;
use std::time::{Duration, Instant};

use super::AppState;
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
        let containers_changed = self.sync_containers();
        let revision = profiles::directory_revision();
        if revision == self.profile_directory_revision && !self.profile_directory.is_empty() {
            return containers_changed;
        }
        self.profile_directory_revision = revision;
        let Some(listed) = profiles::opened().and_then(|host| host.list().ok()) else {
            return containers_changed;
        };
        let changed = listed != self.profile_directory;
        if changed {
            let present = |id| listed.iter().any(|profile| profile.id == id);
            self.profile_actions_menu = self.profile_actions_menu.filter(|id| present(*id));
            self.profile_delete_confirm = self.profile_delete_confirm.filter(|id| present(*id));
            if self.profile_editor && self.profile_target.is_some_and(|id| !present(id)) {
                self.close_profile_editor();
                self.profile_error = Some("This profile was removed in another window.".into());
            }
        }
        self.profile_directory = listed;
        changed || containers_changed
    }

    /// The registry's record of this window's own profile.
    pub(crate) fn window_profile_info(&self) -> Option<&ProfileInfo> {
        let own = self.window_profile();
        self.profile_directory
            .iter()
            .find(|profile| profile.id == own)
    }

    /// Whether `id` has an ordinary window open now.
    pub(crate) fn profile_has_windows(&self, id: ProfileId) -> bool {
        super::open_windows_of(id) > 0
    }

    /// Whether choosing a profile sets that of the space on screen rather than open a window.
    pub(crate) fn sets_space_profile(&self) -> bool {
        self.has_spaces() && self.settings.profile_switch_mode == ProfileSwitchMode::SameWindow
    }

    /// Gives the space on screen the profile `id`, as saving it in Edit Space does: its other
    /// pinned and regular tabs reopen in `id` once their pages agree, and no other space changes.
    /// When Settings ask for it, and from a private or mini window, a separate window opens
    /// instead.
    pub(crate) fn switch_to_profile(&mut self, id: ProfileId, tx: &mut Tx) {
        self.profile_error = None;
        if !self.sets_space_profile() {
            if id == self.window_profile() || self.profile_switch.is_some() {
                return;
            }
            match Self::new_window_for_profile(id) {
                Ok(next) => {
                    let (window, _) = crate::queue_browser_window(next, None);
                    if self.has_spaces() && self.settings.close_previous_window {
                        self.profile_switch = Some((window, Instant::now()));
                        tx.wake_after(Duration::from_millis(50));
                    }
                }
                Err(error) => self.profile_switch_failed(error, tx),
            }
        } else if let Some(space) = self.browser.spaces().get(self.browser.active_space()) {
            let mut edit = space.clone();
            edit.profile = id.raw();
            edit.search_engine = super::space_actions::offered_engine(
                edit.search_engine,
                &self.space_search_settings(id),
            );
            if let Err(error) = self.reprofile_space(edit) {
                self.profile_switch_failed(error, tx);
            }
            self.retire_unused_profiles();
        }
    }

    /// Profiles can be switched where Settings, which shows `profile_error`, is not on screen.
    fn profile_switch_failed(&mut self, error: String, tx: &mut Tx) {
        self.toasts.show(tx, error.as_str());
        self.profile_error = Some(error);
    }

    /// Opens a separate window of `id`, whose settings, history and website data are its own.
    pub(crate) fn open_profile_window(&mut self, id: ProfileId) {
        match Self::new_window_for_profile(id) {
            Ok(window) => {
                crate::queue_browser_window(window, None);
                self.profile_error = None;
            }
            Err(error) => self.profile_error = Some(error),
        }
    }

    /// Closes this window once the one a profile switch opened in its place is ready.
    pub(super) fn poll_profile_switch(&mut self, tx: &mut Tx) -> bool {
        let Some((window, started)) = self.profile_switch.take() else {
            return false;
        };
        if window.is_ready() {
            self.confirm_window_close(tx);
            self.replaced_by_window = true;
        } else if started.elapsed() < Duration::from_secs(10) {
            self.profile_switch = Some((window, started));
            tx.wake_after(Duration::from_millis(50));
            return false;
        } else {
            self.profile_error = Some("The new window did not become ready.".into());
        }
        true
    }

    /// The profile of the space on screen, which the window's settings, history and data follow.
    pub(crate) fn window_profile(&self) -> ProfileId {
        self.engine_owner().profile
    }

    pub(crate) fn edit_profile(&mut self, profile: Option<ProfileInfo>) {
        self.container_editor = None;
        self.container_delete = None;
        self.profile_picker_open = profile.is_some();
        self.profile_actions_menu = None;
        self.profile_delete_confirm = None;
        self.profile_error = None;
        self.profile_target = profile.as_ref().map(|p| p.id);
        self.profile_name = elaris_ui::TextEdit::new(profile.as_ref().map_or("", |p| &p.name));
        self.profile_color = profile.as_ref().and_then(|p| p.color.clone());
        self.profile_icon = profile.and_then(|p| p.icon);
        self.profile_editor = true;
    }

    pub(crate) fn close_profile_editor(&mut self) {
        self.container_editor = None;
        self.profile_editor = false;
        self.profile_error = None;
        self.profile_name.clear();
    }

    pub(crate) fn save_profile(&mut self) {
        if let Some(profile) = self.container_editor {
            self.save_container(profile);
            return;
        }
        let name = self.profile_name.text.trim();
        if name.is_empty() {
            self.profile_error = Some("Enter a profile name.".into());
            return;
        }
        let result = profiles::opened()
            .ok_or_else(|| "Profiles are unavailable.".to_owned())
            .and_then(|host| {
                host.save_details(
                    self.profile_target,
                    name,
                    self.profile_color.as_deref(),
                    self.profile_icon.as_deref(),
                )
                .map_err(|error| error.to_string())
            });
        if result.is_ok() {
            self.close_profile_editor();
        }
        self.profile_error = result.err();
        self.sync_profile_directory();
    }

    /// Asks to delete `id`: the settings page then says what goes and waits for confirmation.
    pub(crate) fn ask_delete_profile(&mut self, id: ProfileId) {
        self.profile_error = None;
        self.profile_actions_menu = None;
        self.profile_delete_confirm = Some(id);
    }

    pub(crate) fn cancel_delete_profile(&mut self) {
        self.profile_delete_confirm = None;
    }

    /// Deletes `id` as the user confirmed, once a storage that just closed has finished writing.
    /// Refused while another confirmed deletion still waits for that.
    pub(crate) fn confirm_delete_profile(&mut self, id: ProfileId, tx: &mut Tx) {
        self.profile_delete_confirm = None;
        if self
            .profile_deletion
            .is_some_and(|(pending, _)| pending != id)
        {
            self.profile_error =
                Some("Another profile is still being deleted. Try again in a moment.".into());
            return;
        }
        self.profile_error = None;
        // Closes the profile if only this window kept it open.
        self.retire_unused_profiles();
        self.profile_deletion = Some((id, Instant::now()));
        self.poll_profile_deletion(tx);
    }

    /// Carries out a confirmed deletion when the profile's last writes are done. When saved windows
    /// that are not open still use it, offers to reopen them, since nothing else can take it out of
    /// them. Whether the deletion was tried.
    pub(super) fn poll_profile_deletion(&mut self, tx: &mut Tx) -> bool {
        let Some((id, confirmed)) = self.profile_deletion else {
            return false;
        };
        if confirmed.elapsed() < Duration::from_secs(10)
            && profiles::opened().is_some_and(|host| host.saving(id))
        {
            tx.wake_after(Duration::from_millis(50));
            return false;
        }
        self.profile_deletion = None;
        self.delete_profile(id);
        let saved = !self.browser.private
            && self.profile_error.is_some()
            && self
                .session_shared()
                .sessions()
                .skipped()
                .any(|session| session.uses_profile(id.raw()));
        if !saved {
            return true;
        }
        self.offer_skipped_windows(
            "Saved windows still use this profile",
            "Reopen them to change their spaces and tabs",
            move |session| session.uses_profile(id.raw()),
            tx,
        );
        true
    }

    /// Offers to reopen the saved windows `wanted` picks that are not open.
    pub(super) fn offer_skipped_windows(
        &mut self,
        message: &'static str,
        detail: &'static str,
        wanted: impl Fn(&elaris_session::Session) -> bool + 'static,
        tx: &mut Tx,
    ) {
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
    pub(crate) fn delete_profile(&mut self, id: ProfileId) {
        self.profile_delete_confirm = None;
        // A handle nothing uses would hold the profile's lease and block the deletion.
        self.retire_unused_profiles();
        let result = self.delete_unused_profile(id, || {
            profiles::opened()
                .ok_or_else(|| "profiles are not open".to_owned())
                .and_then(|host| host.delete(id).map_err(|error| error.to_string()))
        });
        self.profile_error = result.err();
        self.sync_profile_directory();
    }
}
