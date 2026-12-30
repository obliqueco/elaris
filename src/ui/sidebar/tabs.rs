// SPDX-License-Identifier: GPL-3.0-only

//! Persistent favourites and the scrollable pinned and regular tab lists.

use std::rc::Rc;

use elaris_ui::{Anim, El, GrowthSpec, MotionSource, ScrollSource, ScrollSpec, col};

use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::theme::{self, Theme};
use elaris_core::settings::NewTabPosition;
use elaris_session::spaces::SpaceId;

mod context_menu;
mod drag_handler;
#[cfg(target_os = "linux")]
pub(crate) use drag_handler::finish_tab_drag;
pub(crate) use drag_handler::move_tab_drag;
mod favicon_border;
mod folder;
mod holder;
mod icon;
mod line_view;
mod lines;
mod navigation;
mod overlay;
mod placeholder;
mod row;
mod sections;
mod split;

pub(crate) use context_menu::context_menu;
pub(in crate::ui) use context_menu::open_tab_menu;
pub(in crate::ui) use drag_handler::{folder_drag_handler, tab_drag_handler};
pub(in crate::ui) use folder::{folder_glyph, folder_key, name_field};
pub(in crate::ui) use icon::{
    Speaker, dim_if_asleep, favourite_split_fill, hint_if_asleep, tab_icon, tile_fill, with_audio,
};
pub(in crate::ui) use overlay::drag_overlay;
#[cfg(any(test, target_os = "macos"))]
pub(crate) use overlay::floating_drag_preview;
pub(in crate::ui) use placeholder::{
    clear_at_once, drop_boxes, measure_slot, outgoing_slot, slot_shows_box,
};
pub(in crate::ui) use row::{activate_pressed, close_pressed, end_button, spoken_label};
pub(in crate::ui) use sections::line_key;
use sections::{divider, favourites, new_tab_button, section_rows, shows_pin_spot};

/// Whether the sidebar shows pinned `tab` as an icon tile. A split shown whole keeps its row.
pub(in crate::ui) fn tiled(state: &AppState, tab: &Tab) -> bool {
    state.pinned_grid()
        && tab.section() == TabSection::Pinned
        && crate::ui::split_tabs::members(state, TabSection::Pinned, tab.id()).is_none()
}

pub(crate) fn reveal_tab(state: &AppState, tab: &Tab, tx: &mut elaris_ui::Tx) {
    use super::drag::{PreviewItem, RowKind};

    if state.horizontal_tabs() {
        tx.scroll_into_view_in(
            crate::ui::horizontal_tabs::SCROLL,
            crate::ui::horizontal_tabs::reveal_key(state, tab),
        );
        return;
    }
    if tab.section() == TabSection::Favourite {
        return;
    }
    if state.pinned_grid() && tab.section() == TabSection::Pinned {
        // The split's holder includes the gap above it. Reveal just the group, as the preview does.
        let key = crate::ui::split_tabs::members(state, tab.section(), tab.id()).map_or_else(
            || tab_key(state, tab.id(), tab.section()),
            |panes| crate::ui::split_tabs::group_key(panes[0]),
        );
        tx.scroll_into_view_in("tabs-scroll", key);
        return;
    }
    let row = RowKind::Item(PreviewItem::Tab(tab.id()));
    tx.scroll_into_view_in(
        "tabs-scroll",
        sections::line_key(state, tab.section(), row, None, ""),
    );
}

pub(crate) fn reveal_folder(
    state: &AppState,
    folder: crate::tab::FolderId,
    tx: &mut elaris_ui::Tx,
) {
    if state.horizontal_tabs() {
        tx.scroll_into_view_in(
            crate::ui::horizontal_tabs::SCROLL,
            format!("strip-folder-line-{}", folder.raw()),
        );
    } else {
        tx.scroll_into_view_in("tabs-scroll", format!("folder-line-{}", folder.raw()));
    }
}

