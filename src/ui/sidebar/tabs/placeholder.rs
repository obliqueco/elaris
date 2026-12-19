// SPDX-License-Identifier: GPL-3.0-only

//! Placeholder slots shown while a tab is dragged: the drop target and the source's vacated slot.

use elaris_ui::tok::type_;
use elaris_ui::{El, Spring, el, row, text};

use super::drag_handler::tab_drag_handler;
use crate::app::AppState;
use crate::tab::{TabId, TabSection};
use crate::ui::split_tabs::group_key;
use crate::ui::theme::{self, Theme};

#[allow(clippy::too_many_arguments)]
pub(super) fn drop_placeholder(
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
            .motion(motion)
            .position_in_set(index + 1, count)
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state.tab_drag.record_placeholder(section, rect);
                tx.live_only();
            });
        if same_section {
            slot = held_slot(slot, tab, members, Some(width));
        }
        slot
    } else {
        let mut slot = el()
            .key(match (same_section, section) {
                (true, _) => format!("tab-{}", tab.raw()),
                (false, TabSection::Pinned) => "pinned-drop-placeholder".to_owned(),
                (false, _) => "regular-drop-placeholder".to_owned(),
            })
            .w_full()
            .h(theme::ROW_HEIGHT)
            .radius(theme::ROW_RADIUS)
            .continuous_corners()
            .fill(theme.tab_drop_indicator)
            .opacity(0.28)
            .motion(motion)
            .position_in_set(index + 1, count)
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state.tab_drag.record_placeholder(section, rect);
                tx.live_only();
            });
        if same_section {
            slot = held_slot(slot, tab, members, None);
        }
        slot
    }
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
    let (key, width, height) = if section == TabSection::Favourite {
        (
            format!("favourite-{}", tab.raw()),
            width,
            theme::FAVOURITE_TILE_HEIGHT,
        )
    } else {
        (format!("tab-{}", tab.raw()), 0.0, theme::ROW_HEIGHT)
    };
    let slot = el().key(key).h(height).position_in_set(index + 1, count);
    let width = (width > 0.0).then_some(width);
    let slot = match width {
        Some(width) => slot.w(width),
        None => slot.w_full(),
    };
    held_slot(slot, tab, members, width)
}

/// The slot that takes over the pressed row's drag. A split pair's slot stays inside the group's
/// key, so the held press keeps its place in the tree and the drag goes on. That key is as wide
/// as the slot: `width` for a favourite tile, else the full row.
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
