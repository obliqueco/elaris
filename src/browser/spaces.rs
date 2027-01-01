// SPDX-License-Identifier: GPL-3.0-only

//! A window's spaces: which tabs each holds, which is on screen, and switching, creating and
//! deleting them.
//!
//! Every tab stays in the one list the engine and the session read, in the order favourites,
//! pinned, regular, and within a section space by space. What people see and navigate is the
//! active space's tabs plus the favourites of its profile, which every space of that profile
//! shares, or only those kept in the space while favourites are separate. The active space's
//! folder roots live in `folder_roots`; the others park until their space comes on screen.

use std::collections::HashMap;

use elaris_core::context::{ContainerId, ProfileId};
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_session::spaces::{SpaceId, SpaceTheme, Spaces};

use super::folders::Node;
use super::lifecycle::RestoreTarget;
use super::{Browser, Error};
use crate::tab::{Site, Tab, TabId, TabSection};

pub(crate) fn opens_in_containers(url: &str) -> bool {
    url == InternalPage::NewTab.address() || super::web_address(url).is_some()
}

pub(crate) enum SpaceTarget {
    Existing(Site),
    NewProfile,
}

impl SpaceTarget {
    fn replaces(&self, tab: &Tab, reselecting: bool) -> bool {
        if let Self::Existing(site) = self
            && site.key() == (tab.profile(), tab.container_id())
        {
            return false;
        }
        let plain = match self {
            Self::NewProfile => true,
            Self::Existing(site) => site.container.is_none() && site.profile != tab.profile(),
        };
        (!reselecting && plain && tab.container().is_none())
            || (opens_in_containers(&tab.url)
                && tab
                    .pinned_page()
                    .is_none_or(|page| opens_in_containers(&page.url)))
    }
}

/// What a space keeps while another is on screen.
#[derive(Default)]
pub(super) struct SpaceMemory {
    /// The tab it showed when it was left, which it shows again when still shown in that space.
    pub(super) last_tab: Option<TabId>,
}

impl Browser {
    pub(crate) fn spaces(&self) -> &Spaces {
        &self.spaces
    }

    pub(crate) fn publish_spaces(
        &mut self,
        catalog: &mut elaris_session::SpaceCatalog,
        previous: Option<&Spaces>,
    ) {
        catalog.publish(&mut self.spaces, previous, self.active_space);
    }

    pub(crate) fn refresh_space_definitions(&mut self) {
        if self.catalog.refresh(&mut self.spaces, |raw| {
            self.profiles.iter().any(|(id, _)| id.raw() == raw)
        }) {
            self.engine = self.engines.get(&self.active_profile()).cloned();
            self.favourites_moved();
            self.trim_splits();
        }
    }

    pub(crate) fn add_saved_space(
        &mut self,
        space: elaris_session::spaces::Space,
    ) -> Option<SpaceId> {
        if self.private || self.profile_by_raw(space.profile).is_none() {
            return None;
        }
        let id = self.spaces.add_saved(space)?;
        self.mark_session_changed();
        Some(id)
    }

    pub(crate) fn active_space(&self) -> SpaceId {
        self.active_space
    }

    /// The favourites and the active space's tabs, which the list keeps together at its start:
    /// favourites, then pinned, then regular, as the sidebar shows them.
    pub(crate) fn shown_tabs(&self) -> &[Tab] {
        let (active, profile) = (self.active_space, self.active_profile());
        &self.tabs[..self
            .tabs
            .partition_point(|tab| self.tab_in_space(tab, active, profile))]
    }

    /// Whether `tab` is on screen with the active space: one of its tabs, or a favourite it
    /// shows.
    pub(crate) fn shows(&self, tab: &Tab) -> bool {
        self.tab_in_space(tab, self.active_space, self.active_profile())
    }

    /// Whether `tab` shows while `space`, of `profile`, is on screen.
    pub(crate) fn tab_in_space(&self, tab: &Tab, space: SpaceId, profile: ProfileId) -> bool {
        if tab.section() == TabSection::Favourite {
            tab.profile() == profile
                && (!self.separate_favourites || tab.favourite_space() == Some(space))
        } else {
            tab.space() == space
        }
    }

    /// Shows each favourite in its own space only, or in every space of its profile. Either way
    /// every favourite stays, and remembers its space. Whether that changed.
    pub(crate) fn set_separate_favourites(&mut self, separate: bool) -> bool {
        if self.private || self.separate_favourites == separate {
            return false;
        }
        self.separate_favourites = separate;
        self.favourites_moved();
        true
    }

