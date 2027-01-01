//! Winit exposes the parent's wl_surface and xdg_toplevel, but xdg_popup needs
//! its xdg_surface. A subsurface follows the owner without taking keyboard focus.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_compositor::WlCompositor,
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_surface::WlSurface,
    wl_touch::{self, WlTouch},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use winit::dpi::PhysicalPosition;
use winit::event::{
    DeviceId, ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
};
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WaylandWindowHandle, WindowHandle,
};
use winit::window::Window;

use crate::window::display_queue::{DisplayQueueWatch, watch_display_queue};

pub(super) struct Wayland {
    _watch: DisplayQueueWatch,
    input: Rc<RefCell<Input>>,
    seat: WlSeat,
    role: WlSubsurface,
    viewport: Option<WpViewport>,
    position: Option<(i32, i32)>,
    owner: Arc<Window>,
}

struct Input {
    queue: EventQueue<State>,
    state: State,
}

impl Input {
    fn dispatch(&mut self) {
        self.queue.dispatch_pending(&mut self.state).ok();
        self.queue.flush().ok();
    }
}

struct State {
    surface: WlSurface,
    pointer: Option<WlPointer>,
    touch: Option<WlTouch>,
    contacts: Vec<Touch>,
    focused: bool,
    scale: (f64, f64),
    events: Vec<WindowEvent>,
}

impl Wayland {
    #[allow(unsafe_code)]
    pub(super) fn new(owner: &Arc<Window>, passive: bool) -> Option<Self> {
        let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) = (
            owner.display_handle().ok()?.as_raw(),
            owner.window_handle().ok()?.as_raw(),
        ) else {
            return None;
        };
        // SAFETY: winit owns the display for the event loop's lifetime. The private
        // queue is torn down with the panel and never disconnects the display.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        // SAFETY: the owner retained below keeps this wl_surface alive.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }
                .ok()?;
        let parent = WlSurface::from_id(&conn, id).ok()?;
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let compositor = globals.bind::<WlCompositor, _, _>(&qh, 3..=6, ()).ok()?;
        let subcompositor = globals.bind::<WlSubcompositor, _, _>(&qh, 1..=1, ()).ok()?;
        let Ok(seat) = globals.bind::<WlSeat, _, _>(&qh, 5..=5, ()) else {
            subcompositor.destroy();
            globals.destroy();
            return None;
        };
        let surface = compositor.create_surface(&qh, ());
        if passive {
            let empty = compositor.create_region(&qh, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
        }
        let role = subcompositor.get_subsurface(&surface, &parent, &qh, ());
        subcompositor.destroy();
        // Position always latches on parent commit. Allow hover frames to present independently.
        role.set_desync();
        let viewport = globals
            .bind::<WpViewporter, _, _>(&qh, 1..=1, ())
            .ok()
            .map(|manager| {
                let viewport = manager.get_viewport(&surface, &qh, ());
                manager.destroy();
                viewport
            });
        globals.destroy();
        let state = State {
            surface,
            pointer: None,
            touch: None,
            contacts: Vec::new(),
            focused: false,
            scale: (1., 1.),
            events: Vec::new(),
        };
        let input = Rc::new(RefCell::new(Input { queue, state }));
        let pending = input.clone();
        let dispatch = input.clone();
        let wake = owner.clone();
        let watch = watch_display_queue(
            move || pending.borrow().queue.prepare_read().is_none(),
            move || {
                let mut input = dispatch.borrow_mut();
                input.dispatch();
                if !input.state.events.is_empty() {
                    wake.request_redraw();
                }
            },
        );
        Some(Self {
            _watch: watch,
            input,
            seat,
            role,
            viewport,
            position: None,
            owner: owner.clone(),
        })
    }

