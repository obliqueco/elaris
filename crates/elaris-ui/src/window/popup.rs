//! Owned surfaces for anchored panels. Each panel draws from the owner's live
//! tree after its frame submits. Only pointer coordinates cross the boundary.
mod desktop;
#[cfg(target_os = "linux")]
mod wayland;

use super::{host::Host, surface};
#[cfg(target_os = "linux")]
use super::driver_bridge::DriverBridge;
use crate::render::{Gpu, Renderer};
use crate::runtime::{RuntimeCore, SubtreeCapture};
use std::sync::Arc;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

#[derive(Default)]
pub(super) struct Popups {
    panels: Vec<Panel>,
    owner: Option<WindowId>,
    pub(super) dirty: bool,
    pub(super) moved: bool,
    failed: bool,
    minimized: bool,
    pending_leave: Option<WindowEvent>,
    #[cfg(target_os = "linux")]
    touches: Vec<(crate::NodeId, winit::event::Touch)>,
    exclude: bool,
    scratch: crate::runtime::CaptureScratch,
}

struct Panel {
    content: Content,
    // Drop the GPU surface before releasing its native handles.
    surface: wgpu::Surface<'static>,
    window: Native,
    config: wgpu::SurfaceConfiguration,
    alpha: Option<crate::render::surface_alpha::AlphaSurface>,
    target: wgpu::TextureFormat,
    rect: [i32; 4],
}

#[derive(PartialEq)]
enum Content {
    Element { id: crate::NodeId, passive: bool },
    Tooltip(usize),
}

enum Native {
    Desktop(Arc<Window>),
    #[cfg(target_os = "linux")]
    Wayland(Box<wayland::Wayland>),
}

impl Panel {
    fn protect(&self, exclude: bool) -> bool {
        match &self.window {
            Native::Desktop(window) => desktop::protect(window, exclude),
            #[cfg(target_os = "linux")]
            Native::Wayland(_) => true,
        }
    }

    fn owns(&self, id: WindowId) -> bool {
        matches!(&self.window, Native::Desktop(w) if w.id() == id)
    }

    fn new(event_loop: &ActiveEventLoop, owner: &Arc<Window>, gpu: &Gpu, content: Content, rect: [i32; 4], wayland: bool, srgb: bool) -> Option<Self> {
        let passive = matches!(content, Content::Tooltip(_) | Content::Element { passive: true, .. });
        let (window, surface) = if wayland {
            #[cfg(target_os = "linux")]
            {
                let panel = wayland::Wayland::new(owner, passive)?;
                // SAFETY: Panel owns the child and its owner until after surface drops.
                #[allow(unsafe_code)]
                let surface = unsafe {
                    let target = wgpu::SurfaceTargetUnsafe::from_display_and_window(&panel, &panel).ok()?;
                    gpu.instance.create_surface_unsafe(target).ok()?
                };
                (Native::Wayland(Box::new(panel)), surface)
            }
            #[cfg(not(target_os = "linux"))]
            return None;
        } else {
            let window = desktop::create(event_loop, owner, rect)?;
            if passive { window.set_cursor_hittest(false).ok()?; }
            let surface = gpu.instance.create_surface(window.clone()).ok()?;
            (Native::Desktop(window), surface)
        };
        let (mut config, alpha) = surface::surface_config(&surface, &gpu.adapter, (rect[2] as u32, rect[3] as u32), srgb, wayland)?;
        if let Some(mode) = alpha { config.alpha_mode = mode; }
        let target = surface::blend_target(config.format, srgb);
        let alpha = surface::alpha_pass(gpu, true, &config, target);
        Some(Self { content, surface, window, config, alpha, target, rect: [0; 4] })
    }

    fn place(&mut self, owner: &Window, rect: [i32; 4]) -> bool {
        match &mut self.window {
            Native::Desktop(window) => self.rect == [0; 4] || desktop::place(window, owner, rect),
            #[cfg(target_os = "linux")]
            Native::Wayland(window) => window.show(rect, owner.scale_factor()),
        }
    }

    fn draw(&mut self, owner: &Window, gpu: &Gpu, renderer: &mut Renderer, rt: &mut RuntimeCore,
            capture: &SubtreeCapture, rect: [i32; 4]) -> Option<()> {
        let first = self.rect == [0; 4];
        if first || self.rect[2..] != rect[2..] {
            (self.config.width, self.config.height) = capture.size;
            surface::configure_checked(&self.surface, gpu, &self.config).ok()?;
            if let Some(alpha) = &mut self.alpha { alpha.resize(&gpu.device, capture.size); }
        }
        #[cfg(target_os = "macos")]
        let _shown = crate::platform::macos::PresumeShown::new(&self.surface);
        use wgpu::CurrentSurfaceTexture as Frame;
        let frame = match self.surface.get_current_texture() {
            Frame::Success(f) | Frame::Suboptimal(f) => f,
            _ => return None,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.target), ..Default::default() });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.draw_subtree(&gpu.device, &gpu.queue, &mut rt.images, &mut rt.text.atlas, capture, self.target, self.alpha.as_ref().map_or(&view, |a| &a.view), &mut encoder);
        if let Some(alpha) = &self.alpha { alpha.draw(&mut encoder, &view); }
        renderer.submit(&gpu.queue, encoder);
        gpu.queue.present(frame);
        if first {
            match &self.window {
                Native::Desktop(window) => desktop::reveal(window, owner),
                #[cfg(target_os = "linux")]
                Native::Wayland(_) => (),
            }
        }
        self.rect = rect;
        Some(())
    }
}

