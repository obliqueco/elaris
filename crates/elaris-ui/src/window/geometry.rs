//! `App::on_window_geometry`: the native window's applied content size, scale, output
//! presence, and maximized/full-screen state, reported when the window is created and again at
//! idle when any of them change.
//!
//! Resize and scale events don't cover every change: a Wayland window entering its first
//! output at scale 1 gets neither, yet it went from no output to one, and a maximize or
//! full-screen state flip can keep the same size. Sampling at idle catches both. An app that
//! doesn't set the hook samples nothing.

use winit::event_loop::ActiveEventLoop;

use super::chrome::sync_chrome_core;
use super::host::Host;
use super::host::app::WindowApp;
use super::surface::Win;
use crate::el::Tx;

/// What the native window reports about its content area and window state, as
/// `App::on_window_geometry` delivers it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct WindowGeometry {
    /// The content area's size in physical pixels, as the window system applied it (zero while
    /// it has none, such as when minimised on Windows).
    pub physical_size: (u32, u32),
    /// The native scale factor: physical pixels per logical point.
    pub scale_factor: f64,
    /// Whether the window is on an output (monitor). A Wayland window has none until the
    /// compositor maps it onto one.
    pub has_output: bool,
    /// The current screen's `CGDirectDisplayID`, even when its rate matches the previous screen.
    #[cfg(target_os = "macos")]
    pub display_id: Option<u32>,
    /// The display link's refresh rate in Hz, or the monitor's if the link is unavailable.
    #[cfg(target_os = "macos")]
    pub refresh_hz: Option<f64>,
    /// The current Wayland `wl_output` registry name. Absent on X11 or before output entry.
    #[cfg(target_os = "linux")]
    pub wayland_output: Option<u32>,
    /// The current X11 RandR CRTC. Absent on Wayland or without a known output.
    #[cfg(target_os = "linux")]
    pub x11_crtc: Option<u32>,
    /// The current monitor's nominal refresh rate, when known.
    #[cfg(target_os = "linux")]
    pub refresh_millihertz: Option<u32>,
    /// Whether the native window is maximized (zoomed on macOS). Always `false` for adopted
    /// macOS panels.
    pub maximized: bool,
    /// Whether the native window is full screen. Always `false` for adopted macOS panels.
    pub full_screen: bool,
}

impl WindowGeometry {
    /// Reads the native window now. On X11 the size is a blocking round trip to the server.
    pub(in crate::window) fn sample(w: &mut Win) -> Self {
        let size = w.window.inner_size();
        let monitor = w.window.current_monitor();
        let has_output = monitor.is_some();
        #[cfg(target_os = "macos")]
        let (display_id, refresh_hz) = crate::platform::display_link::monitor_timing(
            monitor.as_ref(), w.native.pacing.as_mut(),
        );
        #[cfg(target_os = "linux")]
        let refresh_millihertz = monitor.as_ref().and_then(|m| super::displays::refresh_millihertz(&w.window, m));
        #[cfg(target_os = "linux")]
        let output = monitor.and_then(|m| {
            use super::displays::Monitors;
            crate::DisplayId::from_monitor(m, w.window.wayland()).native_id()
        });
        WindowGeometry {
            physical_size: (size.width, size.height),
            scale_factor: w.window.scale_factor(),
            has_output,
            #[cfg(target_os = "macos")]
            display_id,
            #[cfg(target_os = "macos")]
            refresh_hz,
            #[cfg(target_os = "linux")]
            wayland_output: match output {
                Some(crate::NativeDisplayId::Wayland(id)) if id != 0 => Some(id),
                _ => None,
            },
            #[cfg(target_os = "linux")]
            x11_crtc: match output {
                Some(crate::NativeDisplayId::X11Crtc(id)) if id != 0 => Some(id),
                _ => None,
            },
            #[cfg(target_os = "linux")]
            refresh_millihertz,
            maximized: w.is_maximized(),
            full_screen: w.is_full_screen(),
        }
    }

