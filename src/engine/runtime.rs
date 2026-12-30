// SPDX-License-Identifier: GPL-3.0-only

//! Ladybird and its views, owned by the engine thread: applying commands, turning Ladybird's
//! events into updates for the tab that raised them, and copying frames out.

use elaris_core::context::{BrowsingContextId, ContextKey, ProfileId};
use elaris_core::profiles::ProfileLease;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use elaris::ladybird::{Event, Ladybird, Waker, WebView};
use elaris_core::downloads::{Download, DownloadId};

use super::backend::Backend;
use super::bitmap::BitmapSpare;
use super::frames::{FrameGate, Verdict};
use super::thumbnails;

mod commands;
mod downloads;
mod events;
mod hidden;
mod lifecycle;
mod presentation;
mod preview;
mod session_settings;
mod view_commands;

use downloads::{NativeDownload, configure_download_directory};
use presentation::{Timing, eviction_enabled, restore_frame, show_frame};
use preview::{Previews, ThumbnailCapture};
#[cfg(test)]
mod tests;
use super::{
    ClearReply, Command, FindResult, PrivateForceDarkChange, Surface, TabUpdate, Thumbnail, Update,
    ViewCommand, ViewContext,
};
use crate::tab::TabId;
use elaris::engine_api::{Key, MouseKind};
use elaris_core::perf::{self, Stage};

/// How long closing keeps running Ladybird so helper processes see the views close.
const CLOSE_GRACE: Duration = Duration::from_millis(100);

/// One tab's view and where its frames go.
struct View {
    view: WebView,
    surface: Surface,
    gate: FrameGate,
    visible: bool,
    showing_fallback: bool,
    /// Stays true across preview invalidations until this view closes.
    has_committed_document: bool,
    preview_revision: u64,
    preview_committed: bool,
    background_color: Option<[u8; 3]>,
    thumbnail_capture: ThumbnailCapture,
    timing: Timing,
    #[cfg(target_os = "linux")]
    frame_route: Option<&'static str>,
    /// The newest GPU frame serial the bridge was told the host renderer finished using.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    released_serial: u64,
    /// A new frame is waiting for Rune's GPU to finish with a surface.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    gpu_waiting: bool,
    /// The Compositor shows the frames in a layer of its own (`ViewCommand::HostLayer`).
    hosted: bool,
    /// The fullscreen state the page is laying out for. The last frame stays until it is done.
    laying_out: Option<bool>,
    /// The fullscreen state of the laid out page, until its first frame shows.
    laid_out: Option<bool>,
}

