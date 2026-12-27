// SPDX-License-Identifier: GPL-3.0-only

//! Which profile each part of a window browses with. Every tab lives in its own profile for its
//! whole life, and every space names the profile its new tabs open in, so a space can hold tabs
//! of several. The window's profile-level state (settings, permissions, history, bookmarks,
//! Passport) follows the profile of the space on screen. The window's saved
//! session belongs to the application, so it is kept in the default profile's session file.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use elaris_core::context::ProfileId;
use elaris_core::permissions::{PermissionKind, PermissionState, PermissionStore};
use elaris_core::profiles::{ProfileInfo, ProfileState};
use elaris_core::settings::{Settings, SettingsChange};
use elaris_session::Session;

use super::AppState;
use crate::engine::Command;
#[cfg(feature = "ladybird-bridge")]
use crate::engine::Engine;
use crate::profiles::{PermissionAnswer, ProfileServices, ProfileShared};
use crate::storage::Storage;
use crate::tab::{Tab, TabId, TabSection};

/// What a menu that copies an address into another session was opened on.
#[derive(Clone, Copy)]
pub(crate) enum CopySource {
    /// Nothing: its address is a New Tab.
    NewTab,
    /// A tab, for the page it shows.
    Tab(TabId),
    /// A link on the page of `tab`, in the page menu the engine answered `request` with.
    Link { tab: TabId, request: u64 },
}

impl CopySource {
    /// The tab the address comes from.
    pub(crate) fn tab(self) -> Option<TabId> {
        match self {
            Self::NewTab => None,
            Self::Tab(tab) | Self::Link { tab, .. } => Some(tab),
        }
    }
}

impl AppState {
    /// Runs `copy` for `url`, picked from a menu opened on `source`. A native menu can answer
    /// after that has changed, and then nothing is opened or dismissed.
    pub(crate) fn copy_address(
        &mut self,
        source: CopySource,
        url: &str,
        tx: &mut elaris_ui::Tx,
        copy: impl FnOnce(&mut Self, &mut elaris_ui::Tx),
    ) {
        let current = match source {
            CopySource::NewTab => true,
            CopySource::Tab(tab) => self.browser.tab(tab).is_some_and(|tab| tab.url == url),
            CopySource::Link { tab, request } => self.page_menu_answers(tab, request),
        };
        if current {
            copy(self, tx);
        } else {
            self.toasts
                .show(tx, "The page changed while its menu was open");
        }
    }

    /// Opens the New Tab button's list of profiles where `point` was pressed.
    pub(crate) fn open_new_tab_menu(&mut self, point: elaris_ui::PointerPress) {
        self.open_context_menu(None, point);
        self.context_new_tab = true;
    }

    /// Whether the open sidebar menu is the New Tab button's list of profiles.
    pub(crate) fn new_tab_menu_open(&self) -> bool {
        self.context_menu.is_some() && self.context_new_tab
    }

    /// The profiles a tab can open in, the default first.
    pub(crate) fn openable_profiles(&self) -> impl Iterator<Item = &ProfileInfo> {
        self.profile_list()
            .iter()
            .filter(|profile| profile.state == ProfileState::Active)
    }

    /// Whether a new tab offers a choice of profile: a window with spaces and more than one
    /// profile that can open.
    pub(crate) fn offers_new_tab_profiles(&self) -> bool {
        self.has_spaces() && self.openable_profiles().count() > 1
    }

    /// Opens a New Tab browsing with `profile`, in the space [`Self::show_space_for`] picks.
    pub(crate) fn new_tab_in_profile(&mut self, profile: ProfileId, tx: &mut elaris_ui::Tx) {
        let Some(profile) = self.represent_profile(profile.raw()) else {
            self.address_error = Some("This profile cannot be opened.".into());
            return;
        };
        self.show_space_for(profile, tx);
        super::lifecycle::new_tab_as(self, Some(profile), tx);
    }

    /// Opens the web page `url`, picked from a menu of the tab `source`, in a new tab of
    /// `profile`'s default container. Only the address goes along; `source` stays as it is.
    pub(crate) fn open_in_profile(
        &mut self,
        source: TabId,
        profile: ProfileId,
        url: &str,
        tx: &mut elaris_ui::Tx,
    ) {
        self.dismiss_context_menu();
        self.dismiss_page_menu();
        if self.copy_to_profile(source, profile, url, tx).is_some() {
            super::lifecycle::focus_opened_tab(self, tx);
        } else {
            self.toasts
                .show(tx, "Could not open this page in the selected profile");
        }
    }

    /// The tab [`Self::open_in_profile`] opens. The menu can outlive what it was drawn from, so
    /// everything it offered is checked again before the space on screen changes.
    fn copy_to_profile(
        &mut self,
        source: TabId,
        profile: ProfileId,
        url: &str,
        tx: &mut elaris_ui::Tx,
    ) -> Option<TabId> {
        if !self.has_spaces() || self.browser.tab(source).is_none() {
            return None;
        }
        let address = crate::browser::web_address(url)?;
        self.sync_profile_directory();
        self.openable_profiles().find(|info| info.id == profile)?;
        let profile = self.represent_profile(profile.raw())?;
        self.show_space_for(profile, tx);
        self.open_tab_in_front_as(address.as_str(), profile).ok()
    }

