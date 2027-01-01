// SPDX-License-Identifier: GPL-3.0-only

//! Loading pages in tabs, moving through their history, and zooming them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::Browser;
use super::Error;
use super::state::Zoom;
use crate::engine::{Command, TabUpdate, ViewCommand};
use crate::tab::{Tab, TabId, Trail};
use elaris_core::address::url_for_address;
use elaris_core::context::ProfileId;
use elaris_core::permissions::PermissionStore;
use elaris_session::internal::InternalRoute;

/// How long after a page's crash reloaded it that a second crash is left on its crash page.
const CRASH_RELOAD_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);
static NEXT_VIEW_RESET: AtomicU64 = AtomicU64::new(1);

/// `url` as an HTTP(S) address that carries no sign-in details, or None when it is anything else.
pub(crate) fn web_address(url: &str) -> Option<reqwest::Url> {
    let address = reqwest::Url::parse(url).ok()?;
    let safe = matches!(address.scheme(), "http" | "https")
        && address.has_host()
        && address.username().is_empty()
        && address.password().is_none()
        && !url.chars().any(char::is_control);
    safe.then_some(address)
}

impl Browser {
    /// Loads `address` in the tab.
    pub(crate) fn navigate(&mut self, id: TabId, address: &str) -> Result<(), Error> {
        if InternalRoute::parse(address).is_some() {
            return Err(Error::Address(
                "Internal pages must be opened through Elaris navigation",
            ));
        }
        let url = url_for_address(address).map_err(Error::Address)?;
        self.navigations += 1;
        if let Some(tab) = self.tab(id) {
            self.decline_pending_install(tab);
        }
        self.invalidate_find(id);
        self.exit_reader(id);
        let setup = self.view_setup();
        let slot = self.tab_slot(id).ok_or(Error::NoSuchTab(id))?;
        let tab = &mut self.tabs[slot];
        let open_view = tab.is_internal();
        if open_view {
            tab.extension_prompt = None;
            tab.extension_review = None;
            tab.internal = None;
            tab.leave_for_web();
            tab.title.clear();
            tab.surface = Default::default();
            tab.engine = Default::default();
            tab.committed_url.clear();
            tab.document_url.clear();
            if let Some(engine) = tab.handle(&self.engines) {
                setup.open(&engine.batch(), tab, None);
            }
        }
        tab.thumbnail = None;
        tab.navigated_at = std::time::Instant::now();
        tab.omnibox_navigation = None;
        tab.url.clone_from(&url);
        tab.error = None;
        let first_load = tab.engine.pending_load.is_some()
            && tab.engine.closing_for_sleep.is_none()
            && !tab.engine.restore;
        if open_view || self.engine.is_none() || first_load {
            // A tab the engine has not laid out yet loads once it has.
            tab.engine.pending_load = Some(url);
        } else {
            self.send_navigation(id, ViewCommand::Load(url));
        }
        if open_view {
            self.invalidate_tab_views();
        }
        self.bump_tabs_revision();
        if self.engine.is_none() {
            self.mark_session_changed();
        }
        Ok(())
    }

    /// Keep navigation in order until the view either survives sleep or restores its history.
    fn deferred_navigation(&mut self, id: TabId) -> Option<&mut Vec<Command>> {
        let tab = self.tab_mut(id)?;
        (tab.engine.closing_for_sleep.is_some() || tab.engine.restore)
            .then_some(&mut tab.engine.after_sleep)
    }

    pub(crate) fn send_navigation(&mut self, id: TabId, command: ViewCommand) {
        if command.invalidates_preview() {
            self.exit_reader(id);
        }
        if let Some(queue) = self.deferred_navigation(id) {
            queue.push(Command::View(id, command));
            return;
        }
        if let ViewCommand::Load(url) = &command
            && let Some(tab) = self.tab_mut(id)
        {
            tab.note_load(url);
        }
        self.send(id, command);
    }

