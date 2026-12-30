// SPDX-License-Identifier: GPL-3.0-only

//! Section rendering for the sidebar: the favourites grid, the pinned and regular tab lists, and their dividers and new-tab button.

use elaris_ui::tok::type_;
use elaris_ui::{El, GrowthSpec, MotionSource, col, el, icon, row, text};

use super::line_view;
use super::placeholder::{
    drop_boxes, drop_placeholder, outgoing_slot, peer_slot, pin_spot, source_placeholder,
};
use super::row::{favourite_split_tile, tab_tile};
use crate::app;
use crate::app::AppState;
use crate::tab::{FolderId, TabId, TabSection};
use crate::ui::components::controls::{CommandHint, keyboard_reachable, row_button};
use crate::ui::components::rule::hairline;
use crate::ui::icons;
use crate::ui::sidebar::drag::{
    PreviewItem, RowKind, favourite_columns, favourite_row_ranges, favourite_tile_width,
};
use crate::ui::split_tabs::{Unit, units};
use crate::ui::theme::{self, Theme};

pub(super) fn favourites(
    state: &AppState,
    active: Option<TabId>,
    items: &[PreviewItem],
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let motion = theme::spatial_motion(reduced_motion, theme::TAB_REORDER_MOTION);
    let content_width = super::content_width(state);
    let columns = favourite_columns(content_width);
    let tabs: std::collections::HashMap<_, _> = state
        .browser
        .section_tabs(TabSection::Favourite)
        .map(|tab| (tab.id(), tab))
        .collect();
    let units = units(state, TabSection::Favourite, items);
    let ranges = favourite_row_ranges(units.len(), columns);
    let mut outgoing = state
        .tab_drag
        .outgoing_tab(TabSection::Favourite)
        .map(|tab| outgoing_slot(state, tab, TabSection::Favourite));
    if units.is_empty() {
        return el()
            .key("favourites-section")
            .absolute(0.0, 0.0)
            .a11y_hidden()
            .child(el().key("favourites-grid").children(outgoing));
    }
    let mut grid = col()
        .key("favourites-grid")
        .w_full()
        .gap(theme::FAVOURITE_GAP)
        .growth(GrowthSpec {
            spring: motion,
            ..GrowthSpec::default()
        })
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_favourite_grid(rect);
            tx.live_only();
        });
    let mut landing = Vec::new();
    for (row_index, range) in ranges.iter().enumerate() {
        let row_count = range.len();
        let width = favourite_tile_width(content_width, row_count);
        let mut tile_row = row()
            .children(outgoing.take())
            .w_full()
            .gap(theme::FAVOURITE_GAP)
            .motion(motion)
            .animate_layout();
        for index in range.clone() {
            let item = match &units[index] {
                Unit::Split(split) => {
                    let tile = favourite_split_tile(
                        state,
                        split,
                        index,
                        units.len(),
                        width,
                        motion,
                        theme,
                    );
                    tile_row = tile_row.child(tile);
                    continue;
                }
                Unit::Item(item) => *item,
            };
            if let PreviewItem::DropSlot(..) | PreviewItem::PeerSlot(_) = item {
                landing.push([
                    (index - range.start) as f32 * (width + theme::FAVOURITE_GAP),
                    row_index as f32 * (theme::FAVOURITE_TILE_HEIGHT + theme::FAVOURITE_GAP),
                    width,
                    theme::FAVOURITE_TILE_HEIGHT,
                ]);
            }
            let tile = match item {
                PreviewItem::Tab(id) => tabs.get(&id).map_or_else(el, |tab| {
                    tab_tile(
                        state,
                        tab,
                        TabSection::Favourite,
                        Some(id) == active,
                        index,
                        units.len(),
                        width,
                        motion,
                        theme,
                    )
                }),
                PreviewItem::PeerSlot(id) => peer_slot(state, id, TabSection::Favourite, width),
                PreviewItem::SourceSlot(id) => source_placeholder(
                    id,
                    state.tab_drag.members(id),
                    TabSection::Favourite,
                    index,
                    units.len(),
                    width,
                ),
                PreviewItem::DropSlot(id, same_section) => drop_placeholder(
                    state,
                    id,
                    state.tab_drag.members(id),
                    same_section,
                    TabSection::Favourite,
                    index,
                    units.len(),
                    width,
                    motion,
                    theme,
                ),
            };
            tile_row = tile_row.child(tile);
        }
        grid = grid.child(tile_row);
    }
    col()
        .key("favourites-section")
        .w_full()
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_section_rect(TabSection::Favourite, rect);
            tx.live_only();
        })
        .children(
            drop_boxes(
                state,
                TabSection::Favourite,
                landing,
                theme::FAVOURITE_TILE_RADIUS,
                1.0,
                theme,
            )
            .map(El::continuous_corners),
        )
        .child(grid)
        .diagnostic_animation_source(MotionSource::Favourites)
}