pub(in crate::ui) fn covering_folder(state: &AppState, tab: &Tab) -> Option<crate::tab::FolderId> {
    use crate::browser::folders::LineKind;

    tab.folder()?;
    // The list reads this every frame, and an open folder hides nothing.
    let mut folders = state.browser.folders().iter();
    if !folders.any(|folder| folder.collapsed) {
        return None;
    }
    let mut target = LineKind::Tab(tab.id());
    for line in state.folder_outline(tab.section()).into_iter().rev() {
        if line.kind != target {
            continue;
        }
        if !line.hidden {
            return match target {
                LineKind::Header(id) => Some(id),
                LineKind::Tab(_) => None,
            };
        }
        target = LineKind::Header(line.parent?);
    }
    None
}

#[cfg(test)]
pub(crate) fn folder_icon_open(
    runtime: &elaris_ui::Runtime<AppState>,
    folder: crate::tab::FolderId,
) -> bool {
    let key = format!("{}-icon", folder_key(folder));
    let elements = runtime.elements();
    let mut icons = elements.iter().filter(|el| el.key.as_ref() == Some(&key));
    let icon = icons.next().expect("folder icon");
    assert!(icons.next().is_none());
    assert_eq!(icon.opacity, 1.0);
    match icon.test_id.as_deref() {
        Some("open") => true,
        Some("shut") => false,
        other => panic!("unknown folder icon state {other:?}"),
    }
}

fn content_width(state: &AppState) -> f32 {
    (state.sidebar.width - super::leading_padding(state) - super::trailing_padding(state)).max(0.0)
}

fn ghost_tabs(
    state: &AppState,
    space: SpaceId,
    section: TabSection,
) -> impl Iterator<Item = TabId> {
    let profile = state.browser.space_profile(space);
    state
        .browser
        .tabs()
        .iter()
        .filter(move |tab| {
            tab.section() == section && state.browser.tab_in_space(tab, space, profile)
        })
        .map(Tab::id)
}

/// Space above the list occupied by the grid, its divider and the gaps around the divider.
pub(super) fn favourites_height(state: &AppState, space: SpaceId) -> f32 {
    let count = ghost_tabs(state, space, TabSection::Favourite).count();
    if count == 0 {
        return 0.0;
    }
    let joined: usize = crate::ui::split_tabs::space_splits(state, space, TabSection::Favourite)
        .map(|panes| panes.len() - 1)
        .sum();
    let columns = super::drag::favourite_columns(content_width(state));
    let rows = (count - joined).div_ceil(columns) as f32;
    let pinned = state.browser.space_root(TabSection::Pinned, space);
    let clear = pinned.is_empty()
        && ghost_tabs(state, space, TabSection::Regular)
            .next()
            .is_some();
    rows * theme::FAVOURITE_TILE_HEIGHT
        + (rows - 1.0) * theme::FAVOURITE_GAP
        + sections::divider_height(clear)
        + 2.0 * theme::SIDEBAR_GAP
}

fn ghost_grid(state: &AppState, section: TabSection) -> Option<(usize, f32)> {
    (section == TabSection::Pinned && state.pinned_grid())
        .then(|| super::drag::pinned_tiles(content_width(state)))
}

#[derive(Hash)]
enum GhostRow {
    Tab(TabId),
    Tiles(Vec<TabId>),
    Split(Vec<TabId>),
}

impl GhostRow {
    fn key(&self) -> String {
        match self {
            Self::Tab(id) => format!("ghost-{}", id.raw()),
            Self::Tiles(ids) | Self::Split(ids) => format!("ghost-line-{}", ids[0].raw()),
        }
    }

    fn view(&self, state: &AppState, width: f32, theme: &Theme) -> El {
        let tabs = |id: &TabId| state.browser.tab(*id);
        match self {
            Self::Tab(id) => {
                tabs(id).map_or_else(elaris_ui::el, |tab| ghost_row(state, tab, theme))
            }
            Self::Tiles(ids) => elaris_ui::row().w_full().gap(theme::TAB_GAP).children(
                ids.iter()
                    .filter_map(tabs)
                    .map(|tab| ghost_tile(state, tab, width, theme)),
            ),
            Self::Split(ids) => elaris_ui::row()
                .w_full()
                .h(theme::ROW_HEIGHT)
                .center_y()
                .px(theme::SPLIT_INSET)
                .gap(theme::SPLIT_PANE_GAP)
                .children(ids.iter().filter_map(tabs).map(|tab| {
                    ghost_row(state, tab, theme)
                        .w(0.0)
                        .min_w(0.0)
                        .grow(1.0)
                        .h(theme::ROW_HEIGHT - 2.0 * theme::SPLIT_INSET)
                })),
        }
    }
}

