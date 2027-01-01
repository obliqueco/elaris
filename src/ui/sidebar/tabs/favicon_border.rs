// SPDX-License-Identifier: GPL-3.0-only

//! The border of the favourite on screen, in the colours of its favicon, as Zen draws round the
//! selected Essential.

use elaris_ui::{Color, El, el};

use crate::browser::tab::FaviconColors;
use crate::tab::Tab;
use crate::ui::theme::{self, Theme};

/// The lightest a border gets in a light theme and the darkest in a dark one, in Oklab, so that
/// a pale yellow or a navy favicon still shows against the tile.
const LIGHT_THEME_MAX: f32 = 0.68;
const DARK_THEME_MIN: f32 = 0.6;
/// Oklab chroma below which a corner is treated as monochrome and kept at its own tone rather than
/// pushed towards mid-grey.
const NEUTRAL_CHROMA: f32 = 0.03;

/// The border colours of `tab`, or none when its favicon is missing or transparent.
pub(super) fn colors(tab: &Tab, theme: &Theme) -> Option<FaviconColors> {
    tab.favicon_colors().map(|colors| on_tile(colors, theme))
}

/// A favicon's `colors` as they show against a tile in `theme`.
pub(super) fn on_tile(colors: FaviconColors, theme: &Theme) -> FaviconColors {
    colors.map(|color| legible(color, theme.dark))
}

fn legible(color: Color, dark: bool) -> Color {
    let [lightness, a, b, alpha] = color.to_oklab();
    if a.hypot(b) < NEUTRAL_CHROMA {
        return color;
    }
    let lightness = if dark {
        lightness.max(DARK_THEME_MIN)
    } else {
        lightness.min(LIGHT_THEME_MAX)
    };
    Color::from_oklab([lightness, a, b, alpha])
}

/// The border, laid over a tile `width` wide. It blends all four corners: one ring runs down the
/// right-hand colours, and one in the left-hand colours fades out across it.
pub(super) fn view(key: String, colors: FaviconColors, width: f32) -> El {
    let cover = |element: El| element.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let ring = |top, bottom| {
        cover(el())
            .radius(theme::FAVOURITE_TILE_RADIUS)
            .continuous_corners()
            .border_gradient(theme::FAVICON_BORDER, top, bottom)
    };
    cover(el())
        .key(key)
        .inert()
        .a11y_hidden()
        .child(ring(colors.top_right, colors.bottom_right))
        .child(
            cover(el())
                .clip_fade_linear(0.0, 0.0, width, 0.0)
                .child(ring(colors.top_left, colors.bottom_left)),
        )
}
