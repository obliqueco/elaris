// SPDX-License-Identifier: GPL-3.0-only

//! Delete only what the user confirmed. Session writes must reach disk before site data goes.

use super::{AppState, space_actions::SpaceConfirm, tabs::CloseAction};
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::theme;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::profiles::ProfileState;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_session::spaces::{Space, SpaceId};
use elaris_ui::{AppHandle, Tx};
use std::time::{Duration, Instant};

pub(super) const ERASE_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const ERASE_RETRY: Duration = Duration::from_millis(50);

const CHANGED: &str = "The Space or its tabs changed. Review them and try again.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EraseRefusal {
    Protected,
    Space,
    Window,
    SavedWindow,
    Download,
    OtherContainers,
    Transfer,
    Busy,
    Unavailable,
    ProfileUsers(String),
    Failed(String),
}

impl From<std::io::Error> for EraseRefusal {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::WouldBlock => Self::Busy,
            _ => Self::Failed(error.to_string()),
        }
    }
}

impl std::fmt::Display for EraseRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Protected => "The original container cannot be erased.",
            Self::Space => "Another Space still uses this data.",
            Self::Window => "A window still uses this container.",
            Self::SavedWindow => "A saved window still uses this container.",
            Self::Download => "Finish the downloads that use this container first.",
            Self::OtherContainers => "Delete the other containers that share this data first.",
            Self::Transfer => super::transfer::WAIT,
            Self::Busy => "This container is still in use. Try again in a moment.",
            Self::Unavailable => "This container is unavailable.",
            Self::ProfileUsers(message) | Self::Failed(message) => message,
        })
    }
}

/// A confirmation must not itself hold a lease that prevents the erase.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SiteId {
    pub(super) profile: ProfileId,
    pub(super) container: ContainerId,
}

impl SiteId {
    fn whole_profile(self) -> bool {
        self.container == ContainerId::DEFAULT
    }

    fn includes(self, profile: u64, container: u64) -> bool {
        self.profile.raw() == profile && (self.whole_profile() || self.container.raw() == container)
    }

    fn of(state: &AppState, space: SpaceId) -> Option<Self> {
        let site = state.browser.space_site(space)?;
        Some(Self {
            profile: site.profile,
            container: site
                .container
                .map_or(ContainerId::DEFAULT, |lease| lease.container_id()),
        })
    }

    fn includes_space(self, space: &Space) -> bool {
        self.includes(space.profile, space.default_container.unwrap_or(1))
    }

    fn used_in(self, window: &elaris_session::Session, deleted: Option<u64>) -> bool {
        // A mirrored definition goes away with the catalog entry. Other windows' tabs stay.
        let owner = window.identity().profile;
        (window.spaces.is_empty() && self.whole_profile() && owner == self.profile.raw())
            || window.spaces.iter().any(|space| {
                (deleted.is_none() || space.catalog_id != deleted)
                    && self.includes(
                        space.profile.unwrap_or(owner),
                        space.default_container.unwrap_or(1),
                    )
            })
            || window
                .tab_owners()
                .into_iter()
                .enumerate()
                .any(|(index, profile)| {
                    self.includes(profile, window.tab_container(index).unwrap_or(1))
                })
    }
}

#[derive(PartialEq, Eq)]
enum Action {
    Move { extra: Option<String> },
    Erase,
}

/// The answer for favourites that no other Space would show.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FavouriteFate {
    Move,
    Remove,
}

#[derive(PartialEq, Eq)]
pub(crate) struct DeleteSpace {
    space: Space,
    site: SiteId,
    /// The Space that takes the tabs, and the favourites if they move.
    destination: String,
    /// Moved favourites use this site's logins, so a change to it needs a new confirmation.
    destination_site: (SpaceId, Option<SiteId>),
    tabs: Vec<TabId>,
    favourites: Vec<TabId>,
    /// Re-pinning changes what crosses profiles without changing the tab's identity.
    favourite_urls: Vec<String>,
    /// None until the user answers. Only a Space with `favourites` asks.
    fate: Option<FavouriteFate>,
    action: Action,
}

