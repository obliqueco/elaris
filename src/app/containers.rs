// SPDX-License-Identifier: GPL-3.0-only

use super::AppState;
use crate::tab::TabSection;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::profiles::ContainerInfo;
use elaris_ui::Tx;
use std::sync::atomic::{AtomicU64, Ordering};

static REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(super) struct Directory {
    revision: u64,
    entries: Vec<(ProfileId, Result<Vec<ContainerInfo>, String>)>,
}

impl AppState {
    pub(super) fn sync_containers(&mut self) -> bool {
        if self.browser.private {
            return false;
        }
        let revision = REVISION.load(Ordering::Acquire);
        if revision == self.containers.revision
            && self
                .browser
                .profiles()
                .eq(self.containers.entries.iter().map(|entry| entry.0))
        {
            return false;
        }
        self.containers.entries = self
            .browser
            .profiles()
            .map(|profile| {
                let entries = self
                    .browser
                    .profile_lease(profile)
                    .map_or(Ok(Vec::new()), |lease| {
                        lease.containers().map_err(|error| error.to_string())
                    });
                (profile, entries)
            })
            .collect();
        self.containers.revision = revision;
        true
    }

    pub(crate) fn containers_of(&self, profile: ProfileId) -> Result<&[ContainerInfo], &str> {
        self.containers
            .entries
            .iter()
            .find(|entry| entry.0 == profile)
            .map_or(Ok(&[]), |entry| entry.1.as_deref().map_err(String::as_str))
    }

    pub(crate) fn edit_container(&mut self, profile: ProfileId) {
        if !self.browser.private && self.browser.profile_lease(profile).is_some() {
            self.edit_profile(None);
            self.container_editor = Some(profile);
            self.profile_color = Some("blue".into());
        }
    }

    pub(super) fn save_container(&mut self, profile: ProfileId) {
        let Some(lease) = self
            .browser
            .profile_lease(profile)
            .filter(|_| !self.browser.private)
        else {
            self.profile_error = Some("This profile is unavailable.".into());
            return;
        };
        match lease.create_container(
            &self.profile_name.text,
            self.profile_color.as_deref().unwrap_or_default(),
        ) {
            Ok(_) => {
                self.close_profile_editor();
                REVISION.fetch_add(1, Ordering::Release);
                self.sync_containers();
            }
            Err(error) => self.profile_error = Some(error.to_string()),
        }
    }

    pub(crate) fn delete_container(&mut self, profile: ProfileId, id: ContainerId, tx: &mut Tx) {
        if self.container_delete.take() != Some((profile, id))
            || self.browser.private
            || self.window_profile() != profile
        {
            return;
        }
        self.profile_error = self.remove_container(profile, id).err();
        let holds = move |session: &elaris_session::Session| {
            session.uses_container(profile.raw(), id.raw())
        };
        // Nothing else can take the container out of a saved window that is not open.
        let saved =
            self.profile_error.is_some() && self.session_shared().sessions().skipped().any(holds);
        if saved {
            self.offer_skipped_windows(
                "Saved windows still use this container",
                "Reopen them to close its tabs",
                holds,
                tx,
            );
        }
        REVISION.fetch_add(1, Ordering::Release);
        self.sync_containers();
    }

    fn remove_container(&self, profile: ProfileId, id: ContainerId) -> Result<(), String> {
        if super::transfer::in_progress() {
            return Err(super::transfer::WAIT.into());
        }
        let shared = self.session_shared();
        let mut windows = shared.sessions();
        if !self.session_persistence_blocked() {
            windows.store(self.window_id, self.session_snapshot());
        }
        if windows
            .open()
            .chain(windows.skipped())
            .any(|session| session.uses_container(profile.raw(), id.raw()))
        {
            return Err(
                "Close this container’s tabs, including saved windows, before deleting it.".into(),
            );
        }
        // A queued save can still refer to the container if the app exits during deletion.
        if let Some(storage) = self.session_storage() {
            storage.commit_merged_session(&windows)?;
        }
        self.browser
            .profile_lease(profile)
            .ok_or("This profile is unavailable.")?
            .delete_container(id)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::WouldBlock => {
                    "Close this container’s tabs and finish its downloads, then try again.".into()
                }
                _ => error.to_string(),
            })
    }

    pub(crate) fn open_in_container(
        &mut self,
        profile: ProfileId,
        id: ContainerId,
        url: &str,
        tx: &mut Tx,
    ) {
        self.dismiss_context_menu();
        self.dismiss_page_menu();
        let space = self.browser.active_space();
        let opened = self
            .browser
            .site(profile, id)
            .filter(|_| !self.browser.private && !self.is_mini())
            .and_then(|site| {
                self.browser
                    .restore_tab_into(url, "", false, TabSection::Regular, space, site)
                    .ok()
            })
            .and_then(|tab| self.bring_to_front(tab, true).ok());
        if opened.is_none() {
            self.toasts
                .show(tx, "Could not open this page in the selected container");
            return;
        }
        self.sync_omnibox_tab();
        if self.omnibox.open {
            tx.focus("omnibox-input", false);
        } else {
            tx.focus(crate::ui::viewport::focus_key(&self.browser), false);
        }
    }
}