    #[cfg(target_os = "linux")]
    fn output_timing(self) -> (Option<u32>, Option<u32>, Option<u32>) {
        (self.wayland_output, self.x11_crtc, self.refresh_millihertz)
    }
}

/// `App::on_window_geometry`'s hook.
pub(crate) type OnWindowGeometry<S> = fn(&mut S, WindowGeometry, &mut Tx) -> bool;

impl<S: 'static> crate::App<S> {
    /// Hear the native window's applied content size, scale, output presence, and
    /// maximized/full-screen state. Runs when each native window is created (again after a
    /// Wayland close or a GPU release), after host chrome/window state sync and before its
    /// first focus and frame, then at idle whenever any of them changed, including a window
    /// moving between macOS or Linux outputs at the same scale, a monitor's refresh rate changing,
    /// or a maximize/full-screen state change that keeps the same size. A sample equal to
    /// the last runs nothing and asks for no frame. Return whether state the view reads changed.
    ///
    /// The window's own resize and scale changes still reach the view first; this reports
    /// what the window system applied, not what was asked for (`WindowHandle::resize`), and
    /// says nothing about whether a frame reached the screen (`on_frame_presented`). Window
    /// requests the creation sample makes apply once creation finishes. A closing window
    /// sends no last sample.
    ///
    /// Setting it queries the size, scale and output on every idle turn of the loop,
    /// animating ones included; on X11 the size query waits on the server. Native windows
    /// only: headless tooling and the web don't call it.
    ///
    /// ```no_run
    /// use elaris_ui::{App, AppSpec, el};
    ///
    /// App::new(AppSpec::new("Canvas", (640.0, 480.0), || None, |_, _| el()))
    ///     .on_window_geometry(|last, geometry, _| {
    ///         *last = Some(geometry);
    ///         false
    ///     })
    ///     .run();
    /// ```
    pub fn on_window_geometry(mut self, f: fn(&mut S, WindowGeometry, &mut Tx) -> bool) -> Self {
        { self.on_window_geometry = Some(f); }
        self
    }
}

/// The last sample `App::on_window_geometry` heard, so an unchanged one runs nothing.
#[derive(Default)]
pub(in crate::window) struct GeometryWatch {
    last: Option<WindowGeometry>,
}

impl GeometryWatch {
    /// Winit updates the current mode on `wl_output.done` without emitting a window event.
    /// A live window with an initial sample needs an idle turn on that display read.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(in crate::window) fn needs_wayland_wake(&self) -> bool {
        cfg!(target_os = "linux") && self.last.is_some()
    }

    /// The sample to report: always at creation (`initial`), otherwise only when it differs
    /// from the last one reported.
    pub(in crate::window) fn observe(&mut self, sample: WindowGeometry, initial: bool) -> Option<WindowGeometry> {
        if !initial && self.last == Some(sample) { return None; }
        self.last = Some(sample);
        Some(sample)
    }
}

/// Queries `sample` only when the app opted into `App::on_window_geometry`, ensuring apps without
/// the hook perform zero native window queries (avoiding X11 server round trips).
#[inline]
pub(in crate::window) fn sample_if_watched(
    watches: bool,
    watch: &mut GeometryWatch,
    initial: bool,
    sample: impl FnOnce() -> WindowGeometry,
) -> Option<WindowGeometry> {
    if !watches { return None; }
    watch.observe(sample(), initial)
}

/// Selects the first entered output that is still present in `live`, mirroring vendored winit's
/// Wayland `Window::current_monitor` filtering of removed `wl_output` globals.
#[cfg(test)]
pub(crate) fn select_live_output<T: Copy + PartialEq>(entered: &[T], live: &[T]) -> Option<T> {
    entered.iter().copied().find(|output| live.contains(output))
}

