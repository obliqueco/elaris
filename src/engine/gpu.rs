// SPDX-License-Identifier: GPL-3.0-only

//! Page frames Rune's GPU draws in place, with no CPU copy.
//!
//! macOS: the bridge copies each frame on the GPU into an IOSurface of its own and the surface is
//! wrapped for Rune. Rune keeps the surfaces it has drawn until its window rests, so it never gets
//! Ladybird's own backing stores, which the Compositor does not repaint while another process holds
//! them. The bridge reuses a surface once Rune reports it has drawn a newer frame, and frees its
//! spare ones once the page stops painting.
//!
//! Linux: each frame is the dmabuf of Ladybird's backing store. Under Wayland a tab's frames go to
//! a subsurface of its own under the window (`wayland`), which the desktop's compositor shows as
//! they are committed; it releases each buffer once it no longer reads it. When a native
//! subsurface cannot be used, the view switches to Ladybird's bitmap frames rather than handing
//! the page dmabuf to the Rune window renderer.

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::Arc;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
#[cfg(target_os = "linux")]
use std::sync::{Mutex, OnceLock};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use elaris::ladybird::GpuFrame;
use elaris_ui::NativeSurface;

#[cfg(target_os = "macos")]
use elaris_ui::native_surface::macos::PixelBuffer;
#[cfg(target_os = "macos")]
use elaris_ui::native_surface::{ColorInfo, FrameTiming};

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
const CPU_FRAMES_VARIABLE: &str = "ELARIS_CPU_FRAMES";
#[cfg(target_os = "linux")]
const GPU_FRAMES_VARIABLE: &str = "ELARIS_GPU_FRAMES";

/// Whether new tabs show their frames through the GPU. On macOS that is the default and
/// `ELARIS_CPU_FRAMES=1` copies through the CPU instead. On Linux it is available only under
/// Wayland, where the frames show in subsurfaces; other sessions use Ladybird's bitmap frames.
/// `ELARIS_GPU_FRAMES=0` can disable the Wayland path. Either GPU path needs a Ladybird built with
/// Vulkan dmabuf images.
pub(super) fn enabled() -> bool {
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return false;
    #[cfg(target_os = "macos")]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            elaris_core::dev::var(CPU_FRAMES_VARIABLE).is_none_or(|value| value == "0")
        })
    }
    #[cfg(target_os = "linux")]
    {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| {
            let wanted = super::wayland::session()
                && elaris_core::dev::var(GPU_FRAMES_VARIABLE).is_none_or(|value| value != "0")
                && desktop_takes_gpu_frames();
            #[cfg(feature = "ladybird-bridge")]
            if wanted {
                if let Some(presentation) = super::wayland::compositor_presentation() {
                    elaris::ladybird::set_presentation_device(
                        presentation.device,
                        &presentation.modifiers,
                    );
                }
                if !elaris::ladybird::gpu_frames_supported() {
                    CPU_FALLBACK.store(true, Ordering::Release);
                    return false;
                }
            }
            wanted
        })
    }
}

/// Set only when Vulkan fails to start. Ladybird can still paint on the GPU and read pixels
/// back for a view that needs bitmap frames.
#[cfg(target_os = "linux")]
static CPU_FALLBACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether pages are painted on the CPU because the GPU path failed, not because it was off.
pub(crate) fn cpu_fallback() -> bool {
    #[cfg(target_os = "linux")]
    return CPU_FALLBACK.load(Ordering::Acquire);
    #[cfg(not(target_os = "linux"))]
    false
}

/// Whether the desktop's GPU can be handed page frames. Without the proprietary NVIDIA driver it
/// can. With it, see [`nvidia_takes_gpu_frames`]; a build without the bridge can't ask the desktop.
#[cfg(target_os = "linux")]
fn desktop_takes_gpu_frames() -> bool {
    if !std::path::Path::new("/proc/driver/nvidia/version").exists() {
        return true;
    }
    #[cfg(feature = "ladybird-bridge")]
    return super::wayland::compositor_presentation().is_some_and(|presentation| {
        nvidia_takes_gpu_frames(
            drm_driver(presentation.device).as_deref(),
            &presentation.modifiers,
            || elaris_ui::native_surface::linux::shareable_modifiers(presentation.device),
        )
    });
    #[cfg(not(feature = "ladybird-bridge"))]
    false
}