type EraseResult = Result<(), EraseRefusal>;
type Completion = Box<dyn FnOnce(&mut AppState, &mut Tx, EraseResult) + Send>;

pub(super) struct PendingErase {
    site: SiteId,
    done: Completion,
    started: Instant,
    next_attempt: Option<Instant>,
}

impl DeleteSpace {
    fn check_favourite_move(&self, state: &AppState) -> Result<(), &'static str> {
        let to = self.destination_site.0;
        let (site, settings) = state.browser.check_favourite_move(to, &self.favourites)?;
        if !settings {
            return Ok(());
        }
        for tab in state.browser.tabs() {
            let arriving = self.action != Action::Erase
                && tab.section() != TabSection::Favourite
                && tab.space() == self.space.id;
            if !arriving && !state.browser.shares_favourite(tab, to, site.profile) {
                continue;
            }
            let pinned = tab
                .pinned_page()
                .and_then(|pin| InternalRoute::parse(&pin.url));
            let is_settings = |route: &InternalRoute| route.page() == Some(InternalPage::Settings);
            if (arriving && tab.internal.as_ref().is_some_and(is_settings))
                || (pinned.as_ref().is_some_and(is_settings) && state.restores_pinned_page(tab))
            {
                return Err("Only one Settings tab can open in a Space.");
            }
        }
        Ok(())
    }

    pub(crate) fn button(&self) -> &'static str {
        match self.action {
            Action::Move { .. } => "Delete Space",
            Action::Erase if self.site.whole_profile() => "Erase Space data",
            Action::Erase => "Erase site data",
        }
    }

    pub(crate) fn destination(&self) -> &str {
        &self.destination
    }

    pub(crate) fn favourites(&self) -> &[TabId] {
        &self.favourites
    }

    pub(crate) fn message(&self) -> String {
        let name = &self.space.name;
        let destination = &self.destination;
        let favourites = match (self.fate, self.favourites.len()) {
            (None, _) => String::new(),
            (Some(FavouriteFate::Move), n) => {
                let pages = if n == 1 {
                    "Its favourite reopens at its pinned page".to_owned()
                } else {
                    format!("Its {n} favourites reopen at their pinned pages")
                };
                format!("{pages} in “{destination}”. Unsaved changes and tab history are lost. ")
            }
            (Some(FavouriteFate::Remove), 1) => "Its favourite is removed. ".to_owned(),
            (Some(FavouriteFate::Remove), n) => format!("Its {n} favourites are removed. "),
        };
        let no_tabs = if self.fate.is_some() {
            "It has no other tabs."
        } else {
            "It has no tabs."
        };
        let effect = match &self.action {
            Action::Move { extra } => {
                let tabs = match self.tabs.len() {
                    0 => no_tabs.to_owned(),
                    1 => format!("Its tab moves to “{destination}” and stays signed in."),
                    n => format!("Its {n} tabs move to “{destination}” and stay signed in."),
                };
                let kept = extra.as_ref().map_or_else(
                    || {
                        if self.fate.is_some() {
                            "Its logins and site data stay.".to_owned()
                        } else {
                            "Nothing is erased.".to_owned()
                        }
                    },
                    |label| format!("Data for “{label}” stays because it’s still in use."),
                );
                format!("{tabs} {kept}")
            }
            Action::Erase => {
                let data = if self.site.whole_profile() {
                    "logins, site data, history, bookmarks and settings"
                } else {
                    "logins and site data"
                };
                let tabs = match self.tabs.len() {
                    0 => format!("{no_tabs} Its"),
                    1 => "Its tab closes and its".to_owned(),
                    n => format!("Its {n} tabs close and its"),
                };
                format!("{tabs} {data} are erased. Downloaded files and passkeys stay.")
            }
        };
        format!("Delete “{name}”? {favourites}{effect}")
    }
}

