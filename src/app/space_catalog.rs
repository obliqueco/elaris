// SPDX-License-Identifier: GPL-3.0-only

//! New windows take Space definitions from the session store without taking another window's tabs.

use super::AppState;
use super::construction::NEXT_WINDOW_ID;
use crate::browser::Error;
use elaris_core::context::ProfileId;
use elaris_session::spaces::{Space, SpaceId, Spaces};
use elaris_session::{Session, SessionIdentity, SpaceCatalog};
use std::sync::Arc;
use std::sync::atomic::Ordering;

const START_UNAVAILABLE: Error = Error::Address(
    "The starting Space is unavailable. Choose another in Settings → General → Spaces.",
);

/// The old default profile's last Space may be in any saved window. Assign keys before
/// splitting off pins or closed windows, since local Space ids repeat across windows.
pub(super) fn index_saved_spaces<'a>(
    catalog: &mut Arc<SpaceCatalog>,
    windows: impl Iterator<Item = &'a mut Session>,
) {
    if !catalog.entries().is_empty() {
        return;
    }
    for window in windows {
        if window.spaces.is_empty()
            || window.identity().container != SessionIdentity::DEFAULT.container
        {
            continue;
        }
        window.upgrade("");
        let mut spaces = window.saved_spaces();
        let active = window.active_space.unwrap_or_else(|| spaces.first());
        Arc::make_mut(catalog).publish(&mut spaces, None, active);
        for saved in &mut window.spaces {
            saved.catalog_id = spaces.get(saved.id).and_then(|space| space.catalog_id);
        }
    }
}

impl AppState {
    pub(super) fn sync_space_catalog(&mut self) -> bool {
        if self.session_persistence_blocked() || self.spaces_ui.editor.is_some() {
            return false;
        }
        let shared = self.session_shared();
        if Arc::ptr_eq(&shared.sessions().catalog, &self.browser.catalog) {
            return false;
        }
        // Merge unpublished edits against the last local snapshot before refreshing it.
        self.publish_spaces();
        let catalog = Arc::clone(&shared.sessions().catalog);
        let changed = catalog.entries() != self.browser.catalog.entries();
        self.browser.catalog = catalog;
        if changed {
            let customized_theme = |state: &Self| {
                let id = state.customize.as_ref()?.space;
                state.browser.spaces().get(id).map(|space| space.theme)
            };
            let before = customized_theme(self);
            self.load_catalog_spaces(self.browser.active_profile(), false);
            if customized_theme(self) != before {
                // Normal dismissal would save a stale grain preview and re-enter sync.
                self.customize = None;
            }
        }
        true
    }

    /// Called before snapshotting so the window stores the same keys as the catalog.
    pub(super) fn publish_spaces(&mut self) {
        if self.spaces_ui.published.is_none()
            && self.browser.spaces() == &Spaces::starting_in(self.browser.active_profile().raw())
        {
            return;
        }
        self.publish_space_definitions();
    }

