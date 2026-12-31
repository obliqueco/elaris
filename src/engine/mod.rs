// SPDX-License-Identifier: GPL-3.0-only

//! The Ladybird engine behind every tab, on a thread of its own so that nothing it does
//! (starting, running page work, copying frames, shutting down) blocks the UI thread. One engine
//! runs one Ladybird application with a view per tab. The browser sends it [`Command`]s and reads
//! back [`Update`]s, each naming its tab; frames go straight into the tab's [`Surface`], which Rune
//! draws from any thread. Without the `ladybird-bridge` feature, starting it reports why, so
//! `cargo run` works without Ladybird.
//!
//! - `commands` and `updates`: the two directions of the message protocol.
//! - `thread`: starting the thread, its loop, and finishing it as the process exits.
//! - `runtime`: Ladybird and its views, which only the engine thread touches.
//! - `frames`: which of Ladybird's frames are worth showing.

#[cfg(feature = "ladybird-bridge")]
mod backend;
#[cfg(any(test, feature = "ladybird-bridge"))]
mod bitmap;
mod commands;
mod frames;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
mod gpu;
mod owner;
#[cfg(feature = "ladybird-bridge")]
mod runtime;
mod tab_memory;
#[cfg(feature = "ladybird-bridge")]
mod thread;
#[cfg(any(test, feature = "ladybird-bridge"))]
mod thumbnails;
mod updates;
#[cfg(target_os = "linux")]
pub(crate) mod wayland;

pub(crate) use commands::{
    Command, DownloadAction, ExtensionTarget, PRIVATE_PERMISSION_KINDS, PrivateForceDarkChange,
    PrivatePermissionChange, SessionCommand, SessionScope, ViewCommand, ViewContext,
};
use updates::hold;
pub(crate) use updates::{TabUpdate, Update, update_tab};

pub(crate) use owner::Owner;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(any(test, feature = "ladybird-bridge"))]
use elaris::ladybird::{ExtensionList, ExtensionManagement};
use elaris_core::context::{ContextKey, ProfileId};
use elaris_ui::Pixels;

use crate::tab::TabId;

pub(crate) const THUMBNAIL_ASPECT: (u32, u32) = (16, 9);

/// Wakes the UI so it reads new updates.
type Notify = fn(Option<TabId>);

static WINDOW_WAKERS: Mutex<Option<HashMap<u64, elaris_ui::Waker>>> = Mutex::new(None);

pub(crate) fn register_window_waker(window: u64, notify: elaris_ui::Waker) {
    let mut slot = WINDOW_WAKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    slot.get_or_insert_with(HashMap::new).insert(window, notify);
}

pub(crate) fn unregister_window_waker(window: u64) {
    if let Some(wakers) = WINDOW_WAKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        wakers.remove(&window);
    }
}

/// Drops what the engine keeps of a deleted profile's downloads, even while it restarts.
pub(crate) fn forget_deleted_profile(profile: ProfileId) {
    if let Some(Ok((_, engine))) = PROCESS_ENGINE.get() {
        engine.forget_profile(profile);
    }
}

/// Waits for the engine to stop and save, for a bounded time, then runs `last`. Call it as the
/// process ends, once every window has gone.
pub(crate) fn finish(last: impl FnOnce()) {
    #[cfg(feature = "ladybird-bridge")]
    thread::finish(last);
    #[cfg(not(feature = "ladybird-bridge"))]
    last();
}

pub(crate) fn wake_window(window: u64) {
    let notify = WINDOW_WAKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .and_then(|wakers| wakers.get(&window).cloned());
    if let Some(notify) = notify {
        notify();
    }
}

pub(crate) fn wake_all_windows() {
    wake_for_tab(None);
}

pub(crate) fn wake_for_tab(tab: Option<TabId>) {
    let wakers = WINDOW_WAKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(wakers) = wakers.as_ref() {
        notify_windows(wakers, tab);
    }
}

fn notify_windows(wakers: &HashMap<u64, elaris_ui::Waker>, tab: Option<TabId>) {
    if let Some(notify) = tab.and_then(TabId::window).and_then(|id| wakers.get(&id)) {
        notify();
    } else {
        for notify in wakers.values() {
            notify();
        }
    }
}

/// Wakes the engine thread for new commands. Set once Ladybird has started; until then commands
/// wait in the queue, and the engine reads them as soon as it starts.
type Wake = Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>;

/// Where the engine shows a tab's frames, shared between the two threads.
#[derive(Clone)]
#[cfg_attr(
    not(any(test, target_os = "macos", target_os = "linux")),
    derive(Default)
)]
pub(crate) struct Surface {
    /// The latest frame. The engine thread replaces it; Rune draws it.
    pub(crate) pixels: Pixels,
    pub(crate) extension_popup: bool,
    /// Where GPU frames go instead of `pixels`, on platforms that share them with Rune's GPU.
    #[cfg(any(test, target_os = "macos", target_os = "linux"))]
    pub(crate) gpu: Option<gpu::GpuSurface>,
    #[cfg(target_os = "linux")]
    gpu_unavailable: bool,
    /// Frames shown so far, which rises while the page animates.
    frames: Arc<AtomicU64>,
    /// The sRGB colour the page painted at its edges, packed with a marker bit (0: not yet known).
    background: Arc<AtomicU32>,
    /// The top edge can differ from the right and bottom edges used for resize fills.
    top_edge: Arc<AtomicU32>,
    pub(crate) preview_source: Arc<PreviewSource>,
}

