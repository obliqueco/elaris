// SPDX-License-Identifier: GPL-3.0-only

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use crate::platform::desktop_drag::{DesktopPointer, DetachTarget};
use elaris_ui::{Drag, Tx};

use super::{AppState, WINDOW_REGISTRY};
use crate::browser::tab::FaviconColors;
use crate::tab::{Tab, TabId};
use crate::ui::{DragVisual, TabDropTarget};

#[cfg(target_os = "linux")]
pub(crate) mod wayland;

#[cfg(target_os = "macos")]
const RELEASE_EVENT_GRACE: Duration = Duration::from_millis(16);

thread_local! {
    static APPEARANCE: RefCell<Option<DragAppearance>> = const { RefCell::new(None) };
    static DRAG: Cell<Option<IncomingDrag>> = const { Cell::new(None) };
}

/// What another window draws for a dragged card: one face per tab, in the card's order.
pub(crate) struct DragAppearance {
    pub(crate) faces: Vec<TabFace>,
    #[cfg(target_os = "linux")]
    pub(crate) snapshot: Option<elaris_ui::Pixels>,
    /// The favicon colours of the card's active tab, which border a favourite's card.
    pub(crate) colors: Option<FaviconColors>,
    /// The pane slots the card stands for: the move goes ahead only while they are unchanged.
    slots: Vec<Option<TabId>>,
}

pub(crate) struct TabFace {
    page: Option<elaris_session::internal::InternalPage>,
    pub(crate) label: String,
    pub(crate) color: Option<elaris_core::appearance::AccentColor>,
    pub(crate) favicon: Option<elaris_ui::Pixels>,
}

