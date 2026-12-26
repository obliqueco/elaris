// SPDX-License-Identifier: GPL-3.0-only

//! Page frames shown in a Wayland subsurface, as Ladybird's own Linux UI shows them
//! (`UI/Qt/WaylandPageSurface.cpp`): each frame's dmabuf, the backing store Ladybird's Compositor
//! painted it into, is attached to a `wl_surface` of the tab's, which Rune puts under its window
//! (`NativeSurface::set_wayland_surface`). Each frame shows at its own size from the top-left
//! corner, as Ladybird's own UI shows it: a frame drawn for an older size loses its edge where it
//! is too big, and leaves the chrome's backdrop showing where it is too small, until the next one
//! comes. A stretched frame would make the page jump in scale when that one comes. The desktop's
//! compositor shows each frame as it is committed, or scans it out, with no copy and no frame of
//! the window's.
//!
//! The surfaces live on the windows' own display connection. The UI thread dispatches surface
//! and presentation events; a separate queue handles buffer imports and releases even while the
//! UI is busy. A backing store's buffer is made once, asynchronously, so that a dmabuf the
//! compositor can't import fails that buffer alone instead of the connection the windows use. The
//! compositor may read a buffer until it releases it; until then the store stays out of Ladybird's
//! hands.

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use elaris_ui::native_surface::linux::WaylandSurface;
use wayland_backend::client::{Backend, WaylandError};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::{
    self, ZwpLinuxBufferParamsV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::presentation_time::client::wp_presentation::WpPresentation;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

// Only the engine thread, which a build without the bridge lacks, asks for the device.
#[cfg(any(test, feature = "ladybird-bridge"))]
mod device;
#[cfg(any(test, feature = "ladybird-bridge"))]
pub(super) use device::IMPLICIT_MODIFIER;
#[cfg(feature = "ladybird-bridge")]
pub(super) use device::presentation as compositor_presentation;
mod presentation;
#[cfg(feature = "ladybird-bridge")]
pub(super) use presentation::Refresh;
use presentation::State;

/// The longest a frame waits for the window to give the page a new place.
const PLACE_WAIT: Duration = Duration::from_millis(100);
/// A backing store is rarely more than a handful; this only bounds a resize's leftovers.
const KEPT_BUFFERS: usize = 32;

/// The globals the page surfaces need, bound on the windows' connection.
struct Presenter {
    conn: Connection,
    queue: QueueHandle<State>,
    // Keep cached wl_buffer proxies alive even if their dispatch thread exits.
    buffer_conn: Connection,
    buffer_queue: QueueHandle<BufferEvents>,
    flush_wake: Arc<File>,
    compositor: WlCompositor,
    viewporter: WpViewporter,
    dmabuf: ZwpLinuxDmabufV1,
    presentation: Option<WpPresentation>,
}

static PRESENTER: OnceLock<Option<Presenter>> = OnceLock::new();
static BUFFER_FAILED: AtomicBool = AtomicBool::new(false);

thread_local! {
    // Shared by every window. Rune unregisters the callbacks before closing the display.
    static WATCH: std::cell::Cell<Option<elaris_ui::DisplayQueueWatch>> = const { std::cell::Cell::new(None) };
}

/// The page colour, which Rune fills each window with under its pages
/// (`WaylandSurface::backdrop`): where a page leaves its place uncovered, as while Hyprland
/// animates the window's size or a frame for a smaller size waits for the next, the page colour
/// shows instead of the desktop. Every window has the same appearance, so one colour serves them
/// all. Linux windows are never translucent, so nothing needs to show through the chrome.
static BACKDROP: Mutex<Option<elaris_ui::Color>> = Mutex::new(None);

/// Records the page's colour. The view calls it as it builds, because only the view knows the
/// system's appearance.
pub(crate) fn note_page(page: elaris_ui::Color) {
    *BACKDROP.lock().unwrap_or_else(PoisonError::into_inner) = Some(page);
}

/// Whether Elaris runs under Wayland, as winit decides it: with a compositor to connect to. The
/// variables alone aren't enough, since a stale `WAYLAND_DISPLAY` makes winit use X11, where frames
/// can't show in subsurfaces, so the connection is tried once.
pub(crate) fn session() -> bool {
    static SESSION: OnceLock<bool> = OnceLock::new();
    *SESSION.get_or_init(|| {
        // A handed-over socket is used up by connecting, so it is trusted as it is.
        if std::env::var_os("WAYLAND_SOCKET").is_some() {
            return true;
        }
        std::env::var_os("WAYLAND_DISPLAY").is_some() && Connection::connect_to_env().is_ok()
    })
}

/// Each backend dispatches its whole libwayland queue, even with separate Rust event queues.
/// Only buffer events may run concurrently with winit destroying wl_outputs: wl_surface
/// enter/leave and feedback.sync_output can reference any output binding.
///
/// # Safety
/// The owner must keep `display` alive for both connections.
unsafe fn page_connections(display: NonNull<c_void>) -> (Connection, Connection) {
    let connection = || {
        // SAFETY: The caller keeps the shared display alive; a foreign backend never closes it.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        Connection::from_backend(backend)
    };
    (connection(), connection())
}

fn flush_wake() -> Option<Arc<File>> {
    // SAFETY: eventfd takes only an initial count and flags.
    let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    (fd >= 0).then(|| {
        // SAFETY: a successful call returns a new descriptor owned by this file.
        Arc::new(unsafe { File::from_raw_fd(fd) })
    })
}

/// Both queues write to the same display. The worker may already be waiting only for
/// input, so have it retry a blocked flush or observe a terminal display error.
fn flush_or_wake(conn: &Connection, mut wake: &File) -> Result<(), WaylandError> {
    let Err(error) = conn.flush() else {
        return Ok(());
    };
    if let Err(e) = wake.write_all(&1u64.to_ne_bytes())
        && e.kind() != ErrorKind::WouldBlock
    {
        return Err(WaylandError::Io(e));
    }
    match error {
        WaylandError::Io(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
        error => Err(error),
    }
}

/// A full send buffer must not stop us reading releases. Wait for either direction until
/// the flush succeeds, then go back to waiting only for input.
fn dispatch_buffers(
    queue: &mut EventQueue<BufferEvents>,
    pages: &Connection,
    mut flush_wake: &File,
    wake_ui: impl FnOnce(),
) -> Result<(), DispatchError> {
    queue.dispatch_pending(&mut BufferEvents)?;
    let events = match queue.flush() {
        Ok(()) => libc::POLLIN,
        Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
            libc::POLLIN | libc::POLLOUT
        }
        Err(error) => return Err(error.into()),
    };
    let Some(read) = queue.prepare_read() else {
        return Ok(());
    };
    let mut fds = [
        libc::pollfd {
            fd: read.connection_fd().as_raw_fd(),
            events,
            revents: 0,
        },
        libc::pollfd {
            fd: flush_wake.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    // SAFETY: both descriptors stay live and `fds` is writable for the entire call.
    while unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) } < 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(WaylandError::Io(error).into());
        }
    }
    if fds[1].revents != 0 {
        // One eventfd read drains all producers' wakes before the next flush.
        flush_wake
            .read_exact(&mut [0; 8])
            .map_err(WaylandError::Io)?;
    }
    if fds[0].revents & !libc::POLLOUT != 0 {
        match read.read() {
            // The socket may now be empty just as winit goes to sleep. Probe the page
            // queue without dispatching any of its output references on this thread.
            Ok(_) if pages.prepare_read().is_none() => wake_ui(),
            Ok(_) => {}
            Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Starts showing page frames on `display`, the windows' `wl_display`. Only the first call does
/// anything; without the protocols it needs, frames go through Rune as before.
///
/// # Safety
/// `display` is the live `wl_display` of every window Elaris opens, which outlives them.
unsafe fn start(display: NonNull<c_void>, window: &elaris_ui::WindowHandle) {
    PRESENTER.get_or_init(|| {
        // SAFETY: The caller provides the event loop's live display.
        let (conn, buffers) = unsafe { page_connections(display) };
        let mut buffer_events = buffers.new_event_queue::<BufferEvents>();
        let buffer_queue = buffer_events.handle();
        let registry = buffers.display().get_registry(&buffer_queue, ());
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let handle = queue.handle();
        let compositor = globals
            .bind::<WlCompositor, _, _>(&handle, 4..=6, ())
            .ok()?;
        let _subcompositor = globals
            .bind::<WlSubcompositor, _, _>(&handle, 1..=1, ())
            .ok()?;
        _subcompositor.destroy();
        let viewporter = globals
            .bind::<WpViewporter, _, _>(&handle, 1..=1, ())
            .ok()?;
        // Both registries see the same globals on this display. One round trip suffices.
        let dmabuf = globals.contents().with_list(|list| {
            let global = list
                .iter()
                .find(|g| g.interface == ZwpLinuxDmabufV1::interface().name && g.version >= 3)?;
            Some(registry.bind(global.name, 3, &buffer_queue, ()))
        })?;
        let mut state = State::default();
        let presentation = if cfg!(feature = "ladybird-bridge") {
            state.bind_presentation(
                globals.registry(),
                &globals.contents().clone_list(),
                &handle,
            )
        } else {
            None
        };
        let pages = conn.clone();
        let flush_wake = flush_wake()?;
        let wake = flush_wake.clone();
        let wake_queued = Arc::new(AtomicBool::new(false));
        let queued = wake_queued.clone();
        let window = window.clone();
        std::thread::Builder::new()
            .name("elaris-wayland".to_owned())
            .spawn(move || {
                let wake_ui = || {
                    if !queued.swap(true, Ordering::AcqRel) {
                        window.wake_display_queue();
                    }
                };
                let error = loop {
                    if let Err(error) = dispatch_buffers(&mut buffer_events, &pages, &wake, wake_ui)
                    {
                        break error;
                    }
                };
                BUFFER_FAILED.store(true, Ordering::Release);
                elaris_core::log::warn!("engine", "Wayland buffer events: {error}");
                #[cfg(feature = "ladybird-bridge")]
                super::thread::wake_running();
            })
            .ok()?;
        let pending = conn.clone();
        let watch = elaris_ui::watch_display_queue(
            move || {
                // Rearm before probing, including when a previous turn already drained the queue.
                wake_queued.store(false, Ordering::Release);
                pending.prepare_read().is_none()
            },
            move || {
                if let Err(error) = queue.dispatch_pending(&mut state) {
                    elaris_core::log::warn!("engine", "Wayland page events: {error}");
                }
            },
        );
        WATCH.set(Some(watch));
        Some(Presenter {
            conn,
            queue: handle,
            buffer_conn: buffers,
            buffer_queue,
            flush_wake,
            compositor,
            viewporter,
            dmabuf,
            presentation,
        })
    });
}

/// Starts showing page frames on `window`'s display, if it is a Wayland one.
pub(crate) fn start_for(window: &elaris_ui::WindowHandle) {
    let display = window.with_raw_display_handle(|handle| match handle.as_raw() {
        elaris_ui::raw_window_handle::RawDisplayHandle::Wayland(display) => Some(display.display),
        _ => None,
    });
    if let Ok(Some(display)) = display {
        // SAFETY: winit owns the `wl_display` for the event loop, which outlives every window.
        unsafe { start(display, window) };
    }
}

/// Whether page frames can show in subsurfaces.
pub(crate) fn available() -> bool {
    PRESENTER.get().is_some_and(Option::is_some) && !BUFFER_FAILED.load(Ordering::Acquire)
}

/// A dmabuf's buffer, made once for the backing store it belongs to.
enum Made {
    Pending,
    Ready(WlBuffer),
    Failed,
}

struct Buffer {
    key: BufferKey,
    made: Mutex<Made>,
    page: Weak<Page>,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if let Made::Ready(buffer) = self.made.get_mut().unwrap_or_else(PoisonError::into_inner) {
            buffer.destroy();
            if let Some(presenter) = PRESENTER.get().and_then(Option::as_ref) {
                let _ = flush_or_wake(&presenter.buffer_conn, &presenter.flush_wake);
            }
        }
    }
}

/// A backing store's identity, allocation size, offset, stride, modifier and format.
pub(super) type BufferKey = (i32, u64, u64, [u32; 2], u32, u32, u64, u32);

/// Where a frame was shown, and what follows from that.
pub(super) enum Presented {
    /// It is on its way to the screen.
    Shown,
    /// Its buffer is still being made; the engine is woken to show it again once it is.
    Pending,
    /// The compositor can't show it; frames go through Rune instead.
    Failed,
}

/// One frame to show: its backing store's dmabuf, and how it lies there.
pub(super) struct Frame<'a> {
    pub(super) key: BufferKey,
    pub(super) fd: &'a OwnedFd,
    pub(super) offset: u32,
    pub(super) stride: u32,
    pub(super) modifier: u64,
    pub(super) format: u32,
    /// The dmabuf's own size; the frame is its top-left `width` x `height`.
    pub(super) buffer_size: [u32; 2],
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) scale: f64,
    pub(super) serial: u64,
}