#[cfg(any(test, target_os = "macos", target_os = "linux"))]
impl Default for Surface {
    fn default() -> Self {
        Self {
            pixels: Pixels::default(),
            extension_popup: false,
            gpu: gpu::enabled().then(gpu::GpuSurface::new),
            #[cfg(target_os = "linux")]
            gpu_unavailable: gpu::cpu_fallback(),
            frames: Arc::default(),
            background: Arc::default(),
            top_edge: Arc::default(),
            preview_source: Arc::default(),
        }
    }
}

impl Surface {
    pub(crate) fn graphics_error(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self
            .gpu
            .as_ref()
            .map_or(self.gpu_unavailable, gpu::GpuSurface::presentation_failed);
        #[cfg(not(target_os = "linux"))]
        false
    }

    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    fn trim_hidden_buffers(&self) {
        if let Some(gpu) = &self.gpu {
            gpu.trim_buffers();
            if self.pixels.size() != (0, 0)
                && !gpu.shows_bitmap()
                && (gpu.native().latest().is_some() || gpu.subsurface_shown())
            {
                self.pixels.set(0, 0, Vec::new());
            }
        }
    }

    /// Whether the surface can show its frames in a layer the window server composites (macOS,
    /// unless `ELARIS_REMOTE_LAYERS=0`; a Wayland subsurface on Linux): each frame reaches the screen on the next refresh, with no
    /// copy and no redraw of the window's.
    pub(crate) fn hosts_layer(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.gpu.is_some() && gpu::remote_layers();
        #[cfg(target_os = "linux")]
        return self.gpu.as_ref().is_some_and(gpu::GpuSurface::can_host);
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        false
    }

    pub(crate) fn request_preview_invalidation(&self) {
        self.top_edge.store(0, Ordering::Relaxed);
        self.preview_source.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// What the page painted at its edges as of its last sampled frame, for the pane to show
    /// wherever the page has yet to fill it, falling back to `fallback`.
    pub(crate) fn background_or(&self, fallback: elaris_ui::Color) -> elaris_ui::Color {
        Self::decode_color(self.background.load(Ordering::Relaxed), fallback)
    }

    pub(crate) fn set_toolbar_visible(&self, visible: bool) {
        self.preview_source
            .toolbar_visible
            .store(visible, Ordering::Relaxed);
    }

    pub(crate) fn toolbar_background(&self, fallback: elaris_ui::Color) -> elaris_ui::Color {
        Self::decode_color(self.top_edge.load(Ordering::Relaxed), fallback)
    }

    fn decode_color(packed: u32, fallback: elaris_ui::Color) -> elaris_ui::Color {
        if packed == 0 {
            return fallback;
        }
        let [_, r, g, b] = packed.to_be_bytes();
        let channel = |value: u8| elaris_ui::color::srgb_decode(f32::from(value) / 255.0);
        elaris_ui::Color {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: 1.0,
        }
    }

    /// Records the colour a frame's edges have. Engine thread.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    fn note_edges(&self, width: u32, height: u32, rgba: &[u8]) {
        if let Some(color) = thumbnails::edge_color(width, height, rgba) {
            self.note_edge_color(color);
        }
    }

    #[cfg(any(test, feature = "ladybird-bridge"))]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    fn note_edge_color(&self, [r, g, b]: [u8; 3]) {
        self.background
            .store(u32::from_be_bytes([1, r, g, b]), Ordering::Relaxed);
    }

    pub(crate) fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    #[cfg_attr(not(any(test, feature = "ladybird-bridge")), allow(dead_code))]
    fn count_frame(&self) {
        self.frames.fetch_add(1, Ordering::Relaxed);
    }
}

/// Two surfaces are equal when they are the same surface.
impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.frames, &other.frames)
    }
}

impl fmt::Debug for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Surface")
    }
}

/// A one-shot quit acknowledgement. Compare channel identity for command equality in tests.
#[cfg(feature = "ladybird-bridge")]
#[derive(Debug)]
pub(crate) struct QuitCleanupReply(Arc<Sender<Result<(), String>>>);

#[cfg(feature = "ladybird-bridge")]
impl PartialEq for QuitCleanupReply {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Tells whoever asked for a clear how it ended, once. Dropping it unanswered, as a restart does
/// with the requests it discards, tells a failure.
#[derive(Debug)]
pub(crate) struct ClearReply(Option<Sender<Result<(), String>>>);

impl ClearReply {
    pub(crate) fn new() -> (Self, Receiver<Result<(), String>>) {
        let (reply, answer) = std::sync::mpsc::channel();
        (Self(Some(reply)), answer)
    }

    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(crate) fn answer(mut self, result: Result<(), String>) {
        self.tell(result);
    }

