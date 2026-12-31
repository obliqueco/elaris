use super::super::*;
use super::completion::{CompletionWorker, Parked};
use std::collections::HashMap;
use std::sync::Weak;
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum tracked frames queued in `pending_submit` when a standalone `SurfaceImporter` user
/// never calls `SurfaceImporter::submit`, preventing unbounded retention.
#[cfg(any(target_os = "windows", target_os = "linux"))]
const MAX_PENDING_SUBMIT: usize = 64;

pub(crate) struct Imported {
    pub(super) frame: Arc<Frame>,
    pub(super) textures: [wgpu::Texture; 2],
    /// Whether `textures` come from a bounded pool or decoder ring that may be returned again,
    /// so caching their bind group in `Prepared::binds` avoids per-frame reallocation without
    /// retaining one-shot textures.
    pub(super) reusable: bool,
    /// Keeps a pooled copy target reserved while this `Imported` is live (in `cache`,
    /// `Prepared`, `ImportedSurface`, or an in-flight submission callback).
    pub(super) _lease: Option<Arc<()>>,
}

/// A [`NativeSurface`]'s current frame imported onto a `wgpu::Device` as GPU texture plane(s).
///
/// Cloning is cheap (reference-counted). Holding an `ImportedSurface` keeps any underlying
/// platform mapping or pooled copy slot reserved; when obtained through Rune's compositor
/// (`Frame::surface_texture`, `Renderer::surface_texture`, or [`SurfaceRenderer::surface_texture`]),
/// Rune also retains pooled slots until the frame's GPU submission completes.
#[derive(Clone)]
pub struct ImportedSurface {
    imported: Arc<Imported>,
    mirrored: bool,
    revision: u64,
}

impl std::fmt::Debug for ImportedSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedSurface")
            .field("frame_id", &self.frame_id())
            .field("revision", &self.revision)
            .field("size", &self.size())
            .field("format", &self.format())
            .field("color", &self.color())
            .field("orient", &self.orient())
            .field("mirrored", &self.mirrored)
            .field("planes", &self.planes().len())
            .finish()
    }
}

impl ImportedSurface {
    /// The imported GPU texture plane(s):
    /// - [`Format::Bgra`]: 1 RGB plane (`Bgra8Unorm`).
    /// - [`Format::Nv12Video`] / [`Format::Nv12Full`]: 2 planes: plane 0 is luma (`R8Unorm`,
    ///   `size()`) and plane 1 is interleaved chroma (`Rg8Unorm`, half width and height).
    pub fn planes(&self) -> &[wgpu::Texture] {
        match self.imported.frame.format {
            Format::Bgra => &self.imported.textures[..1],
            Format::Nv12Video | Format::Nv12Full => &self.imported.textures[..2],
        }
    }

    /// Plane 0: the sole RGB texture for [`Format::Bgra`], or the `R8Unorm` luma (Y)
    /// plane for NV12 formats.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.imported.textures[0]
    }

    /// Plane 1: the `Rg8Unorm` interleaved chroma (CbCr) plane for NV12 formats, or `None` for
    /// [`Format::Bgra`].
    pub fn chroma(&self) -> Option<&wgpu::Texture> {
        match self.imported.frame.format {
            Format::Bgra => None,
            Format::Nv12Video | Format::Nv12Full => Some(&self.imported.textures[1]),
        }
    }

    /// Buffer dimensions `[width, height]` in pixels, before applying [`Self::orient`].
    pub fn size(&self) -> [u32; 2] {
        self.imported.frame.size
    }

    /// Upright dimensions `[width, height]` in pixels after applying [`Self::orient`].
    pub fn upright_size(&self) -> [u32; 2] {
        self.imported.frame.orient.upright(self.imported.frame.size)
    }

    /// Pixel format and range of the imported plane(s).
    pub fn format(&self) -> Format {
        self.imported.frame.format
    }

    /// YCbCr matrix and transfer function for converting the plane(s) to RGB.
    pub fn color(&self) -> ColorInfo {
        self.imported.frame.color
    }

    /// Orientation matrix mapping centred upright coordinates to centred buffer coordinates.
    pub fn orient(&self) -> Orient {
        self.imported.frame.orient
    }

    /// Whether [`NativeSurface::set_mirrored`] requests a horizontal flip when sampling.
    pub fn mirrored(&self) -> bool {
        self.mirrored
    }

    /// Producer-supplied `frame_id` from the push call that published this frame.
    pub fn frame_id(&self) -> u64 {
        self.imported.frame.id
    }

    /// Monotonic revision of the surface's visible state (frame identity and mirror flag).
    /// Changes on every push, clear, or mirror toggle even if a producer reuses `frame_id`.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

