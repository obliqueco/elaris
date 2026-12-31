// SPDX-License-Identifier: GPL-3.0-only

//! While the compositor owns the grab, keep the existing tab gesture alive. The native
//! icon carries the card between windows, which each compute their own insertion slots.

use super::*;
use elaris_ui::{Pixels, WaylandDrag, WaylandDragEvent};
use std::cell::OnceCell;
use std::rc::Rc;

thread_local! {
    static NATIVE: RefCell<Option<NativeDrag>> = const { RefCell::new(None) };
}

struct NativeDrag {
    source: u64,
    pixels: Rc<OnceCell<Pixels>>,
    handle: WaylandDrag,
    inline_at_source: bool,
}

pub(super) fn pointer_release(state: &AppState, drag: &Drag) -> Option<Destination> {
    if drag.screen_point().is_some() {
        return None;
    }
    let window = crate::app::native_window(state.window_id)?;
    window.wayland_surface()?;
    let point = drag.window_point();
    if state.browser.contains_window_point(point) {
        return Some(Destination::Local);
    }
    Some(match window.wayland_pointer_drop(only_source()) {
        Some(elaris_ui::WaylandDrop::Window { surface, point }) => {
            resolve(state, surface_window(surface), point).0
        }
        Some(elaris_ui::WaylandDrop::Outside) => desktop(state, point),
        None => Destination::Cancel,
    })
}

fn fits(visual: DragVisual, [w, h]: [f32; 2]) -> bool {
    let [left, top] = visual.to;
    left >= 0. && top >= 0. && left + visual.to_size[0] <= w && top + visual.to_size[1] <= h
}

pub(crate) fn snapshot() -> Option<Pixels> {
    NATIVE.with_borrow(|current| current.as_ref()?.pixels.get().cloned())
}

/// The first motion can already be outside. Keep the subtree mounted until
/// its capture callback supplies the pixels for the reserved icon surface.
pub(crate) fn capturing(window: u64) -> bool {
    NATIVE.with_borrow(|current| {
        current
            .as_ref()
            .is_some_and(|native| native.source == window && native.pixels.get().is_none())
    })
}

pub(crate) fn show_inline(state: &AppState) -> bool {
    NATIVE.with_borrow(|current| {
        let Some(native) = current else { return true };
        if native.source == state.window_id {
            return native.inline_at_source;
        }
        DRAG.get().is_none_or(|drag| {
            drag.destination != state.window_id
                || (state.tab_drag.has_preview() && fits(drag.visual, state.browser.window_size()))
        })
    })
}

pub(super) fn sync_icon(state: &AppState) {
    NATIVE.with_borrow(|current| {
        if let Some(native) = current
            && let Some(surface) =
                crate::app::native_window(state.window_id).and_then(|w| w.wayland_surface())
        {
            native.handle.set_inline(surface, show_inline(state));
        }
    });
}

fn desktop(state: &AppState, point: [f32; 2]) -> Destination {
    if crate::platform::desktop_drag::beyond_margin(point, state.browser.window_size()) {
        Destination::Desktop(DetachTarget { placement: None })
    } else {
        Destination::Cancel
    }
}

// Wayland reports surface points. Drag::window_point() already includes UI zoom.
fn source_point(state: &AppState, point: [f32; 2]) -> [f32; 2] {
    point.map(|v| v / state.browser.ui_zoom())
}

fn surface_window(surface: u32) -> Option<u64> {
    let windows = WINDOW_REGISTRY.get()?.lock().ok()?;
    windows.iter().find_map(|(&id, window)| {
        (window.is_ready() && window.wayland_surface() == Some(surface)).then_some(id)
    })
}

fn resolve(state: &AppState, id: Option<u64>, mut point: [f32; 2]) -> (Destination, [f32; 2]) {
    let destination = match id {
        Some(id) if id == state.window_id => {
            point = source_point(state, point);
            if state.browser.contains_window_point(point) {
                Destination::Local
            } else {
                desktop(state, point)
            }
        }
        Some(id)
            if !crate::app::is_mini_window(id)
                && crate::app::is_private_window(id) == state.browser.private =>
        {
            Destination::Window(id, point)
        }
        _ => Destination::Cancel,
    };
    (destination, point)
}

fn only_source() -> bool {
    WINDOW_REGISTRY.get().is_some_and(|registry| {
        registry
            .lock()
            .is_ok_and(|windows| windows.values().filter(|w| w.is_ready()).nth(1).is_none())
    })
}