    fn tell(&mut self, result: Result<(), String>) {
        if let Some(reply) = self.0.take() {
            let _ = reply.send(result);
            wake_all_windows();
        }
    }
}

impl Drop for ClearReply {
    fn drop(&mut self) {
        self.tell(Err("the web engine did not finish clearing".to_owned()));
    }
}

/// Each reply answers one request, so it equals only itself.
impl PartialEq for ClearReply {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

static PROCESS_ENGINE: OnceLock<Result<(std::path::PathBuf, Engine), String>> = OnceLock::new();

/// Identifies both an engine surface and the UI navigation requests sent to it.
#[derive(Debug, Default)]
pub(crate) struct PreviewSource {
    revision: AtomicU64,
    toolbar_visible: AtomicBool,
}

impl PreviewSource {
    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub(crate) struct Thumbnail {
    pub(crate) source: Arc<PreviewSource>,
    pub(crate) revision: u64,
    pub(crate) pixels: std::sync::Weak<Pixels>,
}

impl Thumbnail {
    pub(crate) fn get(&self, surface: &Surface) -> Option<Arc<Pixels>> {
        if Arc::ptr_eq(&self.source, &surface.preview_source)
            && self.source.revision() == self.revision
        {
            self.pixels.upgrade()
        } else {
            None
        }
    }
}

pub(crate) use elaris_session::find::FindResult;

/// The browser's handle on the engine thread. Nothing it does blocks.
// A build without the bridge never starts an engine.
#[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct Engine {
    /// This browser can send profile settings but must defer views until Shields is ready.
    pub(crate) waiting_for_shields: bool,
    commands: Sender<Command>,
    owner: Owner,
    /// The profile this owner's native session lives in, when it is not the engine's own.
    lease: Option<Arc<elaris_core::profiles::ProfileLease>>,
    ownership: Arc<owner::Ownership>,
    /// Whether this handle speaks for the application's own interface, which may send commands
    /// that no window of a profile or private session may.
    application: bool,
    /// The restart count this handle's browser has caught up with, shared by the browser's handles.
    generation: Arc<AtomicU64>,
    updates: Arc<SharedUpdates>,
    wake: Wake,
}

/// Queues commands in order. Joined batches borrow the outer batch's flag, so only the outer
/// batch wakes the engine on drop, including on early returns.
pub(crate) struct CommandBatch<'a> {
    engine: &'a Engine,
    queued: Cow<'a, Cell<bool>>,
}

impl CommandBatch<'_> {
    /// This batch for commands of another owner on the same engine, sent through its `engine`.
    pub(crate) fn through<'b>(&'b self, engine: &'b Engine) -> CommandBatch<'b> {
        debug_assert!(Arc::ptr_eq(&self.engine.wake, &engine.wake));
        CommandBatch {
            engine,
            queued: Cow::Borrowed(&self.queued),
        }
    }

    pub(crate) fn send(&self, command: Command) {
        let command = self.engine.scoped(command);
        if self.engine.queue(command) {
            self.queued.set(true);
        }
    }

    pub(crate) fn open(
        &self,
        tab: TabId,
        surface: Surface,
        private: bool,
        display: elaris::engine_api::DisplayMetadata,
    ) {
        self.send(self.engine.open_command(tab, surface, private, display));
    }
}

impl Drop for CommandBatch<'_> {
    fn drop(&mut self) {
        if let Cow::Owned(queued) = &self.queued
            && queued.get()
            && let Some(wake) = self.engine.wake.get()
        {
            wake();
        }
    }
}

pub(crate) type ExtensionIcons = Arc<HashMap<String, Pixels>>;

#[derive(Default)]
struct Restarts {
    count: u64,
    windows: HashSet<u64>,
    waiting: HashSet<u64>,
    // Restored windows can still be waiting to connect when a restart takes its snapshot.
    restoring: bool,
}

impl Restarts {
    #[cfg(any(test, feature = "ladybird-bridge"))]
    fn begin(&mut self) -> u64 {
        self.count += 1;
        // Snapshot before any window can notice the restart or report to the new engine.
        self.waiting.clone_from(&self.windows);
        self.count
    }
}

struct PendingUpdates {
    receiver: Receiver<Update>,
    queue: VecDeque<Update>,
    enabled_extensions: Option<Vec<String>>,
    failed: bool,
}

impl PendingUpdates {
    #[cfg(any(test, feature = "ladybird-bridge"))]
    fn new(receiver: Receiver<Update>) -> Self {
        Self {
            receiver,
            queue: VecDeque::new(),
            enabled_extensions: None,
            failed: false,
        }
    }

    /// Apply registry changes once, in engine order. A reply can sit in another window's
    /// queue longer than the fresh bindings that follow it.
    fn receive(&mut self) {
        for mut update in self.receiver.try_iter() {
            match &mut update {
                Update::ExtensionBindings(bindings) if !self.failed => {
                    self.enabled_extensions = bindings.enabled.take();
                }
                Update::Extensions(_, _, _, Ok(list)) => {
                    let installed = list.extensions.iter().filter(|e| e.copyable).map(|e| &e.id);
                    self.enabled_extensions
                        .take_if(|ids| installed.ne(ids.iter()));
                }
                // A command can fail before the runtime reports callbacks it already buffered.
                Update::Failed(_) | Update::Restarted(_) => {
                    self.failed = matches!(update, Update::Failed(_));
                    self.enabled_extensions = None;
                }
                _ => {}
            }
            self.queue.push_back(update);
        }
    }
}

struct SharedUpdates {
    tab_memory: tab_memory::TabMemory,
    extension_icons: Mutex<ExtensionIcons>,
    extension_bindings: Mutex<Option<elaris::ladybird::ExtensionBindings>>,
    /// Whether the first bindings of this run named a New Tab page.
    first_new_tab: OnceLock<bool>,
    pending: Mutex<PendingUpdates>,
    /// How many times the engine has been restarted after failing. Every window compares it with
    /// the count it last saw, since an update would reach only one of them. Held while a command is
    /// queued and while a restart empties the queue, so none slips in between with an old count.
    restarts: Mutex<Restarts>,
    failure: Mutex<(u64, String)>,
    /// Profiles whose private downloads the engine was told to forget, with the restart count at
    /// each request it has yet to answer, oldest first. Whatever arrives of them before the last
    /// answer is dropped. A restart settles every request made before it.
    forgetting: Mutex<HashMap<ProfileId, Vec<u64>>>,
    /// Profiles deleted in this run, whose updates no window can receive. Locked after `pending`.
    deleted: Mutex<HashSet<ProfileId>>,
    /// The engine thread's own record. Shared, as a command to it would be lost in a restart.
    #[cfg(feature = "ladybird-bridge")]
    interrupted: backend::Interrupted,
}