pub(super) fn divider_height(clear: bool) -> f32 {
    let height = if clear {
        type_::LABEL.line_px().max(theme::SIDEBAR_CLEAR_ICON)
    } else {
        crate::ui::components::rule::HAIRLINE
    };
    height + 2.0 * theme::SIDEBAR_DIVIDER_PADDING
}

/// A hairline between sidebar sections, from the rows' icon column to their trailing icon. Its
/// vertical spacing comes from `SIDEBAR_DIVIDER_PADDING` alone.
/// With `clear`, the hairline ends in a button that clears regular tabs, which shows while the
/// pointer is on the sidebar.
pub(super) fn divider(state: &AppState, key: &'static str, clear: bool, theme: &Theme) -> El {
    row()
        .key(key)
        .w_full()
        .px(theme::ROW_PADDING)
        .py(theme::SIDEBAR_DIVIDER_PADDING)
        .gap(theme::ROW_GAP)
        .center_y()
        .child(hairline(theme.overlay_border).grow(1.0))
        .children(clear.then(|| clear_slot(state, theme)))
}

/// The clear button's place at the end of the divider, which the hairline runs on through while
/// the button is hidden. Hiding only changes what is painted, so no row moves and the button
/// stays in the tab order and the accessibility tree. Focus shows it too, and so does touch,
/// which has no hover.
fn clear_slot(state: &AppState, theme: &Theme) -> El {
    let touch = state.hover_none.get();
    let rest = if touch || state.sidebar.clear_focused {
        1.0
    } else {
        0.0
    };
    row()
        // A new key drops the press of the tap that brings the button up, which hit a bare line.
        .key(if touch {
            "clear-tabs-touch-slot"
        } else {
            "clear-tabs-slot"
        })
        .center_y()
        .child(
            col()
                .key("clear-tabs-line")
                .pin(Some(-theme::ROW_GAP), Some(0.0), Some(0.0), Some(0.0))
                .justify_center()
                .child(hairline(theme.overlay_border))
                .group_opacity(1.0 - rest, 0.0)
                .inert()
                .a11y_hidden(),
        )
        .child(clear_button(touch, theme).group_opacity(rest, 1.0))
}

/// The divider's trailing button that closes every regular tab, leaving favourites open.
/// Unless it shows for `touch`, a tap finds it hidden and does nothing.
fn clear_button(touch: bool, theme: &Theme) -> El {
    keyboard_reachable(row())
        .key("clear-tabs")
        .gap(theme::SIDEBAR_CLEAR_GAP)
        .center_y()
        .press_scale(theme::PRESS_SCALE)
        .focus_ring(theme::FOCUS_WIDTH, 2.0, theme.focus)
        .focus_ring_radius(theme::ICON_BUTTON_RADIUS)
        .label("Clear tabs")
        .hover_group()
        .child(
            icon(&icons::ARROW_DOWN, theme::SIDEBAR_CLEAR_ICON)
                .color(theme.text_muted)
                .group_color(theme.text),
        )
        .child(
            text("Clear")
                .font(type_::LABEL)
                .color(theme.text_muted)
                .group_color(theme.text)
                .single_line(),
        )
        .on_focus_within_change(|state: &mut AppState, focused, _| {
            state.sidebar.clear_focused = focused;
        })
        .on_press_tx(move |state: &mut AppState, tx| {
            if touch || !tx.touch_tap() {
                state.clear_inactive_tabs();
            }
        })
}

/// The button that opens a new tab, at the top or bottom of the tab list.
pub(super) fn new_tab_button(theme: &Theme) -> El {
    row_button(
        "new-tab",
        icon(&icons::PLUS, theme::ICON).color(theme.text_muted),
        "New Tab",
        theme.text_muted,
        theme,
    )
    .hover(theme.hover)
    .command_hint(crate::shortcuts::Shortcut::NewTab)
    .on_press_tx(app::open_new_tab_omnibox)
    .on_secondary_press(app::open_new_tab_menu)
}