/// Whether frames can go through the GPU on a machine with the proprietary NVIDIA driver, whose
/// desktop presents on a GPU run by `driver` and advertises the layouts `advertised`. A hybrid
/// laptop whose desktop runs on another driver's GPU always can: Ladybird paints on that GPU, and
/// without it every frame is read back from the NVIDIA one.
///
/// NVIDIA's driver can't render into linear images, and with no layout in common Ladybird shares
/// one the desktop never advertised. So its GPU takes frames only when it can share one of the
/// desktop's explicit tiled layouts (`shareable`). An unknown GPU is assumed to be NVIDIA's.
#[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
fn nvidia_takes_gpu_frames(
    driver: Option<&str>,
    advertised: &[u64],
    shareable: impl FnOnce() -> Vec<u64>,
) -> bool {
    use elaris_ui::native_surface::linux::DRM_FORMAT_MOD_LINEAR;

    let Some(driver) = driver else {
        return false;
    };
    if driver != "nvidia" {
        return true;
    }
    let tiled = |modifier: &u64| {
        ![DRM_FORMAT_MOD_LINEAR, super::wayland::IMPLICIT_MODIFIER].contains(modifier)
    };
    advertised.iter().any(tiled)
        && shareable()
            .iter()
            .any(|modifier| tiled(modifier) && advertised.contains(modifier))
}

/// The kernel driver behind DRM device number `device`, such as `amdgpu` or `nvidia`.
#[cfg(all(target_os = "linux", feature = "ladybird-bridge"))]
fn drm_driver(device: u64) -> Option<String> {
    let path = format!(
        "/sys/dev/char/{}:{}/device/driver",
        libc::major(device),
        libc::minor(device)
    );
    let driver = std::fs::read_link(path).ok()?;
    Some(driver.file_name()?.to_string_lossy().into_owned())
}

/// Whether the Compositor may show frames in a layer of its own (`Surface::hosts_layer`):
/// on whenever `CALayerHost` exists, unless a development build sets `ELARIS_REMOTE_LAYERS=0`.
/// Never in unit tests or headless renders, which have no window to host the layer.
#[cfg(target_os = "macos")]
pub(super) fn remote_layers() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !cfg!(test)
            && !elaris_ui::is_headless()
            && elaris_core::dev::var(REMOTE_LAYERS_VARIABLE).is_none_or(|value| value != "0")
            && remote_layer::supported()
    })
}

#[cfg(target_os = "macos")]
const REMOTE_LAYERS_VARIABLE: &str = "ELARIS_REMOTE_LAYERS";

#[cfg(target_os = "linux")]
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where the engine shows a tab's GPU frames, shared with the window that draws them.
#[derive(Clone)]
pub(crate) struct GpuSurface {
    native: NativeSurface,
    /// Which of the current view's frames the host renderer has finished with.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    #[cfg(target_os = "macos")]
    frames: Arc<ViewFrames>,
    /// The sRGB colour the hosted layer paints behind the page's content (`set_layer_background`).
    #[cfg(target_os = "macos")]
    background: Arc<std::sync::Mutex<Option<[f32; 4]>>>,
    #[cfg(target_os = "linux")]
    linux: Arc<Mutex<Arc<Linux>>>,
}

/// What the Linux path remembers between frames.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Linux {
    /// Frame releases from Wayland and bitmap presentation, combined across a live handoff.
    completion: Arc<Completion>,
    /// The subsurface the frames show in under Wayland, made the first time the tab is hosted.
    page: OnceLock<Option<Arc<super::wayland::PageSurface>>>,
    /// Frames go to `page` rather than the window renderer.
    hosted: std::sync::atomic::AtomicBool,
    /// The window shows `page` in place of its own drawing. Set only once a frame has been
    /// committed to it, so the window never cuts a hole for a subsurface the compositor has
    /// nothing in.
    attached: std::sync::atomic::AtomicBool,
    /// The compositor refused the page's frames, so the view uses bitmaps from then on.
    refused: std::sync::atomic::AtomicBool,
    /// The view is showing a bitmap rather than a native GPU surface.
    bitmap: std::sync::atomic::AtomicBool,
    pending_buffer: Mutex<Option<BufferKey>>,
}

