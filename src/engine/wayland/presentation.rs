// SPDX-License-Identifier: GPL-3.0-only

//! Presentation time belongs to the page commit, independently of window draws and buffer releases.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, Weak};
use std::time::Duration;

use wayland_client::globals::{Global, GlobalListContents};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::presentation_time::client::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{
    Event, Kind, WpPresentationFeedback,
};

use super::Page;

#[derive(Default)]
pub(super) struct State {
    presentation: Option<(u32, WpPresentation)>,
    // Only the registry holds a strong reference. Feedback expires with this binding,
    // even if a later monitor gets the same registry name.
    outputs: HashMap<u32, Arc<WlOutput>>,
}

impl State {
    pub(super) fn bind_presentation(
        &mut self,
        registry: &WlRegistry,
        globals: &[Global],
        queue: &QueueHandle<Self>,
    ) -> Option<WpPresentation> {
        let name = globals
            .iter()
            .find(|g| g.interface == "wp_presentation")?
            .name;
        // Like Ladybird's Qt UI, use v1 so variable-rate outputs report a zero interval.
        let presentation =
            registry.bind::<WpPresentation, _, _>(name, 1, queue, AtomicBool::new(false));
        self.presentation = Some((name, presentation.clone()));
        for global in globals {
            if global.interface == "wl_output" {
                self.bind_output(registry, global.name, global.version, queue);
            }
        }
        Some(presentation)
    }

