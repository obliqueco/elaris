#[cfg(test)]
use crate::compose::Compositor;
use crate::runtime::{Runtime, RuntimeCore};

/// Whether a compositor draws motion of its own (`Compositor::animating`): its window never
/// rests, and a due timer draws.
#[cfg(test)]
pub(in crate::window) fn composing<S: 'static>(comp: Option<&dyn Compositor<S>>) -> bool {
    comp.is_some_and(|c| c.animating())
}

/// What an idle window's last frame drew. A timer that wakes the window builds a frame before
/// taking a drawable; when it would draw these same pixels, nothing is acquired or presented.
/// A compositor's frame lets the window rest but never counts as the same: it may draw
/// differently from the same instances.
pub(crate) struct Presented {
    instances: Vec<crate::render::Instance>,
    surfaces: Vec<crate::native_surface::SurfaceStamp>,
    materials: MaterialsShown,
    clear: [f32; 4],
    size: (u32, u32),
    format: wgpu::TextureFormat,
    srgb: bool,
    scale: f32,
    transparent: bool,
    composed: bool,
    atlas_rasterized: u64,
    atlas_resets: u64,
}

/// What the platform's material layers were last given. The lists beside `draws` and the modes
/// are compared too: each can change while `draws` stays the same.
#[derive(Default)]
struct MaterialsShown {
    draws: Vec<crate::system_material::MaterialDraw>,
    wayland_blurs: Vec<crate::system_material::WaylandMaterialBlur>,
    #[cfg(any(test, all(target_os = "windows", feature = "windows-system-material")))]
    windows_draws: Vec<crate::system_material::MaterialDraw>,
    /// An element with a material is mounted, whether or not it draws.
    mounted: bool,
    modes: [bool; 3],
}

impl MaterialsShown {
    fn clear(&mut self) {
        self.draws.clear();
        self.wayland_blurs.clear();
        #[cfg(any(test, all(target_os = "windows", feature = "windows-system-material")))]
        self.windows_draws.clear();
    }

    fn record(&mut self, rt: &RuntimeCore) {
        self.clear();
        self.draws.extend_from_slice(rt.paint.materials());
        self.wayland_blurs.extend_from_slice(rt.paint.wayland_material_blurs());
        #[cfg(any(test, all(target_os = "windows", feature = "windows-system-material")))]
        self.windows_draws.extend_from_slice(rt.paint.windows_material_draws());
        self.mounted = rt.paint.has_materials();
        self.modes = rt.paint.material_modes();
    }

    fn same(&self, rt: &RuntimeCore) -> bool {
        #[cfg(any(test, all(target_os = "windows", feature = "windows-system-material")))]
        if self.windows_draws != rt.paint.windows_material_draws() {
            return false;
        }
        self.modes == rt.paint.material_modes()
            && self.mounted == rt.paint.has_materials()
            && self.draws == rt.paint.materials()
            && self.wayland_blurs == rt.paint.wayland_material_blurs()
    }
}