impl AppState {
    pub(super) fn container_name(&self, site: SiteId, fallback: &str) -> String {
        self.containers_of(site.profile)
            .ok()
            .and_then(|items| items.iter().find(|item| item.id == site.container))
            .map(|item| item.name.as_str())
            .or_else(|| {
                self.profile_list()
                    .iter()
                    .find(|p| p.id == site.profile)
                    .map(|p| p.name.as_str())
            })
            .unwrap_or(fallback)
            .to_owned()
    }

    /// A history clear can leave an open tab out of the window's session snapshot.
    fn check_live_users(&self, site: SiteId, deleting: Option<SpaceId>) -> EraseResult {
        // Favourites only this Space shows leave with it, moved or removed.
        let favourites_leave =
            deleting.is_some_and(|space| !self.browser.favourites_stranded_by(space).is_empty());
        if self.browser.tabs().iter().any(|tab| {
            let leaves = if tab.section() == TabSection::Favourite {
                favourites_leave
            } else {
                Some(tab.space()) == deleting
            };
            !leaves && site.includes(tab.profile().raw(), tab.container_id().raw())
        }) {
            return Err(EraseRefusal::Window);
        }
        if self.browser.downloading_with(site.profile, site.container) {
            return Err(EraseRefusal::Download);
        }
        Ok(())
    }

    /// During preview only, discount the Space being removed and its own pinned and regular tabs.
    fn check_site(&self, site: SiteId, deleting: Option<&Space>) -> Result<(), EraseRefusal> {
        if self.session_persistence_blocked() || super::transfer::in_progress() {
            return Err(EraseRefusal::Transfer);
        }
        if site.whole_profile() && site.profile == ProfileId::DEFAULT {
            return Err(EraseRefusal::Protected);
        }
        let mut windows = self.session_shared().sessions().clone();
        windows.remove(self.window_id);
        let key = deleting.and_then(|space| space.catalog_id);
        if self.browser.spaces().all().iter().any(|space| {
            deleting.is_none_or(|target| target.id != space.id) && site.includes_space(space)
        }) || windows
            .catalog
            .entries()
            .iter()
            .any(|space| (key.is_none() || space.catalog_id != key) && site.includes_space(space))
        {
            return Err(EraseRefusal::Space);
        }
        self.check_live_users(site, deleting.map(|space| space.id))?;
        if windows.open().any(|window| site.used_in(window, key)) {
            return Err(EraseRefusal::Window);
        }
        // Windows on offer after a lost session file are in no saved list until reopened.
        let offered = windows.offered.upgrade();
        if windows
            .skipped()
            .chain(&self.recoverable_windows)
            .chain(offered.iter().flat_map(|windows| windows.iter()))
            .any(|window| site.used_in(window, None))
        {
            return Err(EraseRefusal::SavedWindow);
        }
        // The default site's directory also contains any other containers created alongside it.
        if site.whole_profile()
            && let Some(host) = crate::profiles::opened()
            && !host
                .registry()
                .acquire(site.profile)?
                .containers()?
                .is_empty()
        {
            return Err(EraseRefusal::OtherContainers);
        }
        Ok(())
    }

