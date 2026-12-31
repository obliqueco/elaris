// SPDX-License-Identifier: GPL-3.0-only

//! Opening, closing, and moving tabs, including between windows.

use super::Browser;
use super::Error;

use crate::engine::{Command, Engine, Owner, ViewCommand};
use crate::tab::{ExtensionPageWait, Site, Tab, TabId, TabSection};
use elaris_core::address::url_for_address;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_session::spaces::SpaceId;
use elaris_session::{PinnedPage, Restore, Session, SessionTab};

pub(crate) enum RestoreTarget {
    Internal(InternalRoute),
    Web(String),
}

/// The pinned page a saved tab in `section` opens on in place of the page it last showed, when
/// its profile's settings ask for that.
fn restored_home(tab: &SessionTab, section: TabSection, restore_home: bool) -> Option<&PinnedPage> {
    tab.pinned_page
        .as_ref()
        .filter(|_| restore_home && section != TabSection::Regular)
}

/// Whether restoring all of `session` opens a web page of `profile`, whose settings say whether
/// its pinned tabs open on their pinned page.
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(crate) fn restores_web_page(session: &Session, profile: ProfileId, restore_home: bool) -> bool {
    let owners = session.tab_owners();
    let mut found = false;
    session.restore_tabs(Restore::All, |index, tab, _, section| {
        let url = restored_home(tab, section, restore_home).map_or(&tab.url, |page| &page.url);
        found |= owners[index] == profile.raw()
            && session.tab_container(index)
                == Some(elaris_core::context::ContainerId::DEFAULT.raw())
            && InternalRoute::parse(url).is_none()
            && url_for_address(url).is_ok();
        None
    });
    found
}

impl Browser {
    /// Whether the engine has yet to say which extensions can supply a New Tab page.
    pub(crate) fn awaiting_extension_bindings(&self, profile: ProfileId) -> bool {
        !self.private
            && self.engine_error.is_none()
            && self
                .engines
                .get(&profile)
                .is_none_or(|engine| !engine.extension_bindings_ready())
    }

    /// The extension page a New Tab of the active space opens on.
    pub(crate) fn extension_new_tab(&self) -> Option<String> {
        let (profile, container) = self.space_container_key(self.active_space)?;
        self.extension_new_tab_in(profile, container)
    }

    /// The extension page a New Tab of a container opens on.
    pub(crate) fn extension_new_tab_in(
        &self,
        profile: ProfileId,
        container: ContainerId,
    ) -> Option<String> {
        self.engines
            .get(&profile)
            .filter(|_| !self.private && self.engine_error.is_none())?
            .owned_by(Owner {
                profile,
                container,
                private: false,
            })
            .extension_new_tab(&self.extension_access)
    }

    /// Whether any extension may run in `tab`.
    pub(crate) fn extensions_run_in(&self, tab: &Tab) -> bool {
        self.extensions_allowed_for((tab.profile(), tab.container_id()))
    }

    pub(crate) fn extensions_allowed_for(
        &self,
        (profile, container): (ProfileId, ContainerId),
    ) -> bool {
        if self.private {
            (profile, container) == (ProfileId::DEFAULT, ContainerId::DEFAULT)
        } else {
            self.extension_access.any(profile, container)
        }
    }