/// What the compositor holds of a page's buffers, which says which frames are done with.
#[derive(Default)]
struct Held {
    /// Each wl_buffer object attached and not yet released, with the frame it holds.
    buffers: HashMap<usize, Attachment>,
    /// The newest frame attached.
    newest: u64,
    /// The latest frame, either attached or waiting for placement.
    current: Option<Current>,
    /// The size of the page's place, in the window's logical pixels, once Rune has placed it.
    place: Option<(i32, i32)>,
    /// Until then, a frame of another size than the place waits for the window to move the page.
    awaits_place_until: Option<Instant>,
    place_pending: bool,
    /// False after a detach, until the next buffer attachment.
    mapped: bool,
    resize_pending: bool,
    feedback: presentation::Feedback,
}

struct Attachment {
    serial: u64,
    buffer: Arc<Buffer>,
}

/// The buffer on screen, and how its frame lies in it.
struct Current {
    serial: u64,
    buffer: WlBuffer,
    owner: Arc<Buffer>,
    size: [u32; 2],
    scale: f64,
}

impl Held {
    fn attach(&mut self, buffer: Arc<Buffer>, serial: u64, completion: &super::gpu::Completion) {
        if let std::collections::hash_map::Entry::Vacant(entry) =
            self.buffers.entry(Arc::as_ptr(&buffer) as usize)
        {
            entry.insert(Attachment { serial, buffer });
            completion.wayland_submitted(serial);
        }
        self.mapped = true;
        self.place_pending = false;
        self.resize_pending = false;
    }

