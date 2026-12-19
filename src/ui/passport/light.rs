// SPDX-License-Identifier: GPL-3.0-only

//! The light on a hovered card: a foil sheen sliding against the pointer and a glint under it.
//! Live values drive it, so the pointer moving rebuilds nothing.

use std::f32::consts::PI;

use elaris_ui::{Color, El, Live, PointerEvent, el};

use super::{card, style};
use crate::app::AppState;

/// The sheen band's size, and how far it slides at the card's edge, as shares of its width.
const SHEEN_SIZE: f32 = 2.4;
const SHEEN_TRAVEL: f32 = 0.6;
/// The glint's diameter, as a share of the card's width.
const GLINT_SIZE: f32 = 1.2;

/// Where the pointer is over the card, shared with the view that draws its light.
#[derive(Clone)]
pub(crate) struct Light {
    sheen: Live<[f32; 2]>,
    glint: Live<[f32; 2]>,
    glow: Live<f32>,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            sheen: Live::new([0.0; 2]),
            glint: Live::new([0.0; 2]),
            glow: Live::new(0.0),
        }
    }
}

impl Light {
    fn follow(&self, pointer: PointerEvent) {
        let unit = |at: f32, size: f32| ((at / size.max(1.0)) * 2.0 - 1.0).clamp(-1.0, 1.0);
        let travel = pointer.w * SHEEN_TRAVEL;
        self.sheen.set([
            -unit(pointer.x, pointer.w) * travel,
            -unit(pointer.y, pointer.h) * travel,
        ]);
        self.glint.set([pointer.x, pointer.y]);
        self.glow.set(1.0);
    }

    /// Fades the light out, as when the pointer leaves or the card is swapped out.
    pub(crate) fn rest(&self) {
        self.sheen.set([0.0; 2]);
        self.glow.set(0.0);
    }
}

/// `card`, drawn at `width`, catching the light under the pointer.
pub(crate) fn lit(light: &Light, card: El, width: f32) -> El {
    let follow = light.clone();
    let rest = light.clone();
    card.child(foil(light, width))
        .cursor(elaris_ui::Cursor::Pointer)
        .on_pointer_move_local(move |_: &mut AppState, pointer, tx| {
            follow.follow(pointer);
            tx.live_only();
        })
        .on_hover_change(move |_: &mut AppState, inside, tx| {
            if !inside {
                rest.rest();
            }
            tx.live_only();
        })
}

/// A diagonal foil band and a glint, clipped to the card.
fn foil(light: &Light, width: f32) -> El {
    let motion = style::PASSPORT_LIGHT_MOTION;
    let height = width * card::ASPECT;
    let color = |hex: &str, alpha: f32| {
        elaris_ui::color::hex(hex)
            .expect("Passport sheen colours are valid hex")
            .alpha(alpha)
    };
    let band = width * SHEEN_SIZE;
    let sheen = el()
        .size(band, band)
        .linear_gradient(
            3.0 * PI / 4.0,
            style::PASSPORT_SHEEN.map(|(at, hex, alpha)| (at, color(hex, alpha))),
        )
        .offset((width - band) / 2.0, (height - band) / 2.0)
        .live_offset(light.sheen.smooth(motion));
    let glint_size = width * GLINT_SIZE;
    let glint = el()
        .size(glint_size, glint_size)
        .radius(glint_size / 2.0)
        .radial_gradient(
            [0.5, 0.5],
            [glint_size / 2.0, glint_size / 2.0],
            [
                (0.0, Color::WHITE.alpha(style::PASSPORT_GLINT_ALPHA)),
                (1.0, Color::WHITE.alpha(0.0)),
            ],
        )
        .offset(-glint_size / 2.0, -glint_size / 2.0)
        .live_offset(light.glint.smooth(motion));
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_rounded(card::corner(width))
        .live_opacity(light.glow.smooth(motion))
        .a11y_hidden()
        .child(sheen.absolute(0.0, 0.0))
        .child(glint.absolute(0.0, 0.0))
}