    /// Shows the space a new tab of `profile` opens in: the one on screen, or with
    /// `profile_tabs_in_own_space` the space of `profile` last on screen when there is one. The
    /// window follows that space's profile at once, whose settings then place the tab.
    fn show_space_for(&mut self, profile: ProfileId, tx: &mut elaris_ui::Tx) {
        if self.app_setting(|settings| settings.profile_tabs_in_own_space)
            && let Some(space) = self.browser.last_space_of(profile)
            && space != self.browser.active_space()
        {
            self.switch_space(space, tx);
            self.follow_space_profile();
        }
    }

    /// The default profile's services, which hold every window's saved session. None before
    /// profiles open, as in tests, where the window's own storage stands in.
    pub(super) fn home(&self) -> Option<Arc<ProfileServices>> {
        crate::profiles::opened()?
            .services(ProfileId::DEFAULT)
            .inspect_err(|error| {
                elaris_core::log::error!("storage", "cannot open the default profile: {error}");
            })
            .ok()
    }

    /// Where this window's session is saved.
    pub(super) fn session_storage(&self) -> Option<Arc<Storage>> {
        match self.home() {
            Some(home) => Some(Arc::clone(home.storage())),
            None => self.storage.clone(),
        }
    }

    /// The map of open windows whose sessions share [`Self::session_storage`].
    pub(super) fn session_shared(&self) -> Arc<ProfileShared> {
        self.home().map_or_else(
            || Arc::clone(&self.shared),
            |home| Arc::clone(home.shared()),
        )
    }

    /// Lets this window's spaces use the window's own profile, before any page opens.
    pub(super) fn adopt_window_profile(&mut self) {
        let Some(services) = self._profile.clone() else {
            return;
        };
        self.browser
            .start_in_profile(services.id(), Some(services.lease()));
        self.browser
            .share_profile_downloads(services.id(), services.shared().downloads());
        self.represented.insert(services.id(), services);
    }

    /// Opens the profile sessions store as `raw` for this window's spaces, and hands a running
    /// engine its settings. None for a profile that is deleted, unknown or cannot open, and in a
    /// private window, which browses only in its own session.
    pub(super) fn represent_profile(&mut self, raw: u64) -> Option<ProfileId> {
        if let Some(profile) = self.browser.profile_by_raw(raw) {
            return Some(profile);
        }
        if self.browser.private {
            return None;
        }
        let host = crate::profiles::opened()?;
        let id = host
            .list()
            .ok()?
            .into_iter()
            .find(|profile| profile.id.raw() == raw)?
            .id;
        let services = host
            .services(id)
            .inspect_err(|error| {
                elaris_core::log::warn!("storage", "cannot open profile {raw}: {error}");
            })
            .ok()?;
        #[cfg_attr(not(feature = "ladybird-bridge"), allow(unused_variables))]
        let (settings, permissions) = preferences(&services);
        #[cfg_attr(not(feature = "ladybird-bridge"), allow(unused_variables))]
        if let Some(engine) = self.browser.add_profile(id, Some(services.lease())) {
            #[cfg(feature = "ladybird-bridge")]
            {
                send_preferences(&engine, &settings, &permissions, &services.shared().shields);
                engine.send(Command::SetDownloadDirectory(
                    self.download_directory_with(&settings),
                ));
            }
        }
        self.browser
            .set_zoom_preferences(id, settings.page_zoom, &settings.site_zoom);
        self.browser
            .set_other_split_limit(id, settings.split_view_limit);
        self.browser
            .share_profile_downloads(id, services.shared().downloads());
        #[cfg(feature = "ladybird-bridge")]
        if self.workers_started {
            super::shields::configure(&services);
        }
        self.represented.insert(id, services);
        if self.workers_started {
            self.wake_on_storage_results();
        }
        Some(id)
    }

    /// Lets go of the profiles this window no longer uses, so their sessions can close. A profile
    /// whose download history waits for its launch data stays until that write is queued, and a
    /// window waits while a move from or to it is pending.
    pub(super) fn retire_unused_profiles(&mut self) {
        if super::transfer::involves(self.window_id) {
            return;
        }
        let window = self.window_profile();
        let represented = &self.represented;
        let keep = |profile: ProfileId| {
            profile == window
                || self.closing_tabs.iter().any(|close| {
                    close
                        .space_edit()
                        .is_some_and(|edit| edit.profile == profile.raw())
                })
                || represented
                    .get(&profile)
                    .is_some_and(|services| services.shared().download_history_write_pending())
        };
        for profile in self.browser.retire_unused_profiles(keep) {
            self.represented.remove(&profile);
            self.represented_settings_revisions.remove(&profile);
            self.represented_shields.remove(&profile);
        }
    }