    fn can_reattach(&self, buffer: &Arc<Buffer>) -> bool {
        !self.buffers.contains_key(&(Arc::as_ptr(buffer) as usize))
    }

    fn awaits_place(&self, frame: &Current) -> bool {
        self.mapped
            && self
                .awaits_place_until
                .is_some_and(|until| Instant::now() < until)
            && self.place.is_some()
            && Some(crop(frame.size, frame.scale, None).1.into()) != self.place
    }

    fn unmap(&mut self) {
        self.feedback.cancel();
        self.mapped = false;
        self.place_pending = false;
        self.resize_pending = false;
    }
}

/// The part of a `size` frame at `scale` that shows in a place: the source rectangle's size in
/// buffer pixels, and the size it shows at, in logical pixels. The frame is cut where it is bigger
/// than the place and never stretched where it is smaller.
fn crop([width, height]: [u32; 2], scale: f64, place: Option<(i32, i32)>) -> ([f64; 2], [i32; 2]) {
    let scale = scale.max(f64::EPSILON);
    let fit = |pixels: u32, room: Option<i32>| {
        let logical = ((f64::from(pixels) / scale).round() as i32).max(1);
        let shown = room.map_or(logical, |room| room.clamp(1, logical));
        ((f64::from(shown) * scale).min(f64::from(pixels)), shown)
    };
    let (source_width, shown_width) = fit(width, place.map(|(w, _)| w));
    let (source_height, shown_height) = fit(height, place.map(|(_, h)| h));
    ([source_width, source_height], [shown_width, shown_height])
}

/// What the page's buffers report to: shared by the surface and the buffers' events.
struct Page {
    held: Mutex<Held>,
    surface: Weak<PageSurface>,
    /// The newest frame serial the compositor has finished with: every older frame is off screen.
    completion: Arc<super::gpu::Completion>,
    /// Wakes the engine thread when a frame is done with, or a buffer is made.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Page {
    fn released(&self, buffer: &Arc<Buffer>) {
        let (freed, inactive, advanced) = {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let freed = held
                .buffers
                .remove(&(Arc::as_ptr(buffer) as usize))
                .is_some();
            if held.resize_pending
                && let Some(surface) = self.surface.upgrade()
            {
                surface.resize_held(&mut held);
            }
            // The frame on screen is in a buffer the compositor holds, so every frame before the
            // oldest one it holds is done with.
            let done = match held
                .buffers
                .values()
                .map(|attachment| attachment.serial)
                .min()
            {
                Some(oldest) => oldest.saturating_sub(1),
                None => held.newest,
            };
            let advanced = self.completion.wayland_finished(done);
            (freed, !held.mapped || held.current.is_none(), advanced)
        };
        if freed
            && inactive
            && let Some(surface) = self.surface.upgrade()
        {
            surface.trim_buffers();
        }
        // A freed buffer can be attached again even when the shown frame holds every serial, and a
        // frame waiting for it must hear so.
        if freed && !advanced {
            (self.wake)();
        }
    }
}

/// A tab's surface for its frames, with the buffers made for its backing stores.
pub(super) struct PageSurface {
    failed: AtomicBool,
    surface: WlSurface,
    viewport: WpViewport,
    buffers: Mutex<HashMap<BufferKey, Arc<Buffer>>>,
    page: Arc<Page>,
}

