// SPDX-License-Identifier: GPL-3.0-only

use std::time::Instant;

use super::{Browser, Polled};
use crate::engine::{Command, Engine, ExtensionTarget, Update, ViewCommand};
use crate::tab::{Tab, TabId};
use elaris_core::context::ProfileId;
use elaris_core::perf::{self, Stage};
use elaris_session::internal::InternalRoute;

mod views;

impl Browser {
    /// Closes every view once the engine has restarted, and says whether it did. The next
    /// [`Self::poll_noticed`] opens them again, so whoever calls this can hand the new engine its
    /// settings before any page loads.
    pub(crate) fn notice_restart(&mut self) -> bool {
        if !self.engine.as_ref().is_some_and(Engine::notice_restart) {
            return false;
        }
        self.restart_unreported = true;
        self.window.applied_dark.set(None);
        self.reopen_after_restart();
        true
    }

    /// [`Self::notice_restart`] and [`Self::poll_noticed`] in one, for a browser with no settings
    /// to hand a new engine.
    #[cfg(test)]
    pub(crate) fn poll(&mut self) -> Polled {
        self.notice_restart();
        self.poll_noticed()
    }

    fn pending_updates(&self, active: ProfileId) -> Vec<(ProfileId, Update)> {
        // Every profile's handle takes the notices that name its profile, such as downloads, so
        // pages in spaces off screen still report them.
        let others = self
            .engines
            .iter()
            .filter_map(|(&profile, engine)| (profile != active).then_some((profile, engine)));
        self.engine
            .iter()
            .map(|engine| (active, engine))
            .chain(others)
            .take(if self.private { 1 } else { usize::MAX })
            .flat_map(|(profile, engine)| {
                engine
                    .profile_updates(|| |id| self.owns_view(id), self.private)
                    .into_iter()
                    .map(move |update| (profile, update))
            })
            .collect()
    }