    /// Gives the engine session of every profile this window browses with its settings, through
    /// `engine`, the window's own handle. The session of a profile whose saved pages this window
    /// restored also gets back its session cookies, which those need before any view opens.
    #[cfg(feature = "ladybird-bridge")]
    pub(super) fn send_all_preferences(&self, engine: &Engine) {
        let engine = engine.in_mode(self.browser.private);
        if self.browser.private {
            send_preferences(
                &engine,
                &self.settings,
                &self.permission_store,
                &self.shared.shields,
            );
            // Private pages save to their profile's folder and block what it blocks, neither of
            // which an ordinary window may have given the engine.
            let ordinary = engine.in_mode(false);
            ordinary.send(Command::SetDownloadDirectory(
                self.engine_download_directory(),
            ));
            for kind in PermissionKind::ALL {
                let blocked = self.permission_store.default_blocked(kind);
                ordinary.send(Command::SetPermissionDefault(kind, blocked));
            }
            ordinary.send(Command::SetPermissions(self.permission_store.clone()));
            return;
        }
        let set_up = |engine: &Engine,
                      settings: &Settings,
                      permissions: &PermissionStore,
                      shields: &crate::shields::Service| {
            for &(profile, container) in &self.restored_session_profiles {
                if engine.context().profile() != profile {
                    continue;
                }
                let Some(site) = self.browser.site(profile, container) else {
                    continue;
                };
                let handle = match site.container {
                    Some(lease) => engine.in_container(&lease),
                    None => Some(engine.clone()),
                };
                if let Some(handle) = handle
                    && let Some(scope) = handle.session_scope()
                {
                    handle.send(Command::InSession(
                        scope,
                        crate::engine::SessionCommand::RestoreSessionCookies,
                    ));
                }
            }
            send_preferences(engine, settings, permissions, shields);
            engine.send(Command::SetDownloadDirectory(
                self.download_directory_with(settings),
            ));
        };
        let window_profile = self.window_profile();
        for profile in self.browser.profiles() {
            if profile == window_profile {
                set_up(
                    &engine,
                    &self.settings,
                    &self.permission_store,
                    &self.shared.shields,
                );
            } else if let Some(services) = self.represented.get(&profile) {
                let (settings, permissions) = preferences(services);
                let handle = engine.for_profile(profile, Some(services.lease()));
                let shields = &services.shared().shields;
                set_up(&handle, &settings, &permissions, shields);
            }
        }
    }

    /// Runs `send` with the settings and permissions the window's profile has now. What another
    /// window changed reaches this one's own copy later in the frame, with the redraw it needs,
    /// so a window that hands the engine its preferences before then reads them here.
    #[cfg(feature = "ladybird-bridge")]
    pub(super) fn with_shared_preferences(&mut self, send: impl FnOnce(&mut Self)) {
        let (settings, _) = self.shared.settings(self.settings.clone());
        let (permissions, _) = self.shared.permissions(self.permission_store.clone());
        let settings = std::mem::replace(&mut self.settings, settings);
        let permissions = std::mem::replace(&mut self.permission_store, permissions);
        send(self);
        self.permission_store = permissions;
        self.settings = settings;
    }

    /// Gives an engine that restarted everything [`Self::send_all_preferences`] and the start
    /// gave the one before it. Its pages open again after this. The engine itself remembers which
    /// sessions were open, so only the cookies that restored tabs still wait for are asked again.
    #[cfg(feature = "ladybird-bridge")]
    pub(super) fn set_up_restarted_engine(&mut self) {
        self.follow_space_profile();
        self.with_shared_preferences(|state| {
            if let Some(engine) = state.browser.engine() {
                state.send_all_preferences(engine);
            }
            state.sync_engine_spare_renderer();
        });
    }

    /// Has the storage of every profile this window browses with wake it once results are ready.
    pub(super) fn wake_on_storage_results(&self) {
        for (_, storage) in self.history_storages() {
            storage.set_notify(Arc::new(crate::engine::wake_all_windows));
        }
    }

    /// The storage of `profile`, which holds the history of the pages that browse with it.
    pub(super) fn profile_storage(&self, profile: ProfileId) -> Option<&Arc<Storage>> {
        match self.represented.get(&profile) {
            Some(services) => Some(services.storage()),
            None if profile == self.window_profile() => self.storage.as_ref(),
            None => None,
        }
    }

