// SPDX-License-Identifier: GPL-3.0-only

//! Building blocks shared by native pages: categories, sections, grouped rows and inline states.
//!
//! Pages compose these instead of styling their own surfaces, so every page keeps the same
//! edges, spacing and type. All measurements come from the `PAGE_*` tokens in the theme.

use elaris_ui::tok::{space, type_};
use elaris_ui::{
    Align, El, GrowthSpec, Icon, Key, ScrollSpec, Span, TextEdit, Tx, col, el, icon, rich, row,
    text, text_input,
};
use elaris_ui_kit::{Kit, ScrollBar};

use crate::app::AppState;
use crate::ui::theme::{self, Theme};

use crate::ui::components::rule::hairline;
use crate::ui::internal::PageContext;

pub(crate) fn preview_choice(
    theme: &Theme,
    key: String,
    label: &str,
    selected: bool,
    (index, count): (usize, usize),
    preview: El,
) -> El {
    let tick = selected.then(|| {
        el().size(theme::ICON, theme::ICON)
            .radius(theme::ICON / 2.0)
            .fill(theme.accent)
            .center()
            .child(
                icon(&crate::ui::icons::CHECK, theme::ICON - space::S1)
                    .color(elaris_ui::Color::WHITE),
            )
            .a11y_hidden()
    });
    let radius = theme::FIELD_RADIUS + theme::SELECTED_BORDER;
    let frame = col()
        .key("frame")
        .w_full()
        .radius(radius)
        .continuous_corners()
        .padding(theme::SELECTED_BORDER)
        .border(
            theme::SELECTED_BORDER,
            if selected {
                theme.accent
            } else {
                elaris_ui::Color::TRANSPARENT
            },
        )
        .child(preview);
    col()
        .key(key)
        .role("radio")
        .label(label)
        .checked(selected)
        .position_in_set(index + 1, count)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .radius(radius)
        .hover(theme.hover)
        .press(theme.press)
        .gap(space::S1)
        .child(frame)
        .child(
            row().w_full().center().gap(space::S1).children(tick).child(
                text(label)
                    .font(type_::LABEL)
                    .color(if selected {
                        theme.text
                    } else {
                        theme.text_muted
                    })
                    .shrink()
                    .min_w(0.0)
                    .single_line()
                    .truncate()
                    .a11y_hidden(),
            ),
        )
}

/// Makes a floating panel take the clicks that land on it. Elements only catch the pointer
/// through a handler, so without one a click on a popover's padding or text would fall through
/// to the web page behind it.
pub(crate) fn block_pointer(panel: El) -> El {
    panel.on_background_press(|_: &mut AppState| {})
}

/// A titled block of a native page: a heading above its grouped content.
pub(crate) fn section(
    key: impl Into<String>,
    glyph: &'static Icon,
    title: &str,
    theme: &Theme,
    content: El,
) -> El {
    section_frame(theme)
        .key(key)
        .child(section_heading(glyph, title, "", theme))
        .child(content)
}

pub(crate) fn section_tint(theme: &Theme) -> elaris_ui::Color {
    theme.text.alpha(if theme.dark { 0.07 } else { 0.055 })
}

pub(crate) fn section_frame(theme: &Theme) -> El {
    col()
        .w_full()
        .radius(theme::PAGE_SECTION_RADIUS)
        .continuous_corners()
        .fill(section_tint(theme))
        .px(space::S1)
        .pb(space::S1)
}

pub(crate) fn heading_row() -> El {
    let height = theme::FIELD_HEIGHT + space::S1 / 2.0;
    row()
        .key("section-heading")
        .w_full()
        .min_h(height)
        .px(theme::PAGE_GROUP_PADDING)
        .py((height - theme::PAGE_SECTION_TITLE.line_height) / 2.0)
        .gap(space::S2)
        .center_y()
}

fn heading_icon(glyph: &'static Icon, theme: &Theme) -> El {
    icon(glyph, theme::ICON + space::S1 / 2.0)
        .color(theme.icon)
        .a11y_hidden()
}

pub(crate) fn section_heading(glyph: &'static Icon, title: &str, hint: &str, theme: &Theme) -> El {
    let heading = if hint.is_empty() {
        text(title)
            .font(theme::PAGE_SECTION_TITLE)
            .color(theme.text)
    } else {
        rich(
            format!("{title}   →   {hint}"),
            vec![
                Span::new(0, title.len())
                    .bold()
                    .size(theme::PAGE_SECTION_TITLE.size)
                    .color(theme.text),
                Span::new(title.len(), title.len() + "   →   ".len()).color(theme.icon.alpha(0.55)),
            ],
        )
        .font(type_::BODY)
        .color(theme.text_muted)
        .label(title)
        .description(hint)
    };
    heading_row()
        .child(heading_icon(glyph, theme))
        .child(heading.wrap_anywhere().role("heading").w(0.0).grow(1.0))
}

