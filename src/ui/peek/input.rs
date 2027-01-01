// SPDX-License-Identifier: GPL-3.0-only

//! Routes pointer, wheel, and keyboard input for Peek and its backdrop.

use elaris::engine_api::{LinkClick, MouseKind};
use elaris_ui::{El, Phase, PointerButton, Transition, el};

use crate::app::AppState;
use crate::browser::peek;
use crate::tab::TabId;
use crate::ui::theme::Theme;
use crate::ui::viewport;

use super::{PAGE, dismiss};

pub(super) fn webpage(id: TabId) -> El {
    page_input(id, PAGE).label("Preview webpage")
}

pub(in crate::ui) fn page_input(id: TabId, key: &'static str) -> El {
    el().key(key)
        .w_full()
        .h_full()
        .focusable(true)
        .no_focus_ring()
        .pointer_buttons([PointerButton::Middle])
        .on_drag(move |state: &mut AppState, drag, tx| {
            if drag.phase == Phase::Down {
                tx.focus(key, false);
            } else if drag.phase == Phase::Move {
                tx.live_only();
            }
            if state.browser.drag_page(
                id,
                viewport::mouse_kind(drag.phase, drag.cancelled()),
                [drag.x, drag.y],
                tx.button(),
                drag.mods,
                drag.clicks,
            ) {
                // A transformed Peek card's local point is in Ladybird's unscaled coordinates.
                let [x, y] = drag.window_point();
                let [left, top, _, _] = state.split_rect;
                state.browser.record_peek_origin(id, [x - left, y - top]);
            }
        })
        .on_pointer_move_local(move |state: &mut AppState, pointer, tx| {
            state
                .browser
                .hover_page(id, MouseKind::Move, [pointer.x, pointer.y], tx.mods());
            tx.live_only();
        })
        .on_hover_change(move |state: &mut AppState, inside, tx| {
            let changed = !inside
                && state
                    .browser
                    .hover_page(id, MouseKind::Leave, [0.0; 2], tx.mods());
            if !changed {
                tx.live_only();
            }
        })
        .on_wheel(move |state: &mut AppState, wheel, tx| {
            if state.browser.swipe().is_none() {
                tx.live_only();
            }
            state.browser.wheel_page(id, wheel);
            true
        })
        .on_magnify(move |state: &mut AppState, magnify, tx| {
            if !magnify.wheel || state.browser.swipe().is_none() {
                tx.live_only();
            }
            state.browser.pinch_page(id, magnify, tx.mods());
            true
        })
        .on_focus_lost(AppState::cancel_pending_key_menu)
        .on_key(viewport::page_key)
        .on_key_up(|state: &mut AppState, key, tx| {
            tx.live_only();
            state.browser.key(key, false, false, tx.physical_key())
        })
}

/// A transparent hit target under the panel catches dismissals without altering sidebar layout.
pub(in crate::ui) fn backdrop(theme: &Theme) -> El {
    el().key("peek-backdrop")
        .fill(theme.overlay_scrim)
        .transition(Transition::opacity())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .a11y_hidden()
        .pointer_buttons([PointerButton::Middle])
        .on_secondary_press(|state: &mut AppState, _, tx| {
            dismiss(state, tx);
        })
        .on_wheel(|_: &mut AppState, _, _| true)
        .on_drag(|state: &mut AppState, drag, tx| {
            let point = drag.window_point();
            if drag.phase == Phase::Down {
                if tx.button() == PointerButton::Primary
                    && peek::link_click(state.browser.peek_click, drag.mods) == LinkClick::Peek
                    && let Some(side) = pane_at(state, point)
                {
                    drag.data = side as f32 + 1.0;
                } else {
                    dismiss(state, tx);
                    return;
                }
            }
            if drag.data == 0.0 {
                return;
            }
            let side = drag.data as usize - 1;
            if let Some(Some(id)) = state.browser.visible_tabs().get(side).copied()
                && let Some(&[x, y, _, _]) = pane_rects(state).get(side)
            {
                state.browser.drag_page(
                    id,
                    viewport::mouse_kind(
                        drag.phase,
                        drag.cancelled()
                            || peek::link_click(state.browser.peek_click, drag.mods)
                                != LinkClick::Peek,
                    ),
                    [point[0] - x, point[1] - y],
                    tx.button(),
                    drag.mods,
                    drag.clicks,
                );
            }
            if drag.phase == Phase::Up {
                dismiss(state, tx);
            }
        })
}

fn pane_rects(state: &AppState) -> Vec<[f32; 4]> {
    let panes = state.browser.visible_tabs();
    if let Some(split) = state.browser.displayed_split() {
        (0..panes.len())
            .map(|index| split.pane_rect(state.split_rect, index))
            .collect()
    } else {
        vec![state.split_rect]
    }
}

fn pane_at(state: &AppState, [x, y]: [f32; 2]) -> Option<usize> {
    let panes = state.browser.visible_tabs();
    pane_rects(state)
        .into_iter()
        .enumerate()
        .find_map(|(side, [left, top, w, h])| {
            let tab = state.browser.tab(panes[side]?)?;
            (x >= left && x < left + w && y >= top && y < top + h && !tab.is_internal())
                .then_some(side)
        })
}
