// SPDX-License-Identifier: GPL-3.0-only

use super::AppState;
#[cfg(any(test, feature = "ladybird-bridge"))]
use super::space_profiles::preferences;
use crate::engine::{Command, Engine};
use crate::shields::{Action, Job, Service, Site};
use crate::tab::Tab;
use elaris_core::context::{ContextKey, ProfileId};
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::{AdSource, ContentBlocking, SettingsChange};
use elaris_ui::Tx;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Gives the session `engine` reaches the policy of its profile, whose filter service is `shields`.
pub(super) fn send_policy(engine: &Engine, shields: &Service, config: &ContentBlocking) -> bool {
    let key = engine.context();
    let private = matches!(key, ContextKey::Private(_));
    engine.try_send(Command::Shields(key, shields.policy(config, private)))
}

/// Starts the filter service of a profile a window browses with besides its own.
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(super) fn configure(services: &crate::profiles::ProfileServices) {
    services.shared().shields.configure(
        services.lease(),
        &preferences(services).0.content_blocking,
        false,
    );
}

impl AppState {
    /// Sends the window's own profile the policy its settings here ask for.
    pub(super) fn send_shields_policy(&self) {
        if let Some(engine) = self.browser.profile_engine(self.window_profile()) {
            send_policy(
                engine,
                &self.shared.shields,
                &self.settings.content_blocking,
            );
        }
    }

    /// Sends `profile`, whose pages this window shows, the policy its saved settings ask for.
    /// The window's own copy of them can be a frame behind another window's change.
    pub(super) fn send_shields_policy_of(&self, profile: ProfileId) -> bool {
        let Ok(services) = self.other_services(profile) else {
            return false;
        };
        let Some(engine) = self.browser.profile_engine(profile) else {
            return false;
        };
        let shared = services.as_ref().map_or(&self.shared, |s| s.shared());
        let config = shared.read_settings(|settings| settings.content_blocking.clone());
        let config = match config.as_ref() {
            Some(config) => config,
            None if services.is_none() => &self.settings.content_blocking,
            None => return false,
        };
        send_policy(engine, &shared.shields, config)
    }

    pub(super) fn startup_waits_for_shields(&self, profile: ProfileId) -> bool {
        if self
            .browser
            .profile_engine(profile)
            .is_none_or(|engine| !engine.waiting_for_shields)
        {
            return false;
        }
        let Ok(services) = self.other_services(profile) else {
            return false;
        };
        let shared = services.as_ref().map_or(&self.shared, |s| s.shared());
        // A failed load with blocking enabled needs user intervention. Otherwise
        // poll_shields can still open the views, even with blocking disabled.
        !shared.shields.can_open(false)
            || shared.shields.failure().is_none()
            || !shared
                .read_settings(|settings| settings.content_blocking.enabled)
                .unwrap_or(self.settings.content_blocking.enabled)
    }

    pub(super) fn poll_shields(&mut self, tx: &mut Tx) -> bool {
        if self.site_permissions_open
            && let Some(tab) = self.browser.active_tab()
        {
            let now = Instant::now();
            if self.shields.next_poll.is_none_or(|next| now >= next) {
                if let Some(engine) = self.browser.tab_engine(tab.id()) {
                    engine.send(Command::ShieldsSnapshot(tab.id(), None));
                }
                self.shields.next_poll = Some(now + Duration::from_millis(500));
            }
            if let Some(next) = self.shields.next_poll {
                tx.wake_after(next.saturating_duration_since(now));
            }
        } else {
            self.shields.next_poll = None;
        }
        // Binding a space can already have read its worker's revision. A deferred
        // view still needs its policy even when there is no new revision to show.
        let should_send = |profile, shared: &crate::profiles::ProfileShared, changed| {
            if self
                .browser
                .profile_engine(profile)
                .is_some_and(|engine| engine.waiting_for_shields)
            {
                shared.apply_filter_writes();
                let enabled = shared
                    .read_settings(|settings| settings.content_blocking.enabled)
                    .unwrap_or(self.settings.content_blocking.enabled);
                shared.shields.can_open(enabled)
            } else {
                changed
            }
        };
        let window = self.window_profile();
        let mut changed = Vec::new();
        let updated = self
            .shared
            .shields
            .poll(&mut self.shields, &mut self.custom_content_blocker_lists);
        if should_send(window, &self.shared, updated) {
            changed.push(window);
        }
        for (&profile, services) in &self.represented {
            let seen = self.represented_shields.entry(profile).or_default();
            if profile != window
                && should_send(
                    profile,
                    services.shared(),
                    services.shared().shields.poll(seen, &mut Vec::new()),
                )
            {
                changed.push(profile);
            }
        }
        #[cfg(feature = "ladybird-bridge")]
        if self.shields.starting.is_some() {
            if !self.shields_ready() {
                return !changed.is_empty();
            }
            let engine = self.shields.starting.take().unwrap();
            super::lifecycle::connect_engine(self, engine);
            tx.request_poll();
            return true;
        }
        for &profile in &changed {
            if self.send_shields_policy_of(profile) && !self.browser.can_open_views(profile) {
                self.browser.defer_profile_views(profile, false);
                // Window reports ran before Shields and an idle view may never wake the UI.
                tx.request_poll();
            }
        }
        !changed.is_empty()
    }