    pub(crate) fn separate_favourites(&self) -> bool {
        self.separate_favourites
    }

    /// The space `tab` shows in as a favourite: its own while favourites are separate, else the
    /// last of its profile on screen. None when no space has its profile.
    pub(crate) fn favourite_home(&self, tab: &Tab) -> Option<SpaceId> {
        let kept = tab
            .favourite_space()
            .filter(|_| self.separate_favourites)
            .filter(|space| self.space_has_profile(*space, tab.profile()));
        kept.or_else(|| self.last_space_of(tab.profile()))
    }

    /// The space showing `tab` needs on screen: its own, or a favourite's [`Self::favourite_home`].
    /// None for a favourite of a profile no space has, which stays hidden until one does.
    pub(crate) fn home_space(&self, tab: &Tab) -> Option<SpaceId> {
        if tab.section() == TabSection::Favourite {
            self.favourite_home(tab)
        } else {
            Some(tab.space())
        }
    }

    /// Whether `space` is one of the window's and browses with `profile`, as keeping one of that
    /// profile's favourites in it needs.
    pub(crate) fn space_has_profile(&self, space: SpaceId, profile: ProfileId) -> bool {
        self.spaces.contains(space) && self.space_profile(space) == profile
    }

    /// Keeps the favourite `tab` in `space`, or in the last space of its profile when `space`
    /// has another. Only while favourites are separate: sharing them places none. The space it
    /// is kept in.
    pub(super) fn keep_favourite_in(&self, tab: &mut Tab, space: SpaceId) -> Option<SpaceId> {
        tab.set_favourite_space(self.separate_favourites.then_some(space));
        let home = self.separate_favourites.then(|| self.favourite_home(tab))?;
        tab.set_favourite_space(home);
        home
    }

    /// While favourites are separate, moves each whose space is gone or has another profile to
    /// the last space of its own. A favourite no space can show, or a shared one, remembers its
    /// space for when that takes the favourite's profile again.
    fn settle_favourites(&mut self) {
        for at in 0..self.tabs.len() {
            let tab = &self.tabs[at];
            if tab.section() != TabSection::Favourite {
                continue;
            }
            let home = self
                .separate_favourites
                .then(|| self.favourite_home(tab))
                .flatten();
            let space = home.or_else(|| {
                tab.favourite_space()
                    .filter(|space| self.spaces.contains(*space))
            });
            self.tabs[at].set_favourite_space(space);
        }
    }

    /// Brings the list, the split and the selection in line after favourites came on or went
    /// off screen without the active space changing.
    pub(crate) fn favourites_moved(&mut self) {
        self.resort();
        self.park_hidden_split();
        self.reconcile_visible_selection();
        self.bump_tab_membership_revision();
        self.mark_session_changed();
    }

