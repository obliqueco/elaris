// SPDX-License-Identifier: GPL-3.0-only

//! The favourites only one Space shows, listed before that Space is deleted.

use std::collections::HashMap;
use std::rc::Rc;

use elaris_core::address::compact_address;
use elaris_session::internal::InternalRoute;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, GrowthSpec, ScrollSpec, TextStyle, col, el, icon, row, text};

use crate::app::{AppState, space_delete::DeleteSpace};
use crate::tab::{Tab, TabId};
use crate::ui::components::tab_panel::{tab_labels, tab_symbol};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

const ROW: f32 = 34.0;
const SYMBOL: f32 = 14.0;
/// More favourites than this start as the first `PREVIEW` and a row that shows the rest.
const SHORT_LIST: usize = 4;
const PREVIEW: usize = 3;
/// How many rows the full list shows before it scrolls. The half row hints at the rest.
const VISIBLE_ROWS: f32 = 6.5;

pub(super) fn message(delete: &DeleteSpace) -> String {
    let them = if delete.favourites().len() == 1 {
        "it"
    } else {
        "them"
    };
    format!(
        "Move {them} to “{}” or remove {them}. If you move {them}, you may need to sign in again.",
        delete.destination()
    )
}

pub(super) fn action(verb: &str, delete: &DeleteSpace) -> String {
    match delete.favourites().len() {
        1 => format!("{verb} favourite"),
        count => format!("{verb} {count} favourites"),
    }
}

fn site(tab: &Tab) -> &str {
    let Some(pin) = tab.pinned_page() else {
        return tab_labels(tab).0;
    };
    if let Some(route) = InternalRoute::parse(&pin.url) {
        let title = tab.custom_title().unwrap_or(&pin.title);
        return if title.trim().is_empty() {
            route.page().map_or(pin.url.as_str(), |page| page.title())
        } else {
            title
        };
    }
    compact_address(&pin.url)
}

pub(super) fn list(state: &AppState, favourites: &[TabId], expanded: bool, theme: &Theme) -> El {
    let tab = |id: &TabId| state.browser.tab(*id);
    let mut sites = HashMap::new();
    for name in favourites.iter().filter_map(tab).map(site) {
        *sites.entry(name).or_insert(0) += 1;
    }
    // Favourites of the same site go by their titles.
    let rows: Rc<[(TabId, bool)]> = favourites
        .iter()
        .map(|id| (*id, tab(id).is_some_and(|tab| sites[site(tab)] > 1)))
        .collect();
    let count = rows.len();
    let well = col()
        .w_full()
        .radius(theme::DIALOG_ACTION_INSET)
        .continuous_corners()
        .fill(theme.dialog_well());
    let items = col().w_full().role("list").label("Favourites");
    if !expanded {
        let shown = if count > SHORT_LIST { PREVIEW } else { count };
        let items = items.children((0..shown).map(|index| favourite(state, &rows, index, theme)));
        return well
            .child(items)
            .children((shown < count).then(|| more(count - shown, theme)));
    }
    let keys = Rc::clone(&rows);
    let version = Rc::clone(&rows);
    let theme = theme.clone();
    let focus = theme.focus;
    let items = items
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            ROW,
            move |_: &AppState, index| key(keys[index].0).into(),
            move |state: &AppState, index| favourite(state, &rows, index, &theme),
        )
        .virtual_rows_version(version)
        .virtual_overscan(theme::LIST_OVERSCAN, theme::LIST_REMOUNT_EDGE);
    well.key("space-favourites")
        .role("group")
        .label("All favourites")
        .h((count as f32).min(VISIBLE_ROWS) * ROW)
        .scroll(ScrollSpec::default())
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, focus)
        .child(items)
}

fn key(id: TabId) -> String {
    format!("space-favourite-{}", id.raw())
}

fn line(first: bool, theme: &Theme) -> El {
    row()
        .w_full()
        .h(ROW)
        .px(space::S3)
        .gap(9.0)
        .center_y()
        .children((!first).then(|| {
            el().absolute(0.0, 0.0)
                .w_full()
                .h(0.5)
                .fill(theme.separator)
                .a11y_hidden()
        }))
}

fn favourite(state: &AppState, rows: &[(TabId, bool)], index: usize, theme: &Theme) -> El {
    let (id, by_title) = rows[index];
    let Some(tab) = state.browser.tab(id) else {
        return el().h(ROW);
    };
    let (title, symbol) = if let Some(pin) = tab.pinned_page() {
        let title = tab.custom_title().unwrap_or(&pin.title);
        let symbol = if let Some(favicon) = &pin.favicon {
            el().size(SYMBOL, SYMBOL)
                .pixels(&crate::tab::favicon_pixels(favicon))
        } else {
            let route = InternalRoute::parse(&pin.url);
            icon(crate::ui::internal::page_icon(route.as_ref()), SYMBOL).color(theme.icon)
        };
        (title, symbol)
    } else {
        (tab_labels(tab).0, tab_symbol(tab, SYMBOL, theme))
    };
    let name = if by_title && !title.trim().is_empty() {
        title
    } else {
        site(tab)
    };
    line(index == 0, theme)
        .key(key(id))
        .role("listitem")
        .label(name)
        .position_in_set(index + 1, rows.len())
        .child(symbol.a11y_hidden())
        .child(
            text(name)
                .font(TextStyle::new(13.0, 500.0))
                .color(theme.text)
                .single_line()
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
}

fn more(hidden: usize, theme: &Theme) -> El {
    line(false, theme)
        .key("space-favourites-more")
        .hover(theme.hover)
        .press(theme.press)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .focusable(true)
        .role("button")
        .label(format!("Show {hidden} more favourites"))
        .on_press_tx(AppState::show_all_stranded_favourites)
        .child(
            icon(&icons::MORE, SYMBOL)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
        .child(
            text(format!("{hidden} more"))
                .font(type_::BODY)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
}
