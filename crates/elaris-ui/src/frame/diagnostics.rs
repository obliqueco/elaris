//! Bounded, opt-in runtime frame diagnostics for native windows.
//!
//! The recorder keeps value-only snapshots: 600 records per window, at most 16 windows. Each
//! history reserves `600 * size_of::<Option<FrameRecord>>()` bytes once; frame insertion does not
//! allocate. The exact reserved ring-buffer byte count is available through
//! [`frame_record_size_bytes`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use super::live_log::{self, Frame};
pub use super::invalidation::RedrawReason;

/// Number of most recent drawn frames retained for each window.
pub const FRAME_CAPACITY: usize = 600;
/// Maximum windows whose histories are retained by one app recorder.
pub const WINDOW_CAPACITY: usize = 16;
const PERCENTILES: [f64; 2] = [0.95, 0.99];

/// Per-frame redraw requests retained as fixed-size counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InvalidationSummary {
    /// Number of redraw requests accumulated since the previous recorded frame.
    pub total_requests: u32,
    /// Requests made while the redraw state was already painting and deferred to its end.
    pub coalesced_requests: u32,
    /// Requests classified as layout invalidations.
    pub layout_requests: u32,
    /// Requests classified as paint invalidations.
    pub paint_requests: u32,
    /// Requests caused by external native/webview surfaces.
    pub external_surface_requests: u32,
    /// Number of requests per [`RedrawReason`], in the order returned by `RedrawReason::name`'s
    /// corresponding variants. Counts saturate at `u16::MAX` per frame.
    pub requests_by_reason: [u16; 14],
}

impl InvalidationSummary {
    pub(crate) fn record(&mut self, reason: RedrawReason, coalesced: bool) {
        self.total_requests = self.total_requests.saturating_add(1);
        let count = &mut self.requests_by_reason[reason.index()];
        *count = count.saturating_add(1);
        self.coalesced_requests = self.coalesced_requests.saturating_add(u32::from(coalesced));
        match reason {
            RedrawReason::InitialWindow | RedrawReason::WindowResize | RedrawReason::LayoutInvalidation => {
                self.layout_requests = self.layout_requests.saturating_add(1);
                self.paint_requests = self.paint_requests.saturating_add(1);
            }
            RedrawReason::PointerInput | RedrawReason::KeyboardInput | RedrawReason::ReactiveState
            | RedrawReason::Animation | RedrawReason::PaintInvalidation | RedrawReason::ThemeChange
            | RedrawReason::OverlayUpdate | RedrawReason::ExplicitRequest | RedrawReason::PlatformRequest => {
                self.paint_requests = self.paint_requests.saturating_add(1);
            }
            RedrawReason::ExternalSurfaceUpdate => self.external_surface_requests = self.external_surface_requests.saturating_add(1),
            RedrawReason::Unclassified => {}
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.total_requests = self.total_requests.saturating_add(other.total_requests);
        self.coalesced_requests = self.coalesced_requests.saturating_add(other.coalesced_requests);
        self.layout_requests = self.layout_requests.saturating_add(other.layout_requests);
        self.paint_requests = self.paint_requests.saturating_add(other.paint_requests);
        self.external_surface_requests = self.external_surface_requests.saturating_add(other.external_surface_requests);
        for (left, right) in self.requests_by_reason.iter_mut().zip(other.requests_by_reason) {
            *left = left.saturating_add(right);
        }
    }

    /// Whether at least one request had this cause.
    pub fn contains(&self, reason: RedrawReason) -> bool { self.requests_by_reason[reason.index()] > 0 }

    /// Number of requests attributed to this cause in the frame.
    pub fn requests_for(&self, reason: RedrawReason) -> u16 { self.requests_by_reason[reason.index()] }

    /// Number of distinct causes represented by this frame.
    pub fn distinct_causes(&self) -> u32 { self.requests_by_reason.iter().filter(|count| **count > 0).count() as u32 }
}

/// Redraw causes moved from a window's pending requests into one frame attempt.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InvalidationBatch {
    pub(crate) summary: InvalidationSummary,
    pub(crate) requested_at: Option<crate::time::Instant>,
}

impl InvalidationBatch {
    pub(crate) fn merge(&mut self, other: Self) {
        self.summary.merge(other.summary);
        self.requested_at = match (self.requested_at, other.requested_at) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (left, right) => left.or(right),
        };
    }
}

/// Animation work associated with one recorded frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AnimationMeasurements {
    /// Active animation tracks after the runtime update. Tracks, not visual interactions.
    pub active_tracks: u32,
    /// New tracks started during this frame.
    pub tracks_started: u32,
    /// Existing tracks retargeted during this frame.
    pub tracks_retargeted: u32,
    /// Tracks that settled during this frame.
    pub tracks_completed: u32,
    /// Active tracks ended by a direct set or node removal during this frame.
    pub tracks_cancelled: u32,
    /// Fixed-size source counters, indexed by [`elaris_ui_motion::MotionSource::id`].
    pub sources: [AnimationSourceMeasurements; elaris_ui_motion::MotionSource::COUNT],
    /// Time spent sampling animation tracks, excluding layout and paint.
    pub update: Option<StageTiming>,
}

/// Lifecycle and visibility counts for one static animation source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AnimationSourceMeasurements {
    /// Tracks first scheduled during this frame.
    pub tracks_started: u16,
    /// Existing tracks retargeted during this frame.
    pub tracks_retargeted: u16,
    /// Tracks that settled during this frame.
    pub tracks_completed: u16,
    /// Tracks cancelled or removed during this frame.
    pub tracks_cancelled: u16,
    /// Active tracks after the animation update.
    pub active_tracks: u16,
    /// Active tracks whose owning node was not painted in this frame.
    pub hidden_active_tracks: u16,
}

/// How actual display feedback compares with the requested presentation target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PresentationClassification {
    /// Presented at or before the requested target.
    OnTime,
    /// Presented after the target but less than one refresh interval later.
    LateWithinRefresh,
    /// Presented at least one full refresh interval after the target.
    LateOneOrMoreRefreshes,
}

/// Stable numeric identity for a window within one recorder's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(u64);

impl WindowId {
    /// This identifier's numeric value. It contains no window title or browser data.
    pub fn value(self) -> u64 { self.0 }
}

/// Sequence number for one drawn frame within a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameId(u64);

impl FrameId {
    /// This frame's sequence number within its window.
    pub fn value(self) -> u64 { self.0 }

    pub(crate) fn from_value(value: u64) -> Self { Self(value) }
}

/// Internal association key for delayed GPU results. Window IDs never repeat during a recorder's
/// lifetime, and the generation changes whenever recording is reset or restarted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GpuFrameKey {
    window_id: WindowId,
    frame_id: FrameId,
    generation: u64,
}

/// Nanoseconds on the process's monotonic clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameTimestamp(u64);

impl FrameTimestamp {
    /// Nanoseconds since the monotonic clock's platform-defined origin.
    pub fn as_nanos(self) -> u64 { self.0 }

    fn from_instant(at: crate::time::Instant) -> Self {
        let now = crate::time::now();
        let wall = crate::frame::host_clock::now_ns();
        let delta = if at >= now { at.duration_since(now) } else { now.duration_since(at) };
        let delta_ns = delta.as_nanos().min(u128::from(u64::MAX)) as u64;
        Self(if at >= now { wall.saturating_add(delta_ns) } else { wall.saturating_sub(delta_ns) })
    }
}

/// Wall and UI-thread CPU time for one measured pipeline stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StageTiming {
    /// Monotonic wall time inside the stage.
    pub wall: Duration,
    /// Time spent executing on the UI thread, when the platform CPU clock is available.
    pub cpu: Option<Duration>,
}

/// Timings for the existing Elaris UI runtime phases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PipelineTimings {
    /// App view function.
    pub view: Option<StageTiming>,
    /// Tree commit, including nested view and layout work.
    pub commit: Option<StageTiming>,
    /// Layout, including nested text measurement.
    pub layout: Option<StageTiming>,
    /// Text shaping.
    pub text: Option<StageTiming>,
    /// Paint and scene/instance construction.
    pub paint: Option<StageTiming>,
    /// Apply committed layout, scroll, focus and motion state.
    pub apply: Option<StageTiming>,
    /// Alias of `AnimationMeasurements::update`, excluded from other pipeline totals.
    pub animation_update: Option<StageTiming>,
}

/// CPU and wall intervals around the framework's frame work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CpuFrameTimings {
    /// Entry to completed CPU presentation path. This is wall time, not GPU execution time.
    pub total_wall: Option<Duration>,
    /// UI-thread CPU time over the same interval, when supported.
    pub total_cpu: Option<Duration>,
    /// Timer prebuild before drawable acquisition.
    pub prebuild: Option<Duration>,
    /// Drawable acquisition wall interval.
    pub acquire: Option<Duration>,
    /// Runtime update and build interval.
    pub update: Option<Duration>,
    /// Upload and rendering resource preparation.
    pub render_prepare: Option<Duration>,
    /// CPU encoding interval.
    pub encode: Option<Duration>,
    /// CPU submission interval up to the queue submission boundary; not GPU execution time.
    pub gpu_submit: Option<Duration>,
    /// CPU presentation and post-present path interval.
    pub present_path: Option<Duration>,
    /// Interval between drawn frame starts. Intentional idle time is not a missed frame.
    pub frame_interval: Option<Duration>,
    /// Time from the earliest recorded redraw request to CPU processing start.
    pub request_to_processing: Option<Duration>,
}

