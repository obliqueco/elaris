// SPDX-License-Identifier: GPL-3.0-only

//! Placeholder slots shown while a tab is dragged: the drop target and the source's vacated slot.

use elaris_ui::tok::type_;
use elaris_ui::{El, Spring, Transition, el, row, text};

use super::drag_handler::tab_drag_handler;
use crate::app::AppState;
use crate::tab::{TabId, TabSection};
use crate::ui::split_tabs::group_key;
use crate::ui::theme::{self, Theme};

/// How strongly a list's drop boxes show.
pub(super) const ROW_BOX_OPACITY: f32 = 0.28;

/// The slot a drop lands in: `width` wide for a tile, or the full row of a list when it is 0.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop_placeholder(
    state: &AppState,
    tab: TabId,
    members: Vec<TabId>,
    same_section: bool,
    section: TabSection,
    index: usize,
    count: usize,
    width: f32,
    motion: Spring,
    theme: &Theme,
) -> El {
    if section == TabSection::Favourite {
        let mut slot = el()
            .key(if same_section {
                format!("favourite-{}", tab.raw())
            } else {
                "favourites-drop-placeholder".to_owned()
            })
            .w(width)
            .h(theme::FAVOURITE_TILE_HEIGHT)
            .radius(theme::FAVOURITE_TILE_RADIUS)
            .continuous_corners()
            .fill(theme.tab_drop_indicator)
            .opacity(if slot_shows_box(state) { 1.0 } else { 0.0 })
            .motion(motion)
            .position_in_set(index + 1, count)
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state.tab_drag.record_placeholder(section, rect);
                tx.live_only();
            });
        if same_section {
            slot = held_slot(slot, tab, members, Some(width));
        }
        clear_at_once(state, slot)
    } else {
        let mut slot = el()
            .key(match (same_section, section) {
                (true, _) => format!("tab-{}", tab.raw()),
                (false, TabSection::Pinned) => "pinned-drop-placeholder".to_owned(),
                (false, _) => "regular-drop-placeholder".to_owned(),
            })
            .h(theme::ROW_HEIGHT)
            .radius(theme::ROW_RADIUS)
            .continuous_corners()
            .fill(theme.tab_drop_indicator)
            .opacity(if slot_shows_box(state) {
                ROW_BOX_OPACITY
            } else {
                0.0
            })
            .motion(motion)
            .position_in_set(index + 1, count)
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state.tab_drag.record_placeholder(section, rect);
                tx.live_only();
            });
        let width = (width > 0.0).then_some(width);
        slot = match width {
            Some(width) => slot.w(width),
            None => slot.w_full(),
        };
        if same_section {
            slot = held_slot(slot, tab, members, width);
        }
        clear_at_once(state, slot)
    }
}

/// The boxes a dragged selection lands in, one at each of `rects` in the section. The slots they
/// cover stay blank, as each slot moves there from its row's old place while the boxes open whole
/// where they belong and glide between places as one. Their place is an offset because a list's
/// rows lay out at once, which would make a box placed by layout jump.
pub(in crate::ui) fn drop_boxes(
    state: &AppState,
    section: TabSection,
    rects: impl IntoIterator<Item = [f32; 4]>,
    radius: f32,
    opacity: f32,
    theme: &Theme,
) -> impl Iterator<Item = El> {
    let shows = !state.tab_drag.selection().is_empty() && state.tab_drag.box_shows();
    let motion = theme::spatial_motion(state.reduced_motion(), theme::TAB_REORDER_MOTION);
    let fill = theme.tab_drop_indicator;
    rects
        .into_iter()
        .filter(move |_| shows)
        .enumerate()
        .map(move |(index, [x, y, w, h])| {
            el().key(format!("{section:?}-drop-box-{index}"))
                .absolute(0.0, 0.0)
                .size(w, h)
                .offset(x, y)
                .offset_motion(motion)
                .radius(radius)
                .fill(fill)
                .opacity(opacity)
                .motion(motion)
                .animate_layout()
                .transition(Transition::none())
                .inert()
                .a11y_hidden()
        })
}

