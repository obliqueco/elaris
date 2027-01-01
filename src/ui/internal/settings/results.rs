// SPDX-License-Identifier: GPL-3.0-only

//! Group matches in order of their best hit, so Enter still opens the first result.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, icon, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use super::search::{self, Hit};
use super::{CATEGORIES, section, shell};
use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::internal::PageContext;
use crate::ui::{icons, theme};

const PREVIEW_COUNT: usize = 4;

pub(super) fn results(cx: &PageContext, query: &str) -> El {
    let hits = search::search(query, cx.state, CATEGORIES);
    let list = col()
        .key("settings-search-results")
        .w_full()
        .gap(theme::PAGE_GROUP_GAP);
    if hits.is_empty() {
        return list.child(empty(cx));
    }
    let summary = match hits.len() {
        1 => "1 match".to_owned(),
        n => format!("{n} matches"),
    };
    let mut groups: Vec<(&str, Vec<Hit>)> = Vec::new();
    for hit in hits {
        if let Some((_, group)) = groups.iter_mut().find(|(key, _)| *key == hit.category) {
            group.push(hit);
        } else {
            groups.push((hit.category, vec![hit]));
        }
    }
    list.child(
        row()
            .w_full()
            .center_y()
            .flex_wrap()
            .gap(space::S2)
            .child(shell::heading(cx, "Search results"))
            .child(text(summary).font(type_::BODY).color(cx.theme.text_muted)),
    )
    .children(groups.into_iter().map(|(_, hits)| group(cx, hits)))
}

fn group(cx: &PageContext, hits: Vec<Hit>) -> El {
    let title = hits[0].category_title;
    let category = hits[0].category;
    let more = hits.len().saturating_sub(PREVIEW_COUNT);
    let collapsed = more > 0 && !cx.state.expanded_search_groups.contains(&category);
    let reveal = collapsed.then(|| {
        let first = format!("result-{}", hits[PREVIEW_COUNT].target);
        let noun = if more == 1 { "result" } else { "results" };
        Button::new(format!("Show {more} More"))
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |state: &mut AppState, tx| {
                state.expanded_search_groups.push(category);
                tx.focus_when_shown(first.clone(), true);
            })
            .build(&cx.kit)
            .key(format!("more-{category}"))
            .label(format!("Show {more} more {noun} in {title}"))
    });
    let limit = if collapsed { PREVIEW_COUNT } else { hits.len() };
    section(
        title,
        cx.theme,
        hits.into_iter()
            .take(limit)
            .map(|hit| result(cx, hit))
            .chain(reveal),
    )
}

fn empty(cx: &PageContext) -> El {
    let clear = cx
        .clear_search_button("Clear Search", shell::SEARCH_FIELD, shell::clear_search)
        .key("settings-empty-clear");
    widgets::list_message(
        &icons::SEARCH,
        "No matching settings",
        "Try a shorter term like “zoom”, or search for a keyboard shortcut.",
        cx,
    )
    .key("settings-search-empty")
    .child(clear)
}

fn result(cx: &PageContext, hit: Hit) -> El {
    let theme = cx.theme;
    let Hit {
        category,
        category_title,
        title,
        detail,
        target,
    } = hit;
    let mut copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(theme::PAGE_ROW_COPY_GAP)
        .child(widgets::row_title(title, theme).wrap());
    if !detail.is_empty() && category != super::KEYBOARD_CATEGORY {
        copy = copy.child(
            text(detail)
                .font(type_::BODY)
                .color(theme.text_muted)
                .wrap(),
        );
    }
    row()
        .key(format!("result-{target}"))
        .w_full()
        .role("button")
        .label(format!("{title}, {category_title}"))
        .radius(theme::FIELD_RADIUS)
        .hover(theme.hover)
        .press(theme.press)
        .center_y()
        .gap(space::S2)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .on_press_tx(move |state: &mut AppState, tx| {
            state.open_setting(category, target.clone(), tx)
        })
        .child(copy)
        .child(
            icon(&icons::CHEVRON_RIGHT, theme::ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
}