/// The newest frame of the current view that Rune has finished drawing (macOS). A reopened view
/// starts its serials over while a frame of the view before it can still be drawing, so each frame
/// id carries its view's generation above the serial, and a frame of another view counts for
/// nothing.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct ViewFrames(AtomicU64);

#[cfg(any(target_os = "macos", test))]
impl ViewFrames {
    const SERIAL_BITS: u32 = 48;
    const SERIAL: u64 = (1 << Self::SERIAL_BITS) - 1;

    /// Starts a new view, whose serials count from zero. Engine thread only.
    fn begin(&self) {
        let view = self.0.load(Ordering::Acquire) & !Self::SERIAL;
        self.0
            .store(view.wrapping_add(1 << Self::SERIAL_BITS), Ordering::Release);
    }

    /// The id to push the current view's frame `serial` with. Engine thread only.
    fn id(&self, serial: u64) -> u64 {
        self.0.load(Ordering::Acquire) & !Self::SERIAL | serial & Self::SERIAL
    }

    /// Notes that the frame pushed as `id` was drawn. True when it is the current view's newest.
    fn finish(&self, id: u64) -> bool {
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current & !Self::SERIAL == id & !Self::SERIAL && id > current).then_some(id)
            })
            .is_ok()
    }

    /// The newest serial of the current view that has been drawn.
    fn completed(&self) -> u64 {
        self.0.load(Ordering::Acquire) & Self::SERIAL
    }
}

/// Tracks which presentation path has finished with each Linux dmabuf frame. A frame is done with
/// once every path it went to has finished it.
#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct Completion {
    state: Mutex<CompletionState>,
    completed: AtomicU64,
    wake: Mutex<Option<Wake>>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct CompletionState {
    /// The displayed store can be replayed on a renderer handoff or a subsurface resize.
    displayed: Option<u64>,
    /// Frames up to this one can no longer show. It covers frames taken from Ladybird that were
    /// dropped before any renderer was given them, which no renderer reports as finished.
    superseded: u64,
    bitmap: Held,
    wayland: Held,
}

/// The frames a renderer was given and has not finished, in any order.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Held {
    pending: std::collections::BTreeMap<u64, usize>,
    submitted: u64,
}

#[cfg(target_os = "linux")]
impl Held {
    fn submit(&mut self, serial: u64) {
        *self.pending.entry(serial).or_default() += 1;
        self.submitted = self.submitted.max(serial);
    }

    /// Finishes every frame up to `serial`, for a renderer that reports how far it is done.
    fn finish_through(&mut self, serial: u64) {
        while let Some(oldest) = self.pending.first_entry() {
            if *oldest.key() > serial {
                break;
            }
            oldest.remove();
        }
    }

    /// The newest frame below every frame this renderer still holds, if it holds any, and the
    /// newest it was given. A frame it was never given is not held back by it.
    fn state(&self) -> (Option<u64>, u64) {
        let oldest = self
            .pending
            .first_key_value()
            .map(|(oldest, _)| oldest.saturating_sub(1));
        (oldest, self.submitted)
    }
}

#[cfg(target_os = "linux")]
impl Completion {
    fn wake(&self) {
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn advance(&self, state: std::sync::MutexGuard<'_, CompletionState>) -> bool {
        let done = state.finished_through();
        if done <= self.completed.load(Ordering::Relaxed) {
            return false;
        }
        self.completed.store(done, Ordering::Release);
        drop(state);
        self.wake();
        true
    }

    fn state(&self) -> std::sync::MutexGuard<'_, CompletionState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn completed(&self) -> u64 {
        self.completed.load(Ordering::Acquire)
    }

    /// Pins the store that either renderer may show again. A released serial cannot be reused.
    pub(super) fn display(&self, serial: u64) -> bool {
        let mut state = self.state();
        if serial <= self.completed() || state.displayed.is_some_and(|shown| serial < shown) {
            return false;
        }
        state.displayed = Some(serial);
        self.advance(state);
        true
    }