    /// Replaces a tab with an Elaris-owned page without asking Ladybird to load its address.
    pub(crate) fn navigate_internal(
        &mut self,
        id: TabId,
        route: InternalRoute,
    ) -> Result<(), Error> {
        self.navigations += 1;
        let tab = self.tab(id).ok_or(Error::NoSuchTab(id))?;
        if let Some(existing) = self.settings_for_route(&route).filter(|other| *other != id) {
            self.activate_tab(existing);
            return self.push_internal_route(existing, route);
        }
        if !tab.is_internal() {
            self.replace_with_internal(id, route, None);
            return Ok(());
        }
        self.decline_pending_install(tab);
        self.push_internal_route(id, route)
    }

    fn push_internal_route(&mut self, id: TabId, route: InternalRoute) -> Result<(), Error> {
        let tab = self.tab_mut(id).ok_or(Error::NoSuchTab(id))?;
        tab.extension_prompt = None;
        tab.extension_review = None;
        tab.push_route(route);
        self.bump_tabs_revision();
        self.mark_session_changed();
        Ok(())
    }

    /// Swaps a website tab for an internal page, closing its view. The page extends the tab's
    /// internal trail, unless `resume` is that trail already positioned on it.
    fn replace_with_internal(&mut self, id: TabId, route: InternalRoute, resume: Option<Trail>) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        let (asleep, sleep_requested) = (tab.asleep, tab.engine.sleep_requested);
        let site = tab.site();
        let mut internal = Tab::new_internal(id, route);
        internal.set_site(site);
        match resume {
            Some(trail) => internal.resume_trail(trail),
            None => internal.continue_trail(tab.take_trail()),
        }
        internal.set_space(tab.space());
        internal.set_section(tab.section());
        internal.set_favourite_space(tab.favourite_space());
        internal.set_folder(tab.folder());
        internal.set_pinned_page(tab.pinned_page().cloned());
        internal.set_custom_title(tab.custom_title());
        internal.opener = tab.opener;
        internal.muted = tab.muted;
        internal.zoom_override = tab.zoom_override;
        *tab = internal;
        self.invalidate_tab_views();
        self.forget_view_keys(id);
        if let Some(engine) = self.tab_engine(id) {
            if !asleep {
                engine.send(Command::Close(id));
            }
            if asleep || sleep_requested {
                engine.send(Command::ForgetSleep(id));
            }
            engine.discard_tab_updates(id);
        }
        self.bump_tabs_revision();
        self.mark_session_changed();
    }

    /// Changes the internal page a tab shows without a new Back entry, for state within a page
    /// such as a filter. Does nothing for a tab that isn't showing an internal page.
    pub(crate) fn replace_internal(&mut self, id: TabId, route: InternalRoute) {
        if let Some(tab) = self.tab_mut(id).filter(|tab| tab.is_internal()) {
            tab.replace_route(route);
            self.bump_tabs_revision();
            self.mark_session_changed();
        }
    }

    /// Puts a favourite or pinned tab back on its pinned page as a fresh page, without the history
    /// or sessionStorage it built up since, as Zen does. With `sleep` the page loads only when the
    /// tab is shown; otherwise it loads now, even in the background.
    pub(crate) fn reset_to_pinned_page(&mut self, id: TabId, sleep: bool) -> Result<(), Error> {
        let tab = self.tab(id).ok_or(Error::NoSuchTab(id))?;
        let Some(page) = tab.pinned_page().cloned() else {
            return Ok(());
        };
        if let Some(route) = InternalRoute::parse(&page.url) {
            return self.navigate_internal(id, route);
        }
        self.decline_pending_install(tab);
        let engine = self.tab_engine(id);
        let setup = self.view_setup();
        let tab = self.tab_mut(id).ok_or(Error::NoSuchTab(id))?;
        let pending_view_reset = if !tab.is_internal()
            && let Some(engine) = &engine
        {
            let epoch = NEXT_VIEW_RESET.fetch_add(1, Ordering::Relaxed);
            engine.discard_tab_updates(id);
            engine.send(Command::CloseForReset(id, epoch));
            engine.send(Command::ForgetSleep(id));
            Some(epoch)
        } else {
            None
        };
        // A page pinned before its favicon arrived keeps the one the tab shows on it.
        let favicon = page
            .favicon
            .or_else(|| tab.favicon_data.clone().filter(|_| !tab.left_pinned_page()));
        // A fresh tab, so nothing the old page was doing (audio, dialogs, fullscreen, its last
        // frame) outlives it.
        let mut fresh = Tab::new(id, page.url.clone());
        fresh.set_site(tab.site());
        fresh.set_pinned_page(tab.pinned_page().cloned());
        fresh.set_custom_title(tab.custom_title());
        fresh.set_space(tab.space());
        fresh.set_section(tab.section());
        fresh.set_favourite_space(tab.favourite_space());
        fresh.set_folder(tab.folder());
        fresh.title = page.title;
        fresh.set_favicon(favicon);
        fresh.muted = tab.muted;
        fresh.zoom_override = tab.zoom_override;
        fresh.last_seen = tab.last_seen;
        fresh.pending_view_reset = pending_view_reset;
        fresh.committed_url.clear();
        fresh.document_url.clear();
        fresh.close_view(false);
        if !sleep && let Some(engine) = &engine {
            setup.open(&engine.batch(), &mut fresh, None);
        }
        *tab = fresh;
        self.invalidate_tab_views();
        self.forget_view_keys(id);
        self.bump_tabs_revision();
        self.mark_session_changed();
        Ok(())
    }

    pub(crate) fn enter_private_mode(&mut self) {
        self.private = true;
        // A handle already connected keeps its views in the mode the browser now has.
        if let Some(engine) = &mut self.engine {
            *engine = engine.in_mode(true);
        }
        for engine in self.engines.values_mut() {
            *engine = engine.in_mode(true);
        }
        for zoom in self.zoom.values_mut() {
            zoom.sites.clear();
        }
    }

    /// `profile`'s page zoom: the default and the saved sites that differ from it.
    pub(super) fn zoom_of(&self, profile: ProfileId) -> &Zoom {
        static NONE: Zoom = Zoom::NONE;
        self.zoom.get(&profile).unwrap_or(&NONE)
    }

    /// Sets `profile`'s page zoom and rezooms its pages, wherever they are.
    pub(crate) fn set_zoom_preferences(
        &mut self,
        profile: ProfileId,
        default: u16,
        saved: &BTreeMap<String, u16>,
    ) {
        let current = self.zoom_of(profile);
        if current.default == default && (self.private || &current.sites == saved) {
            return;
        }
        let zoom = self.zoom.entry(profile).or_insert(Zoom::NONE);
        let previous_default = std::mem::replace(&mut zoom.default, default);
        if !self.private {
            zoom.sites.clone_from(saved);
        }
        self.refresh_zoom(profile, previous_default);
    }

    fn refresh_zoom(&mut self, profile: ProfileId, previous_default: u16) {
        let zoom = self.zoom.get(&profile).cloned().unwrap_or(Zoom::NONE);
        for tab in self
            .tabs
            .iter_mut()
            .filter(|tab| !tab.is_internal() && tab.profile() == profile)
        {
            let previous = tab.zoom_override.unwrap_or(previous_default);
            if let Some(origin) = PermissionStore::origin(&tab.committed_url) {
                tab.zoom_override = zoom.sites.get(&origin).copied();
            }
            let now = tab.zoom_override.unwrap_or(zoom.default);
            if now != previous
                && !tab.asleep
                && tab.engine.opened
                && let Some(engine) = tab.handle(&self.engines)
            {
                engine.send(Command::View(tab.id(), ViewCommand::SetZoom(now)));
            }
        }
        if previous_default != zoom.default
            && let Some(peek) = self
                .peek
                .as_ref()
                .filter(|peek| peek.page.profile() == profile)
        {
            self.send(peek.page.id(), ViewCommand::SetZoom(zoom.default));
        }
    }

    pub(crate) fn page_zoom_target(&self) -> Option<&Tab> {
        self.active_tab()
            .filter(|tab| !tab.is_internal() && !tab.reading())
    }

    pub(crate) fn page_zoom(&self, tab: &Tab) -> u16 {
        tab.zoom_override.unwrap_or(self.default_zoom(tab))
    }

    pub(crate) fn default_zoom(&self, tab: &Tab) -> u16 {
        self.zoom_of(tab.profile()).default
    }

    /// The tab's zoom when it differs from its default. A site can be saved at the default.
    pub(crate) fn custom_zoom(&self, tab: &Tab) -> Option<u16> {
        tab.zoom_override
            .filter(|zoom| *zoom != self.default_zoom(tab))
    }

    /// Apply the new site's preference only once Ladybird confirms the navigation.
    pub(super) fn apply_committed_zoom(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let previous = self.page_zoom(tab);
        let saved = self.zoom_of(tab.profile());
        let override_zoom = PermissionStore::origin(&tab.committed_url)
            .and_then(|origin| saved.sites.get(&origin).copied());
        let zoom = override_zoom.unwrap_or(saved.default);
        if let Some(tab) = self.tab_mut(id) {
            tab.zoom_override = override_zoom;
        }
        if zoom != previous {
            self.send(id, ViewCommand::SetZoom(zoom));
        }
    }

    /// Reconcile the moved view with its new window without discarding a file page's zoom.
    pub(super) fn apply_transferred_zoom(&mut self, id: TabId, previous: u16) {
        let Some(tab) = self.tab(id).filter(|tab| !tab.is_internal()) else {
            return;
        };
        let saved = self.zoom_of(tab.profile());
        let override_zoom = match PermissionStore::origin(&tab.committed_url) {
            Some(origin) => saved.sites.get(&origin).copied(),
            None => tab.zoom_override,
        };
        let zoom = override_zoom.unwrap_or(saved.default);
        let asleep = tab.asleep;
        if let Some(tab) = self.tab_mut(id) {
            tab.zoom_override = override_zoom;
        }
        if zoom != previous && !asleep {
            self.send(id, ViewCommand::SetZoom(zoom));
        }
    }

    /// Returns a setting change, for the tab's profile, only for an ordinary HTTP(S) site.
    /// Reaching the default by any step resets the site, as a `delta` of 0 does.
    pub(crate) fn change_zoom(
        &mut self,
        id: TabId,
        delta: i16,
    ) -> Option<(ProfileId, String, Option<u16>)> {
        if let Some(tab) = self.tab_mut(id)
            && let super::reader::Reader::Open(article) = &mut tab.reader
        {
            article.resize(delta);
            return None;
        }
        let tab = self.tab(id).filter(|tab| !tab.is_internal())?;
        let current = self.page_zoom(tab);
        let profile = tab.profile();
        let default = self.zoom_of(profile).default;
        let zoom = if delta == 0 {
            default
        } else {
            current.saturating_add_signed(delta).clamp(30, 500)
        };
        if delta != 0 && zoom == current {
            return None;
        }
        let origin = PermissionStore::origin(&tab.committed_url);
        self.zoom_changed = Some(id);
        let value = (zoom != default).then_some(zoom);
        if let Some(origin) = origin {
            let sites = &mut self.zoom.entry(profile).or_insert(Zoom::NONE).sites;
            let previous = match value {
                Some(zoom) => sites.insert(origin.clone(), zoom),
                None => sites.remove(&origin),
            };
            self.refresh_zoom(profile, default);
            return (!self.private && value != previous).then_some((profile, origin, value));
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.zoom_override = value;
        }
        if zoom != current {
            self.send(id, ViewCommand::SetZoom(zoom));
        }
        None
    }

    /// The tab whose zoom changed since the last call, if any.
    pub(crate) fn take_zoom_changed(&mut self) -> Option<TabId> {
        self.zoom_changed.take()
    }

    pub(crate) fn reload_bypassing_cache(&mut self, id: TabId) {
        self.reload_page(id, ViewCommand::ReloadBypassingCache);
    }

    /// A sleeping background tab may wait indefinitely for its next layout. Keep one reload,
    /// preserving an explicit cache clear or hard reload across repeated clicks.
    fn defer_reload(queue: &mut Vec<Command>, reload: Command) {
        use Command::{ClearCacheAndReload, View};
        use ViewCommand::{Reload, ReloadBypassingCache};

        match (queue.last(), &reload) {
            (Some(ClearCacheAndReload(_)), _) | (Some(View(_, ReloadBypassingCache)), View(..)) => {
                return;
            }
            (Some(View(_, Reload | ReloadBypassingCache)), _) => {
                queue.pop();
            }
            _ => {}
        }
        queue.push(reload);
    }

    /// Clears this tab's session cache before reloading without cached resources.
    pub(crate) fn reload_clearing_cache(&mut self, id: TabId) {
        if self.tab(id).is_some_and(|tab| !tab.is_internal()) {
            self.exit_reader(id);
            self.invalidate_find(id);
            let command = Command::ClearCacheAndReload(id);
            if let Some(queue) = self.deferred_navigation(id) {
                Self::defer_reload(queue, command);
            } else if let Some(engine) = self.tab_engine(id) {
                engine.send(command);
            }
        }
    }

    pub(crate) fn view_source(&mut self, id: TabId) {
        self.send_navigation(id, ViewCommand::ViewSource);
    }

    /// Whether a page that just crashed may reload by itself: not when it already did within
    /// [`CRASH_RELOAD_COOLDOWN`], which would loop a page that crashes as it loads. Notes the
    /// reload it allows.
    pub(crate) fn allow_crash_reload(&mut self, id: TabId) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        let now = std::time::Instant::now();
        let allowed = tab
            .crash_reloaded
            .is_none_or(|last| now.saturating_duration_since(last) >= CRASH_RELOAD_COOLDOWN);
        if allowed {
            tab.crash_reloaded = Some(now);
        }
        allowed
    }

    pub(crate) fn reload(&mut self, id: TabId) {
        self.reload_page(id, ViewCommand::Reload);
    }

    fn reload_page(&mut self, id: TabId, command: ViewCommand) {
        if self.tab(id).is_some_and(|tab| !tab.is_internal()) {
            self.exit_reader(id);
            self.invalidate_find(id);
            if let Some(queue) = self.deferred_navigation(id) {
                Self::defer_reload(queue, Command::View(id, command));
                return;
            }
            self.send(id, command);
            // Show the stop mark and loading bar at once rather than waiting for the engine to
            // report the load.
            if self.engine.is_some()
                && let Some(tab) = self.tab_mut(id)
            {
                tab.update(TabUpdate::Loading(true));
                tab.load_progress.hold_until_poll();
                self.resetting_loads.insert(id);
            }
        }
    }

    pub(crate) fn stop_loading(&mut self, id: TabId) {
        self.send_navigation(id, ViewCommand::StopLoading);
    }

    /// Mutes the tab's page, or plays its sound again. A sleeping tab gets the state when it wakes.
    pub(crate) fn toggle_muted(&mut self, id: TabId) {
        let Some(tab) = self.tab_mut(id).filter(|tab| !tab.is_internal()) else {
            return;
        };
        tab.muted = !tab.muted;
        let muted = tab.muted;
        self.send(id, ViewCommand::SetMuted(muted));
    }

    pub(crate) fn traverse_to_step(&mut self, id: TabId, step: i32) {
        self.invalidate_find(id);
        self.send_navigation(id, ViewCommand::TraverseToStep(step));
    }

    fn link_source(&self, tab: &crate::tab::Tab) -> Option<TabId> {
        let source = self.tab(tab.link_source?)?;
        let shown = self.tab_in_space(source, tab.space(), self.space_profile(tab.space()));
        (!tab.is_internal() && !tab.can_go_back && shown).then_some(source.id())
    }

    pub(crate) fn can_go_back(&self, tab: &crate::tab::Tab) -> bool {
        tab.reading() || tab.can_go_back || self.link_source(tab).is_some()
    }

    pub(crate) fn take_link_back(&mut self) -> Option<(TabId, TabId)> {
        let id = self.pending_link_back.take()?;
        let tab = self.active_tab().filter(|tab| tab.id() == id)?;
        Some((id, self.link_source(tab)?))
    }

    pub(crate) fn go_back(&mut self, id: TabId) {
        if self.exit_reader(id) {
            return;
        }
        if self.tab(id).and_then(|tab| self.link_source(tab)).is_some() {
            self.pending_link_back = Some(id);
            return;
        }
        if self.step_internal(id, -1) || self.back_into_internal(id) {
            return;
        }
        self.invalidate_find(id);
        self.send_navigation(id, ViewCommand::Traverse(-1));
    }

    pub(crate) fn go_forward(&mut self, id: TabId) {
        if self.step_internal(id, 1) {
            return;
        }
        self.invalidate_find(id);
        self.send_navigation(id, ViewCommand::Traverse(1));
    }

    fn reuse_history_settings(&mut self, id: TabId, steps: isize) -> bool {
        let Some(route) = self.tab(id).and_then(|tab| tab.history_route(steps)) else {
            return false;
        };
        self.settings_for_route(route)
            .is_some_and(|other| other != id)
            && self.navigate_internal(id, route.clone()).is_ok()
    }

    /// Back or Forward on an internal page, which the engine knows nothing of. True if the tab
    /// is one, whether or not there was a page to move to. Forward past the last internal page
    /// loads the website Back left.
    fn step_internal(&mut self, id: TabId, steps: isize) -> bool {
        if self.tab(id).is_some_and(Tab::is_internal) && self.reuse_history_settings(id, steps) {
            return true;
        }
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.is_internal()) else {
            return false;
        };
        if tab.step_route(steps) {
            let declined = tab.internal
                != Some(elaris_session::internal::InternalRoute::Page(
                    elaris_session::internal::InternalPage::Extensions,
                ));
            if declined {
                if let Some(tab) = self.tab(id) {
                    self.decline_pending_install(tab);
                }
                if let Some(tab) = self.tab_mut(id) {
                    tab.extension_prompt = None;
                    tab.extension_review = None;
                }
            }
            self.bump_tabs_revision();
            self.mark_session_changed();
        } else if steps > 0
            && let Some(url) = tab.take_web_forward()
        {
            // Not Ladybird's entry: that site's session history ended when Back left it, so this
            // loads the page afresh.
            let _ = self.navigate(id, &url);
            self.mark_session_changed();
        }
        true
    }

    /// Back from the first entry of a website that follows an internal page returns to that page.
    /// The website's view closes, so Forward loads it again.
    fn back_into_internal(&mut self, id: TabId) -> bool {
        if self.tab(id).is_some_and(Tab::backs_into_internal) && self.reuse_history_settings(id, 0)
        {
            return true;
        }
        let Some(tab) = self.tab_mut(id).filter(|tab| tab.backs_into_internal()) else {
            return false;
        };
        let Some((route, trail)) = tab.return_to_internal() else {
            return false;
        };
        self.replace_with_internal(id, route, Some(trail));
        true
    }
}