/// Counters the UI runtime already exposes at the end of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderingCounters {
    /// Nodes in the runtime tree.
    pub nodes: u32,
    /// Text runs shaped in the runtime.
    pub shaped: u32,
    /// Render instances in the prepared scene.
    pub instances: u32,
    /// Whether the runtime reported an active animation.
    pub animating: bool,
}

/// Frame target and presentation timestamps, where platform feedback exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PresentationInfo {
    /// Requested display-link target, when one paced this frame.
    pub target: Option<FrameTimestamp>,
    /// Completion of the CPU present path, not the display scanout timestamp.
    pub cpu_completed: Option<FrameTimestamp>,
    /// Actual display presentation feedback, when the platform reports it.
    pub presented: Option<FrameTimestamp>,
    /// Signed actual presentation offset from the target, in nanoseconds.
    pub offset_from_target_ns: Option<i64>,
    /// Interval from the previous available presentation on this window.
    pub observed_interval: Option<Duration>,
    /// Classification is absent when target, refresh interval, or feedback is unavailable.
    pub classification: Option<PresentationClassification>,
    /// `Some(true)` only when actual presentation feedback is at least one refresh interval late.
    pub missed_deadline: Option<bool>,
}

/// One immutable-value record for a successfully drawn frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameRecord {
    /// Window this record belongs to.
    pub window_id: WindowId,
    /// Per-window frame sequence.
    pub frame_id: FrameId,
    /// Internal capture epoch used to keep rates from bridging pause and resume gaps.
    recording_generation: u64,
    /// Monotonic time at frame entry.
    pub started: FrameTimestamp,
    /// Monotonic time at the end of the CPU presentation path.
    pub completed: FrameTimestamp,
    /// CPU and wall intervals.
    pub timings: CpuFrameTimings,
    /// Asynchronous main render pass duration, unavailable when the backend cannot measure it.
    pub gpu_render_pass: Option<Duration>,
    /// Asynchronous GPU command-buffer span, unavailable when encoder timestamps are unsupported.
    pub gpu_execution: Option<Duration>,
    /// Per-window isolated layer-target pool state, captured while recording.
    pub layer_targets: Option<LayerTargetStatistics>,
    /// Existing runtime pipeline phases.
    pub stages: PipelineTimings,
    /// Available rendering counters.
    pub counters: RenderingCounters,
    /// Redraw requests associated with this frame.
    pub invalidations: InvalidationSummary,
    /// Animation activity and independent track-sampling cost.
    pub animations: AnimationMeasurements,
    /// Refresh interval for the window's display, when the platform reports its rate.
    pub refresh_interval: Option<Duration>,
    /// Requested and actual presentation data.
    pub presentation: PresentationInfo,
    /// Whether total CPU time alone exceeded one refresh interval. This does not imply a missed
    /// display deadline; only actual presentation feedback can set that field.
    pub cpu_over_budget: Option<bool>,
}

/// Metrics for which the recorder can calculate rolling statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Metric {
    TotalWall,
    TotalCpu,
    FrameInterval,
    RequestToProcessing,
    PresentationInterval,
    AnimationUpdate,
    AnimationUpdateCpu,
    TotalCpuAnimating,
    TotalCpuIdle,
    FrameIntervalAnimating,
    FrameIntervalIdle,
    Update,
    Acquire,
    View,
    ViewCpu,
    Commit,
    CommitCpu,
    Layout,
    LayoutCpu,
    Text,
    TextCpu,
    Paint,
    PaintCpu,
    Apply,
    ApplyCpu,
    RenderPrepare,
    Encode,
    GpuSubmit,
    PresentPath,
    GpuRenderPass,
    GpuExecution,
}

impl Metric {
    fn name(self) -> &'static str {
        match self {
            Self::TotalWall => "total_ms",
            Self::TotalCpu => "cpu_ms",
            Self::FrameInterval => "frame_interval_ms",
            Self::RequestToProcessing => "request_to_processing_ms",
            Self::PresentationInterval => "presentation_interval_ms",
            Self::AnimationUpdate => "animation_update_ms",
            Self::AnimationUpdateCpu => "animation_update_cpu_ms",
            Self::TotalCpuAnimating => "cpu_animating_ms",
            Self::TotalCpuIdle => "cpu_idle_ms",
            Self::FrameIntervalAnimating => "frame_interval_animating_ms",
            Self::FrameIntervalIdle => "frame_interval_idle_ms",
            Self::Update => "update_ms",
            Self::Acquire => "acquire_ms",
            Self::View => "view_ms",
            Self::ViewCpu => "view_cpu_ms",
            Self::Commit => "commit_ms",
            Self::CommitCpu => "commit_cpu_ms",
            Self::Layout => "layout_ms",
            Self::LayoutCpu => "layout_cpu_ms",
            Self::Text => "text_ms",
            Self::TextCpu => "text_cpu_ms",
            Self::Paint => "paint_ms",
            Self::PaintCpu => "paint_cpu_ms",
            Self::Apply => "apply_ms",
            Self::ApplyCpu => "apply_cpu_ms",
            Self::RenderPrepare => "render_prepare_ms",
            Self::Encode => "encode_ms",
            Self::GpuSubmit => "submit_ms",
            Self::PresentPath => "present_ms",
            Self::GpuRenderPass => "gpu_render_pass_ms",
            Self::GpuExecution => "gpu_execution_ms",
        }
    }

    fn value(self, frame: &FrameRecord) -> Option<f64> {
        let duration = match self {
            Self::TotalWall => frame.timings.total_wall,
            Self::TotalCpu => frame.timings.total_cpu,
            Self::FrameInterval => frame.timings.frame_interval,
            Self::RequestToProcessing => frame.timings.request_to_processing,
            Self::PresentationInterval => frame.presentation.observed_interval,
            Self::AnimationUpdate => frame.animations.update.map(|stage| stage.wall),
            Self::AnimationUpdateCpu => frame.animations.update.and_then(|stage| stage.cpu),
            Self::TotalCpuAnimating => if frame.animations.active_tracks > 0 { frame.timings.total_cpu } else { None },
            Self::TotalCpuIdle => if frame.animations.active_tracks == 0 { frame.timings.total_cpu } else { None },
            Self::FrameIntervalAnimating => if frame.animations.active_tracks > 0 { frame.timings.frame_interval } else { None },
            Self::FrameIntervalIdle => if frame.animations.active_tracks == 0 { frame.timings.frame_interval } else { None },
            Self::Update => frame.timings.update,
            Self::Acquire => frame.timings.acquire,
            Self::View => frame.stages.view.map(|stage| stage.wall),
            Self::ViewCpu => frame.stages.view.and_then(|stage| stage.cpu),
            Self::Commit => frame.stages.commit.map(|stage| stage.wall),
            Self::CommitCpu => frame.stages.commit.and_then(|stage| stage.cpu),
            Self::Layout => frame.stages.layout.map(|stage| stage.wall),
            Self::LayoutCpu => frame.stages.layout.and_then(|stage| stage.cpu),
            Self::Text => frame.stages.text.map(|stage| stage.wall),
            Self::TextCpu => frame.stages.text.and_then(|stage| stage.cpu),
            Self::Paint => frame.stages.paint.map(|stage| stage.wall),
            Self::PaintCpu => frame.stages.paint.and_then(|stage| stage.cpu),
            Self::Apply => frame.stages.apply.map(|stage| stage.wall),
            Self::ApplyCpu => frame.stages.apply.and_then(|stage| stage.cpu),
            Self::RenderPrepare => frame.timings.render_prepare,
            Self::Encode => frame.timings.encode,
            Self::GpuSubmit => frame.timings.gpu_submit,
            Self::PresentPath => frame.timings.present_path,
            Self::GpuRenderPass => frame.gpu_render_pass,
            Self::GpuExecution => frame.gpu_execution,
        }?;
        Some(duration.as_secs_f64() * 1000.0)
    }
}

/// Distribution over recent available samples. Values are milliseconds; p95/p99 use nearest rank.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MetricStatistics {
    pub metric: Metric,
    pub sample_count: usize,
    pub mean_ms: Option<f64>,
    pub median_ms: Option<f64>,
    pub minimum_ms: Option<f64>,
    pub maximum_ms: Option<f64>,
    /// Nearest-rank percentile: sorted sample at `ceil(q * n) - 1`.
    pub p95_ms: Option<f64>,
    /// Nearest-rank percentile: sorted sample at `ceil(q * n) - 1`.
    pub p99_ms: Option<f64>,
}