/// Full-width splits end a run of tiles. Every pane targets the same virtual row.
fn ghost_grid_rows(state: &AppState, space: SpaceId, columns: usize) -> Vec<GhostRow> {
    use super::drag::PreviewItem;
    use crate::ui::split_tabs::{Unit, units_and_joined_panes};

    let section = TabSection::Pinned;
    let items: Vec<_> = ghost_tabs(state, space, section)
        .map(PreviewItem::Tab)
        .collect();
    if items.is_empty() {
        return Vec::new();
    }
    let (units, _) = units_and_joined_panes(state, space, section, &items);
    let mut rows = Vec::new();
    for unit in units {
        match unit {
            Unit::Split(split) => rows.push(GhostRow::Split(split.panes)),
            Unit::Item(PreviewItem::Tab(id)) => {
                if let Some(GhostRow::Tiles(ids)) = rows.last_mut()
                    && ids.len() < columns
                {
                    ids.push(id);
                } else {
                    rows.push(GhostRow::Tiles(vec![id]));
                }
            }
            Unit::Item(_) => unreachable!("a space preview has no drag slots"),
        }
    }
    rows
}

/// Before the row mounts, target its virtual key and account for a pane's inset in it.
pub(super) fn ghost_target(state: &AppState, tab: &Tab) -> (String, f32) {
    if let Some((columns, _)) = ghost_grid(state, tab.section()) {
        for row in ghost_grid_rows(state, tab.space(), columns) {
            match &row {
                GhostRow::Tiles(ids) if ids.contains(&tab.id()) => return (row.key(), 0.0),
                GhostRow::Split(ids) if ids.contains(&tab.id()) => {
                    return (row.key(), theme::SPLIT_INSET);
                }
                _ => {}
            }
        }
    }
    (GhostRow::Tab(tab.id()).key(), 0.0)
}

/// The tab list of `space` as it will look once a swipe brings it in: the same rows, without
/// their buttons, drawn beside the page the swipe is carrying away. Folders show flat, which the
/// real list replaces when the swipe lands. It scrolls like the real list, under `key`.
pub(super) fn ghost_page(state: &AppState, theme: &Theme, space: SpaceId, key: &'static str) -> El {
    // Only the rows in view are built, however many tabs the space holds.
    let rows = |key: &'static str, section: TabSection| {
        let (rows, width): (Rc<[GhostRow]>, _) = match ghost_grid(state, section) {
            Some((columns, width)) => (ghost_grid_rows(state, space, columns).into(), width),
            None => (
                ghost_tabs(state, space, section)
                    .map(GhostRow::Tab)
                    .collect(),
                0.0,
            ),
        };
        (!rows.is_empty()).then(|| {
            let (keys, version) = (Rc::clone(&rows), Rc::clone(&rows));
            let theme = theme.clone();
            col()
                .key(key)
                .w_full()
                .gap(theme::TAB_GAP)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    rows.len(),
                    theme::ROW_HEIGHT,
                    move |_: &AppState, index| keys[index].key().into(),
                    move |state: &AppState, index| rows[index].view(state, width, &theme),
                )
                .virtual_rows_version((version, width.to_bits()))
                .virtual_overscan(0.0, 0.0)
        })
    };
    let pinned = rows("ghost-pinned-rows", TabSection::Pinned);
    let regular = rows("ghost-regular-rows", TabSection::Regular);
    let mut page = col().w_full().gap(theme::TAB_GAP);
    let new_tab = state.settings.new_tab_position;
    let has_favourites = ghost_tabs(state, space, TabSection::Favourite)
        .next()
        .is_some();
    // The real list opens with this divider when nothing is above its tabs.
    if pinned.is_none() && !has_favourites && regular.is_some() {
        page = page.child(divider(state, "ghost-regular-divider", true, theme));
    }
    if let Some(pinned) = pinned {
        page = page.child(pinned).child(divider(
            state,
            "ghost-pinned-divider",
            regular.is_some(),
            theme,
        ));
    }
    if new_tab == NewTabPosition::Top {
        page = page.child(new_tab_button(theme));
    }
    page = page.children(regular);
    if new_tab == NewTabPosition::Bottom {
        page = page.child(new_tab_button(theme));
    }
    let inset = if key == "space-ghost" {
        super::reveal::list_shift(state, space).max(0.0)
    } else {
        0.0
    };
    col()
        .key(key)
        .w_full()
        .mt(inset)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .inert()
        .a11y_hidden()
        .child(
            // The real list has no gap under its heading.
            col()
                .key("space-ghost-content")
                .w_full()
                .children(super::spaces::heading(state, theme, space, None))
                .child(page),
        )
}

