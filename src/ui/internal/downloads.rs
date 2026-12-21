// SPDX-License-Identifier: GPL-3.0-only

//! The Downloads page: every transfer, running ones first, with a filter. The sidebar panel stays
//! the quick view; this is where a long list is searched and managed.

use std::rc::Rc;

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, GrowthSpec, Key, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::app::downloads_page::Item;
use crate::ui::components::widgets;
use crate::ui::downloads::download_row;
use crate::ui::theme::{self, Theme};
use crate::ui::{DOWNLOADS_SCROLL, DOWNLOADS_SEARCH, icons};

use super::PageContext;
use super::layout::PageLayout;

const SEARCH_WIDTH: f32 = 520.0;

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    let (state, theme) = (cx.state, cx.theme);
    let filter = state.downloads_route_filter().unwrap_or_default();
    let (total, active) = state.downloads_page.refresh(&state.browser, filter);
    let filtering = !filter.trim().is_empty();

    let content = if total == 0 {
        empty(state, filtering, cx)
    } else {
        list(state, theme, cx.reduced_motion)
    };
    PageLayout::new(DOWNLOADS_SCROLL, &icons::DOWNLOAD, content)
        .description(summary(state, total, active, filtering))
        .toolbar(search(state, theme))
}

/// Every match in one list that builds only the rows near the viewport, so thousands of downloads
/// cost no more than a screenful. Headings are rows of the list, and stay pinned while their
/// section scrolls.
fn list(state: &AppState, theme: &Theme, reduced: bool) -> El {
    let rows = Rc::new(theme.clone());
    let headings = state.downloads_page.heading_rows();
    let positions = state.downloads_page.positions();
    let list = col()
        .key("downloads-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .role("list")
        .label("Downloads")
        .virtual_rows(
            state.downloads_page.len(),
            theme::DOWNLOAD_ROW_HEIGHT,
            |state: &AppState, index| match state.downloads_page.item(index) {
                Some(Item::Download(download)) => format!("download-{}", download.id.get()).into(),
                _ => format!("downloads-heading-{index}").into(),
            },
            move |state: &AppState, index| match state.downloads_page.item(index) {
                Some(Item::Heading(title)) => heading(title, &rows),
                Some(Item::Download(download)) => {
                    download_row(state, &download, &rows, reduced, false)
                }
                None => el(),
            },
        )
        .virtual_sticky_headers(headings)
        .virtual_row_set_pos(move |index| positions.get(index).copied().flatten());
    widgets::group(theme).child(list)
}

fn heading(title: &str, theme: &Theme) -> El {
    row()
        .w_full()
        .h(theme::PAGE_NAV_ROW_HEIGHT + space::S2)
        .px(theme::PAGE_GROUP_PADDING)
        .center_y()
        .fill(theme.settings_surface)
        .child(
            text(title.to_owned())
                .font(type_::LABEL)
                .color(theme.text_muted)
                .role("heading"),
        )
}

fn summary(state: &AppState, total: usize, active: usize, filtering: bool) -> String {
    let noun = |count: usize| if count == 1 { "download" } else { "downloads" };
    match (total, active, filtering) {
        (0, _, false) if state.browser.private => "Not saved in private windows.".into(),
        (0, _, false) => "Everything you download, in one place.".into(),
        (0, _, true) => "Nothing matches your filter.".into(),
        (total, 0, false) => format!("{total} {}", noun(total)),
        (total, active, false) => format!("{total} {}, {active} in progress", noun(total)),
        (total, _, true) => format!("{total} matching {}", noun(total)),
    }
}

fn empty(state: &AppState, filtering: bool, cx: &PageContext) -> El {
    let theme = cx.theme;
    if filtering {
        return widgets::message(
            &icons::SEARCH,
            "No matching downloads",
            "Try another name or site.",
            theme,
        )
        .child(
            Button::new("Clear Filter")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(AppState::clear_downloads_filter)
                .build(&cx.kit),
        );
    }
    let detail = if state.browser.private {
        "Files you download in this private window appear here until it closes."
    } else {
        "Files you download appear here."
    };
    widgets::message(&icons::DOWNLOAD, "No downloads yet", detail, theme).key("downloads-empty")
}

fn search(state: &AppState, theme: &Theme) -> El {
    let field = widgets::search_editor(
        theme,
        &state.downloads_page.input,
        DOWNLOADS_SEARCH,
        "Filter downloads",
        |state| &mut state.downloads_page.input,
    )
    .on_input_change(AppState::downloads_filter_changed)
    .on_input_key(|_: &mut AppState, event, tx| {
        if event.key == Key::Escape {
            tx.focus(crate::ui::VIEWPORT, false);
            true
        } else {
            false
        }
    });
    widgets::search_field(
        theme,
        field,
        DOWNLOADS_SEARCH,
        "downloads-search-clear",
        !state.downloads_page.input.text.is_empty(),
        AppState::clear_downloads_filter,
    )
    .max_w(SEARCH_WIDTH)
    .shrink()
}
