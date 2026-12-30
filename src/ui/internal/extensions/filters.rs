// SPDX-License-Identifier: GPL-3.0-only

use elaris::ladybird::InstalledExtension;
use elaris_ui::tok::space;
use elaris_ui::{Align, El, Key, Side, col, row};
use elaris_ui_kit::Button;

use super::PageContext;
use crate::app::{AppState, ExtensionFilter};
use crate::ui::components::{
    menu::{Menu, MenuItem},
    widgets,
};
use crate::ui::{EXTENSIONS_SCROLL, EXTENSIONS_SEARCH, icons};

const FILTER: &str = "extensions-filter";

fn label(filter: ExtensionFilter, compact: bool) -> &'static str {
    match filter {
        ExtensionFilter::All if compact => "All",
        ExtensionFilter::All => "All extensions",
        ExtensionFilter::Enabled => "Enabled",
        ExtensionFilter::Disabled => "Disabled",
        ExtensionFilter::Pinned => "Pinned",
        ExtensionFilter::Private if compact => "Private",
        ExtensionFilter::Private => "Private access",
        ExtensionFilter::Attention if compact => "Attention",
        ExtensionFilter::Attention => "Needs attention",
    }
}

pub(super) fn status(item: &InstalledExtension) -> Option<&str> {
    if item.removal_pending {
        Some("Restart Elaris to finish removing this extension.")
    } else if let Some(error) = item
        .load_error
        .as_deref()
        .filter(|err| !err.trim().is_empty())
    {
        Some(error)
    } else if item.can_review {
        Some("Review this extension’s permissions before it can run.")
    } else if item.update_pending {
        Some("Restart Elaris to finish updating.")
    } else if item.enabled && !item.loaded {
        Some("This extension couldn’t start.")
    } else {
        None
    }
}

/// Whether the page offers to unpin `item`. A disabled extension can only be unpinned, whether or
/// not the tab layout has a button for it.
pub(super) fn pinned(state: &AppState, item: &InstalledExtension) -> bool {
    if item.enabled {
        state.extension_pin_shown(&item.id)
    } else {
        state.is_extension_pinned(&item.id)
    }
}

fn matches(state: &AppState, item: &InstalledExtension, filter: ExtensionFilter) -> bool {
    match filter {
        ExtensionFilter::All => true,
        ExtensionFilter::Enabled => item.enabled && !item.removal_pending,
        ExtensionFilter::Disabled => !item.enabled && !item.removal_pending,
        ExtensionFilter::Pinned => pinned(state, item),
        ExtensionFilter::Private => item.private_browsing_allowed && !item.private_browsing_refused,
        ExtensionFilter::Attention => status(item).is_some(),
    }
}

pub(super) fn visible<'a>(
    state: &AppState,
    list: &'a [InstalledExtension],
) -> Vec<&'a InstalledExtension> {
    let page = &state.extensions_page;
    let query = page.search.text.trim().to_lowercase();
    list.iter()
        .filter(|item| {
            matches(state, item, page.filter)
                && (query.is_empty()
                    || item.name.to_lowercase().contains(&query)
                    || item.id.to_lowercase().contains(&query))
        })
        .collect()
}

pub(super) fn summary(cx: &PageContext, list: &[InstalledExtension], shown: usize) -> String {
    let total = list.len();
    let page = &cx.state.extensions_page;
    if page.filter != ExtensionFilter::All || !page.search.text.trim().is_empty() {
        return format!("Showing {shown} of {total}");
    }
    let count = |filter| {
        list.iter()
            .filter(|item| matches(cx.state, item, filter))
            .count()
    };
    let enabled = count(ExtensionFilter::Enabled);
    let mut summary = format!("{enabled} of {total} enabled");
    match count(ExtensionFilter::Attention) {
        0 => {}
        1 => summary.push_str(" · 1 needs attention"),
        n => summary.push_str(&format!(" · {n} need attention")),
    }
    summary
}

pub(super) fn search(cx: &mut PageContext) -> El {
    let page = &cx.state.extensions_page;
    let editor = widgets::editor(
        cx.theme,
        &page.search,
        EXTENSIONS_SEARCH,
        "Search installed extensions",
        if cx.compact {
            "Search"
        } else {
            "Search installed extensions"
        },
        |state| &mut state.extensions_page.search,
    )
    .on_input_change(|_: &mut AppState, tx| tx.scroll_to_instant(EXTENSIONS_SCROLL, 0.0, 0.0))
    .on_input_key(|state: &mut AppState, event, tx| {
        if event.key != Key::Escape {
            return false;
        }
        if state.extensions_page.search.text.is_empty() {
            tx.focus(crate::ui::VIEWPORT, false);
        } else {
            state.extensions_page.search.clear();
            tx.scroll_to_instant(EXTENSIONS_SCROLL, 0.0, 0.0);
        }
        true
    });
    let field = cx.search_field(
        editor,
        EXTENSIONS_SEARCH,
        "extensions-installed-clear",
        !page.search.text.is_empty(),
        |state, tx| {
            state.extensions_page.search.clear();
            tx.scroll_to_instant(EXTENSIONS_SCROLL, 0.0, 0.0);
        },
    );
    let open = cx.state.open_dropdown == Some(FILTER);
    let narrow = cx.width < 416.0;
    let button = Button::new(label(page.filter, narrow))
        .icon(&icons::CHEVRON_DOWN)
        .on_press(|state: &mut AppState| {
            state.open_keyed_dropdown(FILTER);
        })
        .build(&cx.kit)
        .min_w(if narrow { 96.0 } else { 148.0 })
        .px(if narrow { space::S2 } else { space::S3 })
        .label(format!("Filter extensions: {}", label(page.filter, false)))
        .key("extensions-filter-field");
    let mut menu = Menu::new(FILTER)
        .trigger(button)
        .open(open)
        .placement(Side::Bottom, Align::End)
        .on_close(|state| state.open_dropdown = None);
    if open {
        for filter in [
            ExtensionFilter::All,
            ExtensionFilter::Enabled,
            ExtensionFilter::Disabled,
            ExtensionFilter::Pinned,
            ExtensionFilter::Private,
            ExtensionFilter::Attention,
        ] {
            menu = menu.item(
                MenuItem::new(label(filter, false))
                    .checked(filter == page.filter)
                    .on_select_tx(move |state, tx| {
                        state.open_dropdown = None;
                        state.extensions_page.filter = filter;
                        tx.scroll_to_instant(EXTENSIONS_SCROLL, 0.0, 0.0);
                    }),
            );
        }
    }
    row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(menu.build(cx.state, cx.theme, cx.overlays))
}
