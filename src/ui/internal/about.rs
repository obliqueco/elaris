// SPDX-License-Identifier: GPL-3.0-only

//! The About page: the same version, updates, Passport and acknowledgements Settings shows under
//! About, so the two cannot drift apart.

use elaris_ui::col;

use crate::ui::{icons, theme};

use super::PageContext;
use super::layout::PageLayout;

pub(super) fn view(cx: &mut PageContext) -> PageLayout {
    PageLayout::new(
        "about-scroll",
        &icons::INFO,
        col()
            .w_full()
            .gap(theme::PAGE_SECTION_GAP)
            .children(super::settings::about_sections(cx)),
    )
    .description("Version, updates and acknowledgements.")
}