    /// Forwards what changed to the engine and takes in what it reported. The app calls it at the
    /// start of every frame, after [`Self::notice_restart`]; it never blocks. A restart since then
    /// waits for the next frame, and until then the engine handle drops commands for views, so none
    /// opens before that frame's settings.
    pub(crate) fn poll_noticed(&mut self) -> Polled {
        if perf::enabled() {
            let now = Instant::now();
            if let Some(last) = self.last_poll.replace(now) {
                perf::record(Stage::Poll, now - last);
            }
        }
        let mut polled = Polled::default();
        polled.committed.extend(self.promoted_visit.take());
        if std::mem::take(&mut self.restart_unreported) {
            polled.engine_restarted = true;
            polled.changed = true;
        }
        self.sync_engine();
        let active = self.active_profile();
        let mut sync_views = false;
        let mut popup_layout = None;
        let mut sleep_replies = Vec::new();
        for (profile, update) in self.pending_updates(active) {
            if let Update::ViewReset(id, epoch) = &update {
                if let Some(tab) = self.tab_mut(*id)
                    && tab.pending_view_reset == Some(*epoch)
                {
                    tab.pending_view_reset = None;
                    polled.changed = true;
                }
                continue;
            }
            let tab_index = crate::engine::update_tab(&update).and_then(|id| self.tab_slot(id));
            if tab_index.is_some_and(|index| self.tabs[index].pending_view_reset.is_some()) {
                continue;
            }
            if let Update::Tab(id, tab_update) = &update
                && self.fetch_update(*id, tab_update)
            {
                continue;
            }
            match update {
                // A tab closed since the engine reported this has nothing to show it.
                Update::Tab(
                    id,
                    crate::engine::TabUpdate::WheelResult {
                        cancelled,
                        scrolled_horizontally,
                    },
                ) => {
                    polled.changed |=
                        self.wheel_result(id, cancelled || scrolled_horizontally, &mut polled);
                }
                Update::Tab(id, crate::engine::TabUpdate::Slept { kept, blockers }) => {
                    // A Save request later in this batch also needs the view to stay alive.
                    sleep_replies.push((id, kept, blockers));
                    polled.changed = true;
                }
                Update::SleepClosed(id, freed) => {
                    if let Some(bytes) = self.sleep_closed(id, freed) {
                        polled.slept.push(bytes);
                    }
                    // The user may have returned to the tab while the engine was closing it.
                    sync_views = true;
                    polled.changed = true;
                }
                Update::Tab(_, crate::engine::TabUpdate::Accessibility(_))
                    if !self.accessibility =>
                {
                    continue;
                }
                Update::Tab(id, update) => {
                    if matches!(
                        update,
                        crate::engine::TabUpdate::FullscreenAsked(true)
                            | crate::engine::TabUpdate::WebFullscreen(true)
                    ) && self.selection.active() != Some(id)
                    {
                        self.send(id, ViewCommand::ExitWebFullscreen);
                        continue;
                    }
                    // A rapid re-entry supersedes the wait for the windowed layout.
                    if matches!(update, crate::engine::TabUpdate::FullscreenAsked(true)) {
                        self.window.fullscreen_resize_deadline = None;
                    }
                    if let Some(page) = views::auxiliary(
                        &mut self.peek,
                        &mut self.extension_sidebar,
                        &mut self.hidden_sidebars,
                    )
                    .find(|page| page.id() == id)
                    {
                        if !matches!(&update,
                            crate::engine::TabUpdate::Navigation(url)
                            | crate::engine::TabUpdate::NavigationCommitted(url)
                            if InternalRoute::is_internal_address(url))
                        {
                            if let crate::engine::TabUpdate::LoadError(error) = update {
                                page.error = Some(error);
                                page.loading = false;
                                polled.changed = true;
                            } else {
                                polled.changed |= page.update(update);
                            }
                        }
                        continue;
                    }
                    let Some(index) = tab_index else { continue };
                    if self.tabs[index].is_internal() {
                        continue;
                    }
                    let committed =
                        matches!(update, crate::engine::TabUpdate::NavigationCommitted(_));
                    if let crate::engine::TabUpdate::Navigation(url)
                    | crate::engine::TabUpdate::NavigationCommitted(url) = &update
                    {
                        if InternalRoute::is_internal_address(url) {
                            self.tabs[index].error = Some(
                                "Internal pages can only be opened from Elaris navigation".into(),
                            );
                            polled.changed = true;
                            continue;
                        }
                        self.invalidate_find(id);
                    }
                    let visible_playback = matches!(update, crate::engine::TabUpdate::Playback(_))
                        && self.on_screen(id);
                    let tab = if matches!(&update, crate::engine::TabUpdate::PageDialog(Some(dialog))
                        if dialog.kind == elaris::engine_api::PageDialogKind::BeforeUnload)
                        && self.tabs[index].awaiting_close
                    {
                        self.dismiss_peek();
                        self.activate_tab(id);
                        // Activation can reorder tabs.
                        let Some(tab) = self.tab_mut(id) else {
                            continue;
                        };
                        tab
                    } else {
                        &mut self.tabs[index]
                    };
                    // The suggestions read each tab's address and title, so the cache
                    // must not reuse its result across these updates.
                    let suggestions_changed = match &update {
                        crate::engine::TabUpdate::Title(title) => tab.title != *title,
                        crate::engine::TabUpdate::Navigation(_)
                        | crate::engine::TabUpdate::NavigationCommitted(_) => true,
                        _ => false,
                    };
                    let session_changed = suggestions_changed
                        || matches!(&update, crate::engine::TabUpdate::Favicon(icon) if !tab.favicon_matches(icon.as_ref()));
                    if matches!(
                        update,
                        crate::engine::TabUpdate::LoadError(_)
                            | crate::engine::TabUpdate::Crashed(_)
                    ) {
                        tab.awaiting_close = false;
                    }
                    let title_reported = matches!(&update, crate::engine::TabUpdate::Title(_));
                    if let crate::engine::TabUpdate::Crashed(Some(crash)) = &update {
                        // The reason only: the page's address stays out of logs.
                        let reason = if crash.out_of_memory {
                            "was ended for using too much memory"
                        } else {
                            "crashed"
                        };
                        elaris_core::log::warn!(
                            "engine",
                            "the page process of tab {id:?} {reason}"
                        );
                        polled.crashed.push((id, crash.clone()));
                    }
                    let progress = tab.load_progress;
                    let reading = tab.reading();
                    polled.changed |= tab.update(update);
                    // A later update in this batch can pause the clip or switch tabs.
                    if visible_playback {
                        tab.see_player();
                    }
                    if reading && !tab.reading() {
                        sync_views = true;
                        polled.changed = true;
                    }
                    polled.progress_changed |= tab.load_progress != progress;
                    let started = !progress.resetting && tab.load_progress.resetting;
                    if committed {
                        // Menus and install reminders belong to the previous document,
                        // even when a reload commits the same URL.
                        polled.menus.retain(|(owner, _)| *owner != id);
                        for (_, tabs) in &mut polled.extension_installs {
                            tabs.retain(|&tab| tab != id);
                        }
                        polled.committed.push((
                            id,
                            tab.profile(),
                            tab.committed_url.clone(),
                            tab.title.clone(),
                        ));
                    }
                    if title_reported
                        && !tab.committed_url.is_empty()
                        && tab.url == tab.committed_url
                    {
                        polled.titles.push((
                            tab.profile(),
                            tab.committed_url.clone(),
                            tab.title.clone(),
                        ));
                    }
                    if let Some(due) = tab.player_deadline() {
                        self.note_player_deadline(due);
                    }
                    if started {
                        self.resetting_loads.insert(id);
                    }
                    if session_changed {
                        self.mark_session_changed();
                    }
                    if committed {
                        self.apply_committed_zoom(id);
                    }
                    if suggestions_changed {
                        self.bump_tabs_revision();
                    }
                }
                Update::DownloadPrompt(id, request, filename) => {
                    let page = if let Some(index) = tab_index {
                        Some(&mut self.tabs[index])
                    } else {
                        views::auxiliary(
                            &mut self.peek,
                            &mut self.extension_sidebar,
                            &mut self.hidden_sidebars,
                        )
                        .find(|page| page.id() == id)
                    };
                    if let Some(page) = page.filter(|page| page.engine.opened) {
                        page.engine.download_prompts.push_back((request, filename));
                        self.download_prompts_pending = true;
                    }
                }
                Update::DownloadPathRejected(_) => {
                    polled.download_path_rejected = true;
                    polled.changed = true;
                }
                Update::FormPicker(id, picker) => {
                    polled.form_pickers.push((id, picker));
                    polled.changed = true;
                }
                Update::CloseDecision(id, approved) => {
                    if let Some(tab) = self.tab_mut(id)
                        && std::mem::take(&mut tab.awaiting_close)
                    {
                        polled.close_decisions.push((id, approved));
                        polled.changed = true;
                    }
                }
                Update::Thumbnail(id, thumbnail) => {
                    if let Some(tab) = self.page_mut(id)
                        && !tab.is_internal()
                        && let Some(surface) = tab.surface.current()
                        && thumbnail.get(surface).is_some()
                    {
                        tab.thumbnail = Some(thumbnail);
                        polled.thumbnails_ready.push(id);
                    }
                }
                Update::Peek(source, url, request) => {
                    polled.changed |= self.open_peek(source, url, request);
                }
                Update::WindowLink(source, url, request) => {
                    if self.can_open_window(source, &url) {
                        polled.window_links.push((source, url, request));
                    } else {
                        self.discard_prepared(source, request);
                    }
                }
                Update::MiniLink(source, url, request) => {
                    if self.can_open_link_tab(source, &url) {
                        polled.mini_links.push((source, url, request));
                    } else {
                        self.discard_prepared(source, request);
                    }
                }
                Update::Popup(source, request, activate, mini) => {
                    if self.page(source).is_some_and(|tab| !tab.is_internal()) {
                        if mini || self.input.cmd_press {
                            polled.popups.push((source, request, activate));
                        } else {
                            self.insert_popup(source, request, activate);
                            polled.changed = true;
                        }
                    }
                }
                Update::ExtensionPopup(source, request, name) => {
                    polled.changed |= self.open_extension_popup(source, request, name);
                }
                Update::ExtensionSidebarOpen(source, request, name) => {
                    self.open_extension_sidebar(source, request, name);
                    polled.changed = true;
                }
                Update::ExtensionSidebarVisibility(id, visible) => {
                    self.set_sidebar_visible(id, visible);
                    polled.changed = true;
                }
                Update::ExtensionSidebarClosed(id) => {
                    self.sidebar_closed(id);
                    polled.changed = true;
                }
                Update::ExtensionMeasure(id, size) | Update::ExtensionSize(id, size) => {
                    if let Some(popup) = self
                        .peek
                        .as_mut()
                        .filter(|p| p.page.id() == id)
                        .and_then(|p| p.extension.as_mut())
                    {
                        let preferred = size.map(|n| n as f32);
                        let resize_popup = popup.preferred != preferred;
                        sync_views |= resize_popup;
                        popup.preferred = preferred;
                        let was_ready = popup.ready;
                        popup.ready |= matches!(update, Update::ExtensionSize(..));
                        if !popup.ready {
                            popup_layout = Some((id, size));
                        }
                        polled.changed |= popup.ready && (resize_popup || !was_ready);
                    }
                }
                Update::SourceTab(source, request, activate) => {
                    if self.page(source).is_some() {
                        self.insert_popup(source, request, activate);
                        polled.changed = true;
                    }
                }
                Update::Screenshot(id, result) => {
                    let saved = result.is_ok();
                    if let Some(owner) = self.finish_screenshot(id, result) {
                        polled.downloads_changed.push(owner);
                        polled.screenshots.push((owner, saved));
                        polled.changed = true;
                    }
                }
                Update::Activate(id) => polled.activate = Some(id),
                Update::PopupClosed(id) => {
                    if self.peek.as_ref().is_some_and(|p| p.page.id() == id) {
                        self.dismiss_peek();
                    } else {
                        self.close_tab(id);
                    }
                    polled.changed = true;
                }
                Update::NewTab(source, url, request, activate) => {
                    let activate = activate != self.switch_to_link_tabs;
                    // The new tab browses with its opener's profile, in the opener's space,
                    // whichever space is on screen by the time the engine asks.
                    if self.can_open_link_tab(source, &url) {
                        if let Some(tab) = self.insert_prepared(source, url, request, activate)
                            && !activate
                            && self.selection.active() != Some(tab)
                        {
                            polled.background_tabs.push(tab);
                        }
                        polled.changed = true;
                    } else {
                        self.discard_prepared(source, request);
                    }
                }
                Update::FindSelection(id, request_id, text)
                    if self.tab(id).is_some_and(|tab| !tab.is_internal()) =>
                {
                    polled.find_selections.push((id, request_id, text));
                    polled.changed = true;
                }
                Update::FindSelection(..) => {}
                Update::DevTools(id, document, event) => {
                    let Some(index) = tab_index else { continue };
                    let tab = &mut self.tabs[index];
                    let Some(tools) = &mut tab.devtools else {
                        continue;
                    };
                    polled.changed |= self.selection.active() == Some(id)
                        && !self.window.suspended
                        && !tab.web_fullscreen
                        && tools.affects_view(document, &event);
                    if let Some(command) = tools.receive(document, *event) {
                        self.inspect(id, command);
                    }
                }
                Update::ElementOverlay(id, request, json) => {
                    if self.input_page() == Some(id) {
                        polled.element_overlays.push((id, request, json));
                    }
                }
                Update::Reader(id, request, snapshot) => {
                    self.receive_reader(id, request, snapshot, &mut polled);
                }
                Update::PickedElement(id, request, path) => {
                    if self.input_page() == Some(id) {
                        polled.picked_elements.push((id, request, path));
                    }
                }
                Update::PointerLock(id, locked) => self.page_pointer_lock(id, locked),
                Update::ContextMenu(id, menu) if self.selection.active() == Some(id) => {
                    polled.menus.push((id, menu));
                    polled.changed = true;
                }
                Update::ValidationMessage(id, message) => {
                    if self.input_page() == Some(id) && !message.is_empty() {
                        polled.validation_message = Some(message);
                        polled.changed = true;
                    }
                }
                Update::Clipboard(id, text) if self.input_page() == Some(id) => {
                    polled.clipboard = Some(text);
                    // A text copy is newer than an image from the same batch, so the older
                    // image must not replace it. An image arriving later still wins.
                    polled.clipboard_image = None;
                }
                Update::ContextImage(id, image) if self.page(id).is_some() => {
                    polled.clipboard_image = Some(image);
                    polled.changed = true;
                }
                Update::ContextImage(..) | Update::ContextMenu(..) | Update::Clipboard(..) => {}
                Update::Failed(_) => unreachable!("terminal failures are shared by the engine"),
                Update::Download(id, update, origin) => {
                    let container = match origin {
                        elaris_core::context::ContextKey::Persistent(_, id) => id,
                        elaris_core::context::ContextKey::Private(_) => {
                            elaris_core::context::ContainerId::DEFAULT
                        }
                    };
                    let mut downloads = self.downloads_of(profile);
                    let revision = downloads.revision(self.private);
                    if let Some(notice) = downloads.apply_in(id, update, self.private, container) {
                        polled.download_notices.insert(id, (profile, notice));
                    }
                    if downloads.revision(self.private) != revision {
                        polled.downloads_changed.push(profile);
                        polled.changed = true;
                    }
                }
                Update::DownloadStartFailed(id, error, _) => {
                    self.downloads_of(profile).record_error(id, error, true);
                    polled.downloads_changed.push(profile);
                    polled.changed = true;
                }
                Update::DownloadActionFailed(id, error, _) => {
                    self.downloads_of(profile).record_error(id, error, false);
                    polled.downloads_changed.push(profile);
                    polled.changed = true;
                }
                Update::DownloadDirectoryFailed(error, _) => {
                    polled.download_directory_errors.push((profile, error));
                    polled.changed = true;
                }
                Update::ContentBlockerRulesRejected(error, _) => {
                    polled.content_blocker_rules_errors.push(error);
                    polled.changed = true;
                }
                Update::Processes(id, processes) => {
                    polled.processes = Some((id, processes));
                }
                Update::EndProcessFailed(id, error) => {
                    polled.processes_error = Some((id, error));
                }
                Update::WindowRequest(..)
                | Update::ExtensionIcon(_)
                | Update::ExtensionBindings(_)
                | Update::PrivateDownloadsForgotten(_)
                | Update::Restarted(_) => {
                    unreachable!("shared by the engine")
                }
                Update::ExtensionInstalled(generation, name, tabs) => {
                    if self.engine.as_ref().map(Engine::generation) == Some(generation) {
                        polled.extension_installs.push((name, tabs));
                    }
                }
                Update::Extensions(id, generation, target, list) => {
                    if self.engine.as_ref().map(Engine::generation) == Some(generation) {
                        polled.extensions.push((id, target, list));
                    }
                }
                Update::ViewReset(..) => unreachable!("view reset barriers are handled above"),
            }
        }
        for (id, kept, blockers) in sleep_replies {
            self.finish_sleep(id, kept, blockers);
        }
        if sync_views {
            self.sync_engine();
        }
        if let Some((id, size)) = popup_layout
            && self.peek.as_ref().is_some_and(|peek| peek.page.id() == id)
        {
            self.send(id, ViewCommand::PopupLayout(size));
        }
        if let Some((revision, error)) = self
            .engine
            .as_ref()
            .and_then(|engine| engine.failure_after(self.engine_failure_revision))
        {
            self.engine_failure_revision = revision;
            polled.engine_failed = Some(error.clone());
            self.fail(error);
            polled.changed = true;
        }
        polled.fetched = self.finish_fetches();
        polled.changed |= !polled.fetched.is_empty();
        let split = self.displayed_split();
        let single = [self.selection.active()];
        let panes = split.as_ref().map_or(single.as_slice(), |s| s.panes());
        for &id in panes.iter().flatten() {
            if let Some(tab) = self.tab_mut(id)
                && polled.poll_surface(tab)
            {
                crate::startup_perf::mark_once("first_usable_webview_frame");
            }
        }
        for page in self.peek.iter_mut().map(|p| p.page.as_mut()).chain(
            self.extension_sidebar
                .iter_mut()
                .filter(|p| p.visible)
                .map(|p| p.page.as_mut()),
        ) {
            polled.poll_surface(page);
        }
        if self.take_download_change() {
            polled.changed = true;
            polled.downloads_changed.push(active);
        }
        polled
            .downloads_changed
            .sort_unstable_by_key(|profile| profile.raw());
        polled.downloads_changed.dedup();
        polled
    }

