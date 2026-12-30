// SPDX-License-Identifier: GPL-3.0-only

//! Two-row browser chrome using the shared browser, tab actions and drag gesture.

mod columns;
mod folders;
mod overflow;
mod tab;
mod toolbar;
mod widths;

use std::rc::Rc;

use elaris_ui::{Cx, El, Transition, col, el, row};

use super::sidebar::drag::PreviewItem;
use super::sidebar::header;
use super::spaces;
use super::theme::{self, Theme};
use crate::app::AppState;
use crate::tab::{TabId, TabSection};
use crate::ui::toolbar::{self as areas, Bar};
pub(in crate::ui) use columns::reveal_key;
use elaris_core::settings::{ToolbarArea, ToolbarItem};
pub(in crate::ui) use tab::{active_tab, icon_only};
use tab::{divider, section_view};
use toolbar::{navigation, navigation_contents, new_tab_button};
pub(in crate::ui) use widths::full_tab;
pub(in crate::ui) use widths::{StripWidths, hold_for_close};
use widths::{Widths, unit_width};

pub(crate) const SCROLL: &str = "horizontal-tabs-scroll";
const CONTENT: &str = "horizontal-tab-sections";

pub(crate) fn tab_bar_visible(state: &AppState) -> bool {
    !state.browser.shown_tabs().is_empty() || state.settings.show_tab_strip_when_empty
}

pub(super) fn chrome_height(state: &AppState) -> f32 {
    let mut height = theme::HORIZONTAL_STRIP_HEIGHT;
    if tab_bar_visible(state) && !state.compact_tabs() {
        height += navigation_height(state);
    }
    if state.bookmarks_bar_visible() {
        height += theme::BOOKMARKS_BAR_HEIGHT;
    }
    height
}

fn navigation_height(state: &AppState) -> f32 {
    if state.connected_tabs() {
        theme::HORIZONTAL_NAV_HEIGHT + 2.0 * theme::NAV_GAP
    } else {
        theme::HORIZONTAL_NAV_HEIGHT
    }
}

pub(crate) fn key(id: TabId) -> String {
    format!("horizontal-tab-{}", id.raw())
}

/// A row level with the window controls, which both rows of the chrome that sit in the title bar
/// start from: the strip of tabs and, with no tabs, the toolbar.
fn titlebar_row(key: &'static str, inset: f32, theme: &Theme) -> El {
    let bar = row()
        .key(key)
        .w_full()
        .h(theme::HORIZONTAL_STRIP_HEIGHT)
        .pr(theme::HORIZONTAL_VIEWPORT_INSET)
        .gap(theme::NAV_GAP)
        .center_y()
        .window_drag()
        .on_secondary_press(|state: &mut AppState, press, _| {
            state.open_context_menu(None, press);
        });
    // macOS reserves the traffic lights' room; elsewhere the row starts at the sidebar padding.
    #[cfg(not(elaris_ui = "linux"))]
    if inset > 0.0 {
        return bar.child(header::window_controls(inset, theme));
    }
    let _ = (inset, theme);
    bar.pl(theme::HORIZONTAL_VIEWPORT_INSET)
}

/// The toolbar a hidden vertical sidebar leaves above the page: this layout's toolbar in the title
/// bar, without the tabs, led by the sidebar's toggle.
pub(super) fn collapsed_bar(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced: bool,
) -> El {
    #[cfg(elaris_ui = "macos")]
    let inset = cx.titlebar_inset();
    #[cfg(not(elaris_ui = "macos"))]
    let inset = 0.0;
    let mut bar = titlebar_row("header", inset, theme)
        .role("toolbar")
        .label("Browser controls")
        .absolute(0.0, 0.0)
        // The field ends level with the page below it.
        .pr(theme::VIEWPORT_INSET);
    if header::lacks_toggle(state) {
        bar = header::with_toggle(bar, state, theme);
    }
    bar = bar
        .children(header::private_label(state, theme))
        .children(navigation_contents(state, cx, theme, overlays, reduced));
    #[cfg(elaris_ui = "linux")]
    {
        bar = bar.children(header::linux_window_controls(state, theme));
    }
    bar
}