pub(super) struct Runtime {
    /// Declared before `ladybird`, so views are destroyed before the application.
    views: HashMap<TabId, View>,
    ladybird: Ladybird,
    /// Contexts whose native session this runtime opened, so each opens once and on demand, with
    /// the lease that keeps the profile's storage from deletion while native resources exist. A
    /// session leaves this map only once Ladybird has closed it.
    sessions: HashMap<ContextKey, Arc<ProfileLease>>,
    /// Sessions whose close started and has not finished. Ladybird refuses new views in one, so a
    /// context that is needed again finishes its close first and then opens afresh.
    retiring: std::collections::HashSet<ContextKey>,
    /// What Ladybird's callback raised during the last wait, by view id, handled after it
    /// returns.
    events: Rc<RefCell<Vec<(u64, Event)>>>,
    /// Install reminders and any callbacks that preceded them, in delivery order.
    pending_updates: Vec<Update>,
    /// A cache clear that should reload its originating tab on completion.
    cache_reloads: HashMap<u64, TabId>,
    /// Clears a window asked for and waits on, by request, with the session each is in.
    data_clears: HashMap<u64, (ContextKey, ClearReply)>,
    next_clear_request: u64,
    /// Ladybird identifiers are private to the engine; browser IDs stay stable across commands.
    /// A transfer is named by the session it runs in as well as Ladybird's number, because each
    /// session numbers its own. `None` is the engine's own session.
    native_download_ids: HashMap<NativeDownload, DownloadId>,
    native_ids_by_download: HashMap<DownloadId, NativeDownload>,
    /// Where each session's downloads are saved, as its profile set it.
    download_dirs: HashMap<ContextKey, PathBuf>,
    download_prompts: std::collections::HashSet<ProfileId>,
    cookie_sessions: super::backend::CookieSessions,
    interrupted: super::backend::Interrupted,
    /// Sessions that opened since the last pass. Opening one queues a report of every transfer it
    /// restored, so the next pass has seen them all.
    restoring: Vec<ContextKey>,
    /// What each profile chose for its own session, applied whenever that session opens.
    session_settings: HashMap<ContextKey, session_settings::SessionSettings>,
    /// Which extensions run in each session, applied whenever that session opens.
    extension_access: elaris_core::extension_access::ExtensionAccess,
    downloads: HashMap<DownloadId, Download>,
    /// The profile the private session last opened for, which its transfers belong to for as long
    /// as Ladybird reports them. `None` once that profile's private windows are gone.
    private_owner: Option<ProfileId>,
    /// Who each unfinished private transfer belongs to, by Ladybird's number.
    private_transfers: HashMap<u64, Option<ProfileId>>,
    previews: Previews,
    bitmap_spare: BitmapSpare,
    // Oldest hidden view first. Absent when the experiment is disabled.
    hidden_order: Option<Vec<TabId>>,
    hidden_frames_dirty: bool,
    /// The force-dark setting and whether pages see a dark scheme. Force dark only applies while
    /// the scheme is dark, so pages follow a light interface even with the setting on.
    force_dark: bool,
    /// Host overrides from the regular profile.
    force_dark_sites: Vec<(String, bool)>,
    /// Temporary choices shared by private views and cleared with their session.
    private_force_dark_overrides: HashMap<String, bool>,
    dark: bool,
    /// Wakes the engine thread when Rune's GPU finishes a frame.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    gpu_waker: Option<std::sync::Arc<Waker>>,
}

impl Runtime {
    fn apply_force_dark(&mut self) -> Option<String> {
        for (&tab, view) in &mut self.views {
            self.previews.restart(tab, view);
        }
        let sites = self.force_dark_engine_sites();
        let private_sites = self.private_force_dark_engine_sites();
        let open: Vec<ContextKey> = self.sessions.keys().copied().collect();
        let sessions = open
            .into_iter()
            .find_map(|key| self.apply_session_force_dark(key).err());
        self.ladybird
            .set_force_dark(self.force_dark && self.dark, &sites)
            .err()
            .or_else(|| {
                self.ladybird
                    .set_private_force_dark(self.force_dark && self.dark, &private_sites)
                    .err()
            })
            .or(sessions)
    }

    fn force_dark_engine_sites(&self) -> Vec<(String, bool)> {
        self.force_dark_sites
            .iter()
            .map(|(host, enabled)| (host.clone(), *enabled && self.dark))
            .collect()
    }

    fn private_force_dark_engine_sites(&self) -> Vec<(String, bool)> {
        self.private_force_dark_overrides
            .iter()
            .map(|(host, enabled)| (host.clone(), *enabled && self.dark))
            .collect()
    }
}

impl Backend for Runtime {
    type Waker = Waker;

    fn wake(waker: &Waker) {
        waker.wake();
    }