    pub(crate) fn can_open_link_tab(&self, source: TabId, url: &str) -> bool {
        self.page(source).is_some_and(|tab| !tab.is_internal())
            && self.opener_space(source).is_some()
            && !InternalRoute::is_internal_address(url)
    }

    /// A replaced sidebar still owns its pending navigations until its view closes.
    pub(crate) fn discard_prepared(&self, source: TabId, request: u64) {
        let owner = self
            .page(source)
            .or_else(|| self.sidebar_pages().find(|page| page.id() == source));
        if let Some(engine) = owner.and_then(|page| page.handle(&self.engines)) {
            engine.send(Command::View(source, ViewCommand::DiscardPrepared(request)));
        }
    }

    fn owns_view(&self, id: TabId) -> bool {
        self.page(id).is_some()
            || self.hidden_sidebars.iter().any(|p| p.page.id() == id)
            || self.fetch_ids().any(|fetch| fetch == id)
    }

    pub(crate) fn set_hosted_pages_allowed(&mut self, allowed: bool) {
        if std::mem::replace(&mut self.hosted_pages_allowed, allowed) != allowed {
            self.sync_engine();
        }
    }

    /// Asks the engine to describe its processes for the Task Manager in `tab`. Returns false
    /// without an engine, which has no processes to describe.
    pub(crate) fn request_processes(&self, tab: TabId) -> bool {
        self.tab_engine(tab)
            .is_some_and(|engine| engine.application().request_processes(tab))
    }