    /// The tabs of the active space and the favourites, in sidebar order.
    pub(crate) fn space_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.shown_tabs().iter()
    }

    /// How many pinned and regular tabs `space` holds.
    pub(crate) fn space_tab_count(&self, space: SpaceId) -> usize {
        self.tabs
            .iter()
            .filter(|tab| tab.section() != TabSection::Favourite && tab.space() == space)
            .count()
    }

    /// Where a tab of `profile` entering `section` in `space` goes in the flat list: after that
    /// space's tabs of the section and everything ordered before them. For a favourite `space`
    /// is the one it is kept in.
    pub(super) fn block_end(
        &self,
        section: TabSection,
        space: SpaceId,
        profile: ProfileId,
    ) -> usize {
        let active = self.active_profile();
        let wanted = self.order_key(section, Some(space), profile, active);
        self.tabs
            .partition_point(|tab| self.tab_order_key(tab, active) <= wanted)
    }

    fn tab_order_key(&self, tab: &Tab, active: ProfileId) -> (u8, usize, TabSection) {
        let space = if tab.section() == TabSection::Favourite {
            tab.favourite_space()
        } else {
            Some(tab.space())
        };
        self.order_key(tab.section(), space, tab.profile(), active)
    }

    /// Where the flat list puts a tab: the favourites on screen first, then the active space,
    /// then the others in switcher order, each pinned before regular, then the other favourites.
    fn order_key(
        &self,
        section: TabSection,
        space: Option<SpaceId>,
        profile: ProfileId,
        active: ProfileId,
    ) -> (u8, usize, TabSection) {
        if section == TabSection::Favourite {
            let shown = profile == active
                && (!self.separate_favourites || space == Some(self.active_space));
            return (if shown { 0 } else { 2 }, 0, section);
        }
        let rank = if space == Some(self.active_space) {
            0
        } else {
            1 + space
                .and_then(|space| self.spaces.index_of(space))
                .unwrap_or(0)
        };
        (1, rank, section)
    }

    /// Puts the flat list back in order after the active space or a profile changed. Within a
    /// space and section the order is the sidebar's, which a stable sort keeps.
    pub(super) fn resort(&mut self) {
        self.settle_favourites();
        let active = self.active_profile();
        let mut order: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| (self.tab_order_key(tab, active), tab.id(), tab.folder()))
            .collect();
        order.sort_by_key(|(key, ..)| *key);
        self.apply_tab_order(order.into_iter().map(|(_, id, folder)| (id, folder)));
    }

    /// Brings `id`'s roots on screen and parks the active space's, with no tab chosen.
    pub(crate) fn enter_space(&mut self, id: SpaceId) {
        if id == self.active_space {
            return;
        }
        if let Some(tab) = self.active_tab().filter(|tab| self.shows(tab)).map(Tab::id) {
            self.space_memory
                .entry(self.active_space)
                .or_default()
                .last_tab = Some(tab);
        }
        self.reset_input();
        self.park_split();
        self.dismiss_peek();
        let arriving = self.parked_roots.remove(&id).unwrap_or_default();
        let leaving = std::mem::replace(&mut self.folder_roots, arriving);
        self.parked_roots.insert(self.active_space, leaving);
        self.visited_spaces
            .retain(|space| *space != self.active_space);
        self.visited_spaces.push(self.active_space);
        self.active_space = id;
        if !self.engines.is_empty() {
            self.engine = self.engines.get(&self.active_profile()).cloned();
        }
        self.resort();
        self.bump_tab_membership_revision();
        self.mark_session_changed();
    }

    /// Puts `id` on screen, showing the tab it showed when it was left, else its first, else
    /// the blank page. Whether the space changed.
    pub(crate) fn focus_space(&mut self, id: SpaceId) -> bool {
        if id == self.active_space || !self.spaces.contains(id) {
            return false;
        }
        self.enter_space(id);
        match self.tab_to_show(id) {
            Some(tab) => self.activate_tab(tab),
            None => self.show_no_tab(),
        }
        true
    }

    /// The tab space `id` showed when it was left, if it still shows in that space.
    pub(crate) fn remembered_tab(&self, id: SpaceId) -> Option<TabId> {
        self.space_memory
            .get(&id)
            .and_then(|memory| memory.last_tab)
            .filter(|tab| {
                self.tab(*tab)
                    .is_some_and(|tab| self.tab_in_space(tab, id, self.space_profile(id)))
            })
    }

    /// The tab going to space `id` shows: the one it showed when it was left, else its first,
    /// else a favourite of its own.
    pub(crate) fn tab_to_show(&self, id: SpaceId) -> Option<TabId> {
        self.remembered_tab(id).or_else(|| {
            let profile = self.space_profile(id);
            let first = |section| {
                self.tabs
                    .iter()
                    .find(|tab| tab.section() == section && self.tab_in_space(tab, id, profile))
            };
            first(TabSection::Pinned)
                .or_else(|| first(TabSection::Regular))
                .or_else(|| first(TabSection::Favourite).filter(|_| self.separate_favourites))
                .map(Tab::id)
        })
    }

    pub(crate) fn remember_space_tab(&mut self, space: SpaceId, tab: TabId) {
        if self.spaces.contains(space)
            && self
                .tab(tab)
                .is_some_and(|t| self.tab_in_space(t, space, self.space_profile(space)))
        {
            self.space_memory.entry(space).or_default().last_tab = Some(tab);
        }
    }

    /// Makes sure `tab`'s space is on screen, as showing it needs.
    pub(super) fn reveal_space_of(&mut self, tab: TabId) {
        let Some(tab) = self.tab(tab).filter(|tab| !self.shows(tab)) else {
            return;
        };
        if let Some(space) = self.home_space(tab) {
            self.enter_space(space);
        }
    }

    /// The space of `profile` most recently on screen, else its first in switcher order.
    pub(crate) fn last_space_of(&self, profile: ProfileId) -> Option<SpaceId> {
        let of_profile = |space: &SpaceId| self.space_profile(*space) == profile;
        Some(self.active_space)
            .filter(of_profile)
            .or_else(|| self.visited_spaces.iter().rev().copied().find(of_profile))
            .or_else(|| {
                self.spaces
                    .all()
                    .iter()
                    .map(|space| space.id)
                    .find(of_profile)
            })
    }

    /// The favourites on screen with `space` that no other space would show once it is deleted.
    pub(crate) fn favourites_stranded_by(&self, space: SpaceId) -> Vec<TabId> {
        let current = self.space_profile(space);
        if self
            .spaces
            .all()
            .iter()
            .any(|other| other.id != space && self.space_profile(other.id) == current)
        {
            return Vec::new();
        }
        self.tabs
            .iter()
            .filter(|tab| tab.section() == TabSection::Favourite && tab.profile() == current)
            .map(Tab::id)
            .collect()
    }

    /// A shared favourite will appear alongside the tabs of every Space using this profile.
    pub(crate) fn shares_favourite(&self, tab: &Tab, to: SpaceId, profile: ProfileId) -> bool {
        if self.separate_favourites || tab.section() == TabSection::Favourite {
            self.tab_in_space(tab, to, profile)
        } else {
            self.space_has_profile(tab.space(), profile)
        }
    }

    /// Check the whole batch before changing focus or releasing any views. The caller also
    /// checks saved Settings pages against their profiles' restore preferences.
    pub(crate) fn check_favourite_move(
        &self,
        to: SpaceId,
        favourites: &[TabId],
    ) -> Result<(Site, bool), &'static str> {
        let site = self
            .space_site(to)
            .ok_or("This container is unavailable.")?;
        let target = SpaceTarget::Existing(site.clone());
        let mut settings = false;
        for &id in favourites {
            let tab = self.tab(id).ok_or("The favourites changed. Try again.")?;
            if !target.replaces(tab, false) {
                return Err("Some favourites can’t open in this container.");
            }
            let pin = tab
                .pinned_page()
                .ok_or("This favourite has no pinned page.")?;
            match self.restore_target(&pin.url, to, site.profile)? {
                RestoreTarget::Web(url) if url != pin.url => {
                    return Err("This favourite can’t reopen at its pinned address.");
                }
                RestoreTarget::Internal(route) if route.page() == Some(InternalPage::Settings) => {
                    if settings
                        || self.tabs.iter().any(|tab| {
                            tab.internal.as_ref().and_then(InternalRoute::page)
                                == Some(InternalPage::Settings)
                                && self.shares_favourite(tab, to, site.profile)
                        })
                    {
                        return Err("Only one Settings tab can open in a Space.");
                    }
                    settings = true;
                }
                _ => {}
            }
        }
        Ok((site, settings))
    }

    /// Reopen the favourites only `space` shows on their pinned pages in its successor.
    pub(crate) fn move_stranded_favourites(
        &mut self,
        space: SpaceId,
    ) -> Option<HashMap<TabId, TabId>> {
        let to = self.space_successor(space)?;
        let favourites = self.favourites_stranded_by(space);
        if favourites.is_empty() {
            return Some(HashMap::new());
        }
        let (site, _) = self.check_favourite_move(to, &favourites).ok()?;
        if self.active_space == space {
            self.focus_space(to);
        }
        // Switching Spaces reorders the tabs.
        let targets = favourites
            .into_iter()
            .map(|id| (self.tab_slot(id).expect("checked favourite"), id))
            .collect();
        let copies = self.replace_tab_sites(to, site, targets);
        self.favourites_moved();
        Some(copies)
    }

    /// Adds a space whose pages live in `profile`, which must be one this window registered.
    pub(crate) fn create_space(
        &mut self,
        name: &str,
        color: Option<String>,
        search_engine: Option<String>,
        profile: ProfileId,
    ) -> Option<SpaceId> {
        if self.private || self.profile_by_raw(profile.raw()).is_none() {
            return None;
        }
        let id = self
            .spaces
            .create(name, color, search_engine, profile.raw())?;
        self.mark_session_changed();
        Some(id)
    }

    pub(crate) fn rename_space(&mut self, id: SpaceId, name: &str) {
        if self.spaces.rename(id, name) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn import_space(
        &mut self,
        profile: ProfileId,
        key: String,
        name: &str,
    ) -> Option<SpaceId> {
        if let Some(space) = self.spaces.all().iter().find(|space| {
            space.profile == profile.raw() && space.import_source.as_ref() == Some(&key)
        }) {
            return Some(space.id);
        }
        let id = self.create_space(name, None, None, profile)?;
        self.spaces.set_import_source(id, key);
        Some(id)
    }

    pub(crate) fn set_space_search_engine(&mut self, id: SpaceId, engine: Option<String>) {
        if self.spaces.set_search_engine(id, engine) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn set_space_container(&mut self, id: SpaceId, container: Option<u64>) {
        if !self.private && self.spaces.set_default_container(id, container) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn space_site(&self, id: SpaceId) -> Option<Site> {
        let (profile, container) = self.space_container_key(id)?;
        self.site(profile, container)
    }

    /// Comparing containers must not acquire a storage lease or open a tab.
    pub(crate) fn space_container_key(&self, id: SpaceId) -> Option<(ProfileId, ContainerId)> {
        let space = self.spaces.get(id)?;
        let profile = self.profile_by_raw(space.profile)?;
        let container = space
            .default_container
            .and_then(ContainerId::from_raw)
            .unwrap_or(ContainerId::DEFAULT);
        Some((profile, container))
    }

    #[cfg(test)]
    pub(crate) fn space_container(&self) -> Option<ContainerId> {
        self.spaces
            .get(self.active_space)?
            .default_container
            .and_then(ContainerId::from_raw)
    }

    pub(crate) fn set_space_icon(&mut self, id: SpaceId, icon: Option<String>) {
        if self.spaces.set_icon(id, icon) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn set_space_color(&mut self, id: SpaceId, color: Option<String>) {
        if self.spaces.set_color(id, color) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn clear_space_accent(&mut self, id: SpaceId) {
        if self.spaces.clear_accent(id) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn set_space_theme(&mut self, id: SpaceId, theme: Option<SpaceTheme>) {
        if self.spaces.set_theme(id, theme) {
            self.mark_session_changed();
        }
    }

    pub(crate) fn move_space(&mut self, id: SpaceId, index: usize) {
        if self.spaces.move_to(id, index) {
            self.relayout();
            self.bump_tab_membership_revision();
            self.mark_session_changed();
        }
    }

    /// Prefer another Space with the same container, including when another window deleted it.
    pub(crate) fn space_successor(&self, id: SpaceId) -> Option<SpaceId> {
        let space = self.spaces.get(id)?;
        self.spaces
            .all()
            .iter()
            .find(|other| {
                other.id != id
                    && other.profile == space.profile
                    && other.default_container.unwrap_or(1) == space.default_container.unwrap_or(1)
            })
            .map(|other| other.id)
            .or_else(|| self.spaces.neighbour(id, -1))
            .or_else(|| self.spaces.neighbour(id, 1))
    }

    /// Move the remaining tabs, folders and splits together. The last Space stays.
    pub(crate) fn delete_space(&mut self, id: SpaceId) -> Option<SpaceId> {
        self.delete_space_after_moves(id, &[])
    }

    /// A blank successor may still remember a sleeping pin. Only choose among arrivals,
    /// preferring the deleted Space's selection, then its pins and regular tabs in sidebar order.
    fn arriving_tab(&self, from: SpaceId, moved_favourites: &[TabId]) -> Option<TabId> {
        let last = self
            .space_memory
            .get(&from)
            .and_then(|memory| memory.last_tab);
        let profile = self.active_profile();
        let arriving = self.tabs.iter().filter(|tab| match tab.section() {
            TabSection::Favourite => {
                self.separate_favourites
                    && tab.favourite_space() == Some(from)
                    && tab.profile() == profile
            }
            _ => tab.space() == from,
        });
        let reopened = moved_favourites
            .iter()
            .filter_map(|&id| self.tab(id))
            .filter(|tab| self.shows(tab));
        arriving
            .chain(reopened)
            .min_by_key(|tab| {
                let favourite = tab.section() == TabSection::Favourite;
                (Some(tab.id()) != last, favourite)
            })
            .map(Tab::id)
    }

    /// Stranded favourites reopen in the successor before the remaining tabs move.
    pub(crate) fn delete_space_after_moves(
        &mut self,
        id: SpaceId,
        moved_favourites: &[TabId],
    ) -> Option<SpaceId> {
        let target = self.space_successor(id)?;
        if self.active_space == id {
            self.focus_space(target);
        }
        let incoming = if self.active_space == target && self.active_tab().is_none() {
            self.arriving_tab(id, moved_favourites)
        } else {
            None
        };
        let leaving = self.parked_roots.remove(&id).unwrap_or_default();
        let arriving = if target == self.active_space {
            &mut self.folder_roots
        } else {
            self.parked_roots.entry(target).or_default()
        };
        for (into, from) in arriving.iter_mut().zip(leaving) {
            into.extend(from);
        }
        for tab in &mut self.tabs {
            if tab.space() == id {
                tab.set_space(target);
            }
            if tab.favourite_space() == Some(id) {
                tab.set_favourite_space(Some(target));
            }
        }
        self.spaces.remove(id);
        self.space_memory.remove(&id);
        self.visited_spaces.retain(|space| *space != id);
        self.relayout();
        self.trim_splits();
        if let Some(tab) = incoming {
            self.activate_tab(tab);
        }
        self.bump_tab_membership_revision();
        self.mark_session_changed();
        Some(target)
    }

    /// Moves a pinned or regular tab to the end of its section in `space`, out of any folder.
    /// Whether it moved. The tab shown stays shown unless it was the active space's: then the
    /// space shows its neighbour.
    pub(crate) fn move_tab_to_space(&mut self, id: TabId, space: SpaceId) -> bool {
        let Some(tab) = self.tab(id) else {
            return false;
        };
        let section = tab.section();
        if section == TabSection::Favourite || tab.space() == space || !self.spaces.contains(space)
        {
            return false;
        }
        // Removing the active pane may already have selected its replacement.
        self.remove_from_split(id);
        let was_shown = self.selection.active() == Some(id);
        if was_shown {
            self.reset_input();
        }
        let neighbour = was_shown
            .then(|| self.neighbour_outside_split(id, |tab| self.shows(tab)))
            .flatten();
        let at = self.tab_slot(id).unwrap_or(0);
        let mut tab = self.take_from_order(at);
        tab.set_space(space);
        tab.set_folder(None);
        let end = self.block_end(section, space, tab.profile());
        self.insert_in_order(end, tab);
        self.relayout();
        self.bump_tab_membership_revision();
        self.mark_session_changed();
        if was_shown && space != self.active_space {
            match neighbour {
                Some(next) => self.activate_tab(next),
                None => self.show_no_tab(),
            }
        }
        true
    }

    /// Moves `ids`, in that order, as [`Self::move_tab_to_space`] does, each with the tabs it is
    /// split with. A split arrives put away with its panes and proportions, without its
    /// favourites, which stay. One wider than `space` allows refuses the whole move. When the tab
    /// shown is one of them, a tab that stays takes its place first, so no other tab on its way
    /// out is shown, and `space` opens on the tab shown unless it remembers one of its own.
    /// Whether anything moved.
    pub(crate) fn move_tabs_to_space(
        &mut self,
        ids: &[TabId],
        space: SpaceId,
    ) -> Result<bool, Error> {
        let moving = self.moving_to_space(ids, space);
        let arriving: Vec<_> = self
            .splits()
            .filter(|split| split.tabs().any(|tab| moving.contains(&tab)))
            .filter_map(|split| {
                split
                    .tabs()
                    .filter(|tab| !moving.contains(tab))
                    .try_fold(split.compacted(None)?, |split, tab| {
                        split.compacted(Some(tab))
                    })
            })
            .collect();
        let limit = self.profile_split_limit(self.space_profile(space));
        if arriving.iter().any(|split| split.pane_count > limit) {
            return Err(Error::SplitTooWide(limit));
        }
        if let Some(active) = self.selection.active().filter(|id| moving.contains(id)) {
            let panes = self.split_members(active);
            let at = panes.iter().position(|id| *id == active).unwrap_or(0);
            let next = panes[at..]
                .iter()
                .chain(panes[..at].iter().rev())
                .copied()
                .find(|id| !moving.contains(id) && self.tab(*id).is_some_and(|tab| self.shows(tab)))
                .or_else(|| {
                    self.neighbour_outside_split(active, |tab| !moving.contains(&tab.id()))
                });
            if self.remembered_tab(space).is_none() {
                self.space_memory.entry(space).or_default().last_tab = Some(active);
            }
            // An empty pane would take the tab shown next.
            self.park_split();
            match next {
                Some(next) => self.activate_tab(next),
                None => self.show_no_tab(),
            }
        }
        let mut moved = false;
        for id in moving {
            moved |= self.move_tab_to_space(id, space);
        }
        self.parked_splits.extend(arriving);
        Ok(moved)
    }

    /// The tabs that moving `ids` to `space` takes along: those not there yet, each followed by
    /// the rest of its split in tab order. Favourites stay.
    fn moving_to_space(&self, ids: &[TabId], space: SpaceId) -> Vec<TabId> {
        let mut moving = Vec::with_capacity(ids.len());
        if !self.spaces.contains(space) {
            return moving;
        }
        for &id in ids {
            let mut members = self.split_members(id);
            members.retain(|id| {
                !moving.contains(id)
                    && self.tab(*id).is_some_and(|tab| {
                        tab.section() != TabSection::Favourite && tab.space() != space
                    })
            });
            members.sort_by_key(|id| self.tab_slot(*id));
            moving.extend(members);
        }
        moving
    }

    pub(crate) fn differs_from_space(&self, tab: &Tab) -> bool {
        // A favourite may be visible in several Spaces with different containers.
        let space = if tab.section() == TabSection::Favourite {
            self.active_space()
        } else {
            tab.space()
        };
        self.space_container_key(space) != Some((tab.profile(), tab.container_id()))
    }

    pub(crate) fn space_tab_targets(
        &self,
        space: SpaceId,
        target: &SpaceTarget,
    ) -> impl Iterator<Item = (usize, TabId)> {
        let reselecting = matches!(target, SpaceTarget::Existing(site)
            if self.space_container_key(space) == Some(site.key()));
        self.tabs
            .iter()
            .enumerate()
            .filter(move |(_, tab)| tab.space() == space && tab.section() != TabSection::Favourite)
            .filter(move |(_, tab)| target.replaces(tab, reselecting))
            .map(|(index, tab)| (index, tab.id()))
    }

    /// Applies an approved profile edit, keeping the layout, including off-screen splits.
    pub(crate) fn reopen_space_tabs(
        &mut self,
        space: SpaceId,
        site: impl Into<Site>,
        approved: &[TabId],
    ) -> Option<HashMap<TabId, TabId>> {
        let site = site.into();
        let profile = site.profile;
        let targets: Vec<_> = self
            .space_tab_targets(space, &SpaceTarget::Existing(site.clone()))
            .collect();
        if self.private
            || !self.spaces.contains(space)
            || self.profile_by_raw(profile.raw()).is_none()
            || !targets.iter().map(|(_, id)| id).eq(approved)
        {
            return None;
        }
        Some(self.replace_tab_sites(space, site, targets))
    }

    pub(crate) fn reload_as_space(
        &mut self,
        id: TabId,
        space: SpaceId,
        site: Site,
    ) -> Option<HashMap<TabId, TabId>> {
        let index = self.tab_slot(id)?;
        let tab = &self.tabs[index];
        if self.private
            || self.space_container_key(space) != Some(site.key())
            || !self.tab_in_space(tab, space, site.profile)
            || !SpaceTarget::Existing(site.clone()).replaces(tab, false)
        {
            return None;
        }
        Some(self.replace_tab_sites(space, site, vec![(index, id)]))
    }

    fn replace_tab_sites(
        &mut self,
        space: SpaceId,
        site: Site,
        targets: Vec<(usize, TabId)>,
    ) -> HashMap<TabId, TabId> {
        let profile = site.profile;
        if space == self.active_space {
            self.dismiss_peek();
            self.reset_input();
        }
        let mut copies = HashMap::with_capacity(targets.len());
        for (index, old) in targets {
            copies.insert(old, self.reopen_in_site(index, space, site.clone()));
        }
        let rebind = |id: &mut TabId| {
            if let Some(&copy) = copies.get(id) {
                *id = copy;
            }
        };
        self.selection.rebind(&copies);
        for memory in self.space_memory.values_mut() {
            if let Some(id) = &mut memory.last_tab {
                rebind(id);
            }
        }
        let roots = self
            .folder_roots
            .iter_mut()
            .chain(self.parked_roots.values_mut().flatten());
        for nodes in roots.chain(self.folders.iter_mut().map(|folder| &mut folder.children)) {
            for node in nodes {
                if let Node::Tab(id) = node {
                    rebind(id);
                }
            }
        }
        for folder in &mut self.folders {
            folder.peeking.iter_mut().for_each(rebind);
        }
        let adding = self
            .added_pane
            .iter_mut()
            .flat_map(|(before, after)| [before, after]);
        for split in self
            .split
            .iter_mut()
            .chain(&mut self.parked_splits)
            .chain(adding)
        {
            split.panes.iter_mut().flatten().for_each(rebind);
        }
        if self.space_profile(space) == profile {
            self.bump_tab_membership_revision();
            self.mark_session_changed();
        } else {
            self.set_space_profile(space, profile);
        }
        self.sync_engine();
        copies
    }

    /// Sets the default profile and applies its pane limit. The editor reopens pages first.
    pub(crate) fn set_space_profile(&mut self, space: SpaceId, profile: ProfileId) {
        if self.private
            || self.profile_by_raw(profile.raw()).is_none()
            || self.space_profile(space) == profile
        {
            return;
        }
        self.spaces.set_profile(space, profile.raw());
        if space == self.active_space {
            self.engine = self.engines.get(&profile).cloned();
        }
        self.favourites_moved();
        self.trim_splits();
    }

    /// Shows another tab when the active one is not on screen with the active space.
    pub(crate) fn reconcile_visible_selection(&mut self) {
        if self
            .selection
            .active()
            .and_then(|tab| self.tab(tab))
            .is_some_and(|tab| !self.shows(tab))
        {
            let first = self.shown_tabs().first().map(Tab::id);
            match first {
                Some(tab) => self.activate_tab(tab),
                None => self.show_no_tab(),
            }
        }
    }

    /// Replaces the window's spaces with those of a restored session, with `active` on screen.
    /// Only for a window with no tabs yet.
    pub(crate) fn restore_spaces(&mut self, spaces: Spaces, active: SpaceId) {
        if self.private {
            return;
        }
        self.active_space = if spaces.contains(active) {
            active
        } else {
            spaces.first()
        };
        self.spaces = spaces;
        self.parked_roots.clear();
        self.space_memory.clear();
        self.visited_spaces.clear();
        self.folder_roots = Default::default();
    }

    /// The space each saved tab goes in, by session index: the first that lists it, as in
    /// `Session::space_of`, without searching the session once for every tab.
    pub(super) fn restored_spaces(&self, session: &elaris_session::Session) -> Vec<SpaceId> {
        let first = self.spaces.first();
        let mut spaces = vec![first; session.tabs.len()];
        for space in session.spaces.iter().rev() {
            let id = if self.spaces.contains(space.id) {
                space.id
            } else {
                first
            };
            for &index in &space.tabs {
                if let Some(slot) = spaces.get_mut(index) {
                    *slot = id;
                }
            }
        }
        spaces
    }

    /// The nodes of the pinned or regular root of `space`, wherever it is kept.
    pub(crate) fn space_root(&self, section: TabSection, space: SpaceId) -> &[Node] {
        if space == self.active_space {
            return self.section_root(section);
        }
        let index = match section {
            TabSection::Pinned => 0,
            TabSection::Regular => 1,
            TabSection::Favourite => return &[],
        };
        self.parked_roots
            .get(&space)
            .map_or(&[], |roots| &roots[index])
    }
}

impl Browser {
    /// The space `folder` sits in.
    pub(crate) fn folder_space(&self, folder: crate::tab::FolderId) -> SpaceId {
        let holds = |nodes: &[Node]| {
            nodes
                .iter()
                .any(|node| self.node_holds_folder(*node, folder))
        };
        self.spaces
            .all()
            .iter()
            .find(|space| {
                [TabSection::Pinned, TabSection::Regular]
                    .into_iter()
                    .any(|section| holds(self.space_root(section, space.id)))
            })
            .map_or_else(|| self.spaces.first(), |space| space.id)
    }

    fn node_holds_folder(&self, node: Node, folder: crate::tab::FolderId) -> bool {
        match node {
            Node::Tab(_) => false,
            Node::Folder(id) => {
                id == folder
                    || self.folder(id).is_some_and(|inner| {
                        inner
                            .children
                            .iter()
                            .any(|child| self.node_holds_folder(*child, folder))
                    })
            }
        }
    }
}
