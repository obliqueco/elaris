// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::type_;
use elaris_ui::{El, row, text};

use crate::ui::theme::{self, Theme};

pub(in crate::ui) fn monogram(name: &str, size: f32, theme: &Theme) -> El {
    let initial = name
        .trim()
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let font = if size >= theme::ICON_TILE {
        theme::PAGE_CATEGORY_TITLE
    } else {
        type_::TITLE
    };
    row()
        .size(size, size)
        .center()
        .radius(size / 4.0)
        .continuous_corners()
        .fill(theme.accent.alpha(theme::PAGE_HIGHLIGHT_ALPHA))
        .child(
            text(initial)
                .font(font)
                .color(theme.window_accent_ink())
                .single_line()
                .truncate(),
        )
        .a11y_hidden()
}