/// Delivers the initial creation `WindowGeometry` sample to `app` when opted in, syncing the
/// runtime's confirmed maximized and full-screen flags before running the hook so
/// `Tx::window_maximized()` and `WindowGeometry` always agree on the very first sample.
pub(in crate::window) fn deliver_creation_geometry(
    app: &mut dyn WindowApp,
    watch: &mut GeometryWatch,
    sample: impl FnOnce() -> WindowGeometry,
) {
    let Some(sample) = sample_if_watched(app.watches_geometry(), watch, true, sample) else { return };
    {
        let rt = app.rt_mut();
        rt.set_maximized(sample.maximized);
        rt.set_full_screen(sample.full_screen);
    }
    app.run_on_geometry(sample);
}

/// Queues an idle `WindowGeometry` update when opted in and the sample changed, syncing the
/// runtime's confirmed maximized and full-screen flags first so state-only flips update
/// `Tx::window_maximized()` and `Cx::is_maximized()` / `Cx::is_full_screen()` in lockstep.
pub(in crate::window) fn queue_idle_geometry(
    app: &mut dyn WindowApp,
    watch: &mut GeometryWatch,
    sample: impl FnOnce() -> WindowGeometry,
) -> bool {
    let Some(sample) = sample_if_watched(app.watches_geometry(), watch, false, sample) else { return false };
    {
        let rt = app.rt_mut();
        rt.set_maximized(sample.maximized);
        rt.set_full_screen(sample.full_screen);
    }
    app.queue_on_geometry(sample);
    true
}

/// Per-window native lifecycle hooks (`on_created`, `on_window`, `on_window_released`, `on_ready`)
/// and the live-announcement flag that keeps `on_window` and `on_window_released` strictly 1:1.
pub(in crate::window) struct WindowHooks {
    pub(in crate::window) on_created: Option<Box<dyn FnOnce(crate::WindowHandle)>>,
    pub(in crate::window) on_window: Option<crate::app::OnWindow>,
    pub(in crate::window) on_window_released: Option<crate::app::OnWindow>,
    pub(in crate::window) on_ready: Option<crate::app::OnWindow>,
    announced: bool,
}

impl WindowHooks {
    pub(in crate::window) fn new(
        on_created: Option<Box<dyn FnOnce(crate::WindowHandle)>>,
        on_window: Option<crate::app::OnWindow>,
        on_window_released: Option<crate::app::OnWindow>,
        on_ready: Option<crate::app::OnWindow>,
    ) -> Self {
        Self { on_created, on_window, on_window_released, on_ready, announced: false }
    }

    /// Marks the native window announced and runs `on_created` (once) followed by `on_window`.
    pub(in crate::window) fn announce(&mut self, handle: &crate::WindowHandle) {
        if let Some(created) = self.on_created.take() {
            created(handle.clone());
        }
        self.announced = true;
        if let Some(on_window) = self.on_window.as_mut() {
            on_window(handle);
        }
    }

    /// Runs `on_window_released` once for the current live native window while its handle is still
    /// valid. Idempotent until the next [`Self::announce`].
    pub(in crate::window) fn release(&mut self, handle: &crate::WindowHandle, has_window: bool) {
        if !self.announced || !has_window {
            return;
        }
        self.announced = false;
        if let Some(on_released) = self.on_window_released.as_mut() {
            on_released(handle);
        }
    }

    /// Runs `on_ready` once per native creation, timed by `perf_warn`.
    pub(in crate::window) fn run_ready(&mut self, handle: &crate::WindowHandle) {
        if let Some(ready) = self.on_ready.as_mut() {
            crate::tooling::perf_warn::timed("on_ready", || ready(handle));
        }
    }
}

