// SPDX-License-Identifier: GPL-3.0-only

//! Installed extensions and discovery through Firefox Add-ons.

mod discover;
mod filters;
mod installed;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, el, icon, row, text};
use elaris_ui_kit::{Button, ButtonVariant, IconButton, SegmentedControl};

use crate::app::AppState;
use crate::ui::components::{identity::monogram, widgets};
use crate::ui::theme::{self, Theme};
use crate::ui::{EXTENSIONS_SCROLL, icons};

use super::PageContext;
use super::layout::PageLayout;

const DISCOVER_SCROLL: &str = "discover-scroll";

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    let (state, theme) = (cx.state, cx.theme);
    if !state.browser.extensions_allowed(cx.tab) {
        return PageLayout::new(
            EXTENSIONS_SCROLL,
            widgets::list_message(
                &icons::INFO,
                "Extensions unavailable here",
                "Manage extensions in a regular tab using the original container.",
                cx,
            ),
        );
    }
    let page = &state.extensions_page;
    let Some(list) = &page.list else {
        let content = match &page.load_error {
            Some(error) => widgets::list_message(&icons::INFO, "Extensions unavailable", error, cx)
                .children(state.extensions_manageable().then(|| {
                    Button::new("Try Again")
                        .variant(ButtonVariant::Neutral)
                        .on_press(AppState::retry_extensions)
                        .build(&cx.kit)
                        .key("extensions-retry")
                })),
            None => widgets::loading("Loading extensions…", theme),
        };
        return PageLayout::new(EXTENSIONS_SCROLL, content);
    };
    let discovering = page.catalog.open;
    let mut tools = col()
        .w_full()
        .gap(space::S2)
        .child(navigation(cx, discovering));
    if discovering {
        tools = tools.child(discover::search(cx));
        return PageLayout::new(DISCOVER_SCROLL, discover::view(cx, list))
            .description("Mozilla receives your add-on searches.")
            .toolbar(tools)
            .resume(format!("discover {}", page.catalog.query));
    }
    if !list.is_empty() {
        tools = tools.child(filters::search(cx));
    }
    let visible = filters::visible(cx.state, list);
    let layout = PageLayout::new(EXTENSIONS_SCROLL, installed::view(cx, list, &visible))
        .toolbar(tools)
        .resume(format!(
            "installed {:?} {}",
            page.filter,
            page.search.text.trim()
        ));
    if list.is_empty() {
        layout
    } else {
        layout.description(filters::summary(cx, list, visible.len()))
    }
}

fn navigation(cx: &PageContext, discovering: bool) -> El {
    let target = cx.search_target(crate::ui::DISCOVER_SEARCH);
    let switch = SegmentedControl::new(&["Installed", "Discover"], Some(usize::from(discovering)))
        .label("Extensions view")
        .min_width(if cx.compact { 184.0 } else { 220.0 })
        .on_pick(move |state: &mut AppState, index, tx| {
            if index == 1 {
                state.discover_extensions();
                tx.focus(&target, false);
            } else {
                state.extensions_page.catalog.open = false;
            }
        })
        .build(&cx.kit)
        .key("extensions-view");
    let install = if cx.width < 416.0 {
        IconButton::new(&icons::FOLDER)
            .label("Install from File…")
            .help("Install from File…")
            .on_press_tx(AppState::choose_extension_to_install)
            .build(&cx.kit)
    } else {
        Button::new("Install from File…")
            .icon(&icons::FOLDER)
            .on_press_tx(AppState::choose_extension_to_install)
            .build(&cx.kit)
    };
    row()
        .w_full()
        .center_y()
        .justify_between()
        .gap(space::S2)
        .child(switch)
        .child(install.key("extensions-install"))
}

fn identity(cx: &PageContext, id: &str, name: &str, subtitle: &str) -> El {
    let size = theme::ICON_TILE;
    let tile = row()
        .size(size, size)
        .center()
        .a11y_hidden()
        .key(format!("extension-icon-{id}"));
    let tile = if let Some(pixels) = cx
        .state
        .pinned_extension_icon(id)
        .or_else(|| cx.state.extensions_page.catalog.icon(id))
    {
        tile.child(
            el().size(theme::PAGE_HEADER_ICON, theme::PAGE_HEADER_ICON)
                .key(format!("extension-art-{id}"))
                .pixels(pixels),
        )
    } else {
        tile.child(monogram(name, size, cx.theme))
    };
    row()
        .center_y()
        .gap(space::S3)
        .grow(1.0)
        .min_w(0.0)
        .child(tile)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(theme::PAGE_ROW_COPY_GAP)
                .child(
                    text(name)
                        .font(theme::PAGE_SECTION_TITLE)
                        .color(cx.theme.text)
                        .role("heading")
                        .wrap_anywhere(),
                )
                .child(
                    text(subtitle)
                        .font(type_::LABEL)
                        .color(cx.theme.text_muted)
                        .wrap_anywhere(),
                ),
        )
}

fn hint(theme: &Theme, message: &str) -> El {
    row()
        .w_full()
        .gap(space::S2)
        .child(
            icon(&icons::INFO, theme::ICON)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
        .child(col().grow(1.0).min_w(0.0).child(note(message, theme)))
}

fn note(line: &str, theme: &Theme) -> El {
    text(line)
        .font(type_::BODY)
        .color(theme.text_muted)
        .wrap_anywhere()
}