struct CachedImport {
    imported: Arc<Imported>,
    /// True while direct [`SurfaceImporter::import`] calls are keeping this entry alive.
    direct: bool,
    /// `frame_gen` when direct [`SurfaceImporter::import`] last touched this entry.
    last_direct_gen: u64,
}

/// Per-device importer and cache turning [`NativeSurface`] frames into `wgpu::Texture` planes.
///
/// One `SurfaceImporter` belongs to one `wgpu::Device` (`Frame::device_key()` in a compositor).
/// Drop and recreate it on device loss (`Compositor::release_gpu`). Inside a Rune compositor,
/// prefer `Frame::surface_texture` or `Renderer::surface_texture`, which reuse Rune's per-device
/// importer and automatically tie pooled copy leases and decoder fences to `Renderer::submit`.
pub struct SurfaceImporter {
    device: wgpu::Device,
    max_texture_dimension_2d: u32,
    cache: HashMap<usize, CachedImport>,
    byte_pools: HashMap<usize, BytePool>,
    frame_gen: AtomicU64,
    last_prune_gen: u64,
    pending_submit: Mutex<Vec<Arc<Imported>>>,
    completion: Mutex<Option<CompletionWorker>>,
    #[cfg(target_os = "macos")]
    macos: Option<macos::Importer>,
    #[cfg(target_os = "windows")]
    windows: Option<windows::Importer>,
    #[cfg(target_os = "linux")]
    linux: Option<linux::Importer>,
}

impl Drop for SurfaceImporter {
    fn drop(&mut self) {
        if let Some(worker) = self.completion.get_mut().unwrap_or_else(|e| e.into_inner()).as_mut() {
            worker.stop();
        }
        #[cfg(target_os = "linux")]
        if let Some(dmabuf) = &mut self.linux {
            dmabuf.stop();
        }
    }
}

