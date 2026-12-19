// SPDX-License-Identifier: GPL-3.0-only

//! The mini window: one page under a slim header with navigation, the site, and a way to move
//! the page into a full window.

use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, row, text};

use super::components::controls;
use super::sidebar::header;
use super::theme::{self, Theme};
use super::{icons, page_dialog, peek, permission_prompt, viewport};
use crate::app::{AppState, open_in_browser};
use elaris_core::address::compact_address;

pub(super) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let mut overlays = Vec::new();

    let fullscreen = state.browser.fullscreen_tab().is_some();
    let page = viewport::view(state, theme, &mut overlays, reduced_motion);
    let window_size = cx
        .layout_size("window")
        .unwrap_or([theme::MINI_WINDOW_MIN_SIZE.0, theme::MINI_WINDOW_MIN_SIZE.1]);
    // The viewport reserves the header band on both platforms.
    let mut window =
        super::window::surface(state, theme, cx.env().scale, cx.system_dark()).child(page);
    if !fullscreen {
        window = window.child(toolbar(state, theme, cx));
    }
    window = peek::with_layer(window, state, theme, reduced_motion);
    if state.browser.peek.is_none() {
        overlays.extend(super::find::view(
            state,
            theme,
            reduced_motion,
            viewport::page_origin(state),
        ));
    }
    viewport::menu::view(state, theme, &mut overlays, window_size[1]);
    header::history_menu(state, theme, &mut overlays, window_size[1]);
    header::reload_menu(state, theme, &mut overlays, window_size[1]);
    overlays.extend(super::toast::view(
        state,
        theme,
        window_size[0],
        reduced_motion,
    ));
    overlays.extend(permission_prompt::view(
        state,
        theme,
        viewport::page_origin(state),
    ));
    super::form_picker::view(state, theme, &mut overlays, reduced_motion, window_size[1]);
    page_dialog::view(state, theme, &mut overlays);
    super::window::root(window, overlays, reduced_motion)
}

/// Window controls, navigation, the page's site and the button that opens it in a full window.
fn toolbar(state: &AppState, theme: &Theme, _cx: &mut Cx<AppState>) -> El {
    let site = state
        .browser
        .active_tab()
        .map_or("", |tab| compact_address(&tab.url));
    let mut bar = row()
        .key("mini-header")
        .absolute(0.0, 0.0)
        .h(theme::HEADER_HEIGHT)
        .pr(theme::SIDEBAR_PADDING)
        .gap(theme::NAV_GAP)
        .center_y()
        .w_full()
        .window_drag();
    #[cfg(elaris_ui = "linux")]
    {
        bar = bar.raise().pl(theme::SIDEBAR_PADDING);
    }
    #[cfg(not(elaris_ui = "linux"))]
    {
        bar = bar.child(header::window_controls(_cx.titlebar_inset(), theme));
    }
    bar = bar
        .children(
            state
                .settings
                .toolbar
                .start
                .iter()
                .chain(&state.settings.toolbar.end)
                .filter(|item| item.navigates())
                .map(|&item| header::navigation_button(state, theme, item)),
        )
        .children(header::private_label(state, theme))
        .child(
            text(site)
                .key("mini-site")
                .min_w(0.0)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .single_line()
                .truncate()
                .grow(1.0)
                .label("Site"),
        );
    let open = controls::icon_button(
        "mini-open-in-elaris",
        if state.browser.private {
            "Open in private Elaris window"
        } else {
            "Open in Elaris"
        },
        &icons::OPEN_TAB,
        theme::ICON_BUTTON,
        theme,
    )
    .on_press_tx(open_in_browser);
    bar = bar.child(open);
    #[cfg(elaris_ui = "linux")]
    {
        bar = bar.children(header::linux_window_controls(state, theme));
    }
    bar
}