/// A tab's row in a swipe's preview.
fn ghost_row(state: &AppState, tab: &Tab, theme: &Theme) -> El {
    use crate::ui::components::controls::{current_row_title, row_button_titled};
    let label = tab.label();
    let leading = tab_icon(state, tab, false, theme::ICON, theme);
    row_button_titled(
        &format!("ghost-{}", tab.id().raw()),
        leading,
        label,
        current_row_title(label, false, theme.text_muted),
        theme,
    )
    .inert()
    .a11y_hidden()
}

/// A pinned tab's tile in a swipe's preview.
fn ghost_tile(state: &AppState, tab: &Tab, width: f32, theme: &Theme) -> El {
    elaris_ui::el()
        .key(format!("ghost-{}", tab.id().raw()))
        .w(width)
        .h(theme::ROW_HEIGHT)
        .center()
        .radius(theme::ROW_RADIUS)
        .continuous_corners()
        .fill(theme.address_field)
        .child(tab_icon(state, tab, false, theme::ICON, theme))
        .inert()
        .a11y_hidden()
}

/// The key of the element that shows tab `id` in the current layout and takes its focus.
pub(in crate::ui) fn tab_key(
    state: &AppState,
    id: crate::tab::TabId,
    section: TabSection,
) -> String {
    if state.horizontal_tabs() {
        crate::ui::horizontal_tabs::key(id)
    } else if section == TabSection::Favourite {
        format!("favourite-{}", id.raw())
    } else {
        format!("tab-{}", id.raw())
    }
}

