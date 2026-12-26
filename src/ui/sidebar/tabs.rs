// SPDX-License-Identifier: GPL-3.0-only

//! Persistent favourites and the scrollable pinned and regular tab lists.

use std::rc::Rc;

use elaris_ui::{El, GrowthSpec, MotionSource, ScrollSpec, col};

use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::theme::{self, Theme};
use elaris_core::settings::NewTabPosition;

mod context_menu;
mod drag_handler;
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
pub(in crate::ui) use icon::{Speaker, dim_if_asleep, tab_icon, with_audio};
pub(in crate::ui) use overlay::drag_overlay;
#[cfg(target_os = "macos")]
pub(crate) use overlay::floating_drag_preview;
pub(in crate::ui) use placeholder::{clear_at_once, drop_boxes, outgoing_slot, slot_shows_box};
pub(in crate::ui) use row::{
    activate_pressed, close_pressed, end_button, spoken_label, with_owner_badge, with_owner_mark,
};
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
    if tiled(state, tab) {
        tx.scroll_into_view_in("tabs-scroll", tab_key(state, tab.id(), tab.section()));
        return;
    }
    let row = RowKind::Item(PreviewItem::Tab(tab.id()));
    tx.scroll_into_view_in(
        "tabs-scroll",
        sections::line_key(state, tab.section(), row, None, ""),
    );
}

