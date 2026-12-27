// SPDX-License-Identifier: GPL-3.0-only

//! Native sessions for the contexts a profile owns.
use super::*;
use elaris_core::context::{BrowsingContextId, ContainerId, NativeSessionId};
use std::time::Instant;

unsafe extern "C" {
    fn elaris_ladybird_open_session_with_cookies(
        bridge: *mut RawBridge,
        data: *const std::ffi::c_char,
        cache: *const std::ffi::c_char,
        restore_session_cookies: i32,
        id: *mut u64,
    ) -> i32;
    fn elaris_ladybird_session_view(
        bridge: *mut RawBridge,
        id: u64,
        tab: u64,
        out: *mut *mut RawView,
    ) -> i32;
    fn elaris_ladybird_close_session(bridge: *mut RawBridge, id: u64) -> i32;
    fn elaris_ladybird_set_session_force_dark(
        bridge: *mut RawBridge,
        session: u64,
        enabled: i32,
        json: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_set_session_autoplay(
        bridge: *mut RawBridge,
        session: u64,
        default_policy: i32,
        json: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_set_session_content_blocking(
        bridge: *mut RawBridge,
        session: u64,
        enabled: i32,
        json: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_clear_session_data(
        bridge: *mut RawBridge,
        session: u64,
        since_ms: i64,
        flags: i32,
        request_id: u64,
    ) -> i32;
    fn elaris_ladybird_set_session_permission_defaults(
        bridge: *mut RawBridge,
        session: u64,
        json: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_set_session_site_permission(
        bridge: *mut RawBridge,
        session: u64,
        site: *const std::ffi::c_char,
        key: *const std::ffi::c_char,
        choice: i32,
    ) -> i32;
    fn elaris_ladybird_set_session_site_permissions(
        bridge: *mut RawBridge,
        session: u64,
        json: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_session_start_download(
        bridge: *mut RawBridge,
        session: u64,
        url: *const std::ffi::c_char,
        filename: *const std::ffi::c_char,
        id: *mut u64,
    ) -> i32;
    fn elaris_ladybird_set_session_download_directory(
        bridge: *mut RawBridge,
        session: u64,
        path: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_set_private_download_directory(
        bridge: *mut RawBridge,
        path: *const std::ffi::c_char,
    ) -> i32;
    fn elaris_ladybird_session_start_download_to(
        bridge: *mut RawBridge,
        session: u64,
        url: *const std::ffi::c_char,
        destination: *const std::ffi::c_char,
        id: *mut u64,
    ) -> i32;
    fn elaris_ladybird_pause_session_download(
        bridge: *mut RawBridge,
        session: u64,
        id: u64,
        pause: i32,
    ) -> i32;
    fn elaris_ladybird_cancel_session_download(
        bridge: *mut RawBridge,
        session: u64,
        id: u64,
    ) -> i32;
}

impl Ladybird {
    /// Opens the native session of a persistent context in the roots its profile owns.
    pub fn open_context(&mut self, key: ContextKey, roots: &ContextRoots) -> Result<(), String> {
        self.open_context_with_session(key, roots, false)
    }

    pub fn open_context_with_session(
        &mut self,
        key: ContextKey,
        roots: &ContextRoots,
        restore_session_cookies: bool,
    ) -> Result<(), String> {
        let ContextKey::Persistent(profile, container) = key else {
            return Err("only persistent contexts have roots".into());
        };
        let id = BrowsingContextId::Persistent(profile, container);
        let (data, cache) = (path_cstring(&roots.data)?, path_cstring(&roots.cache)?);
        let session = self.contexts.open_persistent(id, || {
            let mut native = 0;
            // SAFETY: Owner thread, live bridge, borrowed paths and a writable ID.
            status_result(unsafe {
                elaris_ladybird_open_session_with_cookies(
                    self.owner.raw.as_ptr(),
                    data.as_ptr(),
                    cache.as_ptr(),
                    restore_session_cookies.into(),
                    &mut native,
                )
            })?;
            Ok(NativeSessionId(
                native.try_into().map_err(|_| "invalid native ID")?,
            ))
        })?;
        self.track_downloads(session)
    }

    /// Closes the native session of a persistent context once nothing leases it.
    pub fn close_context(&mut self, key: ContextKey) -> Result<(), String> {
        let ContextKey::Persistent(profile, container) = key else {
            return Err("only persistent contexts have sessions to close".into());
        };
        let (native, _) = self
            .contexts
            .persistent_for(BrowsingContextId::Persistent(profile, container))
            .ok_or("context is not open")?;
        self.close_session(native)
    }

    /// The persistent context a native session serves, when it is open.
    pub fn context_of(&self, session: NativeSessionId) -> Option<ContextKey> {
        match *self.contexts.persistent_lease(session).ok()? {
            BrowsingContextId::Persistent(profile, container) => {
                Some(ContextKey::Persistent(profile, container))
            }
            BrowsingContextId::Ephemeral(..) => None,
        }
    }

    fn native_of(&self, key: ContextKey) -> Result<NativeSessionId, String> {
        let ContextKey::Persistent(profile, container) = key else {
            return Err("only persistent contexts have downloads of their own".into());
        };
        self.contexts
            .persistent_for(BrowsingContextId::Persistent(profile, container))
            .map(|(native, _)| native)
            .ok_or_else(|| "context is not open".into())
    }

    /// Where `key`'s session saves what nobody chose a path for: pages' downloads, screenshots and
    /// direct transfers. None is the platform Downloads directory.
    pub fn set_context_download_directory(
        &mut self,
        key: ContextKey,
        directory: Option<&Path>,
    ) -> Result<(), String> {
        self.set_native_download_directory(self.native_of(key)?, directory)
    }

    pub(super) fn set_native_download_directory(
        &mut self,
        session: NativeSessionId,
        directory: Option<&Path>,
    ) -> Result<(), String> {
        let directory = directory.map(path_cstring).transpose()?;
        let path = directory
            .as_ref()
            .map_or(std::ptr::null(), |path| path.as_ptr());
        // SAFETY: Owner thread, live bridge and a borrowed path, or null for the default.
        status_result(unsafe {
            elaris_ladybird_set_session_download_directory(
                self.owner.raw.as_ptr(),
                session.0.get(),
                path,
            )
        })
    }

    /// The same for the open private session of a profile other than the default, whose private
    /// session saves where [`Self::set_download_directory`] says.
    pub fn set_private_download_directory(
        &mut self,
        directory: Option<&Path>,
    ) -> Result<(), String> {
        let directory = directory.map(path_cstring).transpose()?;
        let path = directory
            .as_ref()
            .map_or(std::ptr::null(), |path| path.as_ptr());
        // SAFETY: Owner thread, live bridge and a borrowed path, or null for the default.
        status_result(unsafe {
            elaris_ladybird_set_private_download_directory(self.owner.raw.as_ptr(), path)
        })
    }

    /// Starts a direct transfer in `key`'s own session, saved in that session's directory.
    pub fn start_context_download(
        &mut self,
        key: ContextKey,
        url: &str,
        suggested_filename: Option<&str>,
    ) -> Result<u64, String> {
        let session = self.native_of(key)?.0.get();
        let url = CString::new(url).map_err(|_| "URL contains an interior NUL byte".to_owned())?;
        let filename = CString::new(suggested_filename.unwrap_or_default())
            .map_err(|_| "suggested filename contains an interior NUL byte".to_owned())?;
        let mut id = 0;
        // SAFETY: Owner thread, live bridge, borrowed strings and a writable ID.
        status_result(unsafe {
            elaris_ladybird_session_start_download(
                self.owner.raw.as_ptr(),
                session,
                url.as_ptr(),
                filename.as_ptr(),
                &mut id,
            )
        })?;
        Ok(id)
    }

    /// Starts a direct transfer in `key`'s own session to a destination the user chose.
    pub fn start_context_download_to(
        &mut self,
        key: ContextKey,
        url: &str,
        destination: &Path,
    ) -> Result<u64, String> {
        let session = self.native_of(key)?.0.get();
        let url = CString::new(url).map_err(|_| "URL contains an interior NUL byte".to_owned())?;
        let destination = path_cstring(destination)?;
        let mut id = 0;
        // SAFETY: Owner thread, live bridge, borrowed strings and a writable ID.
        status_result(unsafe {
            elaris_ladybird_session_start_download_to(
                self.owner.raw.as_ptr(),
                session,
                url.as_ptr(),
                destination.as_ptr(),
                &mut id,
            )
        })?;
        Ok(id)
    }

    /// Asks a search engine's suggestion address from `key`'s session, sending and keeping no
    /// cookies and caching nothing. The answer arrives as [`Event::SearchSuggestions`].
    pub fn fetch_search_suggestions(
        &mut self,
        key: ContextKey,
        url: &str,
        request_id: u64,
    ) -> Result<(), String> {
        // Zero is the engine's own session.
        let session = if key == ContextKey::DEFAULT {
            0
        } else {
            self.native_of(key)?.0.get()
        };
        let url = CString::new(url).map_err(|_| "URL contains an interior NUL byte".to_owned())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_fetch_search_suggestions(
                self.owner.raw.as_ptr(),
                session,
                url.as_ptr(),
                request_id,
            )
        })
    }

    /// Stops a request for search suggestions, which then reports nothing.
    pub fn cancel_search_suggestions(&mut self, request_id: u64) {
        // SAFETY: Owner thread and live bridge. A request that has finished is ignored.
        unsafe {
            elaris_ladybird_cancel_search_suggestions(self.owner.raw.as_ptr(), request_id);
        }
    }

    /// Force dark for one session's pages. The engine's own setting is another profile's.
    pub fn set_context_force_dark(
        &mut self,
        key: ContextKey,
        enabled: bool,
        sites: &[(String, bool)],
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        let json = serde_json::to_string(sites).map_err(|error| error.to_string())?;
        let json = CString::new(json).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_set_session_force_dark(
                self.owner.raw.as_ptr(),
                session,
                i32::from(enabled),
                json.as_ptr(),
            )
        })
    }

    /// Autoplay for one session's pages. Policies are 0 allow, 1 block audio, 2 block all.
    pub fn set_context_autoplay(
        &mut self,
        key: ContextKey,
        default_policy: i32,
        sites: &[(String, i32)],
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        let json = serde_json::to_string(sites).map_err(|error| error.to_string())?;
        let json = CString::new(json).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_set_session_autoplay(
                self.owner.raw.as_ptr(),
                session,
                default_policy,
                json.as_ptr(),
            )
        })
    }

    /// Change the switch and exceptions without replacing this session's rules.
    pub fn set_context_content_blocking(
        &mut self,
        key: ContextKey,
        enabled: bool,
        disabled_sites: &[String],
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        let json = serde_json::to_string(disabled_sites).map_err(|error| error.to_string())?;
        let json = CString::new(json).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_set_session_content_blocking(
                self.owner.raw.as_ptr(),
                session,
                i32::from(enabled),
                json.as_ptr(),
            )
        })
    }

    /// Clears one session's data while its views stay open. The result arrives as the usual
    /// browsing data event under `request_id`.
    pub fn clear_context_data(
        &mut self,
        key: ContextKey,
        since_ms: Option<i64>,
        data: crate::ladybird::BrowsingData,
        request_id: u64,
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        let flags = i32::from(data.cache)
            | i32::from(data.site_data) << 1
            | i32::from(data.download_history) << 2;
        // SAFETY: Owner thread and live bridge.
        status_result(unsafe {
            elaris_ladybird_clear_session_data(
                self.owner.raw.as_ptr(),
                session,
                since_ms.unwrap_or(-1),
                flags,
                request_id,
            )
        })
    }

    /// The permissions `key`'s session blocks for sites with no decision.
    pub fn set_context_permission_defaults(
        &mut self,
        key: ContextKey,
        blocked: &[&str],
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        self.set_native_permission_defaults(session, blocked)
    }

    /// The same for the open private session, until it is reset. It otherwise blocks what the
    /// engine's own session does.
    pub fn set_private_permission_defaults(&mut self, blocked: &[&str]) -> Result<(), String> {
        self.set_native_permission_defaults(0, blocked)
    }

    fn set_native_permission_defaults(
        &mut self,
        session: u64,
        blocked: &[&str],
    ) -> Result<(), String> {
        let json = serde_json::to_string(blocked).map_err(|error| error.to_string())?;
        let json = CString::new(json).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_set_session_permission_defaults(
                self.owner.raw.as_ptr(),
                session,
                json.as_ptr(),
            )
        })
    }

    /// One site's decision in `key`'s session. `None` resets it.
    pub fn set_context_permission(
        &mut self,
        key: ContextKey,
        origin: &str,
        permission: &str,
        choice: Option<bool>,
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        let origin = CString::new(origin).map_err(|error| error.to_string())?;
        let permission = CString::new(permission).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and borrowed strings.
        status_result(unsafe {
            elaris_ladybird_set_session_site_permission(
                self.owner.raw.as_ptr(),
                session,
                origin.as_ptr(),
                permission.as_ptr(),
                permission_choice(choice),
            )
        })
    }

    /// Makes `rows` of origin, permission and choice every decision `key`'s session has, one-time
    /// grants aside, whatever its own file kept.
    pub fn set_context_permissions(
        &mut self,
        key: ContextKey,
        rows: &[(&str, &str, i32)],
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        self.set_native_site_permissions(session, rows)
    }

    /// Has the open private session honor the blocks in `rows` until it is reset, in place of
    /// those of the engine's own session. Grants in `rows` are ignored.
    pub fn set_private_permissions(&mut self, rows: &[(&str, &str, i32)]) -> Result<(), String> {
        self.set_native_site_permissions(0, rows)
    }

    fn set_native_site_permissions(
        &mut self,
        session: u64,
        rows: &[(&str, &str, i32)],
    ) -> Result<(), String> {
        let json = serde_json::to_string(rows).map_err(|error| error.to_string())?;
        let json = CString::new(json).map_err(|error| error.to_string())?;
        // SAFETY: Owner thread, live bridge and a borrowed string.
        status_result(unsafe {
            elaris_ladybird_set_session_site_permissions(
                self.owner.raw.as_ptr(),
                session,
                json.as_ptr(),
            )
        })
    }

    pub fn pause_context_download(
        &mut self,
        key: ContextKey,
        id: u64,
        pause: bool,
    ) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        // SAFETY: Owner thread and live bridge.
        status_result(unsafe {
            elaris_ladybird_pause_session_download(
                self.owner.raw.as_ptr(),
                session,
                id,
                i32::from(pause),
            )
        })
    }

    pub fn cancel_context_download(&mut self, key: ContextKey, id: u64) -> Result<(), String> {
        let session = self.native_of(key)?.0.get();
        // SAFETY: Owner thread and live bridge.
        status_result(unsafe {
            elaris_ladybird_cancel_session_download(self.owner.raw.as_ptr(), session, id)
        })
    }

    /// A hold on a context's lease, as a download or a late callback has, so closing it fails.
    pub fn hold_context(&self, key: ContextKey) -> Option<Rc<BrowsingContextId>> {
        let ContextKey::Persistent(profile, container) = key else {
            return None;
        };
        self.contexts
            .persistent_for(BrowsingContextId::Persistent(profile, container))
            .map(|(_, lease)| lease)
    }

    pub(super) fn persistent_view(
        &mut self,
        id: u64,
        display: DisplayMetadata,
        profile: ProfileId,
        container: ContainerId,
    ) -> Result<WebView, String> {
        let (native, _) = self
            .contexts
            .persistent_for(BrowsingContextId::Persistent(profile, container))
            .ok_or("context is not open")?;
        let view = self.session_view(native, id)?;
        view.set_display_metadata(display)?;
        Ok(view)
    }

    pub(super) fn track_downloads(&mut self, session: NativeSessionId) -> Result<(), String> {
        let lease = self.contexts.persistent_lease(session)?;
        // SAFETY: No callback can run outside a bridge call on the owner thread.
        let state = unsafe { &mut *self.owner.callback.as_ptr() };
        state
            .downloads
            .owners
            .insert(session, Rc::downgrade(&lease));
        Ok(())
    }

    pub(super) fn session_view(
        &self,
        session: NativeSessionId,
        id: u64,
    ) -> Result<WebView, String> {
        let context = self.contexts.persistent_lease(session)?;
        let mut raw = std::ptr::null_mut();
        // SAFETY: The native session belongs to this live bridge and the output is writable.
        status_result(unsafe {
            elaris_ladybird_session_view(self.owner.raw.as_ptr(), session.0.get(), id, &mut raw)
        })?;
        let view = WebView {
            raw: NonNull::new(raw).ok_or("missing view")?,
            id,
            context,
            _owner: self.owner.clone(),
        };
        view.set_display_metadata(60.0.into())?;
        Ok(view)
    }

    pub(super) fn close_session(&mut self, session: NativeSessionId) -> Result<(), String> {
        self.contexts.close_persistent(session, || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                // SAFETY: This session has no remaining Rust leases. The bridge remains live.
                let status = unsafe {
                    elaris_ladybird_close_session(self.owner.raw.as_ptr(), session.0.get())
                };
                if status != 1 {
                    return status_result(status);
                }
                if Instant::now() >= deadline {
                    return Err("session still draining".into());
                }
                self.owner.pump()?;
                std::thread::sleep(Duration::from_millis(4));
            }
        })?;
        // SAFETY: The close call and its callbacks have returned.
        let state = unsafe { &mut *self.owner.callback.as_ptr() };
        state.downloads.owners.remove(&session);
        Ok(())
    }
}
