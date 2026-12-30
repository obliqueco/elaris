// SPDX-License-Identifier: GPL-3.0-only

//! The toolbar controls of the horizontal chrome: new tab and the navigation row.

use crate::app::{self, AppState};
use crate::ui::components::controls::{CommandHint, icon_button};
use crate::ui::theme::{self, Theme};
use crate::ui::toolbar::{self as areas, Bar};
use crate::ui::{icons, omnibox};
use elaris_core::settings::ToolbarArea;
use elaris_ui::{Cx, El, row};

pub(super) fn new_tab_button(theme: &Theme) -> El {
    icon_button(
        "new-tab",
        "New Tab",
        &icons::PLUS,
        theme::ICON_BUTTON,
        theme,
    )
    .command_hint(crate::shortcuts::Shortcut::NewTab)
    .on_press_tx(app::new_tab)
    .on_secondary_press(app::open_new_tab_menu)
}

/// The toolbar row below the tab strip: the toolbar's start area, the address bar, and its end
/// area.
pub(super) fn navigation(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced: bool,
) -> El {
    let bar = row()
        .key("horizontal-navigation")
        .w_full()
        .h(super::navigation_height(state))
        .px(theme::HORIZONTAL_VIEWPORT_INSET)
        .gap(theme::NAV_GAP)
        .center_y()
        .window_drag()
        .on_secondary_press(|state: &mut AppState, press, _| state.open_context_menu(None, press))
        .children(navigation_contents(state, cx, theme, overlays, reduced));
    if state.connected_tabs() {
        bar.fill(theme.opaque_tab())
    } else {
        bar
    }
}

pub(super) fn navigation_contents(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced: bool,
) -> Vec<El> {
    let mut contents: Vec<_> =
        areas::area(state, theme, ToolbarArea::Start, Bar::Horizontal, overlays)
            .into_iter()
            .collect();
    contents.push(omnibox::address_bar(
        state,
        cx,
        theme,
        reduced,
        f32::INFINITY,
        overlays,
    ));
    contents.extend(areas::area(
        state,
        theme,
        ToolbarArea::End,
        Bar::Horizontal,
        overlays,
    ));
    contents
}
