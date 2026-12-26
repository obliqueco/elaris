// SPDX-License-Identifier: GPL-3.0-only

use elaris::ladybird::InstalledExtension;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Key, Tx, col, el, icon, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use super::{DISCOVER_SCROLL, PageContext, hint, identity, note, panel};
use crate::app::{AppState, CatalogAddon};
use crate::ui::{DISCOVER_SEARCH, components::widgets, icons, theme};

pub(super) fn view(cx: &PageContext, installed: &[InstalledExtension]) -> El {
    let catalog = &cx.state.extensions_page.catalog;
    let mut content = col().w_full().gap(theme::PAGE_ROW_GAP).child(hint(
        cx.theme,
        "Firefox extensions aren’t tested on Elaris. Review permissions before installing.",
    ));
    if let Some(error) = catalog.error
        && catalog.results.is_empty()
    {
        content = content.child(
            panel(cx.theme)
                .center()
                .child(widgets::message(
                    &icons::INFO,
                    "Firefox Add-ons",
                    error,
                    cx.theme,
                ))
                .child(
                    Button::new("Try again")
                        .icon(&icons::RELOAD)
                        .on_press_tx(submit)
                        .build(&cx.kit)
                        .key("discover-retry")
                        .mb(theme::PAGE_ROW_GAP),
                ),
        );
    }
    if !catalog.results.is_empty() {
        let heading = if catalog.query.is_empty() {
            "Popular on Firefox Add-ons".to_owned()
        } else {
            format!("Results for “{}”", catalog.query)
        };
        let mut grid = col().w_full().gap(space::S3).child(
            text(heading)
                .font(theme::PAGE_SECTION_TITLE)
                .color(cx.theme.text)
                .wrap()
                .role("heading"),
        );
        let columns = if cx.width < 640.0 { 1 } else { 2 };
        for items in catalog.results.chunks(columns) {
            let mut line = row().w_full().items_stretch().gap(space::S3);
            for item in items {
                let present = installed.iter().any(|extension| extension.id == item.guid);
                line = line.child(card(cx, item, present));
            }
            if items.len() < columns {
                line = line.child(el().w(0.0).grow(1.0));
            }
            grid = grid.child(line);
        }
        content = content.child(grid);
    } else if !catalog.busy() && catalog.error.is_none() {
        content = content.child(widgets::message(
            &icons::SEARCH,
            "No extensions found",
            "Try a different name or keyword.",
            cx.theme,
        ));
    }
    if catalog.busy() && catalog.downloading.is_none() {
        content = content.child(widgets::loading("Loading Firefox Add-ons…", cx.theme));
    } else if catalog.more {
        content = content.child(
            row().w_full().center().child(
                Button::new("Show more")
                    .disabled(catalog.busy())
                    .on_press(|state: &mut AppState| state.search_extensions(true))
                    .build(&cx.kit)
                    .key("extensions-more"),
            ),
        );
    }
    content
}

fn card(cx: &PageContext, item: &CatalogAddon, installed: bool) -> El {
    let mut author = item.author().unwrap_or("Unknown author").to_owned();
    if installed || item.rating().is_some() {
        author.push_str(&format!(" · v{}", item.version()));
    }
    let footer = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(metadata(cx, item, installed))
        .child(action(cx, item, installed));
    panel(cx.theme)
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .padding(theme::PAGE_GROUP_PADDING)
        .gap(space::S3)
        .key(format!("discover-{}", item.guid))
        .child(
            row()
                .w_full()
                .child(identity(cx, &item.guid, item.name(), &author)),
        )
        .child(
            col().w_full().grow(1.0).child(
                note(item.summary(), cx.theme)
                    .max_lines(3)
                    .help(item.summary()),
            ),
        )
        .child(footer)
}

