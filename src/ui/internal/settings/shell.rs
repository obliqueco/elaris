// SPDX-License-Identifier: GPL-3.0-only

//! The Settings frame: a sidebar of search and categories beside the page, which scrolls on its
//! own. In narrow panes the sidebar becomes a strip above the page.

use std::cell::Cell;
use std::rc::Rc;

use elaris_ui::tok::space;
use elaris_ui::{El, Key, ScrollPos, ScrollSource, ScrollSpec, Tx, col, row};

use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::internal::layout::{self, inset};
use crate::ui::theme;

use super::entry::Category;
use super::nav::{nav, section_index};
use super::results::results;
use super::search;
use super::{CATEGORIES, SCROLL};

pub(super) const SEARCH_FIELD: &str = "settings-search-field";

pub(super) fn shell(cx: &mut PageContext, current: &'static Category) -> El {
    let query = cx.state.settings_search.text.trim();
    let mut sections = if query.is_empty() {
        (current.sections)(cx)
    } else {
        Vec::new()
    };
    let selected = cx.state.selected_settings_section().filter(|key| {
        sections
            .iter()
            .any(|section| section.key_ref() == Some(key))
    });
    let (index, follow) = section_index(cx, current.nav.key, &mut sections, selected).unzip();
    let nav = nav(CATEGORIES, current.nav.key, index, cx);
    let mut pinned = None;
    let body = if query.is_empty() {
        let mut header = heading(cx, current.nav.title)
            .description(current.summary)
            .pb(if cx.compact { 0.0 } else { space::S2 });
        if current.nav.key == super::layout::CATEGORY {
            let (preview, pin) = super::preview::view(cx);
            header = col()
                .w_full()
                .gap(theme::PAGE_GROUP_GAP)
                .child(header)
                .child(preview);
            if pin {
                pinned = Some(header);
            } else {
                sections.insert(0, header);
            }
        } else {
            sections.insert(0, header);
        }
        col()
            .key(current.nav.key)
            .w_full()
            .gap(theme::PAGE_GROUP_GAP)
            .children(sections)
    } else {
        results(cx, query)
    };
    let mut content = content(cx, body, pinned, follow, selected.is_some())
        .key(format!("{}-content", current.nav.key));
    if cx.side_nav {
        let sidebar = col()
            .key("settings-sidebar")
            .w(theme::PAGE_NAV_WIDTH)
            .h_full()
            .min_h(0.0)
            .px(space::S2)
            .py(space::S1)
            .gap(space::S3)
            .child(search_field(cx))
            .child(nav);
        layout::with_sidebar(cx.theme, sidebar, content).key("settings")
    } else {
        if cx.narrow() && query.is_empty() && current.nav.key != "settings-general" {
            content = super::super::overflow(content.h_full(), theme::PAGE_MIN_WIDTH)
                .key("settings-overflow");
        }
        let strip = col()
            .key("settings-strip")
            .fill(cx.theme.overlay_well)
            .w_full()
            .px(space::S3)
            .pt(space::S3)
            .gap(space::S2)
            .child(search_field(cx))
            .child(nav)
            .pb(space::S2);
        col()
            .key("settings")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(strip)
            .child(content.w_full().grow(1.0).min_h(0.0))
    }
}