    fn plan_space_deletion(
        &mut self,
        id: SpaceId,
        site: SiteId,
        fate: Option<FavouriteFate>,
        others: EraseResult,
    ) -> Result<DeleteSpace, String> {
        if self.session_persistence_blocked() || super::transfer::in_progress() {
            return Err(super::transfer::WAIT.into());
        }
        if !self.closing_tabs.is_empty() || self.spaces_ui.erasing.is_some() {
            return Err("Wait for the previous close to finish.".into());
        }
        self.publish_spaces();
        let space = self.browser.spaces().get(id).ok_or(CHANGED)?;
        let catalog = self.session_shared().sessions().catalog.clone();
        if self.browser.catalog.entries() != catalog.entries() {
            return Err(CHANGED.into());
        }
        if space.catalog_id.is_none()
            || !catalog.entries().iter().any(|entry| {
                entry.catalog_id == space.catalog_id
                    && entry.profile == space.profile
                    && entry.default_container == space.default_container
                    && entry.name == space.name
            })
        {
            return Err(CHANGED.into());
        }
        let next = self
            .browser
            .space_successor(id)
            .ok_or("Keep at least one Space.")?;
        let successor = self.browser.spaces().get(next).ok_or(CHANGED)?;
        if SiteId::of(self, id) != Some(site) {
            return Err(CHANGED.into());
        }
        let shared = self
            .browser
            .spaces()
            .all()
            .iter()
            .any(|other| other.id != id && SiteId::of(self, other.id) == Some(site));
        let action = match self.check_site(site, Some(space)).and(others) {
            Ok(()) => Action::Erase,
            Err(
                error @ (EraseRefusal::Failed(_)
                | EraseRefusal::Busy
                | EraseRefusal::Unavailable
                | EraseRefusal::Transfer),
            ) => return Err(error.to_string()),
            Err(reason) => Action::Move {
                extra: (!shared && reason != EraseRefusal::Protected)
                    .then(|| self.container_name(site, &space.name)),
            },
        };
        let tabs = self
            .browser
            .tabs()
            .iter()
            .filter(|tab| tab.space() == id && tab.section() != TabSection::Favourite)
            .map(Tab::id)
            .collect();
        let favourites = self.browser.favourites_stranded_by(id);
        let favourite_urls = favourites
            .iter()
            .filter_map(|&id| self.browser.tab(id)?.pinned_page())
            .map(|page| page.url.clone())
            .collect();
        let delete = DeleteSpace {
            space: space.clone(),
            site,
            destination: successor.name.clone(),
            destination_site: (next, SiteId::of(self, next)),
            tabs,
            favourites,
            favourite_urls,
            fate,
            action,
        };
        if fate == Some(FavouriteFate::Move) {
            delete.check_favourite_move(self)?;
        }
        Ok(delete)
    }

    pub(crate) fn ask_delete_space(&mut self, tx: &mut Tx) {
        let Some(target) = self
            .spaces_ui
            .editor
            .as_ref()
            .and_then(|editor| editor.target)
        else {
            return;
        };
        let Some(site) = SiteId::of(self, target) else {
            if let Some(editor) = self.spaces_ui.editor.as_mut() {
                editor.error = Some(EraseRefusal::Unavailable.to_string());
            }
            return;
        };
        self.after_window_updates(site, tx, move |state, tx, others| {
            // Other windows can answer late, once the editor has moved on to something else.
            if !state
                .spaces_ui
                .editor
                .as_ref()
                .is_some_and(|editor| editor.target == Some(target) && editor.confirm.is_none())
            {
                return;
            }
            let editor = state.spaces_ui.editor.take();
            state.sync_space_catalog();
            if !state.browser.spaces().contains(target) {
                state.toasts.show(tx, CHANGED);
                return;
            }
            state.spaces_ui.editor = editor;
            let request = state.plan_space_deletion(target, site, None, others);
            if let Some(editor) = state.spaces_ui.editor.as_mut() {
                match request {
                    Ok(delete) => {
                        let delete = Box::new(delete);
                        editor.confirm = Some(if delete.favourites.is_empty() {
                            SpaceConfirm::Delete(delete)
                        } else {
                            SpaceConfirm::Favourites {
                                delete,
                                expanded: false,
                            }
                        });
                        editor.error = None;
                        tx.focus_when_shown("space-cancel", true);
                    }
                    Err(error) => editor.error = Some(error),
                }
            }
        });
    }

    pub(crate) fn show_all_stranded_favourites(&mut self, tx: &mut Tx) {
        if let Some(editor) = self.spaces_ui.editor.as_mut()
            && let Some(SpaceConfirm::Favourites { expanded, .. }) = &mut editor.confirm
        {
            *expanded = true;
            tx.focus_when_shown("space-favourites", false);
        }
    }