    /// The settings of `profile`: the window's, another open profile's own, or the defaults when
    /// that profile is not open here.
    pub(super) fn settings_of(&self, profile: ProfileId) -> Cow<'_, Settings> {
        match self.other_services(profile) {
            Ok(None) => Cow::Borrowed(&self.settings),
            Ok(Some(owner)) => Cow::Owned(preferences(&owner).0),
            Err(()) => Cow::Owned(Settings::default()),
        }
    }

    /// After how many hours the idle tabs of `profile` are archived, by its own settings. 0 for
    /// never, and for a profile that is not open here.
    pub(super) fn archive_hours_of(&self, profile: ProfileId) -> u16 {
        match self.other_services(profile) {
            Ok(None) => self.settings.archive_hours,
            Ok(Some(owner)) => owner
                .shared()
                .archive_hours()
                .unwrap_or_else(|| preferences(&owner).0.archive_hours),
            Err(()) => 0,
        }
    }

    /// Whether `profile` asks its search engine for suggestions. Read each frame, so it copies no
    /// settings once they are loaded.
    pub(super) fn search_suggestions_of(&self, profile: ProfileId) -> bool {
        match self.other_services(profile) {
            Ok(None) => self.settings.search_suggestions,
            Ok(Some(owner)) => owner
                .shared()
                .search_suggestions()
                .unwrap_or_else(|| preferences(&owner).0.search_suggestions),
            Err(()) => false,
        }
    }

    /// The revision of the settings of `profile`, unless they are the window's own.
    pub(super) fn other_settings_revision(&self, profile: ProfileId) -> Option<u64> {
        let owner = self.other_services(profile).ok()??;
        Some(owner.shared().settings_revision())
    }

    /// Opens `url` in a tab behind the active one, in the space on screen, browsing with `owner`.
    /// A private window has one profile, whatever `owner` says.
    pub(super) fn open_tab_as(
        &mut self,
        url: &str,
        owner: ProfileId,
    ) -> Result<TabId, crate::browser::Error> {
        if self.browser.private {
            return self.browser.open_tab(url);
        }
        if let Some(tab) = self
            .browser
            .active_tab()
            .filter(|tab| tab.container().is_some())
        {
            if owner == tab.profile() {
                return self.browser.open_tab(url);
            }
            return self.browser.open_tab_as(url, owner);
        }
        if owner == self.browser.active_profile() {
            return self.browser.open_tab(url);
        }
        let space = self.browser.active_space();
        self.browser
            .restore_tab_into(url, "", false, TabSection::Regular, space, owner)
    }

    /// The storage whose history a page of `profile` reads and changes in this window. None when
    /// that profile is not open here.
    pub(super) fn history_storage(&self, profile: ProfileId) -> Option<&Arc<Storage>> {
        if self.browser.private || profile == self.window_profile() {
            self.storage.as_ref()
        } else {
            self.represented.get(&profile).map(|owner| owner.storage())
        }
    }

    /// The storage of every profile this window browses with, its own first.
    pub(super) fn history_storages(&self) -> impl Iterator<Item = (ProfileId, &Arc<Storage>)> {
        let window = self.window_profile();
        let others = self
            .represented
            .iter()
            .filter(move |(profile, _)| **profile != window)
            .map(|(profile, services)| (*profile, services.storage()));
        self.storage
            .iter()
            .map(move |storage| (window, storage))
            .chain(others)
    }

    /// Saves `profile`'s download history once its list changed.
    pub(super) fn persist_download_history(&self, profile: ProfileId) {
        let (Some(storage), shared) = (
            self.profile_storage(profile),
            self.represented
                .get(&profile)
                .map_or(&self.shared, |services| services.shared()),
        ) else {
            return;
        };
        shared.persist_download_history(storage, || self.browser.ordinary_downloads_of(profile));
    }

    /// The settings `profile` browses with, read without opening the profile for this window.
    pub(super) fn profile_settings(&self, profile: ProfileId) -> Settings {
        if profile == self.window_profile() {
            return self.settings.clone();
        }
        self.opened_services(profile)
            .map_or_else(Settings::default, |services| preferences(&services).0)
    }

    /// The settings the spaces of `profile` search by, with every engine one of them can choose.
    pub(super) fn space_search_settings(&self, profile: ProfileId) -> Cow<'_, Settings> {
        if self.browser.private || profile == self.window_profile() {
            return self
                .shared
                .with_space_engines(Cow::Borrowed(&self.settings));
        }
        self.opened_services(profile)
            .map_or_else(Cow::default, |services| {
                let settings = Cow::Owned(preferences(&services).0);
                services.shared().with_space_engines(settings)
            })
    }

    fn opened_services(&self, profile: ProfileId) -> Option<Arc<ProfileServices>> {
        self.represented
            .get(&profile)
            .cloned()
            .or_else(|| crate::profiles::opened()?.services(profile).ok())
    }

    /// A setting that holds for the whole app, read from the default profile's settings whichever
    /// profile is on screen. Before profiles open, as in tests, the window's own settings stand in.
    /// Rendering asks for these, so it copies only what `read` returns once they are loaded.
    pub(crate) fn app_setting<T>(&self, read: impl FnOnce(&Settings) -> T) -> T {
        if self.window_profile() == ProfileId::DEFAULT {
            return read(&self.settings);
        }
        let Some(home) = self.home() else {
            return read(&Settings::default());
        };
        if home.shared().read_settings(|_| ()).is_none() {
            preferences(&home);
        }
        home.shared()
            .read_settings(read)
            .expect("the default profile's settings are loaded")
    }

    /// Saves an app-wide setting to the default profile, whichever profile is on screen.
    pub(super) fn save_app_setting(
        &mut self,
        change: SettingsChange,
        write: impl FnOnce(&mut Settings),
    ) {
        if self.window_profile() == ProfileId::DEFAULT {
            write(&mut self.settings);
            self.save_setting(change);
            return;
        }
        let Some(home) = self.home() else {
            return;
        };
        let (mut settings, _) = preferences(&home);
        write(&mut settings);
        let saved = home
            .shared()
            .save_setting(&settings, change, Some(home.storage()));
        if let Err(error) = saved {
            self.configuration_issue = Some(error);
        }
    }

    /// Saves a site zoom changed on a page of `profile`, a profile not on screen.
    pub(super) fn save_profile_site_zoom(
        &mut self,
        profile: ProfileId,
        origin: String,
        zoom: Option<u16>,
    ) {
        self.change_profile_settings(profile, |settings| {
            match zoom {
                Some(zoom) => settings.site_zoom.insert(origin.clone(), zoom),
                None => settings.site_zoom.remove(&origin),
            };
            Some(SettingsChange::SiteZoom(origin, zoom))
        });
    }

    /// Changes and saves the settings of `profile`, a profile not on screen. `change` returns what
    /// to save, or None to leave them alone. Does nothing for a profile that is not open here.
    pub(super) fn change_profile_settings(
        &mut self,
        profile: ProfileId,
        change: impl FnOnce(&mut Settings) -> Option<SettingsChange>,
    ) {
        let Some(services) = self.represented.get(&profile).cloned() else {
            return;
        };
        let (mut settings, _) = preferences(&services);
        let Some(change) = change(&mut settings) else {
            return;
        };
        let saved = services
            .shared()
            .save_setting(&settings, change, Some(services.storage()));
        if let Err(error) = saved {
            self.configuration_issue = Some(error);
        }
    }

    /// The user's lasting answer to the prompt `request_id` of the page in `id`, for the page's
    /// profile. None when the page shows no such question, and in a private window, whose answers
    /// stay in its private session.
    pub(super) fn permission_answer(
        &self,
        id: TabId,
        request_id: u64,
        state: PermissionState,
    ) -> Option<PermissionAnswer> {
        if self.browser.private {
            return None;
        }
        let page = self.browser.page(id)?;
        let prompt = page
            .permission_prompt
            .as_ref()
            .filter(|prompt| prompt.request_id == request_id && !prompt.os_denied)?;
        let site = (
            PermissionStore::origin(&prompt.origin)?,
            PermissionKind::from_key(&prompt.key)?,
        );
        let profile = page.profile();
        let (shared, storage, services) = if profile == self.window_profile() {
            let services = self._profile.clone();
            (Arc::clone(&self.shared), self.storage.clone(), services)
        } else {
            let services = Arc::clone(self.represented.get(&profile)?);
            preferences(&services);
            let storage = Some(Arc::clone(services.storage()));
            (Arc::clone(services.shared()), storage, Some(services))
        };
        Some(PermissionAnswer::new(
            profile, site, state, shared, storage, services,
        ))
    }

    /// The services of `profile` when it is not the window's, `Ok(None)` when it is. An error when
    /// that profile is not open here, so its choices are never made elsewhere.
    pub(super) fn other_services(
        &self,
        profile: ProfileId,
    ) -> Result<Option<Arc<ProfileServices>>, ()> {
        if self.browser.private || profile == self.window_profile() {
            return Ok(None);
        }
        self.represented.get(&profile).cloned().map(Some).ok_or(())
    }

    /// [`Self::other_services`] of the active page's profile.
    pub(super) fn page_owner(&self) -> Result<Option<Arc<ProfileServices>>, ()> {
        match self.browser.active_tab().map(Tab::profile) {
            Some(owner) => self.other_services(owner),
            None => Ok(None),
        }
    }

    /// Whether [`Self::as_page_owner`] has another profile standing in for the window's.
    pub(super) fn acting_as_page_owner(&self) -> bool {
        let window = self.window_profile();
        self.represented.iter().any(|(profile, services)| {
            *profile != window && Arc::ptr_eq(services.shared(), &self.shared)
        })
    }

    /// The settings and site choices of the active page's profile, which the site controls show.
    pub(crate) fn site_preferences(&self) -> (Cow<'_, Settings>, Cow<'_, PermissionStore>) {
        match self.page_owner() {
            Ok(None) => (
                Cow::Borrowed(&self.settings),
                Cow::Borrowed(&self.permission_store),
            ),
            Ok(Some(services)) => {
                let (settings, permissions) = preferences(&services);
                (Cow::Owned(settings), Cow::Owned(permissions))
            }
            Err(()) => (
                Cow::Owned(Settings::default()),
                Cow::Owned(PermissionStore::default()),
            ),
        }
    }

    /// Runs `change` with the active page's profile in place of the window's: its settings, site
    /// choices, storage and engine handle. None when that profile is not open here.
    pub(crate) fn as_page_owner<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let owner = self
            .browser
            .active_tab()
            .map_or(self.window_profile(), Tab::profile);
        self.as_profile(owner, change)
    }

    /// [`Self::as_page_owner`] for `profile`, whichever page is active.
    pub(super) fn as_profile<R>(
        &mut self,
        profile: ProfileId,
        change: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let services = match self.other_services(profile) {
            Ok(None) => return Some(change(self)),
            Ok(Some(services)) => services,
            Err(()) => return None,
        };
        let ((settings, settings_revision), (permissions, permissions_revision)) =
            revised_preferences(&services);
        let settings = std::mem::replace(&mut self.settings, settings);
        let settings_revision =
            std::mem::replace(&mut self.shared_settings_revision, settings_revision);
        let permissions = std::mem::replace(&mut self.permission_store, permissions);
        let permissions_revision =
            std::mem::replace(&mut self.shared_permissions_revision, permissions_revision);
        let storage = self.storage.replace(Arc::clone(services.storage()));
        let shared = std::mem::replace(&mut self.shared, Arc::clone(services.shared()));
        let engine = self.browser.engine_as(services.id());
        let result = change(self);
        self.browser.restore_engine(engine);
        self.shared = shared;
        self.storage = storage;
        self.shared_permissions_revision = permissions_revision;
        self.permission_store = permissions;
        self.shared_settings_revision = settings_revision;
        self.settings = settings;
        Some(result)
    }

    /// Moves the window's profile-level state to the profile of the space on screen.
    pub(super) fn follow_space_profile(&mut self) {
        if self.browser.private {
            return;
        }
        let active = self.browser.active_profile();
        if active == self.window_profile() {
            return;
        }
        if let Some(services) = self.represented.get(&active).cloned() {
            self.bind_profile(services);
        }
    }

    pub(super) fn bind_profile(&mut self, services: Arc<ProfileServices>) {
        // Fetches fill the bookmarks they were started for, which are about to change.
        self.release_bookmark_fetches();
        self.browser.cancel_fetches();
        // What went wrong with one profile's configuration can name its files.
        self.configuration_issue = None;
        let ((settings, settings_revision), (permissions, permissions_revision)) =
            revised_preferences(&services);
        let shared = Arc::clone(services.shared());
        self.browser.follow_split_limit(
            self.window_profile(),
            services.id(),
            settings.split_view_limit,
        );
        self.shared_settings_revision = settings_revision;
        self.shared_permissions_revision = permissions_revision;
        self.storage = Some(Arc::clone(services.storage()));
        self.config_file = Some(services.paths().config_file.clone());
        self.shared = shared;
        self._profile = Some(services);
        self.permission_store = permissions;
        self.prepare_chrome(&settings);
        self.settings = settings;
        self.browser.set_zoom_preferences(
            self.window_profile(),
            self.settings.page_zoom,
            &self.settings.site_zoom,
        );
        self.browser
            .set_download_directory(self.engine_download_directory());
        let has_storage = self.storage.is_some();
        self.bookmarks =
            super::bookmarks::BookmarksState::with_list(self.shared.bookmarks(has_storage));
        self.passport =
            super::passport::PassportState::with_shared(self.shared.passport(has_storage));
        self.browser
            .share_downloads(self.window_profile(), self.shared.downloads());
        // A filter list, draft or picked element belongs to the profile it was started for.
        self.close_content_blocking_dialog();
        self.filter_file_import.cancel();
        self.cancel_shields_picker();
        self.represented_shields.remove(&self.window_profile());
        self.shields.rebind();
        self.custom_content_blocker_lists.clear();
        self.shared
            .shields
            .poll(&mut self.shields, &mut self.custom_content_blocker_lists);
        self.clear_data = None;
        // So do the filters and unsaved edits of its settings.
        self.site_filter = Default::default();
        self.route_editor = Default::default();
        self.search_engine_form = Default::default();
        self.keyword_form = Default::default();
        self.memory_saver.clear_site_draft();
        self.shortcut_recorder = Default::default();
        self.settings_reset_confirm = false;
        self.sharing_editor = None;
        self.history_page.bind(self.window_profile());
        self.bind_history_page();
        self.history_revision = 0;
        self.browsing_data_size_bytes = None;
        self.suggestion_cache.take();
        self.bookmark_hint_cache.take();
        super::registry::note_window_profile(self.window_id, self.window_profile());
        #[cfg(feature = "ladybird-bridge")]
        if let Some(engine) = self.browser.profile_engine(self.window_profile()) {
            send_preferences(
                engine,
                &self.settings,
                &self.permission_store,
                &self.shared.shields,
            );
        }
    }

    /// Deletes `profile` with `delete` unless a space, tab or favourite of any window uses it,
    /// once the session file no longer names it either. The check, the save and the deletion hold
    /// the session lock, including dependencies skipped at startup. Refused while a tab moves
    /// between windows.
    pub(super) fn delete_unused_profile(
        &self,
        profile: ProfileId,
        delete: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if super::transfer::in_progress() {
            return Err(super::transfer::WAIT.into());
        }
        let shared = self.session_shared();
        let mut windows = shared.sessions();
        if !self.session_persistence_blocked() {
            windows.store(self.window_id, self.session_snapshot());
        }
        let mut users = ProfileUsers::of(windows.open(), profile);
        // A window that saves no session still opens tabs with the profiles of its spaces.
        if !self.browser.private {
            let spaces = self.browser.spaces().all().iter();
            users.spaces.extend(
                spaces
                    .filter(|space| space.profile == profile.raw())
                    .map(|space| space.name.clone()),
            );
        }
        // A page left out of the save after a history clear still holds the profile.
        for tab in self.browser.tabs() {
            if tab.profile() == profile {
                let names = if tab.section() == crate::tab::TabSection::Favourite {
                    &mut users.favourites
                } else {
                    &mut users.tabs
                };
                let name = if tab.title.is_empty() {
                    &tab.url
                } else {
                    &tab.title
                };
                names.push(name.clone());
            }
        }
        let saved = ProfileUsers::of(windows.skipped(), profile);
        users.saved = [saved.spaces, saved.tabs, saved.favourites].concat();
        users.dedup();
        if let Some(message) = users.message() {
            return Err(message);
        }
        let mut staged = windows.clone();
        staged.forget_profile(profile.raw());
        // A saved owner without its profile would keep the next launch from saving anything.
        if let Some(storage) = self.session_storage() {
            storage.commit_merged_session(&staged)?;
        }
        *windows = staged;
        delete()
    }
}