    fn launch(startup: &super::backend::Startup) -> Result<(Self, Option<String>), String> {
        let super::backend::Startup {
            profile,
            download_directory,
            options,
            cookie_sessions,
            interrupted,
        } = startup;
        // Ladybird finds its resources beside its helper processes unless a path overrides them.
        let resources = std::env::var_os("ELARIS_LADYBIRD_RESOURCE_DIR").map(PathBuf::from);
        std::fs::create_dir_all(profile).map_err(|e| {
            format!(
                "cannot create browser data folder {}: {e}",
                crate::storage::display_path(profile)
            )
        })?;
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&events);
        #[cfg(target_os = "linux")]
        elaris::ladybird::request_gpu_frames(super::gpu::enabled());
        let mut ladybird = Ladybird::new_with_options(
            resources.as_deref(),
            profile,
            *options,
            move |view, event| {
                sink.borrow_mut().push((view, event));
            },
        )?;
        ladybird.watch_extension_bindings();
        ladybird.watch_extension_windows();
        let download_directory_error =
            configure_download_directory(&mut ladybird, download_directory.as_deref()).err();
        Ok((
            Self {
                views: HashMap::new(),
                ladybird,
                sessions: Default::default(),
                retiring: Default::default(),
                events,
                pending_updates: Vec::new(),
                cache_reloads: HashMap::new(),
                data_clears: HashMap::new(),
                next_clear_request: 1,
                native_download_ids: HashMap::new(),
                native_ids_by_download: HashMap::new(),
                download_dirs: HashMap::new(),
                download_prompts: Default::default(),
                cookie_sessions: cookie_sessions.clone(),
                interrupted: interrupted.clone(),
                restoring: vec![ContextKey::DEFAULT],
                session_settings: HashMap::new(),
                extension_access: Default::default(),
                downloads: HashMap::new(),
                private_owner: None,
                private_transfers: HashMap::new(),
                previews: Previews::default(),
                bitmap_spare: BitmapSpare::default(),
                hidden_order: eviction_enabled(
                    elaris_core::dev::var("ELARIS_EVICT_HIDDEN_FRAMES").as_deref(),
                )
                .then(Vec::new),
                hidden_frames_dirty: false,
                force_dark: false,
                force_dark_sites: Vec::new(),
                private_force_dark_overrides: HashMap::new(),
                dark: false,
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                gpu_waker: None,
            },
            download_directory_error,
        ))
    }

    /// A handle any thread can use to end a [`Self::wait`].
    fn waker(&mut self) -> Result<Waker, String> {
        self.ladybird.waker()
    }

    /// Runs Ladybird work, blocking until there is some or a waker wakes it. Events a command
    /// raised synchronously, such as an immediate close decision, are already waiting, so it
    /// only runs ready work then rather than blocking on unrelated activity.
    fn wait(&mut self) -> Result<(), String> {
        self.trim_hidden_frames();
        let timeout = (!self.events.borrow().is_empty() || !self.pending_updates.is_empty())
            .then_some(Duration::ZERO)
            .or(self.bitmap_spare.idle_timeout());
        let timeout = timeout
            .into_iter()
            .chain(self.previews.refresh_timeout())
            .min();
        #[cfg(target_os = "linux")]
        let timeout = {
            let now = Instant::now();
            self.views
                .values()
                .filter_map(|view| view.surface.gpu.as_ref()?.place_timeout(now))
                .chain(timeout)
                .min()
        };
        self.ladybird.wait(timeout)
    }

    fn apply(&mut self, command: Command) -> Option<Update> {
        self.dispatch(command)
    }

    fn handle_events(&mut self) -> Vec<Update> {
        let mut updates = self.collect_updates();
        if !self.pending_updates.is_empty() {
            updates.splice(..0, self.pending_updates.drain(..));
        }
        for key in self.restoring.drain(..) {
            self.interrupted.settle(key);
        }
        self.retire_idle();
        updates
    }

    #[cfg(target_os = "macos")]
    fn public_download_progress(&self) -> elaris_core::downloads::PublicProgress {
        elaris_core::downloads::PublicProgress::from_downloads(self.downloads.values())
    }

    /// Closes every view, then keeps Ladybird running briefly so helper processes see them go.
    fn close(self) {
        let Self {
            views,
            mut ladybird,
            ..
        } = self;
        drop(views);
        let deadline = Instant::now() + CLOSE_GRACE;
        let _ = ladybird.suspend_downloads();
        while let Some(left) = deadline.checked_duration_since(Instant::now())
            && ladybird.wait(Some(left)).is_ok()
        {}
    }
}