/// Recent frames and statistics for one window.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct WindowSnapshot {
    pub window_id: WindowId,
    pub frames: Vec<FrameRecord>,
    pub statistics: Vec<MetricStatistics>,
    /// Bounded aggregates over the retained invalidation and animation frames.
    pub invalidation_statistics: InvalidationStatistics,
    /// Reserved bytes for this window's fixed-capacity frame slots.
    pub retained_frame_bytes: usize,
}

/// Current resources tracked by the shared wgpu device. Byte totals are backend allocation
/// counters and do not describe physical GPU residency or externally owned Ladybird surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GpuResourceCounts {
    pub textures: u64,
    pub buffers: u64,
    pub render_pipelines: u64,
    pub compute_pipelines: u64,
    pub memory_allocations: u64,
    pub estimated_tracked_bytes: u64,
}

/// Shared-device resource observations for the current capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GpuResourceStatistics {
    /// `None` before a sample, `Some(false)` when the backend counters are unavailable.
    pub supported: Option<bool>,
    /// Whether the backend reports tracked texture and buffer allocation bytes.
    pub estimated_bytes_supported: Option<bool>,
    /// Whether the backend reports the number of underlying GPU memory allocations.
    pub memory_allocation_count_supported: Option<bool>,
    pub current: Option<GpuResourceCounts>,
    pub peak: Option<GpuResourceCounts>,
    /// Net increases observed between captured frame samples; short-lived churn between samples
    /// is not included because wgpu exposes live counts rather than cumulative event counters.
    pub sampled_allocations: GpuResourceCounts,
    pub sampled_releases: GpuResourceCounts,
    pub sample_count: u64,
}

/// One shared-device resource sample and the backend's per-counter capabilities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuResourceSample {
    pub(crate) counts: GpuResourceCounts,
    pub(crate) estimated_bytes_supported: bool,
    pub(crate) memory_allocation_count_supported: bool,
}

/// Per-window renderer layer-target pool metrics. These targets are owned by the Elaris renderer;
/// this excludes shared atlases and externally owned Ladybird surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayerTargetStatistics {
    /// Live targets in active, retained, and spare reuse pools.
    pub live_targets: u64,
    /// Estimated bytes in those targets, including their blur and shader scratch textures.
    pub estimated_tracked_bytes: u64,
    /// Highest live-target count observed in this recording generation for this window.
    pub peak_live_targets: u64,
    /// Highest estimated live-target bytes observed in this recording generation for this window.
    pub peak_estimated_tracked_bytes: u64,
    /// Cumulative target allocations over the renderer's lifetime.
    pub allocations: u64,
    /// Cumulative targets released over the renderer's lifetime.
    pub releases: u64,
    /// Cumulative targets reused from the retained and spare pools.
    pub reuses: u64,
    /// Target allocations since the previous captured frame; unavailable for the baseline frame.
    pub allocations_since_previous_frame: Option<u64>,
    /// Target releases since the previous captured frame; unavailable for the baseline frame.
    pub releases_since_previous_frame: Option<u64>,
    /// Target reuses since the previous captured frame; unavailable for the baseline frame.
    pub reuses_since_previous_frame: Option<u64>,
}

/// Measurements collected alongside a completed UI frame before it enters the bounded history.
#[derive(Clone, Copy, Default)]
pub(crate) struct FrameCaptureMetadata {
    pub(crate) present_returned: Option<live_log::Stamp>,
    pub(crate) target: Option<crate::time::Instant>,
    pub(crate) refresh_hz: Option<f64>,
    pub(crate) layer_targets: Option<LayerTargetStatistics>,
}

/// Count and frequency summaries over the retained window history.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct InvalidationStatistics {
    pub total_requests: u64,
    pub coalesced_requests: u64,
    pub layout_requests: u64,
    pub paint_requests: u64,
    pub external_surface_requests: u64,
    pub redraw_requests_per_second: Option<f64>,
    pub frames_with_active_tracks: u64,
    pub frames_without_active_tracks: u64,
    pub requests_on_frames_with_active_tracks: u64,
    pub requests_on_frames_without_active_tracks: u64,
    /// Drawn frames per second across samples marked as actively animating.
    pub rendered_frames_per_second_during_animation: Option<f64>,
    pub causes: Vec<RedrawCauseStatistics>,
}

/// Request frequency for one bounded redraw cause.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RedrawCauseStatistics {
    pub reason: RedrawReason,
    pub requests: u64,
    pub frames: u64,
    pub requests_per_second: Option<f64>,
}

/// Consistent snapshot of every tracked window.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PerformanceSnapshot {
    /// Monotonic revision used by low-frequency readers to skip unchanged history copies.
    pub snapshot_revision: u64,
    /// Application build revision supplied by the embedding application when available.
    pub build_revision: Option<&'static str>,
    /// Backend name reported by the active wgpu device when GPU diagnostics are enabled.
    pub rendering_backend: Option<&'static str>,
    /// Whether this renderer's wgpu device advertises asynchronous timestamp queries.
    pub gpu_timing_supported: Option<bool>,
    /// Whether this renderer's wgpu device supports timestamps around command-buffer work.
    pub gpu_execution_timing_supported: Option<bool>,
    pub windows: Vec<WindowSnapshot>,
    /// Reserved bytes occupied by the frame slots across all tracked windows.
    pub retained_frame_bytes: usize,
    /// Aggregate counters for the app's shared wgpu device.
    pub gpu_resources: GpuResourceStatistics,
    /// Whether GPU timing and resource sampling were enabled in this capture.
    pub gpu_diagnostics_enabled: bool,
}

#[derive(Default)]
struct WindowHistory {
    slots: Vec<Option<FrameRecord>>,
    next_slot: usize,
    len: usize,
    last_started: Option<FrameTimestamp>,
    last_recording_generation: Option<u64>,
    last_layer_targets: Option<LayerTargetStatistics>,
    layer_target_peak: Option<(u64, u64)>,
    last_used: u64,
}

impl WindowHistory {
    fn new() -> Self {
        Self { slots: (0..FRAME_CAPACITY).map(|_| None).collect(), ..Self::default() }
    }

    fn push(&mut self, mut frame: FrameRecord) {
        let same_generation = self.last_recording_generation == Some(frame.recording_generation);
        if !same_generation {
            self.layer_target_peak = None;
        }
        frame.timings.frame_interval = if same_generation {
            self.last_started.map(|previous| Duration::from_nanos(frame.started.0.saturating_sub(previous.0)))
        } else {
            None
        };
        if let Some(sample) = frame.layer_targets.as_mut() {
            let previous = same_generation.then_some(self.last_layer_targets).flatten();
            let (peak_targets, peak_bytes) = self.layer_target_peak.unwrap_or_default();
            sample.peak_live_targets = peak_targets.max(sample.live_targets);
            sample.peak_estimated_tracked_bytes = peak_bytes.max(sample.estimated_tracked_bytes);
            self.layer_target_peak = Some((sample.peak_live_targets, sample.peak_estimated_tracked_bytes));
            sample.allocations_since_previous_frame = previous.map(|old| sample.allocations.saturating_sub(old.allocations));
            sample.releases_since_previous_frame = previous.map(|old| sample.releases.saturating_sub(old.releases));
            sample.reuses_since_previous_frame = previous.map(|old| sample.reuses.saturating_sub(old.reuses));
            self.last_layer_targets = Some(*sample);
        } else {
            self.last_layer_targets = None;
        }
        self.last_started = Some(frame.started);
        self.last_recording_generation = Some(frame.recording_generation);
        self.slots[self.next_slot] = Some(frame);
        self.next_slot = (self.next_slot + 1) % FRAME_CAPACITY;
        self.len = (self.len + 1).min(FRAME_CAPACITY);
    }

    fn frames(&self) -> Vec<FrameRecord> {
        let start = (self.next_slot + FRAME_CAPACITY - self.len) % FRAME_CAPACITY;
        (0..self.len)
            .filter_map(|offset| self.slots[(start + offset) % FRAME_CAPACITY])
            .collect()
    }

    fn latest_frame_id(&self) -> Option<FrameId> {
        if self.len == 0 { return None; }
        let last = (self.next_slot + FRAME_CAPACITY - 1) % FRAME_CAPACITY;
        self.slots[last].map(|frame| frame.frame_id)
    }

    fn update_presentation(&mut self, id: FrameId, presented: Option<FrameTimestamp>) -> bool {
        let previous = presented.and_then(|presented| self.slots.iter().flatten()
            .filter(|frame| frame.frame_id != id)
            .filter_map(|frame| frame.presentation.presented)
            .filter(|at| *at < presented)
            .max());
        if let Some(frame) = self.slots.iter_mut().flatten().find(|frame| frame.frame_id == id) {
            frame.presentation.presented = presented;
            frame.presentation.observed_interval = presented.zip(previous).map(|(at, before)| {
                Duration::from_nanos(at.0.saturating_sub(before.0))
            });
            let offset = presented.zip(frame.presentation.target).map(|(at, target)| signed_offset_ns(at, target));
            frame.presentation.offset_from_target_ns = offset;
            frame.presentation.classification = match (offset, frame.refresh_interval) {
                (Some(offset), Some(_interval)) if offset <= 0 => Some(PresentationClassification::OnTime),
                (Some(offset), Some(interval)) if (offset as u64) < interval.as_nanos().min(u128::from(u64::MAX)) as u64 => {
                    Some(PresentationClassification::LateWithinRefresh)
                }
                (Some(_), Some(_)) => Some(PresentationClassification::LateOneOrMoreRefreshes),
                _ => None,
            };
            frame.presentation.missed_deadline = frame.presentation.classification.map(|classification| {
                classification == PresentationClassification::LateOneOrMoreRefreshes
            });
            true
        } else {
            false
        }
    }