/// A profile's settings and permissions as its windows see them, read from its configuration the
/// first time anything asks.
pub(super) fn preferences(services: &ProfileServices) -> (Settings, PermissionStore) {
    let ((settings, _), (permissions, _)) = revised_preferences(services);
    (settings, permissions)
}

/// [`preferences`], each with the revision it was read at. A window that keeps a copy keeps this
/// revision: one read later can belong to a change the copy lacks, which it would then never see.
fn revised_preferences(services: &ProfileServices) -> ((Settings, u64), (PermissionStore, u64)) {
    let load = services.storage().take_config_load().and_then(Result::ok);
    let shared = services.shared();
    let settings = load
        .as_ref()
        .map_or_else(Settings::default, |load| load.settings.clone());
    let permissions = load.map_or_else(PermissionStore::default, |load| load.permissions);
    (shared.settings(settings), shared.permissions(permissions))
}

/// What keeps a profile from being deleted. Each list holds names, sorted, each once.
#[derive(Default)]
pub(crate) struct ProfileUsers {
    pub(crate) spaces: Vec<String>,
    pub(crate) tabs: Vec<String>,
    pub(crate) favourites: Vec<String>,
    /// Spaces, tabs and favourites of saved windows this launch did not open.
    pub(crate) saved: Vec<String>,
}

