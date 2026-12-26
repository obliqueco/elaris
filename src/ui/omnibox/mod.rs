// SPDX-License-Identifier: GPL-3.0-only

//! The shared omnibox: a centred panel for the sidebar layout and an in-place address bar for the
//! toolbar, both drawing the same editor and suggestions.

mod address_bar;
mod editor;
mod panel;
mod results;

pub(crate) use address_bar::editing;
pub(in crate::ui) use address_bar::{address_bar, container_chip};
pub(crate) use panel::view;