    /// Drop revoked buttons immediately, even before the engine publishes its new list.
    pub(crate) fn extension_buttons<'a>(
        &'a self,
        tab: &'a Tab,
    ) -> impl Iterator<Item = &'a std::sync::Arc<crate::tab::TabExtensionButton>> {
        tab.extensions.iter().flatten().filter(move |button| {
            tab.default_context()
                || (!self.private
                    && self
                        .extension_access
                        .allows(&button.id, tab.profile(), tab.container_id()))
        })
    }

    /// Replaces the waiting New Tab on screen with the extension's page, if its wait led to one.
    pub(crate) fn finish_initial_new_tab(&mut self) -> bool {
        let Some(tab) = self.active_tab().filter(|tab| tab.is_fresh_new_tab()) else {
            return false;
        };
        let Some(url) = self.extension_new_tab_in(tab.profile(), tab.container_id()) else {
            return false;
        };
        if tab.extension_page_wait == ExtensionPageWait::FirstAnswer
            && !(tab.default_context()
                && self
                    .engines
                    .get(&ProfileId::DEFAULT)
                    .is_some_and(Engine::first_bindings_had_new_tab))
        {
            return false;
        }
        let id = tab.id();
        self.decline_pending_install(tab);
        let mut page = Tab::new(id, url);
        page.set_site(tab.site());
        page.set_space(tab.space());
        page.set_favourite_space(tab.favourite_space());
        page.set_folder(tab.folder());
        page.set_custom_title(tab.custom_title());
        page.muted = tab.muted;
        page.zoom_override = tab.zoom_override;
        *self.tab_mut(id).unwrap() = page;
        self.invalidate_tab_views();
        self.bump_tabs_revision();
        self.mark_session_changed();
        self.sync_engine();
        true
    }

    /// Opens a tab at the end of the list loading `address`, and makes it active if no tab is.
    pub(crate) fn open_tab(&mut self, address: &str) -> Result<TabId, Error> {
        if let Some(route) = InternalRoute::parse(address) {
            if let Some(id) = self.settings_for_route(&route) {
                self.navigate_internal(id, route)?;
                return Ok(id);
            }
            if !route.is_new_tab() {
                return self.open_tab_as(address, self.active_profile());
            }
        }
        let site = self.space_site(self.active_space).ok_or(Error::Address(
            "This Space’s container is unavailable. Choose another in Edit Space.",
        ))?;
        self.open_tab_as(address, site)
    }

    /// Opens a tab in the active Space with the selected container.
    pub(crate) fn open_tab_as(
        &mut self,
        address: &str,
        site: impl Into<Site>,
    ) -> Result<TabId, Error> {
        let site = site.into();
        if address == InternalPage::NewTab.address()
            && let Some(url) = self.extension_new_tab_in(site.profile, site.container_id())
        {
            return Ok(self.insert_tab(url, site));
        }
        self.restore_tab_into(
            address,
            "",
            false,
            TabSection::Regular,
            self.active_space,
            site,
        )
    }

    /// Opens `url` exactly as given in a new tab of the active space, browsing with `site`.
    pub(crate) fn insert_tab(&mut self, url: String, site: impl Into<Site>) -> TabId {
        let owner = (self.active_space, site.into());
        self.insert_tab_in(url, String::new(), false, TabSection::Regular, owner, None)
    }

    /// Restores a tab without starting a background page until it becomes active.
    #[cfg(test)]
    pub(crate) fn restore_tab(
        &mut self,
        address: &str,
        title: &str,
        deferred_load: bool,
    ) -> Result<TabId, Error> {
        self.restore_tab_in_section(address, title, deferred_load, TabSection::Regular)
    }

    /// Restores a tab into the active space, in its profile.
    #[cfg(test)]
    pub(crate) fn restore_tab_in_section(
        &mut self,
        address: &str,
        title: &str,
        deferred_load: bool,
        section: TabSection,
    ) -> Result<TabId, Error> {
        let (space, profile) = (self.active_space, self.active_profile());
        self.restore_tab_into(address, title, deferred_load, section, space, profile)
    }

    /// Append in session order so duplicate Settings pages see earlier tabs. Rebuild
    /// sidebar order and membership once, after every successful page is in. Each tab keeps the
    /// profile it was saved with, and is left out if this window cannot open that profile. Pins
    /// of the `restore_home` profiles open on their pinned page.
    pub(crate) fn restore_session_tabs(
        &mut self,
        session: &Session,
        mode: Restore,
        restore_home: &[ProfileId],
    ) -> Vec<Option<TabId>> {
        let start = self.tabs.len();
        if matches!(mode, Restore::All) {
            self.tabs.reserve(session.tabs.len());
        }
        let spaces = self.restored_spaces(session);
        let owners = session.tab_owners();
        let kept_favourites = session.kept_favourites();
        let restored = session.restore_tabs(mode, |index, saved, deferred, section| {
            let profile = self.profile_by_raw(owners[index])?;
            let container =
                elaris_core::context::ContainerId::from_raw(session.tab_container(index)?)?;
            let kept = kept_favourites.get(&index).copied();
            // Shared favourites aren't listed under a Space. Check singleton pages in a
            // Space that shows this favourite, even when the first has another profile.
            let saved_space = spaces[index];
            let space = if let Some(space) = kept.filter(|space| self.spaces.contains(*space)) {
                space
            } else if section == TabSection::Favourite && self.space_profile(saved_space) != profile
            {
                self.last_space_of(profile).unwrap_or(saved_space)
            } else {
                saved_space
            };
            let owner = (space, self.site(profile, container)?);
            let home = restore_home.contains(&profile);
            let mut tab = self.saved_page(saved, deferred, section, owner, home)?;
            tab.set_favourite_space(kept);
            let id = tab.id();
            self.insert_in_order(self.tabs.len(), tab);
            Some(id)
        });
        if start < self.tabs.len() {
            let first = self.tabs[start..]
                .iter()
                .find(|tab| self.home_space(tab).is_some())
                .map(Tab::id);
            self.resort();
            self.sync_tab_membership();
            self.mark_session_changed();
            if let Some(first) = first.filter(|_| self.selection.active().is_none()) {
                self.set_active(first);
            }
        }
        restored
    }

    /// Restores a saved tab into `section`. Favourites and pinned tabs keep their pinned page,
    /// and open on it instead when the settings ask.
    fn saved_page(
        &self,
        tab: &SessionTab,
        deferred: bool,
        section: TabSection,
        owner: (SpaceId, Site),
        restore_home: bool,
    ) -> Option<Tab> {
        let pinned = (section != TabSection::Regular).then(|| {
            tab.pinned_page.clone().unwrap_or_else(|| PinnedPage {
                url: tab.url.clone(),
                title: tab.title.clone(),
                favicon: tab.favicon.clone(),
                landing: None,
            })
        });
        let (url, title, favicon) = match restored_home(tab, section, restore_home) {
            Some(page) => (&page.url, &page.title, &page.favicon),
            None => (&tab.url, &tab.title, &tab.favicon),
        };
        let mut page = self.prepare_page(url, title, deferred, owner).ok()?;
        page.set_favicon(favicon.clone());
        page.set_pinned_page(pinned);
        page.set_section(section);
        page.set_custom_title(tab.custom_title.as_deref());
        Some(page)
    }

    pub(crate) fn restore_target(
        &self,
        address: &str,
        space: SpaceId,
        profile: ProfileId,
    ) -> Result<RestoreTarget, &'static str> {
        if let Some(route) = InternalRoute::parse(address) {
            if route.page() == Some(InternalPage::Settings)
                && self.tabs.iter().any(|tab| {
                    tab.internal.as_ref().and_then(InternalRoute::page)
                        == Some(InternalPage::Settings)
                        && self.tab_in_space(tab, space, profile)
                })
            {
                return Err("Settings is already open");
            }
            return Ok(RestoreTarget::Internal(route));
        }
        url_for_address(address).map(RestoreTarget::Web)
    }

    /// A page for `owner`'s space and profile, with its view opening unless the load is deferred.
    fn prepare_page(
        &self,
        address: &str,
        title: &str,
        deferred_load: bool,
        owner: (SpaceId, Site),
    ) -> Result<Tab, Error> {
        let (space, site) = owner;
        match self
            .restore_target(address, space, site.profile)
            .map_err(Error::Address)?
        {
            RestoreTarget::Internal(route) => {
                let mut tab = Tab::new_internal(TabId::next_in(self.window.id), route);
                tab.engine.deferred_load = deferred_load;
                tab.set_site(site);
                tab.set_space(space);
                Ok(tab)
            }
            RestoreTarget::Web(url) => {
                Ok(self.web_tab(url, title.to_owned(), deferred_load, (space, site), None))
            }
        }
    }

    /// Restores a saved tab straight into `space`, browsing with `profile`, which for a favourite
    /// is its own rather than its space's.
    pub(crate) fn restore_tab_into(
        &mut self,
        address: &str,
        title: &str,
        deferred_load: bool,
        section: TabSection,
        space: SpaceId,
        profile: impl Into<Site>,
    ) -> Result<TabId, Error> {
        let tab = self.prepare_page(address, title, deferred_load, (space, profile.into()))?;
        Ok(self.insert_page_in(tab, section, space))
    }

    /// A popup belongs where its opener does, which may not be the space on screen, and browses
    /// with the opener's profile.
    pub(crate) fn insert_popup(&mut self, source: TabId, request: u64, activate: bool) {
        let Some(site) = self.page(source).map(Tab::site) else {
            return;
        };
        self.adopt_popup(source, request, activate, site);
    }

    pub(crate) fn adopt_popup(&mut self, source: TabId, request: u64, activate: bool, site: Site) {
        let space = self.opener_space(source).unwrap_or(self.active_space);
        let tab = self.insert_tab_in(
            "about:blank".into(),
            String::new(),
            false,
            TabSection::Regular,
            (space, site),
            Some((source, request)),
        );
        let opener = self.opener_tab(source);
        if let Some(tab) = self.tab_mut(tab) {
            tab.opener = Some(opener);
        }
        self.join_source_folder(tab, opener);
        if activate {
            self.activate_tab(tab);
        }
    }

    /// Opens the link the page in `source` prepared as `request` in a new tab, with that page's
    /// profile and in its space. Ladybird already parsed and authorized the navigation, so the
    /// tab takes it over instead of loading `url`, which keeps its referrer and origin. A new
    /// window has not got the source, and opens the tab in its own space and profile.
    pub(crate) fn insert_prepared(
        &mut self,
        source: TabId,
        url: String,
        request: u64,
        activate: bool,
    ) -> Option<TabId> {
        let site = self.page(source)?.site();
        Some(self.adopt_prepared(source, url, request, activate, site))
    }

    pub(crate) fn adopt_prepared(
        &mut self,
        source: TabId,
        url: String,
        request: u64,
        activate: bool,
        site: Site,
    ) -> TabId {
        let space = self.opener_space(source).unwrap_or(self.active_space);
        let opener = self.opener_tab(source);
        let mut page = self.web_tab(url, String::new(), false, (space, site), None);
        // Inserting the first tab can sync views as focus leaves the sidebar.
        page.engine.pending_load = None;
        page.link_source = Some(opener);
        page.opener = Some(opener);
        let tab = self.insert_page_in(page, TabSection::Regular, space);
        self.send(tab, ViewCommand::LoadPrepared { source, request });
        self.join_source_folder(tab, opener);
        if activate {
            self.activate_tab(tab);
        }
        tab
    }

    /// The tab a page `source` belongs to: the one a Peek page opened from, else itself.
    pub(super) fn opener_tab(&self, source: TabId) -> TabId {
        self.peek
            .as_ref()
            .filter(|peek| peek.page.id() == source)
            .map_or(source, |peek| peek.source)
    }

    /// A tab opens links in its home space. A visible sidebar follows the active space.
    pub(super) fn opener_space(&self, source: TabId) -> Option<SpaceId> {
        if let Some(tab) = self.tab(self.opener_tab(source)) {
            return self.home_space(tab);
        }
        self.shown_sidebar()
            .filter(|panel| panel.page.id() == source)
            .map(|_| self.active_space)
    }

    /// Opens a page tab in `space`, browsing with `profile`.
    pub(super) fn insert_tab_in(
        &mut self,
        url: String,
        title: String,
        deferred_load: bool,
        section: TabSection,
        owner: (SpaceId, Site),
        popup: Option<(TabId, u64)>,
    ) -> TabId {
        let space = owner.0;
        let tab = self.web_tab(url, title, deferred_load, owner, popup);
        self.insert_page_in(tab, section, space)
    }

    /// A page of `owner`'s space and profile, whose view opens now unless its load is deferred.
    fn web_tab(
        &self,
        url: String,
        title: String,
        deferred_load: bool,
        (space, site): (SpaceId, Site),
        popup: Option<(TabId, u64)>,
    ) -> Tab {
        let id = TabId::next_in(self.window.id);
        let mut tab = Tab::new(id, url);
        tab.set_site(site);
        tab.set_space(space);
        if let Some((source, _)) = popup {
            tab.engine.pending_load = None;
            id.set_opener(source);
        }
        tab.title = title;
        tab.engine.deferred_load = deferred_load;
        tab.error.clone_from(&self.engine_error);
        if !deferred_load && let Some(engine) = tab.handle(&self.engines) {
            self.view_setup().open(&engine.batch(), &mut tab, popup);
        }
        tab
    }

    pub(super) fn insert_page_in(
        &mut self,
        mut tab: Tab,
        section: TabSection,
        space: SpaceId,
    ) -> TabId {
        let id = tab.id();
        tab.set_section(section);
        tab.set_space(space);
        let space = if section == TabSection::Favourite {
            self.keep_favourite_in(&mut tab, space).unwrap_or(space)
        } else {
            space
        };
        let index = self.block_end(section, space, tab.profile());
        self.insert_in_order(index, tab);
        if self.folders.is_empty() {
            self.append_root_tab(id, section, space);
            self.bump_tab_membership_revision();
        } else {
            self.sync_tab_membership();
        }
        self.mark_session_changed();
        if self.selection.active().is_none() && self.tab(id).is_some_and(|tab| self.shows(tab)) {
            self.set_active(id);
        }
        id
    }

    /// Opens another tab at the same address as `id`, in its space and profile. A favourite's
    /// copy goes where pages it opens do.
    pub(crate) fn duplicate_tab(&mut self, id: TabId) -> Option<TabId> {
        let source = self.tab(id)?;
        let (url, profile) = (source.url.clone(), source.site());
        let space = self.opener_space(id)?;
        let tab = self
            .restore_tab_into(&url, "", false, TabSection::Regular, space, profile)
            .ok()?;
        self.join_source_folder(tab, id);
        Some(tab)
    }

    pub(super) fn decline_pending_install(&self, tab: &Tab) {
        if !tab.is_internal() || self.extension_engine(tab.id()).is_none() {
            return;
        }
        let Some(review) = &tab.extension_review else {
            return;
        };
        for prompt in tab
            .extension_prompt
            .iter()
            .chain(&review.prompts)
            .filter(|prompt| prompt.kind == elaris::ladybird::ExtensionPromptKind::Install)
        {
            self.manage_extensions(
                tab.id(),
                crate::engine::ExtensionTarget::Visit(review.visit),
                elaris::ladybird::ExtensionManagement::Answer(prompt.token, false),
            );
        }
    }

    /// Closes the tab. If it was active, shows the tab it was opened from when that was the last
    /// one used before it, else its neighbour.
    pub(crate) fn close_tab(&mut self, id: TabId) {
        self.close_tab_showing(id, self.opener_to_show(id));
    }

    /// Closes one of several tabs closing together, which shows a neighbour if it was active.
    pub(crate) fn close_tab_of_several(&mut self, id: TabId) {
        self.close_tab_showing(id, None);
    }

    fn close_tab_showing(&mut self, id: TabId, next: Option<TabId>) {
        let Some(index) = self.tab_slot(id) else {
            return;
        };
        self.decline_pending_install(&self.tabs[index]);
        let tab = self.remove_tab_at(index, next, Self::can_follow_close);
        id.release();
        self.release_view(&tab);
    }

    /// A view's identity belongs to one engine session for life. Reopen under a fresh identity.
    pub(super) fn reopen_in_site(&mut self, index: usize, space: SpaceId, site: Site) -> TabId {
        let old = &self.tabs[index];
        self.decline_pending_install(old);
        let moving = old.section() == TabSection::Favourite && old.profile() != site.profile;
        let mut page = if moving {
            // Navigation changes the URL before the previous page's title and icon are replaced.
            let pin = old.pinned_page().expect("checked favourite");
            let mut page = self
                .prepare_page(&pin.url, &pin.title, true, (space, site))
                .expect("checked favourite destination");
            page.set_favicon(pin.favicon.clone());
            self.keep_favourite_in(&mut page, space);
            page
        } else if let Some(route) = &old.internal {
            let mut page = Tab::new_internal(TabId::next_in(self.window.id), route.clone());
            page.set_space(old.space());
            page.set_site(site);
            page.omnibox_open = old.omnibox_open;
            page
        } else {
            let mut page = self.web_tab(
                old.url.clone(),
                String::new(),
                true,
                (old.space(), site),
                None,
            );
            page.asleep = old.asleep;
            page
        };
        if !moving {
            page.set_favourite_space(old.favourite_space());
            page.set_pinned_page(old.pinned_page().map(|pinned| PinnedPage {
                url: pinned.url.clone(),
                title: String::new(),
                favicon: None,
                landing: pinned.landing.clone(),
            }));
        }
        page.set_section(old.section());
        page.set_folder(old.folder());
        page.set_custom_title(old.custom_title());
        page.muted = old.muted;
        page.last_seen = old.last_seen;
        let id = page.id();
        let old = self.replace_in_order(index, page);
        self.forget_view_keys(old.id());
        old.id().release();
        self.release_view(&old);
        if let Some(engine) = old.handle(&self.engines) {
            engine.discard_tab_updates(old.id());
        }
        id
    }

    /// Closes the view `tab` has in the engine, or drops the history kept for it asleep.
    fn release_view(&self, tab: &Tab) {
        if !tab.is_internal()
            && let Some(engine) = tab.handle(&self.engines)
        {
            if !tab.asleep && tab.engine.opened {
                engine.send(Command::Close(tab.id()));
            }
            if tab.asleep || tab.engine.sleep_requested {
                engine.send(Command::ForgetSleep(tab.id()));
            }
        }
    }

    /// Moves the existing tab and its pixel stream between browsers on the UI thread, and shows
    /// it in `destination`. Both browsers must be connected to the same runtime if the tab has a
    /// live view.
    pub(crate) fn transfer_tab(
        &mut self,
        destination: &mut Self,
        id: TabId,
        section: TabSection,
        index: usize,
    ) -> Result<(), Error> {
        self.hand_over_tab(destination, id, section, index)?;
        destination.activate_tab(id);
        Ok(())
    }

    /// [`Self::transfer_tab`] without showing the tab in `destination`, so a sleeping or
    /// deferred page stays that way.
    pub(crate) fn hand_over_tab(
        &mut self,
        destination: &mut Self,
        id: TabId,
        section: TabSection,
        index: usize,
    ) -> Result<(), Error> {
        let source_index = self.tab_slot(id).ok_or(Error::NoSuchTab(id))?;
        destination.prepare_transfer(
            id,
            section,
            index,
            self,
            self.tabs[source_index].is_internal(),
        )?;
        // A tab arriving from another window joins no folder: the tree puts it at the root,
        // past the folder holding the tab before it.
        let insertion = section.range(destination.shown_tabs(), Tab::section).start + index;

        let mut tab = self.remove_tab_at(source_index, None, Self::shows);
        tab.link_source = None;
        tab.opener = None;
        let previous_zoom = self.page_zoom(&tab);
        if tab.engine.focused {
            if let Some(engine) = tab.handle(&self.engines) {
                engine.send(Command::View(id, ViewCommand::Focus(false)));
            }
            tab.engine.focused = false;
        }
        // Only one of the windows has noticed that the engine restarted. Either the tab's view went
        // with the old engine, or the destination is about to open every view it holds again.
        if let (Some(from), Some(to)) = (&self.engine, &destination.engine)
            && from.generation() != to.generation()
        {
            self.release_view(&tab);
            tab.lose_view(tab.handle(&destination.engines).as_deref());
        }
        if destination.display != self.display
            && !tab.is_internal()
            && let Some(engine) = tab.handle(&destination.engines)
        {
            engine.send(Command::SetDisplay(vec![id], destination.display));
        }
        tab.set_section(section);
        tab.set_space(destination.active_space);
        if section == TabSection::Favourite {
            destination.keep_favourite_in(&mut tab, destination.active_space);
        }
        tab.set_folder(None);
        let sync_accessibility = (self.accessibility || destination.accessibility)
            && tab.engine.opened
            && !tab.is_internal();
        tab.accessibility = None;
        destination.download_prompts_pending |= !tab.engine.download_prompts.is_empty();
        destination.insert_in_order(insertion, tab);
        id.set_window(destination.window.id);
        // A reply already queued may have woken only the previous window.
        if destination.window.id.is_some() {
            crate::engine::wake_for_tab(Some(id));
        }
        if sync_accessibility {
            destination.send(id, ViewCommand::SetAccessibility(destination.accessibility));
        }
        destination.mark_session_changed();
        destination.apply_transferred_zoom(id, previous_zoom);
        destination.sync_tab_membership();
        Ok(())
    }

    /// Check singleton pages before previewing a move and again when adopting the live tab.
    pub(crate) fn check_transfer_page(&self, page: InternalPage) -> Result<(), Error> {
        if page == InternalPage::Settings && self.internal_tab(page).is_some() {
            return Err(Error::Address("Settings is already open in this window"));
        }
        Ok(())
    }

    pub(crate) fn prepare_transfer(
        &mut self,
        id: TabId,
        section: TabSection,
        index: usize,
        source: &Self,
        internal: bool,
    ) -> Result<(), Error> {
        if self.private != source.private {
            return Err(Error::Address(
                "Tabs cannot move between private and ordinary windows",
            ));
        }
        if index > self.section_tabs(section).count() {
            return Err(Error::InvalidSectionIndex(index));
        }
        if self.tab(id).is_some() {
            return Err(Error::Address("The destination already owns this tab"));
        }
        if internal
            && let Some(route) = source.tab(id).and_then(|tab| tab.internal.as_ref())
            && let Some(page) = route.page()
        {
            self.check_transfer_page(page)?;
        }
        let compatible = match (&source.engine, &self.engine) {
            (Some(source), Some(target)) => source.same_runtime(target),
            (None, None) => true,
            _ => false,
        };
        if !internal && !compatible {
            return Err(Error::Address(
                "The destination uses a different web engine",
            ));
        }
        self.tabs.reserve(1);
        Ok(())
    }

    /// The tab that opened `id`, to show once `id` closes. Only while the active space shows it
    /// and no other tab was used between the two, so a tab visited later never jumps back.
    fn opener_to_show(&self, id: TabId) -> Option<TabId> {
        if self.selection.active() != Some(id) {
            return None;
        }
        let opener = self.tab(self.tab(id)?.opener?)?;
        let used_last = self.selection.recent_index(opener.id()) == Some(1);
        (used_last && self.can_follow_close(opener)).then_some(opener.id())
    }

    /// Takes the tab out of the list. If it was active, shows the rest of its split, focused on
    /// `next` when that is a pane, else `next` alone, else its neighbour.
    fn remove_tab_at(
        &mut self,
        index: usize,
        next: Option<TabId>,
        wanted: impl Fn(&Self, &Tab) -> bool,
    ) -> Tab {
        let id = self.tabs[index].id();
        if self.selection.active() == Some(id) {
            self.reset_input();
        }
        let tab = self.take_from_order(index);
        self.sync_tab_membership();
        self.mark_session_changed();
        self.remove_from_split_showing(id, next);
        if self.selection.remove(id)
            && let Some(next) = next.or_else(|| self.neighbour_in_space(index, wanted))
        {
            self.activate_tab(next);
        }
        tab
    }

    /// The next eligible tab in the active space after the tab at `index` left, else the previous.
    fn neighbour_in_space(
        &self,
        index: usize,
        wanted: impl Fn(&Self, &Tab) -> bool,
    ) -> Option<TabId> {
        let (before, after) = self.tabs.split_at(index);
        after
            .iter()
            .chain(before.iter().rev())
            .find(|tab| wanted(self, tab))
            .map(Tab::id)
    }

    /// Releases every view owned by a window that is being destroyed. The engine itself remains
    /// shared with the other live windows.
    pub(crate) fn close_window_views(&mut self) {
        self.hide_window_views(true);
        self.close_all_sidebars();
        self.dismiss_peek();
        self.cancel_fetches();
        for tab in &self.tabs {
            self.decline_pending_install(tab);
            let id = tab.id();
            if !tab.is_internal()
                && let Some(engine) = tab.handle(&self.engines)
            {
                engine.discard_tab_updates(id);
                if !tab.asleep && tab.engine.opened {
                    engine.send(Command::Close(id));
                }
                if tab.asleep || tab.engine.sleep_requested {
                    engine.send(Command::ForgetSleep(id));
                }
            }
            id.release();
        }
        self.tabs.clear();
        self.invalidate_tab_views();
        self.resetting_loads.clear();
        self.tab_slots.take();
        self.sync_tab_membership();
        self.selection = Default::default();
        self.split = None;
        self.parked_splits.clear();
        self.mark_session_changed();
        self.promoted_visit = None;
    }
}