impl ProfileUsers {
    /// What in `windows` uses `profile`: the names of the spaces that open new tabs in it, and
    /// the titles of its tabs and of its favourites.
    fn of<'a>(windows: impl IntoIterator<Item = &'a Session>, profile: ProfileId) -> Self {
        let raw = profile.raw();
        let mut users = Self::default();
        for session in windows {
            users
                .spaces
                .extend(session.spaces_of(raw).map(str::to_owned));
            let favourites: HashSet<_> = session.favourites.iter().collect();
            let owners = session.tab_owners();
            for (index, (tab, owner)) in session.tabs.iter().zip(owners).enumerate() {
                if owner != raw {
                    continue;
                }
                let name = if tab.title.is_empty() {
                    &tab.url
                } else {
                    &tab.title
                };
                if favourites.contains(&index) {
                    users.favourites.push(name.clone());
                } else {
                    users.tabs.push(name.clone());
                }
            }
        }
        users.dedup();
        users
    }

    fn dedup(&mut self) {
        for names in [
            &mut self.spaces,
            &mut self.tabs,
            &mut self.favourites,
            &mut self.saved,
        ] {
            names.sort();
            names.dedup();
        }
    }

    /// Says what still uses the profile, or None when nothing does.
    pub(crate) fn message(&self) -> Option<String> {
        const SHOWN: usize = 3;
        let list = |label: &str, names: &[String]| {
            let mut text = names[..names.len().min(SHOWN)].join(", ");
            if names.len() > SHOWN {
                text.push_str(&format!(" and {} more", names.len() - SHOWN));
            }
            (!names.is_empty()).then(|| format!("{label}: {text}."))
        };
        let parts: Vec<String> = [
            list("Spaces", &self.spaces),
            list("Tabs", &self.tabs),
            list("Favourites", &self.favourites),
            list("Saved windows not open now", &self.saved),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| {
            format!(
                "This profile is still in use. {} Give those spaces another profile and close \
                 those tabs first.",
                parts.join(" ")
            )
        })
    }
}

