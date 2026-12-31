// SPDX-License-Identifier: GPL-3.0-only

//! Memory Saver's schedule: every so often, more often while memory is short, it asks the policy
//! which of this window's background tabs to put to sleep, and the engine how much memory each page
//! holds, so the tab that frees the most goes first. It also counts the memory sleeping tabs freed,
//! keeps the sites the user never wants asleep, and says why a tab stays awake.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use super::space_profiles::preferences;
use super::tabs::CloseAction;
use crate::browser::Polled;
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::context::ProfileId;
use elaris_core::permissions::{PermissionKind, PermissionState, PermissionStore};
use elaris_core::settings::Settings;
use elaris_memory_saver::{AwakeReason, Candidate, MemorySaver, Pressure, keeps_awake};

#[derive(Default)]
pub(crate) struct MemorySaverState {
    /// When the next check is due; none until the first.
    check: Option<Instant>,
    /// The site being typed into the keep-awake list, and why the last one could not be added.
    pub(crate) site_input: TextEdit,
    pub(crate) site_error: Option<&'static str>,
}

/// Memory sleeping tabs freed since Elaris started, across every window: the bytes known, and how
/// many tabs fell asleep.
static FREED_BYTES: AtomicU64 = AtomicU64::new(0);
static SLEPT_TABS: AtomicU64 = AtomicU64::new(0);

/// What Memory Saver has freed since Elaris started, as (bytes at least, tabs put to sleep).
pub(crate) fn freed() -> (u64, u64) {
    (
        FREED_BYTES.load(Ordering::Relaxed),
        SLEPT_TABS.load(Ordering::Relaxed),
    )
}

impl MemorySaverState {
    pub(crate) fn check_now(&mut self) {
        self.check = None;
    }

    /// Drops what is typed into the keep-awake list, leaving the schedule and measurements.
    pub(super) fn clear_site_draft(&mut self) {
        self.site_input = TextEdit::default();
        self.site_error = None;
    }
}