/// [`section_heading`] with `action` at its end, or below a title it has no room beside.
pub(crate) fn section_heading_with(
    glyph: &'static Icon,
    title: &str,
    action: El,
    theme: &Theme,
) -> El {
    let title = text(title)
        .font(theme::PAGE_SECTION_TITLE)
        .color(theme.text)
        .wrap_anywhere()
        .role("heading")
        .shrink();
    heading_row()
        .py(space::S2)
        .flex_wrap()
        .justify_between()
        .child(
            row()
                .shrink()
                .gap(space::S2)
                .center_y()
                .child(heading_icon(glyph, theme))
                .child(title),
        )
        .child(action)
}

/// [`section_heading`] with `caption` under it and `action` beside both, laid out as a
/// [`setting_with`] row is. The title and caption sit where they do without an action.
pub(crate) fn section_heading_captioned(
    cx: &PageContext,
    glyph: &'static Icon,
    title: &str,
    caption: El,
    action: El,
) -> El {
    let copy = col()
        .min_w(0.0)
        .child(section_heading(glyph, title, "", cx.theme))
        .child(caption.px(theme::PAGE_GROUP_PADDING));
    if cx.compact {
        col()
            .w_full()
            .pb(theme::PAGE_ROW_PADDING)
            .gap(theme::PAGE_ROW_PADDING)
            .child(copy.w_full())
            .child(
                row()
                    .w_full()
                    .px(theme::PAGE_GROUP_PADDING)
                    .child(action.shrink()),
            )
    } else {
        row()
            .w_full()
            .center_y()
            .pr(theme::PAGE_GROUP_PADDING)
            .child(copy.grow(1.0).pb(theme::PAGE_ROW_PADDING))
            .child(action)
    }
}

/// The rounded surface that groups a native page's rows.
pub(crate) fn group(theme: &Theme) -> El {
    surface(theme).clip_rounded(theme::PAGE_GROUP_RADIUS)
}

/// A [`group`]'s rounded surface without its clip, for content that flies out of it, such as a
/// matched element returning from a dialog.
pub(crate) fn surface(theme: &Theme) -> El {
    col()
        .w_full()
        .fill(theme.settings_panel.alpha(1.0))
        .radius(theme::PAGE_GROUP_RADIUS)
        .continuous_corners()
        .border(1.0, theme.separator.alpha(0.07))
        .shadow(1.0, space::S1, theme.tab_active_shadow)
}

/// A [`group`] of padded rows divided by inset hairlines. The group's height eases as rows come
/// and go, so a row that a setting shows or hides resizes the surface around it.
pub(crate) fn rows(theme: &Theme, rows: impl IntoIterator<Item = El>) -> El {
    group(theme)
        .growth(GrowthSpec::default())
        .children(padded_rows(theme, rows))
}

/// The padded rows and hairlines between them that [`rows`] holds, for a group built another way.
pub(crate) fn padded_rows(theme: &Theme, rows: impl IntoIterator<Item = El>) -> Vec<El> {
    divided_rows(theme, rows.into_iter().map(|row| padded_row().child(row)))
}

pub(crate) fn padded_row() -> El {
    col()
        .w_full()
        .min_h(theme::PAGE_ROW_MIN_HEIGHT)
        .justify_center()
        .px(theme::PAGE_GROUP_PADDING)
        .py(theme::PAGE_ROW_PADDING)
}

pub(crate) fn divided_rows(theme: &Theme, rows: impl IntoIterator<Item = El>) -> Vec<El> {
    let mut out = Vec::new();
    for (index, content) in rows.into_iter().enumerate() {
        if index > 0 {
            out.push(separator(theme));
        }
        out.push(content);
    }
    out
}

/// A hairline between rows of a [`group`], inset to line up with the rows' content.
pub(crate) fn separator(theme: &Theme) -> El {
    el().w_full()
        .h(1.0)
        .px(theme::PAGE_GROUP_PADDING)
        .child(hairline(theme.separator))
}

/// A labelled control: title and wrapping description, with the control trailing.
pub(crate) fn setting(cx: &PageContext, title: &str, description: &str, control: El) -> El {
    let copy = if description.is_empty() {
        row_title(title, cx.theme).grow(1.0).min_w(0.0).wrap()
    } else {
        setting_copy(cx, title, row_description(description, cx.theme))
    };
    setting_layout(cx, copy, control)
}

fn row_description(description: &str, theme: &Theme) -> El {
    text(description)
        .font(type_::BODY)
        .color(theme.text_muted)
        .wrap()
}

