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
pub(in crate::ui) use address_bar::{address_bar, container_chip, crowded_out};
pub(crate) use panel::view;