/// Gives the engine session `engine` reaches the profile's download prompt, site permissions,
/// autoplay, content blocking and forced dark mode.
#[cfg(feature = "ladybird-bridge")]
pub(super) fn send_preferences(
    engine: &Engine,
    settings: &Settings,
    permissions: &PermissionStore,
    shields: &crate::shields::Service,
) {
    engine
        .in_mode(false)
        .send(Command::SetDownloadPrompt(settings.ask_download_location));
    engine.send(Command::SetPermissions(permissions.clone()));
    for kind in PermissionKind::ALL {
        if permissions.default_blocked(kind) {
            engine.send(Command::SetPermissionDefault(kind, true));
        }
    }
    let autoplay = permissions
        .autoplay_entries()
        .map(|(origin, policy)| (origin.to_owned(), policy))
        .collect();
    engine.send(Command::SetAutoplay(settings.autoplay, autoplay));
    super::shields::send_policy(engine, shields, &settings.content_blocking);
    engine.send(force_dark_command(settings));
}

pub(super) fn force_dark_command(settings: &Settings) -> Command {
    let sites = settings
        .site_force_dark
        .iter()
        .filter_map(|(host, choice)| choice.enabled().map(|enabled| (host.clone(), enabled)))
        .collect();
    Command::SetForceDark(settings.force_dark, sites)
}

/// Leaves the windows of a profile's own session file that were saved for that profile. One
/// copied from another profile or container goes, so it never browses with this profile.
/// Whether every window stayed.
#[must_use]
fn keep_owned(windows: &mut Vec<Session>, profile: ProfileId) -> bool {
    let owner = elaris_session::SessionIdentity {
        profile: profile.raw(),
        container: elaris_core::context::ContainerId::DEFAULT.raw(),
    };
    let saved = windows.len();
    windows.retain(|window| {
        let owned = window.identity() == owner;
        if !owned {
            elaris_core::log::warn!(
                "storage",
                "skipping a saved window of profile {} that belongs to {:?}",
                profile.raw(),
                window.identity()
            );
        }
        owned
    });
    windows.len() == saved
}

/// Takes the browsing of every profile whose history was cleared out of `windows` read from an
/// older session file, keeping favourites and pinned tabs on their pinned pages. A window left
/// with nothing to reopen goes.
pub(super) fn drop_cleared_history(storage: &Storage, windows: &mut Vec<elaris_session::Session>) {
    windows.retain_mut(|window| {
        let mut cleared = window.profiles();
        cleared.retain(|profile| storage.history_cleared(*profile));
        if cleared.is_empty() {
            return true;
        }
        window.clear_history(|_, owner| cleared.contains(&owner));
        window.has_restorable_tabs()
    });
}

