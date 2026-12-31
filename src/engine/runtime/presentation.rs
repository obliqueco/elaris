// SPDX-License-Identifier: GPL-3.0-only

use std::ffi::OsStr;
use std::time::{Duration, Instant};

use elaris::ladybird::Frame;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use elaris::ladybird::{GpuFrame, GpuPoll};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use super::preview::request_thumbnail;
use super::preview::wants_thumbnail;
use super::thumbnails::Sample;
use super::{BitmapSpare, Verdict, View};
use elaris_core::perf::{self, Count, Stage};

impl View {
    #[cfg(target_os = "linux")]
    pub(super) fn fail_presentation(&mut self, serial: u64, reason: &str) {
        elaris_core::log::warn!("engine", "GPU page presentation stopped: {reason}");
        self.frame_route = None;
        self.gpu_waiting = false;
        self.gate.reject_frame(serial);
        self.showing_fallback = false;
        if let Some(gpu) = &self.surface.gpu {
            gpu.fail_presentation(serial);
        }
        let _ = self.view.set_visible(false);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn retry_presentation(&mut self) -> Result<(), String> {
        if let Some(gpu) = &self.surface.gpu
            && gpu.presentation_failed()
        {
            self.view.set_gpu_frames(true)?;
            self.view.set_visible(self.visible)?;
            gpu.retry_presentation(self.hosted);
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn note_frame_route(&mut self, route: &'static str, width: u32, height: u32) {
        if self.frame_route != Some(route) {
            self.frame_route = Some(route);
            elaris_core::log::debug!("engine", "page frames: {route}, {width}x{height}");
        }
    }

    /// Whether the view shows its frames from GPU memory.
    fn shows_gpu_frames(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        return self.uses_snapshots();
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        false
    }

    /// Whether a hidden view keeps a GPU frame and skips the ones after it.
    pub(super) fn skips_hidden_frames(&self) -> bool {
        !self.visible && !self.showing_fallback && self.shows_gpu_frames() && self.gate.has_frame()
    }
}

/// Whether a new frame of a view can wait until the view is visible. A hidden GPU view still
/// shows its first frame, and replays one for a renderer handoff.
fn waits_until_visible(visible: bool, evicted: bool, gpu: bool, has_frame: bool) -> bool {
    !visible && (evicted || gpu && has_frame)
}

/// Shows the newest frame of a view that became visible. Even an idle page has a displayed
/// Ladybird frame, so this does not wait for a new paint.
pub(super) fn restore_frame(view: &mut View, spare: &mut BitmapSpare) -> Result<(), String> {
    // A CPU view that was not evicted kept up while hidden; a GPU view skipped frames.
    if !view.showing_fallback && !view.shows_gpu_frames() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if view.showing_fallback && view.shows_gpu_frames() {
        view.gpu_waiting = false;
        view.gate.replay_current_frame();
        // Nothing is on show, so not even a page laying out for fullscreen waits.
        let laying_out = view.laying_out.take();
        let shown = show_frame(view, false, spare);
        view.laying_out = laying_out;
        return shown.map(drop);
    }
    show_frame(view, false, spare).map(drop)
}

/// Shows the view's newest frame in its surface if the gate lets it through.
pub(super) fn show_frame(
    view: &mut View,
    sample: bool,
    spare: &mut BitmapSpare,
) -> Result<Option<Sample>, String> {
    #[cfg(target_os = "linux")]
    if view.surface.graphics_error() {
        return Ok(None);
    }
    if waits_until_visible(
        view.visible,
        view.showing_fallback,
        view.shows_gpu_frames(),
        view.gate.has_frame(),
    ) {
        #[cfg(target_os = "linux")]
        if view.showing_fallback
            && let Some(gpu) = &view.surface.gpu
            && let Some(frame) = view.view.frame()?
        {
            gpu.release_outdated(frame.serial);
        }
        return Ok(None);
    }
    if view.laying_out.is_some() {
        return Ok(None);
    }
    #[cfg(target_os = "linux")]
    if view.gpu_waiting && view.surface.gpu.is_some() {
        return Ok(None);
    }
    let frame = view.view.frame()?;
    if let Some(frame) = &frame
        && !view.gate.accepts_size([frame.width, frame.height])
    {
        return Ok(None);
    }
    let sample = sample && view.visible && view.sample_layout_ready(frame.as_ref());
    if sample {
        view.thumbnail_capture.begin_paint();
    }
    #[cfg(target_os = "macos")]
    if view.surface.gpu.is_some() {
        request_thumbnail(view, sample)?;
        if view.hosted {
            show_hosted_frame(view, frame.as_ref());
            return Ok(None);
        }
        if view.gpu_waiting {
            return Ok(None);
        }
    }
    let Some(frame) = frame else {
        return Ok(None);
    };
    let skipped = match view.gate.check(frame.serial, frame.scale) {
        Verdict::Show { skipped } => skipped,
        Verdict::Duplicate => {
            perf::count(Count::Duplicate, 1);
            return Ok(None);
        }
        Verdict::Stale => {
            perf::count(Count::Stale, 1);
            return Ok(None);
        }
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if view.surface.gpu.is_some() {
        #[cfg(target_os = "macos")]
        if view.showing_fallback {
            view.view.set_gpu_frames(true)?;
        }
        let polled = perf::time(Stage::Copy, || view.view.gpu_frame());
        #[cfg(target_os = "linux")]
        if let Err(error) = &polled {
            view.fail_presentation(frame.serial, error);
            return Ok(None);
        }
        match polled? {
            GpuPoll::Frame(gpu) => {
                #[cfg(target_os = "linux")]
                request_thumbnail(view, sample)?;
                let shown = show_gpu_frame(view, skipped, gpu);
                #[cfg(target_os = "linux")]
                if let Err(error) = &shown {
                    view.fail_presentation(frame.serial, error);
                    return Ok(None);
                }
                shown?;
                return Ok(None);
            }
            #[cfg(target_os = "linux")]
            GpuPoll::Bitmap => {
                if super::super::gpu::bitmaps_allowed() {
                    let sample = show_bitmap(view, sample, &frame, skipped, spare)?;
                    if let Some(gpu) = &view.surface.gpu {
                        gpu.set_bitmap(true);
                        gpu.complete_bitmap(frame.serial);
                    }
                    return Ok(sample);
                }
                view.fail_presentation(
                    frame.serial,
                    "Ladybird could not allocate a shared GPU frame",
                );
                return Ok(None);
            }
            GpuPoll::NoFrame => return Ok(None),
            GpuPoll::Busy => {
                // Rune's GPU still holds every surface; the engine tries again as it finishes one.
                view.gpu_waiting = true;
                return Ok(None);
            }
        }
    }
    show_bitmap(view, sample, &frame, skipped, spare)
}

fn show_bitmap(
    view: &mut View,
    sample: bool,
    frame: &Frame,
    skipped: u64,
    spare: &mut BitmapSpare,
) -> Result<Option<Sample>, String> {
    let rgba = perf::time(Stage::Copy, || {
        view.view.copy_frame_into(frame, spare.take(frame))
    })?;
    #[cfg(target_os = "linux")]
    view.note_frame_route("CPU bitmap", frame.width, frame.height);
    let thumbnail = if sample && wants_thumbnail(view) {
        view.sample_bitmap(frame.width, frame.height, &rgba)
    } else {
        None
    };
    view.surface.count_frame();
    view.timing.shown(frame.width, frame.height, skipped);
    view.gate.shown(frame.serial);
    view.showing_fallback = false;
    perf::time(Stage::Set, || {
        let size = rgba.len();
        let previous = view.surface.pixels.replace(frame.width, frame.height, rgba);
        if view.visible {
            spare.recycle(previous, size);
        }
    });
    Ok(thumbnail)
}

/// Shows the view's newest frame from GPU memory: a copy Rune draws on macOS, and on Linux the
/// dmabuf itself, in the tab's own Wayland subsurface or drawn by Rune.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn show_gpu_frame(view: &mut View, skipped: u64, frame: GpuFrame) -> Result<(), String> {
    let Some(gpu) = view.surface.gpu.as_ref() else {
        return Err("a GPU frame arrived for a surface without a GPU".to_owned());
    };
    let (width, height, serial) = (frame.width, frame.height, frame.serial);
    use super::super::gpu::Shown;
    let shown = perf::time(Stage::Set, || gpu.show(frame))?;
    let redraws_window = match shown {
        Shown::Rune => true,
        // The page's subsurface commits itself, so only the first frame needs the window.
        #[cfg(target_os = "linux")]
        Shown::Subsurface => view.surface.frames() == 0,
        #[cfg(target_os = "linux")]
        Shown::Waiting => {
            view.gpu_waiting = true;
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        Shown::NeedsBitmap => {
            return Err("Neither Wayland nor Vulkan can import this page frame".into());
        }
    };
    #[cfg(target_os = "linux")]
    {
        let route = if matches!(shown, Shown::Subsurface) {
            "Wayland DMA-BUF"
        } else {
            "Vulkan texture import"
        };
        gpu.set_bitmap(false);
        view.note_frame_route(route, width, height);
    }
    if redraws_window {
        view.surface.count_frame();
    }
    view.timing.shown(width, height, skipped);
    view.gate.shown(serial);
    view.showing_fallback = false;
    Ok(())
}

/// The Compositor showed a frame in the view's own layer, which the window server shows: the
/// window has nothing to draw. Its thumbnail follows the shared capture schedule and comes as
/// a snapshot (`Event::Snapshot`), since the frame is in no memory the engine can read.
#[cfg(target_os = "macos")]
fn show_hosted_frame(view: &mut View, frame: Option<&Frame>) {
    if let Some(frame) = frame {
        // The first frame is what the window waits for before it cuts the layer's hole.
        if view.surface.frames() == 0 {
            view.surface.count_frame();
        }
        view.timing.shown(frame.width, frame.height, 0);
    }
}

/// Development timing (`ELARIS_PERF`): the last frame shown, the oldest input not yet on screen,
/// and the newest size not yet on screen. Each view owns its timing so another view cannot
/// consume its pending samples.
#[derive(Default)]
pub(super) struct Timing {
    last_frame: Option<Instant>,
    pending_input: Option<Instant>,
    pending_resize: Option<((u32, u32), Instant)>,
}

impl Timing {
    pub(super) fn input(&mut self) {
        if perf::enabled() {
            self.pending_input.get_or_insert_with(Instant::now);
        }
    }

    pub(super) fn resized(&mut self, size: (u32, u32)) {
        if perf::enabled() {
            self.pending_resize = Some((size, Instant::now()));
        }
    }

    fn shown(&mut self, width: u32, height: u32, skipped: u64) {
        if !perf::enabled() {
            return;
        }
        perf::count(Count::Shown, 1);
        perf::count(Count::Skipped, skipped);
        self.record_frame((width, height), Instant::now(), perf::record);
    }

    fn record_frame(
        &mut self,
        size: (u32, u32),
        now: Instant,
        mut record: impl FnMut(Stage, Duration),
    ) {
        if let Some(last) = self.last_frame.replace(now) {
            record(Stage::FrameInterval, now - last);
        }
        if let Some(input) = self.pending_input.take() {
            record(Stage::InputToFrame, now - input);
        }
        if let Some((pending, since)) = self.pending_resize
            && pending == size
        {
            record(Stage::ResizeToFrame, now - since);
            self.pending_resize = None;
        }
    }
}

/// Hidden-frame eviction is on unless a development build sets `ELARIS_EVICT_HIDDEN_FRAMES=0`.
pub(super) fn eviction_enabled(setting: Option<&OsStr>) -> bool {
    setting.is_none_or(|value| value != "0")
}

#[cfg(test)]
mod tests {
    use super::eviction_enabled;
    use std::ffi::OsStr;

    #[test]
    fn hidden_gpu_views_skip_all_but_their_first_frame_and_handoffs() {
        use super::waits_until_visible;
        assert!(waits_until_visible(false, false, true, true));
        assert!(waits_until_visible(false, true, true, false));
        assert!(!waits_until_visible(false, false, true, false));
        for (evicted, gpu, has_frame) in [(false, true, true), (true, true, false)] {
            assert!(!waits_until_visible(true, evicted, gpu, has_frame));
        }
        // Hidden CPU views refresh until they are evicted.
        assert!(!waits_until_visible(false, false, false, true));
        assert!(waits_until_visible(false, true, false, false));
    }

    #[test]
    fn a_frame_only_answers_its_own_views_pending_samples() {
        use super::{Duration, Instant, Stage, Timing};

        let start = Instant::now();
        let size = (800, 600);
        let mut first = Timing {
            last_frame: Some(start),
            pending_input: Some(start),
            pending_resize: Some((size, start)),
        };
        let mut second = Timing::default();
        second.record_frame(size, start + Duration::from_millis(5), |stage, _| {
            panic!("another view recorded {stage:?}")
        });
        let mut samples = Vec::new();
        let elapsed = Duration::from_millis(16);
        first.record_frame(size, start + elapsed, |stage, time| {
            samples.push((stage, time))
        });
        assert_eq!(
            samples,
            [
                (Stage::FrameInterval, elapsed),
                (Stage::InputToFrame, elapsed),
                (Stage::ResizeToFrame, elapsed),
            ],
        );
    }

    #[test]
    fn hidden_frame_eviction_is_on_unless_set_to_zero() {
        assert!(eviction_enabled(None));
        assert!(!eviction_enabled(Some(OsStr::new("0"))));
        assert!(eviction_enabled(Some(OsStr::new(""))));
        assert!(eviction_enabled(Some(OsStr::new("1"))));
        assert!(eviction_enabled(Some(OsStr::new("true"))));
    }
}