    /// Records the answer and asks for the final confirmation. Nothing changes before that.
    pub(crate) fn choose_favourite_fate(&mut self, fate: FavouriteFate, tx: &mut Tx) {
        let Some(mut editor) = self.spaces_ui.editor.take() else {
            return;
        };
        editor.confirm = match editor.confirm.take() {
            Some(SpaceConfirm::Favourites {
                mut delete,
                expanded,
            }) => {
                if fate == FavouriteFate::Move
                    && let Err(error) = delete.check_favourite_move(self)
                {
                    editor.error = Some(error.into());
                    Some(SpaceConfirm::Favourites { delete, expanded })
                } else {
                    editor.error = None;
                    delete.fate = Some(fate);
                    tx.focus_when_shown("space-cancel", true);
                    Some(SpaceConfirm::Delete(delete))
                }
            }
            other => other,
        };
        self.spaces_ui.editor = Some(editor);
    }

    pub(crate) fn cancel_delete_space(&mut self) {
        if let Some(editor) = self.spaces_ui.editor.as_mut() {
            editor.confirm = None;
            editor.error = None;
        }
    }

    pub(crate) fn delete_space_confirmed(&mut self, tx: &mut Tx) {
        let Some(editor) = self.spaces_ui.editor.as_mut() else {
            return;
        };
        let delete = match editor.confirm.take() {
            Some(SpaceConfirm::Delete(delete)) => delete,
            other => {
                editor.confirm = other;
                return;
            }
        };
        self.close_space_editor();
        self.continue_space_deletion(delete, false, tx);
    }

    pub(super) fn finish_space_deletion(&mut self, tx: &mut Tx) {
        if let Some(delete) = self.spaces_ui.approved_delete.take() {
            self.continue_space_deletion(delete, true, tx);
        }
    }

    fn continue_space_deletion(&mut self, delete: Box<DeleteSpace>, approved: bool, tx: &mut Tx) {
        self.after_window_updates(delete.site, tx, move |state, tx, others| {
            if state
                .plan_space_deletion(delete.space.id, delete.site, delete.fate, others)
                .as_ref()
                != Ok(&*delete)
            {
                state.toasts.show(tx, CHANGED);
                return;
            }
            // Moved favourites reopen elsewhere, so their pages may object too.
            let mut leaving = delete.favourites.clone();
            if delete.action == Action::Erase {
                leaving.extend(&delete.tabs);
            }
            if !approved && !leaving.is_empty() {
                state.begin_close(leaving, CloseAction::DeleteSpace(delete));
                state.finish_space_deletion(tx);
            } else {
                state.remove_confirmed_space(*delete, tx);
            }
        });
    }

    fn remove_confirmed_space(&mut self, delete: DeleteSpace, tx: &mut Tx) {
        let name = &delete.space.name;
        let destination = &delete.destination;
        let mut count = delete.tabs.len();
        let mut moved_favourites = Vec::new();
        let mut closing = Vec::new();
        match delete.fate {
            Some(FavouriteFate::Move) => {
                let Some(copies) = self.browser.move_stranded_favourites(delete.space.id) else {
                    self.toasts.show(tx, CHANGED);
                    return;
                };
                self.rebind_reloaded_tabs(&copies);
                moved_favourites = delete
                    .favourites
                    .into_iter()
                    .filter_map(|id| copies.get(&id).copied())
                    .collect();
                count += moved_favourites.len();
            }
            Some(FavouriteFate::Remove) => closing.extend(delete.favourites),
            None => {}
        }
        if delete.action == Action::Erase {
            closing.extend(delete.tabs);
        }
        if !closing.is_empty() {
            self.close_approved(closing, Instant::now());
        }
        if self
            .browser
            .delete_space_after_moves(delete.space.id, &moved_favourites)
            .is_none()
        {
            return;
        }
        self.close_hidden_space_menus();
        self.spaces_ui.trail = None;
        self.follow_space_profile();
        self.refresh_active_page();
        self.publish_spaces();
        self.persist_session_if_changed();
        tx.animated();
        tx.motion(theme::SPACE_SETTLE);
        tx.focus(crate::ui::viewport::focus_key(&self.browser), false);
        match delete.action {
            Action::Move { extra } => {
                let mut moved = match count {
                    0 => format!("Deleted “{name}”. No tabs moved"),
                    1 => format!("1 tab moved to “{destination}”"),
                    n => format!("{n} tabs moved to “{destination}”"),
                };
                if let Some(label) = extra {
                    moved.push_str(&format!(". “{label}” stays in Containers."));
                }
                self.toasts.show(tx, moved);
            }
            Action::Erase => {
                let label = self.container_name(delete.site, name);
                self.erase_unused_site(
                    delete.site.profile,
                    delete.site.container,
                    tx,
                    move |state, tx, result| {
                        let message = if result.is_ok() {
                            "Space deleted".to_owned()
                        } else if state.finishes_erasing_later(delete.site) {
                            finishes_later(&label)
                        } else {
                            format!("Could not erase “{label}”. It stays in Containers.")
                        };
                        state.toasts.show(tx, message);
                    },
                );
            }
        }
    }