/// Folds each other profile's own session file, from before every window's session lived in the
/// default profile's, into the first window as spaces of that profile, and into extra windows
/// past the space limit. Windows those files do not reopen at launch join `skipped` unmerged. The
/// files stay on disk, and once the merged file is saved they are read again only to offer them
/// when that file goes missing. Whether every window of every file was used: the others are still
/// folded when one was not, but the merged file must not be saved, so the original keeps the
/// window left out and the next launch tries again. The profiles it opens join `opened`, so that
/// showing their spaces next does not open them again.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn fold_profile_sessions(
    sessions: &mut Vec<elaris_session::Session>,
    skipped: &mut Vec<elaris_session::Session>,
    opened: &mut Vec<Arc<ProfileServices>>,
) -> bool {
    let mut complete = true;
    for windows in [&mut *sessions, &mut *skipped] {
        complete &= keep_owned(windows, ProfileId::DEFAULT);
    }
    let Some(host) = crate::profiles::opened() else {
        return false;
    };
    let profiles = match host.list() {
        Ok(profiles) => profiles,
        Err(error) => {
            elaris_core::log::error!("storage", "cannot list profiles to merge sessions: {error}");
            return false;
        }
    };
    let others = profiles.into_iter().filter(|profile| {
        profile.id != ProfileId::DEFAULT && profile.state == ProfileState::Active
    });
    for profile in others {
        let services = match host.services(profile.id) {
            Ok(services) => services,
            Err(error) => {
                elaris_core::log::error!(
                    "storage",
                    "cannot open the saved session of profile {}: {error}",
                    profile.id.raw()
                );
                complete = false;
                continue;
            }
        };
        opened.push(Arc::clone(&services));
        let storage = services.storage();
        if storage.ensure_session_writable().is_err() {
            complete = false;
            continue;
        }
        let mut windows = storage.take_sessions().unwrap_or_default();
        let mut closed = storage.take_skipped_windows();
        complete &= keep_owned(&mut windows, profile.id);
        complete &= keep_owned(&mut closed, profile.id);
        for window in windows {
            fold_window(sessions, window, profile.id.raw(), &profile.name);
        }
        for mut window in closed {
            window.upgrade(&profile.name);
            skipped.push(window);
        }
    }
    complete
}

/// Adds `window` to the last of `sessions` as spaces of `profile`. One that does not fit opens
/// as a window of its own, keeping its selection, active space and split.
fn fold_window(
    sessions: &mut Vec<elaris_session::Session>,
    mut window: elaris_session::Session,
    profile: u64,
    name: &str,
) {
    if let Some(last) = sessions.last_mut()
        && last.absorb(&window, profile, name)
    {
        return;
    }
    window.upgrade(name);
    sessions.push(window);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A legacy window that does not fit the first window's spaces opens as a window of its own,
    /// with its selection and no extra space.
    #[test]
    fn folding_past_the_space_limit_opens_another_window() {
        use elaris_session::{Session, SessionIdentity, SessionTab};
        let window = |urls: &[&str], active: usize| {
            let tabs = urls
                .iter()
                .map(|url| SessionTab {
                    url: (*url).into(),
                    title: String::new(),
                    favicon: None,
                    pinned_page: None,
                    custom_title: None,
                })
                .collect();
            let mut window = Session::new(tabs, active);
            window.set_identity(SessionIdentity {
                profile: 2,
                container: elaris_core::context::ContainerId::DEFAULT.raw(),
            });
            window
        };
        let mut sessions = vec![Session::new(Vec::new(), 0)];
        for index in 1..elaris_session::spaces::MAX_SPACES {
            assert!(sessions[0].absorb(&Session::new(Vec::new(), 0), 1, &index.to_string()));
        }
        assert_eq!(sessions[0].spaces.len(), elaris_session::spaces::MAX_SPACES);

        fold_window(
            &mut sessions,
            window(&["https://work.example/", "https://mail.example/"], 1),
            2,
            "Work",
        );
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[1].active_tab, 1);
        assert_eq!(sessions[1].spaces.len(), 1);
        assert_eq!(sessions[1].spaces[0].profile, Some(2));

        fold_window(
            &mut sessions,
            window(&["https://more.example/"], 0),
            2,
            "Work",
        );
        assert_eq!(sessions.len(), 2);
        let urls: Vec<_> = sessions[1]
            .tabs
            .iter()
            .map(|tab| tab.url.as_str())
            .collect();
        assert_eq!(
            urls,
            [
                "https://work.example/",
                "https://mail.example/",
                "https://more.example/"
            ]
        );
        assert_eq!(sessions[1].active_tab, 1);
    }

    #[test]
    fn a_profile_keeps_only_the_saved_windows_that_name_it() {
        let file = br#"{"format":1,"windows":[
            {"version":5,"tabs":[{"url":"https://own.example","title":""}],"active_tab":0,"identity":{"profile":2,"container":1}},
            {"version":5,"tabs":[{"url":"https://default.example","title":""}],"active_tab":0},
            {"version":5,"tabs":[{"url":"https://container.example","title":""}],"active_tab":0,"identity":{"profile":2,"container":3}}
        ]}"#;
        let windows = elaris_session::decode(file).unwrap().unwrap();
        assert_eq!(windows.len(), 3);
        let profile = crate::profiles::other_profile_id();
        let mut kept = windows.clone();
        assert!(!keep_owned(&mut kept, profile));
        assert!(keep_owned(&mut kept, profile));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].tabs[0].url, "https://own.example");
        let mut kept = windows;
        assert!(!keep_owned(&mut kept, ProfileId::DEFAULT));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].tabs[0].url, "https://default.example");
    }
}
