// SPDX-License-Identifier: GPL-3.0-only

use crate::browser::folders::{Node, SavedFolder};
use crate::browser::split::Split;
use crate::tab::{Tab, TabId, TabSection};
use crate::toast::Toast;
use elaris_session::{Restore, Session, SessionFolder, SessionIdentity, SessionSplit, SessionTab};
use elaris_ui::Tx;

use std::sync::Arc;

fn cleared_since_navigation(tab: &Tab, cutoff: Option<&std::time::Instant>) -> bool {
    cutoff.is_some_and(|time| tab.navigated_at <= *time)
}

/// The page an outside launch opened a window with. A later launch of the same link replaces
/// the window while it still shows only that page.
pub(super) struct Launch {
    pub(super) tab: TabId,
    pub(super) link: String,
    pub(super) at: std::time::Instant,
    /// The browser's count of loads the user asked for when the launch opened.
    pub(super) navigations: u64,
    /// The window as the launch opened it.
    pub(super) opened: Session,
}

impl super::AppState {
    /// Clearing history resets saved pins even when the live tab stays on its current page.
    pub(super) fn restores_pinned_page(&self, tab: &Tab) -> bool {
        if self.profile_settings(tab.profile()).pinned_restore_home {
            return true;
        }
        let shared = self.session_shared();
        let cleared = shared
            .history_cleared
            .read()
            .expect("history cutoff lock poisoned");
        cleared_since_navigation(tab, cleared.get(&tab.profile().raw()))
    }

    pub(super) fn restore_session(&mut self, session: &Session) {
        crate::startup_perf::measure_once("session_restoration", || {
            self.restore_session_inner(session);
            self.load_catalog_spaces(self.browser.active_profile(), false);
        });
    }

    /// The window's base identity. Individual tabs may use another profile or container.
    pub(super) fn session_identity(&self) -> SessionIdentity {
        let owner = self.engine_owner();
        SessionIdentity {
            profile: owner.profile.raw(),
            container: owner.container.raw(),
        }
    }

    /// The part of a saved session this window can restore: every profile it names is opened
    /// for this window's spaces, and the tabs of one that cannot be, such as a deleted profile,
    /// are left out, never browsed with another profile. Leaving any out keeps the session file
    /// as it is. None when nothing is left, or the session belongs to another container.
    pub(super) fn restorable(&mut self, session: &Session) -> Option<Session> {
        let refuse = |state: &Self, what: &str| {
            elaris_core::log::warn!("storage", "refusing to restore {what}");
            if let Some(storage) = state.session_storage() {
                storage.hold_session_file();
            }
        };
        if session.identity().container != self.session_identity().container {
            refuse(self, "a session saved for another container");
            return None;
        }
        let mut session = session.clone();
        let mut kept = false;
        let mut lost = false;
        for profile in session.profiles() {
            if self.represent_profile(profile).is_some() {
                kept = true;
            } else {
                lost = true;
                session.forget_profile(profile);
                session.replace_space_profile(profile);
                refuse(self, &format!("the tabs of unavailable profile {profile}"));
            }
        }
        // Spaces that lost their profile fall back to the default one.
        if lost
            && self
                .represent_profile(elaris_session::spaces::DEFAULT_PROFILE)
                .is_none()
        {
            return None;
        }
        let unavailable: Vec<_> = session
            .tab_owners()
            .into_iter()
            .enumerate()
            .filter_map(|(index, owner)| {
                let profile = self.browser.profile_by_raw(owner);
                let id = session
                    .tab_container(index)
                    .and_then(elaris_core::context::ContainerId::from_raw);
                profile
                    .zip(id)
                    .and_then(|(profile, id)| self.browser.site(profile, id))
                    .is_none()
                    .then_some(index)
            })
            .collect();
        if !unavailable.is_empty() {
            refuse(self, "tabs with unavailable containers");
            self.address_error =
                Some("Some containers are unavailable. The saved session was preserved.".into());
            session.retain_tabs(|index, _| unavailable.binary_search(&index).is_err());
        }
        kept.then_some(session)
    }