    /// The registry hides a fenced container before removing its files.
    pub(super) fn finishes_erasing_later(&mut self, site: SiteId) -> bool {
        self.sync_profile_directory();
        if site.whole_profile() {
            return self
                .profile_list()
                .iter()
                .any(|info| info.id == site.profile && info.state == ProfileState::Deleting);
        }
        self.containers_of(site.profile)
            .is_ok_and(|entries| !entries.iter().any(|c| c.id == site.container))
    }

    /// Call after confirming exactly which data to erase. The default site owns its whole profile.
    /// Other windows publish before every attempt, including retries during engine teardown.
    pub(crate) fn erase_unused_site(
        &mut self,
        profile: ProfileId,
        container: ContainerId,
        tx: &mut Tx,
        done: impl FnOnce(&mut Self, &mut Tx, EraseResult) + Send + 'static,
    ) {
        if !self.has_spaces() {
            done(self, tx, Err(EraseRefusal::Unavailable));
            return;
        }
        if self.spaces_ui.erasing.is_some() {
            done(self, tx, Err(EraseRefusal::Busy));
            return;
        }
        let started = Instant::now();
        self.spaces_ui.erasing = Some(PendingErase {
            site: SiteId { profile, container },
            done: Box::new(done),
            started,
            next_attempt: Some(started),
        });
        self.poll_site_erase(tx);
    }

    pub(super) fn poll_site_erase(&mut self, tx: &mut Tx) -> bool {
        let Some(pending) = self.spaces_ui.erasing.as_mut() else {
            return false;
        };
        let started = pending.started;
        let site = pending.site;
        if started.elapsed() >= ERASE_TIMEOUT {
            let pending = self.spaces_ui.erasing.take().unwrap();
            (pending.done)(self, tx, Err(EraseRefusal::Busy));
            return true;
        }
        let Some(at) = pending.next_attempt else {
            tx.wake_after(ERASE_TIMEOUT.saturating_sub(started.elapsed()));
            return false;
        };
        if let Some(wait) = at.checked_duration_since(Instant::now()) {
            tx.wake_after(wait);
            return false;
        }
        pending.next_attempt = None;
        self.after_window_updates(site, tx, move |state, tx, others| {
            if state
                .spaces_ui
                .erasing
                .as_ref()
                .is_none_or(|p| p.started != started)
            {
                return;
            }
            let mut pending = state.spaces_ui.erasing.take().unwrap();
            let result = others.and_then(|_| state.try_erase(site));
            if result == Err(EraseRefusal::Busy) {
                pending.next_attempt = Some(Instant::now() + ERASE_RETRY);
                state.spaces_ui.erasing = Some(pending);
                tx.wake_after(ERASE_RETRY);
                return;
            }
            (pending.done)(state, tx, result);
        });
        if self
            .spaces_ui
            .erasing
            .as_ref()
            .is_some_and(|p| p.next_attempt.is_none())
        {
            tx.wake_after(ERASE_TIMEOUT.saturating_sub(started.elapsed()));
        }
        self.spaces_ui.erasing.is_none()
    }

