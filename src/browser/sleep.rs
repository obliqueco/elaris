// SPDX-License-Identifier: GPL-3.0-only

//! Sleeping tabs. Elaris decides which tabs sleep; Ladybird keeps what each holds. A sleeping tab
//! keeps its place, address, title, favicon and zoom, and Ladybird its session history and
//! sessionStorage, but its view is closed, so the engine frees the page's memory. When next shown
//! it gets its history back and loads its current page again. A tab the user puts to sleep sleeps
//! even when Ladybird would keep it loaded, and then loses only its sessionStorage.

use std::time::Instant;

use super::Browser;
use crate::engine::{Command, Engine, ViewCommand};
use crate::tab::{Applied, Tab, TabId, TabSection};
use elaris_memory_saver::{AwakeReason, Candidate};

impl Tab {
    fn choosing_download_path(&self) -> bool {
        !self.engine.download_prompts.is_empty() || self.engine.download_dialog.strong_count() != 0
    }

    pub(crate) fn can_hibernate(&self) -> bool {
        !self.is_internal() && !self.asleep && !self.choosing_download_path()
    }

    /// What the tab is doing that closing its view would break or lose.
    pub(crate) fn awake_reasons(&self) -> impl Iterator<Item = AwakeReason> {
        use elaris_core::permissions::PermissionKind;
        let using = |kind: PermissionKind| self.permissions_in_use[kind.index()];
        [
            (self.playing_audio, AwakeReason::PlayingAudio),
            (
                using(PermissionKind::Microphone),
                AwakeReason::UsingMicrophone,
            ),
            (using(PermissionKind::Camera), AwakeReason::UsingCamera),
            (using(PermissionKind::Location), AwakeReason::UsingLocation),
            (self.loading, AwakeReason::Loading),
            (self.wants_fullscreen(), AwakeReason::Fullscreen),
            (
                self.awaiting_close
                    || self.page_dialog.is_some()
                    || self.choosing_download_path()
                    || self.authentication.is_some()
                    || self.page_covered
                    || self.permission_prompt.is_some()
                    || self.external_url.is_some()
                    || self.passkey.is_some(),
                AwakeReason::Dialog,
            ),
            // Shown again, a page ended for its memory would grow back to the limit.
            (self.crash.is_some(), AwakeReason::Crashed),
            (self.id().has_open_popup(), AwakeReason::OpenPopup),
        ]
        .into_iter()
        .filter_map(|(applies, reason)| applies.then_some(reason))
    }

    pub(crate) fn busy(&self) -> bool {
        self.awake_reasons().next().is_some()
    }
}

