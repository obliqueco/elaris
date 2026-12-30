// SPDX-License-Identifier: GPL-3.0-only

//! How much wider the chosen interface font sets text than Inter, which fixed widths are drawn for.

use std::cell::RefCell;
use std::collections::BTreeMap;

use elaris_core::settings::DEFAULT_FONT;
use elaris_ui::text;
use elaris_ui::tok::type_;

use super::Theme;

/// Words like those the interface shows, in about the mix of letters they use.
const SAMPLE: &str = "Restore hidden elements and reset settings for this site";
/// An unusually wide face still leaves the page and the other controls their room.
const MAX_STRETCH: f32 = 1.5;

thread_local! {
    static KNOWN: RefCell<BTreeMap<String, f32>> = const { RefCell::new(BTreeMap::new()) };
}

/// 1 for Inter and narrower fonts. Measured once for each font chosen, not for each theme built.
pub(super) fn stretch(font: &str) -> f32 {
    if font == DEFAULT_FONT {
        return 1.0;
    }
    if let Some(known) = KNOWN.with_borrow(|known| known.get(font).copied()) {
        return known;
    }
    let width = |families: &str| {
        let _families = text::with_families(families, DEFAULT_FONT);
        text::advance(SAMPLE, type_::BODY)
    };
    let chosen = width(&format!("{font}, {DEFAULT_FONT}"));
    let value = (chosen / width(DEFAULT_FONT)).clamp(1.0, MAX_STRETCH);
    KNOWN.with_borrow_mut(|known| known.insert(font.to_owned(), value));
    value
}

impl Theme {
    /// A width that suits fixed labels in Inter, widened as much as the interface font needs.
    /// Exactly `width` in Inter.
    pub(crate) fn widen(&self, width: f32) -> f32 {
        if self.font_stretch > 1.0 {
            (width * self.font_stretch).round().max(width)
        } else {
            width
        }
    }
}
