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

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tab::TabSection;

    /// A real pressed row can change from placeholder to live tab between any two events.
    fn arriving(
        section: TabSection,
        horizontal: bool,
        split: bool,
    ) -> (AppState, elaris_ui::Runtime<AppState>, Vec<TabId>) {
        arriving_in(section, horizontal, split, |_, _, _| {})
    }

    fn arriving_in(
        section: TabSection,
        horizontal: bool,
        split: bool,
        configure: impl FnOnce(&mut AppState, &mut AppState, TabId),
    ) -> (AppState, elaris_ui::Runtime<AppState>, Vec<TabId>) {
        let (source, mut window, tabs) =
            first_frame(section, horizontal, split, None, &[], configure);
        window.frame(1.);
        (source, window, tabs)
    }

    fn first_frame(
        section: TabSection,
        horizontal: bool,
        split: bool,
        slot: Option<usize>,
        path: &[[f32; 2]],
        configure: impl FnOnce(&mut AppState, &mut AppState, TabId),
    ) -> (AppState, elaris_ui::Runtime<AppState>, Vec<TabId>) {
        use elaris_core::settings::TabLayout;
        let mut source = AppState::new(Some("stay.example"));
        let mut tabs = vec![source.browser.open_tab("move.example").unwrap()];
        if split {
            let last = source.browser.open_tab("other.example").unwrap();
            source.browser.activate_tab(tabs[0]);
            source.browser.place_split(last, 1);
            tabs.push(last);
        }
        let tab = *tabs.last().unwrap();
        let mut destination = AppState::new(Some("one.example"));
        destination.workers_started = true;
        if horizontal {
            destination.set_tab_layout(TabLayout::Horizontal);
        }
        configure(&mut source, &mut destination, tab);
        destination.sync_folder_outline();
        let mut window = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (1050., 960.),
            elaris_ui::Env::default(),
        );
        window.frame(0.);
        window.frame(1.);
        let target = TabDropTarget {
            section,
            index: usize::from(section == TabSection::Regular),
            folder: None,
            slot,
        };
        let point = path.last().copied().unwrap_or([110., 545.]);
        APPEARANCE.replace(Some(DragAppearance::of(&source, &tabs)));
        let submitted = IncomingDrag {
            source: source.window_id,
            destination: window.state.window_id,
            tab,
            grouped: split,
            point,
            visual: DragVisual {
                horizontal,
                tab,
                section,
                to: point,
                to_size: [212., 34.],
                settling: false,
                tile: false,
            },
            phase: Phase::Submitted(target),
            deadline: None,
        };
        for (index, &point) in path.iter().enumerate() {
            let released = index + 1 == path.len();
            DRAG.set(Some(IncomingDrag {
                phase: if released {
                    Phase::Released
                } else {
                    Phase::Hovering
                },
                point,
                visual: DragVisual {
                    to: point,
                    ..submitted.visual
                },
                ..submitted
            }));
            window.update(|state, tx| assert!(poll(state, tx)));
            window.frame(1. / 60.);
            if released {
                assert!(matches!(DRAG.get().unwrap().phase, Phase::Ready(slot) if slot == target));
            }
        }
        DRAG.set(Some(submitted));
        crate::app::transfer::tests::request_into(
            &source,
            &window.state,
            &tabs,
            section,
            target.index,
            target.slot,
        );
        window.update(|state, tx| {
            poll(state, tx);
            assert!(state.advance_tab_transfer(tx));
        });
        window.frame(0.);
        (source, window, tabs)
    }

    fn commit(source: &mut AppState, window: &mut elaris_ui::Runtime<AppState>) {
        assert!(source.advance_tab_transfer(&mut Tx::default()));
        window.update(|state, tx| assert!(state.advance_tab_transfer(tx)));
        window.frame(0.);
        window.frame(1. / 60.);
        assert!(source.advance_tab_transfer(&mut Tx::default()));
    }

    #[test]
    fn a_page_drop_with_no_mounted_list_has_no_stalled_landing_card() {
        let (mut source, mut window, tabs) =
            arriving_in(TabSection::Regular, false, false, |_, destination, _| {
                destination.sidebar.collapsed = true
            });
        commit(&mut source, &mut window);
        assert!(window.state.browser.tab(tabs[0]).is_some());
        assert!(window.state.tab_drag.visual().is_none());
    }

    #[test]
    fn invisible_close_buttons_leave_the_landing_row_draggable() {
        for (horizontal, split) in [(false, false), (false, true), (true, false), (true, true)] {
            let (mut source, mut window, tabs) = arriving(TabSection::Regular, horizontal, split);
            commit(&mut source, &mut window);
            for _ in 0..6 {
                window.frame(1. / 60.);
            }
            let id = *tabs.last().unwrap();
            let (x, y) = window.find(&format!("close-{}", id.raw())).unwrap();
            assert!(window.state.tab_drag.is_hidden(id));
            window.pointer_move(x, y);
            window.pointer_down(x, y);
            window.pointer_move(x - 30., y);
            window.frame(1. / 60.);
            assert_eq!(
                window.state.tab_drag.card_members(),
                tabs,
                "{horizontal} {split}"
            );
            assert!(window.state.tab_drag.is_dragging(), "{horizontal} {split}");
        }
    }

    #[test]
    fn a_concealed_close_button_only_closes_the_tab_after_landing() {
        for (horizontal, split) in [(false, false), (false, true), (true, false), (true, true)] {
            let (mut source, mut window, tabs) = arriving(TabSection::Regular, horizontal, split);
            commit(&mut source, &mut window);
            for _ in 0..6 {
                window.frame(1. / 60.);
            }
            let id = *tabs.last().unwrap();
            let key = format!("close-{}", id.raw());
            let click = |window: &mut elaris_ui::Runtime<AppState>| {
                let (x, y) = window.find(&key).unwrap();
                window.pointer_move(x, y);
                window.pointer_down(x, y);
                window.frame(1. / 60.);
                window.pointer_up(x, y);
                for _ in 0..40 {
                    window.frame(1. / 60.);
                }
            };
            assert!(window.state.tab_drag.is_hidden(id));
            click(&mut window);
            assert!(
                window.state.browser.tab(id).is_some(),
                "hidden {horizontal} {split}"
            );
            assert!(
                !window.state.tab_drag.is_hidden(id),
                "still hidden {horizontal} {split}"
            );
            click(&mut window);
            assert!(
                window.state.browser.tab(id).is_none(),
                "shown {horizontal} {split}"
            );
        }
    }

    #[test]
    fn a_new_slot_takes_the_press_while_the_old_tile_moves_away() {
        for (section, split) in [
            (TabSection::Pinned, false),
            (TabSection::Pinned, true),
            (TabSection::Favourite, true),
        ] {
            for (frames, committed) in [(0, false), (1, false), (2, false), (4, false), (0, true)] {
                let (mut source, mut window, tabs) =
                    first_frame(section, false, split, None, &[], |_, destination, _| {
                        let id = destination.browser.active_tab().unwrap().id();
                        destination.browser.move_tab_to(id, section, 0).unwrap();
                        destination.browser.open_tab("other.test").unwrap();
                        destination.settings.pinned_tabs_grid = true;
                    });
                for _ in 0..frames {
                    window.frame(1. / 60.);
                }
                let (x, y) = if section == TabSection::Favourite {
                    window
                        .find(&crate::ui::split_tabs::group_key(tabs[0]))
                        .unwrap()
                } else {
                    let [left, top, _, _] = window.presented("pinned-rows").unwrap().0;
                    (left + 32., top + crate::ui::theme::ROW_HEIGHT / 2.)
                };
                if committed {
                    commit(&mut source, &mut window);
                }
                window.pointer_move(x, y);
                window.pointer_down(x, y);
                window.frame(0.);
                window.pointer_move(x - 23., y + 4.);
                window.frame(1. / 60.);
                if !committed {
                    commit(&mut source, &mut window);
                }
                window.pointer_move(x - 46., y + 11.);
                window.frame(1. / 60.);
                assert!(
                    window.state.tab_drag.is_dragging(),
                    "{section:?} {split} {frames} {committed} {x} {y}"
                );
                assert_eq!(
                    window.state.tab_drag.card_members(),
                    tabs,
                    "{section:?} {split} {frames} {committed}"
                );
            }
        }
    }

    #[test]
    fn a_favourite_grab_uses_the_final_slot_as_it_slides_in_from_the_right() {
        for (committed, frames, early_motion) in [
            (false, 0, true),
            (false, 1, false),
            (false, 3, true),
            (true, 0, false),
            (true, 2, false),
        ] {
            let (mut source, mut window, tabs) = first_frame(
                TabSection::Favourite,
                false,
                true,
                None,
                &[[350., 145.], [208., 126.], [42., 112.]],
                |_, destination, _| {
                    let id = destination.browser.active_tab().unwrap().id();
                    destination
                        .browser
                        .move_tab_to(id, TabSection::Favourite, 0)
                        .unwrap();
                    destination.browser.open_tab("other.test").unwrap();
                },
            );
            if committed {
                commit(&mut source, &mut window);
            }
            for _ in 0..frames {
                window.frame(1. / 60.);
            }
            let key = crate::ui::split_tabs::group_key(tabs[0]);
            let rect = window.presented(&key);
            window.pointer_move(66., 106.);
            window.pointer_down(66., 106.);
            window.frame(0.);
            if early_motion {
                window.pointer_move(91., 114.);
                window.pointer_move(273., 176.);
            }
            if !committed {
                commit(&mut source, &mut window);
            }
            if !early_motion {
                window.pointer_move(91., 114.);
            }
            window.frame(1. / 60.);
            assert!(
                window.state.tab_drag.is_dragging(),
                "{committed} {frames} {rect:?}"
            );
            assert_eq!(
                window.state.tab_drag.card_members(),
                tabs,
                "{committed} {frames} {rect:?}"
            );
        }
    }

    #[test]
    fn a_split_landing_after_an_empty_folder_leaves_its_header_pressable() {
        use crate::browser::folders::Node;
        let section = TabSection::Pinned;
        for existing_pin in [true, false] {
            let (mut source, mut window, tabs) =
                first_frame(section, false, true, Some(1), &[], |_, destination, _| {
                    destination.settings.pinned_tabs_grid = true;
                    destination
                        .browser
                        .create_empty_folder(section, None, "Empty")
                        .unwrap();
                    if existing_pin {
                        let id = destination.browser.active_tab().unwrap().id();
                        destination
                            .browser
                            .place_tabs_at(&[id], section, None, 1)
                            .unwrap();
                        destination.browser.open_tab("other.test").unwrap();
                    }
                });
            let folder = window.state.browser.folders()[0].id;
            for committed in [false, true] {
                if committed {
                    commit(&mut source, &mut window);
                    let root = window.state.browser.section_root(section);
                    assert!(root.starts_with(&[
                        Node::Folder(folder),
                        Node::Tab(tabs[0]),
                        Node::Tab(tabs[1])
                    ]));
                    assert!(window.state.tab_drag.is_incoming_settle(tabs[0]));
                }
                let collapsed = window.state.browser.folder(folder).unwrap().collapsed;
                let (x, y) = window.find(&format!("folder-{}", folder.raw())).unwrap();
                window.pointer_move(x, y);
                window.pointer_down(x, y);
                window.pointer_up(x, y);
                window.frame(1. / 60.);
                assert_ne!(
                    window.state.browser.folder(folder).unwrap().collapsed,
                    collapsed,
                    "existing pin {existing_pin}, committed {committed}"
                );
            }
        }
    }

    #[test]
    fn a_split_slot_in_a_populated_pin_grid_keeps_the_press() {
        let (mut source, mut window, tabs) =
            arriving_in(TabSection::Pinned, false, true, |_, destination, _| {
                let id = destination.browser.active_tab().unwrap().id();
                destination
                    .browser
                    .move_tab_to(id, TabSection::Pinned, 0)
                    .unwrap();
                destination.settings.pinned_tabs_grid = true;
            });
        let (x, y) = window.find(&format!("tab-{}", tabs[1].raw())).unwrap();
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.frame(0.);
        commit(&mut source, &mut window);
        window.pointer_move(x + 40., y);
        window.frame(1. / 60.);
        assert!(window.state.tab_drag.is_dragging());
        assert_eq!(window.state.tab_drag.card_members(), tabs);
    }

    #[test]
    fn the_horizontal_pin_back_badge_only_resets_a_visible_pin() {
        let (mut source, mut window, tabs) = arriving_in(
            TabSection::Pinned,
            true,
            false,
            |source, destination, id| {
                source
                    .browser
                    .move_tab_to(id, TabSection::Pinned, 0)
                    .unwrap();
                source.browser.tab_mut(id).unwrap().url = "https://move.example/deep".into();
                destination.settings.horizontal_full_pinned_tabs = false;
            },
        );
        let tab = tabs[0];
        commit(&mut source, &mut window);
        for landing in [true, false] {
            for _ in 0..6 {
                window.frame(1. / 60.);
            }
            assert_eq!(window.state.tab_drag.is_hidden(tab), landing);
            let (x, y) = window.find(&format!("pinned-back-{}", tab.raw())).unwrap();
            window.pointer_move(x, y);
            window.pointer_down(x, y);
            window.frame(1. / 60.);
            window.pointer_up(x, y);
            for _ in 0..40 {
                window.frame(1. / 60.);
            }
            assert_eq!(
                window.state.browser.tab(tab).unwrap().left_pinned_page(),
                landing
            );
        }
    }

    #[test]
    fn a_favourite_split_drags_from_the_gap_and_edges_through_landing() {
        for frames in [45, 5] {
            for position in [0.5, 0.1, 0.9] {
                let (mut source, mut window, tabs) = arriving(TabSection::Favourite, false, true);
                commit(&mut source, &mut window);
                for _ in 0..frames {
                    window.frame(1. / 60.);
                }
                let key = crate::ui::split_tabs::group_key(tabs[0]);
                let [left, top, width, height] = window.presented(&key).unwrap().0;
                let (x, y) = (left + position * width, top + height / 2.);
                window.pointer_move(x, y);
                window.pointer_down(x, y);
                window.frame(0.);
                for step in [20., 44., 62.] {
                    window.pointer_move(x + step, y);
                    window.frame(1. / 60.);
                    assert!(
                        window.state.tab_drag.is_dragging(),
                        "{frames} {position} {step}"
                    );
                    assert_eq!(window.state.tab_drag.card_members(), tabs);
                }
                window.pointer_up(x + 62., y);
                window.frame(1. / 60.);
                assert!(!window.state.tab_drag.is_dragging());
            }
        }
    }

    #[test]
    fn each_pane_can_interrupt_the_one_incoming_split_card() {
        let (mut source, mut window, tabs) = arriving(TabSection::Regular, false, true);
        commit(&mut source, &mut window);
        for &pane in &tabs {
            assert!(window.state.tab_drag.is_incoming_settle(pane));
        }
    }

    fn reverse(section: TabSection, horizontal: bool, split: bool, early: bool) {
        let (mut source, mut window, tabs) = arriving(section, horizontal, split);
        let id = *tabs.last().unwrap();
        let key = if section == TabSection::Pinned {
            if early {
                "first-pin-capture"
            } else {
                "pinned-drop-placeholder"
            }
            .to_owned()
        } else if horizontal {
            crate::ui::horizontal_tabs::key(id)
        } else {
            format!("tab-{}", id.raw())
        };
        let (x, y) = window.find(&key).unwrap();
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.frame(0.);
        if early {
            window.pointer_move(x + 42., y);
            window.frame(1. / 60.);
        }
        commit(&mut source, &mut window);
        if !early {
            window.pointer_move(x + 42., y);
            window.frame(1. / 60.);
        }
        window.frame(1. / 60.);
        assert!(
            window.state.tab_drag.is_dragging(),
            "{section:?} {horizontal} {split} {early}"
        );
        assert_eq!(window.state.tab_drag.card_members(), tabs);
    }

    #[test]
    fn a_first_pin_can_be_grabbed_while_its_slot_is_borrowed() {
        for split in [false, true] {
            reverse(TabSection::Pinned, false, split, false);
            reverse(TabSection::Pinned, false, split, true);
        }
    }

    #[test]
    fn an_incoming_split_keeps_the_pressed_path_through_commit() {
        for horizontal in [false, true] {
            reverse(TabSection::Regular, horizontal, true, false);
        }
    }

    #[test]
    fn an_early_reverse_does_not_need_another_motion_after_commit() {
        reverse(TabSection::Regular, false, false, true);
    }

    #[test]
    fn a_press_on_the_arriving_slot_grabs_the_tab_before_or_after_commit() {
        for press_before in [false, true] {
            let (mut source, mut window, tabs) = arriving(TabSection::Regular, false, false);
            let tab = tabs[0];
            let key = format!("tab-{}", tab.raw());
            let [left, top, _, height] = window.presented(&key).unwrap().0;
            let (x, y) = (left + 60., top + 0.5 * height);
            let press = |window: &mut elaris_ui::Runtime<AppState>| {
                window.pointer_move(x, y);
                window.pointer_down(x, y);
                window.frame(0.);
            };
            if press_before {
                press(&mut window);
            }
            commit(&mut source, &mut window);
            assert!(window.state.tab_drag.tab_rect(tab).is_some());
            if !press_before {
                let visual = window.state.tab_drag.visual().unwrap();
                assert!(visual.settling);
                assert_eq!(visual.to, [left, top]);
                press(&mut window);
            }
            window.pointer_move(x + 40., y);
            window.frame(1. / 60.);
            assert!(
                window.state.tab_drag.is_dragging(),
                "before commit: {press_before}"
            );
            assert_eq!(window.state.tab_drag.card_members(), [tab]);
            assert!(source.browser.tab(tab).is_none());
        }
    }

    #[test]
    fn destination_reads_its_own_sidebar_drop_geometry() {
        use crate::tab::TabSection;

        let source = AppState::new(Some("source.example"));
        let destination = AppState::new(Some("destination.example"));
        let existing = destination.browser.active_tab().map(Tab::id).unwrap();
        let incoming = source.browser.active_tab().map(Tab::id).unwrap();
        let mut runtime = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (900.0, 640.0),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.0);
        runtime.frame(0.0);
        let [x, y, w, h] = runtime.state.tab_drag.tab_rect(existing).unwrap();
        let point = [x + 0.5 * w, y + 0.75 * h];
        let destination = &mut runtime.state;
        DRAG.set(Some(IncomingDrag {
            source: source.window_id,
            destination: destination.window_id,
            tab: incoming,
            grouped: false,
            point,
            visual: DragVisual {
                horizontal: false,
                tab: incoming,
                section: TabSection::Regular,
                to: point,
                to_size: [w, h],
                settling: false,
                tile: false,
            },
            phase: Phase::Released,
            deadline: Some(Instant::now() + Duration::from_secs(2)),
        }));
        assert!(poll(destination, &mut Tx::default()));
        let ready = DRAG.get().map(|drag| drag.phase);
        clear(source.window_id);
        assert!(matches!(
            ready,
            Some(Phase::Ready(TabDropTarget {
                section: TabSection::Regular,
                index: 1,
                folder: None,
                ..
            }))
        ));
        assert!(source.browser.tab(incoming).is_some());
        assert!(destination.browser.tab(existing).is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_confirmed_page_drop_survives_focus_transfer_and_appends_to_regular_tabs() {
        use crate::tab::TabSection;

        let mut source = AppState::new(Some("elaris://about"));
        let tab = source.browser.active_tab().unwrap().id();
        let mut destination = AppState::new(Some("elaris://downloads"));
        destination.browser.open_tab("elaris://bookmarks").unwrap();
        let mut runtime = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (1050., 960.),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.);
        runtime.frame(1.);
        let point = [450., 215.];
        let destination = &mut runtime.state;
        assert!(crate::ui::viewport::over_page(destination, point));
        source.tab_drag.press_members(
            tab,
            vec![tab],
            source.browser.shown_tabs(),
            [40., 90.],
            [20., 12.],
            [180., 34.],
        );
        source
            .tab_drag
            .move_to(source.browser.shown_tabs(), [1270., 90.]);
        let mut tx = Tx::default();
        crate::ui::finish_tab_drag(
            &mut source,
            tab,
            point,
            Destination::Window(destination.window_id, point),
            &mut tx,
        );
        crate::app::on_window_focus(&mut source, false, &mut tx);
        assert!(poll(destination, &mut tx));
        crate::app::on_window_focus(destination, false, &mut tx);
        let phase = DRAG.get().map(|drag| drag.phase);
        clear(source.window_id);
        assert!(matches!(
            phase,
            Some(Phase::Ready(TabDropTarget {
                section: TabSection::Regular,
                index: 2,
                folder: None,
                ..
            }))
        ));
        assert!(source.browser.tab(tab).is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_horizontal_release_uses_the_final_surface_point_and_original_grab() {
        use elaris_core::settings::TabLayout;

        let mut source = AppState::new(Some("one.example"));
        let tab = source.browser.active_tab().unwrap().id();
        source.tab_drag.press_members(
            tab,
            vec![tab],
            source.browser.shown_tabs(),
            [56., 48.],
            [31., 9.],
            [180., 34.],
        );
        source
            .tab_drag
            .move_to(source.browser.shown_tabs(), [965., 256.]);

        let mut destination = AppState::new(Some("two.example"));
        destination.set_tab_layout(TabLayout::Horizontal);
        let existing = destination.browser.active_tab().unwrap().id();
        let mut runtime = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (960., 640.),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.);
        runtime.frame(1.);
        let [x, y, w, h] = runtime
            .presented(&crate::ui::horizontal_tabs::key(existing))
            .unwrap()
            .0;
        let destination = &mut runtime.state;
        let hover = [x + 0.8 * w, y + 0.5 * h];
        assert!(track(
            &source,
            tab,
            false,
            Some((destination.window_id, hover)),
            false
        ));
        poll(destination, &mut Tx::default());
        let point = [x + 0.1 * w, hover[1]];
        crate::ui::finish_tab_drag(
            &mut source,
            tab,
            point,
            Destination::Window(destination.window_id, point),
            &mut Tx::default(),
        );
        poll(destination, &mut Tx::default());
        let release = DRAG.get().unwrap();
        clear(source.window_id);
        assert_eq!(release.visual.to, [point[0] - 31., point[1] - 9.]);
        assert!(matches!(
            release.phase,
            Phase::Ready(TabDropTarget { index: 0, .. })
        ));
        assert!(source.browser.tab(tab).is_some());
    }

    #[test]
    fn an_immediate_pin_drop_uses_the_visible_slot_without_shifting_regular_tabs() {
        use crate::tab::TabSection;
        use elaris_core::settings::NewTabPosition;

        for (position, anchor) in [
            (NewTabPosition::Top, "new-tab"),
            (NewTabPosition::Bottom, "tabs-divider-content"),
        ] {
            let mut source = AppState::new(Some("source.example"));
            let incoming = source.browser.active_tab().unwrap().id();
            source.tab_drag.press_members(
                incoming,
                vec![incoming],
                source.browser.shown_tabs(),
                [40., 90.],
                [20., 12.],
                [180., 34.],
            );
            source
                .tab_drag
                .move_to(source.browser.shown_tabs(), [950., 90.]);
            let mut destination = AppState::new(Some("destination.example"));
            destination.settings.new_tab_position = position;
            let existing = destination.browser.active_tab().unwrap().id();
            let mut runtime = elaris_ui::Runtime::new(
                destination,
                crate::ui::view,
                (900., 640.),
                elaris_ui::Env::default(),
            );
            runtime.frame(0.);
            runtime.frame(1.);
            let before = runtime.state.tab_drag.tab_rect(existing).unwrap();
            let [x, y, w, h] = runtime
                .presented(anchor)
                .unwrap_or_else(|| {
                    panic!(
                        "{position:?} {anchor} layout {:?}",
                        runtime.state.settings.tab_layout
                    )
                })
                .0;
            let point = [x + 0.5 * w, y + 0.5 * h];
            assert!(track(
                &source,
                incoming,
                false,
                Some((runtime.state.window_id, point)),
                true
            ));
            runtime.update_if(poll);
            let ready = DRAG.get().map(|drag| drag.phase);
            clear(source.window_id);
            assert!(
                matches!(
                    ready,
                    Some(Phase::Ready(TabDropTarget {
                        section: TabSection::Pinned,
                        index: 0,
                        ..
                    }))
                ),
                "{position:?}"
            );
            runtime.frame(1. / 60.);
            assert_eq!(runtime.state.tab_drag.tab_rect(existing), Some(before));
            if position == NewTabPosition::Top {
                continue;
            }
            runtime.update(|state, _| {
                state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal)
            });
            runtime.frame(1.);
            assert!(
                runtime
                    .state
                    .tab_drag
                    .incoming_target(runtime.state.browser.shown_tabs(), point)
                    .is_none()
            );
        }
    }

    #[test]
    fn a_settings_conflict_in_any_pane_never_offers_a_move_or_takes_the_source() {
        let mut source = AppState::new(Some("elaris://history"));
        let first = source.browser.active_tab().unwrap().id();
        let settings = source
            .browser
            .open_tab("elaris://settings/privacy")
            .unwrap();
        let destination = AppState::new(Some("elaris://settings"));
        let existing = destination.browser.active_tab().unwrap().id();
        let mut runtime = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (900., 640.),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.);
        runtime.frame(1.);
        let [x, y, w, h] = runtime.state.tab_drag.tab_rect(existing).unwrap();
        let point = [x + w / 2., y + h / 2.];
        for tabs in [vec![settings], vec![first, settings]] {
            let tab = tabs[0];
            source.tab_drag.press_members(
                tab,
                tabs.clone(),
                source.browser.shown_tabs(),
                [40., 90.],
                [20., 12.],
                [180., 34.],
            );
            source
                .tab_drag
                .move_to(source.browser.shown_tabs(), [950., 90.]);
            let window = runtime.state.window_id;
            for (hit, release) in [
                (Some((window, point)), false),
                (Some((window, [point[0], point[1] + 6.])), false),
                (None, false),
                (Some((window, point)), true),
            ] {
                assert_eq!(
                    track(&source, tab, tabs.len() > 1, hit, release),
                    hit.is_some()
                );
                assert!(poll(&mut runtime.state, &mut Tx::default()));
                assert!(!runtime.state.tab_drag.has_preview());
                assert!(!runtime.state.tab_drag.drag_over());
            }
            assert!(DRAG.get().is_none());
            assert!(runtime.state.browser.tab(existing).is_some());
            assert!(source.browser.tab(settings).is_some());
            assert!(source.browser.tab(first).is_some());
        }
    }

    #[test]
    fn a_still_incoming_tab_at_the_lists_edge_scrolls_the_destination() {
        use crate::tab::TabSection;

        let source = AppState::new(Some("source.example"));
        let mut destination = AppState::new(Some("destination.example"));
        for index in 0..40 {
            destination
                .browser
                .open_tab(&format!("tab-{index}.example"))
                .unwrap();
        }
        let incoming = source.browser.active_tab().map(Tab::id).unwrap();
        let mut runtime = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (900.0, 640.0),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);
        runtime.frame(0.0);
        let rect =
            |runtime: &elaris_ui::Runtime<AppState>, key: &str| runtime.presented(key).unwrap().0;
        // Asks for the very next frame, as it must to keep moving on its own.
        let wants_next_frame = |runtime: &elaris_ui::Runtime<AppState>| {
            runtime
                .wake_deadline()
                .is_some_and(|at| at <= runtime.clock)
        };
        let [x, y, w, h] = rect(&runtime, "tabs-scroll");
        let point = [x + 0.5 * w, y + h - 10.0];
        DRAG.set(Some(IncomingDrag {
            source: source.window_id,
            destination: runtime.state.window_id,
            tab: incoming,
            grouped: false,
            point,
            visual: DragVisual {
                horizontal: false,
                tab: incoming,
                section: TabSection::Regular,
                to: point,
                to_size: [w, 34.0],
                settling: false,
                tile: false,
            },
            phase: Phase::Hovering,
            deadline: None,
        }));
        let before = rect(&runtime, "tabs-scroll-content")[1];
        for _ in 0..20 {
            runtime.update_if(poll);
            runtime.frame(1.0 / 60.0);
        }
        let held = rect(&runtime, "tabs-scroll-content")[1];
        let asked = wants_next_frame(&runtime);
        clear(source.window_id);
        for _ in 0..10 {
            runtime.update_if(poll);
            runtime.frame(1.0 / 60.0);
        }
        let left = rect(&runtime, "tabs-scroll-content")[1];
        assert!(before - held > 40.0, "{before} then {held}");
        assert!(asked && !wants_next_frame(&runtime));
        assert!((held - left).abs() < 0.5, "{held} then {left}");
    }

    #[test]
    fn a_drag_returning_to_a_horizontal_window_uses_one_destination_frame() {
        use crate::tab::TabSection;
        let source = AppState::new(Some("source.example"));
        let mut destination = AppState::new(Some("destination.example"));
        destination.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
        destination.browser.set_display(144.0.into());
        for i in 0..42 {
            destination
                .browser
                .open_tab(&format!("{i}.example"))
                .unwrap();
        }
        let first = destination.browser.tabs()[0].id();
        destination.activate(first);
        let mut window = elaris_ui::Runtime::new(
            destination,
            crate::ui::view,
            (900.0, 640.0),
            elaris_ui::Env::default(),
        );
        window.poll = Some(crate::app::poll);
        window.frame(0.0);
        window.frame(1.0);
        window.frame(0.0);
        let tab = source.browser.active_tab().unwrap().id();
        let [x, y, w, h] = window
            .presented(crate::ui::horizontal_tabs::SCROLL)
            .unwrap()
            .0;
        let point = [x + w, y + h / 2.0];
        for _ in 0..2 {
            DRAG.set(Some(IncomingDrag {
                source: source.window_id,
                destination: window.state.window_id,
                tab,
                grouped: false,
                point,
                visual: DragVisual {
                    horizontal: true,
                    tab,
                    section: TabSection::Regular,
                    to: point,
                    to_size: [28., 28.],
                    settling: false,
                    tile: false,
                },
                phase: Phase::Hovering,
                deadline: None,
            }));
            let before = window.state.tab_drag.scroll_live().get()[0];
            window.frame(1.0 / 144.0);
            let after = window.state.tab_drag.scroll_live().get()[0];
            clear(source.window_id);
            window.frame(0.25);
            let step = crate::ui::theme::TAB_DRAG_SCROLL_MAX / 144.0;
            assert!(
                (after - before - step).abs() < 0.05,
                "{before} to {after}, expected {step}"
            );
        }
    }

    #[test]
    fn expired_release_clears_preview_without_removing_the_source_tab() {
        let source = AppState::new(Some("one.example"));
        let mut destination = AppState::new(None);
        let tab = source.browser.active_tab().unwrap().id();
        let target = TabDropTarget {
            section: crate::tab::TabSection::Regular,
            index: 0,
            folder: None,
            slot: None,
        };
        destination.tab_drag.set_incoming(Some((tab, target)));
        DRAG.set(Some(IncomingDrag {
            source: source.window_id,
            destination: destination.window_id,
            tab,
            grouped: false,
            point: [30.0, 130.0],
            visual: DragVisual {
                horizontal: false,
                tab,
                section: target.section,
                to: [30.0, 130.0],
                to_size: [220.0, 34.0],
                settling: false,
                tile: false,
            },
            phase: Phase::Ready(target),
            deadline: Some(Instant::now()),
        }));
        assert!(poll(&mut destination, &mut Tx::default()));
        assert!(DRAG.get().is_none());
        assert!(
            destination
                .tab_drag
                .preview_items(destination.browser.shown_tabs(), target.section)
                .is_empty()
        );
        assert!(source.browser.tab(tab).is_some());
    }
}