pub(crate) fn inline_preference(
    cx: &PageContext,
    title: &str,
    description: &str,
    control: El,
) -> El {
    inline_setting(
        cx,
        setting_copy(cx, title, row_description(description, cx.theme)),
        control,
    )
}

/// Switches stay beside their labels even in narrow panes.
pub(crate) fn switch_setting(cx: &PageContext, title: &str, description: &str, switch: El) -> El {
    if description.is_empty() {
        let copy = row_title(title, cx.theme).grow(1.0).min_w(0.0).wrap();
        inline_setting(cx, copy, switch)
    } else {
        inline_preference(cx, title, description, switch.description(description))
    }
}

pub(crate) fn inline_setting(cx: &PageContext, copy: El, control: El) -> El {
    row()
        .w_full()
        .gap(if cx.compact {
            space::S2
        } else {
            theme::PAGE_ROW_GAP
        })
        .justify_between()
        .center_y()
        .child(copy)
        .child(control)
}

fn setting_copy(cx: &PageContext, title: &str, detail: El) -> El {
    col()
        .key("setting-copy")
        .grow(1.0)
        .min_w(0.0)
        .gap(theme::PAGE_ROW_COPY_GAP)
        .child(row_title(title, cx.theme).wrap())
        .child(detail)
}

/// A [`setting`] whose secondary line is custom, such as a truncated path.
///
/// In a compact pane the control drops under the copy, on the same leading edge.
pub(crate) fn setting_with(cx: &PageContext, title: &str, detail: El, control: El) -> El {
    setting_layout(cx, setting_copy(cx, title, detail), control)
}

fn setting_layout(cx: &PageContext, copy: El, control: El) -> El {
    if cx.compact {
        col()
            .w_full()
            .gap(theme::PAGE_ROW_PADDING)
            .child(copy)
            // Shrinks no further than a control's own minimum, which fits its labels.
            .child(row().w_full().child(control.shrink()))
    } else {
        inline_setting(cx, copy, control)
    }
}

pub(crate) fn row_title(title: &str, theme: &Theme) -> El {
    text(title).font(theme::PAGE_ROW_TITLE).color(theme.text)
}

pub(crate) fn stacked_copy(title: El, detail: impl Into<String>, theme: &Theme) -> El {
    col().min_w(0.0).gap(space::S1 / 2.0).child(title).child(
        text(detail)
            .font(type_::LABEL)
            .color(theme.text_muted)
            .single_line()
            .truncate()
            .shrink(),
    )
}

pub(crate) fn editor(
    theme: &Theme,
    input: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    edit: impl Fn(&mut AppState) -> &mut TextEdit + 'static,
) -> El {
    text_input(input, type_::BODY)
        .key(key)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .placeholder(placeholder, theme.text_muted)
        .label(label)
        .on_edit(edit)
}

/// Search pages own their navigation and filtering. The field owns labelling,
/// keyboard focus and the clear affordance.
pub(crate) fn search_editor(
    theme: &Theme,
    input: &TextEdit,
    key: &str,
    label: &str,
    edit: fn(&mut AppState) -> &mut TextEdit,
) -> El {
    editor(theme, input, key, label, label, edit)
}