impl PageSurface {
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) fn buffer_pending(&self, key: BufferKey) -> bool {
        self.buffers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .is_some_and(|buffer| {
                matches!(
                    *buffer.made.lock().unwrap_or_else(PoisonError::into_inner),
                    Made::Pending
                )
            })
    }

    /// None until `start` found what it needs.
    pub(super) fn new(
        completion: Arc<super::gpu::Completion>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Arc<Self>> {
        let presenter = PRESENTER.get()?.as_ref()?;
        let surface = presenter.compositor.create_surface(&presenter.queue, ());
        let viewport = presenter
            .viewporter
            .get_viewport(&surface, &presenter.queue, ());
        // The page takes no input itself: Rune's window, above it, routes it.
        let region = presenter.compositor.create_region(&presenter.queue, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        Some(Arc::new_cyclic(|surface_ref| Self {
            failed: AtomicBool::new(false),
            surface,
            viewport,
            buffers: Mutex::default(),
            page: Arc::new(Page {
                held: Mutex::default(),
                surface: surface_ref.clone(),
                completion,
                wake,
            }),
        }))
    }

    /// The handle Rune shows this surface by.
    pub(super) fn handle(self: &Arc<Self>) -> Option<WaylandSurface> {
        let pointer = NonNull::new(self.surface.id().as_ptr().cast::<c_void>())?;
        let keep: Arc<dyn std::any::Any + Send + Sync> = self.clone();
        let this = Arc::downgrade(self);
        let unmap = Arc::downgrade(self);
        let failed = Arc::downgrade(self);
        // SAFETY: the pointer is this surface's live `wl_surface` proxy, on the windows'
        // connection, and `keep` keeps it alive.
        let handle = unsafe { WaylandSurface::new(pointer, keep) }
            .on_resize(move |width, height| {
                if let Some(this) = this.upgrade() {
                    this.resize((width, height));
                }
            })
            .on_unmap(move || {
                if let Some(this) = unmap.upgrade() {
                    this.unmap();
                }
            })
            .backdrop(|| *BACKDROP.lock().unwrap_or_else(PoisonError::into_inner))
            .on_failure(move || {
                if let Some(this) = failed.upgrade()
                    && !this.failed.swap(true, Ordering::AcqRel)
                {
                    (this.page.wake)();
                }
            });
        Some(handle)
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire) || BUFFER_FAILED.load(Ordering::Acquire)
    }

    /// Attaches `frame` and commits it.
    pub(super) fn present(&self, frame: &Frame<'_>) -> Presented {
        if self.failed() {
            return Presented::Failed;
        }
        let Some(presenter) = PRESENTER.get().and_then(Option::as_ref) else {
            return Presented::Failed;
        };
        let mut buffers = self.buffers.lock().unwrap_or_else(PoisonError::into_inner);
        let buffer = match buffers.get(&frame.key) {
            Some(buffer) => Arc::clone(buffer),
            None => {
                if buffers.len() >= KEPT_BUFFERS {
                    self.forget_unheld(&mut buffers, false);
                }
                let (format, modifier) = buffer_format(frame.format, frame.modifier);
                let buffer = Arc::new(Buffer {
                    key: frame.key,
                    made: Mutex::new(Made::Pending),
                    page: Arc::downgrade(&self.page),
                });
                let params = presenter
                    .dmabuf
                    .create_params(&presenter.buffer_queue, buffer.clone());
                params.add(
                    frame.fd.as_fd(),
                    0,
                    frame.offset,
                    frame.stride,
                    (modifier >> 32) as u32,
                    modifier as u32,
                );
                params.create(
                    frame.buffer_size[0] as i32,
                    frame.buffer_size[1] as i32,
                    format,
                    zwp_linux_buffer_params_v1::Flags::empty(),
                );
                if flush_or_wake(&presenter.buffer_conn, &presenter.flush_wake).is_err() {
                    return Presented::Failed;
                }
                buffers.insert(frame.key, buffer);
                return Presented::Pending;
            }
        };
        let made = buffer.made.lock().unwrap_or_else(PoisonError::into_inner);
        let wl_buffer = match &*made {
            Made::Pending => return Presented::Pending,
            Made::Failed => return Presented::Failed,
            Made::Ready(wl_buffer) => wl_buffer,
        };
        // Held until the commit, so `resize` can't commit this surface halfway through.
        let mut held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        drop(buffers);
        if !held.can_reattach(&buffer) {
            return Presented::Pending;
        }
        if !self.page.completion.display(frame.serial) {
            return Presented::Pending;
        }
        held.newest = frame.serial;
        let current = Current {
            serial: frame.serial,
            buffer: wl_buffer.clone(),
            owner: buffer.clone(),
            size: [frame.width, frame.height],
            scale: frame.scale,
        };
        if held.awaits_place(&current) {
            held.place_pending = true;
            held.current = Some(current);
            return Presented::Shown;
        }
        held.attach(buffer.clone(), frame.serial, &self.page.completion);
        self.show(&current, &mut held);
        held.current = Some(current);
        self.surface.commit();
        drop(held);
        drop(made);
        if flush_or_wake(&presenter.conn, &presenter.flush_wake).is_err() {
            return Presented::Failed;
        }
        Presented::Shown
    }

    /// Holds back frames of another size than the page's place until `resize`, which shows the
    /// newest together with the window's new layout.
    pub(super) fn await_place(&self) {
        self.page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .awaits_place_until = Some(Instant::now() + PLACE_WAIT);
    }

    /// Bound the engine wait even when a still page sends no more frames.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) fn place_timeout(&self, now: Instant) -> Option<Duration> {
        let mut held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !held.place_pending {
            return None;
        }
        let deadline = held.awaits_place_until?;
        if deadline > now {
            return Some(deadline - now);
        }
        held.awaits_place_until = None;
        self.resize_held(&mut held);
        None
    }

    /// Forgets the frame on show, as the frames go to Rune now. The frame stays on screen until
    /// the window draws the page itself and unmaps this surface, so nothing shows between them.
    pub(super) fn release(&self) {
        let mut held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.place_pending = false;
        held.current = None;
        held.feedback.cancel();
        drop(held);
        let mut buffers = self.buffers.lock().unwrap_or_else(PoisonError::into_inner);
        self.forget_unheld(&mut buffers, false);
    }

    /// Attaches `current` and cuts it to the page's place, for the caller to commit.
    fn show(&self, current: &Current, held: &mut Held) {
        self.surface.attach(Some(&current.buffer), 0, 0);
        let ([source_width, source_height], [width, height]) =
            crop(current.size, current.scale, held.place);
        self.surface
            .damage_buffer(0, 0, current.size[0] as i32, current.size[1] as i32);
        self.viewport
            .set_source(0.0, 0.0, source_width, source_height);
        self.viewport.set_destination(width, height);
        if let Some(presenter) = PRESENTER.get().and_then(Option::as_ref)
            && let Some(presentation) = &presenter.presentation
        {
            let _ =
                held.feedback
                    .request(presentation, &presenter.queue, &self.surface, &self.page);
        }
    }

    #[cfg(feature = "ladybird-bridge")]
    pub(super) fn take_refresh(&self) -> Option<Refresh> {
        self.page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .feedback
            .take()
    }

    /// Cuts the frame on screen to the page's new place and commits it, for Rune's window commit
    /// to apply (`WaylandSurface::on_resize`). Hyprland applies a viewport only together with a
    /// buffer, so this attaches the frame again. After Rune unmaps the page, replay waits for
    /// any outstanding release before taking a fresh hold and attaching its last frame.
    fn resize(&self, place: (i32, i32)) {
        let mut held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.place = Some(place);
        held.awaits_place_until = None;
        self.resize_held(&mut held);
    }

    fn resize_held(&self, held: &mut Held) {
        if self.failed() {
            return;
        }
        if let Some(current) = held.current.take() {
            // A continuously mapped dmabuf stays locked by Hyprland. After a detach its
            // release may be queued, so consume that release before starting a new read.
            // Compositors that copy and release a still-mapped buffer are not covered by
            // this assumption: their queued releases need per-commit release tracking.
            if !held.mapped && !held.can_reattach(&current.owner) {
                held.resize_pending = true;
                held.current = Some(current);
                return;
            }
            held.attach(current.owner.clone(), current.serial, &self.page.completion);
            self.show(&current, held);
            held.current = Some(current);
        }
        self.surface.commit();
        if let Some(presenter) = PRESENTER.get().and_then(Option::as_ref) {
            let _ = flush_or_wake(&presenter.conn, &presenter.flush_wake);
        }
    }

    /// Unmaps under the same lock as presentation and remembers that showing needs an attach.
    fn unmap(&self) {
        let mut held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        held.unmap();
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        drop(held);
        self.trim_buffers();
    }

    pub(super) fn trim_buffers(&self) {
        let mut buffers = self.buffers.lock().unwrap_or_else(PoisonError::into_inner);
        self.forget_unheld(&mut buffers, true);
    }

    /// Lets go of a hidden page's spare buffers, and unless `keep_shown`, of the one shown last:
    /// detached, the compositor releases it.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) fn evict(&self, keep_shown: bool) {
        if keep_shown {
            let mut buffers = self.buffers.lock().unwrap_or_else(PoisonError::into_inner);
            self.forget_unheld(&mut buffers, false);
            return;
        }
        self.release();
        self.unmap();
        if let Some(presenter) = PRESENTER.get().and_then(Option::as_ref) {
            let _ = flush_or_wake(&presenter.conn, &presenter.flush_wake);
        }
    }

    /// Lets go of the buffers the compositor no longer holds, but the last one shown.
    fn forget_unheld(&self, buffers: &mut HashMap<BufferKey, Arc<Buffer>>, keep_pending: bool) {
        let held = self
            .page
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let current = held.current.as_ref().map(|current| current.owner.key);
        buffers.retain(|key, buffer| {
            current == Some(*key)
                || held.buffers.values().any(|held| held.buffer.key == *key)
                || (keep_pending
                    && matches!(
                        *buffer.made.lock().unwrap_or_else(PoisonError::into_inner),
                        Made::Pending
                    ))
        });
    }
}