    fn update_gpu_timing(&mut self, id: FrameId, timing: elaris_ui_media::native_surface::GpuTimingResult) -> bool {
        if let Some(frame) = self.slots.iter_mut().flatten().find(|frame| frame.frame_id == id) {
            frame.gpu_render_pass = timing.render_pass.or(frame.gpu_render_pass);
            frame.gpu_execution = timing.command_buffer.or(frame.gpu_execution);
            true
        } else {
            false
        }
    }
}

fn positive_delta(current: GpuResourceCounts, previous: GpuResourceCounts) -> GpuResourceCounts {
    GpuResourceCounts {
        textures: current.textures.saturating_sub(previous.textures),
        buffers: current.buffers.saturating_sub(previous.buffers),
        render_pipelines: current.render_pipelines.saturating_sub(previous.render_pipelines),
        compute_pipelines: current.compute_pipelines.saturating_sub(previous.compute_pipelines),
        memory_allocations: current.memory_allocations.saturating_sub(previous.memory_allocations),
        estimated_tracked_bytes: current.estimated_tracked_bytes.saturating_sub(previous.estimated_tracked_bytes),
    }
}

fn add_counts(total: &mut GpuResourceCounts, delta: GpuResourceCounts) {
    total.textures = total.textures.saturating_add(delta.textures);
    total.buffers = total.buffers.saturating_add(delta.buffers);
    total.render_pipelines = total.render_pipelines.saturating_add(delta.render_pipelines);
    total.compute_pipelines = total.compute_pipelines.saturating_add(delta.compute_pipelines);
    total.memory_allocations = total.memory_allocations.saturating_add(delta.memory_allocations);
    total.estimated_tracked_bytes = total.estimated_tracked_bytes.saturating_add(delta.estimated_tracked_bytes);
}

fn max_counts(left: GpuResourceCounts, right: GpuResourceCounts) -> GpuResourceCounts {
    GpuResourceCounts {
        textures: left.textures.max(right.textures),
        buffers: left.buffers.max(right.buffers),
        render_pipelines: left.render_pipelines.max(right.render_pipelines),
        compute_pipelines: left.compute_pipelines.max(right.compute_pipelines),
        memory_allocations: left.memory_allocations.max(right.memory_allocations),
        estimated_tracked_bytes: left.estimated_tracked_bytes.max(right.estimated_tracked_bytes),
    }
}

fn signed_offset_ns(actual: FrameTimestamp, target: FrameTimestamp) -> i64 {
    if actual.0 >= target.0 {
        actual.0.saturating_sub(target.0).min(i64::MAX as u64) as i64
    } else {
        -(target.0.saturating_sub(actual.0).min(i64::MAX as u64) as i64)
    }
}

#[derive(Default)]
struct RecorderState {
    active_windows: HashMap<String, WindowId>,
    histories: HashMap<WindowId, WindowHistory>,
    next_window_id: u64,
    tick: u64,
    build_revision: Option<&'static str>,
    rendering_backend: Option<&'static str>,
    gpu_resources: GpuResourceStatistics,
    gpu_resource_previous: Option<GpuResourceCounts>,
    gpu_resource_generation: Option<u64>,
    gpu_pending_results: HashMap<GpuFrameKey, elaris_ui_media::native_surface::GpuTimingResult>,
    gpu_timing_supported: Option<bool>,
    gpu_execution_timing_supported: Option<bool>,
    snapshot_revision: u64,
}

/// GPU completion callbacks can beat CPU frame-record insertion, but the query pool itself is
/// bounded to eight pending measurements. Keep the small race buffer within the same bound.
const MAX_PENDING_GPU_RESULTS: usize = 8;

impl RecorderState {
    fn mark_changed(&mut self) {
        self.snapshot_revision = self.snapshot_revision.wrapping_add(1);
    }

    fn window_id(&mut self, window_key: &str) -> Option<WindowId> {
        if let Some(id) = self.active_windows.get(window_key) {
            return Some(*id);
        }
        if self.histories.len() == WINDOW_CAPACITY
            && let Some(oldest) = self.histories.iter().min_by_key(|(_, history)| history.last_used).map(|(&id, _)| id)
        {
            self.histories.remove(&oldest);
            self.active_windows.retain(|_, id| *id != oldest);
            self.gpu_pending_results.retain(|key, _| key.window_id != oldest);
        }
        self.next_window_id = self.next_window_id.checked_add(1)?;
        let id = WindowId(self.next_window_id);
        self.active_windows.insert(window_key.to_owned(), id);
        self.histories.insert(id, WindowHistory::new());
        Some(id)
    }
}

/// Runtime controls and read-only snapshots for an app's bounded frame recorder.
///
/// Recording starts disabled unless `RUNE_PERF_CAPTURE` is set. It stores no UI elements, GPU
/// handles, browser state, or textual window names in exported records.
pub struct PerformanceRecorder {
    enabled: AtomicBool,
    paused: AtomicBool,
    gpu_diagnostics_enabled: AtomicBool,
    recording_generation: AtomicU64,
    capture_written: AtomicBool,
    state: Mutex<RecorderState>,
    capture_path: Option<PathBuf>,
}

impl Default for PerformanceRecorder {
    fn default() -> Self {
        let capture_path = std::env::var_os("RUNE_PERF_CAPTURE").map(PathBuf::from);
        Self {
            enabled: AtomicBool::new(capture_path.is_some()),
            paused: AtomicBool::new(false),
            gpu_diagnostics_enabled: AtomicBool::new(true),
            recording_generation: AtomicU64::new(0),
            capture_written: AtomicBool::new(false),
            state: Mutex::default(),
            capture_path,
        }
    }
}

impl PerformanceRecorder {
    /// Set the embedding application's build revision for exported captures.
    pub fn set_build_revision(&self, revision: &'static str) {
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        if state.build_revision != Some(revision) {
            state.build_revision = Some(revision);
            state.mark_changed();
        }
    }

    /// Enable capture. Existing retained records remain available.
    pub fn enable(&self) {
        if !self.enabled.load(Ordering::Acquire) {
            self.recording_generation.fetch_add(1, Ordering::AcqRel);
            self.enabled.store(true, Ordering::Release);
            self.state.lock().expect("performance recorder lock poisoned").gpu_pending_results.clear();
        }
    }

    /// Whether capture is enabled, including while capture is paused.
    pub fn is_enabled(&self) -> bool { self.enabled.load(Ordering::Acquire) }

    /// Disable capture. Existing retained records remain available.
    pub fn disable(&self) {
        if self.enabled.load(Ordering::Acquire) {
            self.recording_generation.fetch_add(1, Ordering::AcqRel);
            self.enabled.store(false, Ordering::Release);
            self.state.lock().expect("performance recorder lock poisoned").gpu_pending_results.clear();
        }
    }

    /// Pause capture without clearing existing records.
    pub fn pause(&self) {
        if !self.paused.load(Ordering::Acquire) {
            self.recording_generation.fetch_add(1, Ordering::AcqRel);
            self.paused.store(true, Ordering::Release);
            self.state.lock().expect("performance recorder lock poisoned").gpu_pending_results.clear();
        }
    }

    /// Whether capture is paused. A paused recorder remains enabled.
    pub fn is_paused(&self) -> bool { self.paused.load(Ordering::Acquire) }

    /// Resume capture if it is enabled.
    pub fn resume(&self) {
        if self.paused.load(Ordering::Acquire) {
            self.recording_generation.fetch_add(1, Ordering::AcqRel);
            self.paused.store(false, Ordering::Release);
            self.state.lock().expect("performance recorder lock poisoned").gpu_pending_results.clear();
        }
    }

    /// Identifies a continuous recording interval for per-window diagnostic baselines.
    pub(crate) fn recording_generation(&self) -> u64 {
        self.recording_generation.load(Ordering::Acquire)
    }

    /// Whether new frames are currently recorded.
    pub fn is_recording(&self) -> bool {
        self.enabled.load(Ordering::Acquire) && !self.paused.load(Ordering::Acquire)
    }

    /// Whether GPU timestamps and shared-device resource counters are currently sampled.
    pub fn gpu_diagnostics_enabled(&self) -> bool {
        self.gpu_diagnostics_enabled.load(Ordering::Acquire)
    }