impl SharedUpdates {
    fn receive(&self) -> std::sync::MutexGuard<'_, PendingUpdates> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.receive();
        pending
    }

    #[cfg(any(test, feature = "ladybird-bridge"))]
    fn backend_stopped(&self) {
        // A queued snapshot from the old engine must not undo the invalidation.
        self.receive().enabled_extensions = None;
    }

    fn forgetting(&self) -> std::sync::MutexGuard<'_, HashMap<ProfileId, Vec<u64>>> {
        self.forgetting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn deleted(&self) -> std::sync::MutexGuard<'_, HashSet<ProfileId>> {
        self.deleted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Drops the requests to forget private downloads that `due` does not keep.
    fn settle_forgetting(&self, mut due: impl FnMut(ProfileId, &mut Vec<u64>)) {
        self.forgetting().retain(|profile, requests| {
            due(*profile, requests);
            !requests.is_empty()
        });
    }

    fn restarts(&self) -> std::sync::MutexGuard<'_, Restarts> {
        self.restarts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
impl Engine {
    /// Starts the engine thread, which calls `notify` when there are updates to read. Returns at
    /// once; starting Ladybird happens on the thread.
    #[cfg(test)]
    pub(crate) fn start(
        notify: Notify,
        profile: std::path::PathBuf,
        download_directory: Option<std::path::PathBuf>,
    ) -> Result<Self, String> {
        Self::launch(notify, profile, download_directory, Default::default())
    }

    fn launch(
        notify: Notify,
        profile: std::path::PathBuf,
        download_directory: Option<std::path::PathBuf>,
        options: elaris::ladybird::StartupOptions,
    ) -> Result<Self, String> {
        #[cfg(feature = "ladybird-bridge")]
        return thread::start::<runtime::Runtime>(
            notify,
            backend::Startup {
                profile,
                download_directory,
                options,
                cookie_sessions: Default::default(),
                interrupted: Default::default(),
            },
        );
        #[cfg(not(feature = "ladybird-bridge"))]
        {
            let _ = notify;
            let _ = profile;
            let _ = download_directory;
            let _ = options;
            Err("This build has no web engine. Rebuild with --features ladybird-bridge.".to_owned())
        }
    }

    /// Starts Ladybird once for the process. Every browser window gets a command handle to the
    /// same runtime; updates are demultiplexed by globally unique tab IDs when each window polls.
    pub(crate) fn start_shared(
        notify: Notify,
        profile: std::path::PathBuf,
        download_directory: Option<std::path::PathBuf>,
        options: elaris::ladybird::StartupOptions,
    ) -> Result<Self, String> {
        match PROCESS_ENGINE.get_or_init(|| {
            Self::launch(notify, profile.clone(), download_directory, options)
                .map(|engine| (profile.clone(), engine))
        }) {
            Ok((owner, engine)) if owner == &profile => Ok(Self {
                generation: Arc::new(AtomicU64::new(engine.restarts())),
                ..engine.clone()
            }),
            Ok(_) => Err("engine already using another data folder".into()),
            Err(error) => Err(error.clone()),
        }
    }

    /// Clears each profile's engine data as its own settings ask: the default profile's in the
    /// engine's own session (`None`), every other in its native session.
    pub(crate) fn clear_on_quit(
        profiles: Vec<(Option<SessionScope>, elaris::engine_api::BrowsingData)>,
    ) -> Result<(), String> {
        #[cfg(feature = "ladybird-bridge")]
        {
            let (_, engine) = PROCESS_ENGINE
                .get()
                .and_then(|engine| engine.as_ref().ok())
                .ok_or_else(|| "web engine is unavailable".to_owned())?;
            let (finished, pending) = std::sync::mpsc::channel();
            engine.application().send(Command::ClearOnQuit(
                profiles,
                QuitCleanupReply(Arc::new(finished)),
            ));
            pending
                .recv_timeout(std::time::Duration::from_secs(8))
                .map_err(|error| format!("waiting for the web engine: {error}"))?
        }
        #[cfg(not(feature = "ladybird-bridge"))]
        {
            let _ = profiles;
            Err("web engine is unavailable".to_owned())
        }
    }