impl Drop for PageSurface {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.surface.destroy();
        if let Some(presenter) = PRESENTER.get().and_then(Option::as_ref) {
            let _ = flush_or_wake(&presenter.conn, &presenter.flush_wake);
        }
    }
}

fn buffer_format(format: u32, modifier: u64) -> (u32, u64) {
    // Match the opaque fourcc selected in feedback. Preserve the old import when the
    // compositor didn't provide applicable feedback; Rune still receives the original format.
    #[cfg(feature = "ladybird-bridge")]
    {
        compositor_presentation()
            .filter(|feedback| !feedback.modifiers.is_empty())
            .filter(|_| format == u32::from_le_bytes(*b"AR24"))
            .map_or((format, modifier), |feedback| {
                (
                    device::XRGB8888,
                    device::import_modifier(modifier, &feedback.modifiers),
                )
            })
    }
    #[cfg(not(feature = "ladybird-bridge"))]
    {
        (format, modifier)
    }
}

/// A buffer's data: the backing store it shows, set once it is made.
#[derive(Default)]
struct BufferData(OnceLock<Weak<Buffer>>);

struct BufferEvents;

wayland_client::delegate_noop!(BufferEvents: ignore WlRegistry);
wayland_client::delegate_noop!(BufferEvents: ignore ZwpLinuxDmabufV1);

impl Dispatch<ZwpLinuxBufferParamsV1, Arc<Buffer>> for BufferEvents {
    fn event(
        _: &mut Self,
        params: &ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        buffer: &Arc<Buffer>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let made = match event {
            zwp_linux_buffer_params_v1::Event::Created { buffer: wl_buffer } => {
                if let Some(data) = wl_buffer.data::<BufferData>() {
                    let _ = data.0.set(Arc::downgrade(buffer));
                }
                Made::Ready(wl_buffer)
            }
            zwp_linux_buffer_params_v1::Event::Failed => {
                elaris_core::log::warn!(
                    "engine",
                    "the compositor can't show a page's frames; Rune draws them"
                );
                Made::Failed
            }
            _ => return,
        };
        params.destroy();
        *buffer.made.lock().unwrap_or_else(PoisonError::into_inner) = made;
        if let Some(page) = buffer.page.upgrade() {
            (page.wake)();
        }
    }