pub(super) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced: bool,
) -> El {
    #[cfg(elaris_ui = "macos")]
    let inset = cx.titlebar_inset();
    #[cfg(not(any(elaris_ui = "macos", elaris_ui = "linux")))]
    let inset = 0.0;
    #[cfg(elaris_ui = "linux")]
    let window_controls = header::linux_window_controls(state, theme);
    #[cfg(elaris_ui = "linux")]
    let inset = (theme::ICON_BUTTON + theme::NAV_GAP) * window_controls.len() as f32;
    let mut strip = titlebar_row("horizontal-tab-strip", inset, theme)
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_strip_rect(rect);
            state.sidebar.horizontal_strip_width = Some(rect[2]);
            tx.live_only();
        })
        .on_hover_change(|state: &mut AppState, inside, tx| {
            if state
                .sidebar
                .strip_widths
                .get_mut()
                .set_pointer_inside(inside)
            {
                tx.animated();
            } else {
                tx.live_only();
            }
        });

    // Compact tabs share their row with the toolbar: its start area and the address bar lead,
    // the tabs follow, and its end area trails.
    let compact = state.compact_tabs();
    let button = theme::ICON_BUTTON + theme::NAV_GAP;
    let add_switcher = |trailing: &mut Vec<El>, room: f32, overlays: &mut Vec<El>| {
        let width = spaces::titlebar_width(state, room - theme::NAV_GAP);
        if width == 0.0 {
            return 0.0;
        }
        trailing.push(spaces::switcher(state, theme, overlays, width));
        width + theme::NAV_GAP
    };
    if !tab_bar_visible(state) {
        let navigation_width = areas::area_width(state, ToolbarArea::Start);
        let navigation = areas::area(state, theme, ToolbarArea::Start, Bar::Horizontal, overlays);
        let address =
            super::omnibox::address_bar(state, cx, theme, reduced, f32::INFINITY, overlays);
        // Without a tab strip, the row keeps a New Tab button unless the toolbar has one.
        let mut trailing = Vec::new();
        if !state.toolbar().contains(ToolbarItem::NewTab) {
            trailing.push(new_tab_button(theme));
        }
        let trailing_buttons =
            trailing.len() as f32 * button + areas::area_width(state, ToolbarArea::End);
        trailing.extend(areas::area(
            state,
            theme,
            ToolbarArea::End,
            Bar::Horizontal,
            overlays,
        ));
        #[cfg(elaris_ui = "linux")]
        let trailing_buttons = trailing_buttons + window_controls.len() as f32 * button;
        #[cfg(not(elaris_ui = "linux"))]
        let leading_width = if inset > 0.0 {
            inset
        } else {
            theme::HORIZONTAL_VIEWPORT_INSET
        };
        #[cfg(elaris_ui = "linux")]
        let leading_width = theme::HORIZONTAL_VIEWPORT_INSET;
        let trailing_width = trailing_buttons + theme::HORIZONTAL_VIEWPORT_INSET;
        let window_width = cx.window_size().0;
        let minimum_left = leading_width + navigation_width + theme::NAV_GAP;
        let right = window_width - trailing_width - theme::NAV_GAP;
        let switcher = add_switcher(
            &mut trailing,
            right - minimum_left - theme::TOOLBAR_ADDRESS_MIN,
            overlays,
        );
        let maximum_right = right - switcher;
        let available = (maximum_right - minimum_left).max(0.0);
        // Editing spans the whole toolbar, like the suggestions that hang from it.
        let address_width =
            if state.settings.horizontal_address_bar_full_width || super::omnibox::editing(state) {
                available
            } else {
                theme::COMPACT_ADDRESS_WIDTH.min(available)
            };
        let address_left = ((window_width - address_width) / 2.0).clamp(
            minimum_left,
            (maximum_right - address_width).max(minimum_left),
        );
        let address = if state.settings.horizontal_address_bar_full_width {
            address.grow(1.0)
        } else {
            address
                .absolute(
                    address_left,
                    (theme::HORIZONTAL_STRIP_HEIGHT - theme::HORIZONTAL_FIELD_HEIGHT) / 2.0,
                )
                .w(address_width)
                .min_w(address_width)
                .grow(0.0)
        };
        let mut top_row = titlebar_row("horizontal-navigation", inset, theme);
        top_row = top_row.children(navigation);
        let full_width = state.settings.horizontal_address_bar_full_width;
        if full_width {
            top_row = top_row.child(address).children(trailing);
            #[cfg(elaris_ui = "linux")]
            {
                top_row = top_row.children(window_controls);
            }
        } else {
            top_row = top_row
                .child(
                    el().key("horizontal-empty-drag-space")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .window_drag(),
                )
                .children(trailing);
            #[cfg(elaris_ui = "linux")]
            {
                top_row = top_row.children(window_controls);
            }
            top_row = top_row.child(address);
        }
        return col()
            .key("horizontal-chrome")
            .w_full()
            .transition(if reduced {
                Transition::none()
            } else {
                Transition::opacity()
            })
            .child(top_row);
    }

    let mut toolbar = Vec::new();
    let mut trailing = Vec::new();
    // Each button takes its width and the gap after it.
    let (mut toolbar_buttons, mut trailing_buttons) = (0.0, 0.0);
    if compact {
        toolbar_buttons = areas::area_width(state, ToolbarArea::Start);
        toolbar.extend(areas::area(
            state,
            theme,
            ToolbarArea::Start,
            Bar::Horizontal,
            overlays,
        ));
        trailing_buttons = areas::area_width(state, ToolbarArea::End);
        trailing.extend(areas::area(
            state,
            theme,
            ToolbarArea::End,
            Bar::Horizontal,
            overlays,
        ));
    }
    let strip_width = cx.window_size().0;
    #[cfg(not(elaris_ui = "linux"))]
    let leading = if inset > 0.0 {
        inset + theme::NAV_GAP
    } else {
        theme::HORIZONTAL_VIEWPORT_INSET
    };
    #[cfg(elaris_ui = "linux")]
    let leading = theme::HORIZONTAL_VIEWPORT_INSET;
    let right = theme::HORIZONTAL_VIEWPORT_INSET + trailing_buttons;
    #[cfg(elaris_ui = "linux")]
    let right = right + inset;
    let available = strip_width
        - leading
        - right
        - toolbar_buttons
        - button
        - theme::NAV_GAP
        - theme::ROW_PADDING;
    let reserve = if compact {
        theme::TOOLBAR_ADDRESS_MIN
            + theme::NAV_GAP
            + theme::HORIZONTAL_COMPACT_TAB
            + overflow::button_width(state.browser.shown_tabs().len())
            + theme::NAV_GAP
    } else {
        theme::HORIZONTAL_TAB_MIN
    };
    let switcher = add_switcher(&mut trailing, available - reserve, overlays);
    let right = right + switcher;
    let mut viewport_width = available - switcher;
    // Pinned tabs show only once there are some; tabs join them from the context menu. Private
    // windows keep no favourites, so they show no empty spot for them either.
    let regular = state.folder_outline(TabSection::Regular);
    let pinned = state.folder_outline(TabSection::Pinned);
    let mut hidden = folders::hidden_tabs(&regular);
    hidden.extend(folders::hidden_tabs(&pinned));
    let regular = Rc::new(folders::strip(state, TabSection::Regular, &regular));
    let pinned = folders::strip(state, TabSection::Pinned, &pinned);
    let strip_for = |section| {
        if section == TabSection::Pinned {
            &pinned
        } else {
            regular.as_ref()
        }
    };
    let sections: Vec<_> = TabSection::ORDER
        .into_iter()
        .map(|section| {
            (
                section,
                state
                    .tab_drag
                    .preview_items(state.browser.shown_tabs(), section),
            )
        })
        .filter(|(section, items)| {
            *section == TabSection::Regular
                || !items.is_empty()
                || *section == TabSection::Pinned
                    && (!pinned.lines.is_empty() || pinned.outgoing.is_some())
                || *section == TabSection::Favourite && !state.browser.private
        })
        .collect();
    let populated = |(section, items): &(TabSection, Vec<PreviewItem>)| {
        if *section == TabSection::Favourite {
            !items.is_empty()
        } else {
            !strip_for(*section).lines.is_empty()
        }
    };
    // Dividers part the sections that show tabs, whatever empty one lies between them.
    let dividers = sections
        .iter()
        .filter(|section| populated(section))
        .count()
        .saturating_sub(1);
    let edge = if state.connected_tabs() {
        theme::ICON_BUTTON_RADIUS
    } else {
        0.0
    };
    let leading_edge = if sections
        .first()
        .is_some_and(|(section, items)| *section == TabSection::Favourite && items.is_empty())
    {
        (edge - theme::HORIZONTAL_EMPTY_SECTION).max(0.0)
    } else {
        edge
    };
    let measure = |widths: &std::collections::HashMap<TabId, f32>| {
        let mut total = dividers as f32 * theme::HORIZONTAL_DIVIDER_SPACE + leading_edge + edge;
        for (section, items) in &sections {
            if *section == TabSection::Pinned && pinned.only_holds_press() {
                continue;
            }
            let width = if *section == TabSection::Favourite {
                crate::ui::split_tabs::units(state, *section, items)
                    .iter()
                    .map(|unit| unit_width(state, *section, unit, widths) + theme::TAB_GAP)
                    .sum::<f32>()
            } else {
                folders::strip_width(state, strip_for(*section), widths)
                    + if *section == TabSection::Pinned {
                        theme::TAB_GAP
                    } else {
                        0.0
                    }
            };
            total += width.max(theme::HORIZONTAL_EMPTY_SECTION);
        }
        total
    };
    let mut widths = Widths::minimum(state);
    let minimum = measure(&widths.tabs);
    let mut editing_address = None;
    let mut strip_new_tab = true;
    if compact {
        let tabs = minimum.min(
            areas::compact_tab_room(strip_width)
                + overflow::button_width(state.browser.shown_tabs().len())
                + theme::NAV_GAP,
        );
        let field = |room: f32| {
            (room - button - theme::ROW_HEIGHT - theme::HORIZONTAL_TAB_MIN - theme::NAV_GAP)
                .clamp(theme::TOOLBAR_ADDRESS_MIN, theme::COMPACT_ADDRESS_WIDTH)
                // A full toolbar narrows the field further instead of pushing the active tab out.
                .min(room - theme::NAV_GAP - tabs)
                .max(theme::ICON_BUTTON)
        };
        let mut width = field(viewport_width);
        // A crowded field takes the room of the strip's New Tab button if the toolbar has one too.
        if width < theme::TOOLBAR_ADDRESS_MIN
            && state.toolbar_customize.is_none()
            && state.toolbar().contains(ToolbarItem::NewTab)
        {
            strip_new_tab = false;
            viewport_width += button;
            width = field(viewport_width);
        }
        let address = super::omnibox::address_bar(state, cx, theme, reduced, width, overlays);
        if super::omnibox::editing(state) {
            // The tabs keep their place while the field spans the strip above them.
            editing_address = Some(address);
            toolbar.push(el().w(width).min_w(width).grow(0.0));
        } else {
            toolbar.push(address.w(width).min_w(width).grow(0.0));
        }
        viewport_width -= width + theme::NAV_GAP;
    }
    let overflow = minimum > viewport_width + 0.5;
    let reserve = if overflow {
        overflow::button_width(state.browser.shown_tabs().len()) + theme::NAV_GAP
    } else {
        0.0
    };
    let spare = viewport_width - reserve - minimum;
    widths.fit(state, &hidden, spare, strip_for);
    let content_width = if spare > 0.0 {
        measure(&widths.tabs)
    } else {
        minimum
    };
    let mut content = row()
        .key(CONTENT)
        .pl(leading_edge)
        .pr(edge)
        .role("tablist")
        .label("Tabs")
        .h(theme::HORIZONTAL_TAB_HEIGHT)
        .center_y();
    let widths = Rc::new(widths);
    state.sidebar.strip_widths.borrow_mut().show(&widths);
    let mut tracker = overflow::Tracker::new(overflow, &hidden);
    if overflow && !cx.system_screen_reader() && !state.browser.accessibility_active() {
        tracker.columns = columns::Columns::new(state, &regular, &widths, &tracker.folded);
    }
    let mut follows_tabs = false;
    for (index, entry) in sections.iter().enumerate() {
        let (section, _) = entry;
        if populated(entry) {
            if follows_tabs {
                content = content.child(divider(*section, theme));
            }
            follows_tabs = true;
        }
        content = content.child(section_view(
            state,
            &sections,
            index,
            strip_for(*section),
            &widths,
            &mut tracker,
            theme,
        ));
    }
    let scroll = state.tab_drag.scroll_live();
    let (overflow_button, update_badge) = overflow
        .then(|| overflow::view(state, cx, theme, overlays, &hidden, tracker, &mut content))
        .unzip();
    let mut new_tab = new_tab_button(theme);
    if state.connected_tabs() && !overflow {
        let inset = (theme::HORIZONTAL_STRIP_HEIGHT - theme::ICON_BUTTON) / 2.0;
        new_tab = new_tab.ml(inset - edge - theme::NAV_GAP);
    }
    strip = strip
        .children(toolbar)
        .child(
            row()
                .key(SCROLL)
                .w(content_width.min((viewport_width - reserve).max(0.0)))
                .min_w(0.0)
                .shrink()
                .h_full()
                .center_y()
                .window_drag()
                .scroll_x()
                .scroll_margin(edge)
                .on_scroll_offset(move |position| {
                    scroll.set(if overflow {
                        [position.offset[0], position.max[0]]
                    } else {
                        [0.0; 2]
                    });
                    if let Some(update) = &update_badge {
                        update(position);
                    }
                })
                .clip_soft(0.0)
                .on_layout_tx(move |state: &mut AppState, rect, tx| {
                    state.tab_drag.set_horizontal_viewport(rect);
                    if !overflow && state.sidebar.overflow_menu_open {
                        state.sidebar.overflow_menu_open = false;
                    } else {
                        tx.live_only();
                    }
                })
                .on_secondary_press(|state: &mut AppState, press, _| {
                    state.open_context_menu(None, press)
                })
                .child(content),
        )
        .children(strip_new_tab.then_some(new_tab))
        .children(overflow_button);
    strip = strip.child(
        el().key("horizontal-window-drag")
            .grow(1.0)
            .min_w(theme::ROW_PADDING)
            .h_full()
            .window_drag()
            .on_secondary_press(|state: &mut AppState, press, _| {
                state.open_context_menu(None, press);
            }),
    );
    strip = strip.children(trailing);
    #[cfg(elaris_ui = "linux")]
    {
        strip = strip.children(window_controls);
    }

    if let Some(address) = editing_address {
        let left = leading + toolbar_buttons;
        strip = strip.child(
            address
                .absolute(
                    left,
                    (theme::HORIZONTAL_STRIP_HEIGHT - theme::HORIZONTAL_FIELD_HEIGHT) / 2.0,
                )
                .w((strip_width - right - left).max(0.0))
                .min_w(0.0)
                .grow(0.0),
        );
    }

    let chrome = col()
        .key("horizontal-chrome")
        .w_full()
        .transition(if reduced {
            Transition::none()
        } else {
            Transition::opacity()
        })
        .child(strip.arrives_whole());
    if compact {
        chrome
    } else {
        chrome.child(navigation(state, cx, theme, overlays, reduced))
    }
}