    pub(crate) fn same_runtime(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.updates, &other.updates)
    }

    /// Queues a view with the surface's current preview revision.
    pub(crate) fn open(
        &self,
        tab: TabId,
        surface: Surface,
        private: bool,
        display: elaris::engine_api::DisplayMetadata,
    ) {
        self.send(self.open_command(tab, surface, private, display));
    }

    fn open_command(
        &self,
        tab: TabId,
        surface: Surface,
        private: bool,
        display: elaris::engine_api::DisplayMetadata,
    ) -> Command {
        let revision = surface.preview_source.revision();
        let owner = Owner {
            private,
            ..self.owner
        };
        let context = ViewContext {
            key: owner.key(),
            lease: self.lease.clone(),
        };
        Command::Open(tab, surface, context, display, revision)
    }

    /// The command as this owner may send it: a setting of the engine's own session becomes one of
    /// the owner's session, which the engine keeps and applies when that session opens.
    fn scoped(&self, command: Command) -> Command {
        let Some(scope) = self.session_scope() else {
            return command;
        };
        let setting = match command {
            Command::SetForceDark(on, sites) => SessionCommand::ForceDark(on, sites),
            Command::SetAutoplay(default, sites) => SessionCommand::Autoplay(default, sites),
            Command::Shields(key, policy) if key == scope.key => SessionCommand::Shields(policy),
            Command::ClearBrowsingData(since, data, reply) => {
                SessionCommand::ClearBrowsingData(since, data, reply)
            }
            Command::SetDownloadDirectory(path) => SessionCommand::Directory(path),
            Command::SetDownloadPrompt(ask) => SessionCommand::DownloadPrompt(ask),
            Command::SetPermissionDefault(kind, blocked) => {
                SessionCommand::PermissionDefault(kind, blocked)
            }
            Command::SetPermission(origin, kind, state) => {
                SessionCommand::Permission(origin, kind, state)
            }
            #[cfg(any(test, feature = "ladybird-bridge"))]
            Command::SetPermissions(store) => SessionCommand::Permissions(store),
            other => return other,
        };
        Command::InSession(scope, setting)
    }

    /// Queues `command` and wakes the engine for it.
    pub(crate) fn send(&self, command: Command) {
        self.try_send(command);
    }

    /// Queues `command` for the engine. False when the engine refuses it or has stopped.
    pub(crate) fn try_send(&self, command: Command) -> bool {
        let sent = self.queue(self.scoped(command));
        if sent && let Some(wake) = self.wake.get() {
            wake();
        }
        sent
    }

    /// Queues a command this owner may send. One for a view or transfer is dropped while the engine
    /// has restarted and the browser has not noticed, as the restart drops those already queued:
    /// what it names is gone, and nothing may open before the new engine has its settings.
    fn queue(&self, command: Command) -> bool {
        let restarts = self.updates.restarts();
        if restarts.count != self.generation() && command.needs_noticed_engine() {
            return false;
        }
        self.queue_current(command)
    }

    /// Caller holds the restart lock through admission and send.
    fn queue_current(&self, command: Command) -> bool {
        self.admit(&command) && self.commands.send(command).is_ok()
    }

    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(crate) fn register_extension_window(&self, id: u64) {
        self.updates.restarts().windows.insert(id);
    }

    pub(crate) fn set_restoring_windows(&self, restoring: bool) {
        let mut restarts = self.updates.restarts();
        restarts.restoring = restoring;
        if !restoring {
            self.check_windows_ready(restarts);
        }
    }

    /// A window can close before noticing a restart. Its close counts for the current
    /// generation, but a report to a previous engine never does.
    pub(crate) fn finish_window_restart(&self, id: u64, closing: bool) {
        let mut restarts = self.updates.restarts();
        if closing {
            restarts.windows.remove(&id);
        } else if restarts.count != self.generation() {
            return;
        }
        if restarts.waiting.remove(&id) {
            self.check_windows_ready(restarts);
        }
    }

    fn check_windows_ready(&self, restarts: std::sync::MutexGuard<'_, Restarts>) {
        if restarts.restoring || !restarts.waiting.is_empty() {
            return;
        }
        let sent = self.queue_current(Command::ExtensionWindowsReady);
        drop(restarts);
        if sent && let Some(wake) = self.wake.get() {
            wake();
        }
    }

    /// The restart count this handle's browser has caught up with.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Catches this browser's handles up with the engine, reporting whether it had restarted.
    pub(crate) fn notice_restart(&self) -> bool {
        let restarts = self.restarts();
        self.generation.swap(restarts, Ordering::Relaxed) != restarts
    }

    /// This handle for another browser, which notices restarts for itself.
    pub(crate) fn for_browser(&self) -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(self.generation())),
            ..self.clone()
        }
    }

    /// The context this handle acts for.
    pub(crate) fn context(&self) -> ContextKey {
        self.owner.key()
    }

    /// The session this owner's downloads run in, when it is not the engine's own.
    pub(crate) fn session_scope(&self) -> Option<SessionScope> {
        if self.owner.is_engine_default() || self.owner.private {
            return None;
        }
        Some(SessionScope {
            key: self.owner.key(),
            lease: Arc::clone(self.lease.as_ref()?),
        })
    }

    /// This handle as the application's own interface uses it, for what is not any profile's:
    /// the Task Manager, Memory Saver and shutting the engine down. Windows hand it only
    /// to those paths. It carries the same owner, so a private window gains nothing persistent.
    pub(crate) fn application(&self) -> Self {
        Self {
            application: true,
            ..self.clone()
        }
    }

    pub(crate) fn extension_icons(&self) -> ExtensionIcons {
        self.updates
            .extension_icons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn enabled_extensions(&self) -> Option<Vec<String>> {
        self.updates.receive().enabled_extensions.clone()
    }

    pub(crate) fn extension_bindings_ready(&self) -> bool {
        self.updates
            .extension_bindings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    pub(crate) fn first_bindings_had_new_tab(&self) -> bool {
        self.updates.first_new_tab.get() == Some(&true)
    }

    /// The New Tab page of the extensions running in this handle's container.
    pub(crate) fn extension_new_tab(
        &self,
        access: &elaris_core::extension_access::ExtensionAccess,
    ) -> Option<String> {
        if self.owner.private {
            return None;
        }
        let bindings = self
            .updates
            .extension_bindings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let bindings = bindings.as_ref()?;
        if self.owner.is_engine_default() {
            return bindings.new_tab.clone();
        }
        let session = self.session_bindings(bindings)?;
        let id = session.new_tab_owner.as_deref()?;
        if !access.allows(id, self.owner.profile, self.owner.container) {
            return None;
        }
        session.new_tab.clone()
    }

    /// What extensions turned on for this handle's container bind, when it is not the default one.
    fn session_bindings<'a>(
        &self,
        bindings: &'a elaris::ladybird::ExtensionBindings,
    ) -> Option<&'a elaris::ladybird::SessionBindings> {
        bindings.sessions.iter().find(|bound| {
            self.owner.runs_granted_extensions() && bound.container == Some(self.owner.key())
        })
    }

    pub(crate) fn has_extension_shortcut(&self, key: &str) -> bool {
        let bindings = self
            .updates
            .extension_bindings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(bindings) = bindings.as_ref() else {
            return false;
        };
        let keys = match self.owner.is_engine_default() {
            true if self.owner.private => &bindings.private,
            true => &bindings.normal,
            false => match self.session_bindings(bindings) {
                Some(bound) => &bound.keys,
                None => return false,
            },
        };
        keys.iter().any(|shortcut| shortcut == key)
    }

    /// Whether this handle's window may manage the installed extensions.
    pub(crate) fn manages_extensions(&self) -> bool {
        self.owner.default_session()
    }

    /// A handle for the window that `owner` describes. Commands from it reach only that owner's views.
    pub(crate) fn owned_by(&self, owner: Owner) -> Self {
        Self {
            owner,
            ..self.clone()
        }
    }

    /// This handle for an owner whose native session lives in the profile `lease` holds.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn leased_by(
        &self,
        lease: Option<Arc<elaris_core::profiles::ProfileLease>>,
    ) -> Self {
        Self {
            lease,
            ..self.clone()
        }
    }

    /// This handle for `profile`'s views in the same container and mode, whose native session
    /// `lease` keeps open.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn for_profile(
        &self,
        profile: elaris_core::context::ProfileId,
        lease: Option<Arc<elaris_core::profiles::ProfileLease>>,
    ) -> Self {
        Self {
            waiting_for_shields: false,
            owner: Owner {
                profile,
                ..self.owner
            },
            lease,
            ..self.clone()
        }
    }

    pub(crate) fn in_container(
        &self,
        lease: &Arc<elaris_core::profiles::ProfileLease>,
    ) -> Option<Self> {
        if self.owner.private || self.owner.profile != lease.id() {
            return None;
        }
        Some(Self {
            owner: Owner {
                container: lease.container()?.id,
                ..self.owner
            },
            lease: Some(Arc::clone(lease)),
            ..self.clone()
        })
    }

    /// This handle for a browser that is, or is not, private. The profile stays as it was.
    pub(crate) fn in_mode(&self, private: bool) -> Self {
        self.owned_by(Owner {
            private,
            ..self.owner
        })
    }

    /// Whether this handle's owner may send `command`. A refused command is never queued.
    fn admit(&self, command: &Command) -> bool {
        let caller = owner::Caller {
            owner: self.owner,
            application: self.application,
        };
        let admitted = self.ownership.admit(caller, command);
        if !admitted {
            elaris_core::log::warn!("engine", "refused a command for a view of another owner");
        }
        admitted
    }

    pub(crate) fn batch(&self) -> CommandBatch<'_> {
        CommandBatch {
            engine: self,
            queued: Cow::Owned(Cell::new(false)),
        }
    }

    #[cfg(test)]
    pub(crate) fn updates_for(
        &self,
        tabs: impl FnOnce() -> Vec<TabId>,
        private: bool,
    ) -> Vec<Update> {
        self.updates_matching(
            || {
                let tabs = tabs();
                move |id| tabs.contains(&id)
            },
            private,
        )
    }

    /// Takes only updates owned by this window's tabs. Other windows' notifications remain queued.
    #[cfg(test)]
    pub(crate) fn updates_matching<F: Fn(TabId) -> bool>(
        &self,
        membership: impl FnOnce() -> F,
        private: bool,
    ) -> Vec<Update> {
        self.take_updates(membership, private, false)
    }

    /// Takes the updates owned by this window's tabs, and the transfers of every persistent
    /// context of the owning profile, including those whose final tab has closed. Other windows'
    /// notifications remain queued.
    pub(crate) fn profile_updates<F: Fn(TabId) -> bool>(
        &self,
        membership: impl FnOnce() -> F,
        private: bool,
    ) -> Vec<Update> {
        self.take_updates(membership, private, true)
    }

    fn take_updates<F: Fn(TabId) -> bool>(
        &self,
        membership: impl FnOnce() -> F,
        private: bool,
        profile_wide: bool,
    ) -> Vec<Update> {
        let mut pending = self.updates.receive();
        if pending.queue.is_empty() {
            return Vec::new();
        }
        let owns = membership();
        let window = Owner {
            private,
            ..self.owner
        }
        .key();
        let mut owned = Vec::new();
        let mut retained = VecDeque::new();
        // The window's tab list is fixed for this batch. Page events often
        // arrive together, so only look up each run of the same tab once.
        let mut last_owned = None;
        let deleted = self.updates.deleted();
        while let Some(update) = pending.queue.pop_front() {
            if matches!(update, Update::WindowRequest(..)) {
                retained.push_back(update);
                continue;
            }
            if let Update::ExtensionBindings(bindings) = update {
                self.updates
                    .first_new_tab
                    .get_or_init(|| bindings.new_tab.is_some());
                *self
                    .updates
                    .extension_bindings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bindings);
                continue;
            }
            if let Update::ExtensionIcon(button) = update {
                let mut icons = self
                    .updates
                    .extension_icons
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match button {
                    Some(button) => {
                        if let Some(icon) = button.icon {
                            Arc::make_mut(&mut icons).insert(
                                button.id,
                                Pixels::from_rgba(icon.width, icon.height, icon.rgba),
                            );
                        }
                    }
                    None => *icons = Default::default(),
                }
                continue;
            }
            if let Update::Failed(error) = update {
                let mut failure = self
                    .updates
                    .failure
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                failure.0 += 1;
                failure.1 = error;
                continue;
            }
            if let Update::PrivateDownloadsForgotten(profile) = update {
                self.updates.settle_forgetting(|asked, requests| {
                    if asked == profile {
                        requests.remove(0);
                    }
                });
                continue;
            }
            if let Update::Restarted(restarts) = update {
                self.updates
                    .settle_forgetting(|_, requests| requests.retain(|asked| *asked >= restarts));
                continue;
            }
            if let Some(origin) = update.origin()
                && deleted.contains(&origin.profile())
            {
                continue;
            }
            if let Some(ContextKey::Private(profile)) = update.origin()
                && self.updates.forgetting().contains_key(&profile)
            {
                continue;
            }
            // An update with an origin goes only to the windows of that context, and a private
            // download only to private windows. Other windows' updates stay queued.
            if let Some(origin) = update.origin() {
                let private_mismatch = matches!(&update, Update::Download(_, download, _) if download.private != private);
                let shared = profile_wide
                    && matches!((origin, window), (ContextKey::Persistent(p, _), ContextKey::Persistent(q, _)) if p == q);
                if (origin != window && !shared) || private_mismatch {
                    hold(&mut retained, update);
                    continue;
                }
            }
            // Deliver once per window with a view that was open at install time.
            if let Update::ExtensionInstalled(generation, name, tabs) = update {
                let (here, elsewhere): (Vec<_>, Vec<_>) = tabs
                    .into_iter()
                    .filter(|id| id.is_live())
                    .partition(|&id| window == ContextKey::DEFAULT && owns(id));
                if !elsewhere.is_empty() {
                    hold(
                        &mut retained,
                        Update::ExtensionInstalled(generation, name.clone(), elsewhere),
                    );
                }
                if !here.is_empty() {
                    owned.push(Update::ExtensionInstalled(generation, name, here));
                }
                continue;
            }
            match update_tab(&update) {
                Some(id) if last_owned == Some(id) || owns(id) => {
                    last_owned = Some(id);
                    owned.push(update);
                }
                Some(id) if !id.is_live() => {}
                Some(_) => retained.push_back(update),
                None => owned.push(update),
            }
        }
        pending.queue = retained;
        owned
    }

    pub(crate) fn take_window_request(
        &self,
        accepts: impl Fn(&elaris::ladybird::WindowRequest) -> bool,
    ) -> Option<(u64, Box<elaris::ladybird::WindowRequest>)> {
        if !self.owner.is_engine_default() {
            return None;
        }
        let mut pending = self
            .updates
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = pending.queue.iter().position(
            |update| matches!(update, Update::WindowRequest(_, request) if accepts(request)),
        )?;
        let Update::WindowRequest(id, request) = pending.queue.remove(index)? else {
            unreachable!()
        };
        Some((id, request))
    }

    /// Returns a terminal failure once for each window's observed revision.
    pub(crate) fn failure_after(&self, seen: u64) -> Option<(u64, String)> {
        let failure = self
            .updates
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (failure.0 != seen).then(|| failure.clone())
    }

    /// Drops every notification reported so far for a view that its owning window has destroyed or
    /// lost. A restart is counted after the old engine's last report, so for a window that has
    /// noticed one this is all the old engine said of the tab.
    pub(crate) fn discard_tab_updates(&self, tab: TabId) {
        let mut pending = self.updates.receive();
        pending.queue.retain_mut(|update| {
            if let Update::Extensions(id, _, ExtensionTarget::Removal { visit, .. }, _) = update
                && *id == tab
            {
                *visit = None;
            }
            update_tab(update) != Some(tab)
        });
    }

    /// Drops what is queued of this private window's profile's private session, and whatever the
    /// engine reports before it has read this, so a later private window does not list its
    /// downloads again.
    pub(crate) fn forget_private_downloads(&self) {
        let profile = self.owner.profile;
        let mut pending = self.updates.receive();
        // Before the command is sent, as its answer can arrive at once.
        self.updates
            .forgetting()
            .entry(profile)
            .or_default()
            .push(self.generation());
        pending
            .queue
            .retain(|update| update.origin() != Some(ContextKey::Private(profile)));
        drop(pending);
        // A restarted engine this window has not noticed knows none of them, and the old one's
        // last reports were all queued above.
        if !self.try_send(Command::ForgetPrivateDownloads(profile)) {
            self.updates.settle_forgetting(|asked, requests| {
                if asked == profile {
                    requests.pop();
                }
            });
        }
    }

    /// Drops what is queued of a deleted profile's transfers and whatever is reported of it later,
    /// as none of its windows will read either.
    fn forget_profile(&self, profile: ProfileId) {
        #[cfg(feature = "ladybird-bridge")]
        self.updates.interrupted.forget_profile(profile);
        let mut pending = self.updates.receive();
        self.updates.deleted().insert(profile);
        pending.queue.retain(|update| {
            update
                .origin()
                .is_none_or(|origin| origin.profile() != profile)
        });
    }

    /// How many times the engine has restarted after failing. A restart leaves every view closed,
    /// so a browser that sees this change opens its tabs again.
    pub(crate) fn restarts(&self) -> u64 {
        self.updates.restarts().count
    }

    /// Asks the engine to close every view and stop, without waiting for it; the process waits
    /// for it as it exits.
    #[cfg(test)]
    pub(crate) fn shut_down(&self) {
        self.application().send(Command::Shutdown);
    }
}

