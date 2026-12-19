// SPDX-License-Identifier: GPL-3.0-only

//! Shared hover tracking for tabs and sidebar items.

use elaris_ui::{El, MotionSource, Tx};

use crate::app::AppState;

pub(crate) struct Target {
    key: String,
}

/// Marks a control's built-in hover and press feedback for motion diagnostics.
pub(crate) fn attach(element: El) -> El {
    element.diagnostic_animation_source(MotionSource::Hover)
}

/// Whether the pointer is over the element keyed `key`.
pub(crate) fn hovered(state: &AppState, key: &str) -> bool {
    state
        .hover_highlight
        .as_ref()
        .is_some_and(|target| target.key == key)
}

pub(crate) fn update(state: &mut AppState, key: &str, inside: bool, tx: &mut Tx) -> bool {
    if inside {
        state.hover_highlight = Some(Target {
            key: key.to_owned(),
        });
    } else if state
        .hover_highlight
        .as_ref()
        .is_some_and(|target| target.key == key)
    {
        state.hover_highlight = None;
    } else {
        return false;
    }
    tx.animated();
    true
}
