// SPDX-License-Identifier: GPL-3.0-only

//! The mini window: one page under a compact navigation header.

use elaris_core::settings::ToolbarItem;
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, icon, row, text};

use super::sidebar::header;
use super::theme::{self, Theme};
use super::{page_dialog, peek, permission_prompt, viewport};
use crate::app::AppState;
use crate::omnibox::compact_address;

pub(super) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    reduced_motion: bool,
) -> El {
    let mut overlays = Vec::new();

    let fullscreen = state.browser.fullscreen_tab().is_some();
    let page = viewport::view(state, cx, theme, &mut overlays, reduced_motion);
    // The viewport reserves the header band on both platforms.
    let mut window = super::window::surface(state, theme, cx.env().scale).child(page);
    if !fullscreen {
        window = window.child(toolbar(state, theme, cx));
    }
    window = peek::with_layer(window, state, theme, reduced_motion);
    if state.browser.peek.is_none() {
        super::window::page_overlays(state, theme, reduced_motion, &mut overlays);
    }
    viewport::menu::view(state, theme, &mut overlays);
    header::history_menu(state, theme, &mut overlays);
    header::reload_menu(state, theme, &mut overlays);
    super::window::toasts(state, theme, reduced_motion, &mut overlays);
    overlays.extend(permission_prompt::view(
        state,
        theme,
        viewport::page_origin(state),
    ));
    super::form_picker::view(state, theme, &mut overlays, reduced_motion);
    page_dialog::view(state, theme, &mut overlays);
    super::window::root(window, overlays, reduced_motion)
}

fn toolbar(state: &AppState, theme: &Theme, cx: &mut Cx<AppState>) -> El {
    let width = cx.window_size().0;
    let compact = width < 460.0;
    let labeled = width
        >= if cfg!(elaris_ui = "linux") {
            620.0
        } else {
            460.0
        };
    let site = state
        .browser
        .active_tab()
        .map(|tab| compact_address(&tab.url))
        .unwrap_or_default();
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
        bar = bar.child(header::window_controls(cx.titlebar_inset(), theme));
    }
    if !compact {
        bar = bar.child(header::navigation_button(state, theme, ToolbarItem::Back));
    }
    bar = bar.child(header::navigation_button(state, theme, ToolbarItem::Reload));
    let mut address = row()
        .h(theme::ICON_BUTTON)
        .min_w(0.0)
        .px(theme::ROW_PADDING)
        .gap(theme::NAV_GAP)
        .center()
        .radius(theme::FIELD_RADIUS)
        .fill(theme.address_field);
    if let Some(tab) = state.browser.active_tab() {
        address = address.child(super::sidebar::tabs::tab_icon(
            state,
            tab,
            true,
            theme::ICON,
            theme,
        ));
    }
    address = address.child(
        text(site)
            .key("mini-site")
            .min_w(0.0)
            .font(type_::LABEL)
            .color(theme.text)
            .single_line()
            .truncate()
            .label("Site"),
    );
    let mut open = super::components::controls::icon_button_frame(
        "mini-open-in-elaris",
        "Open in Elaris",
        theme::ICON_BUTTON,
        theme,
    )
    .fill(theme.hover)
    .child(
        row()
            .center()
            .gap(theme::NAV_GAP)
            .child(icon(&super::icons::OPEN, theme::ICON).color(theme.icon))
            .children(labeled.then(|| text("Open in Elaris").font(type_::LABEL).color(theme.text))),
    )
    .on_press_tx(crate::app::open_in_browser);
    if labeled {
        open = open.w(124.0);
    }
    if compact {
        bar = bar.child(address.grow(1.0));
    } else {
        let side = if cfg!(elaris_ui = "linux") && labeled {
            240.0
        } else {
            152.0
        };
        let field = (width - 2.0 * side).min(304.0);
        bar = bar
            .child(elaris_ui::el().grow(1.0))
            .child(address.w(field).absolute(
                (width - field) / 2.0,
                (theme::HEADER_HEIGHT - theme::ICON_BUTTON) / 2.0,
            ));
    }
    if !compact {
        bar = bar.child(open);
    }
    #[cfg(elaris_ui = "linux")]
    {
        bar = bar.children(header::linux_window_controls(state, theme, cx));
    }
    bar
}