    fn try_erase(&mut self, site: SiteId) -> EraseResult {
        let SiteId { profile, container } = site;
        self.publish_spaces();
        self.check_site(site, None)?;
        self.home().ok_or(EraseRefusal::Unavailable)?;
        let result = if site.whole_profile() {
            if crate::profiles::opened().is_some_and(|host| host.saving(profile)) {
                return Err(EraseRefusal::Busy);
            }
            self.remove_profile(profile)
        } else {
            self.remove_container(profile, container)
        };
        if result.is_err() && !self.finishes_erasing_later(site) {
            return result;
        }
        self.change_extension_access(|access| {
            if site.whole_profile() {
                access.forget_profile(profile)
            } else {
                access.forget_container(profile, container)
            }
        });
        self.forget_erased_tabs(site);
        for (id, handle) in super::registry::app_handles() {
            if id != self.window_id {
                handle.update_if(move |state, _| {
                    if !state.has_spaces() {
                        return false;
                    }
                    state.forget_erased_tabs(site);
                    true
                });
            }
        }
        result
    }

    fn forget_erased_tabs(&mut self, site: SiteId) {
        let keep = |entry: &super::RecentlyClosedTab| {
            let erased = site.includes(entry.profile.raw(), entry.container.raw());
            if erased {
                // Undo toasts hold clones sharing the same flag.
                entry.reopened.set(true);
            }
            !erased
        };
        self.recently_closed.retain(keep);
        self.closed_overflow.borrow_mut().entries.retain(keep);
    }

    /// Flush the window's own edits before accepting deletions from another window.
    pub(super) fn publish_for_site_check(
        &mut self,
        profile: ProfileId,
        container: ContainerId,
    ) -> EraseResult {
        if self.session_persistence_blocked() {
            return Ok(());
        }
        self.publish_spaces();
        if self.sync_space_catalog() {
            self.follow_space_profile();
        }
        self.persist_session_if_changed();
        // An editor can defer catalog sync. A stale Space is still a live user until it goes.
        let site = SiteId { profile, container };
        let catalog = self.session_shared().sessions().catalog.clone();
        if self.browser.spaces().all().iter().any(|space| {
            site.includes_space(space) && (space.catalog_id.is_none() || catalog.was_deleted(space))
        }) {
            return Err(EraseRefusal::Window);
        }
        self.check_live_users(site, None)
    }

    /// App handles queue updates on the UI thread. Return to this window only after every
    /// other window has published pending edits and applied the latest catalog.
    fn after_window_updates(
        &mut self,
        site: SiteId,
        tx: &mut Tx,
        then: impl FnOnce(&mut Self, &mut Tx, EraseResult) + Send + 'static,
    ) {
        let mut handles = super::registry::app_handles();
        let current = handles.remove(&self.window_id);
        handles.retain(|id, _| !super::is_private_window(*id) && !super::is_mini_window(*id));
        if handles.is_empty() {
            then(self, tx, Ok(()));
        } else if let Some(current) = current {
            publish_windows(handles.into_values().collect(), current, site, Ok(()), then);
        } else {
            then(self, tx, Err(EraseRefusal::Unavailable));
        }
    }
}

pub(super) fn finishes_later(label: &str) -> String {
    format!("Elaris will finish erasing “{label}” next time it starts.")
}

fn publish_windows(
    mut remaining: Vec<AppHandle<AppState>>,
    current: AppHandle<AppState>,
    site: SiteId,
    checked: EraseResult,
    then: impl FnOnce(&mut AppState, &mut Tx, EraseResult) + Send + 'static,
) {
    if let Some(handle) = remaining.pop() {
        handle.update(move |state, _| {
            let result = checked.and(state.publish_for_site_check(site.profile, site.container));
            publish_windows(remaining, current, site, result, then);
        });
    } else {
        current.update(move |state, tx| then(state, tx, checked));
    }
}
