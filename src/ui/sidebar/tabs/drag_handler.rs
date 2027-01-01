// SPDX-License-Identifier: GPL-3.0-only

//! Pointer handling for dragging a tab: pressing, moving, and releasing it into a new place.

use elaris_core::settings::NewTabPosition;
use elaris_ui::El;

use crate::app::AppState;
use crate::app::cross_window_drag::{self, Destination};
use crate::platform::haptics::{self, Haptic};
use crate::tab::{FolderId, Tab, TabId};
use crate::ui::TabDragMoveResult;
use crate::ui::sidebar::hover;
use crate::ui::theme;

pub(in crate::ui) fn tab_drag_handler(
    row: El,
    id: TabId,
    members: impl Fn(&AppState) -> Vec<TabId> + 'static,
) -> El {
    row.on_drag(move |state: &mut AppState, drag, tx| match drag.phase {
        _ if state.tab_drag.press_incoming(id, drag) => {}
        elaris_ui::Phase::Down => {
            if state.tab_drag.is_incoming_settle(id) {
                tx.instant();
            }
            let members = members(state);
            let selection = state.dragged_selection(&members);
            hover::dismiss(state);
            state.sync_folder_outline();
            let favourite_splits = crate::ui::split_tabs::favourite_splits(state);
            state.tab_drag.set_favourite_splits(favourite_splits);
            // A split drags as one card the size of its item, held where the pointer pressed it.
            let group = (members.len() > 1)
                .then(|| {
                    let item = state.tab_drag.group_rect(members[0])?;
                    let own = state.tab_drag.tab_rect(id)?;
                    (drag.w < item[2]).then_some((item, own))
                })
                .flatten();
            let (grab, size) = match group {
                Some((item, own)) => (
                    [
                        drag.start_x + own[0] - item[0],
                        drag.start_y + own[1] - item[1],
                    ],
                    [item[2], item[3]],
                ),
                None => ([drag.start_x, drag.start_y], [drag.w, drag.h]),
            };
            state.tab_drag.press_members(
                id,
                members,
                state.browser.shown_tabs(),
                drag.window_point(),
                grab,
                size,
            );
            let landing = state.browser.joined_rows(&selection);
            state.tab_drag.press_selection(&selection, landing);
            if state.settings.new_tab_position != NewTabPosition::Bottom {
                state.tab_drag.set_new_tab_rect(None);
            }
        }
        elaris_ui::Phase::Move => move_tab_drag(state, id, drag, tx),
        elaris_ui::Phase::Up => {
            #[cfg(elaris_ui = "macos")]
            crate::platform::macos::drag_overlay::hide(state.window_id);

            #[cfg(target_os = "linux")]
            if cross_window_drag::wayland::active(state.window_id) {
                // Transferring the grab to the compositor cancels the local capture.
                return;
            }
            if !state.tab_drag.is_dragging()
                && crate::app::cross_window_drag::release_pending(state.window_id)
            {
                return;
            }

            let destination = if drag.cancelled() {
                Destination::Cancel
            } else if state.tab_drag.is_dragging() && state.tab_drag.selection().is_empty() {
                cross_window_drag::destination(state, drag)
            } else {
                Destination::Local
            };
            let dragged = finish_tab_drag(state, id, drag.window_point(), destination, tx);
            if !dragged
                && drag.clicks == 2
                && !drag.cancelled()
                && state
                    .browser
                    .tab(id)
                    .is_some_and(|tab| crate::ui::tab_name::inline(state, tab))
            {
                state.start_tab_rename(id, tx);
            }
        }
    })
}

pub(crate) fn move_tab_drag(
    state: &mut AppState,
    id: TabId,
    drag: &elaris_ui::Drag,
    tx: &mut elaris_ui::Tx,
) {
    #[cfg(target_os = "linux")]
    let was_active = state.tab_drag.is_dragging();
    let result = state
        .tab_drag
        .move_to(state.browser.shown_tabs(), drag.window_point());
    let active = state.tab_drag.is_dragging();
    // The card, not this row, says whether a split moves: a split that loses a tab
    // mid-drag rebuilds the held row as a lone tab.
    let grouped = state.tab_drag.card_members().len() > 1;
    // A selection moves within the tab lists only.
    let alone = state.tab_drag.selection().is_empty();
    let left_source = active
        && alone
        && state.horizontal_tabs()
        && !state.browser.contains_window_point(drag.window_point());
    #[cfg(target_os = "linux")]
    if active
        && alone
        && (cross_window_drag::wayland::active(state.window_id)
            || !was_active && cross_window_drag::wayland::handoff(state, drag, tx))
    {
        let outside_changed = !was_active && state.tab_drag.set_outside(left_source);
        state.split_preview = None;
        tx.animated();
        if outside_changed || result == TabDragMoveResult::PreviewChanged {
            tx.motion(theme::TAB_REORDER_MOTION);
        }
        return;
    }
    let external = active
        && alone
        && cross_window_drag::track(
            state,
            id,
            grouped,
            cross_window_drag::locate(state.window_id, drag),
            false,
        );
    let outside = external || left_source;
    let outside_changed = state.tab_drag.set_outside(outside);
    if !active {
        crate::app::cross_window_drag::clear(state.window_id);
    }
    let preview = (active && alone && !outside)
        .then(|| crate::ui::viewport::drop_preview(state, id, grouped, drag.window_point()))
        .flatten();
    if state.split_preview != preview {
        state.split_preview = preview;
        tx.motion(theme::TAB_REORDER_MOTION);
    }
    if state.tab_drag.is_dragging() || result == TabDragMoveResult::Cancelled {
        tx.animated();
    }
    if outside_changed
        || matches!(
            result,
            TabDragMoveResult::PreviewChanged | TabDragMoveResult::Cancelled
        )
    {
        tx.motion(theme::TAB_REORDER_MOTION);
    }
}