pub(crate) fn search_field(
    theme: &Theme,
    field: El,
    key: impl AsRef<str> + 'static,
    clear_key: &str,
    populated: bool,
    clear: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .h(theme::FIELD_HEIGHT)
        .center_y()
        .gap(space::S2)
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .continuous_corners()
        .fill(theme.text.alpha(if theme.dark { 0.08 } else { 0.055 }))
        .border(1.0, theme.separator)
        .focus_within_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(
            icon(&crate::ui::icons::SEARCH, theme::ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
        .child(field)
        .children(populated.then(|| {
            super::controls::icon_button_style(
                clear_key,
                "Clear search",
                &crate::ui::icons::CLOSE,
                theme::CLOSE_BUTTON,
                theme,
            )
            .role("button")
            .focusable(true)
            .on_press_tx(move |state: &mut AppState, tx| {
                clear(state, tx);
                tx.focus(key.as_ref(), true);
            })
        }))
}

/// A single-line text field filling its row. `edit` finds its text in the state; Return runs
/// `submit`.
pub(crate) fn text_field(
    theme: &Theme,
    input: &TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    edit: fn(&mut AppState) -> &mut TextEdit,
    submit: fn(&mut AppState, &mut Tx),
) -> El {
    let field = editor(theme, input, key, label, placeholder, edit).on_input_key(
        move |state: &mut AppState, event, tx| {
            let enter = event.key == Key::Enter;
            if enter {
                submit(state, tx);
            }
            enter
        },
    );
    field_frame(theme, field)
}

pub(crate) fn field_frame(theme: &Theme, field: El) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .h(theme::FIELD_HEIGHT)
        .center_y()
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .fill(theme.address_field)
        .border(1.0, theme.control_border)
        .focus_within_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(field)
}

/// Buttons laid side by side as one trailing control.
pub(crate) fn actions(buttons: impl IntoIterator<Item = El>) -> El {
    row().gap(space::S2).center_y().children(buttons)
}

pub(crate) fn dialog_kit(theme: &Theme, compact: bool) -> Kit {
    let mut kit = theme.dialog_kit();
    if compact && let Some(dialog) = &mut kit.metrics.dialog {
        dialog.padding = space::S3;
        dialog.radius = dialog.padding + theme::ACTION_HEIGHT / 2.0;
        kit.metrics.dialog_header_gap = Some(space::S2);
    }
    kit
}

pub(crate) fn dialog_inset(kit: &Kit) -> f32 {
    kit.metrics
        .dialog
        .as_ref()
        .map_or(theme::DIALOG_INSET, |dm| dm.padding)
}

pub(crate) fn dialog_fields(key: &str, content: El, kit: &Kit) -> El {
    col()
        .key(key)
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .px(dialog_inset(kit))
        .pt(space::S1)
        .child(content)
        .scroll_bar(kit)
}

pub(crate) fn dialog_message(theme: &Theme, message: impl Into<String>) -> El {
    text(message.into())
        .key("dialog-message")
        .w_full()
        .px(theme::DIALOG_INSET)
        .font(theme::DIALOG_MESSAGE)
        .color(theme.text_muted)
        .wrap()
}

pub(crate) fn dialog_actions(kit: &Kit, buttons: impl IntoIterator<Item = El>) -> El {
    let inset = dialog_inset(kit).min(theme::DIALOG_ACTION_INSET);
    row()
        .w_full()
        .padding(inset)
        .gap(space::S2)
        .children(buttons.into_iter().map(|button| button.w(0.0).grow(1.0)))
}

/// A page's loading state: one quiet line that screen readers announce.
pub(crate) fn loading(text_: &str, theme: &Theme) -> El {
    text(text_.to_owned())
        .font(type_::BODY)
        .color(theme.text_muted)
        .role("status")
        .wrap()
        .px(theme::PAGE_GROUP_PADDING)
        .py(theme::PAGE_SECTION_GAP)
}

pub(crate) fn message(glyph: &'static Icon, title: &str, detail: &str, theme: &Theme) -> El {
    message_layout(glyph, title, detail, theme, false)
}

/// A centred inline state inside a page's content column: empty, unavailable or unknown.
/// Append a button with `.child(..)` to offer a way forward.
pub(crate) fn list_message(
    glyph: &'static Icon,
    title: &str,
    detail: &str,
    cx: &PageContext,
) -> El {
    message_layout(glyph, title, detail, cx.theme, cx.narrow())
}

fn message_layout(
    glyph: &'static Icon,
    title: &str,
    detail: &str,
    theme: &Theme,
    narrow: bool,
) -> El {
    let (horizontal, vertical, font) = if narrow {
        (space::S1, space::S2, theme::PAGE_SECTION_TITLE)
    } else {
        (
            theme::PAGE_GROUP_PADDING,
            theme::PAGE_SECTION_GAP,
            theme::PAGE_CATEGORY_TITLE,
        )
    };
    col()
        .w_full()
        .items_center()
        .gap(space::S2)
        .px(horizontal)
        .py(vertical)
        .children((!narrow).then(|| {
            row()
                .size(theme::PAGE_HEADER_ICON, theme::PAGE_HEADER_ICON)
                .center()
                .child(
                    icon(glyph, theme::PAGE_HEADER_ICON - space::S2)
                        .color(theme.accent)
                        .a11y_hidden(),
                )
        }))
        .child(
            text(title)
                .font(font)
                .color(theme.text)
                .align(Align::Center)
                .w_full()
                .wrap()
                .role("heading"),
        )
        .child(
            text(detail)
                .max_w(theme::PAGE_DIALOG_WIDTH)
                .font(type_::BODY)
                .color(theme.text_muted)
                .align(Align::Center)
                .w_full()
                .wrap_anywhere(),
        )
}

#[test]
fn switches_ignore_page_transparency() {
    for dark in [false, true] {
        let colors = |glass| {
            let theme = theme::palette(dark, glass, 20);
            let c = theme.kit(theme.settings_surface).c;
            [c.knob, c.knob_on, c.bg_accent, c.layer_04]
        };
        let solid = colors(false);
        assert_eq!(solid, colors(true));
        assert!(solid.iter().all(|color| color.a == 1.0));
    }
}