pub(super) fn view(
    state: &AppState,
    theme: &Theme,
    reduced_motion: bool,
    overlays: &mut Vec<El>,
) -> El {
    let active = state.browser.active_tab().map(Tab::id);
    let favourite_items = state
        .tab_drag
        .preview_items(state.browser.shown_tabs(), TabSection::Favourite);
    let has_favourites = !favourite_items.is_empty();
    let pins = state.browser.section_root(TabSection::Pinned);
    let has_pinned = !pins.is_empty()
        || !state
            .tab_drag
            .preview_items(state.browser.shown_tabs(), TabSection::Pinned)
            .is_empty();
    let private = state.browser.private;
    let pin_spot = shows_pin_spot(state);
    let pinned_emptied = sections::pinned_emptied(state);
    // The spot stands in for the section without its divider, so the list does not shift again
    // as a dragged tab reaches it.
    let pinned_divider = has_pinned && !pin_spot && !pinned_emptied;
    let has_regular_tabs = state
        .browser
        .section_tabs(TabSection::Regular)
        .next()
        .is_some()
        || pinned_emptied
            && state
                .tab_drag
                .landing_rows()
                .is_some_and(|(section, _)| section == TabSection::Regular);
    let reorder_motion = theme::spatial_motion(reduced_motion, theme::TAB_REORDER_MOTION);
    let new_tab_position = state.settings.new_tab_position;
    let fold = theme::spatial_motion(reduced_motion, theme::TAB_FOLD_MOTION);
    // Borrow an existing row for an incoming card. Adding a row here displaces the
    // very slots the pointer is targeting and makes the whole list jump on release.
    let incoming_spot = pin_spot && !state.tab_drag.is_dragging();
    let empty_pin = !private && pins.is_empty();
    let replace_new = new_tab_position == NewTabPosition::Top
        || (new_tab_position == NewTabPosition::Bottom && !has_regular_tabs);
    let replace_divider = !replace_new && has_regular_tabs;
    let with_spot = |item: El, replace: bool, fixed: bool| {
        if !replace || !empty_pin {
            return item;
        }
        // Keep the slot mounted. Its two labels must never cross-fade through each other.
        col()
            .w_full()
            .instant_changes()
            .transition(elaris_ui::Transition::none())
            .child(if incoming_spot {
                item.opacity(0.).inert().a11y_hidden()
            } else {
                item
            })
            .children(incoming_spot.then(|| {
                placeholder::pin_spot(has_pinned, reorder_motion, theme)
                    .absolute(0., 0.)
                    .h_full()
            }))
            .on_layout_tx(move |state: &mut AppState, rect, tx| {
                state.tab_drag.set_incoming_pin(rect, fixed);
                tx.live_only();
            })
    };
    let mut scroll_content = col()
        .key("tabs-scroll-content")
        .w_full()
        .growth(GrowthSpec {
            spring: theme::spatial_motion(reduced_motion, theme::TAB_PRESENCE_MOTION),
            edge: theme::TAB_PRESENCE_EDGE,
        })
        .motion(reorder_motion);
    if let Some(header) =
        super::spaces::heading(state, theme, state.browser.active_space(), Some(overlays))
    {
        scroll_content = scroll_content.child(header);
    }
    // The first pin lands directly under the heading, which can be above
    // the borrowed button. Keep both press targets stable during the handoff.
    if let Some((id, borrowed)) = state.tab_drag.pin_capture(incoming_spot, pins) {
        let capture = |key, slot: El| {
            tab_drag_handler(
                slot.key(key)
                    .a11y_hidden()
                    .transition(elaris_ui::Transition::none()),
                id,
                move |state| state.browser.split_members(id),
            )
        };
        if let Some([x, y, w, h]) = borrowed {
            overlays.push(capture(
                "borrowed-pin-capture",
                elaris_ui::el().absolute(x, y).size(w, h),
            ));
        }
        let height = if borrowed.is_some_and(|r| r[3] == 0.) {
            0.
        } else {
            theme::ROW_HEIGHT
        };
        scroll_content = scroll_content.child(
            col()
                .key("first-pin-anchor")
                .paint_order(1)
                .w_full()
                .h(0.)
                .child(capture(
                    "first-pin-capture",
                    elaris_ui::el().absolute(0., 0.).w_full().h(height),
                )),
        );
    }
    // Grow each section with its spacing. A stack gap would survive the fold and
    // snap shut only once the departing row disappeared.
    let block = |key: &'static str, item: El| col().key(key).w_full().child(item).fold_glide(fold);
    // There is only one divider above regular tabs. Keep it when the last pin
    // closes instead of growing a second divider while the first one leaves.
    let section_divider = || {
        block(
            "tabs-divider",
            with_spot(
                divider(state, "tabs-divider-content", has_regular_tabs, theme),
                replace_divider,
                false,
            ),
        )
        .pb(theme::TAB_GAP)
    };
    if !pinned_divider && !has_favourites && has_regular_tabs {
        scroll_content = scroll_content.child(section_divider());
    }
    if (has_pinned || pin_spot) && !incoming_spot {
        scroll_content = scroll_content.child(
            section_rows(state, TabSection::Pinned, active, theme, reduced_motion)
                .pb(if pinned_emptied { 0.0 } else { theme::TAB_GAP })
                .fold_glide(fold),
        );
    }
    if pinned_divider {
        scroll_content = scroll_content.child(section_divider());
    }
    if new_tab_position == NewTabPosition::Top {
        scroll_content = scroll_content.child(
            block(
                "new-tab-slot",
                with_spot(new_tab_button(theme), true, false),
            )
            .pb(theme::TAB_GAP),
        );
    }
    if empty_pin && !has_regular_tabs && !replace_new && !state.tab_drag.is_dragging() {
        scroll_content = scroll_content.child(with_spot(
            col()
                .key("empty-pin-slot")
                .w_full()
                .h(theme::ROW_HEIGHT)
                .inert(),
            true,
            false,
        ));
    }
    scroll_content = scroll_content.child(
        section_rows(state, TabSection::Regular, active, theme, reduced_motion).fold_glide(fold),
    );
    if new_tab_position == NewTabPosition::Bottom {
        let button = new_tab_button(theme).on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_new_tab_rect(Some(rect));
            tx.live_only();
        });
        scroll_content = scroll_content
            .child(block("new-tab-slot", with_spot(button, replace_new, false)).pt(theme::TAB_GAP));
    }

    let scroll_live = state.tab_drag.scroll_live();
    let by_hand = Rc::clone(&state.sidebar.reveal.by_hand);
    let space = state.browser.active_space();
    let resume = state.sidebar.reveal.offset(space, scroll_live.get()[0]);
    let scroll = col()
        .key("tabs-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .always_bounce_y()
        .on_mount(move |_: &mut AppState, tx| {
            // A row asked for in this frame scrolls on from here.
            if resume > 0.0 {
                tx.scroll_from("tabs-scroll", resume);
            }
        })
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            // This frame's poll has run, and a shorter list may have cut the active row off.
            if rect[3] < state.tab_drag.list_height() {
                tx.request_poll();
            }
            state.tab_drag.set_viewport(rect);
            state.sidebar.reveal.listed = Some(space);
            // Without the section, its last place takes no drops.
            if !has_pinned && !pin_spot {
                state.tab_drag.forget_section_rect(TabSection::Pinned);
            }
            // Private windows keep no favourites, so their empty spot takes no drops.
            if !has_favourites && !private {
                state.tab_drag.set_empty_favourites_anchor(rect);
            }
            tx.live_only();
        })
        .on_scroll_offset(move |position| {
            if matches!(
                position.source,
                ScrollSource::Direct | ScrollSource::Momentum
            ) {
                by_hand.set(true);
            }
            scroll_live.set([position.offset[1], position.max[1]]);
        })
        .on_secondary_press(|state: &mut AppState, press, _| {
            state.open_context_menu(None, press);
        })
        .child(scroll_content);

    // The preview already accounts for the destination's favourites. Land the divider and
    // list together on the first frame while the pager's horizontal offset keeps settling.
    let land = |item: El| {
        if state.sidebar.reveal.listed.is_some_and(|id| id != space) {
            item.frame_motion(Anim::INSTANT)
        } else {
            item
        }
    };
    let mut sidebar_tabs = col()
        .key("tab-sections")
        .drawn_rect_into(&state.sidebar.pager.viewport)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_secondary_press(|state: &mut AppState, press, _| {
            state.open_context_menu(None, press);
        });
    if has_favourites {
        sidebar_tabs = sidebar_tabs
            .child(favourites(
                state,
                active,
                &favourite_items,
                theme,
                reduced_motion,
            ))
            .child(land(with_spot(
                divider(
                    state,
                    "favourites-divider",
                    has_regular_tabs && !pinned_divider,
                    theme,
                ),
                replace_divider,
                true,
            )))
            .gap(theme::SIDEBAR_GAP);
    } else if state.tab_drag.outgoing_tab(TabSection::Favourite).is_some() {
        sidebar_tabs = sidebar_tabs.child(favourites(state, active, &[], theme, reduced_motion));
    }
    let pager = super::spaces::pager(state, theme, scroll);
    sidebar_tabs
        .child(land(pager))
        .diagnostic_animation_source(MotionSource::Tabs)
}