    /// Record whether the active renderer can provide GPU timestamp queries.
    pub(crate) fn record_gpu_timing_supported(
        &self,
        capabilities: elaris_ui_media::native_surface::GpuTimingCapabilities,
        backend: &'static str,
    ) {
        if !self.is_recording() || !self.gpu_diagnostics_enabled() {
            return;
        }
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if !self.is_recording() || !self.gpu_diagnostics_enabled() {
            return;
        }
        if state.gpu_timing_supported != Some(capabilities.render_pass)
            || state.gpu_execution_timing_supported != Some(capabilities.command_buffer)
            || state.rendering_backend != Some(backend)
        {
            state.gpu_timing_supported = Some(capabilities.render_pass);
            state.gpu_execution_timing_supported = Some(capabilities.command_buffer);
            state.rendering_backend = Some(backend);
            state.mark_changed();
        }
    }

    /// Enables or disables GPU measurements independently from CPU frame recording.
    /// Changing mode starts a new correlation generation and resource baseline.
    pub fn set_gpu_diagnostics_enabled(&self, enabled: bool) {
        if self.gpu_diagnostics_enabled.swap(enabled, Ordering::AcqRel) == enabled {
            return;
        }
        self.recording_generation.fetch_add(1, Ordering::AcqRel);
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        state.gpu_pending_results.clear();
        state.gpu_resources = GpuResourceStatistics::default();
        state.gpu_resource_previous = None;
        state.gpu_resource_generation = None;
        state.gpu_timing_supported = None;
        state.gpu_execution_timing_supported = None;
        state.mark_changed();
    }

    /// Clear all retained window histories.
    pub fn clear(&self) {
        self.recording_generation.fetch_add(1, Ordering::AcqRel);
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        state.active_windows.clear();
        state.histories.clear();
        state.gpu_pending_results.clear();
        state.gpu_resources = GpuResourceStatistics::default();
        state.gpu_resource_previous = None;
        state.gpu_resource_generation = None;
        state.gpu_timing_supported = None;
        state.gpu_execution_timing_supported = None;
        state.mark_changed();
    }

    /// Copy a consistent snapshot of every window and calculate statistics on the caller's thread.
    pub fn snapshot(&self) -> PerformanceSnapshot {
        self.snapshot_at_revision(None)
            .expect("an unconditional performance snapshot is always available")
    }

    /// Copy a snapshot only when a frame, delayed result, or capture control has changed it.
    pub fn snapshot_if_changed(&self, known_revision: u64) -> Option<PerformanceSnapshot> {
        self.snapshot_at_revision(Some(known_revision))
    }

    fn snapshot_at_revision(&self, known_revision: Option<u64>) -> Option<PerformanceSnapshot> {
        let (snapshot_revision, build_revision, rendering_backend, gpu_timing_supported, gpu_execution_timing_supported, mut windows, gpu_resources) = {
            let state = self.state.lock().expect("performance recorder lock poisoned");
            if known_revision == Some(state.snapshot_revision) {
                return None;
            }
            (
                state.snapshot_revision,
                state.build_revision,
                state.rendering_backend,
                state.gpu_timing_supported,
                state.gpu_execution_timing_supported,
                state.histories.iter().map(|(&window_id, history)| (window_id, history.frames())).collect::<Vec<_>>(),
                state.gpu_resources,
            )
        };
        windows.sort_by_key(|(window_id, _)| *window_id);
        let windows: Vec<_> = windows.into_iter().map(|(window_id, frames)| {
            let statistics: Vec<_> = [
                Metric::TotalWall, Metric::TotalCpu, Metric::FrameInterval, Metric::RequestToProcessing,
                Metric::PresentationInterval, Metric::AnimationUpdate, Metric::AnimationUpdateCpu,
                Metric::TotalCpuAnimating, Metric::TotalCpuIdle, Metric::FrameIntervalAnimating,
                Metric::FrameIntervalIdle, Metric::Update,
                Metric::Acquire, Metric::View, Metric::ViewCpu, Metric::Commit, Metric::CommitCpu,
                Metric::Layout, Metric::LayoutCpu, Metric::Text, Metric::TextCpu,
                Metric::Paint, Metric::PaintCpu, Metric::Apply, Metric::ApplyCpu, Metric::RenderPrepare,
                Metric::Encode, Metric::GpuSubmit, Metric::PresentPath, Metric::GpuRenderPass, Metric::GpuExecution,
            ].into_iter().map(|metric| statistics_for(metric, &frames)).collect();
            WindowSnapshot {
                window_id,
                invalidation_statistics: invalidation_statistics_for(&frames),
                retained_frame_bytes: std::mem::size_of::<Option<FrameRecord>>() * FRAME_CAPACITY,
                frames,
                statistics,
            }
        }).collect();
        let retained_frame_bytes = windows.iter().map(|window| window.retained_frame_bytes).sum();
        Some(PerformanceSnapshot {
            snapshot_revision,
            build_revision,
            rendering_backend,
            gpu_timing_supported,
            gpu_execution_timing_supported,
            windows,
            retained_frame_bytes,
            gpu_resources,
            gpu_diagnostics_enabled: self.gpu_diagnostics_enabled(),
        })
    }

    /// Copy up to `limit` most recent records for a window, oldest first.
    pub fn recent_frames(&self, window_id: WindowId, limit: usize) -> Vec<FrameRecord> {
        let state = self.state.lock().expect("performance recorder lock poisoned");
        state.histories.get(&window_id).map_or_else(Vec::new, |history| {
            let mut frames = history.frames();
            if frames.len() > limit { frames.drain(..frames.len() - limit); }
            frames
        })
    }

    /// Write one privacy-filtered schema version 4 capture to disk.
    pub fn write_capture(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let capture = capture_json(&self.snapshot());
        let mut bytes = serde_json::to_vec_pretty(&capture).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        std::fs::write(path, bytes)
    }

