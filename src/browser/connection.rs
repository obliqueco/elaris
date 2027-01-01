// SPDX-License-Identifier: GPL-3.0-only

//! Connecting the browser to its engine, and sending commands to the engine.

use super::Browser;
use crate::engine::Engine;
use crate::engine::{Command, ViewCommand};
#[cfg(any(feature = "ladybird-bridge", test))]
use crate::tab::ExtensionPageWait;
use crate::tab::{Site, Tab, TabId};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::profiles::ProfileLease;
use elaris_session::spaces::SpaceId;
use std::borrow::Cow;
use std::cell::Cell;
use std::sync::Arc;

thread_local! {
    // Extensions can script a different tab in any window on the UI thread.
    static EXTENSION_ACTIONS: Cell<u64> = const { Cell::new(0) };
}

/// Window policy captured before borrowing the tab list. Every new or reopened page
/// receives the same initial commands, before its first viewport and load.
pub(super) struct ViewSetup {
    private: bool,
    display: elaris::engine_api::DisplayMetadata,
    /// Each profile's default page zoom.
    zoom: Vec<(ProfileId, u16)>,
    accessibility: bool,
}

impl ViewSetup {
    pub(super) fn open(
        &self,
        engine: &crate::engine::CommandBatch<'_>,
        tab: &mut Tab,
        popup: Option<(TabId, u64)>,
    ) {
        let id = tab.id();
        let surface = tab.surface.clone();
        if let Some((source, request)) = popup {
            engine.send(Command::AdoptPopup {
                source,
                request,
                tab: id,
                surface,
                display: self.display,
            });
        } else {
            engine.open(id, surface, self.private, self.display);
        }
        tab.view_opened();
        let default = self
            .zoom
            .iter()
            .find(|(profile, _)| *profile == tab.profile())
            .map_or(100, |(_, zoom)| *zoom);
        let zoom = tab.zoom_override.unwrap_or(default);
        if zoom != 100 {
            engine.send(Command::View(id, ViewCommand::SetZoom(zoom)));
        }
        if self.accessibility {
            engine.send(Command::View(id, ViewCommand::SetAccessibility(true)));
        }
        if tab.muted {
            engine.send(Command::View(id, ViewCommand::SetMuted(true)));
        }
    }
}

impl Tab {
    pub(super) fn handle<'a>(
        &self,
        engines: &'a std::collections::HashMap<ProfileId, Engine>,
    ) -> Option<Cow<'a, Engine>> {
        let engine = engines
            .get(&self.profile())
            .filter(|engine| !engine.waiting_for_shields)?;
        match self.site().container {
            Some(lease) => engine.in_container(&lease).map(Cow::Owned),
            None => Some(Cow::Borrowed(engine)),
        }
    }

    /// What gives this tab's open view its window's selection colours, unless it has them or the
    /// window has yet to draw. The caller sends it: the tab counts the view as told.
    pub(super) fn selection_colors_command(&self, colors: Option<[u32; 2]>) -> Option<Command> {
        let [light, dark] = colors.filter(|_| self.engine.opened)?;
        (self.engine.selection_colors.replace(colors) != colors).then_some(Command::View(
            self.id(),
            ViewCommand::SelectionColors { light, dark },
        ))
    }
}

impl Browser {
    pub(crate) fn profile_lease(&self, profile: ProfileId) -> Option<&Arc<ProfileLease>> {
        self.profiles
            .iter()
            .find(|(id, _)| *id == profile)?
            .1
            .as_ref()
    }

    pub(crate) fn site(&self, profile: ProfileId, container: ContainerId) -> Option<Site> {
        if container == ContainerId::DEFAULT {
            return Some(profile.into());
        }
        if self.private {
            return None;
        }
        let lease = self.profile_lease(profile)?;
        let lease = lease.in_container(container).ok()?;
        Some(Site {
            profile,
            container: Some(Arc::new(lease)),
        })
    }

    pub(super) fn view_setup(&self) -> ViewSetup {
        ViewSetup {
            private: self.private,
            display: self.display,
            zoom: self
                .zoom
                .iter()
                .map(|(profile, zoom)| (*profile, zoom.default))
                .collect(),
            accessibility: self.accessibility,
        }
    }