    /// Whether every profile this window browses with has read its saved filters, which its pages
    /// need before the first of them opens.
    #[cfg(feature = "ladybird-bridge")]
    fn shields_ready(&self) -> bool {
        let ready = |shared: &crate::profiles::ProfileShared| {
            shared.apply_filter_writes();
            shared.shields.ready()
        };
        ready(&self.shared) && self.represented.values().all(|s| ready(s.shared()))
    }

    fn shields_host(&self) -> Option<String> {
        let host = PermissionStore::host(&self.browser.active_tab()?.committed_url)?;
        Some(host.strip_suffix('.').unwrap_or(&host).to_owned())
    }

    /// What the site controls show for the active page, from the profile that page browses with.
    pub(crate) fn site_shields(&self) -> Option<Site> {
        let host = self.shields_host()?;
        let services = self.page_owner().ok()?;
        let shields = match &services {
            Some(services) => &services.shared().shields,
            None => &self.shared.shields,
        };
        let (settings, _) = self.site_preferences();
        let config = &settings.content_blocking;
        let tab = self.browser.active_tab()?;
        let snapshot = tab.shields.as_ref();
        let private = self.browser.private;
        let paused = shields.paused(private, &host);
        let excluded = config.disabled_sites.contains(&host);
        let logging = !private && snapshot.is_some_and(|s| s.logging);
        Some(Site {
            enabled: config.enabled,
            aggressive: config.aggressive,
            excluded,
            paused,
            blocked: snapshot.map(|s| s.blocked),
            failed: tab.load_failed || tab.crash.is_some(),
            logging,
            log: snapshot
                .filter(|_| logging)
                .map(|s| s.log.iter().rev().cloned().collect())
                .unwrap_or_default(),
            picker: config.enabled && !paused && !excluded && self.can_start_shields_picker(),
            hidden: self.can_start_shields_picker()
                && Self::hidden_elements(&self.page_filters(), &host)
                    .next()
                    .is_some(),
        })
    }

    /// Applies an action of the site controls to the active page, for the profile it browses with.
    pub(crate) fn apply_shields(&mut self, action: Action, tx: &mut Tx) {
        let Some(host) = self.shields_host() else {
            return;
        };
        let Some(tab) = self.browser.active_tab() else {
            return;
        };
        let (id, profile) = (tab.id(), tab.profile());
        match action {
            Action::ToggleSite | Action::TogglePause => {
                let changed = self.as_page_owner(|state| state.change_site_shields(action, host));
                if changed == Some(true) {
                    self.send_shields_policy_of(profile);
                    self.reload(id);
                }
            }
            Action::ToggleLog if !self.browser.private => {
                let enable = !tab.shields.as_ref().is_some_and(|s| s.logging);
                if let Some(engine) = self.browser.tab_engine(id) {
                    engine.send(Command::ShieldsSnapshot(id, Some(enable)));
                }
            }
            Action::ToggleLog => {}
            Action::Pick => {
                if self.site_shields().is_some_and(|site| site.picker) {
                    self.start_shields_picker(tx);
                }
            }
            Action::Restore => self.restore_shields_elements(&host, tx),
            Action::Settings => {
                self.open_page_shields_settings(tx);
            }
        }
    }