/// Read the registry on the engine thread immediately before accepting. Lists cached by a
/// window can predate installs in other windows. A failed read must not block the answer.
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(crate) fn manage_extensions(
    action: ExtensionManagement,
    mut manage: impl FnMut(ExtensionManagement) -> Result<ExtensionList, String>,
) -> (Result<ExtensionList, String>, Option<String>) {
    use ExtensionManagement::{Answer, List};
    let before = if matches!(action, Answer(_, true)) {
        manage(List).ok()
    } else {
        None
    };
    let result = manage(action);
    let installed = before.and_then(|before| {
        let after = result.as_ref().ok()?;
        if after.prompt.is_some() {
            return None;
        }
        let mut added = after.extensions.iter().filter(|new| {
            !new.removal_pending
                && !before
                    .extensions
                    .iter()
                    .any(|old| old.id == new.id && !old.removal_pending)
        });
        let new = added.next()?;
        if added.next().is_some() || !new.loaded || new.load_error.is_some() {
            return None;
        }
        new.permissions
            .as_ref()?
            .iter()
            .any(|group| group.heading == "Websites")
            .then(|| new.name.clone())
    });
    (result, installed)
}

/// Management replies precede the callbacks from the same command drain. A window can
/// poll after each callback, so only the last may grant access. Keep shortcut and New
/// Tab changes in order, including the first answer used by hidden startup tabs.
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(crate) fn report_runtime_events(mut events: Vec<Update>, report: impl FnMut(Update)) {
    let snapshots = events.iter_mut().rev().filter_map(|event| match event {
        Update::ExtensionBindings(bindings) => Some(bindings),
        _ => None,
    });
    for earlier in snapshots.skip(1) {
        earlier.enabled = None;
    }
    events.into_iter().for_each(report);
}