    /// Releases every frame before `latest`, Ladybird's newest, once the renderers still reading
    /// them are done. Only for a view with none of those frames on show or still to show.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    fn supersede(&self, latest: u64) {
        let mut state = self.state();
        state.displayed = state.displayed.filter(|shown| *shown >= latest);
        state.superseded = state.superseded.max(latest.saturating_sub(1));
        self.advance(state);
    }

    /// Whether the displayed store is older than the view's frame `latest`.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    fn displays_older_than(&self, latest: u64) -> bool {
        self.state().displayed.is_some_and(|shown| shown < latest)
    }

    pub(super) fn wayland_submitted(&self, serial: u64) {
        let mut state = self.state();
        state.wayland.submit(serial);
        self.advance(state);
    }

    /// The compositor is done with every frame up to `serial`.
    pub(super) fn wayland_finished(&self, serial: u64) -> bool {
        let mut state = self.state();
        state.wayland.finish_through(serial);
        self.advance(state)
    }
}

#[cfg(target_os = "linux")]
impl CompletionState {
    fn finished_through(&self) -> u64 {
        let (bitmap_held, bitmap_newest) = self.bitmap.state();
        let (wayland_held, wayland_newest) = self.wayland.state();
        let done = match (bitmap_held, wayland_held) {
            (Some(bitmap), Some(wayland)) => bitmap.min(wayland),
            (Some(held), None) | (None, Some(held)) => held,
            (None, None) => bitmap_newest.max(wayland_newest).max(self.superseded),
        };
        self.displayed
            .map_or(done, |serial| done.min(serial.saturating_sub(1)))
    }
}

/// A backing store's dmabuf allocation and import layout.
#[cfg(target_os = "linux")]
type BufferKey = super::wayland::BufferKey;

