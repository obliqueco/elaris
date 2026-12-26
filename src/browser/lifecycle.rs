// SPDX-License-Identifier: GPL-3.0-only

//! Opening, closing, and moving tabs, including between windows.

use super::Browser;
use super::Error;

use crate::engine::{Command, Engine, ViewCommand};
use crate::tab::{ExtensionPageWait, Site, Tab, TabId, TabSection};
use elaris_core::address::url_for_address;
use elaris_core::context::ProfileId;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_session::spaces::SpaceId;
use elaris_session::{PinnedPage, Restore, Session, SessionTab};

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
    /// Whether an extension may still give `profile` its New Tab page. Only the default profile
    /// has one, whichever space it is used in.
    pub(crate) fn awaiting_extension_bindings(&self, profile: ProfileId) -> bool {
        !self.private
            && profile == ProfileId::DEFAULT
            && self.engine_error.is_none()
            && self
                .engines
                .get(&profile)
                .is_none_or(|engine| !engine.extension_bindings_ready())
    }

    /// The extension page a New Tab of the active space opens on.
    pub(crate) fn extension_new_tab(&self) -> Option<String> {
        if self
            .active_tab()
            .is_some_and(|tab| tab.container().is_some())
        {
            return None;
        }
        self.extension_new_tab_of(self.active_profile())
    }

    /// The extension page a New Tab browsing with `profile` opens on.
    pub(crate) fn extension_new_tab_of(&self, profile: ProfileId) -> Option<String> {
        self.engines
            .get(&profile)
            .filter(|_| !self.private && self.engine_error.is_none())?
            .extension_new_tab()
    }

    /// Replaces the waiting New Tab on screen with the extension's page, if its wait led to one.
    pub(crate) fn finish_initial_new_tab(&mut self) -> bool {
        let Some(url) = self.extension_new_tab_of(ProfileId::DEFAULT) else {
            return false;
        };
        let Some(tab) = self
            .active_tab()
            .filter(|tab| tab.is_fresh_default_new_tab())
        else {
            return false;
        };
        if tab.extension_page_wait == ExtensionPageWait::FirstAnswer
            && !self
                .engines
                .get(&ProfileId::DEFAULT)
                .is_some_and(Engine::first_bindings_had_new_tab)
        {
            return false;
        }
        let id = tab.id();
        self.decline_pending_install(tab);
        let mut page = Tab::new(id, url);
        page.set_space(tab.space());
        page.set_favourite_space(tab.favourite_space());
        page.set_folder(tab.folder());
        page.set_custom_title(tab.custom_title());
        page.muted = tab.muted;
        page.zoom_override = tab.zoom_override;
        *self.tab_mut(id).unwrap() = page;
        self.bump_tabs_revision();
        self.mark_session_changed();
        self.sync_engine();
        true
    }

    /// Opens a tab at the end of the list loading `address`, and makes it active if no tab is.
    pub(crate) fn open_tab(&mut self, address: &str) -> Result<TabId, Error> {
        if let Some(route) = InternalRoute::parse(address)
            && let Some(id) = self.settings_for_route(&route)
        {
            self.navigate_internal(id, route)?;
            return Ok(id);
        }
        if let Some(page) = self.active_tab().filter(|page| page.container().is_some()) {
            return self.restore_tab_into(
                address,
                "",
                false,
                TabSection::Regular,
                self.active_space,
                page.site(),
            );
        }
        self.open_tab_as(address, self.active_profile())
    }

    /// Opens `address` in a new tab of the active space, browsing with `profile`.
    pub(crate) fn open_tab_as(
        &mut self,
        address: &str,
        profile: ProfileId,
    ) -> Result<TabId, Error> {
        if address == InternalPage::NewTab.address()
            && let Some(url) = self.extension_new_tab_of(profile)
        {
            return Ok(self.insert_tab(url, profile));
        }
        let (space, section) = (self.active_space, TabSection::Regular);
        self.restore_tab_into(address, "", false, section, space, profile)
    }

    /// Opens `url` exactly as given in a new tab of the active space, browsing with `profile`.
    pub(crate) fn insert_tab(&mut self, url: String, profile: ProfileId) -> TabId {
        let owner = (self.active_space, profile.into());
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
            let space = kept.filter(|space| self.spaces.contains(*space));
            let owner = (
                space.unwrap_or(spaces[index]),
                self.site(profile, container)?,
            );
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

    /// A page for `owner`'s space and profile, with its view opening unless the load is deferred.
    fn prepare_page(
        &self,
        address: &str,
        title: &str,
        deferred_load: bool,
        owner: (SpaceId, Site),
    ) -> Result<Tab, Error> {
        let (space, site) = owner;
        let profile = site.profile;
        if let Some(route) = InternalRoute::parse(address) {
            if route.page() == Some(InternalPage::Settings)
                && self.tabs.iter().any(|tab| {
                    tab.internal.as_ref().and_then(InternalRoute::page)
                        == Some(InternalPage::Settings)
                        && self.tab_in_space(tab, space, profile)
                })
            {
                return Err(Error::Address("Settings is already open"));
            }
            let mut tab = Tab::new_internal(TabId::next(), route);
            tab.set_site(site);
            tab.set_space(space);
            return Ok(tab);
        }
        let url = url_for_address(address).map_err(Error::Address)?;
        Ok(self.web_tab(url, title.to_owned(), deferred_load, (space, site), None))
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
        self.join_source_folder(tab, self.opener_tab(source));
        if activate {
            self.activate_tab(tab);
        }
    }

    /// Opens the link the page in `source` prepared as `request` in a new tab, with that page's
    /// profile and in its space. Ladybird already parsed and authorized the navigation, so the
    /// tab takes it over instead of loading `url`, which keeps its referrer and origin. A mini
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
        let owner = (space, site);
        let tab = self.insert_tab_in(url, String::new(), false, TabSection::Regular, owner, None);
        let opener = self.opener_tab(source);
        if let Some(tab) = self.tab_mut(tab) {
            tab.engine.pending_load = None;
            tab.link_source = Some(opener);
        }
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

    /// The space a page `source` opens goes in: its tab's own, or for a favourite the one it
    /// shows in.
    pub(super) fn opener_space(&self, source: TabId) -> Option<SpaceId> {
        self.home_space(self.tab(self.opener_tab(source))?)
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
        let id = TabId::next();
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

    /// Closes the tab and activates its neighbor if it was active.
    pub(crate) fn close_tab(&mut self, id: TabId) {
        let Some(index) = self.tab_slot(id) else {
            return;
        };
        self.decline_pending_install(&self.tabs[index]);
        let tab = self.remove_tab_at(index);
        id.release();
        self.release_view(&tab);
    }

    /// A view's identity belongs to one engine session for life. Reopen the address
    /// under a fresh identity, leaving the old page's history, title, icon and storage behind.
    pub(super) fn reopen_in_profile(&mut self, index: usize, profile: ProfileId) -> TabId {
        let old = &self.tabs[index];
        self.decline_pending_install(old);
        let mut page = if let Some(route) = &old.internal {
            let mut page = Tab::new_internal(TabId::next(), route.clone());
            page.set_space(old.space());
            page.set_profile(profile);
            page.omnibox_open = old.omnibox_open;
            page
        } else {
            let mut page = self.web_tab(
                old.url.clone(),
                String::new(),
                true,
                (old.space(), profile.into()),
                None,
            );
            page.asleep = old.asleep;
            page
        };
        page.set_pinned_page(old.pinned_page().map(|pinned| PinnedPage {
            url: pinned.url.clone(),
            title: String::new(),
            favicon: None,
            landing: pinned.landing.clone(),
        }));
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

        let mut tab = self.remove_tab_at(source_index);
        tab.link_source = None;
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
            tab.lose_view(tab.handle(&destination.engines).as_ref());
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
        destination.insert_in_order(insertion, tab);
        destination.mark_session_changed();
        destination.apply_transferred_zoom(id, previous_zoom);
        destination.sync_tab_membership();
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
            && self.settings_for_route(route).is_some()
        {
            return Err(Error::Address("Settings is already open in this window"));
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

    fn remove_tab_at(&mut self, index: usize) -> Tab {
        let id = self.tabs[index].id();
        if self.selection.active() == Some(id) {
            self.reset_input();
        }
        let tab = self.take_from_order(index);
        self.sync_tab_membership();
        self.mark_session_changed();
        self.remove_from_split(id);
        if self.selection.remove(id)
            && let Some(next) = self.neighbour_in_space(index)
        {
            self.activate_tab(next);
        }
        tab
    }

    /// The tab to show after the one at `index` left the list: the next one the active space
    /// shows, else the one before. None when the space has no other tab.
    fn neighbour_in_space(&self, index: usize) -> Option<TabId> {
        let after = self.tabs.get(index..).unwrap_or_default();
        after
            .iter()
            .find(|tab| self.shows(tab))
            .or_else(|| {
                self.tabs[..index.min(self.tabs.len())]
                    .iter()
                    .rev()
                    .find(|tab| self.shows(tab))
            })
            .map(Tab::id)
    }

    /// Releases every view owned by a window that is being destroyed. The engine itself remains
    /// shared with the other live windows.
    pub(crate) fn close_window_views(&mut self) {
        self.suspend_window();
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
        self.tab_slots.take();
        self.sync_tab_membership();
        self.selection = Default::default();
        self.split = None;
        self.parked_splits.clear();
        self.mark_session_changed();
        self.promoted_visit = None;
    }
}