    wayland_client::event_created_child!(BufferEvents, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, BufferData::default()),
    ]);
}

impl Dispatch<WlBuffer, BufferData> for BufferEvents {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        data: &BufferData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event
            && let Some(buffer) = data.0.get().and_then(Weak::upgrade)
            && let Some(page) = buffer.page.upgrade()
        {
            page.released(&buffer);
        }
    }
}

/// Objects whose events carry nothing the surfaces need.
macro_rules! ignore_events {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for State {
            fn event(
                _: &mut Self,
                _: &$proxy,
                _: <$proxy as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

ignore_events!(
    WlCompositor,
    WlOutput,
    WlSubcompositor,
    WlSurface,
    WpViewporter,
    WpViewport,
    wayland_client::protocol::wl_region::WlRegion
);

#[cfg(test)]
ignore_events!(
    WlRegistry,
    wayland_client::protocol::wl_shm::WlShm,
    wayland_client::protocol::wl_shm_pool::WlShmPool
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn fill_socket(mut client: &UnixStream) -> usize {
        let mut filled = 0;
        loop {
            match client.write(&[0; 4096]) {
                Ok(n) => filled += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return filled,
                Err(e) => panic!("{e}"),
            }
        }
    }

    #[test]
    fn blocked_producer_wakes_input_only_worker_without_a_server_event() {
        let (client, server) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let host = Connection::from_socket(client.try_clone().unwrap()).unwrap();
        let display = NonNull::new(host.backend().display_ptr().cast()).unwrap();
        // SAFETY: The host outlives both guest queues and the scoped worker.
        let (pages, buffers) = unsafe { page_connections(display) };
        let mut queue = buffers.new_event_queue::<BufferEvents>();
        let handle = queue.handle();
        let wake = flush_wake().unwrap();
        let _marker = buffers.display().get_registry(&handle, ());
        std::thread::scope(|scope| {
            // Close the peer before joining the worker, even on timeout.
            let mut server = server;
            scope.spawn(|| {
                while dispatch_buffers(&mut queue, &pages, &wake, || panic!("unexpected input"))
                    .is_ok()
                {}
            });
            // Only the worker can flush this marker. Its poll mask is now input-only.
            server.read_exact(&mut [0; 12]).unwrap();
            let filled = fill_socket(&client);
            let registry = buffers.display().get_registry(&handle, ());
            assert!(matches!(
                buffers.flush(),
                Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock
            ));
            flush_or_wake(&buffers, &wake).unwrap();
            server.read_exact(&mut vec![0; filled]).unwrap();
            let mut request = [0; 12];
            server.read_exact(&mut request).unwrap();
            assert_eq!(request[8..], registry.id().protocol_id().to_ne_bytes());
        });
    }

    #[test]
    fn buffer_worker_reads_while_flush_is_backpressured_then_retries() {
        let (client, mut server) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        let host = Connection::from_socket(client.try_clone().unwrap()).unwrap();
        let display = NonNull::new(host.backend().display_ptr().cast()).unwrap();
        // SAFETY: The host outlives both guest queues.
        let (pages, buffers) = unsafe { page_connections(display) };
        let mut queue = buffers.new_event_queue::<BufferEvents>();
        let registry = buffers.display().get_registry(&queue.handle(), ());
        let wake = flush_wake().unwrap();
        let dispatch = |queue: &mut _| {
            dispatch_buffers(queue, &pages, &wake, || {
                panic!("buffer-only read woke the UI")
            })
        };
        // Fill the outbound socket while leaving a get_registry request in libwayland.
        let filled = fill_socket(&client);
        assert!(matches!(
            queue.flush(),
            Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock
        ));
        let send = |mut peer: &UnixStream| {
            for word in [registry.id().protocol_id(), (12 << 16) | 1, 42] {
                peer.write_all(&word.to_ne_bytes()).unwrap();
            }
        };
        send(&server);
        dispatch(&mut queue).unwrap();
        assert_eq!(queue.dispatch_pending(&mut BufferEvents).unwrap(), 1);
        server.read_exact(&mut vec![0; filled]).unwrap();
        send(&server);
        dispatch(&mut queue).unwrap();
        server.set_nonblocking(true).unwrap();
        server.read_exact(&mut [0; 12]).unwrap();
        drop(server);
        assert!(dispatch(&mut queue).is_err());
    }

    struct Replay {
        surface: Arc<PageSurface>,
        buffer: Arc<Buffer>,
        buffer_id: u32,
        connection: Connection,
        server: UnixStream,
        wakes: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Replay {
        fn new() -> Self {
            let (client, server) = UnixStream::pair().unwrap();
            let connection = Connection::from_socket(client).unwrap();
            let queue = connection.new_event_queue::<State>();
            let handle = queue.handle();
            let registry = connection.display().get_registry(&handle, ());
            let compositor = registry.bind::<WlCompositor, _, _>(1, 4, &handle, ());
            let viewporter = registry.bind::<WpViewporter, _, _>(2, 1, &handle, ());
            let shm =
                registry.bind::<wayland_client::protocol::wl_shm::WlShm, _, _>(3, 1, &handle, ());
            let fd = std::fs::File::open("/dev/zero").unwrap();
            let pool = shm.create_pool(fd.as_fd(), 800 * 600 * 4, &handle, ());
            let buffer_events = connection.new_event_queue::<BufferEvents>();
            let wl_buffer = pool.create_buffer(
                0,
                800,
                600,
                3200,
                wayland_client::protocol::wl_shm::Format::Argb8888,
                &buffer_events.handle(),
                BufferData::default(),
            );
            let wl_surface = compositor.create_surface(&handle, ());
            let viewport = viewporter.get_viewport(&wl_surface, &handle, ());
            let completion = Arc::new(super::super::gpu::Completion::default());
            let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counted = wakes.clone();
            let surface = Arc::new_cyclic(|surface_ref| PageSurface {
                failed: AtomicBool::new(false),
                surface: wl_surface,
                viewport,
                buffers: Mutex::default(),
                page: Arc::new(Page {
                    held: Mutex::default(),
                    surface: surface_ref.clone(),
                    completion: completion.clone(),
                    wake: Arc::new(move || {
                        counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }),
                }),
            });
            let buffer = Arc::new(Buffer {
                key: (1, 2, 3, [800, 600], 0, 3200, 0, 0),
                made: Mutex::new(Made::Ready(wl_buffer.clone())),
                page: Arc::downgrade(&surface.page),
            });
            assert!(completion.display(7));
            {
                let mut held = surface.page.held.lock().unwrap();
                held.attach(buffer.clone(), 7, &completion);
                held.newest = 7;
                held.current = Some(Current {
                    serial: 7,
                    buffer: wl_buffer.clone(),
                    owner: buffer.clone(),
                    size: [800, 600],
                    scale: 1.0,
                });
            }
            server.set_nonblocking(true).unwrap();
            let mut replay = Self {
                surface,
                buffer_id: wl_buffer.id().protocol_id(),
                buffer,
                connection,
                server,
                wakes,
            };
            replay.attachments();
            replay
        }

        fn wakes(&self) -> usize {
            self.wakes.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn held(&self) -> std::sync::MutexGuard<'_, Held> {
            self.surface.page.held.lock().unwrap()
        }

        fn completion(&self) -> &super::super::gpu::Completion {
            &self.surface.page.completion
        }

        // Decode requests from a private socket, without connecting to a compositor.
        fn attachments(&mut self) -> Vec<u32> {
            self.connection.flush().unwrap();
            let mut bytes = Vec::new();
            match self.server.read_to_end(&mut bytes) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                result => {
                    result.unwrap();
                }
            }
            let mut attachments = Vec::new();
            while !bytes.is_empty() {
                let object = u32::from_ne_bytes(bytes[..4].try_into().unwrap());
                let header = u32::from_ne_bytes(bytes[4..8].try_into().unwrap());
                if object == self.surface.surface.id().protocol_id()
                    && header as u16 == wayland_client::protocol::wl_surface::REQ_ATTACH_OPCODE
                {
                    attachments.push(u32::from_ne_bytes(bytes[8..12].try_into().unwrap()));
                }
                bytes.drain(..(header >> 16) as usize);
            }
            attachments
        }
    }

    #[test]
    fn fullscreen_frame_replays_once_on_placement_or_timeout() {
        for placed in [false, true] {
            let mut replay = Replay::new();
            replay.surface.await_place();
            let deadline = {
                let mut held = replay.held();
                held.place = Some((640, 480));
                assert!(held.awaits_place(held.current.as_ref().unwrap()));
                held.place_pending = true;
                held.awaits_place_until.unwrap()
            };
            assert!(replay.surface.place_timeout(Instant::now()).is_some());
            assert!(replay.attachments().is_empty());
            if placed {
                replay.surface.resize((800, 600));
                assert_eq!(replay.attachments(), [replay.buffer_id]);
            }
            assert_eq!(replay.surface.place_timeout(deadline), None);
            assert_eq!(
                replay.attachments(),
                if placed {
                    vec![]
                } else {
                    vec![replay.buffer_id]
                }
            );
            assert_eq!(replay.surface.place_timeout(deadline), None);
            assert!(replay.attachments().is_empty());
        }
    }

    #[test]
    fn unmapping_discards_old_imports_without_losing_the_buffer_for_replay() {
        let mut replay = Replay::new();
        let mut key = replay.buffer.key;
        key.0 += 1;
        let old = Arc::new(Buffer {
            key,
            made: Mutex::new(Made::Failed),
            page: Arc::downgrade(&replay.surface.page),
        });
        let stale = Arc::downgrade(&old);
        replay
            .surface
            .buffers
            .lock()
            .unwrap()
            .extend([(replay.buffer.key, replay.buffer.clone()), (old.key, old)]);
        replay.surface.unmap();
        assert!(stale.upgrade().is_none());
        assert_eq!(replay.attachments(), [0]);
        replay.surface.page.released(&replay.buffer);
        replay.surface.resize((800, 600));
        assert_eq!(replay.attachments(), [replay.buffer_id]);
        replay.surface.release();
        replay.surface.page.released(&replay.buffer);
        assert!(replay.surface.buffers.lock().unwrap().is_empty());
    }

    #[test]
    fn pending_import_survives_a_temporary_unmap_but_not_a_renderer_handoff() {
        let replay = Replay::new();
        let mut key = replay.buffer.key;
        key.0 += 1;
        let pending = Arc::new(Buffer {
            key,
            made: Mutex::new(Made::Pending),
            page: Arc::downgrade(&replay.surface.page),
        });
        let surface = &replay.surface;
        surface.buffers.lock().unwrap().extend([
            (replay.buffer.key, replay.buffer.clone()),
            (key, pending.clone()),
        ]);
        surface.unmap();
        assert!(surface.buffer_pending(key));
        surface.release();
        assert!(!surface.buffer_pending(key));
        assert_eq!(surface.buffers.lock().unwrap().len(), 1);
        assert!(!replay.held().can_reattach(&replay.buffer));
        surface.page.released(&replay.buffer);
        assert!(surface.buffers.lock().unwrap().is_empty());
        assert!(replay.held().can_reattach(&replay.buffer));
    }

    #[test]
    fn mapped_resize_reattaches_with_one_hold() {
        let mut replay = Replay::new();
        for place in [(640, 480), (700, 500), (800, 600)] {
            replay.surface.resize(place);
            assert_eq!(replay.attachments(), [replay.buffer_id]);
            let held = replay.held();
            assert_eq!(held.buffers.len(), 1);
            assert!(!held.resize_pending);
        }
        assert!(replay.completion().display(8));
        assert_eq!(replay.completion().completed(), 6);
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.completion().completed(), 7);
    }

    #[test]
    fn remap_waits_for_release_then_reattaches() {
        let mut replay = Replay::new();
        replay.surface.unmap();
        assert_eq!(replay.attachments(), [0]);
        replay.surface.resize((640, 480));
        replay.surface.resize((700, 500));
        assert!(replay.attachments().is_empty());
        {
            let held = replay.held();
            assert!(!held.mapped);
            assert!(held.resize_pending);
            assert_eq!(held.buffers.len(), 1);
        }
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.attachments(), [replay.buffer_id]);
        let held = replay.held();
        assert!(held.mapped);
        assert!(!held.resize_pending);
        assert_eq!(held.place, Some((700, 500)));
        assert!(!held.can_reattach(&replay.buffer));
    }

    #[test]
    fn remap_after_release_reattaches_immediately() {
        let mut replay = Replay::new();
        replay.surface.unmap();
        replay.attachments();
        replay.surface.page.released(&replay.buffer);
        assert!(replay.held().can_reattach(&replay.buffer));
        replay.surface.resize((640, 480));
        assert_eq!(replay.attachments(), [replay.buffer_id]);
        let held = replay.held();
        assert!(held.mapped);
        assert!(!held.resize_pending);
        assert!(!held.can_reattach(&replay.buffer));
    }

    #[test]
    fn stale_detach_release_cannot_finish_the_reattachment() {
        let replay = Replay::new();
        replay.surface.unmap();
        replay.surface.resize((640, 480));
        assert!(replay.completion().display(8));
        assert_eq!(replay.completion().completed(), 6);
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.completion().completed(), 6);
        assert!(!replay.held().can_reattach(&replay.buffer));
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.completion().completed(), 7);
    }

    #[test]
    fn a_release_that_frees_the_shown_buffer_wakes_the_engine_once() {
        let mut replay = Replay::new();
        replay.surface.unmap();
        replay.attachments();
        // The shown frame stays pinned, so this release finishes no frame, but the buffer can be
        // attached again and a waiting replay must hear of it.
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.completion().completed(), 6);
        assert!(replay.held().can_reattach(&replay.buffer));
        assert_eq!(replay.wakes(), 1);
        replay.surface.page.released(&replay.buffer);
        assert_eq!(replay.wakes(), 1);
    }

    #[test]
    fn eviction_keeps_only_the_buffer_that_shows_again() {
        let mut replay = Replay::new();
        let spare = Arc::new(Buffer {
            key: (2, 2, 4, [800, 600], 0, 3200, 0, 0),
            made: Mutex::new(Made::Pending),
            page: Arc::downgrade(&replay.surface.page),
        });
        {
            let mut buffers = replay.surface.buffers.lock().unwrap();
            buffers.insert(replay.buffer.key, replay.buffer.clone());
            buffers.insert(spare.key, spare);
        }
        replay.surface.unmap();
        replay.surface.page.released(&replay.buffer);
        replay.attachments();

        replay.surface.evict(true);
        let keys = |replay: &Replay| -> Vec<BufferKey> {
            let buffers = replay.surface.buffers.lock().unwrap();
            buffers.keys().copied().collect()
        };
        assert_eq!(keys(&replay), [replay.buffer.key]);
        assert!(replay.attachments().is_empty());
        replay.surface.resize((800, 600));
        assert_eq!(replay.attachments(), [replay.buffer_id]);

        // Evicted outright, the page detaches; its store goes back once the compositor is done.
        replay.surface.evict(false);
        assert_eq!(replay.attachments(), [0]);
        assert!(replay.held().current.is_none());
        assert_eq!(keys(&replay), [replay.buffer.key]);
        replay.surface.page.released(&replay.buffer);
        assert!(keys(&replay).is_empty());
        assert!(replay.completion().display(8));
        assert_eq!(replay.completion().completed(), 7);
    }

    #[test]
    fn hiding_again_cancels_a_pending_replay() {
        let replay = Replay::new();
        replay.surface.unmap();
        replay.surface.resize((640, 480));
        replay.surface.unmap();
        replay.surface.page.released(&replay.buffer);
        let held = replay.held();
        assert!(!held.mapped);
        assert!(!held.resize_pending);
        assert!(held.can_reattach(&replay.buffer));
    }

    #[test]
    fn new_frame_supersedes_a_pending_replay() {
        let replay = Replay::new();
        replay.surface.unmap();
        replay.surface.resize((640, 480));
        let next = Arc::new(Buffer {
            key: (2, 2, 4, [800, 600], 0, 3200, 0, 0),
            made: Mutex::new(Made::Pending),
            page: Arc::downgrade(&replay.surface.page),
        });
        assert!(replay.completion().display(8));
        {
            let mut held = replay.held();
            held.attach(next.clone(), 8, replay.completion());
            held.newest = 8;
            let current = held.current.as_mut().unwrap();
            current.owner = next.clone();
            current.serial = 8;
        }
        replay.surface.page.released(&replay.buffer);
        let held = replay.held();
        assert!(held.mapped);
        assert!(!held.resize_pending);
        assert!(Arc::ptr_eq(&held.current.as_ref().unwrap().owner, &next));
        assert!(held.can_reattach(&replay.buffer));
        assert!(!held.can_reattach(&next));
        assert_eq!(replay.completion().completed(), 7);
    }

    #[test]
    fn frames_show_at_their_own_size() {
        // A frame wider than its place loses its right edge, inside the buffer.
        assert_eq!(
            crop([1600, 900], 2.0, Some((600, 450))),
            ([1200.0, 900.0], [600, 450])
        );
        // A frame smaller than its place keeps its size, so the page doesn't jump in scale when
        // the next frame comes.
        assert_eq!(
            crop([1000, 900], 2.0, Some((800, 600))),
            ([1000.0, 900.0], [500, 450])
        );
        // Each side on its own: cut across, left short down.
        assert_eq!(
            crop([1600, 900], 2.0, Some((600, 600))),
            ([1200.0, 900.0], [600, 450])
        );
        // At a fractional scale the source never runs past the buffer.
        let ([width, _], _) = crop([1001, 10], 1.25, Some((2000, 10)));
        assert!(width <= 1001.0);
        // Before Rune places the page, the whole frame shows.
        assert_eq!(crop([800, 600], 1.0, None), ([800.0, 600.0], [800, 600]));
    }
}