/// The scrolling column, its content centred and capped in width.
fn content(
    cx: &PageContext,
    body: El,
    pinned: Option<El>,
    follow: Option<impl Fn(ScrollPos, f32) + 'static>,
    clicked: bool,
) -> El {
    let inset = inset(cx);
    let mut scroll = col()
        .key(SCROLL)
        .scroll(ScrollSpec::default())
        .scroll_margin(theme::PAGE_ROW_PADDING);
    if let Some(tab) = cx.state.browser.tab(cx.tab) {
        let offset = tab.settings_scroll(cx.state.settings_search.text.trim());
        let resume = offset.get();
        scroll = scroll
            .on_mount(move |_: &mut AppState, tx| {
                if resume > 0.0 {
                    tx.scroll_from(SCROLL, resume);
                }
                tx.live_only();
            })
            .on_scroll_offset(move |pos| offset.set(pos.offset[1]));
    }
    let column = || col().w_full().max_w(theme::PAGE_CONTENT_WIDTH).px(inset);
    let center = |child| row().w_full().justify_center().child(child);
    let mut body = column()
        .pt(if pinned.is_some() { 0.0 } else { inset })
        .pb(theme::PAGE_CATEGORY_GAP)
        .child(body);
    if let Some(follow) = follow {
        let viewport = scroll.track_layout();
        let moved = Rc::new(Cell::new(false));
        let manual = moved.clone();
        scroll = scroll.chain_scroll_offset(move |pos| {
            if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
                manual.set(true);
            }
            if !clicked || manual.get() {
                follow(pos, viewport.get()[1]);
            }
        });
        if clicked {
            body = body.on_layout_tx(move |state: &mut AppState, _, tx| {
                if moved.get() && state.selected_settings_section().is_some() {
                    state.settings_highlight = None;
                } else {
                    tx.live_only();
                }
            });
        }
    }
    let scroll = scroll.child(center(body));
    let header =
        pinned.map(|header| center(column().pt(inset).pb(theme::PAGE_GROUP_GAP).child(header)));
    col()
        .min_h(0.0)
        .children(header)
        .child(scroll.w_full().grow(1.0).min_h(0.0))
}

/// A control's width on a page that scrolls sideways once it is narrower than its minimum.
pub(super) fn control_width(cx: &PageContext) -> f32 {
    control_width_in(cx, cx.width.max(theme::PAGE_MIN_WIDTH))
}

/// A control's width on General, which shrinks with its pane instead of scrolling sideways.
pub(super) fn shrinking_control_width(cx: &PageContext) -> f32 {
    control_width_in(cx, cx.width)
}

fn control_width_in(cx: &PageContext, page: f32) -> f32 {
    let padding = inset(cx) + theme::PAGE_GROUP_PADDING + space::S1;
    cx.theme.widen(272.0).min(page - 2.0 * padding)
}

pub(super) fn heading(cx: &PageContext, title: &str) -> El {
    layout::heading(title, cx.theme, cx.compact)
}

/// Results and pages share one scrolling column, so whichever replaces the other starts at its
/// top instead of partway down.
pub(super) fn show_from_top(tx: &mut Tx) {
    tx.scroll_to_instant(SCROLL, 0.0, 0.0);
}

/// Empties the search, which brings back the page its results covered.
pub(super) fn clear_search(state: &mut AppState, tx: &mut Tx) {
    state.settings_search.clear();
    state.settings_highlight = None;
    state.expanded_search_groups.clear();
    show_from_top(tx);
}

fn search_field(cx: &PageContext) -> El {
    let theme = cx.theme;
    let input = widgets::search_editor(
        theme,
        &cx.state.settings_search,
        SEARCH_FIELD,
        "Search settings",
        |state| &mut state.settings_search,
    )
    .on_input_change(|state: &mut AppState, tx| {
        state.settings_highlight = None;
        state.expanded_search_groups.clear();
        show_from_top(tx);
    })
    .on_input_key(|state: &mut AppState, event, tx| match event.key {
        Key::Enter => {
            let first = search::search(&state.settings_search.text, state, CATEGORIES)
                .into_iter()
                .next();
            if let Some(hit) = first {
                state.open_setting(hit.category, hit.target, tx);
            }
            true
        }
        Key::Escape if !state.settings_search.text.is_empty() => {
            clear_search(state, tx);
            true
        }
        _ => false,
    });
    cx.search_field(
        input,
        SEARCH_FIELD,
        "settings-clear-search",
        !cx.state.settings_search.text.is_empty(),
        clear_search,
    )
}
