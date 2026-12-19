// SPDX-License-Identifier: GPL-3.0-only

//! The Passport on the About page, its share dialog, and its editor.

pub(crate) mod card;
mod editor;
pub(crate) mod export;
mod light;
mod section;
mod share;
mod style;

pub(crate) use light::Light;

pub(crate) use card::impression_seconds;
pub(crate) use section::section;

/// The id the About page's card and the share dialog's card share, so opening the dialog flies
/// the card into it.
const MATCHED_CARD: &str = "passport-card";