/// Whether the slot of what is dragged shows the box itself: a selection has [`drop_boxes`].
pub(in crate::ui) fn slot_shows_box(state: &AppState) -> bool {
    state.tab_drag.box_shows() && state.tab_drag.selection().is_empty()
}

/// `slot` rid of its row's contents and colour as soon as a selection is picked up, so nothing fades
/// over the [`drop_boxes`] that lie behind it.
pub(in crate::ui) fn clear_at_once(state: &AppState, slot: El) -> El {
    if state.tab_drag.selection().is_empty() {
        slot
    } else {
        slot.motion(Spring::NONE).instant_changes()
    }
}

/// The room another row of a dragged selection takes where it lands: `width` wide for a tile, or
/// the full row of a list when it is 0.
pub(super) fn peer_slot(state: &AppState, tab: TabId, section: TabSection, width: f32) -> El {
    let slot = el()
        .key(super::tab_key(state, tab, section))
        .h(if section == TabSection::Favourite {
            theme::FAVOURITE_TILE_HEIGHT
        } else {
            theme::ROW_HEIGHT
        })
        .a11y_hidden();
    clear_at_once(
        state,
        if width > 0.0 {
            slot.w(width)
        } else {
            slot.w_full()
        },
    )
}

/// The spot a tab dragged over a window with no pinned tabs drops into to be pinned. It lights up
/// while the tab is over it, and keeps the drop placeholder's key so the dropped tab settles there.
pub(super) fn pin_spot(targeted: bool, motion: Spring, theme: &Theme) -> El {
    let label = "Drop here to pin";
    el().key("pinned-drop-placeholder")
        .w_full()
        .h(theme::ROW_HEIGHT)
        .center()
        .radius(theme::ROW_RADIUS)
        .continuous_corners()
        .fill(
            theme
                .tab_drop_indicator
                .alpha(if targeted { 0.28 } else { 0.10 }),
        )
        .border(1.0, theme.tab_drop_indicator.alpha(0.6))
        .border_dash(4.0, 3.0)
        .motion(motion)
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.record_placeholder(TabSection::Pinned, rect);
            tx.live_only();
        })
        .child(
            text(label)
                .font(type_::LABEL)
                .color(theme.tab_drop_indicator)
                .single_line(),
        )
}

pub(super) fn source_placeholder(
    tab: TabId,
    members: Vec<TabId>,
    section: TabSection,
    index: usize,
    count: usize,
    width: f32,
) -> El {
    let (key, height) = if section == TabSection::Favourite {
        (
            format!("favourite-{}", tab.raw()),
            theme::FAVOURITE_TILE_HEIGHT,
        )
    } else {
        (format!("tab-{}", tab.raw()), theme::ROW_HEIGHT)
    };
    let slot = el().key(key).h(height).position_in_set(index + 1, count);
    let width = (width > 0.0).then_some(width);
    let slot = match width {
        Some(width) => slot.w(width),
        None => slot.w_full(),
    };
    held_slot(slot, tab, members, width)
}

pub(in crate::ui) fn outgoing_slot(state: &AppState, tab: TabId, section: TabSection) -> El {
    let slot = el().key(super::tab_key(state, tab, section)).size(0.0, 0.0);
    held_slot(slot, tab, state.tab_drag.members(tab), Some(0.0))
        .absolute(0.0, 0.0)
        .a11y_hidden()
}

/// The slot that takes over the pressed row's drag. A split pair's slot stays inside the group's
/// key, so the held press keeps its place in the tree and the drag goes on. That key is as wide
/// as the slot: `width` for a tile, else the full row.
fn held_slot(slot: El, tab: TabId, members: Vec<TabId>, width: Option<f32>) -> El {
    let group = (members.len() > 1).then(|| group_key(members[0]));
    let slot = tab_drag_handler(slot, tab, move |_| members.clone());
    let Some(key) = group else { return slot };
    let group = row().key(key);
    match width {
        Some(width) => group.w(width),
        None => group.w_full(),
    }
    .child(slot)
}