impl GpuSurface {
    #[cfg(target_os = "linux")]
    fn linux(&self) -> Arc<Linux> {
        Arc::clone(
            &self
                .linux
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// Starts a native view's serials with independent readers and completion callbacks.
    #[cfg(target_os = "linux")]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(super) fn begin_view(&self) {
        self.set_hosted(false);
        self.native.clear();
        *self
            .linux
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::default();
    }

    pub(super) fn new() -> Self {
        Self {
            native: NativeSurface::new(),
            #[cfg(target_os = "macos")]
            frames: Arc::default(),
            #[cfg(target_os = "macos")]
            background: Arc::default(),
            #[cfg(target_os = "linux")]
            linux: Arc::default(),
        }
    }

    pub(crate) fn shows_bitmap(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.linux().bitmap.load(Ordering::Acquire);
        #[cfg(not(target_os = "linux"))]
        false
    }

    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    pub(super) fn set_bitmap(&self, bitmap: bool) {
        if self.linux().bitmap.swap(bitmap, Ordering::AcqRel) == bitmap {
            return;
        }
        if bitmap {
            self.native.clear();
            self.set_hosted(false);
            self.trim_buffers();
        } else {
            super::wake_all_windows();
        }
    }

    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    pub(super) fn trim_buffers(&self) {
        let linux = self.linux();
        if let Some(Some(page)) = linux.page.get() {
            page.trim_buffers();
        }
    }

    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    pub(super) fn complete_bitmap(&self, serial: u64) {
        // The bitmap copy is finished, but older GPU frames can still have readers.
        let linux = self.linux();
        let mut state = linux.completion.state();
        state.bitmap.submitted = state.bitmap.submitted.max(serial);
        state.displayed = None;
        linux.completion.advance(state);
    }

    pub(crate) fn native(&self) -> &NativeSurface {
        &self.native
    }

    /// The newest frame serial the host renderer has finished with.
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(super) fn completed(&self) -> u64 {
        #[cfg(target_os = "macos")]
        {
            self.frames.completed()
        }
        #[cfg(target_os = "linux")]
        {
            self.linux().completion.completed()
        }
    }

    /// Runs `wake` whenever the GPU finishes a frame newer than any it finished before. Called once
    /// for each view the surface shows: on macOS that starts the view's frames from zero. The view
    /// before it keeps its last frame on screen until the new view pushes one.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(super) fn on_completed(&self, wake: impl Fn() + Send + Sync + 'static) {
        #[cfg(target_os = "macos")]
        {
            self.frames.begin();
            let frames = Arc::clone(&self.frames);
            self.native
                .set_observer(Arc::new(move |timing: FrameTiming| {
                    if timing.completed_at.is_some() && frames.finish(timing.frame_id) {
                        wake();
                    }
                }));
        }
        #[cfg(target_os = "linux")]
        {
            *self
                .linux()
                .completion
                .wake
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(wake));
        }
    }

    /// Shows the Compositor's CoreAnimation context `context_id` in place of pushed frames, or
    /// goes back to them for 0. Main thread only.
    #[cfg(target_os = "macos")]
    pub(crate) fn show_remote_layer(&self, context_id: u64) {
        let layer = u32::try_from(context_id)
            .ok()
            .filter(|&id| id != 0)
            .and_then(remote_layer::host);
        // SAFETY: `layer` is a CALayer made above, retained until the surface retains it.
        unsafe {
            self.native
                .set_layer(layer.as_ref().map(remote_layer::Host::as_ptr))
        };
        self.apply_layer_background();
    }

    /// Paints `rgba` (sRGB) behind the hosted layer's content. The window leaves the layer's whole
    /// place transparent, so while the page resizes to a new size the part its last frame doesn't
    /// cover would show the window behind it. Main thread only.
    #[cfg(target_os = "macos")]
    pub(crate) fn set_layer_background(&self, rgba: [f32; 4]) {
        let mut background = self
            .background
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if background.replace(rgba) != Some(rgba) {
            drop(background);
            self.apply_layer_background();
        }
    }

    #[cfg(target_os = "macos")]
    fn apply_layer_background(&self) {
        let background = *self
            .background
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let (Some(rgba), Some(layer)) = (background, self.native.layer()) {
            remote_layer::set_background(std::ptr::from_ref(&*layer).cast(), rgba);
        }
    }

    /// Drops what a hidden view keeps to show its frames, given Ladybird's newest frame `latest`.
    /// True when nothing is left on show, so the view must replay a frame before it is visible.
    ///
    /// A subsurface keeps the buffer of a frame that is still the newest: that store is
    /// Ladybird's own front buffer, so dropping it frees nothing and would blank the page while
    /// the compositor imports it again. The displayed serial stays pinned then, since `display`
    /// refuses a released one. Once Ladybird has moved on, the old store is released instead.
    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    pub(super) fn evict(&self, latest: u64) -> bool {
        let linux = self.linux();
        let outdated = linux.completion.displays_older_than(latest);
        let keeps = linux.attached.load(Ordering::Acquire) && !outdated;
        if !keeps {
            *linux
                .pending_buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            if linux.attached.swap(false, Ordering::AcqRel) {
                self.native.set_wayland_surface(None);
            }
            self.native.clear();
        }
        if let Some(Some(page)) = linux.page.get() {
            page.evict(keeps);
        }
        linux.completion.supersede(latest);
        !keeps
    }

    /// Releases the stores an evicted view still pins from before Ladybird's newest frame
    /// `latest`, since the view then replays that frame instead.
    #[cfg(all(target_os = "linux", any(test, feature = "ladybird-bridge")))]
    pub(super) fn release_outdated(&self, latest: u64) {
        self.linux().completion.supersede(latest);
    }

    /// The next frame is for another place in the window, so it shows once the page is there.
    #[cfg(target_os = "linux")]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(super) fn await_place(&self) {
        if let Some(Some(page)) = self.linux().page.get() {
            page.await_place();
        }
    }

    #[cfg(all(target_os = "linux", feature = "ladybird-bridge"))]
    pub(super) fn place_timeout(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        self.linux().page.get()?.as_ref()?.place_timeout(now)
    }

    #[cfg(target_os = "linux")]
    fn page(linux: &Arc<Linux>) -> Option<Arc<super::wayland::PageSurface>> {
        linux
            .page
            .get_or_init(|| {
                let weak = Arc::downgrade(linux);
                let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    let Some(linux) = weak.upgrade() else {
                        return;
                    };
                    linux.completion.wake();
                });
                super::wayland::PageSurface::new(Arc::clone(&linux.completion), wake)
            })
            .clone()
    }

    /// Shows `frame` in the tab's subsurface. If the compositor cannot accept it, the caller
    /// switches the view to Ladybird's bitmap frames. False when the frame has to wait for the
    /// subsurface's buffer to be made; the engine is woken to show it again.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(super) fn show(&self, frame: GpuFrame) -> Result<Shown, String> {
        #[cfg(target_os = "macos")]
        {
            // SAFETY: The bridge finished its copy before returning the surface, and does not
            // write it again until Rune reports a frame newer than this one drawn.
            let buffer =
                unsafe { PixelBuffer::from_iosurface(frame.io_surface, ColorInfo::default())? };
            self.native.push(buffer, self.frames.id(frame.serial))?;
        }
        #[cfg(target_os = "linux")]
        return self.show_dmabuf(frame);
        #[cfg(target_os = "macos")]
        // `Pixels::set` wakes the window for a new frame; pushing a surface frame does not, and
        // without it the page only redraws when something else, such as the pointer, does.
        super::wake_all_windows();
        #[cfg(target_os = "macos")]
        Ok(Shown::Rune)
    }

    #[cfg(target_os = "linux")]
    fn show_dmabuf(&self, frame: GpuFrame) -> Result<Shown, String> {
        use std::os::fd::OwnedFd;
        use std::os::unix::fs::MetadataExt;

        let linux = self.linux();
        let GpuFrame {
            dmabuf,
            bitmap_id,
            width,
            height,
            scale,
            serial,
            ..
        } = frame;
        // The descriptor names the buffer: stores keep theirs, so the inode tells a new buffer
        // from the one a retired store's number once had.
        let file = std::fs::File::from(dmabuf.fd);
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        let fd = OwnedFd::from(file);
        let key = (
            bitmap_id,
            metadata.dev(),
            metadata.ino(),
            dmabuf.size,
            dmabuf.offset,
            dmabuf.stride,
            dmabuf.modifier,
            dmabuf.format,
        );
        if linux.hosted.load(Ordering::Acquire)
            && let Some(page) = Self::page(&linux)
        {
            let shown = page.present(&super::wayland::Frame {
                key,
                fd: &fd,
                offset: dmabuf.offset,
                stride: dmabuf.stride,
                modifier: dmabuf.modifier,
                format: dmabuf.format,
                buffer_size: dmabuf.size,
                width,
                height,
                scale,
                serial,
            });
            let attached = linux.attached.load(Ordering::Acquire);
            *linux
                .pending_buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                matches!(shown, super::wayland::Presented::Pending).then_some(key);
            match shown {
                super::wayland::Presented::Shown => {
                    if !attached && let Some(handle) = page.handle() {
                        linux.attached.store(true, Ordering::Release);
                        self.native.set_wayland_surface(Some(handle));
                        super::wake_all_windows();
                    }
                    return Ok(Shown::Subsurface);
                }
                // Keep waiting if Wayland has accepted the frame but has not made its buffer.
                super::wayland::Presented::Pending if attached || dmabuf.modifier != 0 => {
                    return Ok(Shown::Waiting);
                }
                // Keep the previous subsurface frame until the compositor makes this buffer.
                super::wayland::Presented::Pending => return Ok(Shown::Waiting),
                super::wayland::Presented::Failed => {
                    linux.refused.store(true, Ordering::Release);
                    self.set_hosted(false);
                }
            }
        }
        // Linux never hands a page dmabuf to Rune. X11, failed Wayland imports and deliberately
        // unhosted pages all use Ladybird's CPU bitmap path instead.
        Ok(Shown::NeedsBitmap)
    }
}

