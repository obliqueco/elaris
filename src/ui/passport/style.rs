// SPDX-License-Identifier: GPL-3.0-only

//! The Passport card's colours and the motion of the light across it.

use elaris_ui::{Color, Spring};

use elaris_core::passport::Palette;

/// The light on a hovered Passport following the pointer.
pub(crate) const PASSPORT_LIGHT_MOTION: Spring = Spring::new(0.3, 0.0);
/// The reflective band across a hovered Passport: a faint iridescent edge either side of a white
/// highlight, as foil catches light. Hex colours with the alpha each stop draws at.
pub(crate) const PASSPORT_SHEEN: [(f32, &str, f32); 5] = [
    (0.0, "#ffffff", 0.0),
    (0.38, "#9fd8ff", 0.10),
    (0.5, "#ffffff", 0.38),
    (0.62, "#ffb8e6", 0.10),
    (1.0, "#ffffff", 0.0),
];
/// The spot of light under the pointer on a hovered Passport.
pub(crate) const PASSPORT_GLINT_ALPHA: f32 = 0.22;

/// The Passport card's paper, the same in light and dark so the card keeps its own look.
const PASSPORT_PAPER: &str = "#fbf7ec";
/// What an exported Passport image frames the card on.
const PASSPORT_BACKDROP: &str = "#17181d";

/// Each Passport palette: the artwork's gradient from its top-left corner and the card's lettering.
/// Stamps keep their own ink.
const PASSPORT_PALETTES: [(Palette, [&str; 3], &str); 6] = [
    (
        Palette::Lagoon,
        ["#45c9b8", "#86e1d1", "#bdf7cb"],
        "#0f7d66",
    ),
    (Palette::Dusk, ["#8a7cf0", "#c69be6", "#ffcdb0"], "#5a3fb2"),
    (Palette::Ember, ["#ff8a5c", "#ffb46e", "#ffe4a1"], "#b3441d"),
    (
        Palette::Glacier,
        ["#5f9ef8", "#94c6fc", "#d9eeff"],
        "#2a4fc4",
    ),
    (
        Palette::Meadow,
        ["#86c95a", "#c0e47c", "#f2f5b4"],
        "#3c7a22",
    ),
    (
        Palette::Nocturne,
        ["#28337a", "#4d4ac6", "#a194f2"],
        "#2b2e7a",
    ),
];

/// The colours a Passport card draws in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PassportStyle {
    pub(crate) paper: Color,
    pub(crate) backdrop: Color,
    pub(crate) art: [Color; 3],
    pub(crate) ink: Color,
}

pub(crate) fn passport_style(palette: Palette) -> PassportStyle {
    let color = |value: &str| elaris_ui::color::hex(value).expect("Passport colours are valid hex");
    let (_, art, ink) = PASSPORT_PALETTES
        .iter()
        .find(|(candidate, ..)| *candidate == palette)
        .expect("every palette has colours");
    PassportStyle {
        paper: color(PASSPORT_PAPER),
        backdrop: color(PASSPORT_BACKDROP),
        art: art.map(color),
        ink: color(ink),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_passport_palette_has_valid_colours() {
        for palette in Palette::ALL {
            let style = passport_style(palette);
            // The lettering must read on the paper.
            assert!(
                style.paper.luminance() - style.ink.luminance() > 0.5,
                "{palette:?}"
            );
        }
    }
}
