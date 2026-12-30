// SPDX-License-Identifier: GPL-3.0-only

use super::{Event, FindResult, Runtime, TabId, TabUpdate, Update, perf, show_frame, thumbnails};
use elaris_core::context::{ContextKey, NativeSessionId};

fn queue_frame(painted: &mut Vec<(TabId, bool)>, tab: TabId, sample: bool) {
    if let Some((_, queued)) = painted.iter_mut().find(|(id, _)| *id == tab) {
        *queued = sample;
    } else {
        painted.push((tab, sample));
    }
}

impl Runtime {
    /// Frees the surfaces Rune's GPU has finished with, and shows the frames that waited for one.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn release_gpu_frames(&mut self) -> Vec<Update> {
        let mut updates = Vec::new();
        for (&tab, view) in &mut self.views {
            let Some(gpu) = &view.surface.gpu else {
                continue;
            };
            #[cfg(target_os = "linux")]
            let feedback = gpu.feedback();
            #[cfg(target_os = "linux")]
            let completed = feedback.completed;
            #[cfg(target_os = "macos")]
            let completed = gpu.completed();
            if completed > view.released_serial {
                view.released_serial = completed;
                let _ = view.view.release_frames(completed);
            }
            #[cfg(target_os = "linux")]
            {
                view.gpu_waiting |= feedback.host_failed;
                if let Some(refresh) = feedback.refresh
                    && view.visible
                    && view.hosted
                    && gpu.subsurface_shown()
                {
                    view.view.did_refresh_display(
                        refresh.output,
                        refresh.time_ns,
                        refresh.interval_ns,
                    );
                }
                if gpu.presentation_failed() {
                    continue;
                }
                if feedback.rune_failed {
                    let serial = view
                        .view
                        .frame()
                        .ok()
                        .flatten()
                        .map_or(0, |frame| frame.serial);
                    view.fail_presentation(serial, "Vulkan could not import the page frame");
                    continue;
                }
                // A frame waits for a surface to come free, or for its subsurface buffer to be made.
                if let Some(ready) = feedback.buffer_ready {
                    if !ready {
                        continue;
                    }
                    view.gpu_waiting = true;
                }
            }
            if std::mem::take(&mut view.gpu_waiting) {
                #[cfg(target_os = "linux")]
                view.gate.replay_current_frame();
                if let Err(error) = show_frame(view, false, &mut self.bitmap_spare) {
                    updates.push(Update::Tab(tab, TabUpdate::Error(error)));
                }
                self.hidden_frames_dirty |= !view.visible && view.holds_full_frame();
            }
        }
        updates
    }

    /// The container behind the bridge's number for an open session.
    fn container_of(&self, session: u64) -> Option<ContextKey> {
        self.ladybird
            .context_of(NativeSessionId(session.try_into().ok()?))
    }

    /// Turns the events Ladybird raised into updates, showing each tab's new frame if it has
    /// one. Events from views that have closed since are dropped.
    pub(super) fn collect_updates(&mut self) -> Vec<Update> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut updates = self.release_gpu_frames();
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let mut updates = Vec::new();
        let events = std::mem::take(&mut *self.events.borrow_mut());
        let mut painted: Vec<(TabId, bool)> = Vec::new();
        let mut surface_size_changed = false;
        for (id, event) in events {
            if let Event::WindowRequest(id, request) = event {
                let request = request
                    .ok_or("Invalid window request")
                    .and_then(|mut request| {
                        if request.session != 0 {
                            let container = self.container_of(request.session);
                            request.container = Some(container.ok_or("Window not found")?);
                        }
                        Ok(request)
                    });
                match request {
                    Ok(request) => updates.push(Update::WindowRequest(id, request)),
                    Err(error) => self.ladybird.window_request_done(id, Err(error)),
                }
                continue;
            }
            if let Event::ExtensionBindings(mut bindings) = event {
                bindings.sessions.retain_mut(|bound| {
                    bound.container = self.container_of(bound.session);
                    bound.container.is_some()
                });
                updates.push(Update::ExtensionBindings(bindings));
                continue;
            }
            if id == 0
                && let Event::Extension(button) = event
            {
                updates.push(Update::ExtensionIcon(button));
                continue;
            }
            if let Event::Download(update) = event {
                updates.extend(self.engine_download_update(update));
                continue;
            }
            if let Event::SessionCommand(session, update) = event {
                updates.extend(self.session_download_update(session, update));
                continue;
            }
            if let Event::BrowsingDataCleared { request, cleared } = event {
                if let Some((_, reply)) = self.data_clears.remove(&request) {
                    reply.answer(if cleared {
                        Ok(())
                    } else {
                        Err("Ladybird could not clear the selected data".to_owned())
                    });
                    continue;
                }
                if let Some(tab) = self.cache_reloads.remove(&request) {
                    if cleared {
                        self.previews.remove(tab);
                        if let Some(view) = self.views.get_mut(&tab)
                            && let Err(error) = super::view_commands::apply_to_view(
                                view,
                                super::ViewCommand::ReloadBypassingCache,
                                &mut self.bitmap_spare,
                            )
                        {
                            updates.push(Update::Tab(tab, TabUpdate::Error(error)));
                        }
                    } else {
                        updates.push(Update::Tab(
                            tab,
                            TabUpdate::Error(
                                "Ladybird could not clear the cache before reloading".to_owned(),
                            ),
                        ));
                    }
                } else if !cleared {
                    elaris_core::log::warn!(
                        "engine",
                        "Ladybird could not clear the selected browsing data"
                    );
                }
                continue;
            }
            let tab = TabId::from_raw(id);
            let Some(view) = self.views.get_mut(&tab) else {
                continue;
            };
            let update = match event {
                Event::NewTab {
                    url,
                    request,
                    activate,
                } => {
                    updates.push(Update::NewTab(tab, url, request, activate));
                    continue;
                }
                Event::MiniLink { url, request } => {
                    updates.push(Update::MiniLink(tab, url, request));
                    continue;
                }
                Event::WindowLink { url, request } => {
                    updates.push(Update::WindowLink(tab, url, request));
                    continue;
                }
                Event::Peek { url, request } => {
                    updates.push(Update::Peek(tab, url, request));
                    continue;
                }
                Event::Snapshot {
                    revision,
                    frame: snapshot,
                    edge_color,
                } => {
                    if !view.accepts_snapshot(revision) {
                        continue;
                    }
                    if let Some(color) = edge_color {
                        view.surface.note_edge_color(color);
                    } else if let Some(frame) = &snapshot {
                        view.surface
                            .note_edges(frame.width, frame.height, &frame.rgba);
                    }
                    let sample = snapshot.and_then(|frame| {
                        thumbnails::snapshot(frame.width, frame.height, frame.rgba)
                    });
                    view.thumbnail_capture.completed(sample.is_some());
                    if let Some(sample) = sample {
                        updates.extend(self.previews.record(tab, view, sample));
                    }
                    continue;
                }
                Event::LoadError(error) => {
                    self.previews.restart(tab, view);
                    TabUpdate::LoadError(error)
                }
                Event::HoveredLink(url) => TabUpdate::HoveredLink(url),
                Event::Tooltip(text) => TabUpdate::Tooltip(text),
                Event::Cursor(name) => TabUpdate::Cursor(name),
                Event::PageDialog(dialog) => TabUpdate::PageDialog(dialog),
                Event::Authentication(request) => TabUpdate::Authentication(request),
                Event::PageCover(covered) => TabUpdate::PageCover(covered),
                Event::Popup {
                    request,
                    activate,
                    mini,
                } => {
                    updates.push(Update::Popup(tab, request, activate, mini));
                    continue;
                }
                Event::SourceTab { request, activate } => {
                    updates.push(Update::SourceTab(tab, request, activate));
                    continue;
                }
                Event::ExtensionSize {
                    width,
                    height,
                    ready,
                } => {
                    let size = [width, height];
                    if ready && !view.gate.wait_for_popup_frame(size) {
                        updates.push(Update::ExtensionSize(tab, size));
                    } else if ready && view.gate.popup_laid_out() {
                        queue_frame(&mut painted, tab, view.preview_committed);
                    } else {
                        updates.push(Update::ExtensionMeasure(tab, size));
                    }
                    continue;
                }
                Event::ExtensionPopup { request, name } => {
                    updates.push(Update::ExtensionPopup(tab, request, name));
                    continue;
                }
                Event::ExtensionSidebarOpen { request, name } => {
                    updates.push(Update::ExtensionSidebarOpen(tab, request, name));
                    continue;
                }
                Event::ExtensionSidebarVisibility(visible) => {
                    updates.push(Update::ExtensionSidebarVisibility(tab, visible));
                    continue;
                }
                Event::ExtensionSidebarClosed => {
                    updates.push(Update::ExtensionSidebarClosed(tab));
                    continue;
                }
                Event::Activate => {
                    updates.push(Update::Activate(tab));
                    continue;
                }
                Event::PopupClosed => {
                    updates.push(Update::PopupClosed(tab));
                    continue;
                }
                // Only Linux says when the page has laid out.
                Event::WebFullscreen(active) if cfg!(target_os = "linux") => {
                    if let Some(view) = self.views.get_mut(&tab) {
                        view.laying_out = Some(active);
                        view.laid_out = None;
                    }
                    TabUpdate::FullscreenAsked(active)
                }
                Event::WebFullscreen(active) => TabUpdate::WebFullscreen(active),
                Event::FullscreenLaidOut => {
                    if let Some(view) = self.views.get_mut(&tab) {
                        view.laid_out = view.laying_out.take();
                        #[cfg(target_os = "linux")]
                        if let Some(gpu) = &view.surface.gpu {
                            gpu.await_place();
                        }
                        if let Err(error) = show_frame(view, false, &mut self.bitmap_spare) {
                            updates.push(Update::Tab(tab, TabUpdate::Error(error)));
                        }
                        self.hidden_frames_dirty |= !view.visible && view.holds_full_frame();
                    }
                    continue;
                }
                Event::PlayingAudio(playing) => TabUpdate::PlayingAudio(playing),
                Event::ScreenWakeLock(held) => TabUpdate::ScreenWakeLock(held),
                Event::Playback(playback) => TabUpdate::Playback(playback),
                Event::Artwork(artwork) => TabUpdate::Artwork(artwork),
                Event::Crashed(crash) => TabUpdate::Crashed(crash),
                Event::Translation(translation) => TabUpdate::Translation(translation),
                Event::Discarded { kept, blockers } => TabUpdate::Slept { kept, blockers },
                Event::WheelResult {
                    cancelled,
                    scrolled_horizontally,
                } => TabUpdate::WheelResult {
                    cancelled,
                    scrolled_horizontally,
                },
                Event::RemoteLayer { context_id } => TabUpdate::RemoteLayer(context_id),
                Event::PermissionPrompt(prompt) => TabUpdate::PermissionPrompt(prompt),
                Event::ExternalUrl(request) => TabUpdate::ExternalUrl(request),
                Event::Passkey(prompt) => TabUpdate::Passkey(prompt),
                Event::Accessibility(event) => TabUpdate::Accessibility(event),
                Event::PermissionUse { key, visible } => {
                    let Some(kind) = elaris_core::permissions::PermissionKind::from_key(&key)
                    else {
                        continue;
                    };
                    TabUpdate::PermissionUse(kind, visible)
                }
                Event::DownloadPrompt(request, filename) => {
                    updates.push(Update::DownloadPrompt(tab, request, filename));
                    continue;
                }
                Event::FormPicker(picker) => {
                    updates.push(Update::FormPicker(tab, picker));
                    continue;
                }
                Event::CloseDecision(approved) => {
                    updates.push(Update::CloseDecision(tab, approved));
                    continue;
                }
                Event::ContextMenu(menu) => {
                    updates.push(Update::ContextMenu(tab, menu));
                    continue;
                }
                Event::ValidationMessage(message) => {
                    updates.push(Update::ValidationMessage(tab, message));
                    continue;
                }
                Event::Clipboard(text) => {
                    updates.push(Update::Clipboard(tab, text));
                    continue;
                }
                Event::PointerLock(locked) => {
                    updates.push(Update::PointerLock(tab, locked));
                    continue;
                }
                Event::ImeCaret(rect) => TabUpdate::ImeCaret(rect),
                Event::Navigation(_) | Event::NavigationCommitted(_) => {
                    self.previews.navigate(tab, view);
                    // A ready-to-paint notification earlier in this batch predates this event.
                    if let Some((_, sample)) = painted.iter_mut().find(|(id, _)| *id == tab) {
                        *sample = false;
                    }
                    match event {
                        Event::Navigation(url) => {
                            view.preview_committed = false;
                            TabUpdate::Navigation(url)
                        }
                        Event::NavigationCommitted(url) => {
                            view.has_committed_document = true;
                            view.preview_committed = true;
                            view.background_color = None;
                            self.cancel_install_reminders(tab);
                            TabUpdate::NavigationCommitted(url)
                        }
                        _ => unreachable!(),
                    }
                }
                Event::DocumentUrl(url) => TabUpdate::DocumentUrl(url),
                Event::SearchHost { request, url } => TabUpdate::SearchHost { request, url },
                Event::Title(title) => TabUpdate::Title(title),
                Event::Loading(loading) => {
                    if !loading {
                        self.previews.restart(tab, view);
                    }
                    TabUpdate::Loading(loading)
                }
                Event::Extension(button) => TabUpdate::Extension(button),
                Event::ExtensionPrompt(prompt) => TabUpdate::ExtensionPrompt(prompt),
                Event::Favicon(favicon) => TabUpdate::Favicon(favicon),
                Event::ThemeColor(color) => TabUpdate::ThemeColor(color),
                Event::BackgroundColor(color) => {
                    if view.background_color == color {
                        continue;
                    }
                    view.background_color = color;
                    TabUpdate::BackgroundColor(color)
                }
                Event::FindResult {
                    request_id,
                    current_match_index,
                    total_match_count,
                } => TabUpdate::FindResult {
                    request_id,
                    result: FindResult {
                        current_match_index,
                        total_match_count,
                    },
                },
                Event::Screenshot(result) => {
                    updates.push(Update::Screenshot(tab, result));
                    continue;
                }
                Event::ContextImage(image) => {
                    if let Some(image) = image {
                        updates.push(Update::ContextImage(tab, image));
                    }
                    continue;
                }
                Event::SelectedText { request_id, text } => {
                    updates.push(Update::FindSelection(tab, request_id, text));
                    continue;
                }
                Event::DevTools(document, json) => {
                    let event = serde_json::from_str(&json).unwrap_or_else(|_| {
                        elaris::engine_api::devtools::Event::Error {
                            message: "Could not read the inspector response.".into(),
                        }
                    });
                    updates.push(Update::DevTools(tab, document, Box::new(event)));
                    continue;
                }
                Event::ElementOverlay(request, json) => {
                    updates.push(Update::ElementOverlay(tab, request, json));
                    continue;
                }
                Event::Reader(request, snapshot) => {
                    updates.push(Update::Reader(tab, request, snapshot));
                    continue;
                }
                Event::PickedElement { request_id, path } => {
                    updates.push(Update::PickedElement(tab, request_id, path));
                    continue;
                }
                Event::NavigationItems { request, items } => {
                    TabUpdate::NavigationItems { request, items }
                }
                Event::History { back, forward } => TabUpdate::History { back, forward },
                Event::Download(_) | Event::SessionCommand(..) => {
                    unreachable!("download events are handled above")
                }
                Event::BrowsingDataCleared { .. }
                | Event::WindowRequest(..)
                | Event::ExtensionBindings(_) => {
                    unreachable!("browser-level events are handled above")
                }
                Event::ReadyToPaint => {
                    queue_frame(&mut painted, tab, view.preview_committed);
                    continue;
                }
            };
            updates.push(Update::Tab(tab, update));
        }
        for (tab, sample) in painted {
            let Some(view) = self.views.get_mut(&tab) else {
                continue;
            };
            let new_hidden_frame = self.hidden_order.is_some()
                && !view.visible
                && !view.showing_fallback
                && !view.holds_full_frame();
            let previous_size = perf::enabled().then(|| view.surface.pixels.size());
            match show_frame(view, sample, &mut self.bitmap_spare) {
                Ok(Some(sample)) => {
                    updates.extend(self.previews.record(tab, view, sample));
                }
                Ok(None) => {}
                Err(error) => updates.push(Update::Tab(tab, TabUpdate::Error(error))),
            }
            if sample && view.visible {
                self.previews.after_paint(tab, view);
            }
            self.hidden_frames_dirty |= new_hidden_frame && view.holds_full_frame();
            // A kept GPU frame pins its store once Ladybird paints past it.
            self.hidden_frames_dirty |= view.skips_hidden_frames();
            surface_size_changed |=
                previous_size.is_some_and(|size| size != view.surface.pixels.size());
        }
        self.previews.refresh(&mut self.views, &mut updates);
        for (&tab, view) in &mut self.views {
            if let Some(size) = view.gate.take_painted_popup() {
                updates.push(Update::ExtensionSize(tab, size));
            }
            // With the page's first frame in its new layout, so the window switches to both at once.
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if !view.gpu_waiting
                && let Some(active) = view.laid_out.take()
            {
                updates.push(Update::Tab(tab, TabUpdate::WebFullscreen(active)));
            }
        }
        if surface_size_changed {
            self.report_surfaces();
        }
        updates
    }
}