    /// Export an environment-configured capture at orderly shutdown, before the host's fast exit.
    pub(crate) fn write_configured_capture(&self) -> std::io::Result<()> {
        let Some(path) = self.capture_path.as_ref() else { return Ok(()) };
        if self.capture_written.swap(true, Ordering::AcqRel) { return Ok(()) }
        if let Err(error) = self.write_capture(path) {
            self.capture_written.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn record_frame(
        &self,
        window_key: &str,
        frame_id: FrameId,
        frame: &Frame,
        present_returned: Option<live_log::Stamp>,
        target: Option<crate::time::Instant>,
        refresh_hz: Option<f64>,
    ) {
        let _ = self.record_frame_with_reserved_key(
            window_key,
            frame_id,
            frame,
            FrameCaptureMetadata { present_returned, target, refresh_hz, layer_targets: None },
            None,
        );
    }

    /// Reserves the stable window and capture identity before submission so asynchronous GPU
    /// callbacks can refer to the frame being encoded. The record is inserted after CPU phases
    /// are complete; an early callback is held in the bounded pending-result map until then.
    pub(crate) fn reserve_gpu_frame_key(&self, window_key: &str, frame_id: FrameId) -> Option<GpuFrameKey> {
        if !self.is_recording() || !self.gpu_diagnostics_enabled() { return None; }
        let generation = self.recording_generation();
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        if !self.is_recording()
            || !self.gpu_diagnostics_enabled()
            || self.recording_generation() != generation
        {
            return None;
        }
        let window_id = state.window_id(window_key)?;
        state.tick = state.tick.saturating_add(1);
        let tick = state.tick;
        if let Some(history) = state.histories.get_mut(&window_id) { history.last_used = tick; }
        Some(GpuFrameKey { window_id, frame_id, generation })
    }

    pub(crate) fn record_frame_with_reserved_key(
        &self,
        window_key: &str,
        frame_id: FrameId,
        frame: &Frame,
        metadata: FrameCaptureMetadata,
        reserved_key: Option<GpuFrameKey>,
    ) -> Option<GpuFrameKey> {
        if !self.is_recording() { return None; }
        let mut record = frame_record(frame_id, frame, metadata.present_returned, metadata.target, metadata.refresh_hz);
        record.layer_targets = metadata.layer_targets;
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        if !self.is_recording() { return None; }
        record.recording_generation = self.recording_generation();
        let generation = record.recording_generation;
        let window_id = if let Some(key) = reserved_key {
            if key.generation != generation || state.active_windows.get(window_key) != Some(&key.window_id) {
                return None;
            }
            key.window_id
        } else {
            state.window_id(window_key)?
        };
        let key = GpuFrameKey { window_id, frame_id, generation };
        let pending_timing = state.gpu_pending_results.remove(&key);
        state.tick = state.tick.saturating_add(1);
        let tick = state.tick;
        if let Some(history) = state.histories.get_mut(&window_id) {
            history.last_used = tick;
            history.push(FrameRecord { window_id, ..record });
            if let Some(timing) = pending_timing {
                history.update_gpu_timing(frame_id, timing);
            }
        }
        state.gpu_pending_results.retain(|pending, _| pending.window_id != window_id || pending.frame_id >= frame_id);
        state.mark_changed();
        Some(key)
    }

    #[cfg(test)]
    pub(crate) fn record_frame_with_key(
        &self,
        window_key: &str,
        frame_id: FrameId,
        frame: &Frame,
        metadata: FrameCaptureMetadata,
    ) -> Option<GpuFrameKey> {
        self.record_frame_with_reserved_key(window_key, frame_id, frame, metadata, None)
    }

    /// Attach an asynchronous GPU result only to its original retained frame and capture epoch.
    pub(crate) fn record_gpu_timing(&self, key: GpuFrameKey, timing: elaris_ui_media::native_surface::GpuTimingResult) {
        if timing.command_buffer.is_none() && timing.render_pass.is_none() {
            return;
        }
        if !self.is_recording()
            || !self.gpu_diagnostics_enabled()
            || self.recording_generation() != key.generation
        {
            return;
        }
        let Ok(mut state) = self.state.lock() else { return };
        if !self.is_recording()
            || !self.gpu_diagnostics_enabled()
            || self.recording_generation() != key.generation
            || !state.active_windows.values().any(|id| *id == key.window_id)
        {
            return;
        }
        let (updated, future_frame) = state.histories.get_mut(&key.window_id).map_or((false, false), |history| {
            let updated = history.update_gpu_timing(key.frame_id, timing);
            let future_frame = !updated && history.latest_frame_id().is_none_or(|latest| key.frame_id > latest);
            (updated, future_frame)
        });
        let updated = if future_frame && state.gpu_pending_results.len() < MAX_PENDING_GPU_RESULTS {
            state.gpu_pending_results.insert(key, timing);
            true
        } else {
            updated
        };
        if updated {
            state.mark_changed();
        }
    }

    /// Record shared-device counters once per captured frame. The first sample in a recording
    /// generation establishes a live baseline so resources created before recording starts do
    /// not become fictitious capture allocations.
    pub(crate) fn record_gpu_resources(&self, sample: Option<GpuResourceSample>) {
        if !self.is_recording() || !self.gpu_diagnostics_enabled() { return; }
        let generation = self.recording_generation();
        let Ok(mut state) = self.state.lock() else { return };
        if !self.is_recording()
            || !self.gpu_diagnostics_enabled()
            || self.recording_generation() != generation
        {
            return;
        }

        let current = sample.map(|sample| sample.counts);
        if state.gpu_resource_generation != Some(generation) {
            state.gpu_resource_generation = Some(generation);
            state.gpu_resource_previous = current;
        } else if let (Some(previous), Some(current)) = (state.gpu_resource_previous, current) {
            let stats = &mut state.gpu_resources;
            add_counts(&mut stats.sampled_allocations, positive_delta(current, previous));
            add_counts(&mut stats.sampled_releases, positive_delta(previous, current));
            state.gpu_resource_previous = Some(current);
        } else {
            state.gpu_resource_previous = current;
        }

        let stats = &mut state.gpu_resources;
        stats.supported = Some(current.is_some());
        stats.estimated_bytes_supported = sample.map(|sample| sample.estimated_bytes_supported);
        stats.memory_allocation_count_supported =
            sample.map(|sample| sample.memory_allocation_count_supported);
        stats.current = current;
        if let Some(current) = current {
            stats.sample_count = stats.sample_count.saturating_add(1);
            stats.peak = Some(stats.peak.map_or(current, |peak| max_counts(peak, current)));
        }
        state.mark_changed();
    }

    pub(crate) fn record_presentation(&self, window_key: &str, frame_id: u64, presented: Option<crate::time::Instant>) {
        let presented = presented.map(FrameTimestamp::from_instant);
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        let Some(&window_id) = state.active_windows.get(window_key) else { return };
        // Presentation feedback is asynchronous. Mutate under the same lock used by snapshots so
        // readers observe either the old record or the complete updated presentation fields.
        let updated = state
            .histories
            .get_mut(&window_id)
            .is_some_and(|history| history.update_presentation(FrameId(frame_id), presented));
        if updated {
            state.mark_changed();
        }
    }

    pub(crate) fn close_window(&self, window_key: &str) {
        let mut state = self.state.lock().expect("performance recorder lock poisoned");
        if let Some(window_id) = state.active_windows.remove(window_key) {
            state.gpu_pending_results.retain(|key, _| key.window_id != window_id);
        }
    }
}

impl Drop for PerformanceRecorder {
    fn drop(&mut self) {
        if let Err(error) = self.write_configured_capture() {
            let Some(path) = self.capture_path.as_ref() else { return };
            eprintln!("rune: RUNE_PERF_CAPTURE {}: {error}", path.display());
        }
    }
}

fn frame_record(
    frame_id: FrameId,
    frame: &Frame,
    present_returned: Option<live_log::Stamp>,
    target: Option<crate::time::Instant>,
    refresh_hz: Option<f64>,
) -> FrameRecord {
    let ms = |value: f64| Duration::from_nanos((value.max(0.0) * 1_000_000.0).round() as u64);
    let delta = |a: live_log::Stamp, b: live_log::Stamp| Duration::from_nanos(b.wall.saturating_sub(a.wall));
    let cpu = |a: live_log::Stamp, b: live_log::Stamp| a.cpu.zip(b.cpu).and_then(|(a, b)| a.delta_ns(b)).map(|ns| Duration::from_nanos(ns.max(0.0).round() as u64));
    let total_cpu = cpu(frame.entry, frame.presented);
    let phase = |index: usize| StageTiming {
        wall: ms(frame.phases[index]),
        cpu: total_cpu.map(|_| ms(frame.phases[crate::frame::profile::PHASES + index])),
    };
    let refresh_interval = refresh_hz
        .filter(|hz| hz.is_finite() && *hz > 0.0)
        .and_then(|hz| Duration::try_from_secs_f64(1.0 / hz).ok());
    let started = FrameTimestamp(frame.entry.wall);
    let completed = FrameTimestamp(frame.presented.wall);
    let cpu_over_budget = total_cpu.zip(refresh_interval).map(|(cpu, interval)| cpu > interval);
    FrameRecord {
        window_id: WindowId(0),
        frame_id,
        recording_generation: 0,
        started,
        completed,
        timings: CpuFrameTimings {
            total_wall: Some(delta(frame.entry, frame.presented)),
            total_cpu,
            prebuild: Some(delta(frame.entry, frame.start)),
            acquire: Some(delta(frame.start, frame.acquired)),
            update: Some(delta(frame.acquired, frame.built)),
            render_prepare: Some(delta(frame.built, frame.uploaded)),
            encode: Some(delta(frame.uploaded, frame.encoded)),
            gpu_submit: Some(delta(frame.encoded, frame.submitted)),
            present_path: present_returned.map(|returned| delta(frame.submitted, returned)),
            frame_interval: None,
            request_to_processing: frame.request_to_processing,
        },
        gpu_render_pass: None,
        gpu_execution: None,
        layer_targets: None,
        stages: PipelineTimings {
            view: Some(phase(0)), commit: Some(phase(1)), layout: Some(phase(2)), text: Some(phase(3)),
            paint: Some(phase(4)), apply: Some(phase(5)), animation_update: frame.animations.update,
        },
        counters: RenderingCounters {
            nodes: u32::try_from(frame.nodes).unwrap_or(u32::MAX),
            shaped: frame.shaped,
            instances: u32::try_from(frame.instances).unwrap_or(u32::MAX),
            animating: frame.animating,
        },
        invalidations: frame.invalidations,
        animations: frame.animations,
        refresh_interval,
        presentation: PresentationInfo {
            target: target.map(FrameTimestamp::from_instant),
            cpu_completed: present_returned.map(|returned| FrameTimestamp(returned.wall)),
            presented: None,
            offset_from_target_ns: None,
            observed_interval: None,
            classification: None,
            missed_deadline: None,
        },
        cpu_over_budget,
    }
}

fn statistics_for(metric: Metric, frames: &[FrameRecord]) -> MetricStatistics {
    let mut values: Vec<f64> = frames.iter().filter_map(|frame| metric.value(frame)).collect();
    if values.is_empty() {
        return MetricStatistics {
            metric,
            sample_count: 0,
            mean_ms: None,
            median_ms: None,
            minimum_ms: None,
            maximum_ms: None,
            p95_ms: None,
            p99_ms: None,
        };
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let percentile = |q: f64| values[((q * n as f64).ceil() as usize).saturating_sub(1).min(n - 1)];
    let median = if n.is_multiple_of(2) { (values[n / 2 - 1] + values[n / 2]) / 2.0 } else { values[n / 2] };
    MetricStatistics {
        metric,
        sample_count: n,
        mean_ms: Some(values.iter().sum::<f64>() / n as f64),
        median_ms: Some(median),
        minimum_ms: Some(values[0]),
        maximum_ms: Some(values[n - 1]),
        p95_ms: Some(percentile(PERCENTILES[0])),
        p99_ms: Some(percentile(PERCENTILES[1])),
    }
}

fn invalidation_statistics_for(frames: &[FrameRecord]) -> InvalidationStatistics {
    let mut total_requests = 0_u64;
    let mut coalesced_requests = 0_u64;
    let mut layout_requests = 0_u64;
    let mut paint_requests = 0_u64;
    let mut external_surface_requests = 0_u64;
    let mut frames_with_active_tracks = 0_u64;
    let mut frames_without_active_tracks = 0_u64;
    let mut requests_on_frames_with_active_tracks = 0_u64;
    let mut requests_on_frames_without_active_tracks = 0_u64;
    let mut cause_frames = [0_u64; 14];
    for frame in frames {
        let invalidations = frame.invalidations;
        total_requests = total_requests.saturating_add(u64::from(invalidations.total_requests));
        coalesced_requests = coalesced_requests.saturating_add(u64::from(invalidations.coalesced_requests));
        layout_requests = layout_requests.saturating_add(u64::from(invalidations.layout_requests));
        paint_requests = paint_requests.saturating_add(u64::from(invalidations.paint_requests));
        external_surface_requests = external_surface_requests.saturating_add(u64::from(invalidations.external_surface_requests));
        if frame.animations.active_tracks > 0 {
            frames_with_active_tracks = frames_with_active_tracks.saturating_add(1);
            requests_on_frames_with_active_tracks = requests_on_frames_with_active_tracks
                .saturating_add(u64::from(invalidations.total_requests));
        } else {
            frames_without_active_tracks = frames_without_active_tracks.saturating_add(1);
            requests_on_frames_without_active_tracks = requests_on_frames_without_active_tracks
                .saturating_add(u64::from(invalidations.total_requests));
        }
        for (index, count) in frame.invalidations.requests_by_reason.iter().enumerate() {
            if *count > 0 { cause_frames[index] = cause_frames[index].saturating_add(1); }
        }
    }
    let recorded_elapsed_ns = frames.windows(2).fold(0_u64, |elapsed, pair| {
        if pair[0].recording_generation == pair[1].recording_generation {
            elapsed.saturating_add(pair[1].started.0.saturating_sub(pair[0].started.0))
        } else {
            elapsed
        }
    });
    let elapsed_seconds = (recorded_elapsed_ns > 0).then(|| recorded_elapsed_ns as f64 / 1_000_000_000.0);
    let (active_intervals, active_ns) = frames.windows(2).fold((0_u64, 0_u64), |(count, elapsed), pair| {
        if pair[0].recording_generation == pair[1].recording_generation
            && pair[0].animations.active_tracks > 0
            && pair[1].animations.active_tracks > 0
        {
            (
                count.saturating_add(1),
                elapsed.saturating_add(pair[1].started.0.saturating_sub(pair[0].started.0)),
            )
        } else {
            (count, elapsed)
        }
    });
    let rendered_frames_per_second_during_animation = if active_intervals > 0 && active_ns > 0 {
        Some(active_intervals as f64 / (active_ns as f64 / 1_000_000_000.0))
    } else {
        None
    };
    let causes = RedrawReason::ALL.into_iter().enumerate().map(|(index, reason)| {
        let requests = frames.iter().fold(0_u64, |total, frame| {
            total.saturating_add(u64::from(frame.invalidations.requests_by_reason[index]))
        });
        RedrawCauseStatistics {
            reason,
            requests,
            frames: cause_frames[index],
            requests_per_second: elapsed_seconds.map(|seconds| requests as f64 / seconds),
        }
    }).collect();
    InvalidationStatistics {
        total_requests,
        coalesced_requests,
        layout_requests,
        paint_requests,
        external_surface_requests,
        redraw_requests_per_second: elapsed_seconds.map(|seconds| total_requests as f64 / seconds),
        frames_with_active_tracks,
        frames_without_active_tracks,
        requests_on_frames_with_active_tracks,
        requests_on_frames_without_active_tracks,
        rendered_frames_per_second_during_animation,
        causes,
    }
}

fn capture_json(snapshot: &PerformanceSnapshot) -> serde_json::Value {
    let resource_counts_json = |counts: Option<GpuResourceCounts>| {
        counts.map(|counts| serde_json::json!({
            "textures": counts.textures,
            "buffers": counts.buffers,
            "render_pipelines": counts.render_pipelines,
            "compute_pipelines": counts.compute_pipelines,
            "memory_allocations": snapshot.gpu_resources.memory_allocation_count_supported
                .filter(|supported| *supported).map(|_| counts.memory_allocations),
            "estimated_tracked_bytes": snapshot.gpu_resources.estimated_bytes_supported
                .filter(|supported| *supported).map(|_| counts.estimated_tracked_bytes),
        }))
    };
    let resource_deltas_available = snapshot.gpu_resources.supported == Some(true);
    let sampled_allocations = resource_deltas_available
        .then(|| resource_counts_json(Some(snapshot.gpu_resources.sampled_allocations)));
    let sampled_releases = resource_deltas_available
        .then(|| resource_counts_json(Some(snapshot.gpu_resources.sampled_releases)));
    let mut frames: Vec<_> = snapshot.windows.iter().flat_map(|window| window.frames.iter().map(|frame| {
        let ns = |duration: Option<Duration>| duration.map(|duration| duration.as_nanos().min(u128::from(u64::MAX)) as u64);
        let mut row = serde_json::json!({
            "window_id": frame.window_id.value(), "frame_id": frame.frame_id.value(),
            "t": frame.started.as_nanos(), "total": ns(frame.timings.total_wall), "cpu": ns(frame.timings.total_cpu),
            "prebuild": ns(frame.timings.prebuild), "acquire": ns(frame.timings.acquire), "build": ns(frame.timings.update),
            "view": ns(frame.stages.view.map(|stage| stage.wall)), "commit": ns(frame.stages.commit.map(|stage| stage.wall)),
            "layout": ns(frame.stages.layout.map(|stage| stage.wall)), "text": ns(frame.stages.text.map(|stage| stage.wall)),
            "paint": ns(frame.stages.paint.map(|stage| stage.wall)), "apply": ns(frame.stages.apply.map(|stage| stage.wall)),
            "view_cpu": ns(frame.stages.view.and_then(|stage| stage.cpu)),
            "commit_cpu": ns(frame.stages.commit.and_then(|stage| stage.cpu)),
            "layout_cpu": ns(frame.stages.layout.and_then(|stage| stage.cpu)),
            "text_cpu": ns(frame.stages.text.and_then(|stage| stage.cpu)),
            "paint_cpu": ns(frame.stages.paint.and_then(|stage| stage.cpu)),
            "apply_cpu": ns(frame.stages.apply.and_then(|stage| stage.cpu)),
            "render_prepare": ns(frame.timings.render_prepare), "encode": ns(frame.timings.encode),
            "submit": ns(frame.timings.gpu_submit), "present": ns(frame.timings.present_path),
            "gpu_render_pass": ns(frame.gpu_render_pass),
            "gpu_execution": ns(frame.gpu_execution),
            "layer_targets": frame.layer_targets.map(|stats| serde_json::json!({
                "live_targets": stats.live_targets,
                "estimated_tracked_bytes": stats.estimated_tracked_bytes,
                "peak_live_targets": stats.peak_live_targets,
                "peak_estimated_tracked_bytes": stats.peak_estimated_tracked_bytes,
                "allocations": stats.allocations,
                "releases": stats.releases,
                "reuses": stats.reuses,
                "allocations_since_previous_frame": stats.allocations_since_previous_frame,
                "releases_since_previous_frame": stats.releases_since_previous_frame,
                "reuses_since_previous_frame": stats.reuses_since_previous_frame,
            })),
            "frame_interval": ns(frame.timings.frame_interval),
            "refresh_interval": ns(frame.refresh_interval),
            "target": frame.presentation.target.map(FrameTimestamp::as_nanos),
            "cpu_present_completed": frame.presentation.cpu_completed.map(FrameTimestamp::as_nanos),
            "presented": frame.presentation.presented.map(FrameTimestamp::as_nanos),
            "cpu_over_budget": frame.cpu_over_budget, "missed_deadline": frame.presentation.missed_deadline,
            "nodes": frame.counters.nodes, "shaped": frame.counters.shaped,
            "instances": frame.counters.instances, "animating": frame.counters.animating,
        });
            row["request_to_processing"] = serde_json::json!(ns(frame.timings.request_to_processing));
            row["presentation_offset_ns"] = serde_json::json!(frame.presentation.offset_from_target_ns);
            row["observed_present_interval"] = serde_json::json!(ns(frame.presentation.observed_interval));
            row["presentation_classification"] = serde_json::json!(frame.presentation.classification.map(|classification| match classification {
                PresentationClassification::OnTime => "on_time",
                PresentationClassification::LateWithinRefresh => "late_within_refresh",
                PresentationClassification::LateOneOrMoreRefreshes => "late_by_refresh",
            }));
            row["invalidation_requests"] = serde_json::json!(frame.invalidations.total_requests);
            row["coalesced_requests"] = serde_json::json!(frame.invalidations.coalesced_requests);
            row["invalidation_distinct_causes"] = serde_json::json!(frame.invalidations.distinct_causes());
            row["layout_requests"] = serde_json::json!(frame.invalidations.layout_requests);
            row["paint_requests"] = serde_json::json!(frame.invalidations.paint_requests);
            row["external_surface_requests"] = serde_json::json!(frame.invalidations.external_surface_requests);
            row["invalidation_causes"] = serde_json::json!(RedrawReason::ALL.into_iter().filter_map(|reason| {
                let count = frame.invalidations.requests_for(reason);
                (count > 0).then(|| serde_json::json!({"reason": reason.name(), "requests": count}))
            }).collect::<Vec<_>>());
            row["active_animation_tracks"] = serde_json::json!(frame.animations.active_tracks);
            row["animation_tracks_started"] = serde_json::json!(frame.animations.tracks_started);
            row["animation_tracks_retargeted"] = serde_json::json!(frame.animations.tracks_retargeted);
            row["animation_tracks_completed"] = serde_json::json!(frame.animations.tracks_completed);
            row["animation_tracks_cancelled"] = serde_json::json!(frame.animations.tracks_cancelled);
            let active_sources: Vec<_> = elaris_ui_motion::MotionSource::ALL.into_iter().enumerate()
                .filter(|(index, _)| {
                    let source = frame.animations.sources[*index];
                    source.active_tracks > 0 || source.tracks_started > 0 || source.tracks_retargeted > 0
                        || source.tracks_completed > 0 || source.tracks_cancelled > 0 || source.hidden_active_tracks > 0
                }).collect();
            let animation_requests = frame.invalidations.requests_for(RedrawReason::Animation);
            let unique_source = if active_sources.len() == 1 { active_sources.first().map(|(index, _)| *index) } else { None };
            row["animation_source_association"] = serde_json::json!(match active_sources.len() {
                0 => "no_active_source",
                1 => "single_active_source",
                _ => "multiple_active_sources",
            });
            row["animation_sources"] = serde_json::json!(active_sources.into_iter().map(|(index, source)| {
                let measured = frame.animations.sources[index];
                serde_json::json!({
                    "id": source.id(),
                    "name": source.name(),
                    "tracks_started": measured.tracks_started,
                    "tracks_retargeted": measured.tracks_retargeted,
                    "tracks_completed": measured.tracks_completed,
                    "tracks_cancelled": measured.tracks_cancelled,
                    "active_tracks": measured.active_tracks,
                    "hidden_active_tracks": measured.hidden_active_tracks,
                    "animation_redraw_requests_associated": if unique_source == Some(index) { animation_requests } else { 0 },
                })
            }).collect::<Vec<_>>());
            row["animation_update"] = serde_json::json!(ns(frame.animations.update.map(|stage| stage.wall)));
            row["animation_update_cpu"] = serde_json::json!(ns(frame.animations.update.and_then(|stage| stage.cpu)));
            row
    })).collect();
    frames.sort_by_key(|frame| (frame["window_id"].as_u64().unwrap_or_default(), frame["frame_id"].as_u64().unwrap_or_default()));
    let metrics = [
        Metric::TotalWall, Metric::TotalCpu, Metric::FrameInterval, Metric::RequestToProcessing,
        Metric::PresentationInterval, Metric::AnimationUpdate, Metric::AnimationUpdateCpu,
        Metric::TotalCpuAnimating, Metric::TotalCpuIdle, Metric::FrameIntervalAnimating,
        Metric::FrameIntervalIdle, Metric::Update, Metric::Acquire,
        Metric::View, Metric::ViewCpu, Metric::Commit, Metric::CommitCpu,
        Metric::Layout, Metric::LayoutCpu, Metric::Text, Metric::TextCpu,
        Metric::Paint, Metric::PaintCpu, Metric::Apply, Metric::ApplyCpu,
        Metric::RenderPrepare, Metric::Encode, Metric::GpuSubmit, Metric::PresentPath, Metric::GpuRenderPass, Metric::GpuExecution,
    ];
    let all_frames: Vec<_> = snapshot.windows.iter().flat_map(|window| window.frames.iter().copied()).collect();
    let aggregates: serde_json::Map<String, serde_json::Value> = metrics.into_iter()
        .map(|metric| (metric.name().to_owned(), statistics_json(statistics_for(metric, &all_frames))))
        .collect();
    let window_aggregates: serde_json::Map<String, serde_json::Value> = snapshot.windows.iter().map(|window| {
        let stats: serde_json::Map<String, serde_json::Value> = window.statistics.iter()
            .map(|stat| (stat.metric.name().to_owned(), statistics_json(*stat))).collect();
        (window.window_id.value().to_string(), serde_json::Value::Object(stats))
    }).collect();
    let window_invalidation_statistics: serde_json::Map<String, serde_json::Value> = snapshot.windows.iter().map(|window| {
        let stats = &window.invalidation_statistics;
        let causes: Vec<_> = stats.causes.iter().map(|cause| serde_json::json!({
            "reason": cause.reason.name(), "requests": cause.requests, "frames": cause.frames,
            "requests_per_second": cause.requests_per_second,
        })).collect();
        (window.window_id.value().to_string(), serde_json::json!({
            "total_requests": stats.total_requests, "coalesced_requests": stats.coalesced_requests,
            "layout_requests": stats.layout_requests, "paint_requests": stats.paint_requests,
            "external_surface_requests": stats.external_surface_requests,
            "redraw_requests_per_second": stats.redraw_requests_per_second,
            "frames_with_active_tracks": stats.frames_with_active_tracks,
            "frames_without_active_tracks": stats.frames_without_active_tracks,
            "requests_on_frames_with_active_tracks": stats.requests_on_frames_with_active_tracks,
            "requests_on_frames_without_active_tracks": stats.requests_on_frames_without_active_tracks,
            "rendered_frames_per_second_during_animation": stats.rendered_frames_per_second_during_animation,
            "causes": causes,
        }))
    }).collect();
    serde_json::json!({
        "schema_version": 4,
        "metadata": {
            "captured_at": capture_time(),
            "build_revision": snapshot.build_revision,
            "os": std::env::consts::OS,
            "rendering_backend": snapshot.rendering_backend,
            "retained_frame_bytes": snapshot.retained_frame_bytes,
            "frame_record_slot_bytes": std::mem::size_of::<Option<FrameRecord>>(),
        },
        "frames": frames,
        "aggregates": aggregates,
        "window_aggregates": window_aggregates,
        "window_invalidation_statistics": window_invalidation_statistics,
        "gpu_resources": {
            "scope": "shared_wgpu_device",
            "gpu_timing_supported": snapshot.gpu_timing_supported,
            "gpu_execution_timing_supported": snapshot.gpu_execution_timing_supported,
            "supported": snapshot.gpu_resources.supported,
            "estimated_bytes_supported": snapshot.gpu_resources.estimated_bytes_supported,
            "memory_allocation_count_supported": snapshot.gpu_resources.memory_allocation_count_supported,
            "gpu_diagnostics_enabled": snapshot.gpu_diagnostics_enabled,
            "current": resource_counts_json(snapshot.gpu_resources.current),
            "peak": resource_counts_json(snapshot.gpu_resources.peak),
            "sampled_allocations": sampled_allocations.flatten(),
            "sampled_releases": sampled_releases.flatten(),
            "sample_count": snapshot.gpu_resources.sample_count,
        },
        "limitations": [
            "GPU command-buffer timing is available only when encoder timestamp writes are supported and a bounded slot completes; it spans the Elaris frame command buffer, not queue work submitted separately. GPU render-pass timing includes Elaris passes and imported surfaces drawn through them, and cannot separate those workloads.",
            "GPU resource counts and estimated bytes are shared-device backend counters. Sampled allocation/release totals are net changes between frame samples and can miss churn within a sample interval.",
            "Backend tracked bytes are not physical GPU memory residency and exclude externally owned Ladybird surface allocations.",
            "Actual display presentation timestamps are unavailable unless a platform feedback source is active.",
            "CPU budget overruns compare CPU frame time with the display refresh interval and are not missed presentation deadlines.",
            "A presentation target is a requested display time; late feedback does not prove a visibly dropped frame.",
            "Animation update time measures animation track sampling and excludes subsequent layout and paint work.",
            "Animation redraw requests are associated with a source only when that frame has exactly one active or changing source; this association is temporal, not proof of causation.",
            "Redraw request causes are classified at host request boundaries; unclassified internal callers remain explicit as unclassified.",
        ],
    })
}

fn capture_time() -> String {
    let now = crate::time::system_now().duration_since(crate::time::UNIX_EPOCH).unwrap_or_default();
    let unix_seconds = now.as_secs() as i64;
    let days = unix_seconds.div_euclid(86_400);
    let day_seconds = unix_seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let hour = day_seconds / 3_600;
    let minute = day_seconds % 3_600 / 60;
    let second = day_seconds % 60;
    let millis = now.subsec_millis();
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn statistics_json(stat: MetricStatistics) -> serde_json::Value {
    serde_json::json!({
        "sample_count": stat.sample_count, "mean": stat.mean_ms, "median": stat.median_ms,
        "min": stat.minimum_ms, "max": stat.maximum_ms, "p95": stat.p95_ms, "p99": stat.p99_ms,
    })
}

/// Exact bytes reserved for one window's ring-buffer slots (excluding map metadata).
pub const fn frame_record_size_bytes() -> usize { std::mem::size_of::<Option<FrameRecord>>() * FRAME_CAPACITY }

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
