// SPDX-License-Identifier: GPL-3.0-only

use super::AppState;
use super::space_profiles::preferences;
use crate::engine::{Command, Engine};
use crate::profiles::ProfileServices;
use crate::shields::{Action, Job, Service, Site};
use crate::tab::Tab;
use elaris_core::context::{ContextKey, ProfileId};
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::{ContentBlocking, SettingsChange};
use elaris_ui::Tx;
use std::time::{Duration, Instant};

/// Gives the session `engine` reaches the policy of its profile, whose filter service is `shields`.
pub(super) fn send_policy(engine: &Engine, shields: &Service, config: &ContentBlocking) {
    let key = engine.context();
    let private = matches!(key, ContextKey::Private(_));
    engine.send(Command::Shields(key, shields.policy(config, private)));
}

/// Starts the filter service of a profile a window browses with besides its own.
pub(super) fn configure(services: &ProfileServices) {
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
    pub(super) fn send_shields_policy_of(&self, profile: ProfileId) {
        let Ok(services) = self.other_services(profile) else {
            return;
        };
        let Some(services) = services else {
            if let Some(engine) = self.browser.profile_engine(self.window_profile()) {
                let config = self
                    .shared
                    .read_settings(|settings| settings.content_blocking.clone())
                    .unwrap_or_else(|| self.settings.content_blocking.clone());
                send_policy(engine, &self.shared.shields, &config);
            }
            return;
        };
        if let Some(engine) = self.browser.profile_engine(profile) {
            let config = preferences(&services).0.content_blocking;
            send_policy(engine, &services.shared().shields, &config);
        }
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
        let window = self.window_profile();
        let mut changed = Vec::new();
        if self
            .shared
            .shields
            .poll(&mut self.shields, &mut self.custom_content_blocker_lists)
        {
            changed.push(window);
        }
        for (&profile, services) in &self.represented {
            let seen = self.represented_shields.entry(profile).or_default();
            if profile != window && services.shared().shields.poll(seen, &mut Vec::new()) {
                changed.push(profile);
            }
        }
        #[cfg(feature = "ladybird-bridge")]
        if self.shields.starting {
            if !self.shields_ready() {
                return !changed.is_empty();
            }
            self.shields.starting = false;
            super::lifecycle::start_engine(self);
            return true;
        }
        for &profile in &changed {
            self.send_shields_policy_of(profile);
        }
        !changed.is_empty()
    }

    /// Whether every profile this window browses with has read its saved filters, which its pages
    /// need before the first of them opens.
    #[cfg(feature = "ladybird-bridge")]
    fn shields_ready(&self) -> bool {
        self.shared.shields.ready()
            && self
                .represented
                .values()
                .all(|services| services.shared().shields.ready())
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
        let snapshot = self.browser.active_tab()?.shields.as_ref();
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
            logging,
            log: snapshot
                .filter(|_| logging)
                .map(|s| s.log.iter().rev().cloned().collect())
                .unwrap_or_default(),
            picker: config.enabled && !paused && !excluded && self.can_start_shields_picker(),
            hidden: !private
                && self.can_start_shields_picker()
                && Self::hidden_elements(&config.custom_filters, &host)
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
                    "Create a space with this page’s profile to change its Shields",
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
        if self.browser.private || enabled == self.settings.content_blocking.aggressive {
            return;
        }
        self.settings.content_blocking.aggressive = enabled;
        self.save_setting(SettingsChange::ShieldsAggressive(enabled));
        self.sync_engine_content_blocking();
    }

    pub(crate) fn remove_shields_exception(&mut self, host: &str) {
        if !self.browser.private && self.settings.content_blocking.disabled_sites.remove(host) {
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
