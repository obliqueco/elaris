// SPDX-License-Identifier: GPL-3.0-only

//! The shared omnibox: a centred panel for the sidebar layout and an in-place address bar for the
//! toolbar, both drawing the same editor and suggestions.

mod address_bar;
mod editor;
mod panel;
mod results;
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(crate) use address_bar::editing;
pub(in crate::ui) use address_bar::{address_bar, crowded_out};
pub(in crate::ui) use panel::compact_editor;
pub(crate) use panel::view;

fn compact_morph(surface: elaris_ui::El) -> elaris_ui::El {
    surface
        .matched("compact-omnibox")
        .matched_motion(super::theme::OMNIBOX_MOTION)
        .matched_crop_at(0.5, 0.0)
        .transition(elaris_ui::Transition::none())
}
