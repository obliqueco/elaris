// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Arc, BitmapSpare, BrowsingContextId, CLOSE_GRACE, ClearReply, ContextKey, Duration, Event,
    FrameGate, HashMap, Instant, ProfileLease, Runtime, Surface, TabId, ThumbnailCapture, Timing,
    View, ViewContext, WebView,
};
use elaris_core::extension_access::ExtensionAccess;

impl Runtime {
    /// Removes a view and its UI-owned callback events before its tab ID can be reused.
    pub(super) fn close_view(&mut self, tab: TabId) {
        self.bitmap_spare = BitmapSpare::default();
        let closed_private = self
            .views
            .remove(&tab)
            .is_some_and(|view| view.view.is_private());
        if closed_private && !self.views.values().any(|view| view.view.is_private()) {
            // The last private view is gone; the next private window starts empty.
            self.private_force_dark_overrides.clear();
            if let Err(error) = self.ladybird.reset_private_session() {
                elaris_core::log::warn!("engine", "could not reset the private session: {error}");
            }
        }
        // Destroying a view can raise final callbacks. Drop those with the queued ones before the
        // same tab ID can be assigned to a fresh view, while preserving browser-level events.
        self.events.borrow_mut().retain(|(view, event)| {
            *view != tab.raw()
                || matches!(
                    event,
                    Event::Download(_) | Event::BrowsingDataCleared { .. }
                )
        });
        self.pending_updates
            .retain(|update| crate::engine::update_tab(update) != Some(tab));
        self.cancel_install_reminders(tab);
        if let Some(order) = &mut self.hidden_order {
            order.retain(|id| *id != tab);
        }
        self.cache_reloads.retain(|_, reload| *reload != tab);
        self.previews.remove(tab);
    }