fn metadata(cx: &PageContext, item: &CatalogAddon, installed: bool) -> El {
    let meta = row().min_w(0.0).grow(1.0).center_y().gap(space::S1);
    if installed {
        return meta
            .child(
                icon(&icons::CHECK, theme::MENU_ICON)
                    .color(cx.theme.window_accent_ink())
                    .a11y_hidden(),
            )
            .child(
                text("Installed")
                    .font(type_::LABEL)
                    .color(cx.theme.text_muted),
            );
    }
    let Some((rating, count)) = item.rating() else {
        return meta.child(
            text(format!("v{}", item.version()))
                .font(type_::LABEL)
                .color(cx.theme.text_muted)
                .wrap()
                .shrink(),
        );
    };
    let unit = if count == 1 { "rating" } else { "ratings" };
    let mut count = count.to_string();
    let mut at = count.len();
    while at > 3 {
        at -= 3;
        count.insert(at, ',');
    }
    let detail = format!("{rating:.1} out of 5 from {count} {unit} on Firefox Add-ons");
    meta.help(&detail)
        .child(
            icon(&icons::STAR_FILLED, theme::MENU_ICON)
                .color(cx.theme.icon)
                .a11y_hidden(),
        )
        .child(
            text(format!("{rating:.1} ({count})"))
                .font(type_::LABEL)
                .color(cx.theme.text_muted)
                .label(detail)
                .shrink()
                .truncate(),
        )
}

fn action(cx: &PageContext, item: &CatalogAddon, installed: bool) -> El {
    let catalog = &cx.state.extensions_page.catalog;
    let id = item.guid.clone();
    let button = if installed {
        Button::new("Manage")
            .icon(&icons::SETTINGS)
            .disabled(catalog.busy())
            .on_press_tx(move |state: &mut AppState, tx| state.show_extension_details(&id, tx))
            .build(&cx.kit)
            .label(format!("Manage {}", item.name()))
    } else {
        let downloading = catalog.downloading.as_ref() == Some(&id);
        Button::new(if downloading {
            "Downloading…"
        } else {
            "Add to Elaris"
        })
        .icon(if downloading {
            &icons::DOWNLOAD
        } else {
            &icons::PLUS
        })
        .disabled(catalog.busy())
        .on_press(move |state: &mut AppState| state.download_extension(&id))
        .build(&cx.kit)
        .label(if downloading {
            format!("Downloading {}", item.name())
        } else {
            format!("Add {} to Elaris", item.name())
        })
    };
    button.key(format!("discover-add-{}", item.guid))
}

fn submit(state: &mut AppState, tx: &mut Tx) {
    if state.extensions_page.catalog.downloading.is_none() {
        tx.scroll_to_instant(DISCOVER_SCROLL, 0.0, 0.0);
        state.search_extensions(false);
    }
}

pub(super) fn search(cx: &PageContext) -> El {
    let catalog = &cx.state.extensions_page.catalog;
    let editor = widgets::editor(
        cx.theme,
        &catalog.input,
        DISCOVER_SEARCH,
        "Search Firefox Add-ons",
        if cx.width < 416.0 {
            "Find add-ons"
        } else {
            "Search Firefox Add-ons"
        },
        |state| &mut state.extensions_page.catalog.input,
    )
    .on_input_key(|state: &mut AppState, event, tx| {
        match event.key {
            Key::Enter => submit(state, tx),
            Key::Escape => tx.focus(crate::ui::VIEWPORT, false),
            _ => return false,
        }
        true
    });
    let field = widgets::search_field(
        cx.theme,
        editor,
        DISCOVER_SEARCH,
        "extensions-clear",
        !catalog.input.text.is_empty(),
        |state, tx| {
            state.extensions_page.catalog.input.clear();
            submit(state, tx);
        },
    );
    let controls = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(
            Button::new("Search")
                .variant(ButtonVariant::Submit)
                .disabled(catalog.downloading.is_some())
                .on_press_tx(submit)
                .build(&cx.kit)
                .key("extensions-search"),
        );
    if let Some(error) = catalog.error
        && !catalog.results.is_empty()
    {
        col()
            .w_full()
            .gap(space::S2)
            .child(controls)
            .child(hint(cx.theme, error).role("status").label(error))
    } else {
        controls
    }
}