impl DragAppearance {
    pub(crate) fn of(state: &AppState, tabs: &[TabId]) -> Self {
        let browser = &state.browser;
        Self {
            #[cfg(target_os = "linux")]
            snapshot: wayland::snapshot(),
            faces: tabs
                .iter()
                .filter_map(|id| browser.tab(*id))
                .map(|tab| TabFace {
                    page: tab.internal.as_ref().and_then(|route| route.page()),
                    label: tab.label().to_owned(),
                    color: state.tab_container(tab).map(|c| c.color),
                    favicon: tab.favicon.clone(),
                })
                .collect(),
            colors: browser
                .active_tab()
                .filter(|tab| tabs.contains(&tab.id()))
                .and_then(Tab::favicon_colors),
            slots: super::transfer::card_slots(browser, tabs),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct IncomingDrag {
    source: u64,
    destination: u64,
    tab: TabId,
    /// The drag holds a split's row and carries the whole split.
    grouped: bool,
    point: [f32; 2],
    visual: DragVisual,
    phase: Phase,
    deadline: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hovering,
    Released,
    Ready(TabDropTarget),
    Submitted(TabDropTarget),
}

pub(crate) enum Destination {
    Local,
    Window(u64, [f32; 2]),
    Desktop(DetachTarget),
    Cancel,
}

pub(crate) fn destination(state: &AppState, drag: &Drag) -> Destination {
    #[cfg(target_os = "linux")]
    if let Some(destination) = wayland::pointer_release(state, drag) {
        return destination;
    }
    if let Some((id, point)) = locate(state.window_id, drag) {
        Destination::Window(id, point)
    } else if let Some(target) = super::detach::detach_target(state, drag) {
        Destination::Desktop(target)
    } else if state.horizontal_tabs() && !state.browser.contains_window_point(drag.window_point()) {
        Destination::Cancel
    } else {
        Destination::Local
    }
}

/// Returns whether the pointer is over another browser window. The destination computes the
/// insertion target from its own layout, using the release point again before requesting a move.
pub(crate) fn track(
    state: &AppState,
    tab: TabId,
    grouped: bool,
    hit: Option<(u64, [f32; 2])>,
    release: bool,
) -> bool {
    let incoming = hit.and_then(|(destination, point)| {
        let (mut visual, grab) = state.tab_drag.dragged_card()?;
        visual.to = [point[0] - grab[0], point[1] - grab[1]];
        Some(IncomingDrag {
            source: state.window_id,
            destination,
            tab,
            grouped,
            point,
            visual,
            deadline: release.then(|| Instant::now() + Duration::from_secs(2)),
            phase: if release {
                Phase::Released
            } else {
                Phase::Hovering
            },
        })
    });
    if let Some(incoming) = incoming {
        if !DRAG.get().is_some_and(|active| active.tab == tab) {
            let card = if grouped {
                state.tab_drag.card_members()
            } else {
                &[tab]
            };
            APPEARANCE.replace(Some(DragAppearance::of(state, card)));
        }
        publish(Some(incoming));
        true
    } else {
        if shows_elsewhere(state.window_id) {
            publish(None);
        }
        false
    }
}

pub(crate) fn release_pending(window: u64) -> bool {
    DRAG.get().is_some_and(|drag| {
        (drag.source == window || drag.destination == window) && drag.phase != Phase::Hovering
    })
}

pub(crate) fn clear(window: u64) -> bool {
    #[cfg(target_os = "linux")]
    wayland::cancel(window);
    if DRAG
        .get()
        .is_some_and(|drag| drag.source == window || drag.destination == window)
    {
        publish(None);
        return true;
    }
    false
}

fn publish(incoming: Option<IncomingDrag>) {
    if incoming.is_none() {
        APPEARANCE.replace(None);
    }
    if DRAG.replace(incoming) != incoming {
        crate::engine::wake_all_windows();
    }
}

pub(crate) fn incoming_visual<T>(
    window: u64,
    draw: impl FnOnce(&DragAppearance, DragVisual) -> T,
) -> Option<T> {
    let drag = DRAG.get().filter(|drag| drag.destination == window)?;
    APPEARANCE.with_borrow(|appearance| Some(draw(appearance.as_ref()?, drag.visual)))
}

/// An arriving split needs the same keyed ancestors as its live row, even
/// before its panes belong to the receiving browser.
pub(crate) fn incoming_members(tab: TabId) -> Option<Vec<TabId>> {
    DRAG.get().filter(|d| d.grouped && d.tab == tab)?;
    APPEARANCE.with_borrow(|a| Some(a.as_ref()?.slots.iter().flatten().copied().collect()))
}

pub(crate) fn shows_elsewhere(window: u64) -> bool {
    DRAG.get().is_some_and(|drag| drag.source == window)
}

pub(super) fn finish(state: &mut AppState, tabs: &[TabId], success: bool, tx: &mut Tx) {
    let Some(drag) = DRAG
        .get()
        .filter(|drag| tabs.contains(&drag.tab) && drag.destination == state.window_id)
    else {
        return;
    };
    if let Phase::Submitted(target) = drag.phase {
        let press = state.tab_drag.take_incoming_press().filter(|_| success);
        if success {
            // A split lands on its joined row, which holds every pane.
            let members = super::transfer::moving_tabs(&state.browser, drag.tab, drag.grouped);
            if let Some(press) = press {
                let [x, y] = press.window_point();
                state.sync_folder_outline();
                state.tab_drag.press_members(
                    drag.tab,
                    members,
                    state.browser.shown_tabs(),
                    [x - press.dx, y - press.dy],
                    [press.start_x, press.start_y],
                    [press.w, press.h],
                );
            } else if state.horizontal_tabs() || !state.sidebar.collapsed || state.sidebar.peeking {
                state.tab_drag.settle_incoming(drag.visual, target, members);
            }
        }
        state.tab_drag.set_incoming(None);
        state.tab_drag.set_incoming_visual(None);
        publish(None);
        if let Some(press) = press {
            // End the old handoff before the same pointer starts the next grab.
            if press.phase == elaris_ui::Phase::Move {
                crate::ui::move_tab_drag(state, drag.tab, &press, tx);
            }
            tx.instant();
        } else {
            tx.animated();
            tx.motion(crate::ui::TAB_REORDER_MOTION);
        }
    }
}

pub(super) fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut changed = false;
    #[cfg(target_os = "linux")]
    {
        changed |= wayland::poll(state, tx);
    }
    let mut preview = None;
    let mut eligible = true;
    if expire(state, tx) {
        return true;
    }
    if let Some(drag) = DRAG.get() {
        if drag.destination == state.window_id {
            let check = APPEARANCE.with_borrow(|appearance| {
                appearance
                    .iter()
                    .flat_map(|a| &a.faces)
                    .filter_map(|face| face.page)
                    .try_for_each(|page| state.browser.check_transfer_page(page))
            });
            eligible = check.is_ok();
            let target = match drag.phase {
                Phase::Ready(target) | Phase::Submitted(target) => Some(target),
                _ if state.horizontal_tabs() || !state.sidebar.collapsed => {
                    let favourite_splits = crate::ui::split_tabs::favourite_splits(state);
                    state.tab_drag.set_favourite_splits(favourite_splits);
                    state.sync_folder_outline();
                    state
                        .tab_drag
                        .incoming_target(state.browser.shown_tabs(), drag.point)
                }
                _ => None,
            };
            // A confirmed drop on the other window's page joins its regular list.
            // An explicit tab slot always wins, including pins and favourites.
            #[cfg(target_os = "linux")]
            let target = target.or_else(|| {
                crate::ui::viewport::over_page(state, drag.point).then(|| {
                    let section = crate::tab::TabSection::Regular;
                    TabDropTarget {
                        section,
                        index: state.browser.section_tabs(section).count(),
                        folder: None,
                        slot: None,
                    }
                })
            });
            let target = target.filter(|_| {
                if let Err(error) = check {
                    if drag.phase == Phase::Released {
                        state.tab_move_failed(&error, tx);
                    }
                    return false;
                }
                true
            });
            preview = target.map(|target| (drag.tab, target));
            // A tab held at the list's edge sends no more events, so this poll asks for the next.
            if eligible
                && drag.phase == Phase::Hovering
                && (state.horizontal_tabs() || !state.sidebar.collapsed)
            {
                state.tab_drag.scroll_at_edge(
                    Some(drag.point),
                    state.browser.display_refresh_rate(),
                    tx,
                );
            }
            if drag.phase == Phase::Released {
                // The compositor removes its icon on drop, even if the final point
                // matches the last hover. Paint the inline landing card this frame.
                changed = true;
                publish(target.map(|target| IncomingDrag {
                    phase: Phase::Ready(target),
                    ..drag
                }));
            }
        } else if drag.source == state.window_id
            && let Phase::Ready(target) = drag.phase
        {
            let tabs = APPEARANCE.with_borrow(|appearance| {
                super::transfer::released_tabs(
                    &state.browser,
                    drag.tab,
                    &appearance.as_ref()?.slots,
                )
            });
            if let Some(tabs) = tabs
                && state.request_tab_transfer(
                    tabs,
                    drag.destination,
                    target.section,
                    target.index,
                    target.slot,
                )
            {
                publish(Some(IncomingDrag {
                    phase: Phase::Submitted(target),
                    ..drag
                }));
            } else {
                publish(None);
            }
        }
    }

    let drag = DRAG.get();
    let visual = drag
        .filter(|drag| drag.destination == state.window_id)
        .map(|drag| (drag.visual, eligible));
    let was_over = state.tab_drag.drag_over();
    // Only a pointer or compositor event can distinguish a return to the source
    // from a drag over the desktop. Neither has a destination window.
    let elsewhere = shows_elsewhere(state.window_id);
    let outside_changed = (elsewhere || !state.tab_drag.is_dragging() || !state.horizontal_tabs())
        && state.tab_drag.set_outside(elsewhere);
    let layout_changed = state.tab_drag.set_incoming(preview) | outside_changed;
    let visual_changed = state.tab_drag.set_incoming_visual(visual);
    #[cfg(target_os = "linux")]
    if (layout_changed || visual_changed)
        && drag.is_some_and(|drag| drag.destination == state.window_id)
    {
        wayland::sync_icon(state);
    }
    // The sidebar's spot to pin into comes and goes with the drag.
    if layout_changed || was_over != state.tab_drag.drag_over() {
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    changed || layout_changed || visual_changed
}

fn expire(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(drag) = DRAG
        .get()
        .filter(|drag| drag.destination == state.window_id || drag.source == state.window_id)
    else {
        return false;
    };
    #[cfg(target_os = "macos")]
    let mut drag = drag;
    #[cfg(target_os = "macos")]
    if drag.phase == Phase::Hovering && drag.source == state.window_id {
        if let Some((destination, point)) =
            DesktopPointer::current().and_then(|pointer| locate_pointer(drag.source, &pointer))
        {
            drag.visual.to = [
                drag.visual.to[0] + point[0] - drag.point[0],
                drag.visual.to[1] + point[1] - drag.point[1],
            ];
            drag.destination = destination;
            drag.point = point;
            publish(Some(drag));
        }
        if !DesktopPointer::primary_button_down() {
            if drag.deadline.is_none() {
                drag.deadline = Some(Instant::now() + RELEASE_EVENT_GRACE);
                DRAG.set(Some(drag));
            }
        } else {
            drag.deadline = None;
            DRAG.set(Some(drag));
            // Let Rune pace pointer sampling to the active display.
            tx.wake_after(Duration::ZERO);
        }
    }
    let Some(deadline) = drag.deadline else {
        return false;
    };
    if drag.phase == Phase::Hovering && drag.source != state.window_id {
        return false;
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if !remaining.is_zero() {
        tx.wake_after(remaining);
        return false;
    }
    #[cfg(target_os = "macos")]
    if drag.phase == Phase::Hovering
        && state.tab_drag.is_dragging()
        && DesktopPointer::current()
            .and_then(|pointer| locate_pointer(drag.source, &pointer))
            .is_some_and(|(window, _)| window == drag.destination)
    {
        state.tab_drag.end(state.browser.shown_tabs(), true);
        drag.phase = Phase::Released;
        drag.deadline = Some(Instant::now() + Duration::from_secs(2));
        publish(Some(drag));
        tx.wake_after(Duration::ZERO);
        return true;
    }
    if matches!(drag.phase, Phase::Submitted(_)) {
        state.cancel_tab_transfer();
    }
    state.cancel_tab_drag();
    state.tab_drag.set_outside(false);
    state.tab_drag.set_incoming(None);
    state.tab_drag.set_incoming_visual(None);
    tx.animated();
    tx.motion(crate::ui::TAB_REORDER_MOTION);
    true
}

pub(crate) fn locate(source: u64, drag: &Drag) -> Option<(u64, [f32; 2])> {
    let hit = locate_pointer(source, &DesktopPointer::from_drag(drag)?)?;
    #[cfg(target_os = "linux")]
    if matches!(drag.phase, elaris_ui::Phase::Up)
        && !crate::platform::desktop_drag::pointer_over(&super::native_window(hit.0)?)?
    {
        return None;
    }
    Some(hit)
}

fn locate_pointer(source: u64, pointer: &DesktopPointer) -> Option<(u64, [f32; 2])> {
    let windows = WINDOW_REGISTRY
        .get()?
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let private = crate::app::is_private_window(source);
    let mut hits = windows
        .iter()
        .filter(|&(&id, _)| {
            crate::app::is_private_window(id) == private && !crate::app::is_mini_window(id)
        })
        .filter_map(|(&id, window)| pointer.in_window(window).map(|point| (id, point)));
    let hit = hits.next()?;
    // X11 placements alone cannot establish stacking order for overlapping frames.
    (hit.0 != source && hits.next().is_none()).then_some(hit)
}
