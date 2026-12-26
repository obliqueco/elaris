#[cfg(not(target_arch = "wasm32"))]
pub(super) mod completion;
#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
mod frame;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod frame_tests;
mod importer;

pub use importer::ImportedSurface;
pub use importer::SurfaceImporter;

use super::*;
use elaris_ui_core::Blend;
#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
use importer::Imported;

/// The video pass's shader; on Windows its DX12 bytecode ships precompiled (`dxbc.rs`).
#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
pub(super) const WGSL: &str = include_str!("video.wgsl");

#[cfg(all(target_arch = "wasm32", not(feature = "web-video")))]
#[doc(hidden)]
pub struct Building(std::convert::Infallible);

/// Standalone pipeline, also used by Rune's renderer. Uninhabited on `wasm32` when the
/// `web-video` feature is disabled, so `Option<SurfaceRenderer>` is zero-sized and `video.wgsl`
/// is omitted from size-constrained web builds.
#[cfg(all(target_arch = "wasm32", not(feature = "web-video")))]
pub struct SurfaceRenderer(std::convert::Infallible);

#[cfg(all(target_arch = "wasm32", not(feature = "web-video")))]
impl SurfaceRenderer {
    pub fn new(_: &wgpu::Device, _: wgpu::TextureFormat) -> Self {
        panic!("native surfaces are unsupported on web")
    }
    #[doc(hidden)]
    pub fn build(_: &wgpu::Device, _: wgpu::TextureFormat, _: Box<dyn FnOnce() + Send>) -> Building {
        panic!("native surfaces are unsupported on web")
    }
    #[doc(hidden)]
    pub fn finish(_: &wgpu::Device, _: &Building) -> Option<Self> {
        None
    }
    pub fn set_srgb_blend(&mut self, _: bool) {
        match self.0 {}
    }
    pub fn srgb_blend(&self) -> bool {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn set_staging(&mut self, _: elaris_ui_staging::Staging) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn add_format(&mut self, _: &wgpu::Device, _: wgpu::TextureFormat) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn add_plus_lighter(&mut self, _: &wgpu::Device, _: wgpu::TextureFormat) {
        match self.0 {}
    }
    pub fn surface_texture(&mut self, _: &wgpu::Queue, _: &NativeSurface) -> Result<Option<ImportedSurface>, String> {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn adopt_importer(&mut self, _: SurfaceImporter) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn note_frame_submitted(&self) {
        match self.0 {}
    }
    pub fn prepare(&mut self, _: &wgpu::Device, _: &wgpu::Queue, _: &[SurfaceDraw], _: (u32, u32)) {
        match self.0 {}
    }
    pub fn len(&self) -> usize {
        match self.0 {}
    }
    pub fn is_empty(&self) -> bool {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn draws_nothing(&self) -> bool {
        match self.0 {}
    }
    pub fn timestamp_writes(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn draw_main(&self, _: &mut wgpu::RenderPass<'_>, _: usize, _: wgpu::TextureFormat, _: Blend) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn draw_isolated(&self, _: &mut wgpu::RenderPass<'_>, _: usize, _: wgpu::TextureFormat, _: Blend) {
        match self.0 {}
    }
    pub fn before_instance(&self, _: usize) -> u32 {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn target(&self, _: &wgpu::Queue, _: usize, _: [f32; 4]) {
        match self.0 {}
    }
    pub fn draw(&self, _: &mut wgpu::RenderPass<'_>, _: usize) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn draw_format(&self, _: &mut wgpu::RenderPass<'_>, _: usize, _: wgpu::TextureFormat) {
        match self.0 {}
    }
    #[doc(hidden)]
    pub fn draw_blended(&self, _: &mut wgpu::RenderPass<'_>, _: usize, _: wgpu::TextureFormat, _: Blend) {
        match self.0 {}
    }
    pub fn submit(&self, _: &wgpu::Queue, _: wgpu::CommandEncoder) -> wgpu::SubmissionIndex {
        match self.0 {}
    }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
fn blend_state(blend: Blend) -> wgpu::BlendState {
    match blend {
        Blend::SourceOver => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        Blend::PlusLighter => {
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            wgpu::BlendState { color: add, alpha: add }
        }
    }
}

/// A renderer whose pipeline compiles on a thread of its own (`SurfaceRenderer::build`),
/// or synchronously on `wasm32` where OS threads are unavailable.
#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
#[doc(hidden)]
pub struct Building {
    format: wgpu::TextureFormat,
    #[cfg(not(target_arch = "wasm32"))]
    layout: wgpu::BindGroupLayout,
    /// The compiled pipeline, once sent; None when the thread couldn't start.
    #[cfg(not(target_arch = "wasm32"))]
    built: Option<std::sync::mpsc::Receiver<wgpu::RenderPipeline>>,
    /// The punch pipeline (`SurfaceRenderer::set_punched`), compiled next on the same thread;
    /// the renderer takes the receiver.
    #[cfg(not(target_arch = "wasm32"))]
    punch: std::sync::Mutex<Option<std::sync::mpsc::Receiver<wgpu::RenderPipeline>>>,
}

#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
struct Prepared {
    drawn: std::sync::atomic::AtomicBool,
    before: u32,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    /// Last uniform bytes uploaded to `uniform` and the `Staging::lost()` generation at upload
    /// time, so identical frames skip redundant GPU writes while staying coherent with
    /// `SurfaceRenderer::target` viewport updates and dropped staging encoders.
    uniform_cache: std::sync::Mutex<frame::UniformCache>,
    imported: Arc<Imported>,
    surface: NativeSurface,
    /// Bind groups this draw made for other textures/filters, newest last: a decoder cycles a
    /// few, so a new picture in one it drew before binds with no allocation.
    binds: Vec<([wgpu::Texture; 2], ImageFilter, wgpu::BindGroup)>,
    /// Its place is punched out of the window's pixels, for the clip's own layer underneath.
    punch: bool,
    /// It was drawn inside an isolated layer, where a punch can't reach the window.
    isolated: std::sync::atomic::AtomicBool,
    /// A layer of the app's shows its content (`NativeSurface::set_layer`): unless punched, it
    /// draws nothing.
    layered: bool,
}

/// Clears a video's place by its coverage, colour and alpha alike: the window's pixels there go
/// transparent and the clip's own layer underneath shows (`video::windows::layer`).
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const PUNCH: wgpu::BlendState = wgpu::BlendState { color: CLEAR, alpha: CLEAR };
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const CLEAR: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::Zero,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

// Metal has a small limit on live counter sample buffers. Keep one query set and lease
// disjoint pairs until their deferred resolve/readback completes, rather than allocating
// a query set for every queued frame. Timing may be omitted; rendering never waits.
#[cfg(not(target_arch = "wasm32"))]
const TIMING_SLOTS: u32 = 8;
/// Separately available asynchronous timestamps for one GPU command buffer and render pass.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct GpuTimingResult {
    /// GPU time between frame command-buffer timestamps, when encoder timestamp writes exist.
    pub command_buffer: Option<std::time::Duration>,
    /// GPU time between the main Elaris render-pass timestamps.
    pub render_pass: Option<std::time::Duration>,
}

/// Timestamp capabilities that the active device actually enabled.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct GpuTimingCapabilities {
    /// Whether render-pass timestamp writes are available.
    pub render_pass: bool,
    /// Whether command-buffer timestamp writes are available.
    pub command_buffer: bool,
}

/// Reusable GPU buffers for one deferred timestamp resolve + readback pair.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct TimingBuffers {
    pub(super) resolve: wgpu::Buffer,
    pub(super) readback: wgpu::Buffer,
}

#[cfg(not(target_arch = "wasm32"))]
struct TimingPool {
    queries: wgpu::QuerySet,
    query_stride: u32,
    command_buffer_timestamps: bool,
    free: std::sync::Mutex<Vec<u32>>,
    /// Pooled `(resolve, readback)` pairs, lazily allocated and capped at `TIMING_SLOTS`.
    buffers: std::sync::Mutex<Vec<TimingBuffers>>,
    #[cfg(test)]
    allocated_buffers: std::sync::atomic::AtomicUsize,
}
#[cfg(not(target_arch = "wasm32"))]
impl TimingPool {
    fn take(self: &Arc<Self>) -> Option<Arc<TimingSlot>> {
        self.free
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop()
            .map(|start| Arc::new(TimingSlot { pool: self.clone(), start }))
    }

    /// Acquires a pooled `(resolve, readback)` buffer pair of at least `size` bytes, creating
    /// fresh buffers only when none in the pool fits.
    fn acquire_buffers(&self, device: &wgpu::Device, size: u64) -> TimingBuffers {
        let pooled = {
            let mut free = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
            free.iter()
                .rposition(|b| b.resolve.size() >= size && b.readback.size() >= size)
                .map(|i| free.swap_remove(i))
        };
        if let Some(buffers) = pooled {
            return buffers;
        }
        #[cfg(test)]
        self.allocated_buffers.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video timestamps"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video timestamp readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        TimingBuffers { resolve, readback }
    }

    /// Returns an unmapped, GPU-idle buffer pair to the pool, dropping overflow outside the lock.
    fn recycle_buffers(&self, buffers: TimingBuffers) {
        let overflow = {
            let mut free = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
            if free.len() < TIMING_SLOTS as usize {
                free.push(buffers);
                None
            } else {
                Some(buffers)
            }
        };
        drop(overflow);
    }
}
#[cfg(not(target_arch = "wasm32"))]
struct TimingSlot {
    pool: Arc<TimingPool>,
    start: u32,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for TimingSlot {
    fn drop(&mut self) {
        self.pool.free.lock().unwrap_or_else(|e| e.into_inner()).push(self.start);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn create_timing_pool(device: &wgpu::Device) -> Option<Arc<TimingPool>> {
    device.features().contains(wgpu::Features::TIMESTAMP_QUERY).then(|| {
        let command_buffer_timestamps = device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
        let query_stride = if command_buffer_timestamps { 4 } else { 2 };
        Arc::new(TimingPool {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("native frame timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: TIMING_SLOTS * query_stride,
            }),
            query_stride,
            command_buffer_timestamps,
            free: std::sync::Mutex::new((0..TIMING_SLOTS).map(|i| i * query_stride).collect()),
            buffers: std::sync::Mutex::new(Vec::new()),
            #[cfg(test)]
            allocated_buffers: std::sync::atomic::AtomicUsize::new(0),
        })
    })
}

/// Bounded asynchronous GPU timestamps for a renderer pass without constructing video pipelines.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct GpuTimestampTimer {
    device: wgpu::Device,
    pool: Arc<TimingPool>,
    completion: completion::CompletionWorker,
    resolves: Arc<completion::Parked<completion::Resolve>>,
    timing_queue: std::sync::OnceLock<Arc<wgpu::Queue>>,
}

/// One leased timestamp pair. It releases its pool slot when the asynchronous readback completes.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub struct GpuTimestampFrame {
    slot: Arc<TimingSlot>,
    render_pass_written: std::sync::atomic::AtomicBool,
    command_buffer_started: std::sync::atomic::AtomicBool,
}

#[cfg(not(target_arch = "wasm32"))]
impl GpuTimestampTimer {
    /// Creates a query pool only on devices that support native timestamp queries.
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        let pool = create_timing_pool(device)?;
        let resolves = Arc::new(completion::Parked::default());
        Some(Self {
            device: device.clone(),
            pool,
            completion: completion::CompletionWorker::spawn(device.clone(), resolves.clone()),
            resolves,
            timing_queue: std::sync::OnceLock::new(),
        })
    }

    /// Reports the timing modes the device can provide.
    pub fn capabilities(&self) -> GpuTimingCapabilities {
        GpuTimingCapabilities { render_pass: true, command_buffer: self.pool.command_buffer_timestamps }
    }

    /// Leases one of the bounded query pairs. A saturated pool omits this frame's measurement.
    pub fn begin_frame(&self) -> Option<GpuTimestampFrame> {
        self.pool.take().map(|slot| GpuTimestampFrame {
            slot,
            render_pass_written: std::sync::atomic::AtomicBool::new(false),
            command_buffer_started: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Writes the beginning of the measured GPU command-buffer span when supported.
    pub fn write_command_buffer_start(&self, encoder: &mut wgpu::CommandEncoder, frame: &GpuTimestampFrame) {
        if frame.slot.pool.command_buffer_timestamps {
            encoder.write_timestamp(&frame.slot.pool.queries, frame.slot.start + 2);
            frame.command_buffer_started.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    /// Timestamp writes to attach to the measured render pass.
    pub fn timestamp_writes<'a>(&self, frame: &'a GpuTimestampFrame) -> wgpu::RenderPassTimestampWrites<'a> {
        frame.render_pass_written.store(true, std::sync::atomic::Ordering::Release);
        wgpu::RenderPassTimestampWrites {
            query_set: &frame.slot.pool.queries,
            beginning_of_pass_write_index: Some(frame.slot.start),
            end_of_pass_write_index: Some(frame.slot.start + 1),
        }
    }

    /// Submits a command buffer and resolves its timestamp pair asynchronously without waiting.
    pub fn submit_profiled(
        &self,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        frame: GpuTimestampFrame,
        complete: impl FnOnce(GpuTimingResult) + Send + 'static,
    ) -> wgpu::SubmissionIndex {
        let render_pass_written = frame.render_pass_written.load(std::sync::atomic::Ordering::Acquire);
        let command_buffer_started = frame.command_buffer_started.load(std::sync::atomic::Ordering::Acquire);
        if !render_pass_written && !command_buffer_started {
            complete(GpuTimingResult::default());
            return queue.submit([encoder.finish()]);
        }

        if command_buffer_started {
            if !render_pass_written {
                // Resolve a fully initialized query range even on command buffers without a draw pass.
                encoder.write_timestamp(&frame.slot.pool.queries, frame.slot.start);
                encoder.write_timestamp(&frame.slot.pool.queries, frame.slot.start + 1);
            }
            encoder.write_timestamp(&frame.slot.pool.queries, frame.slot.start + 3);
        }

        let seconds_per_tick = queue.get_timestamp_period() as f64 * 1e-9;
        let slot = frame.slot;
        let query_count = if command_buffer_started { slot.pool.query_stride } else { 2 };
        let copied_bytes = u64::from(query_count) * 8;
        let device = self.device.clone();
        let queue_weak = Arc::downgrade(self.timing_queue.get_or_init(|| Arc::new(queue.clone())));
        let completion = self.completion.waker();
        let resolves = self.resolves.clone();
        encoder.on_submitted_work_done(move || {
            if queue_weak.strong_count() == 0 {
                complete(GpuTimingResult::default());
                return;
            }
            let buffers = slot.pool.acquire_buffers(&device, copied_bytes);
            let mut resolve = device.create_command_encoder(&Default::default());
            resolve.resolve_query_set(&slot.pool.queries, slot.start..slot.start + query_count, &buffers.resolve, 0);
            resolve.copy_buffer_to_buffer(&buffers.resolve, 0, &buffers.readback, 0, copied_bytes);
            let readback = buffers.readback.clone();
            resolve.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |status| {
                let times = status.as_ref().ok().and_then(|_| buffers.readback.slice(..).get_mapped_range().ok());
                let render_pass = render_pass_written
                    .then(|| times.as_deref().and_then(|bytes| duration_from_timestamps(bytes, 0, 1, seconds_per_tick)))
                    .flatten();
                let command_buffer = command_buffer_started
                    .then(|| times.as_deref().and_then(|bytes| duration_from_timestamps(bytes, 2, 3, seconds_per_tick)))
                    .flatten();
                drop(times);
                if status.is_ok() {
                    buffers.readback.unmap();
                    slot.pool.recycle_buffers(buffers);
                } else {
                    drop(buffers);
                }
                complete(GpuTimingResult { command_buffer, render_pass });
                drop(slot);
            });
            resolves.park((queue_weak, resolve.finish()));
            resolves.submit();
            completion.wake();
        });
        let submission = queue.submit([encoder.finish()]);
        self.completion.wake();
        submission
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn duration_from_timestamps(
    bytes: &[u8],
    start_index: usize,
    end_index: usize,
    seconds_per_tick: f64,
) -> Option<std::time::Duration> {
    let (start, end) = timestamp_pair(bytes, start_index, end_index)?;
    std::time::Duration::try_from_secs_f64((end - start) as f64 * seconds_per_tick).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn timestamp_pair(bytes: &[u8], start_index: usize, end_index: usize) -> Option<(u64, u64)> {
    let read = |index: usize| {
        let offset = index.checked_mul(8)?;
        Some(u64::from_le_bytes(bytes.get(offset..offset + 8)?.try_into().ok()?))
    };
    let start = read(start_index)?;
    let end = read(end_index)?;
    if end < start || end == 0 {
        return None;
    }
    Some((start, end))
}

/// Standalone pipeline, also used by Rune's renderer. A frame must be submitted through `submit`
/// for timing notifications; texture lifetimes are safe even with ordinary wgpu submission.
#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
pub struct SurfaceRenderer {
    /// The queue timestamp resolves go to, held here so their callbacks hold it weakly.
    #[cfg(not(target_arch = "wasm32"))]
    timing_queue: std::sync::OnceLock<Arc<wgpu::Queue>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) completion: completion::CompletionWorker,
    /// Timestamp resolves a completion callback couldn't submit yet (`completion::Parked`).
    #[cfg(not(target_arch = "wasm32"))]
    resolves: Arc<completion::Parked<completion::Resolve>>,
    #[cfg(not(target_arch = "wasm32"))]
    device: wgpu::Device,
    #[cfg(not(target_arch = "wasm32"))]
    timing_pool: Option<Arc<TimingPool>>,
    #[cfg(not(target_arch = "wasm32"))]
    queries: Option<Arc<TimingSlot>>,
    #[cfg(not(target_arch = "wasm32"))]
    queries_used: std::sync::atomic::AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    render_pass_written: std::sync::atomic::AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    command_buffer_started: std::sync::atomic::AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    timing_requested: bool,
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    extra: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    additive: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sampler_nearest: wgpu::Sampler,
    importer: SurfaceImporter,
    draws: Vec<Prepared>,
    /// Surfaces whose place is punched out (by key), and the pipeline that does it: the video's
    /// coverage, opacity and clip, writing `dst * (1 - coverage)` to colour and alpha alike.
    punched: Vec<usize>,
    punch: Option<wgpu::RenderPipeline>,
    #[cfg(not(target_arch = "wasm32"))]
    punch_building: Option<std::sync::mpsc::Receiver<wgpu::RenderPipeline>>,
    srgb_blend: bool,
    /// The owning `Renderer`'s uploads, when it has one; queue writes otherwise.
    staging: Option<elaris_ui_staging::Staging>,
    #[cfg(test)]
    uniform_writes: std::sync::atomic::AtomicUsize,
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for SurfaceRenderer {
    fn drop(&mut self) {
        // Release the queue before joining so any in-flight completion callback won't submit
        // another timestamp resolve to a renderer that is going away.
        self.timing_queue.take();
        self.completion.stop();
    }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
impl SurfaceRenderer {
    /// Creates a native surface renderer targeting `format`.
    ///
    /// Blending defaults to sRGB-encoded (`srgb_blend() == true`) for 8-bit non-sRGB targets
    /// (`Rgba8Unorm` and `Bgra8Unorm`), and to linear light (`srgb_blend() == false`) for
    /// `*Srgb` (`Rgba8UnormSrgb`, `Bgra8UnormSrgb`) and floating-point HDR (`Rgba16Float`)
    /// targets. Override with [`Self::set_srgb_blend`].
    ///
    /// ```no_run
    /// # fn demo(device: &wgpu::Device) {
    /// use elaris_ui_media::native_surface::SurfaceRenderer;
    ///
    /// let srgb = SurfaceRenderer::new(device, wgpu::TextureFormat::Rgba8Unorm);
    /// assert!(srgb.srgb_blend());
    /// let linear = SurfaceRenderer::new(device, wgpu::TextureFormat::Rgba8UnormSrgb);
    /// assert!(!linear.srgb_blend());
    /// # }
    /// ```
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = Self::bind_layout(device);
        let pipeline = Self::pipeline(device, &layout, format, Blend::SourceOver);
        Self::with_pipeline(device, format, layout, pipeline)
    }

    /// Starts compiling the renderer's pipeline on a thread of its own, and runs `done` once
    /// it's ready, and again once the punch pipeline is (`punch_pending`). The shader compiler
    /// takes hundreds of milliseconds (FXC on Windows), which on the UI thread froze a window's input and held the first picture back.
    #[doc(hidden)]
    pub fn build(device: &wgpu::Device, format: wgpu::TextureFormat, done: Box<dyn Fn() + Send>) -> Building {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = device;
            done();
            Building { format }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let layout = Self::bind_layout(device);
            let (sender, built) = std::sync::mpsc::sync_channel(1);
            let (punch_sender, punch) = std::sync::mpsc::sync_channel(1);
            let (device_for, layout_for) = (device.clone(), layout.clone());
            let spawned = std::thread::Builder::new().name("rune-video-pipeline".into()).spawn(move || {
                sender.send(Self::pipeline(&device_for, &layout_for, format, Blend::SourceOver)).ok();
                done();
                // A layer under the UI (a Windows clip's, a macOS or Wayland surface's) needs the punch; it
                // compiles once the pictures can show.
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                {
                    punch_sender.send(Self::pipeline_with(&device_for, &layout_for, format, PUNCH)).ok();
                    done();
                }
                #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
                drop(punch_sender);
            });
            let ok = spawned.is_ok();
            Building { format, layout, built: ok.then_some(built), punch: std::sync::Mutex::new(ok.then_some(punch)) }
        }
    }

    /// The renderer `building` made, once its pipeline is ready; a build whose thread couldn't
    /// start compiles here.
    #[doc(hidden)]
    pub fn finish(device: &wgpu::Device, building: &Building) -> Option<Self> {
        #[cfg(target_arch = "wasm32")]
        {
            Some(Self::new(device, building.format))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let pipeline = match &building.built {
                Some(built) => built.try_recv().ok()?,
                None => Self::pipeline(device, &building.layout, building.format, Blend::SourceOver),
            };
            let mut renderer = Self::with_pipeline(device, building.format, building.layout.clone(), pipeline);
            // The punch arrives on this later.
            renderer.punch_building = crate::lock::lock(&building.punch).take();
            Some(renderer)
        }
    }

    fn with_pipeline(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        layout: wgpu::BindGroupLayout,
        pipeline: wgpu::RenderPipeline,
    ) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let timing_pool = create_timing_pool(device);
        #[cfg(not(target_arch = "wasm32"))]
        let resolves = Arc::new(completion::Parked::default());
        #[cfg(not(target_arch = "wasm32"))]
        let completion = completion::CompletionWorker::spawn(device.clone(), resolves.clone());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            timing_queue: std::sync::OnceLock::new(),
            #[cfg(not(target_arch = "wasm32"))]
            completion,
            #[cfg(not(target_arch = "wasm32"))]
            resolves,
            #[cfg(not(target_arch = "wasm32"))]
            device: device.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            timing_pool,
            #[cfg(not(target_arch = "wasm32"))]
            queries: None,
            #[cfg(not(target_arch = "wasm32"))]
            queries_used: std::sync::atomic::AtomicBool::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            render_pass_written: std::sync::atomic::AtomicBool::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            command_buffer_started: std::sync::atomic::AtomicBool::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            timing_requested: false,
            pipeline,
            format,
            extra: Vec::new(),
            additive: None,
            layout,
            sampler,
            sampler_nearest,
            importer: SurfaceImporter::new(device),
            draws: Vec::new(),
            punched: Vec::new(),
            punch: None,
            #[cfg(not(target_arch = "wasm32"))]
            punch_building: None,
            srgb_blend: matches!(format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm),
            staging: None,
            #[cfg(test)]
            uniform_writes: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        })
    }

    /// Overrides whether video frames are output in sRGB-encoded space for blending (`true` by
    /// default for `Rgba8Unorm` and `Bgra8Unorm`; `false` by default for `*Srgb` and
    /// floating-point targets).
    ///
    /// ```no_run
    /// # fn demo(device: &wgpu::Device) {
    /// use elaris_ui_media::native_surface::SurfaceRenderer;
    ///
    /// let mut renderer = SurfaceRenderer::new(device, wgpu::TextureFormat::Rgba8UnormSrgb);
    /// renderer.set_srgb_blend(false);
    /// assert!(!renderer.srgb_blend());
    /// # }
    /// ```
    pub fn set_srgb_blend(&mut self, enabled: bool) {
        self.srgb_blend = enabled;
    }

    /// True when video frames are output in sRGB-encoded space for non-sRGB targets; false when
    /// output in linear light for `*Srgb` or floating-point targets.
    pub fn srgb_blend(&self) -> bool {
        self.srgb_blend
    }

    #[doc(hidden)]
    pub fn set_staging(&mut self, staging: elaris_ui_staging::Staging) {
        self.staging = Some(staging);
        for p in &mut self.draws {
            p.uniform_cache.get_mut().unwrap_or_else(|e| e.into_inner()).invalidate();
        }
    }

    fn pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        blend: Blend,
    ) -> wgpu::RenderPipeline {
        Self::pipeline_with(device, layout, format, blend_state(blend))
    }

    fn pipeline_with(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        blend: wgpu::BlendState,
    ) -> wgpu::RenderPipeline {
        #[cfg(target_os = "windows")]
        if let Some(pipeline) = super::dxbc::pipeline(device, |vertex, fragment| {
            Self::make_pipeline(device, layout, format, blend, vertex, fragment)
        }) {
            return pipeline;
        }
        Self::wgsl_pipeline(device, layout, format, blend)
    }

    fn wgsl_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        blend: wgpu::BlendState,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        Self::make_pipeline(device, layout, format, blend, &shader, &shader)
    }

    /// The pipeline from WGSL whatever the precompiled bytecode is, for `regen_dxbc` and its
    /// freshness test, which take the HLSL wgpu logs while it compiles.
    #[cfg(target_os = "windows")]
    #[doc(hidden)]
    pub fn compile_wgsl_now(device: &wgpu::Device, format: wgpu::TextureFormat) {
        let layout = Self::bind_layout(device);
        drop(Self::wgsl_pipeline(device, &layout, format, blend_state(Blend::SourceOver)));
    }

    fn make_pipeline(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        blend: wgpu::BlendState,
        vertex: &wgpu::ShaderModule,
        fragment: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("video"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: vertex,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: fragment,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    #[doc(hidden)]
    pub fn add_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if format != self.format && !self.extra.iter().any(|(f, _)| *f == format) {
            self.extra.push((format, Self::pipeline(device, &self.layout, format, Blend::SourceOver)));
        }
    }

    #[doc(hidden)]
    pub fn add_plus_lighter(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.additive.as_ref().is_none_or(|(f, _)| *f != format) {
            self.additive = Some((format, Self::pipeline(device, &self.layout, format, Blend::PlusLighter)));
        }
    }

    /// Imports `surface`'s current frame onto this renderer's GPU device, sharing the
    /// per-device texture cache with [`Self::prepare`].
    ///
    /// Returns `Ok(None)` when `surface` holds no frame, `Ok(Some(_))` with the imported GPU
    /// texture plane(s) and colour/orientation metadata, or `Err` on import failure.
    pub fn surface_texture(
        &mut self,
        queue: &wgpu::Queue,
        surface: &NativeSurface,
    ) -> Result<Option<ImportedSurface>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.importer.import_with(queue, surface, Some(&self.completion))
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.importer.import_with(queue, surface)
        }
    }