#[cfg(test)]
mod view_frames_tests {
    use super::ViewFrames;

    #[test]
    fn a_reopened_view_counts_its_own_frames_from_zero() {
        let frames = ViewFrames::default();
        frames.begin();
        assert!(frames.finish(frames.id(40)));
        assert_eq!(frames.completed(), 40);
        frames.begin();
        assert_eq!(frames.completed(), 0);
        for serial in 1..=3 {
            assert!(frames.finish(frames.id(serial)));
            assert_eq!(frames.completed(), serial);
        }
    }

    #[test]
    fn a_frame_of_the_view_before_finishing_late_counts_for_nothing() {
        let frames = ViewFrames::default();
        frames.begin();
        let old = frames.id(40);
        frames.begin();
        assert!(frames.finish(frames.id(2)));
        assert!(!frames.finish(old));
        assert_eq!(frames.completed(), 2);
    }

    #[test]
    fn an_older_frame_finishing_after_a_newer_one_does_not_move_back() {
        let frames = ViewFrames::default();
        frames.begin();
        assert!(frames.finish(frames.id(5)));
        assert!(!frames.finish(frames.id(3)));
        assert_eq!(frames.completed(), 5);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod nvidia_tests {
    use super::nvidia_takes_gpu_frames;
    use crate::engine::wayland::IMPLICIT_MODIFIER;

    const LINEAR: u64 = 0;
    const TILED: [u64; 2] = [0x0300_0000_0060_6010, 0x0300_0000_0060_6011];

    fn unasked() -> Vec<u64> {
        panic!("the driver was asked for its layouts")
    }

    #[test]
    fn nvidia_shares_frames_in_a_tiled_layout_the_desktop_takes() {
        let advertised = [LINEAR, TILED[0], IMPLICIT_MODIFIER];
        assert!(nvidia_takes_gpu_frames(Some("nvidia"), &advertised, || {
            TILED.to_vec()
        }));
    }

    #[test]
    fn nvidia_without_a_common_tiled_layout_keeps_cpu_frames() {
        for shareable in [
            vec![],
            vec![TILED[1]],
            vec![LINEAR, IMPLICIT_MODIFIER, TILED[1]],
        ] {
            let advertised = [LINEAR, TILED[0], IMPLICIT_MODIFIER];
            assert!(!nvidia_takes_gpu_frames(
                Some("nvidia"),
                &advertised,
                || shareable
            ));
        }
    }

    #[test]
    fn nvidia_desktops_with_only_linear_or_implicit_layouts_keep_cpu_frames() {
        for advertised in [
            &[][..],
            &[LINEAR],
            &[IMPLICIT_MODIFIER],
            &[LINEAR, IMPLICIT_MODIFIER],
        ] {
            assert!(!nvidia_takes_gpu_frames(
                Some("nvidia"),
                advertised,
                unasked
            ));
        }
    }

    #[test]
    fn an_unknown_gpu_beside_the_nvidia_driver_keeps_cpu_frames() {
        assert!(!nvidia_takes_gpu_frames(None, &TILED, unasked));
    }

    #[test]
    fn a_hybrid_desktop_on_another_driver_shares_frames_whatever_its_layouts() {
        for driver in ["amdgpu", "i915", "xe", "nouveau"] {
            for advertised in [&[][..], &[LINEAR], &[IMPLICIT_MODIFIER], &TILED] {
                assert!(nvidia_takes_gpu_frames(Some(driver), advertised, unasked));
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod completion_tests {
    use super::{Completion, GpuFrame, GpuSurface, Shown};

    fn frame(serial: u64) -> GpuFrame {
        let file = tempfile::tempfile().unwrap();
        file.set_len(4096).unwrap();
        GpuFrame {
            dmabuf: elaris::ladybird::DmabufPlane {
                fd: file.into(),
                offset: 0,
                stride: 128,
                format: u32::from_le_bytes(*b"AR24"),
                modifier: 0,
                size: [32, 32],
            },
            bitmap_id: serial as i32,
            width: 32,
            height: 32,
            scale: 1.0,
            serial,
        }
    }

    #[test]
    fn unhosted_linux_gpu_frames_require_a_native_subsurface() {
        let gpu = GpuSurface::new();
        assert!(matches!(gpu.show_dmabuf(frame(1)), Ok(Shown::NeedsBitmap)));
        assert!(gpu.native().latest().is_none());
    }

    #[test]
    fn bitmap_presentation_does_not_retire_a_wayland_buffer_still_being_read() {
        let completion = Completion::default();
        completion.wayland_submitted(7);
        let mut state = completion.state();
        state.bitmap.submitted = 8;
        state.displayed = None;
        completion.advance(state);
        assert_eq!(completion.completed(), 6);
        completion.wayland_finished(7);
        assert_eq!(completion.completed(), 8);
    }
}

/// Where a GPU frame went.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) enum Shown {
    /// To the tab's subsurface, which needs no frame of the window's.
    #[cfg(target_os = "linux")]
    Subsurface,
    /// To the macOS native surface, which draws it in the window's next frame.
    #[cfg(target_os = "macos")]
    Rune,
    /// Nowhere yet: its subsurface buffer is still being made, and the subsurface keeps showing
    /// the previous frame.
    #[cfg(target_os = "linux")]
    Waiting,
    /// The native layer cannot show this buffer.
    #[cfg(target_os = "linux")]
    NeedsBitmap,
}

/// `CALayerHost` shows the layers another process commits into a CoreAnimation context. It is
/// not public API, so it is looked up and checked before use, as Ladybird's own macOS UI does.
#[cfg(target_os = "macos")]
mod remote_layer {
    use objc2_05::encode::{Encode, Encoding, RefEncode};
    use objc2_05::rc::Retained;
    use objc2_05::runtime::{AnyClass, AnyObject};
    use objc2_05::{msg_send, sel};
    use std::ptr::NonNull;

    fn class() -> Option<&'static AnyClass> {
        let class = AnyClass::get("CALayerHost")?;
        let layer = AnyClass::get("CALayer")?;
        let is_layer = std::iter::successors(Some(class), |class| class.superclass())
            .any(|ancestor| std::ptr::eq(ancestor, layer));
        (is_layer
            && class.instance_method(sel!(contextId)).is_some()
            && class.instance_method(sel!(setContextId:)).is_some())
        .then_some(class)
    }

    pub(super) fn supported() -> bool {
        class().is_some()
    }

    pub(super) struct Host(Retained<AnyObject>);

    impl Host {
        pub(super) fn as_ptr(&self) -> NonNull<std::ffi::c_void> {
            NonNull::from(&*self.0).cast()
        }
    }

    /// Core Graphics' opaque colour. Typed rather than passed as an object, so the message to the
    /// layer carries `^{CGColor=}`, which is what `setBackgroundColor:` takes and what debug
    /// builds of `msg_send!` check for.
    #[repr(C)]
    struct CGColor {
        _opaque: [u8; 0],
    }

    // SAFETY: `CGColor` is an opaque Core Graphics struct, as its encoding says.
    unsafe impl Encode for CGColor {
        const ENCODING: Encoding = Encoding::Struct("CGColor", &[]);
    }

    // SAFETY: A `CGColorRef` is a pointer to that struct.
    unsafe impl RefEncode for CGColor {
        const ENCODING_REF: Encoding = Encoding::Pointer(&<Self as Encode>::ENCODING);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorCreateGenericRGB(r: f64, g: f64, b: f64, a: f64) -> *mut CGColor;
        fn CGColorRelease(color: *mut CGColor);
    }

    /// Fills `layer` with `rgba` behind its content.
    pub(super) fn set_background(layer: *const std::ffi::c_void, [r, g, b, a]: [f32; 4]) {
        // SAFETY: `layer` points to a live CALayer, held by the caller; the colour is created and
        // released here, and the layer retains its own copy.
        unsafe {
            let layer: &AnyObject = &*layer.cast();
            let color = CGColorCreateGenericRGB(r.into(), g.into(), b.into(), a.into());
            let _: () = msg_send![layer, setBackgroundColor: color];
            CGColorRelease(color);
        }
    }

    /// A layer showing context `context_id`.
    pub(super) fn host(context_id: u32) -> Option<Host> {
        // SAFETY: `class` checked that CALayerHost is a CALayer with a `contextId` property; the
        // new object is owned here.
        unsafe {
            let layer: *mut AnyObject = msg_send![class()?, new];
            let layer = Retained::from_raw(layer)?;
            let _: () = msg_send![&*layer, setContextId: context_id];
            Some(Host(layer))
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        /// Debug builds check a message's argument types, which a colour passed as an object failed.
        #[test]
        fn a_background_colour_reaches_a_layer_with_the_type_it_takes() {
            #[link(name = "QuartzCore", kind = "framework")]
            unsafe extern "C" {}
            let class = AnyClass::get("CALayer").expect("QuartzCore provides CALayer");
            // SAFETY: A new CALayer, owned and released here.
            let layer = unsafe {
                let raw: *mut AnyObject = msg_send![class, new];
                Retained::from_raw(raw).expect("a new layer")
            };
            set_background(std::ptr::from_ref(&*layer).cast(), [0.1, 0.2, 0.3, 1.0]);
        }
    }
}