/// Whether the Pinned section shows a spot to drop into: a tab is dragged over a window with no
/// pinned tabs, which private windows never keep.
pub(super) fn shows_pin_spot(state: &AppState) -> bool {
    !state.browser.private
        && state.tab_drag.drag_over()
        && state.browser.section_root(TabSection::Pinned).is_empty()
}

/// Whether a dragged selection takes every pinned row elsewhere, which leaves the section at most
/// the held tab's press. It then takes no room, as after the drop.
pub(super) fn pinned_emptied(state: &AppState) -> bool {
    let section = TabSection::Pinned;
    let drag = &state.tab_drag;
    !state.browser.section_root(section).is_empty()
        && drag.landing_rows().is_some_and(|(to, _)| to != section)
        && drag
            .preview_rows(section, &state.folder_outline(section))
            .len()
            == usize::from(drag.gathered_away(section).is_some())
}

/// The key of the growth row that holds one line of a pinned or regular list. A tab or folder
/// keeps its line while it turns into its drag slot, so the held press keeps its place in the
/// tree. A slot for something from the other section is the section's own, as its source keeps
/// the held line. A split shown whole keys its line by its first pane, whichever pane is pressed.
/// `prefix` keeps another list's lines apart from the sidebar's.
pub(in crate::ui) fn line_key(
    state: &AppState,
    section: TabSection,
    kind: RowKind,
    dragged_folder: Option<FolderId>,
    prefix: &str,
) -> String {
    let line_tab = |id: TabId| {
        crate::ui::split_tabs::members(state, section, id)
            .or_else(|| crate::app::cross_window_drag::incoming_members(id))
            .and_then(|panes| panes.first().copied())
            .unwrap_or(id)
    };
    match (kind, dragged_folder) {
        (RowKind::Item(PreviewItem::DropSlot(_, false)), _) => {
            format!("{prefix}{section:?}-drop-line")
        }
        (RowKind::Header(folder), _)
        | (RowKind::Item(PreviewItem::SourceSlot(_) | PreviewItem::DropSlot(..)), Some(folder)) => {
            format!("{prefix}folder-line-{}", folder.raw())
        }
        (
            RowKind::Item(
                PreviewItem::Tab(id)
                | PreviewItem::PeerSlot(id)
                | PreviewItem::SourceSlot(id)
                | PreviewItem::DropSlot(id, true),
            ),
            _,
        ) => format!("{prefix}tab-line-{}", line_tab(id).raw()),
    }
}

/// The rows of the pinned or regular tab list.
pub(super) fn section_rows(
    state: &AppState,
    section: TabSection,
    active: Option<TabId>,
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let (rows_key, section_key, list_label) = match section {
        TabSection::Pinned => ("pinned-rows", "pinned-section", "Pinned tabs"),
        TabSection::Regular | TabSection::Favourite => ("regular-rows", "regular-section", "Tabs"),
    };
    let motion = theme::spatial_motion(reduced_motion, theme::TAB_REORDER_MOTION);
    let section_holder = col().key(section_key).w_full();
    // Measure the actual rows for drops, not the spacing the holder folds with.
    let rows = col()
        .key(rows_key)
        .folds_from_bottom()
        .role("tablist")
        .label(list_label)
        .focus_group()
        .w_full()
        .motion(motion)
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            state.tab_drag.set_section_rect(section, rect);
            tx.live_only();
        })
        .growth(GrowthSpec {
            spring: theme::spatial_motion(reduced_motion, theme::TAB_PRESENCE_MOTION),
            edge: theme::TAB_PRESENCE_EDGE,
        });
    if section == TabSection::Pinned && shows_pin_spot(state) {
        let targeted = !state
            .tab_drag
            .preview_items(state.browser.shown_tabs(), section)
            .is_empty();
        return section_holder.child(rows.child(pin_spot(targeted, motion, theme).arrives_whole()));
    }
    let (rows, drop_boxes) =
        line_view::populate(rows, state, section, active, theme, reduced_motion);
    section_holder.children(drop_boxes).child(rows)
}