    fn publish_space_definitions(&mut self) {
        if self.session_persistence_blocked() {
            return;
        }
        let active = self.browser.active_space();
        let spaces = self.browser.spaces();
        if let Some((last, id)) = &self.spaces_ui.published
            && last == spaces
            && *id == active
        {
            return;
        }
        let shared = self.session_shared();
        let mut windows = shared.sessions();
        let current = Arc::ptr_eq(&windows.catalog, &self.browser.catalog);
        let previous = self.spaces_ui.published.as_ref().map(|(spaces, _)| spaces);
        // Customize publishes a whole theme. Resolve a concurrent edit before it can be overwritten.
        if !current
            && let Some(open) = self.customize
            && let Some(old) = previous.and_then(|spaces| spaces.get(open.space))
            && let Some(incoming) = windows
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.catalog_id == old.catalog_id)
            && incoming.theme != old.theme
        {
            self.customize = None;
            self.browser.set_space_theme(open.space, incoming.theme);
        }
        self.browser
            .publish_spaces(Arc::make_mut(&mut windows.catalog), previous);
        // A save can precede the next poll. Leave unseen changes pending for sync.
        if current {
            self.browser.catalog = Arc::clone(&windows.catalog);
        }
        self.spaces_ui.published = Some((self.browser.spaces().clone(), active));
    }

    /// Another window may have deleted a Space this window still holds tabs in.
    pub(crate) fn start_space_choices(&self) -> impl Iterator<Item = &Space> {
        let entries = self.browser.catalog.entries();
        self.browser.spaces().all().iter().filter(|space| {
            space.catalog_id.is_none()
                || entries
                    .iter()
                    .any(|entry| entry.catalog_id == space.catalog_id)
        })
    }

    fn local_space(&self, profile: u64, key: u64) -> Option<SpaceId> {
        self.browser
            .spaces()
            .all()
            .iter()
            .find(|space| space.profile == profile && space.catalog_id == Some(key))
            .map(|space| space.id)
    }

    pub(crate) fn start_space(&self) -> Option<SpaceId> {
        let entry = self.browser.catalog.start_in()?;
        self.local_space(entry.profile, entry.catalog_id?)
    }

    pub(crate) fn set_start_space(&mut self, space: Option<SpaceId>) {
        if self.session_persistence_blocked() {
            return;
        }
        self.choose_start_space(space);
        self.persist_session();
    }

    fn choose_start_space(&mut self, space: Option<SpaceId>) {
        self.sync_space_catalog();
        // Even an untouched first Space needs a stable id once chosen explicitly.
        self.publish_space_definitions();
        let key = space.and_then(|id| self.browser.spaces().get(id)?.catalog_id);
        let shared = self.session_shared();
        let mut windows = shared.sessions();
        Arc::make_mut(&mut windows.catalog).set_start_in(key);
        self.browser.catalog = Arc::clone(&windows.catalog);
    }

    /// Whether the window still holds only the Space it was built with.
    fn untouched(&self) -> bool {
        self.browser.tabs().is_empty()
            && self.browser.spaces() == &Spaces::starting_in(self.browser.active_profile().raw())
    }

    /// Starts in the Space that stands for the default profile an older version saved. Needs the
    /// saved tabs restored first, as sessions from before the catalog only name Spaces there.
    pub(super) fn adopt_default_profile(&mut self) -> Result<(), Error> {
        if self.browser.catalog.start_in().is_some() {
            return Ok(());
        }
        let Some(profile) = self
            .home()
            .and_then(|home| home.storage().legacy_default_profile())
        else {
            return Ok(());
        };
        self.represent_profile(profile.raw())
            .ok_or(START_UNAVAILABLE)?;
        self.load_catalog_spaces(profile, self.untouched());
        let space = match self.preferred_space(profile) {
            Some(space) => space,
            None if self.untouched() => {
                let space = self.browser.active_space();
                self.browser.set_space_profile(space, profile);
                space
            }
            None => {
                self.sync_profile_directory();
                let name = self
                    .profile_list()
                    .iter()
                    .find(|info| info.id == profile)
                    .map_or("Space", |info| info.name.as_str())
                    .to_owned();
                self.browser
                    .create_space(&name, None, None, profile)
                    .ok_or(START_UNAVAILABLE)?
            }
        };
        self.choose_start_space(Some(space));
        Ok(())
    }

    /// Saves the starting Space before the old default profile leaves the config file, so a
    /// failure keeps one of them.
    pub(super) fn retire_default_profile(&mut self) {
        let Some(home) = self
            .home()
            .filter(|_| self.browser.catalog.start_in().is_some())
        else {
            return;
        };
        if home.storage().legacy_default_profile().is_none() {
            return;
        }
        // The other saved windows have yet to open, and the file must not lose them.
        let mut windows = self.session_shared().sessions().clone();
        if windows.get(self.window_id).is_none() {
            windows.seed(self.window_id, self.session_snapshot());
        }
        for session in &self.restored_windows {
            let id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
            windows.seed(id, session.clone());
        }
        let retired = home
            .storage()
            .commit_merged_session(&windows)
            .map_err(|error| format!("Cannot save the starting Space: {error}"))
            .and_then(|()| home.storage().retire_legacy_default_profile());
        if let Err(error) = retired {
            let issue = self.configuration_issue.get_or_insert_default();
            if !issue.is_empty() {
                issue.push('\n');
            }
            issue.push_str(&error);
        }
    }

    pub(super) fn select_start_space(&mut self, restore_tabs: bool) -> Result<(), Error> {
        if !self.has_spaces() {
            return Ok(());
        }
        let fresh = self.untouched();
        let start_profile = self.browser.catalog.start_in().map(|space| space.profile);
        let found = start_profile.and_then(|raw| self.represent_profile(raw));
        let profile = found.unwrap_or_else(|| self.browser.active_profile());
        if fresh || start_profile.is_some() || self.spaces_ui.published.is_some() {
            self.load_catalog_spaces(profile, fresh);
        }
        if start_profile.is_some()
            && (found.is_none()
                || self
                    .start_space()
                    .and_then(|space| self.browser.space_site(space))
                    .is_none())
        {
            return Err(START_UNAVAILABLE);
        }
        let mut space = self.start_space();
        if fresh && space.is_none() {
            space = self.preferred_space(profile);
        }
        if let Some(space) = space {
            if restore_tabs {
                self.browser.focus_space(space);
            } else {
                self.browser.enter_space(space);
            }
        }
        self.follow_space_profile();
        Ok(())
    }

    pub(super) fn preferred_space(&self, profile: ProfileId) -> Option<SpaceId> {
        self.browser
            .catalog
            .last_used(profile.raw())
            .and_then(|key| self.local_space(profile.raw(), key))
            .or_else(|| self.browser.last_space_of(profile))
    }

    pub(super) fn enter_preferred_space(&mut self, profile: ProfileId) {
        self.load_catalog_spaces(profile, true);
        if let Some(space) = self.preferred_space(profile) {
            self.browser.enter_space(space);
        }
    }

    /// Fresh windows may replace only their untouched placeholder. Restored and live tabs retain
    /// their local ids, even when a different window used those numbers for something else.
    pub(super) fn load_catalog_spaces(&mut self, profile: ProfileId, fresh: bool) {
        if !self.has_spaces() {
            return;
        }
        let catalog = Arc::clone(&self.browser.catalog);
        for entry in catalog.entries() {
            if self
                .browser
                .spaces()
                .all()
                .iter()
                .any(|s| s.catalog_id == entry.catalog_id && s.profile != entry.profile)
            {
                self.represent_profile(entry.profile);
            }
        }
        let placeholder =
            self.browser.spaces() == &Spaces::starting_in(self.browser.active_profile().raw());
        let replace = fresh && self.browser.tabs().is_empty() && placeholder;
        if placeholder && !replace {
            self.browser.refresh_space_definitions();
        }
        let deleted: Vec<_> = self
            .browser
            .spaces()
            .all()
            .iter()
            .filter(|space| catalog.was_deleted(space))
            .map(|space| space.id)
            .collect();
        // Free slots before adding replacements. The final Space needs a neighbour first.
        let mut deferred = None;
        for id in deleted {
            if self.browser.favourites_stranded_by(id).is_empty() {
                if self.browser.delete_space(id).is_none() {
                    deferred = Some(id);
                }
                self.spaces_ui.trail = None;
            }
        }
        let mut entries: Vec<_> = catalog
            .entries()
            .iter()
            .filter(|entry| {
                !self
                    .browser
                    .spaces()
                    .all()
                    .iter()
                    .any(|s| s.catalog_id == entry.catalog_id)
            })
            .collect();
        let room = elaris_session::spaces::MAX_SPACES - self.browser.spaces().len()
            + usize::from(replace || deferred.is_some());
        if entries.len() > room {
            let last = catalog.last_used(profile.raw());
            let start = catalog.start_in().and_then(|space| space.catalog_id);
            entries.sort_by_key(|entry| {
                (
                    entry.profile != profile.raw(),
                    entry.catalog_id != start,
                    entry.catalog_id != last,
                )
            });
        }
        let mut first = replace && entries.iter().any(|entry| entry.profile == profile.raw());
        for entry in entries {
            if !first && !self.browser.spaces().can_create() {
                break;
            }
            if self.represent_profile(entry.profile).is_none() {
                continue;
            }
            if first {
                let mut entry = entry.clone();
                entry.id = SpaceId::FIRST;
                let spaces = Spaces::from_saved([entry]);
                let id = spaces.first();
                self.browser.restore_spaces(spaces, id);
                first = false;
            } else {
                self.browser.add_saved_space(entry.clone());
            }
            if let Some(id) = deferred.take() {
                self.browser.delete_space(id);
            }
        }
        self.close_hidden_space_menus();
        if self
            .browser
            .spaces()
            .all()
            .iter()
            .all(|s| s.catalog_id.is_some())
        {
            self.browser.refresh_space_definitions();
            self.spaces_ui.published =
                Some((self.browser.spaces().clone(), self.browser.active_space()));
        }
    }
}