    /// The profiles of `session` whose own setting opens favourites and pinned tabs on their
    /// pinned page.
    fn restore_home_profiles(&self, session: &Session) -> Vec<elaris_core::context::ProfileId> {
        if !session.has_pins() {
            return Vec::new();
        }
        session
            .profiles()
            .into_iter()
            .filter_map(|raw| self.browser.profile_by_raw(raw))
            .filter(|profile| self.profile_settings(*profile).pinned_restore_home)
            .collect()
    }

    fn restore_session_inner(&mut self, session: &Session) {
        let Some(session) = self.restorable(session) else {
            return;
        };
        let session = &session;
        self.restore_spaces(session);
        let restore_home = self.restore_home_profiles(session);
        let fresh = self.browser.tabs().is_empty();
        let restored = self
            .browser
            .restore_session_tabs(session, Restore::All, &restore_home);
        #[cfg(any(test, feature = "ladybird-bridge"))]
        {
            let owner =
                |tab: &Tab| (!tab.is_internal()).then(|| (tab.profile(), tab.container_id()));
            let profiles = &mut self.restored_session_profiles;
            if fresh {
                profiles.extend(self.browser.tabs().iter().filter_map(owner));
            } else {
                profiles.extend(
                    restored
                        .iter()
                        .flatten()
                        .filter_map(|&id| owner(self.browser.tab(id)?)),
                );
            }
        }
        let can_show = |id: &TabId| {
            self.browser
                .tab(*id)
                .is_some_and(|tab| self.browser.home_space(tab).is_some())
        };
        let active = restored
            .get(session.active_tab)
            .copied()
            .flatten()
            .filter(can_show)
            .or_else(|| restored.iter().copied().flatten().find(can_show));
        self.browser.split = session
            .split
            .as_ref()
            .and_then(|saved| saved.restore(&restored));
        self.browser.park_hidden_split();
        self.restore_parked_splits(session.parked_splits.iter(), &restored);
        self.restore_folders(&session.folders, &restored, Restore::All, fresh);
        for space in &session.spaces {
            if let Some(index) = space.remembered_tab
                && let Some(Some(tab)) = restored.get(index)
            {
                self.browser.remember_space_tab(space.id, *tab);
            }
        }
        self.browser.trim_splits();
        if session.blank {
            self.browser.show_no_tab();
            return;
        }
        if let Some(active) = active {
            self.browser.activate_tab(active);
            self.sync_downloads_filter();
        }
    }

