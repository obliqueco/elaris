// SPDX-License-Identifier: GPL-3.0-only

//! Installed extensions and discovery through Firefox Add-ons.

mod discover;
mod filters;
mod installed;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, el, icon, row, text};
use elaris_ui_kit::{Button, IconButton, SegmentedControl};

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
            &icons::EXTENSION,
            widgets::message(
                &icons::INFO,
                "Extension management unavailable",
                "Manage extensions in a non-private window of the default profile.",
                theme,
            ),
        );
    }
    let page = &state.extensions_page;
    let Some(list) = &page.list else {
        let content = match &page.load_error {
            Some(error) => panel(theme)
                .center()
                .pb(theme::PAGE_SECTION_GAP)
                .child(widgets::message(
                    &icons::INFO,
                    "Extensions unavailable",
                    error,
                    theme,
                ))
                .children(state.extensions_manageable().then(|| {
                    Button::new("Try again")
                        .icon(&icons::RELOAD)
                        .on_press(AppState::retry_extensions)
                        .build(&cx.kit)
                        .key("extensions-retry")
                })),
            None => widgets::loading("Loading extensions…", theme),
        };
        return PageLayout::new(EXTENSIONS_SCROLL, &icons::EXTENSION, content);
    };
    let discovering = page.catalog.open;
    let mut tools = col()
        .w_full()
        .gap(space::S3)
        .child(navigation(cx, discovering));
    if discovering {
        tools = tools.child(discover::search(cx));
        return PageLayout::new(DISCOVER_SCROLL, &icons::EXTENSION, discover::view(cx, list))
            .description("Searches are sent to Mozilla.")
            .toolbar(tools);
    }
    if !list.is_empty() {
        tools = tools.child(filters::search(cx));
    }
    let visible = filters::visible(cx.state, list);
    PageLayout::new(
        EXTENSIONS_SCROLL,
        &icons::EXTENSION,
        installed::view(cx, list, &visible),
    )
    .description(filters::summary(cx, list, visible.len()))
    .toolbar(tools)
}

fn navigation(cx: &PageContext, discovering: bool) -> El {
    let switch = SegmentedControl::new(&["Installed", "Discover"], Some(usize::from(discovering)))
        .label("Extensions view")
        .width(Some(if cx.compact { 184.0 } else { 220.0 }))
        .on_pick(|state: &mut AppState, index, tx| {
            if index == 1 {
                state.discover_extensions();
                tx.focus(crate::ui::DISCOVER_SEARCH, false);
            } else {
                state.extensions_page.catalog.open = false;
            }
        })
        .build(&cx.kit)
        .key("extensions-view");
    let install = if cx.width < 416.0 {
        IconButton::new(&icons::FOLDER)
            .label("Install from file")
            .help("Install from file…")
            .on_press_tx(AppState::choose_extension_to_install)
            .build(&cx.kit)
    } else {
        Button::new("Install from file…")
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

fn panel(theme: &Theme) -> El {
    widgets::group(theme)
        .fill(theme.overlay_panel)
        .border(1.0, theme.overlay_border)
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
                        .wrap(),
                )
                .child(
                    text(subtitle)
                        .font(type_::LABEL)
                        .color(cx.theme.text_muted)
                        .wrap(),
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
    text(line).font(type_::BODY).color(theme.text_muted).wrap()
}