/// Install request numbers start over in each registry. A window can still send
/// an old answer after the restart queue was drained, before its next poll.
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(crate) fn drain_for_runtime(
    commands: &Receiver<Command>,
    generation: u64,
    mut apply: impl FnMut(Command),
) -> bool {
    drain(commands, |command| {
        if !matches!(&command, Command::Extensions(_, origin, ..) if *origin != generation) {
            apply(command);
        }
    })
}

/// Applies every queued command in order, except resizes: only each tab's newest is applied,
/// after the rest. A live resize sends a size every UI frame, and laying out only the newest keeps
/// Ladybird on the size the window has now rather than working through old ones. Returns false
/// once the engine should stop, without applying anything queued after that.
#[cfg(any(test, feature = "ladybird-bridge"))]
fn drain(commands: &Receiver<Command>, mut apply: impl FnMut(Command)) -> bool {
    use std::sync::mpsc::TryRecvError;

    let mut resizes: Vec<(TabId, ViewCommand)> = Vec::new();
    loop {
        match commands.try_recv() {
            Ok(Command::Shutdown) | Err(TryRecvError::Disconnected) => return false,
            Ok(Command::View(tab, resize @ ViewCommand::Resize { .. })) => {
                resizes.retain(|(t, _)| *t != tab);
                resizes.push((tab, resize));
            }
            Ok(command) => apply(command),
            Err(TryRecvError::Empty) => break,
        }
    }
    for (tab, resize) in resizes {
        apply(Command::View(tab, resize));
    }
    true
}