    fn bind_output(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        version: u32,
        queue: &QueueHandle<Self>,
    ) {
        if name != 0 {
            self.outputs
                .entry(name)
                .or_insert_with(|| Arc::new(registry.bind(name, version.min(3), queue, ())));
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        conn: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if state.presentation.is_some() && interface == "wl_output" => {
                state.bind_output(registry, name, version, queue);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(output) = state.outputs.remove(&name).map(Arc::unwrap_or_clone) {
                    if output.version() >= 3 {
                        output.release();
                    } else {
                        let _ = conn.backend().destroy_object(&output.id());
                    }
                }
                if let Some((_, presentation)) = state.presentation.take_if(|(id, _)| *id == name) {
                    if let Some(clock) = presentation.data::<AtomicBool>() {
                        clock.store(false, Ordering::Release);
                    }
                    presentation.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WpPresentation, AtomicBool> for State {
    fn event(
        state: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        monotonic: &AtomicBool,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            monotonic.store(
                state.presentation.is_some() && clk_id == libc::CLOCK_MONOTONIC as u32,
                Ordering::Release,
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) struct Refresh {
    pub output: u32,
    pub time_ns: i64,
    pub interval_ns: u32,
}

/// One outstanding request or one answer awaiting the engine. A feedback object has no
/// cancel request: after a detach, wait for its terminal event before requesting another.
#[derive(Default)]
pub(super) enum Feedback {
    #[default]
    Idle,
    Pending(Option<(u32, Weak<WlOutput>)>),
    Cancelled,
    Ready(Refresh, Weak<WlOutput>),
}

impl Feedback {
    pub(super) fn request(
        &mut self,
        presentation: &WpPresentation,
        queue: &QueueHandle<State>,
        surface: &WlSurface,
        page: &Arc<Page>,
    ) -> Option<WpPresentationFeedback> {
        if !matches!(self, Self::Idle)
            || !presentation.data::<AtomicBool>()?.load(Ordering::Acquire)
        {
            return None;
        }
        *self = Self::Pending(None);
        Some(presentation.feedback(surface, queue, Arc::downgrade(page)))
    }

    pub(super) fn cancel(&mut self) {
        if matches!(self, Self::Pending(_)) {
            *self = Self::Cancelled;
        } else {
            let _ = self.take();
        }
    }

    pub(super) fn take(&mut self) -> Option<Refresh> {
        let Self::Ready(refresh, binding) = self else {
            return None;
        };
        let result = (binding.strong_count() != 0).then_some(*refresh);
        *self = Self::Idle;
        result
    }

    fn event(&mut self, state: &State, event: Event) -> bool {
        match event {
            Event::SyncOutput { output } => {
                // One event per binding, including winit's. Only our own identifies the output.
                if let Self::Pending(id) = self
                    && let Some((&name, binding)) = state
                        .outputs
                        .iter()
                        .find(|(_, proxy)| proxy.as_ref() == &output)
                {
                    *id = Some((name, Arc::downgrade(binding)));
                }
            }
            Event::Discarded => *self = Self::Idle,
            Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                flags,
                ..
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                if let Self::Pending(Some((output, binding))) = std::mem::take(self)
                    && state.presentation.is_some()
                    && binding.strong_count() != 0
                    && matches!(flags, WEnum::Value(kind) if kind.contains(Kind::Vsync))
                    && refresh > 0
                    && tv_nsec < 1_000_000_000
                    && let Ok(time_ns) = i64::try_from(Duration::new(seconds, tv_nsec).as_nanos())
                    && time_ns > 0
                {
                    *self = Self::Ready(
                        Refresh {
                            output,
                            time_ns,
                            interval_ns: refresh,
                        },
                        binding,
                    );
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}

impl Dispatch<WpPresentationFeedback, Weak<Page>> for State {
    fn event(
        state: &mut Self,
        _: &WpPresentationFeedback,
        event: Event,
        page: &Weak<Page>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(page) = page.upgrade() else { return };
        let mut held = page.held.lock().unwrap_or_else(PoisonError::into_inner);
        if held.feedback.event(state, event) {
            drop(held);
            (page.wake)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BufferEvents, dispatch_buffers, flush_wake, page_connections};
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;
    use wayland_client::protocol::wl_compositor::WlCompositor;
    use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{
        EVT_DISCARDED_OPCODE, EVT_PRESENTED_OPCODE, EVT_SYNC_OUTPUT_OPCODE,
    };

    #[test]
    fn only_monotonic_vsync_on_a_live_output_wakes_the_engine() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let host = Connection::from_socket(client).unwrap();
        let display = std::ptr::NonNull::new(host.backend().display_ptr().cast()).unwrap();
        // SAFETY: The host connection outlives both guest queues.
        let (conn, buffers) = unsafe { page_connections(display) };
        let mut buffer_events = buffers.new_event_queue::<BufferEvents>();
        let wake = flush_wake().unwrap();
        let mut queue = conn.new_event_queue::<State>();
        let handle = queue.handle();
        let registry = conn.display().get_registry(&handle, ());
        let compositor = registry.bind::<WlCompositor, _, _>(1, 4, &handle, ());
        let surface = compositor.create_surface(&handle, ());
        let mut state = State::default();
        let global = |name, interface: &str| Global {
            name,
            interface: interface.into(),
            version: 4,
        };
        let globals = [
            global(73, "wl_output"),
            global(74, "wl_output"),
            global(75, "wp_presentation"),
        ];
        assert!(
            state
                .bind_presentation(&registry, &globals[..2], &handle)
                .is_none()
        );
        let presentation = state
            .bind_presentation(&registry, &globals, &handle)
            .unwrap();
        assert_eq!(presentation.version(), 1);
        let first = state.outputs[&73].id().protocol_id();
        let second = state.outputs[&74].id().protocol_id();
        let host_queue = host.new_event_queue::<State>();
        let host_registry = host.display().get_registry(&host_queue.handle(), ());
        let other_binding = host_registry.bind::<WlOutput, _, _>(73, 3, &host_queue.handle(), ());
        let other_id = other_binding.id().protocol_id();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = wakes.clone();
        let page = Arc::new(Page {
            held: Default::default(),
            surface: Weak::new(),
            completion: Arc::default(),
            wake: Arc::new(move || {
                counted.fetch_add(1, Ordering::Relaxed);
            }),
        });
        let request = || {
            let mut held = page.held.lock().unwrap();
            let feedback = held
                .feedback
                .request(&presentation, &handle, &surface, &page);
            surface.commit();
            feedback.map(|p| p.id().protocol_id())
        };
        let take = || page.held.lock().unwrap().feedback.take();
        let mut send = |object: u32, opcode: u16, args: &[u32]| {
            // Rune's last pending check saw an empty queue. Only the worker reads next.
            assert!(conn.prepare_read().is_some());
            let header = ((8 + 4 * args.len() as u32) << 16) | u32::from(opcode);
            for word in [object, header].iter().chain(args) {
                server.write_all(&word.to_ne_bytes()).unwrap();
            }
            let mut ui_woken = false;
            dispatch_buffers(&mut buffer_events, &conn, &wake, || ui_woken = true).unwrap();
            assert!(ui_woken);
            // The buffer thread must never decode a sync_output, even for a host proxy.
            buffer_events.dispatch_pending(&mut BufferEvents).unwrap();
            assert!(conn.prepare_read().is_none());
            if opcode == EVT_SYNC_OUTPUT_OPCODE && args == [other_id] {
                // winit handles unplug before Rune drains the queued sync_output.
                other_binding.release();
            }
            queue.dispatch_pending(&mut state).unwrap();
        };
        assert_eq!(request(), None);
        let clock = presentation.id().protocol_id();
        send(
            clock,
            wp_presentation::EVT_CLOCK_ID_OPCODE,
            &[libc::CLOCK_REALTIME as u32],
        );
        assert_eq!(request(), None);
        send(
            clock,
            wp_presentation::EVT_CLOCK_ID_OPCODE,
            &[libc::CLOCK_MONOTONIC as u32],
        );
        let discarded = request().unwrap();
        assert_eq!(request(), None);
        send(discarded, EVT_DISCARDED_OPCODE, &[]);
        assert_eq!(take(), None);
        let vsync = Kind::Vsync.bits();
        let valid = [1, 2, 300, 16_666_667, 0, 0, vsync];
        let unknown = request().unwrap();
        send(unknown, EVT_PRESENTED_OPCODE, &valid);
        assert_eq!(take(), None);
        for (index, invalid) in [(0, u32::MAX), (2, 1_000_000_000), (3, 0), (6, 0)] {
            let id = request().unwrap();
            let mut bad = valid;
            bad[index] = invalid;
            send(id, EVT_SYNC_OUTPUT_OPCODE, &[first]);
            send(id, EVT_PRESENTED_OPCODE, &bad);
            assert_eq!(take(), None);
        }
        let stale = request().unwrap();
        page.held.lock().unwrap().unmap();
        assert_eq!(request(), None);
        send(stale, EVT_SYNC_OUTPUT_OPCODE, &[first]);
        send(stale, EVT_PRESENTED_OPCODE, &valid);
        assert_eq!(take(), None);
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
        for (proxy, output) in [(first, 73), (second, 74)] {
            let id = request().unwrap();
            send(id, EVT_SYNC_OUTPUT_OPCODE, &[proxy]);
            if proxy == first {
                send(id, EVT_SYNC_OUTPUT_OPCODE, &[other_id]);
            }
            send(id, EVT_PRESENTED_OPCODE, &valid);
            assert_eq!(request(), None);
            assert_eq!(
                take(),
                Some(Refresh {
                    output,
                    time_ns: 4_294_967_298_000_000_300,
                    interval_ns: 16_666_667,
                })
            );
            assert_eq!(take(), None);
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 2);

        // Hot-unplug after presentation but before the engine drains the sample.
        let id = request().unwrap();
        send(id, EVT_SYNC_OUTPUT_OPCODE, &[first]);
        send(id, EVT_PRESENTED_OPCODE, &valid);
        assert_eq!(wakes.load(Ordering::Relaxed), 3);
        state.outputs.remove(&73).unwrap().release();
        state.bind_output(&registry, 73, 3, &handle);
        assert_eq!(take(), None);
        assert!(request().is_some());
    }
}