    pub(super) fn show(&mut self, [x, y, width, height]: [i32; 4], scale: f64) -> bool {
        if width <= 0 || height <= 0 || !scale.is_finite() || scale <= 0. {
            return false;
        }
        let logical = |v: i32| (f64::from(v) / scale).round() as i32;
        let mut input = self.input.borrow_mut();
        let w = logical(width).max(1);
        let h = logical(height).max(1);
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(w, h);
        } else {
            let factor = scale as i32;
            if factor < 1
                || scale != f64::from(factor)
                || width % factor != 0
                || height % factor != 0
            {
                return false;
            }
            input.state.surface.set_buffer_scale(factor);
        }
        // Fractional scaling rounds each viewport dimension to whole surface units.
        input.state.scale = (
            f64::from(width) / f64::from(w),
            f64::from(height) / f64::from(h),
        );
        let position = (logical(x), logical(y));
        if self.position != Some(position) {
            self.role.set_position(position.0, position.1);
            self.position = Some(position);
            self.owner.request_redraw();
        }
        true
    }

    pub(super) fn poll(&mut self) -> Vec<WindowEvent> {
        let mut input = self.input.borrow_mut();
        input.dispatch();
        std::mem::take(&mut input.state.events)
    }
}

impl HasDisplayHandle for Wayland {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.owner.display_handle()
    }
}

impl HasWindowHandle for Wayland {
    #[allow(unsafe_code)]
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let ptr = self.input.borrow().state.surface.id().as_ptr();
        let handle =
            WaylandWindowHandle::new(NonNull::new(ptr.cast()).ok_or(HandleError::Unavailable)?);
        // SAFETY: the private wl_surface is destroyed only on drop, after this borrow ends.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Wayland(handle)) })
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        let mut input = self.input.borrow_mut();
        if let Some(pointer) = input.state.pointer.take() {
            pointer.release();
        }
        if let Some(touch) = input.state.touch.take() {
            touch.release();
        }
        self.seat.release();
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.role.destroy();
        input.state.surface.destroy();
        input.queue.flush().ok();
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlSubcompositor);
delegate_noop!(State: ignore WlSubsurface);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore wayland_client::protocol::wl_region::WlRegion);
delegate_noop!(State: ignore WpViewporter);
delegate_noop!(State: ignore WpViewport);

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Touch) {
                state.touch.get_or_insert_with(|| seat.get_touch(qh, ()));
            } else if let Some(touch) = state.touch.take() {
                touch.release();
                cancel_contacts(&mut state.contacts, &mut state.events);
            }
            if caps.contains(wl_seat::Capability::Pointer) {
                state
                    .pointer
                    .get_or_insert_with(|| seat.get_pointer(qh, ()));
            } else if let Some(pointer) = state.pointer.take() {
                pointer.release();
                state.leave();
            }
        }
    }
}

impl State {
    fn leave(&mut self) {
        if std::mem::take(&mut self.focused) {
            self.events.push(WindowEvent::CursorLeft {
                device_id: DeviceId::dummy(),
            });
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_pointer::Event;
        if state.pointer.as_ref() != Some(pointer) {
            return;
        }
        let device_id = DeviceId::dummy();
        let physical = |x, y| PhysicalPosition::new(x * state.scale.0, y * state.scale.1);
        let event = match event {
            Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                discard_departure(&mut state.events);
                if surface != state.surface {
                    return;
                }
                state.focused = true;
                state.events.push(WindowEvent::CursorEntered { device_id });
                WindowEvent::CursorMoved {
                    device_id,
                    position: physical(surface_x, surface_y),
                }
            }
            _ if !state.focused => return,
            Event::Leave { .. } => return state.leave(),
            Event::Motion {
                surface_x,
                surface_y,
                ..
            } => WindowEvent::CursorMoved {
                device_id,
                position: physical(surface_x, surface_y),
            },
            Event::Button {
                button,
                state: WEnum::Value(value),
                ..
            } => WindowEvent::MouseInput {
                device_id,
                state: if value == wl_pointer::ButtonState::Pressed {
                    ElementState::Pressed
                } else {
                    ElementState::Released
                },
                button: match button {
                    0x110 => MouseButton::Left,
                    0x111 => MouseButton::Right,
                    0x112 => MouseButton::Middle,
                    0x113 | 0x116 => MouseButton::Back,
                    0x114 | 0x115 => MouseButton::Forward,
                    other => MouseButton::Other(other as u16),
                },
            },
            Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => {
                let delta = match axis {
                    wl_pointer::Axis::VerticalScroll => physical(0., -value),
                    wl_pointer::Axis::HorizontalScroll => physical(-value, 0.),
                    _ => return,
                };
                WindowEvent::MouseWheel {
                    device_id,
                    delta: MouseScrollDelta::PixelDelta(delta),
                    phase: TouchPhase::Moved,
                }
            }
            _ => return,
        };
        state.events.push(event);
    }
}