/// The engine thread's side of an [`Engine`] with no thread behind it, for tests to play.
#[cfg(test)]
pub(crate) struct FakeEngine {
    pub(crate) commands: Receiver<Command>,
    pub(crate) updates: Sender<Update>,
}

#[cfg(test)]
impl Engine {
    /// Plays the engine thread restarting Ladybird.
    pub(crate) fn fake_restart(&self) {
        self.updates.backend_stopped();
        self.updates.restarts().begin();
    }

    pub(crate) fn fake() -> (Self, FakeEngine) {
        let (commands, received) = std::sync::mpsc::channel();
        let (sender, updates) = std::sync::mpsc::channel();
        let engine = Self {
            commands,
            waiting_for_shields: false,
            owner: Owner::DEFAULT,
            lease: None,
            ownership: Arc::default(),
            application: false,
            generation: Arc::default(),
            updates: Arc::new(SharedUpdates {
                tab_memory: Default::default(),
                extension_icons: Mutex::default(),
                extension_bindings: Mutex::default(),
                first_new_tab: OnceLock::new(),
                pending: Mutex::new(PendingUpdates::new(updates)),
                restarts: Mutex::default(),
                failure: Mutex::default(),
                forgetting: Mutex::default(),
                deleted: Mutex::default(),
                #[cfg(feature = "ladybird-bridge")]
                interrupted: Default::default(),
            }),
            wake: Wake::default(),
        };
        let fake = FakeEngine {
            commands: received,
            updates: sender,
        };
        (engine, fake)
    }
}

#[cfg(test)]
impl Surface {
    /// What the engine thread does as it shows a frame.
    pub(crate) fn fake_frame(&self) {
        self.count_frame();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ownership_tests;