    /// Changes whether Shields protect `host`, in the profile standing in for the window's.
    /// Whether anything changed.
    fn change_site_shields(&mut self, action: Action, host: String) -> bool {
        self.sync_shared_settings();
        let private = self.browser.private;
        let sites = &mut self.settings.content_blocking.disabled_sites;
        match action {
            Action::ToggleSite if !private => {
                if !sites.remove(&host) {
                    sites.insert(host.clone());
                }
                let exceptions = sites.clone();
                if self.shared.shields.paused(false, &host) {
                    self.shared.shields.pause(false, host);
                }
                self.save_setting(SettingsChange::ShieldsExceptions(exceptions));
            }
            Action::TogglePause if !sites.contains(&host) => {
                self.shared.shields.pause(private, host);
            }
            _ => return false,
        }
        true
    }

    /// The profile of the active page when it is not the one whose settings the window shows.
    fn foreign_page_profile(&self) -> Option<ProfileId> {
        let profile = self.browser.active_tab().map(Tab::profile)?;
        (!self.browser.private && profile != self.window_profile()).then_some(profile)
    }

    /// Opens the Shields settings of the active page's profile, first moving to a space of that
    /// profile when another one is on screen. Whether they opened.
    pub(super) fn open_page_shields_settings(&mut self, tx: &mut Tx) -> bool {
        if let Some(profile) = self.foreign_page_profile() {
            let Some(space) = self.browser.last_space_of(profile) else {
                self.toasts.show(
                    tx,
                    "Create a Space with this page’s containers to change its Shields",
                );
                return false;
            };
            self.switch_space(space, tx);
            self.follow_space_profile();
            if self.window_profile() != profile {
                return false;
            }
        }
        super::open_settings(self, tx);
        self.select_settings_category("settings-privacy", tx);
        true
    }

    pub(crate) fn set_aggressive_shields(&mut self, enabled: bool) {
        if self.browser.private {
            return;
        }
        self.sync_shared_settings();
        if enabled == self.settings.content_blocking.aggressive {
            return;
        }
        self.settings.content_blocking.aggressive = enabled;
        self.save_setting(SettingsChange::ShieldsAggressive(enabled));
        self.sync_engine_content_blocking();
    }

    pub(crate) fn set_ad_source(&mut self, source: AdSource, enabled: bool) {
        self.edit_ad_sources(|sources| {
            if enabled {
                sources.insert(source);
            } else {
                sources.remove(&source);
            }
        });
    }

    pub(crate) fn restore_ad_sources(&mut self) {
        self.edit_ad_sources(|sources| sources.extend(AdSource::ALL));
    }

    fn edit_ad_sources(&mut self, edit: impl FnOnce(&mut BTreeSet<AdSource>)) {
        if self.browser.private {
            return;
        }
        self.sync_shared_settings();
        let mut sources = self.settings.content_blocking.ad_sources.clone();
        edit(&mut sources);
        if self.settings.content_blocking.ad_sources == sources {
            return;
        }
        self.settings
            .content_blocking
            .ad_sources
            .clone_from(&sources);
        self.save_setting(SettingsChange::ShieldsAdSources(sources));
        self.sync_engine_content_blocking();
    }

    pub(crate) fn remove_shields_exception(&mut self, host: &str) {
        if self.browser.private {
            return;
        }
        self.sync_shared_settings();
        if self.settings.content_blocking.disabled_sites.remove(host) {
            self.save_setting(SettingsChange::ShieldsExceptions(
                self.settings.content_blocking.disabled_sites.clone(),
            ));
            self.send_shields_policy();
        }
    }

    pub(crate) fn refresh_shields(&mut self, tx: &mut Tx) {
        if self.browser.private || !self.shared.shields.submit(Job::Refresh) {
            self.toasts
                .show(tx, "Filter updates are unavailable in this window");
        }
    }
}
