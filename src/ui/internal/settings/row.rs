// SPDX-License-Identifier: GPL-3.0-only

//! Rows built from an [`Entry`]: its title and description, a trailing control, and the brief
//! highlight a search result leaves.

use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Key, TextEdit, Transition, Tx, col, el, icon, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::icons;
use crate::ui::internal::PageContext;
use crate::ui::theme;

use super::entry::Entry;

pub(super) fn page_link(cx: &PageContext, key: &str, title: Option<&str>) -> El {
    let page = super::CATEGORIES
        .iter()
        .find(|cat| cat.nav.key == key)
        .expect("registered settings page");
    let key = page.nav.key;
    let theme = cx.theme;
    let chevron = icon(&icons::CHEVRON_RIGHT, theme::ICON).color(theme.icon);
    let tile = title.is_none().then(|| {
        row()
            .size(theme::ICON_TILE, theme::ICON_TILE)
            .center()
            .radius(theme::FIELD_RADIUS)
            .continuous_corners()
            .fill(theme.overlay_control)
            .child(icon(page.nav.icon, theme::ICON + space::S1).color(theme.icon))
            .a11y_hidden()
    });
    let title = title.unwrap_or(page.nav.title);
    row()
        .key(format!("related-{key}"))
        .w_full()
        .center_y()
        .gap(space::S3)
        .role("button")
        .label(title)
        .description(page.summary)
        .focusable(true)
        .radius(theme::FIELD_RADIUS)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .hover(theme.hover)
        .press(theme.press)
        .on_press_tx(move |state: &mut AppState, tx| super::nav::open_category(state, key, tx))
        .children(tile)
        .child(
            widgets::inline_preference(cx, title, page.summary, chevron)
                .w(0.0)
                .grow(1.0)
                .a11y_hidden(),
        )
}

pub(super) fn related(cx: &PageContext, keys: &[&str]) -> El {
    super::settings_rows(cx.theme, keys.iter().map(|key| page_link(cx, key, None)))
}

/// `entry`'s row with `control` trailing.
pub(super) fn setting(cx: &PageContext, entry: &Entry, control: El) -> El {
    described(cx, entry, entry.description, control)
}

/// A simple boolean preference. Read again on activation so repeated presses use live state.
pub(super) fn preference(
    cx: &mut PageContext,
    entry: &Entry,
    enabled: fn(&AppState) -> bool,
    set: fn(&mut AppState, bool),
) -> El {
    let switch = cx.switch(entry.id, entry.title, enabled, move |state, next, _| {
        set(state, next)
    });
    toggle(cx, entry, switch)
}

/// A row for a switch, which stays beside its text however narrow the pane, where other controls
/// drop beneath it.
pub(super) fn toggle(cx: &PageContext, entry: &Entry, switch: El) -> El {
    marked(
        cx,
        entry.key(),
        widgets::switch_setting(cx, entry.row_title, entry.description, switch),
    )
}

/// A row whose description depends on the setting's value, such as a current default.
pub(super) fn described(cx: &PageContext, entry: &Entry, description: &str, control: El) -> El {
    marked(
        cx,
        entry.key(),
        widgets::setting(cx, entry.row_title, description, control),
    )
}

/// A row whose second line is custom, such as a truncated path.
pub(super) fn with_detail(cx: &PageContext, entry: &Entry, detail: El, control: El) -> El {
    marked(
        cx,
        entry.key(),
        widgets::setting_with(cx, entry.row_title, detail, control),
    )
}

/// Gives `row` the key search scrolls to, and the highlight while a search result has it open.
pub(super) fn marked(cx: &PageContext, key: String, row: El) -> El {
    let inset = [-theme::PAGE_GROUP_PADDING, -theme::PAGE_ROW_PADDING];
    let glow = highlight(cx, &key, inset);
    col().key(key).w_full().children(glow).child(row)
}

pub(super) fn highlight(cx: &PageContext, key: &str, [x, y]: [f32; 2]) -> Option<El> {
    let lit = cx
        .state
        .settings_highlight
        .as_ref()
        .is_some_and(|(lit, _)| lit == key);
    lit.then(|| {
        el().key("setting-highlight")
            .pin(Some(x), Some(y), Some(x), Some(y))
            .fill(cx.theme.accent.alpha(theme::PAGE_HIGHLIGHT_ALPHA))
            .transition(if cx.reduced_motion {
                Transition::none()
            } else {
                Transition::opacity()
            })
            .inert()
            .a11y_hidden()
    })
}

/// The row in place of a list whose [`filter`] matches nothing, with a button that clears the
/// filter and returns to its field.
pub(super) fn unmatched(
    cx: &PageContext,
    title: &str,
    key: &'static str,
    clear: fn(&mut AppState, &mut Tx),
) -> El {
    let detail = text("Try another word, or clear the filter.")
        .font(type_::BODY)
        .color(cx.theme.text_muted)
        .wrap();
    let button = Button::new("Clear Filter")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(move |state: &mut AppState, tx| {
            clear(state, tx);
            tx.focus(key, true);
        })
        .build(&cx.kit)
        .key(format!("{key}-empty-clear"));
    widgets::setting_with(cx, title, detail, button)
}

/// A local filter clears independently of the Settings-wide query. The standard
/// search field restores focus when its clear button disappears.
pub(super) fn filter(
    cx: &PageContext,
    input: &TextEdit,
    key: &'static str,
    label: &str,
    edit: fn(&mut AppState) -> &mut TextEdit,
    clear: fn(&mut AppState, &mut Tx),
) -> El {
    let field = widgets::search_editor(cx.theme, input, key, label, edit).on_input_key(
        move |state: &mut AppState, event, tx| match event.key {
            Key::Escape if !edit(state).text.is_empty() => {
                clear(state, tx);
                true
            }
            Key::Enter => true,
            _ => false,
        },
    );
    widgets::search_field(
        cx.theme,
        field,
        key,
        &format!("{key}-clear"),
        !input.text.is_empty(),
        clear,
    )
}