/// Claim the grab at the drag threshold. A fast crossing can reach button-up
/// before the next frame or the asynchronous card capture.
pub(crate) fn handoff(state: &AppState, drag: &Drag, tx: &mut Tx) -> bool {
    if drag.screen_point().is_some() || only_source() {
        return false;
    }
    let Some(window) = crate::app::native_window(state.window_id).filter(WaylandDrag::needed)
    else {
        return false;
    };
    let Some((visual, grab)) = state.tab_drag.dragged_card() else {
        return false;
    };
    let inline = fits(visual, state.browser.window_size());
    let Some(handle) = WaylandDrag::start(&window, None, grab, crate::engine::wake_all_windows)
    else {
        return false;
    };
    if inline && let Some(surface) = window.wayland_surface() {
        handle.set_inline(surface, true);
    }
    let icon = Rc::new(OnceCell::new());
    NATIVE.replace(Some(NativeDrag {
        source: state.window_id,
        pixels: icon.clone(),
        handle,
        inline_at_source: inline,
    }));
    tx.capture_subtree("tab-drag-visual", move |_: &mut AppState, result, tx| {
        NATIVE.with_borrow(|current| {
            if let Some(native) = current
                && Rc::ptr_eq(&native.pixels, &icon)
                && let Ok(pixels) = result
            {
                native.handle.set_icon(&pixels);
                icon.set(pixels).ok();
                tx.instant();
            }
        });
    });
    tx.cancel_pointer();
    true
}

pub(crate) fn active(window: u64) -> bool {
    NATIVE.with_borrow(|current| {
        current.as_ref().is_some_and(|native| {
            native.source == window
                || DRAG
                    .get()
                    .is_some_and(|d| d.source == native.source && d.destination == window)
        })
    })
}

pub(super) fn cancel(window: u64) {
    if active(window) {
        NATIVE.with_borrow_mut(|current| {
            if let Some(native) = current {
                if native.source == window {
                    current.take();
                } else {
                    native.handle.cancel();
                }
            }
        });
    }
}

pub(super) fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(event) = NATIVE.with_borrow(|current| {
        let native = current.as_ref()?;
        (native.source == state.window_id)
            .then(|| native.handle.take(tx))
            .flatten()
    }) else {
        return false;
    };
    let Some((card, _)) = state.tab_drag.dragged_card() else {
        super::clear(state.window_id);
        return false;
    };
    let (destination, point) = match event {
        WaylandDragEvent::Motion { surface, point } | WaylandDragEvent::Drop { surface, point } => {
            resolve(state, surface_window(surface), point)
        }
        WaylandDragEvent::DesktopDrop { exit, travel } => {
            let exit = source_point(state, exit);
            let travel = source_point(state, travel);
            let size = state.browser.window_size();
            let destination = if crate::platform::desktop_drag::crossed_margin(exit, travel, size) {
                Destination::Desktop(DetachTarget { placement: None })
            } else {
                Destination::Cancel
            };
            (destination, exit)
        }
        _ => (Destination::Cancel, [0.; 2]),
    };
    let grouped = state.tab_drag.card_members().len() > 1;
    if matches!(
        event,
        WaylandDragEvent::Drop { .. }
            | WaylandDragEvent::DesktopDrop { .. }
            | WaylandDragEvent::Cancelled
    ) {
        let remount = !show_inline(state) || shows_elsewhere(state.window_id);
        NATIVE.take();
        // A drop can replace the last unpainted motion. Joined rows normally use
        // their last move, so apply the final local point before settling them.
        if grouped && matches!(destination, Destination::Local) {
            state.tab_drag.move_to(state.browser.shown_tabs(), point);
        }
        crate::ui::finish_tab_drag(state, card.tab, point, destination, tx);
        if remount {
            state.tab_drag.remount_settle();
        }
        return true;
    }
    let hit = match destination {
        Destination::Window(id, point) => Some((id, point)),
        Destination::Local | Destination::Desktop(_) => {
            if state.tab_drag.move_to(state.browser.shown_tabs(), point)
                == crate::ui::TabDragMoveResult::PreviewChanged
            {
                tx.animated();
                tx.motion(crate::ui::TAB_REORDER_MOTION);
            }
            None
        }
        Destination::Cancel => None,
    };
    track(state, card.tab, grouped, hit, false);
    let local = matches!(destination, Destination::Local);
    if state.horizontal_tabs() && state.tab_drag.set_outside(!local) {
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    // On a return trip, put the same card back in the source before release.
    // Otherwise the compositor removes its icon before the spring has a first frame.
    let inline = local
        && state
            .tab_drag
            .visual()
            .is_some_and(|visual| fits(visual, state.browser.window_size()));
    if NATIVE.with_borrow_mut(|current| {
        current
            .as_mut()
            .is_some_and(|native| std::mem::replace(&mut native.inline_at_source, inline) != inline)
    }) {
        sync_icon(state);
    }
    let preview = local
        .then(|| crate::ui::viewport::drop_preview(state, card.tab, grouped, point))
        .flatten();
    if state.split_preview != preview {
        state.split_preview = preview;
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_source_hits_use_the_source_zoom_for_layout_and_detach() {
        let mut state = AppState::new(None);
        state.browser.note_scale(2., 1.25);
        state.browser.window_resized([800., 600.]);

        let source = |x| resolve(&state, Some(state.window_id), [x, 50.]);
        let (destination, point) = source(900.);
        assert!(matches!(destination, Destination::Local));
        assert_eq!(point, [720., 40.]);
        assert!(matches!(source(1035.).0, Destination::Cancel));
        assert!(matches!(source(1036.).0, Destination::Desktop(_)));

        let other = AppState::new(None);
        let (destination, _) = resolve(&state, Some(other.window_id), [900., 50.]);
        assert!(
            matches!(destination, Destination::Window(id, p) if id == other.window_id && p == [900., 50.])
        );
    }
}