impl Runtime {
    fn report_surfaces(&self) {
        let mut visible = 0;
        let mut visible_rgba_bytes = 0;
        let mut hidden_rgba_bytes = 0;
        let mut fallback_rgba_bytes = 0;
        for view in self.views.values() {
            let (width, height) = view.surface.pixels.size();
            let bytes = u64::from(width) * u64::from(height) * 4;
            if view.visible {
                visible += 1;
            }
            if view.showing_fallback {
                fallback_rgba_bytes += bytes;
            } else if view.visible {
                visible_rgba_bytes += bytes;
            } else {
                hidden_rgba_bytes += bytes;
            }
        }
        let hidden = self.views.len() - visible;
        let spare_rgba_bytes = self.bitmap_spare.retained_bytes();
        eprintln!(
            "[perf surfaces] visible={visible} hidden={hidden} visible_rgba_bytes={visible_rgba_bytes} hidden_rgba_bytes={hidden_rgba_bytes} fallback_rgba_bytes={fallback_rgba_bytes} spare_rgba_bytes={spare_rgba_bytes}"
        );
    }

    /// The browsing contexts of the tabs a process hosts, without repeats.
    fn contexts_of(&self, process: &elaris_core::processes::Process) -> Vec<BrowsingContextId> {
        let mut contexts = Vec::new();
        for tab in process.tabs.iter().filter(|tab| tab.view != 0) {
            if let Some(view) = self.views.get(&TabId::from_raw(tab.view)) {
                let context = view.view.context();
                if !contexts.contains(&context) {
                    contexts.push(context);
                }
            }
        }
        contexts
    }

    /// Ends the process the Task Manager listed under this child ID and process ID. A pair that
    /// no longer names a live process, such as one a replacement has since taken over, ends
    /// nothing: the child ID is never reused, and the process ID has to agree with it.
    fn end_process(&mut self, id: u64, pid: i64) -> Result<(), String> {
        let processes = self.ladybird.processes()?;
        match processes.iter().find(|process| process.id == id) {
            // Already gone, which is what was asked for.
            None => Ok(()),
            Some(process) if process.pid != pid => {
                Err("the process was replaced since it was listed".to_owned())
            }
            Some(process) if !process.can_end() => {
                Err("the browser's own process cannot be ended".to_owned())
            }
            Some(_) => self.ladybird.end_process(id),
        }
    }

    fn clear_cache_for_reload(&mut self, tab: TabId) -> Result<(), String> {
        // Only the cache of the session the tab belongs to may be cleared for it.
        let context = self
            .views
            .get(&tab)
            .map(|view| view.view.context())
            .ok_or("tab has no open view")?;
        let session = match context {
            BrowsingContextId::Persistent(profile, container) => {
                Some(ContextKey::Persistent(profile, container))
                    .filter(|key| *key != ContextKey::DEFAULT)
            }
            // A private session holds its cache in memory and shares nothing with persistent
            // data, so a reload that bypasses the cache is all it needs. Clearing another
            // session's cache for it would be wrong.
            BrowsingContextId::Ephemeral(..) => {
                return self
                    .views
                    .get_mut(&tab)
                    .ok_or("tab has no open view")?
                    .view
                    .reload_bypassing_cache();
            }
        };
        let request = self.next_clear_request();
        self.cache_reloads.insert(request, tab);
        let cache = elaris::engine_api::BrowsingData {
            cache: true,
            ..Default::default()
        };
        let cleared = match session {
            Some(key) => self.ladybird.clear_context_data(key, None, cache, request),
            None => self.ladybird.clear_browsing_data(None, cache, request),
        };
        if let Err(error) = cleared {
            self.cache_reloads.remove(&request);
            return Err(error);
        }
        Ok(())
    }
}