pub(crate) fn finish_tab_drag(
    state: &mut AppState,
    id: TabId,
    point: [f32; 2],
    destination: Destination,
    tx: &mut elaris_ui::Tx,
) -> bool {
    let grouped = state.tab_drag.card_members().len() > 1;
    let alone = state.tab_drag.selection().is_empty();
    let stale = state.tab_drag.is_dragging()
        && (!state.browser.carries(id, state.tab_drag.card_members())
            || state.tab_drag.rows_changed(&state.browser));
    let destination = if stale {
        Destination::Cancel
    } else {
        destination
    };
    let local = state.tab_drag.is_dragging() && matches!(destination, Destination::Local);
    if local && (!grouped || !alone) {
        state.tab_drag.move_to(state.browser.shown_tabs(), point);
    }
    let external = if let Destination::Window(window, point) = destination {
        cross_window_drag::track(state, id, grouped, Some((window, point)), true)
    } else {
        cross_window_drag::clear(state.window_id);
        if let Destination::Desktop(target) = destination {
            crate::app::detach::release(state, id, grouped, target);
        }
        false
    };
    state.tab_drag.set_outside(external);
    let target = (local && alone)
        .then(|| crate::ui::viewport::drop_preview(state, id, grouped, point))
        .flatten();
    // Dropping a split on its own pages does not change the layout, but the page
    // still consumes the drop. Don't animate a duplicate split card over the pages.
    let page_owns_drop = target.is_some()
        || (local && alone && grouped && crate::ui::viewport::over_page(state, point));
    state.split_preview = None;
    let (was_dragging, drop) = state
        .tab_drag
        .end(state.browser.shown_tabs(), !local || page_owns_drop);
    if page_owns_drop {
        state.tab_drag.cancel();
    }
    if let Some(target) = target {
        match target {
            crate::ui::viewport::DropPreview::Side(side) => {
                state.place_split_tab(id, side);
            }
            // A whole split dropped on the page comes on screen as it is. Parking
            // first closes an open picker, which would otherwise take just this tab.
            crate::ui::viewport::DropPreview::Page => {
                state.browser.park_split();
                state.browser.activate_tab(id);
                state.refresh_active_page();
            }
        }
        haptics::play(Haptic::Snap);
        tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
    }
    if let Some(drop) = drop {
        let commit = if alone {
            AppState::commit_tab_move_group
        } else {
            AppState::commit_exact_tab_move
        };
        match commit(
            state,
            &drop.tabs,
            drop.target.section,
            drop.target.index,
            drop.target.folder,
            drop.target.slot,
        ) {
            Ok(()) => {
                haptics::play(Haptic::Tap);
                state.announce_hidden_favourite(&drop.tabs, tx);
            }
            Err(error) => state.tab_move_failed(&error, tx),
        }
    }
    if was_dragging {
        if page_owns_drop {
            tx.instant();
        } else {
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
        }
        tx.wake_after(std::time::Duration::ZERO);
    }
    was_dragging
}

/// Drags a folder whole by its header, into another folder or between pinned and regular
/// tabs. It does not leave the window.
pub(in crate::ui) fn folder_drag_handler(row: El, folder: FolderId) -> El {
    row.on_drag(move |state: &mut AppState, drag, tx| match drag.phase {
        elaris_ui::Phase::Down => {
            hover::dismiss(state);
            state.sync_folder_outline();
            let Some(section) = state.browser.folder_section(folder) else {
                return;
            };
            let members = state.browser.folder_tabs(folder).map(Tab::id).collect();
            state.tab_drag.press_folder(
                folder,
                section,
                members,
                state.browser.shown_tabs(),
                drag.window_point(),
                [drag.start_x, drag.start_y],
                [drag.w, drag.h],
            );
        }
        elaris_ui::Phase::Move => {
            let result = state
                .tab_drag
                .move_to(state.browser.shown_tabs(), drag.window_point());
            if state.tab_drag.is_dragging() || result == TabDragMoveResult::Cancelled {
                tx.animated();
            }
            if matches!(
                result,
                TabDragMoveResult::PreviewChanged | TabDragMoveResult::Cancelled
            ) {
                tx.motion(theme::TAB_REORDER_MOTION);
            }
        }
        elaris_ui::Phase::Up => {
            let cancelled = drag.cancelled();
            if !cancelled && state.tab_drag.is_dragging() {
                state
                    .tab_drag
                    .move_to(state.browser.shown_tabs(), drag.window_point());
            }
            let (was_dragging, drop) = state.tab_drag.end(state.browser.shown_tabs(), cancelled);
            if let Some(drop) = drop
                && let Some(folder) = drop.folder
            {
                let target = drop.target;
                let slot = target.slot.unwrap_or(usize::MAX);
                if state
                    .browser
                    .move_folder_to(folder, target.section, target.folder, slot)
                {
                    haptics::play(Haptic::Tap);
                    state.persist_session_if_changed();
                }
            }
            if was_dragging {
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
                tx.wake_after(std::time::Duration::ZERO);
            }
        }
    })
}