    /// Whether the default profile gets back its saved session cookies as the engine starts: when
    /// this window or the launch restores pages of that profile. The engine's own session opens
    /// once for every window, whichever one starts it.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) fn restores_default_cookies(&self) -> bool {
        self.session_shared()
            .launch_restores_cookies
            .load(std::sync::atomic::Ordering::Relaxed)
            || self.restores_own_default_cookies()
    }

    /// Whether this window, or one still waiting to reopen beside it, restores pages of the
    /// default profile.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) fn restores_own_default_cookies(&self) -> bool {
        use elaris_core::context::ProfileId;
        if self.restored_session_profiles.contains(&(
            ProfileId::DEFAULT,
            elaris_core::context::ContainerId::DEFAULT,
        )) {
            return true;
        }
        if self.app_setting(|settings| settings.startup)
            != elaris_core::settings::StartupMode::RestoreSession
            || self.restored_windows.is_empty()
        {
            return false;
        }
        let container = self.session_identity().container;
        let home = self
            .profile_settings(ProfileId::DEFAULT)
            .pinned_restore_home;
        self.restored_windows.iter().any(|session| {
            session.identity().container == container
                && crate::browser::restores_web_page(session, ProfileId::DEFAULT, home)
        })
    }

    /// Offers the older windows this launch found in place of its missing session file, and says
    /// so when some could not be read.
    pub(super) fn offer_session_recovery(&mut self, tx: &mut Tx) {
        let sessions = std::mem::take(&mut self.recoverable_windows);
        let incomplete = std::mem::take(&mut self.session_recovery_incomplete);
        let detail = match (sessions.is_empty(), incomplete) {
            (true, false) => return,
            (true, true) => "Older windows could not be read. Their files were kept",
            (false, false) => "Older saved windows can be reopened",
            (false, true) => "Some older windows can be reopened. The rest could not be read",
        };
        let mut toast = Toast::new("Your last session is missing")
            .detail(detail)
            .persistent();
        if !sessions.is_empty() {
            // The offer owns them, so they stop counting once it is dismissed.
            let sessions = Arc::new(sessions);
            self.session_shared().sessions().offered = Arc::downgrade(&sessions);
            toast = toast.action("Restore", move |state, tx| {
                let windows = state.recover_windows(Arc::unwrap_or_clone(sessions));
                if windows.is_empty() {
                    state.toasts.show(tx, "Could not reopen the older windows");
                }
                for window in windows {
                    crate::queue_browser_window(window, None);
                }
            });
        }
        self.toasts.show(tx, toast);
    }

    pub(super) fn restore_persistent_tabs(&mut self, session: &Session) {
        crate::startup_perf::measure_once("session_restoration", || {
            self.restore_persistent_tabs_inner(session);
            self.load_catalog_spaces(self.browser.active_profile(), false);
        });
    }

    fn restore_persistent_tabs_inner(&mut self, session: &Session) {
        let Some(session) = self.restorable(session) else {
            return;
        };
        let session = &session;
        self.restore_spaces(session);
        let restore_home = self.restore_home_profiles(session);
        let fresh = self.browser.tabs().is_empty();
        let restored =
            self.browser
                .restore_session_tabs(session, Restore::Persistent, &restore_home);
        self.browser.clear_active_tab();
        // A blank window shows no tab, so even the split that was on screen waits parked.
        self.restore_parked_splits(
            session.split.iter().chain(&session.parked_splits),
            &restored,
        );
        self.restore_folders(&session.folders, &restored, Restore::Persistent, fresh);
        self.browser.trim_splits();
    }

    /// Gives the window the spaces the session saved, with the saved one on screen.
    fn restore_spaces(&mut self, session: &Session) {
        let spaces = session.saved_spaces();
        let active = session.active_space.unwrap_or_else(|| spaces.first());
        self.browser.restore_spaces(spaces, active);
        self.spaces_ui.published = None;
    }

    /// Puts the `restored` tabs, by session index, back in their saved folders.
    fn restore_folders(
        &mut self,
        saved: &[SessionFolder],
        restored: &[Option<TabId>],
        mode: Restore,
        fresh: bool,
    ) {
        // A fresh window already has flat roots from batch insertion. Existing
        // tabs may still need their old folder and space assignments repaired.
        if fresh && saved.is_empty() && self.browser.folders().is_empty() {
            return;
        }
        let saved: Vec<SavedFolder> = saved
            .iter()
            .map(|folder| SavedFolder {
                name: folder.name.clone(),
                collapsed: folder.collapsed,
                parent: folder.parent,
                pinned: folder.pinned,
                slot: folder.slot,
                space: folder.space,
                icon: folder.icon,
                color: folder.color,
                tabs: folder
                    .tabs
                    .iter()
                    .filter_map(|index| restored.get(*index).copied().flatten())
                    .collect(),
            })
            .collect();
        self.browser
            .restore_folders(&saved, matches!(mode, Restore::All));
    }

    /// Parks each saved split among its `restored` tabs, by session index.
    fn restore_parked_splits<'a>(
        &mut self,
        saved: impl Iterator<Item = &'a SessionSplit>,
        restored: &[Option<TabId>],
    ) {
        let mut occupied: std::collections::HashSet<_> =
            self.browser.splits().flat_map(Split::tabs).collect();
        for split in saved.filter_map(|saved| saved.restore(restored)) {
            // A tab belongs to one split; a session that says otherwise keeps the first.
            if !split.tabs().any(|tab| occupied.contains(&tab)) {
                occupied.extend(split.tabs());
                self.browser.parked_splits.push(split);
            }
        }
    }

    /// Whether this window must not write its session. A closed window keeps polling while its
    /// host is hidden, but its views are gone and its saved session is already final.
    pub(super) fn session_persistence_blocked(&self) -> bool {
        self.browser.private
            || self.mini
            || self.pending_detach
            || self.merged_away
            || self.window_was_closed
            || self.tab_transfer_blocks_session()
    }

    pub(crate) fn persist_session_if_changed(&mut self) {
        if self.session_persistence_blocked() {
            return;
        }
        let revision = self.browser.session_revision();
        if revision == self.saved_session_revision {
            return;
        }
        self.retire_unused_profiles();
        self.publish_spaces();
        let session = self
            .selection_snapshot()
            .unwrap_or_else(|| self.session_snapshot());
        if self.last_saved_session.as_ref() != Some(&session) {
            self.queue_session(session);
        } else {
            self.browser.note_session_snapshot();
            self.saved_session_revision = revision;
        }
    }

    /// A launch can lose its link when the user switches tabs. After a history clear the saved
    /// tabs can be a filtered subset of the live ones, so their indices are no longer equivalent.
    fn selection_snapshot(&self) -> Option<Session> {
        let active_tab = self.browser.session_selection()?;
        let saved = self.last_saved_session.as_ref()?;
        if saved.launched.is_some()
            || saved.tabs.len() != self.browser.tabs().len()
            || !self
                .session_shared()
                .history_cleared
                .read()
                .expect("history cutoff lock poisoned")
                .is_empty()
        {
            return None;
        }
        let mut session = saved.clone();
        session.active_tab = active_tab;
        session.blank = false;
        Some(session)
    }

    pub(super) fn persist_session(&mut self) {
        if self.session_persistence_blocked() {
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some(size) = self.window_size
            && let Some(profile) = &self._profile
            && !self.profile_has_windows(self.window_profile())
            && let Err(error) = size.save(profile.paths())
        {
            elaris_core::log::warn!("storage", "cannot save window size: {error}");
        }
        self.publish_spaces();
        let session = self.session_snapshot();
        self.queue_session(session);
    }

    pub(super) fn session_snapshot(&self) -> Session {
        let mut favourites = Vec::new();
        let mut pinned = Vec::new();
        let tabs = self
            .browser
            .tabs()
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                match tab.section() {
                    TabSection::Favourite => favourites.push(index),
                    TabSection::Pinned => pinned.push(index),
                    TabSection::Regular => {}
                }
                if let Some(saved) = self
                    .last_saved_session
                    .as_ref()
                    .and_then(|session| session.tabs.get(index))
                    .filter(|saved| {
                        saved.url == tab.url
                            && saved.title == tab.title
                            && saved.favicon == tab.favicon_data
                            && saved.pinned_page.as_ref() == tab.pinned_page()
                            && saved.custom_title.as_deref() == tab.custom_title()
                    })
                {
                    return Arc::clone(saved);
                }
                Arc::new(SessionTab {
                    url: tab.url.clone(),
                    title: tab.title.clone(),
                    favicon: tab.favicon_data.clone(),
                    pinned_page: tab.pinned_page().cloned(),
                    custom_title: tab.custom_title().map(str::to_owned),
                })
            })
            .collect();
        let tab_index = |id| self.browser.tab_slot(id);
        let active = self.browser.active_tab();
        let active_tab = active.map(Tab::id).and_then(tab_index).unwrap_or_default();
        let mut session = Session::new_with_sections(tabs, active_tab, favourites, pinned);
        session.blank = active.is_none() && !session.tabs.is_empty();
        let save_split = |split: &Split| SessionSplit::capture(split, tab_index);
        session.split = self.browser.split.as_ref().and_then(save_split);
        session.parked_splits = self
            .browser
            .parked_splits
            .iter()
            .filter_map(save_split)
            .collect();
        session.folders = self.saved_folders(tab_index);
        let tabs = self.browser.tabs();
        session.set_spaces(
            self.browser.spaces(),
            self.browser.active_space(),
            |index| {
                tabs.get(index)
                    .filter(|tab| tab.section() != TabSection::Favourite)
                    .map(Tab::space)
            },
            |index| tabs.get(index).map_or(0, |tab| tab.profile().raw()),
        );
        for space in &mut session.spaces {
            space.remembered_tab = self.browser.remembered_tab(space.id).and_then(tab_index);
        }
        session.set_favourite_spaces(|index| tabs.get(index).and_then(Tab::favourite_space));
        session.set_containers(tabs.iter().map(|tab| tab.container_id().raw()));
        let shared = self.session_shared();
        let cleared = shared
            .history_cleared
            .read()
            .expect("history cutoff lock poisoned");
        if !cleared.is_empty() {
            session.clear_history(|index, owner| {
                cleared_since_navigation(&tabs[index], cleared.get(&owner))
            });
        }
        // The launch page may load, redirect and retitle itself. Anything else, a load the user
        // asked for included, makes the window the user's for good.
        let launch = self.launched.take().filter(|launch| {
            active.is_some_and(|tab| {
                tab.id() == launch.tab
                    && !tab.left_landing_page
                    && !tab.can_go_back
                    && cleared
                        .get(&tab.profile().raw())
                        .is_none_or(|time| *time <= launch.at)
            }) && self.browser.navigations == launch.navigations
                && session.same_but_launch_page(&launch.opened)
        });
        session.launched = launch.as_ref().map(|launch| launch.link.clone());
        self.launched.set(launch);
        session
    }

    /// The window's folders in sidebar order, so each parent comes before its folders.
    fn saved_folders(&self, tab_index: impl Fn(TabId) -> Option<usize>) -> Vec<SessionFolder> {
        let folders = self.browser.folders();

        folders
            .iter()
            .map(|folder| {
                let parent = self.browser.parent_of(Node::Folder(folder.id));
                let space = self.browser.folder_space(folder.id);
                let siblings = match parent.and_then(|parent| self.browser.folder(parent)) {
                    Some(parent) => parent.children.as_slice(),
                    None => self.browser.space_root(folder.section, space),
                };
                SessionFolder {
                    name: folder.name.clone(),
                    collapsed: folder.collapsed,
                    tabs: folder
                        .children
                        .iter()
                        .filter_map(|node| match node {
                            Node::Tab(tab) => tab_index(*tab),
                            Node::Folder(_) => None,
                        })
                        .collect(),
                    parent: parent
                        .and_then(|parent| folders.iter().position(|other| other.id == parent)),
                    pinned: Some(folder.section == TabSection::Pinned),
                    slot: siblings
                        .iter()
                        .position(|node| *node == Node::Folder(folder.id)),
                    space: Some(space).filter(|space| *space != self.browser.spaces().first()),
                    icon: folder.icon,
                    color: folder.color,
                }
            })
            .collect()
    }

    fn queue_session(&mut self, session: Session) {
        if let Some(storage) = self.session_storage() {
            super::store_window_session(
                &self.session_shared(),
                self.window_id,
                session.clone(),
                &storage,
            );
            self.last_saved_session = Some(session);
            self.browser.note_session_snapshot();
        }
        self.saved_session_revision = self.browser.session_revision();
    }
}