pub(super) fn note_tab_memory(polled: &Polled) {
    for &bytes in &polled.slept {
        SLEPT_TABS.fetch_add(1, Ordering::Relaxed);
        FREED_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

impl AppState {
    /// The menu acts on its own tab unless it belongs to the selection. The global
    /// shortcut uses the selection even when another tab's menu is open.
    pub(crate) fn hibernate_targets(&self, menu_tab: Option<TabId>) -> Vec<TabId> {
        if let Some(id) = menu_tab
            && self
                .browser
                .tab(id)
                .is_none_or(|tab| !self.browser.shows(tab))
        {
            return Vec::new();
        }
        let mut targets = if menu_tab.is_none_or(|id| self.tab_selected(id)) {
            self.selected_tabs()
        } else {
            Vec::new()
        };
        if targets.is_empty() {
            targets.extend(menu_tab.or_else(|| self.browser.active_tab().map(Tab::id)));
        }
        targets.retain(|&id| self.browser.tab(id).is_some_and(Tab::can_hibernate));
        targets
    }

    pub(crate) fn hibernate(&mut self, menu_tab: Option<TabId>) {
        let targets = self.hibernate_targets(menu_tab);
        if targets.is_empty() || self.browser.private || self.is_mini() {
            return;
        }
        if self.context_menu().is_some() {
            self.dismiss_context_menu();
        }
        if self.browser.engine_ready() {
            self.begin_close(targets, CloseAction::Sleep);
        }
    }

    /// The task manager always acts on its row, regardless of the tab bar selection.
    pub(crate) fn sleep_now(&mut self, id: TabId) {
        if self.browser.engine_ready()
            && !self.browser.private
            && !self.is_mini()
            && self.browser.tab(id).is_some_and(Tab::can_hibernate)
        {
            self.begin_close(vec![id], CloseAction::Sleep);
        }
    }

    /// Move away once, skipping any split that would put a target back on screen.
    pub(super) fn finish_sleep(&mut self, targets: &[TabId]) {
        let visible = self.browser.visible_tabs();
        if targets.iter().any(|tab| visible.contains(&Some(*tab))) {
            let next = self
                .browser
                .active_tab()
                .map(|tab| tab.id())
                .and_then(|active| {
                    self.browser.neighbour_outside_split(active, |tab| {
                        !tab.asleep
                            && !tab.engine.sleep_requested
                            && self.browser.can_follow_close(tab)
                            && !self
                                .browser
                                .split_members(tab.id())
                                .iter()
                                .any(|member| targets.contains(member))
                    })
                });
            self.browser.park_split();
            match next {
                Some(next) => self.activate(next),
                None => {
                    self.browser.show_no_tab();
                    self.sync_find_tab();
                    self.refresh_active_page();
                }
            }
        }
        for &tab in targets {
            self.browser.force_sleep_tab(tab);
        }
    }

    /// Why the tab stays awake: what it is doing, what the user chose, and what Ladybird last said.
    pub(crate) fn awake_reasons(&self, tab: &Tab) -> Vec<AwakeReason> {
        if tab.asleep || tab.is_internal() {
            return Vec::new();
        }
        let mut reasons: Vec<_> = tab.awake_reasons().collect();
        let mut add = |reason| {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        };
        // What the page is doing comes before the choices that keep any such tab awake.
        for reason in &tab.kept_awake {
            add(*reason);
        }
        if self.browser.private {
            add(AwakeReason::PrivateWindow);
        }
        if self.keeps_site_awake(tab) {
            add(AwakeReason::KeepAwakeSite);
        }
        if self.may_notify(tab) {
            add(AwakeReason::Notifications);
        }
        if tab.section() == TabSection::Favourite
            && self.memory_saver_of(tab.profile()) == MemorySaver::Balanced
        {
            add(AwakeReason::Favourite);
        }
        reasons
    }

    /// The Memory Saver mode the tabs of `profile` follow. Off for a profile that is not open
    /// here, so its tabs never sleep by rules that are not theirs.
    pub(crate) fn memory_saver_of(&self, profile: ProfileId) -> MemorySaver {
        match self.other_services(profile) {
            Ok(None) => self.settings.memory_saver,
            Ok(Some(owner)) => owner
                .shared()
                .memory_saver()
                .unwrap_or_else(|| preferences(&owner).0.memory_saver),
            Err(()) => MemorySaver::Off,
        }
    }

    fn keeps_site_awake(&self, tab: &Tab) -> bool {
        let host = elaris_core::address::host_for_address(&tab.url);
        if host.is_empty() {
            return false;
        }
        let keeps = |settings: &Settings| keeps_awake(&settings.keep_awake_sites, host);
        match self.other_services(tab.profile()) {
            Ok(None) => keeps(&self.settings),
            Ok(Some(owner)) => owner
                .shared()
                .read_settings(keeps)
                .unwrap_or_else(|| keeps(&preferences(&owner).0)),
            Err(()) => false,
        }
    }

    fn may_notify(&self, tab: &Tab) -> bool {
        PermissionStore::origin(&tab.url).is_some_and(|origin| {
            let kind = PermissionKind::Notifications;
            let state = match self.other_services(tab.profile()) {
                Ok(None) => self.permission_store.state(&origin, kind),
                Ok(Some(owner)) => owner
                    .shared()
                    .permission_state(&origin, kind)
                    .unwrap_or_else(|| preferences(&owner).1.state(&origin, kind)),
                Err(()) => return false,
            };
            state == PermissionState::Allow
        })
    }

    /// Adds what the keep-awake field names to the list.
    pub(crate) fn add_keep_awake_site(&mut self) {
        let Some(site) = elaris_memory_saver::site_of(&self.memory_saver.site_input.text) else {
            self.memory_saver.site_error = Some("Enter a site, such as mail.example.com.");
            return;
        };
        self.memory_saver.site_error = None;
        self.memory_saver.site_input = TextEdit::default();
        if !self.settings.keep_awake_sites.contains(&site) {
            let mut sites = self.settings.keep_awake_sites.clone();
            sites.push(site);
            self.set_keep_awake_sites(sites);
        }
    }

    pub(crate) fn remove_keep_awake_site(&mut self, site: &str) {
        let sites = self
            .settings
            .keep_awake_sites
            .iter()
            .filter(|kept| *kept != site)
            .cloned()
            .collect();
        self.set_keep_awake_sites(sites);
    }

    /// Asks to put the tabs Memory Saver chooses to sleep when a check is due.
    pub(super) fn poll_memory_saver(&mut self, tx: &mut Tx) {
        let now = Instant::now();
        if self.memory_saver.check.is_some_and(|due| now < due) {
            return;
        }
        let Some(engine) = self.browser.engine() else {
            return;
        };
        if self.browser.private
            || self.browser.tabs().is_empty()
            || (self.browser.tabs().len() == 1 && self.browser.active_tab().is_some())
        {
            return;
        }
        let profiles = self.represented.keys().copied();
        let mode = profiles
            .chain([self.window_profile()])
            .map(|profile| self.memory_saver_of(profile))
            .find(|mode| *mode != MemorySaver::Off);
        let Some(mode) = mode else {
            self.memory_saver.check_now();
            return;
        };
        let pressure = Pressure::current();
        let Some(interval) = mode.check_interval(pressure) else {
            self.memory_saver.check = None;
            return;
        };
        self.memory_saver.check = Some(now + interval);
        tx.wake_after(interval);
        let candidates = self.sleep_candidates(now, &engine.tab_memory().snapshot());
        if candidates
            .iter()
            .any(|(mode, tab)| mode.can_sleep(pressure, tab))
        {
            engine.application().request_tab_memory(now, interval);
        }
        let memory_pressure = pressure != Pressure::Normal;
        for id in elaris_memory_saver::choose(pressure, &candidates) {
            self.browser.sleep_tab(id, memory_pressure, false);
        }
        // The tabs fall asleep once Ladybird answers, which a later poll takes in.
    }

    /// The browser's ordered sleep candidates with their memory figures, and with the mode and site
    /// rules of each tab's own profile.
    fn sleep_candidates(
        &self,
        now: Instant,
        memory: &HashMap<u64, u64>,
    ) -> Vec<(MemorySaver, Candidate<TabId>)> {
        self.browser
            .sleep_candidates(now)
            .map(|(tab, mut candidate)| {
                candidate.memory = memory.get(&candidate.id.raw()).copied();
                if !candidate.busy {
                    candidate.busy = self.may_notify(tab) || self.keeps_site_awake(tab);
                }
                (self.memory_saver_of(tab.profile()), candidate)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_saver_candidates_keep_tab_order_memory_and_site_rules() {
        let mut state = AppState::new(Some("https://active.example/"));
        let (engine, _) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let quiet = state.browser.open_tab("quiet.example").unwrap();
        let kept = state.browser.open_tab("kept.example").unwrap();
        for id in [quiet, kept] {
            state.browser.tab_mut(id).unwrap().engine.pending_load = None;
        }
        state.settings.keep_awake_sites = vec!["kept.example".into()];
        let memory = HashMap::from([(quiet.raw(), 100), (kept.raw(), 200)]);
        let candidates = state.sleep_candidates(Instant::now(), &memory);
        assert_eq!(
            candidates
                .iter()
                .map(|(_, candidate)| (candidate.id, candidate.busy, candidate.memory))
                .collect::<Vec<_>>(),
            [(quiet, false, Some(100)), (kept, true, Some(200))]
        );
    }
}