fn translate(mut event: WindowEvent, [x,y,_,_]: [i32;4]) -> Option<WindowEvent> {
    let point = match &mut event {
        WindowEvent::CursorMoved { position, .. } => position,
        WindowEvent::Touch(t) => &mut t.location,
        WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. } |
        WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } => return Some(event),
        _ => return None,
    };
    point.x += f64::from(x);
    point.y += f64::from(y);
    Some(event)
}

impl Popups {
    pub(super) fn owns(&self, id: WindowId) -> bool {
        self.panels.iter().any(|p| p.owns(id))
    }

    // A crossing between surfaces arrives as leave followed by enter in one turn.
    pub(super) fn defer_leave(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorLeft { .. } if !self.panels.is_empty() => {
                self.pending_leave = Some(event.clone());
                return true;
            }
            WindowEvent::CursorEntered { .. } | WindowEvent::CursorMoved { .. } => self.pending_leave = None,
            _ => {}
        }
        false
    }

    pub(super) fn set_exclusion(&mut self, exclude: bool) {
        self.exclude = exclude;
        self.panels.retain(|p| p.protect(exclude));
        self.dirty = true;
    }

    #[cfg(target_os = "linux")]
    fn track_touch(&mut self, id: crate::NodeId, touch: winit::event::Touch) {
        use winit::event::TouchPhase;
        self.touches.retain(|(_, old)| old.id != touch.id);
        if matches!(touch.phase, TouchPhase::Started | TouchPhase::Moved) {
            self.touches.push((id, touch));
        }
    }

    // wl_touch no longer delivers up/cancel once the child surface is gone.
    #[cfg(target_os = "linux")]
    fn cancel_orphaned_touches(&mut self, mut deliver: impl FnMut(winit::event::Touch)) {
        self.touches.retain(|(id, touch)| {
            if self.panels.iter().any(|p| p.content == (Content::Element { id: *id, passive: false })) { return true; }
            deliver(winit::event::Touch { phase: winit::event::TouchPhase::Cancelled, ..*touch });
            false
        });
    }

    pub(super) fn clear_panels(&mut self, _app: &mut dyn super::host::WindowApp) {
        self.panels.clear();
        self.pending_leave = None;
        #[cfg(target_os = "linux")]
        self.cancel_orphaned_touches(|touch| _app.touch(&touch));
    }

    pub(super) fn reset(&mut self, app: &mut dyn super::host::WindowApp) {
        self.clear_panels(app);
        *self = Self::default();
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop, owner: &Arc<Window>, gpu: &Gpu,
             renderer: &mut Renderer, rt: &mut RuntimeCore, wayland: bool) -> Option<()> {
        if !self.dirty {
            for panel in &mut self.panels {
                if !panel.place(owner, panel.rect) { return None; }
            }
            return Some(());
        }
        let panels = rt.popup_panels().into_iter().map(|(id, rect, passive)| {
            (Content::Element { id, passive }, rect, None)
        });
        let tip = rt.popup_tooltips().into_iter().enumerate().map(|(slot, (rect, capture))| {
            (Content::Tooltip(slot), rect, Some(capture))
        });
        let mut old = std::mem::take(&mut self.panels);
        for (content, [x, y, _, _], tip) in panels.chain(tip) {
            let capture = match &content {
                Content::Tooltip(_) => tip?,
                Content::Element { id, .. } => rt.capture_popup(*id, &mut self.scratch).ok()?,
            };
            if capture.has_surfaces { return None; }
            let s = rt.window_scale();
            let rect = [(x*s).round() as i32, (y*s).round() as i32, capture.size.0 as i32, capture.size.1 as i32];
            let mut panel = if let Some(i) = old.iter().position(|p| p.content == content && p.target == surface::blend_target(p.config.format, capture.srgb_blend)) {
                old.remove(i)
            } else {
                let panel = Panel::new(event_loop, owner, gpu, content, rect, wayland, capture.srgb_blend)?;
                if self.exclude && !panel.protect(true) { return None; }
                panel
            };
            if (panel.rect != rect || self.moved) && !panel.place(owner, rect) { return None; }
            panel.draw(owner, gpu, renderer, rt, &capture, rect)?;
            self.scratch.recycle(capture);
            self.panels.push(panel);
        }
        Some(())
    }
}