    /// Asks the engine to do `action` and list the installed extensions after.
    /// Returns false without a running engine.
    pub(crate) fn manage_extensions(
        &self,
        tab: TabId,
        target: ExtensionTarget,
        action: elaris::ladybird::ExtensionManagement,
    ) -> bool {
        self.extension_engine(tab)
            .map(|engine| {
                engine.application().send(Command::Extensions(
                    tab,
                    engine.generation(),
                    target,
                    action,
                ))
            })
            .is_some()
    }

    /// The Default profile's handle, whose extensions see and change windows, private ones too.
    /// None in a window that does not use that profile.
    pub(crate) fn extension_window_engine(&self) -> Option<&Engine> {
        self.engines
            .get(&ProfileId::DEFAULT)
            .filter(|_| self.engine_error.is_none())
    }

    /// The Default profile's handle, for its own extension controls in `tab`. None for a tab of
    /// another profile, in a private window, or once the engine failed.
    pub(crate) fn extension_engine(&self, tab: TabId) -> Option<&Engine> {
        self.default_extension_engine()
            .filter(|_| self.extensions_allowed(tab))
    }

    /// Native pages have no registered view, so check their owner before using app authority.
    pub(crate) fn extensions_allowed(&self, id: TabId) -> bool {
        !self.private && self.tab(id).is_some_and(Tab::default_context)
    }