    /// Sets whether the engine keeps a spare renderer, one choice for the whole app, whichever
    /// profile this window shows. It goes through the default profile's application handle, the
    /// only one the engine takes it from, and never from a private window.
    pub(crate) fn set_spare_renderer(&self, keep: bool) {
        if let Some(engine) = &self.engine {
            engine
                .for_profile(ProfileId::DEFAULT, None)
                .application()
                .send(Command::SetSpareRenderer(keep));
        }
    }

    pub(crate) fn send_engine(&self, command: Command) {
        if let Some(engine) = &self.engine {
            engine.send(command);
        }
    }

    pub(crate) fn display_refresh_rate(&self) -> f64 {
        self.display.refresh_rate
    }

    #[cfg(elaris_ui = "macos")]
    pub(crate) fn display_id(&self) -> Option<u32> {
        self.display.id
    }

    /// Paces this window's pages to the display it is on: open ones change now, and later ones
    /// open at it.
    #[cfg_attr(
        not(any(elaris_ui = "macos", target_os = "linux", feature = "ladybird-bridge")),
        allow(dead_code)
    )]
    pub(crate) fn set_display(&mut self, display: elaris::engine_api::DisplayMetadata) {
        if self.display != display {
            self.display = display;
            // The engine accepts views only from their own profile's handle.
            let mut by_profile: std::collections::HashMap<ProfileId, Vec<TabId>> =
                Default::default();
            for tab in self
                .tabs
                .iter()
                .filter(|tab| tab.engine.opened)
                .chain(self.peek.as_ref().map(|peek| peek.page.as_ref()))
                .chain(self.sidebar_pages())
            {
                if tab.container().is_some() {
                    if let Some(engine) = tab.handle(&self.engines) {
                        engine.send(Command::SetDisplay(vec![tab.id()], display));
                    }
                } else {
                    by_profile.entry(tab.profile()).or_default().push(tab.id());
                }
            }
            for (profile, tabs) in by_profile {
                if let Some(engine) = self.engines.get(&profile) {
                    engine.send(Command::SetDisplay(tabs, display));
                }
            }
        }
    }

    /// Whether pages can open yet: the engine has started and this browser is connected to it.
    pub(crate) fn engine_ready(&self) -> bool {
        self.engine.is_some()
    }

    #[cfg(test)]
    pub(crate) fn connect(&mut self, engine: Engine) {
        self.connect_with_pending_profiles(engine, &[]);
    }

    /// Connect all sessions, keeping the tabs of profiles awaiting Shields in
    /// the normal view queue. A later sync opens only pages that still exist.
    #[cfg(any(feature = "ladybird-bridge", test))]
    pub(crate) fn connect_with_pending_profiles(&mut self, engine: Engine, pending: &[ProfileId]) {
        self.invalidate_tab_views();
        // Whether its views are private is the browser's own, whichever handle it was given.
        let engine = engine.in_mode(self.private).for_browser();
        if let Some(id) = self.window.id {
            engine.register_extension_window(id);
        }
        self.engine_error = None;
        self.engine_failure_revision = 0;
        let active = self.active_profile();
        // A private window reaches only its own profile.
        self.engines = self
            .profiles
            .iter()
            .filter(|(profile, _)| !self.private || *profile == active)
            .map(|(profile, lease)| (*profile, engine.for_profile(*profile, lease.clone())))
            .collect();
        for &profile in pending {
            self.defer_profile_views(profile, true);
        }
        self.engine = self.engines.get(&active).cloned();
        self.settle_extension_page_waits();
        // Ladybird creates each view with its current global appearance. Set it before creating
        // any views, so their initial surface uses the interface's scheme too.
        self.send_color_scheme();
        let visible = self.visible_tabs();
        let setup = self.view_setup();
        for tab in &mut self.tabs {
            let Some(engine) = tab.handle(&self.engines) else {
                continue;
            };
            if !tab.is_internal()
                && !tab.asleep
                && (!tab.engine.deferred_load || visible.contains(&Some(tab.id())))
            {
                setup.open(&engine.batch(), tab, None);
            }
            if tab.is_internal() || !tab.engine.opened {
                continue;
            }
            let Some(request_id) = tab.find.begin_navigation() else {
                continue;
            };
            engine.send(Command::View(
                tab.id(),
                ViewCommand::Find {
                    query: tab.find.query.clone(),
                    request_id,
                },
            ));
        }
    }

    /// The engine may have named its extension pages before this window connected, so tabs opened
    /// until then take what it names now instead of its first answer.
    #[cfg(any(feature = "ladybird-bridge", test))]
    fn settle_extension_page_waits(&mut self) {
        for index in 0..self.tabs.len() {
            let tab = &self.tabs[index];
            if tab.extension_page_wait == ExtensionPageWait::None {
                continue;
            }
            // Only the default session is started with the engine. A copy can name a page
            // here if another window already has that container open.
            if tab.default_context() && self.awaiting_extension_bindings(tab.profile()) {
                continue;
            }
            self.tabs[index].extension_page_wait = if self
                .extension_new_tab_in(tab.profile(), tab.container_id())
                .is_some()
            {
                ExtensionPageWait::Named
            } else {
                ExtensionPageWait::None
            };
        }
    }

    /// The profile `space`'s pages live in. Every space's profile is one this window registered;
    /// the default stands in only for a space the session layer never gave one.
    pub(crate) fn space_profile(&self, space: SpaceId) -> ProfileId {
        let raw = self
            .spaces
            .profile_of(space)
            .unwrap_or(ProfileId::DEFAULT.raw());
        self.profile_by_raw(raw).unwrap_or(ProfileId::DEFAULT)
    }

    /// A registered profile by the number sessions store.
    pub(crate) fn profile_by_raw(&self, raw: u64) -> Option<ProfileId> {
        self.profiles
            .iter()
            .map(|(profile, _)| *profile)
            .find(|profile| profile.raw() == raw)
    }

    pub(crate) fn active_profile(&self) -> ProfileId {
        self.space_profile(self.active_space)
    }

    /// The profiles this window's spaces may use.
    pub(crate) fn profiles(&self) -> impl Iterator<Item = ProfileId> + '_ {
        self.profiles.iter().map(|(profile, _)| *profile)
    }

    /// Lets this window's spaces use `profile`. Once connected, returns the new handle for it, so
    /// the caller can give that profile's session its settings.
    pub(crate) fn add_profile(
        &mut self,
        profile: ProfileId,
        lease: Option<Arc<ProfileLease>>,
    ) -> Option<Engine> {
        if self.private || self.profile_by_raw(profile.raw()).is_some() {
            return None;
        }
        self.profiles.push((profile, lease.clone()));
        let engine = self.engines.values().next()?.for_profile(profile, lease);
        self.engines.insert(profile, engine.clone());
        Some(engine)
    }

    /// Lets go of each profile `keep` rejects that no space, tab, peek, sidebar or running
    /// download uses, with its handle and lease. The profiles let go.
    pub(crate) fn retire_unused_profiles(
        &mut self,
        keep: impl Fn(ProfileId) -> bool,
    ) -> Vec<ProfileId> {
        let in_use = |profile: ProfileId| {
            keep(profile)
                || self
                    .spaces
                    .all()
                    .iter()
                    .any(|space| self.spaces.profile_of(space.id) == Some(profile.raw()))
                || self.tabs.iter().any(|tab| tab.profile() == profile)
                || self
                    .peek
                    .as_ref()
                    .is_some_and(|peek| peek.page.profile() == profile)
                || self.sidebar_pages().any(|page| page.profile() == profile)
                || self
                    .downloads_of(profile)
                    .visible(false)
                    .any(|item| item.status.is_active())
        };
        let retired: Vec<_> = self
            .profiles()
            .filter(|profile| !in_use(*profile))
            .collect();
        self.profiles
            .retain(|(profile, _)| !retired.contains(profile));
        for profile in &retired {
            self.engines.remove(profile);
            self.profile_downloads.remove(profile);
        }
        retired
    }

    pub(crate) fn defer_profile_views(&mut self, profile: ProfileId, defer: bool) {
        if let Some(engine) = self.engines.get_mut(&profile)
            && engine.waiting_for_shields != defer
        {
            engine.waiting_for_shields = defer;
            if !defer {
                self.invalidate_tab_views();
                self.sync_engine();
            }
        }
    }

    /// The handle that reaches `id`'s view: its own profile's.
    pub(crate) fn tab_engine(&self, id: TabId) -> Option<Engine> {
        self.page(id)?.handle(&self.engines).map(Cow::into_owned)
    }

    /// The handle that reaches `profile`'s session, once connected.
    pub(crate) fn profile_engine(&self, profile: ProfileId) -> Option<&Engine> {
        self.engines.get(&profile)
    }

    /// A connected session can receive settings before it can accept a view.
    pub(crate) fn can_open_views(&self, profile: ProfileId) -> bool {
        self.profile_engine(profile)
            .is_some_and(|engine| !engine.waiting_for_shields)
    }

    /// Makes `profile`'s handle the one commands go through, for one action on a page of that
    /// profile. Returns the handle it replaced, to put back with [`Self::restore_engine`].
    pub(crate) fn engine_as(&mut self, profile: ProfileId) -> Option<Engine> {
        let engine = self.engines.get(&profile).cloned();
        std::mem::replace(&mut self.engine, engine)
    }

    /// Puts back the handle [`Self::engine_as`] replaced.
    pub(crate) fn restore_engine(&mut self, engine: Option<Engine>) {
        self.engine = engine;
    }

    /// The active space's handle, once connected.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn engine(&self) -> Option<&Engine> {
        self.engine.as_ref()
    }

    /// Makes `profile` this window's only one, for a window opened in it before it restores or
    /// opens anything.
    pub(crate) fn start_in_profile(
        &mut self,
        profile: ProfileId,
        lease: Option<Arc<ProfileLease>>,
    ) {
        self.profiles = vec![(profile, lease)];
        self.spaces = elaris_session::spaces::Spaces::starting_in(profile.raw());
        self.active_space = self.spaces.first();
    }

    pub(crate) fn engine_error(&self) -> Option<&str> {
        self.engine_error.as_deref()
    }

    /// Records that the engine cannot run, which every tab shows.
    pub(crate) fn fail(&mut self, error: String) {
        self.close_all_sidebars();
        for tab in &mut self.tabs {
            tab.error = Some(error.clone());
            tab.forget_reader();
            tab.awaiting_close = false;
            tab.page_dialog = None;
            tab.authentication = None;
            tab.page_covered = false;
            tab.extension_prompt = None;
            tab.extension_review = None;
            tab.permission_prompt = None;
            tab.external_url = None;
            tab.passkey = None;
            tab.permissions_in_use.fill(false);
            tab.leave_fullscreen();
        }
        if let Some(peek) = &mut self.peek {
            peek.page.error = Some(error.clone());
            peek.page.authentication = None;
            peek.page.page_covered = false;
            peek.page.permission_prompt = None;
            peek.page.passkey = None;
        }
        self.engine_error = Some(error);
    }

    /// Returns whether the tab needs an asynchronous close decision from the live view.
    pub(crate) fn preflight_close(&mut self, id: TabId) -> bool {
        if self.engine.is_none() || self.engine_error.is_some() {
            return false;
        }
        let engine = self.tab_engine(id);
        let Some(tab) = self.tab_mut(id).filter(|tab| {
            !tab.is_internal() && tab.engine.opened && tab.engine.pending_load.is_none()
        }) else {
            return false;
        };
        if !std::mem::replace(&mut tab.awaiting_close, true)
            && let Some(engine) = engine
        {
            engine.send(Command::PreflightClose(id));
        }
        true
    }

    /// Asks the engine to close every page and stop, without waiting for it.
    #[cfg(test)]
    pub(crate) fn shut_down(&mut self) {
        if let Some(engine) = &self.engine {
            engine.shut_down();
        }
    }

    pub(crate) fn extension_action_generation() -> u64 {
        EXTENSION_ACTIONS.get()
    }

    fn is_extension_view(&self, tab: &Tab) -> bool {
        self.extension_sidebar
            .as_ref()
            .is_some_and(|panel| panel.page.id() == tab.id())
            || self
                .peek
                .as_ref()
                .is_some_and(|peek| peek.page.id() == tab.id() && peek.extension.is_some())
            || tab.document_url.starts_with("moz-extension://")
            || tab.url.starts_with("moz-extension://")
    }

    /// Sends `command` to the tab's view, if the tab is open and there is an engine.
    pub(crate) fn send(&self, id: TabId, command: ViewCommand) {
        if let Some(tab) = self.page(id)
            && let Some(engine) = tab.handle(&self.engines)
        {
            let input = command.invalidates_move_preflight();
            if matches!(
                command,
                ViewCommand::ExtensionShortcut(_)
                    | ViewCommand::ExtensionMenuItem(_)
                    | ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(_))
            ) || (input && self.is_extension_view(tab))
            {
                EXTENSION_ACTIONS.set(EXTENSION_ACTIONS.get().wrapping_add(1));
            } else if input {
                tab.move_preflight_intact.set(false);
            }
            if command.invalidates_preview()
                && let Some(surface) = tab.surface.current()
            {
                surface.request_preview_invalidation();
            }
            engine.send(Command::View(id, command));
        }
    }
}