pub(crate) fn reveal_folder(folder: crate::tab::FolderId, tx: &mut elaris_ui::Tx) {
    tx.scroll_into_view_in("tabs-scroll", format!("folder-line-{}", folder.raw()));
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

/// The tab list of `space` as it will look once a swipe brings it in: the same rows, without
/// their buttons, drawn beside the page the swipe is carrying away. Folders show flat, which the
/// real list replaces when the swipe lands. It scrolls like the real list, under `key`.
pub(super) fn ghost_page(
    state: &AppState,
    theme: &Theme,
    space: elaris_session::spaces::SpaceId,
    key: &'static str,
) -> El {
    let tabs = |section: TabSection| {
        state
            .browser
            .tabs()
            .iter()
            .filter(move |tab| tab.space() == space && tab.section() == section)
    };
    // Only the rows in view are built, however many tabs the space holds.
    let rows = |key: &'static str, section: TabSection| {
        let ids: Rc<[TabId]> = tabs(section).map(Tab::id).collect();
        let grid = section == TabSection::Pinned && state.pinned_grid();
        let (columns, tile_width) = if grid {
            super::drag::pinned_tiles(
                state.sidebar.width
                    - super::leading_padding(state)
                    - super::trailing_padding(state),
            )
        } else {
            (1, 0.0)
        };
        (!ids.is_empty()).then(|| {
            let (keys, version) = (Rc::clone(&ids), Rc::clone(&ids));
            let theme = theme.clone();
            col()
                .key(key)
                .w_full()
                .gap(theme::TAB_GAP)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    ids.len().div_ceil(columns),
                    theme::ROW_HEIGHT,
                    move |_: &AppState, index| {
                        let prefix = if grid { "ghost-line" } else { "ghost" };
                        format!("{prefix}-{}", keys[index * columns].raw()).into()
                    },
                    move |state: &AppState, index| {
                        if grid {
                            let tiles = ids.iter().skip(index * columns).take(columns);
                            return elaris_ui::row().w_full().gap(theme::TAB_GAP).children(
                                tiles
                                    .filter_map(|id| state.browser.tab(*id))
                                    .map(|tab| ghost_tile(state, tab, tile_width, &theme)),
                            );
                        }
                        let tab = state.browser.tab(ids[index]);
                        tab.map_or_else(elaris_ui::el, |tab| ghost_row(state, tab, &theme))
                    },
                )
                .virtual_rows_version((version, grid, columns, tile_width.to_bits()))
                .virtual_overscan(0.0, 0.0)
        })
    };
    let pinned = rows("ghost-pinned-rows", TabSection::Pinned);
    let regular = rows("ghost-regular-rows", TabSection::Regular);
    let mut page = col()
        .key("space-ghost-content")
        .w_full()
        .gap(theme::TAB_GAP);
    if let Some(header) = super::spaces::heading(state, theme, space, None) {
        page = page.child(header);
    }
    let new_tab = state.settings.new_tab_position;
    let profile = state.browser.space_profile(space);
    let has_favourites = state.browser.tabs().iter().any(|tab| {
        tab.section() == TabSection::Favourite && state.browser.tab_in_space(tab, space, profile)
    });
    // The real list opens with this divider when nothing is above its tabs.
    if pinned.is_none() && !has_favourites && regular.is_some() {
        page = page.child(divider("ghost-regular-divider", true, theme));
    }
    if let Some(pinned) = pinned {
        page = page
            .child(pinned)
            .child(divider("ghost-pinned-divider", regular.is_some(), theme));
    }
    if new_tab == NewTabPosition::Top {
        page = page.child(new_tab_button(theme));
    }
    page = page.children(regular);
    if new_tab == NewTabPosition::Bottom {
        page = page.child(new_tab_button(theme));
    }
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .inert()
        .a11y_hidden()
        .child(page)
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
    let has_pinned = !state.browser.section_root(TabSection::Pinned).is_empty()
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
    // Grow each section with its spacing. A stack gap would survive the fold and
    // snap shut only once the departing row disappeared.
    let block = |key: &'static str, item: El| col().key(key).w_full().child(item).fold_glide(fold);
    // There is only one divider above regular tabs. Keep it when the last pin
    // closes instead of growing a second divider while the first one leaves.
    let section_divider = || {
        block(
            "tabs-divider",
            divider("tabs-divider-content", has_regular_tabs, theme),
        )
        .pb(theme::TAB_GAP)
    };
    if !pinned_divider && !has_favourites && has_regular_tabs {
        scroll_content = scroll_content.child(section_divider());
    }
    if has_pinned || pin_spot {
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
        scroll_content =
            scroll_content.child(block("new-tab-slot", new_tab_button(theme)).pb(theme::TAB_GAP));
    }
    scroll_content = scroll_content.child(
        section_rows(state, TabSection::Regular, active, theme, reduced_motion).fold_glide(fold),
    );
    if new_tab_position == NewTabPosition::Bottom {
        let button = new_tab_button(theme).on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_new_tab_rect(Some(rect));
            tx.live_only();
        });
        scroll_content = scroll_content.child(block("new-tab-slot", button).pt(theme::TAB_GAP));
    }

    let scroll_live = state.tab_drag.scroll_live();
    let space = state.browser.active_space();
    // Another space's offset means nothing to this list.
    let listed = state.sidebar.reveal.listed;
    let resume = if listed.is_none_or(|listed| listed == space) {
        scroll_live.get()[0]
    } else {
        0.0
    };
    let scroll = col()
        .key("tabs-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .always_bounce_y()
        .on_mount(move |state: &mut AppState, tx| {
            // A row asked for in this frame wins over the old offset.
            if resume > 0.0 && !state.sidebar.reveal.asked_at(tx.clock()) {
                tx.scroll_to_instant("tabs-scroll", 0.0, resume);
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
            scroll_live.set([position.offset[1], position.max[1]]);
        })
        .on_secondary_press(|state: &mut AppState, press, _| {
            state.open_context_menu(None, press);
        })
        .child(scroll_content);

    let mut sidebar_tabs = col()
        .key("tab-sections")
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
            .child(divider(
                "favourites-divider",
                has_regular_tabs && !pinned_divider,
                theme,
            ))
            .gap(theme::SIDEBAR_GAP);
    } else if state.tab_drag.outgoing_tab(TabSection::Favourite).is_some() {
        sidebar_tabs = sidebar_tabs.child(favourites(state, active, &[], theme, reduced_motion));
    }
    sidebar_tabs = sidebar_tabs.child(super::spaces::pager(state, theme, scroll));
    sidebar_tabs.diagnostic_animation_source(MotionSource::Tabs)
}