impl Host {
    pub(in crate::window) fn popup_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.popups.minimized || matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::Touch(_))
            && self.win.as_ref().is_none_or(|w| w.is_minimized_native()) { return; }
        let Some(panel) = self.popups.panels.iter().find(|p| p.owns(id)) else { return };
        if let Some(event) = translate(event, panel.rect)
            && let Some(owner) = self.popups.owner {
            self.handle_window_event(event_loop, owner, event);
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn drain_popup_input(&mut self, event_loop: &ActiveEventLoop) {
        if self.wayland && let Some(owner) = self.popups.owner {
            let mut events = Vec::new();
            for panel in &mut self.popups.panels {
                if let Native::Wayland(w) = &mut panel.window
                    && let Content::Element { id, passive: false } = panel.content {
                    events.extend(w.poll().into_iter().filter_map(|e| translate(e, panel.rect).map(|event| (id, event))));
                }
            }
            for (id, event) in events {
                if self.popups.defer_leave(&event) { continue; }
                if let WindowEvent::Touch(touch) = event { self.popups.track_touch(id, touch); }
                self.handle_window_event(event_loop, owner, event);
            }
        }
    }

    pub(in crate::window) fn sync_popups(&mut self, event_loop: &ActiveEventLoop) {
        let Some(win) = self.win.as_ref().filter(|_| self.life.shown() && self.gpu.is_some()) else {
            self.popups.reset(&mut *self.app);
            self.app.rt_mut().set_popup_bounds(None);
            return;
        };
        let owner = win.window.clone();
        if self.popups.owner != Some(owner.id()) {
            #[cfg(target_os = "windows")]
            let policy = self.windows_window.effective_exclude_from_capture(self.exclude_from_capture);
            #[cfg(target_os = "macos")]
            let policy = self.exclude_from_capture.or(self.macos_window.exclude_from_capture);
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let policy = self.exclude_from_capture;
            self.popups.reset(&mut *self.app);
            self.popups.owner = Some(owner.id());
            self.popups.moved = true;
            self.popups.exclude = policy.unwrap_or(false);
        }
        if self.popups.minimized || !self.popups.panels.is_empty() || self.popups.dirty && !self.app.rt().paint.popup_rects.is_empty() {
            if win.is_minimized_native() {
                self.popups.clear_panels(&mut *self.app);
                self.popups.minimized = true;
                return;
            }
            if std::mem::take(&mut self.popups.minimized) {
                self.popups.moved = true;
                owner.request_redraw();
            }
        }
        if self.popups.failed {
            // Keep this interaction stable, then retry on the next popup. A transient
            // swapchain failure must not disable popups for the lifetime of the window.
            if !self.popups.dirty { return; }
            self.popups.dirty = false;
            let rt = self.app.rt_mut();
            if rt.help_tooltip().is_some() || rt.has_popup_anchor() { return; }
            self.popups.failed = false;
            self.popups.moved = true;
        }
        #[cfg(target_os = "linux")]
        self.drain_popup_input(event_loop);
        if let Some(event) = self.popups.pending_leave.take() {
            self.handle_window_event(event_loop, owner.id(), event);
        }
        let Some((gpu, renderer)) = &mut self.gpu else { return };
        let rt = self.app.rt_mut();
        if self.popups.moved || (self.popups.panels.is_empty() && !rt.paint.popup_rects.is_empty()) {
            let bounds = if self.wayland {
                // Wayland does not disclose the toplevel's global position.
                let size = owner.inner_size().to_logical::<f32>(owner.scale_factor());
                owner.current_monitor().or_else(|| owner.available_monitors().next()).map(|screen| {
                    let area = screen.size().to_logical::<f32>(owner.scale_factor());
                    [0.0, 0.0, area.width.max(size.width), area.height.max(size.height)]
                })
            } else { desktop::bounds(&owner) };
            if rt.set_popup_bounds(bounds) { owner.request_redraw(); }
        }
        if (self.popups.dirty || self.popups.moved)
            && self.popups.paint(event_loop, &owner, gpu, renderer, rt, self.wayland).is_none() {
            eprintln!("rune: popup surface unavailable, keeping panels in the window");
            self.popups.panels.clear();
            self.popups.failed = true;
            rt.set_popup_bounds(None);
            owner.request_redraw();
        }
        self.popups.dirty = false;
        self.popups.moved = false;
        #[cfg(target_os = "linux")]
        self.popups.cancel_orphaned_touches(|touch| self.app.touch(&touch));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn popup_teardown_cancels_active_touches_once() {
    use winit::event::{DeviceId, Touch, TouchPhase};
    let mut popups = Popups::default();
    let touch = Touch { device_id: DeviceId::dummy(), phase: TouchPhase::Started,
        location: winit::dpi::PhysicalPosition::new(4., 9.), force: None, id: 7 };
    popups.track_touch(crate::NodeId(3), touch);
    popups.track_touch(crate::NodeId(4), Touch { id: 8, ..touch });
    popups.track_touch(crate::NodeId(4), Touch { id: 8, phase: TouchPhase::Ended, ..touch });
    let mut events = Vec::new();
    for _ in 0..2 {
        popups.cancel_orphaned_touches(|event| events.push(event));
    }
    assert_eq!(events, [Touch { phase: TouchPhase::Cancelled, ..touch }]);
}