impl Browser {
    /// The background tabs that could sleep, and how long each has gone unseen. Private windows
    /// offer none: closing their last view would end the private session.
    pub(crate) fn sleep_candidates(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (&Tab, Candidate<TabId>)> {
        let tabs: &[Tab] = if self.private || self.engine.is_none() || self.engine_error.is_some() {
            &[]
        } else {
            &self.tabs
        };
        let split = self.displayed_split();
        let active = self.selection.active();
        tabs.iter()
            .filter(move |tab| {
                !tab.is_internal()
                    && !tab.asleep
                    && !tab.engine.sleep_requested
                    && Some(tab.id()) != active
                    && !split.as_ref().is_some_and(|split| split.contains(tab.id()))
                    // A tab that has never loaded holds nothing to free.
                    && tab.engine.pending_load.is_none()
            })
            .map(move |tab| {
                let candidate = Candidate {
                    id: tab.id(),
                    idle: now.saturating_duration_since(tab.last_seen),
                    favourite: tab.section() == TabSection::Favourite,
                    busy: tab.busy(),
                    memory: None,
                };
                (tab, candidate)
            })
    }

    /// Asks the engine to put the tab to sleep. Ladybird has the tab's pages save their state,
    /// checks once more that nothing would break unless `force`, and answers through
    /// [`Self::finish_sleep`].
    pub(crate) fn sleep_tab(&mut self, id: TabId, memory_pressure: bool, force: bool) -> bool {
        let Some(engine) = self.tab_engine(id) else {
            return false;
        };
        let Some(tab) = self
            .tab_mut(id)
            .filter(|tab| tab.can_hibernate() && !tab.engine.sleep_requested)
        else {
            return false;
        };
        if !tab.engine.opened {
            // With no view there is nothing to free and nothing to answer the request.
            tab.close_view(false);
            self.forget_view_keys(id);
            return true;
        }
        request_sleep(&engine, tab, memory_pressure, force);
        true
    }

    /// Takes in Ladybird's answer to [`Self::sleep_tab`]. Once it has kept what the tab holds, its
    /// history and sessionStorage among them, the view closes. A tab Ladybird kept loaded, that the
    /// user came back to meanwhile, or whose page is asking whether it may leave, stays awake and
    /// counts as just seen, so it isn't asked about again until it has been idle as long once more.
    pub(super) fn finish_sleep(&mut self, id: TabId, kept: bool, blockers: u32) {
        let Some(engine) = self.tab_engine(id) else {
            return;
        };
        let visible =
            self.visible_tabs().contains(&Some(id)) || self.selection.active() == Some(id);
        let Some(tab) = self
            .tab_mut(id)
            .filter(|tab| tab.engine.sleep_requested && tab.engine.closing_for_sleep.is_none())
        else {
            return;
        };
        let visible = visible || tab.awaiting_close || tab.choosing_download_path();
        if std::mem::take(&mut tab.engine.force_sleep) && !kept && !visible {
            // The user asked while Memory Saver's request was out, so ask again, forced.
            request_sleep(&engine, tab, true, true);
            return;
        }
        if visible || !kept {
            tab.engine.sleep_requested = false;
            if kept {
                engine.send(Command::ForgetSleep(id));
            } else {
                tab.kept_awake = AwakeReason::from_ladybird(blockers);
            }
            tab.last_seen = Instant::now();
            return;
        }
        // A prompt can arrive after this window drained its events. Only the engine can commit
        // the sleep, and it must keep delivering events until then.
        if engine.try_send(Command::CloseForSleep(id)) {
            tab.engine.closing_for_sleep = Some(tab.url.clone());
        } else {
            tab.engine.sleep_requested = false;
        }
    }

    pub(super) fn sleep_closed(&mut self, id: TabId, freed: Option<u64>) -> Option<u64> {
        let tab = self.tab_mut(id)?;
        let fallback = tab.engine.closing_for_sleep.take()?;
        tab.engine.sleep_requested = false;
        tab.engine.force_sleep = false;
        let Some(bytes) = freed else {
            tab.last_seen = Instant::now();
            return None;
        };
        let navigation = std::mem::take(&mut tab.engine.after_sleep);
        tab.close_view(true);
        tab.engine.pending_load = Some(fallback);
        tab.engine.after_sleep = navigation;
        self.invalidate_tab_views();
        self.forget_view_keys(id);
        Some(bytes)
    }

    /// Puts a hidden tab to sleep as the user asked: as [`Self::sleep_tab`] does, but even if
    /// Ladybird would keep it loaded, say while it plays audio. Such a tab keeps its history but
    /// not its sessionStorage.
    pub(crate) fn force_sleep_tab(&mut self, id: TabId) {
        match self.tab_mut(id) {
            Some(tab) if tab.engine.sleep_requested => tab.engine.force_sleep = true,
            Some(_) => {
                self.sleep_tab(id, true, true);
            }
            None => {}
        }
    }

    /// Opens every tab's view again after the engine restarted, which closed them all and lost
    /// what Ladybird kept for sleeping tabs. Each tab loads its current address once shown.
    pub(super) fn reopen_after_restart(&mut self) {
        self.close_all_sidebars();
        self.dismiss_peek();
        self.forget_all_keys();
        for tab in &mut self.tabs {
            tab.lose_view(tab.handle(&self.engines).as_deref());
        }
        self.invalidate_tab_views();
    }
}

/// Sends the tab's sleep request. A forced one hides the view first, as Ladybird refuses to
/// discard a visible page.
fn request_sleep(engine: &Engine, tab: &mut Tab, memory_pressure: bool, force: bool) {
    let id = tab.id();
    tab.engine.sleep_requested = true;
    if force && !tab.engine.hidden {
        tab.engine.hidden = true;
        engine.send(Command::View(id, ViewCommand::Visible(false)));
    }
    engine.send(Command::View(
        id,
        ViewCommand::Sleep {
            memory_pressure,
            force,
        },
    ));
}

impl Tab {
    /// Forgets everything an engine that is gone had of this tab, whose window reaches the new one
    /// through `engine`. The page loads its current address once shown.
    pub(super) fn lose_view(&mut self, engine: Option<&Engine>) {
        self.extension_prompt = None;
        self.extension_review = None;
        if self.is_internal() {
            return;
        }
        if let Some(engine) = engine {
            engine.discard_tab_updates(self.id());
            if self.engine.restore || self.engine.sleep_requested {
                engine.send(Command::ForgetSleep(self.id()));
            }
        }
        self.pending_view_reset = None;
        self.crash = None;
        // The page asked whether it may leave is gone, so the close it was asked for is off.
        self.awaiting_close = false;
        self.close_view(false);
    }

    /// Forgets the view the engine had for this tab, which is closed or gone, so the page loads
    /// again when the tab is next shown, from Ladybird's kept history if `restore`.
    pub(super) fn close_view(&mut self, restore: bool) {
        self.devtools = None;
        self.forget_reader();
        self.asleep = true;
        // A restored view has its own frame stream. Detach the old bitmap, GPU
        // surface and preview source even if the engine is still closing it.
        self.surface = Default::default();
        self.thumbnail = None;
        self.loading = false;
        self.clear_page_hover();
        self.ime_caret = None;
        self.find.invalidate();
        self.accessibility = None;
        self.translation = Default::default();
        // What the page was doing ends with its view, which a forced sleep closes even mid-way.
        self.leave_fullscreen();
        self.playing_audio = false;
        self.screen_wake_lock = false;
        self.set_playback(None);
        self.page_dialog = None;
        self.authentication = None;
        self.page_covered = false;
        self.permission_prompt = None;
        self.external_url = None;
        self.passkey = None;
        self.permissions_in_use = Default::default();
        self.engine = Applied {
            pending_load: Some(self.url.clone()),
            deferred_load: true,
            restore,
            ..Applied::default()
        };
    }
}
