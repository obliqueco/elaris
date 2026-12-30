// SPDX-License-Identifier: GPL-3.0-only

use elaris_session::spaces::{SpaceTheme, ThemePoint};
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, LiveRegion, TextEdit, Tx, el, icon, row, text, text_input};

use super::{Change, Mixer};
use crate::ui::components::{controls::icon_button_frame, widgets::field_frame};
use crate::ui::theme::{self, Theme};

const FORMAT: &str = "Enter six hex digits or three RGB values from 0 to 255, separated by commas.";

#[derive(Default)]
pub(crate) struct ColorInput {
    pub(crate) draft: TextEdit,
    original: Option<SpaceTheme>,
}

pub(super) fn code(point: ThemePoint) -> String {
    theme::mix_color(point).hex()[..7].to_ascii_uppercase()
}

fn parse(input: &str) -> Option<[u8; 3]> {
    let input = input.trim();
    let hex = input.strip_prefix('#').unwrap_or(input);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        return Some([r, g, b]);
    }
    let channels = match input.split_once('(') {
        Some((name, rest)) if name.eq_ignore_ascii_case("rgb") => rest.strip_suffix(')')?,
        Some(_) => return None,
        None => input,
    };
    let mut channels = channels.split(',');
    let mut rgb = [0; 3];
    for value in &mut rgb {
        let channel = channels.next()?.trim();
        if channel.len() > 3 || !channel.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *value = channel.parse().ok()?;
    }
    channels.next().is_none().then_some(rgb)
}

fn swatches<S: 'static>(mixer: Mixer, theme: &Theme, apply: fn(&mut S, Change, &mut Tx)) -> El {
    let mix = mixer.theme.unwrap_or_default();
    let count = usize::from(mix.count);
    let mut choices = row()
        .role("radiogroup")
        .label("Colour to edit")
        .focus_group()
        .gap(space::S1);
    for (i, &point) in mix.colors[..count].iter().enumerate() {
        let selected = i == mixer.selected;
        let button = icon_button_frame(
            &format!("customize-select-{i}"),
            &format!("Edit colour {}: {}", i + 1, code(point)),
            28.0,
            theme,
        )
        .radius(14.0)
        .role("radio")
        .checked(selected)
        .focus_selected(selected)
        .position_in_set(i + 1, count)
        .on_press_tx(move |s, tx| apply(s, Change::Select(i), tx))
        .child(
            el().size(20.0, 20.0)
                .radius(10.0)
                .fill(theme::mix_color(point))
                .border(0.75, theme.control_border)
                .a11y_hidden(),
        );
        choices = choices.child(if selected {
            button.border(1.5, theme.text)
        } else {
            button
        });
    }
    choices
}

pub(super) fn view<S: 'static>(
    mixer: Mixer,
    input: &ColorInput,
    edit: fn(&mut S) -> &mut ColorInput,
    theme: &Theme,
    apply: fn(&mut S, Change, &mut Tx),
) -> El {
    let theme = &theme.for_panel();
    let index = mixer.selected;
    let current = code(mixer.theme.unwrap_or_default().colors[index]);
    let draft = &input.draft;
    let focused = draft.focused;
    let shown = if focused {
        draft
    } else {
        &TextEdit::new(current.clone())
    };
    let invalid = focused && parse(&draft.text).is_none();
    let editor = text_input(shown, type_::BODY)
        .key("customize-color-input")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .reveal_caret_on_focus(true)
        .placeholder("#FF8000 or 255,128,0", theme.text_muted)
        .label(format!("Colour {}, hex or RGB", index + 1))
        .description(FORMAT)
        .invalid(invalid)
        .on_edit(move |s: &mut S| &mut edit(s).draft)
        .on_focus_change(move |s, active, _| {
            let input = edit(s);
            let draft = &mut input.draft;
            if active {
                input.original = mixer.theme;
                draft.replace_text(current.clone());
                draft.set_selection(0, draft.text.len());
            } else {
                draft.clear();
            }
        })
        .on_input_selection(move |s, _| {
            let draft = &mut edit(s).draft;
            if !focused && draft.is_pristine() {
                draft.set_selection(0, draft.text.len());
            }
        })
        .on_input_change(move |s, tx| {
            let input = edit(s);
            let draft = &input.draft;
            if matches!(draft.history_len(), (0, 1..))
                && draft.text == code(input.original.unwrap_or_default().colors[index])
            {
                let original = input.original;
                apply(s, Change::RestoreEntry(original), tx);
            } else if let Some(rgb) = parse(&draft.text) {
                apply(s, Change::Exact(rgb), tx);
            }
        })
        .on_submit(move |s, tx| {
            let draft = &mut edit(s).draft;
            if parse(&draft.text).is_some() {
                tx.blur();
            } else {
                draft.set_selection(0, draft.text.len());
                tx.announce(FORMAT, LiveRegion::Polite);
            }
        });
    let mut field = field_frame(theme, editor)
        .h(theme::ACTION_HEIGHT)
        .fill(theme.overlay_control)
        .focus_group()
        .shrink()
        .on_background_press_tx(|_: &mut S, tx| tx.focus("customize-color-input", false));
    if invalid {
        field = field.border(1.0, theme.danger).child(
            icon(&crate::ui::icons::INFO, theme::ICON)
                .color(theme.danger)
                .help(FORMAT)
                .help_above()
                .a11y_hidden(),
        );
    } else if !focused {
        field = field.child(
            text("Hex / RGB")
                .font(type_::LABEL)
                .color(theme.text_muted)
                .a11y_hidden(),
        );
    }
    row()
        .absolute(12.0, 282.0)
        .w(theme::CUSTOMIZE_WIDTH - 24.0)
        .center_y()
        .gap(space::S3)
        .child(swatches(mixer, theme, apply))
        .child(field)
}