impl Presented {
    /// After a frame: whether the window goes idle, and the frame it rests on until anything
    /// asks for another. `moving`: motion, a compositor or a window frame in flight; `next_tick`:
    /// the running display link's next tick; `rests`: the window may rest on this frame (shown,
    /// and no trace counting frames). A frame that left work for the next one doesn't settle:
    /// a compositor may update or invalidate the state while it draws.
    #[cfg(test)]
    #[inline(always)]
    pub(in crate::window) fn settle<S: 'static>(this: &mut Option<Self>, rt: &Runtime<S>, config: &wgpu::SurfaceConfiguration,
        moving: bool, next_tick: Option<crate::time::Instant>, rests: bool, composed: bool) -> bool {
        Self::settle_core(this, rt.core(), config, moving, next_tick, rests, composed)
    }

    pub(crate) fn settle_core(this: &mut Option<Self>, rt: &RuntimeCore, config: &wgpu::SurfaceConfiguration,
        moving: bool, next_tick: Option<crate::time::Instant>, rests: bool, composed: bool) -> bool {
        // A viewport that moved this frame (a trackpad's deltas, its momentum) isn't idle: idling
        // stops the display link, and each delta's frame would wait for it to start again.
        let idle = !(moving || rt.a11y_scroll_active() || rt.stale() || rt.live_pending() || rt.text.async_fallbacks_ready() || rt.host.window_frame.is_some()
            || rt.has_pending_frame_captures()
            || rt.has_pending_subtree_captures()
            || super::pacing::timer_wants_frame_core(rt, next_tick));
        if idle && rests { Self::record_core(this, rt, config, composed) } else { *this = None }
        idle
    }

    #[cfg_attr(not(test), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn record<S: 'static>(this: &mut Option<Self>, rt: &Runtime<S>, config: &wgpu::SurfaceConfiguration, composed: bool) {
        Self::record_core(this, rt.core(), config, composed);
    }

    pub(crate) fn record_core(this: &mut Option<Self>, rt: &RuntimeCore, config: &wgpu::SurfaceConfiguration, composed: bool) {
        let (clear, size, srgb, scale, transparent) = (rt.clear_color(), (config.width, config.height), rt.srgb_blend(), rt.env.scale, rt.transparent);
        let (atlas_rasterized, atlas_resets) = (rt.text.atlas.rasterized(), rt.text.atlas.resets());
        let p = this.get_or_insert_with(|| Self {
            instances: Vec::new(), surfaces: Vec::new(), materials: MaterialsShown::default(), clear, size, format: config.format, srgb, scale, transparent, composed,
            atlas_rasterized, atlas_resets,
        });
        p.surfaces.clear();
        if composed {
            p.instances.clear();
            p.materials.clear();
        } else {
            p.instances.clone_from(&rt.instances);
            p.surfaces.extend(rt.surfaces.iter().map(crate::native_surface::SurfaceDraw::stamp));
            p.materials.record(rt);
        }
        (p.clear, p.size, p.format, p.srgb, p.scale, p.transparent, p.composed, p.atlas_rasterized, p.atlas_resets) =
            (clear, size, config.format, srgb, scale, transparent, composed, atlas_rasterized, atlas_resets);
    }

    /// Whether a timer frame `rt` built before taking a drawable can go without one: nothing
    /// moves or waits, no timer wants the display link's next tick (`next_tick`), and it draws
    /// what this frame did.
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline(always)]
    pub(crate) fn unchanged<S: 'static>(&self, rt: &Runtime<S>, config: &wgpu::SurfaceConfiguration, animating: bool,
        next_tick: Option<crate::time::Instant>) -> bool {
        self.unchanged_core(rt.core(), config, animating, next_tick)
    }

    pub(crate) fn unchanged_core(&self, rt: &RuntimeCore, config: &wgpu::SurfaceConfiguration, animating: bool,
        next_tick: Option<crate::time::Instant>) -> bool {
        #[cfg(target_os = "macos")]
        if rt.has_embedded_views() { return false; }
        !animating && !rt.has_pending_input() && !rt.live_pending() && !rt.text.async_fallbacks_ready() && rt.host.window_frame.is_none()
            && !rt.has_pending_frame_captures()
            && !rt.has_pending_subtree_captures()
            && !super::pacing::timer_wants_frame_core(rt, next_tick) && self.same_core(rt, config)
    }

    /// Whether `rt`'s built frame draws what this one did: the same instances, `SurfaceDraw`
    /// stamps and native materials into the same surface, with no glyph or image upload waiting,
    /// and no compositor drawing outside them.
    #[cfg(test)]
    #[inline(always)]
    pub(in crate::window) fn same<S: 'static>(&self, rt: &Runtime<S>, config: &wgpu::SurfaceConfiguration) -> bool {
        self.same_core(rt.core(), config)
    }

    fn same_core(&self, rt: &RuntimeCore, config: &wgpu::SurfaceConfiguration) -> bool {
        let atlas = &rt.text.atlas;
        !self.composed && self.size == (config.width, config.height) && self.format == config.format && self.srgb == rt.srgb_blend()
            && self.scale == rt.env.scale && self.clear == rt.clear_color() && self.transparent == rt.transparent
            && self.materials.same(rt)
            && self.surfaces.len() == rt.surfaces.len()
            && self.surfaces.iter().zip(&rt.surfaces).all(|(shown, draw)| *shown == draw.stamp())
            && self.atlas_rasterized == atlas.rasterized() && self.atlas_resets == atlas.resets()
            && atlas.dirty.is_none() && atlas.pages.iter().all(|p| p.dirty.is_none()) && !atlas.has_pending_fills()
            && rt.images.pages.iter().all(|p| p.dirty.is_none())
            && bytemuck::cast_slice::<_, u8>(&self.instances) == bytemuck::cast_slice::<_, u8>(&rt.instances)
    }
}

/// Last presented native-surface stamps retained independently from the idle-frame cache.
#[cfg(any(feature = "frame-profile", test))]
#[derive(Default)]
pub(crate) struct ExternalSurfaceHistory {
    surfaces: Vec<crate::native_surface::SurfaceStamp>,
    recording_generation: Option<u64>,
    has_baseline: bool,
    composed: bool,
}

#[cfg(any(feature = "frame-profile", test))]
impl ExternalSurfaceHistory {
    /// Starts a clean comparison interval when runtime capture starts, resumes, or clears.
    pub(crate) fn set_recording_generation(&mut self, generation: u64) {
        if self.recording_generation == Some(generation) { return; }
        self.recording_generation = Some(generation);
        self.surfaces.clear();
        self.has_baseline = false;
        self.composed = false;
    }

    /// Number of native surfaces whose picture advanced since the previous presented frame.
    pub(crate) fn changed(&self, current: &[crate::native_surface::SurfaceDraw]) -> u32 {
        if !self.has_baseline || self.composed { return 0; }
        changed_external_surface_count(&self.surfaces, current)
    }

    /// Updates the baseline after a presented frame, retaining vector capacity between frames.
    pub(crate) fn record(&mut self, current: &[crate::native_surface::SurfaceDraw], composed: bool) {
        self.surfaces.clear();
        if !composed {
            self.surfaces.extend(current.iter().map(crate::native_surface::SurfaceDraw::stamp));
        }
        self.has_baseline = !composed;
        self.composed = composed;
    }
}

#[cfg(any(feature = "frame-profile", test))]
fn changed_external_surface_count(
    previous: &[crate::native_surface::SurfaceStamp],
    current: &[crate::native_surface::SurfaceDraw],
) -> u32 {
    previous.iter().enumerate().fold(0_u32, |count, (index, before)| {
        if previous[..index].iter().any(|earlier| earlier.same_surface(*before)) { return count; }
        let advanced = current.iter().any(|draw| before.content_changed(draw.stamp()));
        count.saturating_add(u32::from(advanced))
    })
}

#[cfg(test)]
#[path = "presented_tests.rs"]
mod tests;