    fn default_extension_engine(&self) -> Option<&Engine> {
        self.engines
            .get(&ProfileId::DEFAULT)
            .filter(|engine| self.engine_error.is_none() && engine.manages_extensions())
    }

    pub(crate) fn extension_icons(&self) -> Option<crate::engine::ExtensionIcons> {
        self.default_extension_engine()
            .map(crate::engine::Engine::extension_icons)
    }

    /// Ends the engine process with Ladybird's child ID `id`, for the Task Manager in `tab`.
    pub(crate) fn end_process(&self, tab: TabId, id: u64, pid: i64) {
        if let Some(engine) = self.tab_engine(tab) {
            engine.application().send(Command::EndProcess(tab, id, pid));
        }
    }
}

impl Polled {
    fn poll_surface(&mut self, tab: &mut Tab) -> bool {
        let Some(surface) = tab.surface.current() else {
            return false;
        };
        let frames = surface.frames();
        let previous = std::mem::replace(&mut tab.engine.frames, frames);
        let first = previous == 0 && frames != 0;
        self.animating |= previous != frames;
        #[cfg(any(test, target_os = "macos", target_os = "linux"))]
        if surface.gpu.is_some() {
            self.changed |= first;
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(gpu) = &surface.gpu {
                let bitmap = gpu.shows_bitmap();
                self.changed |= std::mem::replace(&mut tab.engine.bitmap, bitmap) != bitmap;
            }
            let failed = surface.graphics_error();
            self.changed |= std::mem::replace(&mut tab.engine.graphics_error, failed) != failed;
            if failed && tab.loading {
                tab.update(crate::engine::TabUpdate::Loading(false));
                self.changed = true;
            }
        }
        first
    }
}

