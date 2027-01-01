// SPDX-License-Identifier: GPL-3.0-only

//! The Site Control Centre as a Rune popover below the URL bar.

use elaris_ui::{Align, El, Side, el, icon};

use super::content::shell;
use super::{Panel, content};
use crate::app::AppState;
use crate::site_controls::SiteControlPresentation;
use crate::ui::components::frosted::Frosted;
use crate::ui::icons;
use crate::ui::site_control_style as design;
use crate::ui::theme::{self, Theme};

pub(crate) fn view(
    cx: &mut elaris_ui::Cx<AppState>,
    state: &AppState,
    theme: &Theme,
    layer: &mut Vec<El>,
    reduced_motion: bool,
) {
    if !state.site_permissions_open {
        return;
    }
    let presentation = SiteControlPresentation::from_state(state);

    layer.push(
        el().key("site-controls-dismiss-area")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .on_press(|state: &mut AppState| state.site_permissions_open = false),
    );
    layer.push(
        icon(&icons::SITE_POPOVER_ARROW, design::WIDTH)
            .key("site-controls-arrow")
            .size(20.0, 10.0)
            .anchored("site-controls", Side::Bottom, Align::Center, -1.0)
            .color(theme.panel_fill(state)),
    );
    let panel = Panel {
        switch_drag: &state.switch_drag,
        site: &presentation,
        page: state.site_controls_page.clone(),
        done: state.site_action_done.map(|(action, _)| action),
        theme,
        reduced: reduced_motion,
    };
    let content = content(cx, &panel, |state: &mut AppState, event, site, tx| {
        state.apply_site_control(event, site, tx);
    });
    let scroll = elaris_ui_kit::popover::fit_scroll(content);
    layer.push(
        shell(theme, reduced_motion, scroll)
            .glass_surface(
                theme::menu_panel_glass(state),
                theme.menu_glass(theme.overlay_panel),
                theme::MENU_BACKDROP_BLUR,
                design::OUTER_RADIUS,
            )
            .anchored_fit("site-controls", Side::Bottom, Align::Center, 7.0)
            .popup_window(),
    );
}
