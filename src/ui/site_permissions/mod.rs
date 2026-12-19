// SPDX-License-Identifier: GPL-3.0-only

//! The Site Control Centre: [`content`] is the panel. Linux hosts it as a Rune popover below the
//! URL bar ([`view`]); macOS hosts it in a native popover (`platform::macos::site_controls`).

mod content;
#[cfg(not(elaris_ui = "macos"))]
mod view;

#[cfg(any(elaris_ui = "macos", test))]
use crate::site_controls::SiteControlPresentation;
#[cfg(any(elaris_ui = "macos", test))]
use crate::ui::site_control_style as design;
pub(crate) use content::{Panel, content, settle_site_action};
#[cfg(not(elaris_ui = "macos"))]
pub(crate) use view::view;

use elaris_ui::{Key, KeyEvent};

use crate::app::AppState;
use crate::site_controls::SiteControlsPage;

/// The popover's size on `page`, for a native popover that is given it.
#[cfg(any(elaris_ui = "macos", test))]
pub(crate) fn size(site: &SiteControlPresentation, page: SiteControlsPage) -> (f32, f32) {
    (
        design::WIDTH,
        content::height(site, page) + design::PADDING * 2.0,
    )
}

/// Escape steps back to the main page, then closes the controls.
pub(crate) fn escape(state: &mut AppState, event: &KeyEvent) -> bool {
    if event.key != Key::Escape || !state.site_permissions_open {
        return false;
    }
    if state.site_controls_page == SiteControlsPage::Main {
        state.site_permissions_open = false;
    } else {
        state.site_controls_page = SiteControlsPage::Main;
    }
    true
}