fn should_host_layer(
    hosted_pages_allowed: bool,
    embedded: bool,
    surface_can_host: bool,
    window_suspended: bool,
) -> bool {
    hosted_pages_allowed
        && !embedded
        && surface_can_host
        // A macOS CALayerHost holds the page's only visible frame. Keep it attached while a
        // native popup temporarily makes the window resign key; visibility still pauses painting.
        && (cfg!(target_os = "macos") || !window_suspended)
}

#[cfg(test)]
mod tests {
    use super::should_host_layer;

    #[test]
    fn process_samples_do_not_request_a_browser_rebuild() {
        let mut browser = crate::browser::Browser::default();
        let (engine, fake) = crate::engine::Engine::fake();
        browser.connect(engine);
        let tab = browser.open_tab("example.com").unwrap();
        browser.poll();
        fake.updates
            .send(crate::engine::Update::Processes(tab, Ok(Vec::new())))
            .unwrap();
        let polled = browser.poll();
        assert!(polled.processes.is_some());
        assert!(!polled.changed);
    }

    #[test]
    fn suspension_keeps_a_mac_page_layer_attached() {
        assert_eq!(
            should_host_layer(true, false, true, true),
            cfg!(target_os = "macos")
        );
    }

    #[test]
    fn page_layer_requirements_still_apply_while_suspended() {
        assert!(!should_host_layer(false, false, true, true));
        assert!(!should_host_layer(true, true, true, true));
        assert!(!should_host_layer(true, false, false, true));
    }
}