    pub(super) fn open(
        &mut self,
        tab: TabId,
        surface: Surface,
        context: ViewContext,
        display: elaris::engine_api::DisplayMetadata,
        preview_revision: u64,
    ) -> Result<(), String> {
        // A command sent before the browser noticed a restart can name a view this engine already opened.
        if let Some(existing) = self.views.get(&tab) {
            if existing.view.context().key() != context.key {
                return Err("tab already belongs to another session".into());
            }
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if surface.gpu.is_none() && surface.graphics_error() {
            return Err("Web pages require Vulkan DMA-BUF support".into());
        }
        let key = self.bind(context.key, context.lease)?;
        let view = self.ladybird.create_view_in(tab.raw(), display, key)?;
        if let ContextKey::Private(profile) = key {
            self.own_private_session(profile);
            self.apply_private_download_directory(profile)?;
            self.apply_private_permissions(profile)?;
        }
        if !self
            .views
            .values()
            .any(|v| v.view.context() == view.context())
            && let Some(policy) = self
                .session_settings
                .get(&key)
                .and_then(|settings| settings.shields.as_ref())
        {
            view.set_prepared_shields(policy.enabled, &policy.exceptions, Some(policy.filters()?))?;
        }
        self.insert_view(tab, view, surface, preview_revision)
    }

    /// Makes sure the native session of a context the engine does not serve by default is open,
    /// holding the profile's lease for as long as it stays open.
    pub(super) fn bind(
        &mut self,
        key: ContextKey,
        lease: Option<Arc<ProfileLease>>,
    ) -> Result<ContextKey, String> {
        let ContextKey::Persistent(profile, container) = key else {
            return Ok(key);
        };
        if key == ContextKey::DEFAULT {
            return Ok(key);
        }
        if self.retiring.contains(&key) {
            self.close_session_of(key)?;
        }
        let open = self.sessions.contains_key(&key);
        let lease = match self.sessions.get(&key) {
            Some(held) => Arc::clone(held),
            None => lease
                .filter(|lease| lease.id() == profile && lease.container_id() == container)
                .ok_or("Cannot open this page without access to its container.")?,
        };
        // Also refuses a profile whose deletion has begun, whether or not its session is open.
        let roots = lease
            .native_roots(container)
            .map_err(|error| error.to_string())?
            .ok_or("a context outside the default needs directories of its own")?;
        if open {
            return Ok(key);
        }
        self.ladybird
            .open_context_with_session(key, &roots, self.cookie_sessions.contains(key))?;
        self.cookie_sessions.insert(key);
        self.restoring.push(key);
        // A session never runs without what its profile chose for it. One that cannot be set up
        // is closed again rather than left to run on the engine's own defaults.
        self.sessions.insert(key, lease);
        self.inherit_settings(key);
        if let Err(error) = self.apply_session_settings(key) {
            if self.ladybird.close_context(key).is_ok() {
                self.sessions.remove(&key);
            }
            return Err(error);
        }
        self.apply_extension_access(key);
        Ok(key)
    }

    pub(super) fn set_extension_access(&mut self, access: ExtensionAccess) {
        let previous = std::mem::replace(&mut self.extension_access, access);
        let open: Vec<_> = self.sessions.keys().copied().collect();
        for key in open {
            let ContextKey::Persistent(profile, container) = key else {
                continue;
            };
            if !previous
                .extensions_in(profile, container)
                .eq(self.extension_access.extensions_in(profile, container))
            {
                self.apply_extension_access(key);
            }
        }
    }

    /// Runs only the extensions turned on for an open session. A failure leaves pages usable, as
    /// a session starts without any.
    fn apply_extension_access(&mut self, key: ContextKey) {
        let ContextKey::Persistent(profile, container) = key else {
            return;
        };
        let extensions: Vec<_> = self
            .extension_access
            .extensions_in(profile, container)
            .collect();
        if let Err(error) = self.ladybird.set_context_extensions(key, &extensions) {
            elaris_core::log::error!("extensions", "{error}");
        }
    }

    /// Closes the native sessions no view uses. A session a download still holds, or one that
    /// fails to close, stays open with its lease, so its profile cannot be deleted under it, and
    /// is tried again at the next pass.
    pub(super) fn retire_idle(&mut self) {
        if crate::shields::RETIRED.swap(false, std::sync::atomic::Ordering::Acquire) {
            for settings in self.session_settings.values_mut() {
                if let Some(policy) = &mut settings.shields {
                    policy.release_if_retired();
                }
            }
        }
        let wanted = |key: ContextKey| {
            let ContextKey::Persistent(profile, container) = key else {
                return true;
            };
            let id = BrowsingContextId::Persistent(profile, container);
            self.views.values().any(|view| view.view.context() == id)
                // Closing another session pumps native events. A completed transfer can
                // still have its final update queued for the next collect_updates pass.
                || self.native_download_ids.keys().any(|(owner, _)| *owner == Some(key))
                || self.data_clears.values().any(|(owner, _)| *owner == key)
                || self
                    .native_download_ids
                    .keys()
                    .any(|(session, _)| *session == Some(key))
        };
        let idle: Vec<ContextKey> = self
            .sessions
            .keys()
            .copied()
            .filter(|key| !wanted(*key))
            .collect();
        for key in idle {
            match self.close_session_of(key) {
                Ok(()) => {}
                // A download or a late callback still holds it. Not a failure to report.
                Err(error)
                    if error == "session in use" || error == "session still owns downloads" => {}
                Err(error) => {
                    if error == "session still draining" {
                        self.retiring.insert(key);
                    }
                    elaris_core::log::warn!("engine", "could not retire a session: {error}");
                }
            }
        }
    }

    /// Closes a context's native session and forgets everything kept for it. It stays registered,
    /// with its lease, if Ladybird cannot close it yet.
    fn close_session_of(&mut self, key: ContextKey) -> Result<(), String> {
        self.ladybird.close_context(key)?;
        self.sessions.remove(&key);
        self.retiring.remove(&key);
        if matches!(key, ContextKey::Persistent(_, id) if id != elaris_core::context::ContainerId::DEFAULT)
        {
            self.session_settings.remove(&key);
        }
        // A reopened session numbers its transfers again from the start.
        self.native_download_ids
            .retain(|(session, _), _| *session != Some(key));
        self.native_ids_by_download.retain(|id, (session, _)| {
            if *session != Some(key) {
                return true;
            }
            self.downloads.remove(id);
            false
        });
        Ok(())
    }

    /// Starts showing `view`'s frames in `surface`, in the GPU's memory where it can.
    pub(super) fn insert_view(
        &mut self,
        tab: TabId,
        #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))] mut view: WebView,
        #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))]
        mut surface: Surface,
        preview_revision: u64,
    ) -> Result<(), String> {
        view.set_download_prompt(
            self.download_prompts
                .contains(&view.context().key().profile()),
        );
        if view.is_private() {
            let sites = self.private_force_dark_engine_sites();
            self.ladybird
                .set_private_force_dark(self.force_dark && self.dark, &sites)?;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(gpu) = &mut surface.gpu {
            gpu.tab = Some(tab);
            #[cfg(target_os = "linux")]
            gpu.begin_view();
            view.set_gpu_frames(true)?;
            let waker = match &self.gpu_waker {
                Some(waker) => std::sync::Arc::clone(waker),
                None => {
                    let waker = std::sync::Arc::new(self.ladybird.waker()?);
                    self.gpu_waker = Some(std::sync::Arc::clone(&waker));
                    waker
                }
            };
            gpu.on_completed(move || waker.wake());
        }
        #[cfg(target_os = "linux")]
        if surface.gpu.is_none() {
            if surface.graphics_error() {
                return Err("Web pages require Vulkan DMA-BUF support".into());
            }
            if !super::super::gpu::bitmaps_allowed() && !cfg!(test) {
                return Err("Web pages require a GPU surface".into());
            }
            if super::super::gpu::enabled() {
                view.set_gpu_frames(false)?;
            }
        }
        self.views.insert(
            tab,
            View {
                view,
                gate: FrameGate::new(surface.extension_popup),
                surface,
                visible: true,
                showing_fallback: false,
                has_committed_document: false,
                preview_revision,
                preview_committed: false,
                background_color: None,
                thumbnail_capture: ThumbnailCapture::default(),
                timing: Timing::default(),
                #[cfg(target_os = "linux")]
                frame_route: None,
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                released_serial: 0,
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                gpu_waiting: false,
                hosted: false,
                laying_out: None,
                laid_out: None,
            },
        );
        Ok(())
    }

    /// A request id for a browsing-data clear that nothing else is waiting on.
    pub(super) fn next_clear_request(&mut self) -> u64 {
        loop {
            let request = self.next_clear_request;
            self.next_clear_request = request.wrapping_add(1).max(1);
            if !self.cache_reloads.contains_key(&request)
                && !self.data_clears.contains_key(&request)
            {
                return request;
            }
        }
    }

    /// Clears one session's data, the engine's own when `scope` is `None`, and answers `reply`
    /// once Ladybird says how it went.
    pub(super) fn clear_data(
        &mut self,
        scope: Option<crate::engine::SessionScope>,
        since: Option<i64>,
        data: elaris::engine_api::BrowsingData,
        reply: ClearReply,
    ) {
        let request = self.next_clear_request();
        let key = scope
            .as_ref()
            .map_or(ContextKey::DEFAULT, |scope| scope.key);
        let started = match scope {
            None => self.ladybird.clear_browsing_data(since, data, request),
            Some(scope) => self
                .bind(key, Some(scope.lease))
                .and_then(|key| self.ladybird.clear_context_data(key, since, data, request)),
        };
        match started {
            Ok(()) => {
                self.data_clears.insert(request, (key, reply));
            }
            Err(error) => {
                elaris_core::log::warn!("engine", "could not clear browsing data: {error}");
                reply.answer(Err(error));
            }
        }
    }

    /// Stop page activity before erasing persistent data, then clear each profile's data in its
    /// own session. Only the engine thread pumps Ladybird.
    pub(super) fn clear_on_quit(
        &mut self,
        profiles: Vec<(
            Option<crate::engine::SessionScope>,
            elaris::engine_api::BrowsingData,
        )>,
    ) -> Result<(), String> {
        self.views.clear();
        self.ladybird.suspend_downloads()?;
        let close_deadline = Instant::now() + CLOSE_GRACE;
        while let Some(left) = close_deadline.checked_duration_since(Instant::now()) {
            self.ladybird.wait(Some(left))?;
        }
        let mut failures = Vec::new();
        let mut pending = HashMap::new();
        for (scope, data) in profiles {
            let request = self.next_clear_request();
            let started = match &scope {
                None => self.ladybird.clear_browsing_data(None, data, request),
                Some(scope) => self
                    .bind(scope.key, Some(Arc::clone(&scope.lease)))
                    .and_then(|key| self.ladybird.clear_context_data(key, None, data, request)),
            };
            let key = scope.map_or(ContextKey::DEFAULT, |scope| scope.key);
            match started {
                Ok(()) => {
                    pending.insert(request, key);
                }
                Err(error) => failures.push(format!("{key:?}: {error}")),
            }
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        while !pending.is_empty() {
            let events = std::mem::take(&mut *self.events.borrow_mut());
            for (_, event) in events {
                if let Event::BrowsingDataCleared { request, cleared } = event
                    && let Some(key) = pending.remove(&request)
                    && !cleared
                {
                    failures.push(format!(
                        "{key:?}: Ladybird could not clear the selected data"
                    ));
                }
            }
            if pending.is_empty() {
                break;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                failures.extend(
                    pending.values().map(|key| {
                        format!("{key:?}: Ladybird did not confirm the cleanup in time")
                    }),
                );
                break;
            };
            self.ladybird.wait(Some(left))?;
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }
}