// A sibling may already have reported a newer position. Keep the positions
// needed to dispatch earlier clicks and scrolls, but drop trailing motion.
fn discard_departure(events: &mut Vec<WindowEvent>) {
    if matches!(events.last(), Some(WindowEvent::CursorLeft { .. })) {
        events.pop();
        while matches!(events.last(), Some(WindowEvent::CursorMoved { .. } | WindowEvent::CursorEntered { .. })) {
            events.pop();
        }
    }
}

fn cancel_contacts(contacts: &mut Vec<Touch>, events: &mut Vec<WindowEvent>) {
    events.extend(contacts.drain(..).map(|touch| WindowEvent::Touch(Touch { phase: TouchPhase::Cancelled, ..touch })));
}

impl Dispatch<WlTouch, ()> for State {
    fn event(state: &mut Self, touch: &WlTouch, event: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if state.touch.as_ref() != Some(touch) { return; }
        let physical = |x, y| PhysicalPosition::new(x * state.scale.0, y * state.scale.1);
        let contact = match event {
            wl_touch::Event::Down { surface, id, x, y, .. } if surface == state.surface => {
                let start = Touch { device_id: DeviceId::dummy(), phase: TouchPhase::Started,
                    location: physical(x, y), force: None, id: id as u64 };
                state.contacts.push(start);
                start
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                let Some(current) = state.contacts.iter_mut().find(|t| t.id == id as u64) else { return };
                current.location = physical(x, y);
                current.phase = TouchPhase::Moved;
                *current
            }
            wl_touch::Event::Up { id, .. } => {
                let Some(i) = state.contacts.iter().position(|t| t.id == id as u64) else { return };
                Touch { phase: TouchPhase::Ended, ..state.contacts.swap_remove(i) }
            }
            wl_touch::Event::Cancel => return cancel_contacts(&mut state.contacts, &mut state.events),
            _ => return,
        };
        state.events.push(WindowEvent::Touch(contact));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_departure_keeps_clicks_and_scrolls_without_replaying_stale_motion() {
        let device_id = DeviceId::dummy();
        let motion = |x| WindowEvent::CursorMoved { device_id, position: PhysicalPosition::new(x, 0.) };
        let mut events = vec![motion(1.), WindowEvent::MouseInput { device_id, state: ElementState::Pressed, button: MouseButton::Left },
            motion(2.), WindowEvent::MouseWheel { device_id, delta: MouseScrollDelta::LineDelta(0., 1.), phase: TouchPhase::Moved },
            motion(3.), motion(4.), WindowEvent::CursorLeft { device_id }];
        let expected = events[..4].to_vec();
        discard_departure(&mut events);
        assert_eq!(events, expected);
    }

    #[test]
    fn popup_touch_cancellation_keeps_each_last_position() {
        let mut contacts = vec![Touch { device_id: DeviceId::dummy(), phase: TouchPhase::Started,
            location: PhysicalPosition::new(6., 7.), force: None, id: 9 }];
        let mut events = Vec::new();
        cancel_contacts(&mut contacts, &mut events);
        assert!(contacts.is_empty());
        let [WindowEvent::Touch(touch)] = &events[..] else { panic!("missing cancellation") };
        assert_eq!((touch.phase, touch.id, touch.location.x), (TouchPhase::Cancelled, 9, 6.));
    }
}