impl Host {
    /// Marks the native window created and runs the creation callbacks in order: `on_created`,
    /// `on_window`, host chrome/window state sync, and the initial `App::on_window_geometry`
    /// sample (before the first focus and frame). Every native window open path (GPU
    /// creation/recreation, Linux CPU-first, and Windows CPU-first) calls this helper so none
    /// can skip syncing maximized/full-screen state or taking the creation sample. Returns
    /// `false` if `check_gpu_loss` observed a lost GPU during `on_window`.
    pub(in crate::window) fn announce_created(&mut self, check_gpu_loss: bool) -> bool {
        crate::marks::mark("window.created");
        if self.app.rt().panic_recovery_enabled() {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.hooks.announce(&self.native_handle))) {
                let mut caught = Some(payload);
                self.app.with_driver(&mut |core, driver| {
                    if let Some(payload) = caught.take() {
                        core.handle_caught_panic(driver, crate::PanicPhase::Update, payload);
                    }
                });
            }
        } else {
            self.hooks.announce(&self.native_handle);
        }
        if check_gpu_loss && self.poll_gpu_loss() { return false; }
        // Sync confirmed chrome and window state (including `rt.host.maximized`,
        // `rt.host.full_screen`, and macOS `FullScreenWatch`) after `on_window` and before
        // `creation_geometry` so `WindowGeometry` and `Tx::window_maximized()` observe the
        // launch state on both primary and secondary windows.
        if let Some(w) = &self.win {
            sync_chrome_core(self.app.rt_mut(), w, self.chrome, self.titlebar);
        }
        // After `on_window`, which may resize it, and before its first focus and frame.
        self.creation_geometry();
        #[cfg(all(unix, not(target_os = "macos")))]
        self.hold_wayland_clipboard();
        self.placement_watch.mark_dirty();
        true
    }

    /// Runs [`App::on_window_released`](crate::App::on_window_released) once for the current live
    /// native window while its handle (`WindowHandle::with_raw_handle`) is still valid, immediately
    /// before the native window is destroyed or dropped. Idempotent until the next
    /// `announce_created`.
    pub(in crate::window) fn notify_window_released(&mut self) {
        if self.app.rt().panic_recovery_enabled() {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.hooks.release(&self.native_handle, self.win.is_some());
            })) {
                let mut caught = Some(payload);
                self.app.with_driver(&mut |core, driver| {
                    if let Some(payload) = caught.take() {
                        core.handle_caught_panic(driver, crate::PanicPhase::Update, payload);
                    }
                });
            }
        } else {
            self.hooks.release(&self.native_handle, self.win.is_some());
        }
    }

    /// Whether `on_created`, `on_window`, or `on_window_geometry` already asked to close, quit,
    /// or minimize the window during creation, so synchronous first-frame paths draw nothing.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(in crate::window) fn closing_at_creation(&self) -> bool {
        let rt = self.app.rt();
        rt.shell_request.is_some() || rt.has_user_close_request() || rt.host.minimize.field()
    }

    /// At native creation: runs the hook now, before the window's first focus and frame.
    pub(in crate::window) fn creation_geometry(&mut self) {
        let Some(w) = &mut self.win else { return };
        deliver_creation_geometry(
            self.app.as_mut(),
            &mut self.geometry_watch,
            || WindowGeometry::sample(w),
        );
    }

    /// At idle: runs the hook as an update when the sample changed, so its frame and window
    /// requests go as an update's do. True when that finished the window (a close it asked for).
    pub(in crate::window) fn idle_geometry(&mut self, event_loop: &ActiveEventLoop) -> bool {
        if !self.started || self.life.finished() { return false; }
        let Some(w) = &mut self.win else { return false };
        #[cfg(target_os = "linux")]
        let previous = self.geometry_watch.last.map(WindowGeometry::output_timing);
        if !queue_idle_geometry(
            self.app.as_mut(),
            &mut self.geometry_watch,
            || WindowGeometry::sample(w),
        ) {
            return false;
        }
        #[cfg(target_os = "linux")]
        if previous != self.geometry_watch.last.map(WindowGeometry::output_timing) {
            let _ = w.native.poll_pace.step(super::poll_pace::PollPaceEvent::DisplayChanged);
        }
        self.drain(event_loop, false);
        self.publish();
        self.life.finished()
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod tests;
