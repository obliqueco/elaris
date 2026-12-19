// SPDX-License-Identifier: GPL-3.0-only

//! The one-pixel rule that separates groups of rows.

use elaris_ui::{Color, El, el};

/// The hairline's thickness.
pub(crate) const HAIRLINE: f32 = 1.0;

/// A full-width hairline filled with `color`. Callers set its padding or key as needed.
pub(crate) fn hairline(color: Color) -> El {
    el().w_full().h(HAIRLINE).fill(color)
}
