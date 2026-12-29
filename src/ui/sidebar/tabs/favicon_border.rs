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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borders_keep_their_hue_and_stay_clear_of_the_tile() {
        let color = |r, g, b| Color { r, g, b, a: 1.0 };
        let navy = color(0.003, 0.007, 0.045);
        let yellow = color(1.0, 0.8, 0.02);
        for (from, dark) in [(navy, true), (yellow, false)] {
            let to = legible(from, dark);
            let (l, a, b) = (to.to_oklab()[0], to.to_oklab()[1], to.to_oklab()[2]);
            let edge = if dark {
                DARK_THEME_MIN
            } else {
                LIGHT_THEME_MAX
            };
            assert!((l - edge).abs() < 0.06, "{l}");
            let from = from.to_oklab();
            assert!(from[1] * a + from[2] * b > 0.0, "the hue stays");
        }
        for (kept, dark) in [(navy, false), (yellow, true)] {
            let to = legible(kept, dark);
            assert!((to.r - kept.r).abs() + (to.g - kept.g).abs() + (to.b - kept.b).abs() < 0.01);
        }
    }

    #[test]
    fn monochrome_borders_keep_their_own_tone() {
        let color = |r, g, b| Color { r, g, b, a: 1.0 };
        let black = color(0.0, 0.0, 0.0);
        let white = color(1.0, 1.0, 1.0);
        let charcoal = color(0.018, 0.022, 0.028);
        for neutral in [black, white, charcoal] {
            for dark in [true, false] {
                assert_eq!(legible(neutral, dark), neutral);
            }
        }
    }
}