    /// Transfers an existing per-device [`SurfaceImporter`] (from a compositor that sampled a
    /// surface before any `El::native_surface` built this renderer) so both paths share one cache.
    #[doc(hidden)]
    pub fn adopt_importer(
        &mut self,
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut importer: SurfaceImporter,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        importer.stop_own_completion();
        self.importer = importer;
    }

    /// Advances the importer's frame generation after a plain submission that bypassed [`Self::submit`].
    #[doc(hidden)]
    pub fn note_frame_submitted(&self) {
        self.importer.note_frame_submitted();
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn live_planes(&self) -> usize {
        self.importer.live_planes()
    }

    #[cfg(test)]
    pub(super) fn kept_bind_counts(&self) -> Vec<usize> {
        self.draws.iter().map(|d| d.binds.len()).collect()
    }

    #[cfg(all(test, target_os = "windows"))]
    pub(super) fn windows_importer(&self) -> Option<&windows::Importer> {
        self.importer.windows_importer()
    }

    #[cfg(test)]
    pub(super) fn byte_slots(&self) -> usize {
        self.importer.byte_slots()
    }

    #[cfg(test)]
    pub(super) fn cached_import_count(&self) -> usize {
        self.importer.cached_len()
    }

    #[cfg(test)]
    pub(super) fn uniform_writes(&self) -> usize {
        self.uniform_writes.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn timing_buffer_allocations(&self) -> usize {
        self.timing_pool.as_ref().map_or(0, |p| p.allocated_buffers.load(std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn pooled_timing_buffers(&self) -> usize {
        self.timing_pool.as_ref().map_or(0, |p| p.buffers.lock().unwrap_or_else(|e| e.into_inner()).len())
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[doc(hidden)]
    /// Punches these surfaces' places out of the window's pixels from the next `prepare` on,
    /// once the punch pipeline has compiled (`punch_ready`).
    pub fn set_punched(&mut self, keys: Vec<usize>) {
        self.punched = keys;
    }

    /// The punch pipeline has compiled. A renderer made without `build` starts compiling it here,
    /// on a thread of its own as `build` does.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[doc(hidden)]
    pub fn punch_ready(&mut self) -> bool {
        if self.punch.is_some() {
            return true;
        }
        if self.punch_building.is_none() {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let (device, layout, format) = (self.device.clone(), self.layout.clone(), self.format);
            let spawned = std::thread::Builder::new()
                .name("rune-video-punch".into())
                .spawn(move || drop(sender.send(Self::pipeline_with(&device, &layout, format, PUNCH))));
            if spawned.is_err() {
                return false;
            }
            self.punch_building = Some(receiver);
        }
        if let Some(p) = self.punch_building.as_ref().and_then(|b| b.try_recv().ok()) {
            self.punch = Some(p);
            self.punch_building = None;
        }
        self.punch.is_some()
    }

    /// The punch pipeline is still compiling, so a layer under the window may be covered by the
    /// frame just drawn.
    #[cfg(not(target_arch = "wasm32"))]
    #[doc(hidden)]
    pub fn punch_pending(&self) -> bool {
        self.punch_building.is_some()
    }
}

pub(super) fn descriptor(width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("video plane"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }
}

#[cfg(any(not(target_arch = "wasm32"), feature = "web-video"))]
fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}