impl SurfaceImporter {
    /// Creates a lazy per-device importer bound to `device`. No platform caches or GPU resources
    /// are allocated until the first frame is imported.
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            device: device.clone(),
            max_texture_dimension_2d: device.limits().max_texture_dimension_2d,
            cache: HashMap::new(),
            byte_pools: HashMap::new(),
            frame_gen: AtomicU64::new(0),
            last_prune_gen: 0,
            pending_submit: Mutex::new(Vec::new()),
            completion: Mutex::new(None),
            #[cfg(target_os = "macos")]
            macos: None,
            #[cfg(target_os = "windows")]
            windows: None,
            #[cfg(target_os = "linux")]
            linux: None,
        }
    }

    /// Imports `surface`'s current frame onto this importer's device, reusing cached textures
    /// when the frame has not changed.
    ///
    /// Returns `Ok(None)` when `surface` has no frame, `Ok(Some(_))` with the imported plane
    /// texture(s) and metadata, or `Err` if importing failed (also stored on
    /// [`NativeSurface::last_error`]).
    ///
    /// Samples the surface's already-pushed frame mailbox; it does not pull a
    /// [`Player`](crate::Player)-backed surface.
    pub fn import(&mut self, queue: &wgpu::Queue, surface: &NativeSurface) -> Result<Option<ImportedSurface>, String> {
        self.import_with(queue, surface, None)
    }

    /// Drops all cached frame textures and releases cached platform handles and copy pools.
    pub fn clear(&mut self) {
        self.cache.clear();
        self.byte_pools.clear();
        self.pending_submit.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = self.finish_prepare(None, None);
    }

    /// Submits `encoder` on `queue`, retaining any pooled copy leases until GPU completion,
    /// signaling Windows hardware-decoder release fences, and advancing the frame generation so
    /// surfaces that are no longer sampled are evicted on the next import.
    ///
    /// For macOS `PixelBuffer` and portable `ByteFrame` surfaces, textures are self-retaining and
    /// plain `Queue::submit` is also safe.
    pub fn submit(&self, queue: &wgpu::Queue, encoder: wgpu::CommandEncoder) -> wgpu::SubmissionIndex {
        let in_flight = self.take_pending_submit();
        self.submit_in_flight(queue, encoder, in_flight, None)
    }

    /// Evicts cached entries for surfaces that were not sampled during the last submitted frame.
    #[doc(hidden)]
    pub fn prune_stale(&mut self) {
        self.prune_stale_with(None);
    }

    /// Advances the frame generation after a plain submission that bypassed [`Self::submit`].
    #[doc(hidden)]
    pub fn note_frame_submitted(&self) {
        self.advance_gen();
    }

    /// True when at least one direct-imported frame requires [`Self::submit`] to retain a pooled
    /// copy lease or release a hardware-decoder fence.
    #[doc(hidden)]
    pub fn has_pending_submit(&self) -> bool {
        !self.pending_submit.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub(super) fn import_with(
        &mut self,
        queue: &wgpu::Queue,
        surface: &NativeSurface,
        completion: Option<&CompletionWorker>,
    ) -> Result<Option<ImportedSurface>, String> {
        self.prune_stale_with(completion);

        let key = surface.key();
        let Some((frame, mirrored, revision)) = surface.latest_snapshot() else {
            if self.cache.remove(&key).is_some() {
                let _ = self.finish_prepare(Some(queue), completion);
            }
            return Ok(None);
        };

        let current_gen = *self.frame_gen.get_mut();
        if let Some(entry) = self.cache.get_mut(&key)
            && Arc::ptr_eq(&entry.imported.frame, &frame)
        {
            entry.direct = true;
            entry.last_direct_gen = current_gen;
            let imported = entry.imported.clone();
            self.record_pending(&imported);
            return Ok(Some(ImportedSurface { imported, mirrored, revision }));
        }

        match self.import_frame(queue, key, frame, false) {
            Ok(imported) => {
                let imported = Arc::new(imported);
                self.cache.insert(
                    key,
                    CachedImport { imported: imported.clone(), direct: true, last_direct_gen: current_gen },
                );
                surface.set_error(None);
                self.flush_macos();
                self.record_pending(&imported);
                Ok(Some(ImportedSurface { imported, mirrored, revision }))
            }
            Err(e) => {
                surface.set_error(Some(e.clone()));
                if self.cache.remove(&key).is_some() {
                    let _ = self.finish_prepare(Some(queue), completion);
                }
                Err(e)
            }
        }
    }

    pub(super) fn prepare_retain(&mut self, draws: &[SurfaceDraw]) {
        let current_gen = *self.frame_gen.get_mut();
        self.last_prune_gen = current_gen;
        self.cache.retain(|key, entry| {
            if entry.direct && entry.last_direct_gen.saturating_add(1) < current_gen {
                entry.direct = false;
            }
            entry.direct || draws.iter().any(|d| d.surface.key() == *key)
        });
        self.forget_gone_bytes();
    }

    pub(super) fn import_for_draw(
        &mut self,
        queue: &wgpu::Queue,
        surface: &NativeSurface,
        frame: Arc<Frame>,
    ) -> Result<Arc<Imported>, String> {
        let key = surface.key();
        if let Some(entry) = self.cache.get(&key)
            && Arc::ptr_eq(&entry.imported.frame, &frame)
        {
            return Ok(entry.imported.clone());
        }
        let prev = self.cache.get(&key).map(|e| (e.direct, e.last_direct_gen));
        match self.import_frame(queue, key, frame, true) {
            Ok(imported) => {
                let imported = Arc::new(imported);
                let (direct, last_direct_gen) = prev.unwrap_or((false, 0));
                self.cache.insert(key, CachedImport { imported: imported.clone(), direct, last_direct_gen });
                surface.set_error(None);
                Ok(imported)
            }
            Err(e) => {
                surface.set_error(Some(e.clone()));
                self.cache.remove(&key);
                Err(e)
            }
        }
    }

    pub(super) fn remove_for_draw(&mut self, key: usize) {
        self.cache.remove(&key);
    }

    pub(super) fn finish_prepare(
        &mut self,
        queue: Option<&wgpu::Queue>,
        completion: Option<&CompletionWorker>,
    ) -> Vec<(usize, String)> {
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        let _ = queue;
        self.forget_gone_bytes();
        #[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(unused_mut))]
        let mut wake = false;
        #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
        let mut signal_errors = Vec::new();
        #[cfg(target_os = "windows")]
        if let Some(shared) = &mut self.windows {
            let is_live =
                |key| self.cache.get(&key).is_some_and(|v| matches!(v.imported.frame.source, Source::Shared(_)));
            match queue {
                Some(queue) => {
                    let (needs_wake, errors) = shared.finish_batch(Some(queue), is_live);
                    wake |= needs_wake;
                    signal_errors = errors;
                }
                None => {
                    wake |= shared.forget_gone(is_live);
                }
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(dmabuf) = &mut self.linux {
            if let Some(queue) = queue {
                dmabuf.flush_batch(queue);
            }
            if dmabuf.forget_gone(|key| {
                self.cache.get(&key).is_some_and(|v| matches!(v.imported.frame.source, Source::Dmabuf(_)))
            }) {
                wake = true;
            }
        }
        self.flush_macos();
        if wake {
            self.wake_completion(completion);
        }
        signal_errors
    }

    /// Submits `encoder`, keeping the pooled textures behind `leases` and direct imports reserved
    /// until the GPU is done with them. Only leases move into the callback, which must be `Send`.
    #[cfg(test)]
    pub(super) fn submit_leased(
        &self,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
        mut leases: Vec<Arc<()>>,
    ) -> wgpu::SubmissionIndex {
        leases.extend(self.take_pending_submit().iter().filter_map(|imported| imported._lease.clone()));
        if !leases.is_empty() {
            encoder.on_submitted_work_done(move || drop(leases));
        }
        self.advance_gen();
        queue.submit([encoder.finish()])
    }

    pub(super) fn take_pending_submit(&self) -> Vec<Arc<Imported>> {
        std::mem::take(&mut *self.pending_submit.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn advance_gen(&self) {
        self.frame_gen.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn submit_in_flight(
        &self,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
        in_flight: Vec<Arc<Imported>>,
        completion: Option<&CompletionWorker>,
    ) -> wgpu::SubmissionIndex {
        self.advance_gen();
        if in_flight.is_empty() {
            return queue.submit([encoder.finish()]);
        }
        #[cfg(target_os = "windows")]
        let decoded: Vec<(Arc<windows::DecodedPlanes>, u64)> = in_flight
            .iter()
            .filter_map(|imp| match &imp.frame.source {
                Source::Decoded(planes, value) => Some((planes.clone(), *value)),
                _ => None,
            })
            .collect();
        encoder.on_submitted_work_done(move || drop(in_flight));
        let index = queue.submit([encoder.finish()]);
        #[cfg(target_os = "windows")]
        for (planes, value) in decoded {
            windows::release_decoded(queue, &planes, value);
        }
        self.wake_completion(completion);
        index
    }

    pub(super) fn stop_own_completion(&mut self) {
        if let Some(mut worker) = self.completion.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            worker.stop();
        }
    }

    fn prune_stale_with(&mut self, completion: Option<&CompletionWorker>) {
        let current_gen = *self.frame_gen.get_mut();
        if current_gen == self.last_prune_gen {
            return;
        }
        self.last_prune_gen = current_gen;
        let before = self.cache.len();
        self.cache.retain(|_, entry| !entry.direct || entry.last_direct_gen.saturating_add(1) >= current_gen);
        if self.cache.len() < before {
            let _ = self.finish_prepare(None, completion);
        }
    }

    /// Drops the byte textures of surfaces that are gone or now send another kind of frame.
    fn forget_gone_bytes(&mut self) {
        let cache = &self.cache;
        self.byte_pools
            .retain(|key, _| cache.get(key).is_some_and(|v| matches!(v.imported.frame.source, Source::Bytes(_))));
    }

    /// Drops the byte textures no frame uses, for a window at rest.
    pub(super) fn rest(&mut self) {
        for pool in self.byte_pools.values_mut() {
            pool.slots.retain(|slot| slot.in_use.strong_count() > 0);
        }
    }

    pub(super) fn flush_macos(&self) {
        #[cfg(target_os = "macos")]
        if let Some(i) = &self.macos {
            i.flush();
        }
    }

    fn record_pending(&self, imported: &Arc<Imported>) {
        if !needs_submit_tracking(imported) {
            return;
        }
        let mut pending = self.pending_submit.lock().unwrap_or_else(|e| e.into_inner());
        if pending.iter().any(|existing| Arc::ptr_eq(&existing.frame, &imported.frame)) {
            return;
        }
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        if pending.len() >= MAX_PENDING_SUBMIT {
            pending.remove(0);
        }
        pending.push(imported.clone());
    }

    fn wake_completion(&self, external: Option<&CompletionWorker>) {
        if let Some(worker) = external {
            worker.wake();
            return;
        }
        let mut slot = self.completion.lock().unwrap_or_else(|e| e.into_inner());
        let worker =
            slot.get_or_insert_with(|| CompletionWorker::spawn(self.device.clone(), Arc::new(Parked::default())));
        worker.wake();
    }

    fn import_frame(
        &mut self,
        queue: &wgpu::Queue,
        surface: usize,
        frame: Arc<Frame>,
        batch: bool,
    ) -> Result<Imported, String> {
        let device = &self.device;
        let max_dim = self.max_texture_dimension_2d;
        let (textures, reusable, lease) = match &frame.source {
            // Checks the size itself, so every failure reaches the producer.
            #[cfg(target_os = "linux")]
            Source::Dmabuf(d) => {
                let (textures, reusable) = linux::import(&mut self.linux, device, queue, surface, d, max_dim, batch)?;
                (textures, reusable, None)
            }
            _ if frame.size.iter().any(|v| *v > max_dim) => {
                return Err("video dimensions exceed this GPU device's texture limit".into());
            }
            Source::Bytes(b) | Source::Preview(b) => {
                // A preview shows once, so it takes no pool slot.
                let (textures, lease) = if batch && matches!(frame.source, Source::Bytes(_)) {
                    acquire_bytes(self.byte_pools.entry(surface).or_default(), device, b)
                } else {
                    (byte_textures(device, b), None)
                };
                let first = &b.planes[0];
                write_plane(queue, &textures[0], first);
                if b.format != Format::Bgra {
                    write_plane(queue, &textures[1], &b.planes[1]);
                }
                let reusable = lease.is_some();
                (textures, reusable, lease)
            }
            #[cfg(target_os = "macos")]
            Source::PixelBuffer(b) => {
                if self.macos.is_none() {
                    self.macos = Some(macos::Importer::new(device)?);
                }
                let textures =
                    objc2::rc::autoreleasepool(|_| self.macos.as_ref().unwrap().import(b, frame.format, frame.size))?;
                (textures, false, None)
            }
            #[cfg(target_os = "windows")]
            Source::Shared(t) => {
                if self.windows.is_none() {
                    self.windows = Some(windows::Importer::new(device)?);
                }
                let importer = self.windows.as_mut().unwrap();
                let (textures, lease) = if batch {
                    importer.import_batched(queue, surface, t)?
                } else {
                    importer.import(queue, surface, t)?
                };
                let reusable = lease.is_some();
                (textures, reusable, lease)
            }
            #[cfg(target_os = "windows")]
            Source::Decoded(planes, value) => {
                if self.windows.is_none() {
                    self.windows = Some(windows::Importer::new(device)?);
                }
                (self.windows.as_mut().unwrap().import_decoded(queue, planes, *value)?, true, None)
            }
        };
        Ok(Imported { frame, textures, reusable, _lease: lease })
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn live_planes(&self) -> usize {
        self.macos.as_ref().map_or(0, |i| i.live_planes.load(Ordering::SeqCst))
    }

    #[cfg(all(test, target_os = "windows"))]
    pub(crate) fn windows_importer(&self) -> Option<&windows::Importer> {
        self.windows.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn byte_slots(&self) -> usize {
        self.byte_pools.values().map(|pool| pool.slots.len()).sum()
    }

    #[cfg(test)]
    pub(crate) fn cached_len(&self) -> usize {
        self.cache.len()
    }
}

// Windows and Linux add per-source guards below; macOS alone reduces to the lease check.
#[cfg_attr(target_os = "macos", allow(clippy::needless_bool))]
fn needs_submit_tracking(imported: &Imported) -> bool {
    if imported._lease.is_some() {
        return true;
    }
    #[cfg(target_os = "windows")]
    if matches!(imported.frame.source, Source::Decoded(..)) {
        return true;
    }
    #[cfg(target_os = "linux")]
    if matches!(imported.frame.source, Source::Dmabuf(..)) {
        return true;
    }
    false
}

/// Textures kept per surface for frames pushed as bytes: one on show, one being prepared and one
/// the GPU still reads.
const BYTE_SLOTS: usize = 3;

struct ByteSlot {
    textures: [wgpu::Texture; 2],
    /// Gone once no frame uses `textures`: neither a live [`Imported`] nor one the GPU still draws.
    in_use: Weak<()>,
}

/// The textures one surface's byte frames are uploaded into, in turn.
#[derive(Default)]
struct BytePool {
    shape: Option<([u32; 2], Format)>,
    slots: Vec<ByteSlot>,
}

/// Textures for `frame` that no other frame uses, with the lease that keeps them from being
/// written again. No lease when every slot is taken: those textures serve this frame only.
fn acquire_bytes(
    pool: &mut BytePool,
    device: &wgpu::Device,
    frame: &ByteFrame,
) -> ([wgpu::Texture; 2], Option<Arc<()>>) {
    let shape = Some(([frame.width, frame.height], frame.format));
    if pool.shape != shape {
        pool.shape = shape;
        pool.slots.clear();
    }
    let lease = Arc::new(());
    if let Some(slot) = pool.slots.iter_mut().find(|slot| slot.in_use.strong_count() == 0) {
        slot.in_use = Arc::downgrade(&lease);
        return (slot.textures.clone(), Some(lease));
    }
    let textures = byte_textures(device, frame);
    if pool.slots.len() == BYTE_SLOTS {
        return (textures, None);
    }
    pool.slots.push(ByteSlot { textures: textures.clone(), in_use: Arc::downgrade(&lease) });
    (textures, Some(lease))
}

fn byte_textures(device: &wgpu::Device, frame: &ByteFrame) -> [wgpu::Texture; 2] {
    let create = |width, height, format| {
        let mut desc = super::descriptor(width, height, format);
        desc.usage |= wgpu::TextureUsages::COPY_DST;
        device.create_texture(&desc)
    };
    let (width, height) = (frame.width, frame.height);
    if frame.format == Format::Bgra {
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let texture = create(width, height, format);
        [texture.clone(), texture]
    } else {
        [
            create(width, height, wgpu::TextureFormat::R8Unorm),
            create(width / 2, height / 2, wgpu::TextureFormat::Rg8Unorm),
        ]
    }
}

fn write_plane(queue: &wgpu::Queue, texture: &wgpu::Texture, bytes: &[u8]) {
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * texture.format().block_copy_size(None).unwrap()),
            rows_per_image: None,
        },
        texture.size(),
    );
}

#[cfg(test)]
mod tests {
    use super::super::super::gpu_tests::Gpu;
    use super::*;

    #[test]
    fn a_leased_submission_reserves_its_textures_until_the_gpu_is_done() {
        let Some(gpu) = Gpu::headless_wgpu() else { return };
        for sampled_directly in [false, true] {
            let mut importer = SurfaceImporter::new(&gpu.device);
            let surface = NativeSurface::new();
            let pixels = ByteFrame {
                width: 4,
                height: 4,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [vec![255; 64], Vec::new()],
            };
            surface.push_bytes(pixels, 1).unwrap();
            let (frame, ..) = surface.latest_snapshot().unwrap();
            let drawn = importer.import_for_draw(&gpu.queue, &surface, frame).unwrap();
            let mut leases = Vec::new();
            if sampled_directly {
                importer.import(&gpu.queue, &surface).unwrap().unwrap();
                assert!(importer.has_pending_submit());
            } else {
                leases.extend(drawn._lease.clone());
            }
            drop(drawn);
            importer.submit_leased(&gpu.queue, gpu.device.create_command_encoder(&Default::default()), leases);
            assert!(!importer.has_pending_submit());

            importer.cache.clear();
            let slot = importer.byte_pools[&surface.key()].slots[0].in_use.clone();
            assert_eq!(slot.strong_count(), 1, "the submission still reads the texture");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert_eq!(slot.strong_count(), 0, "the texture can be written again");
        }
    }
}
