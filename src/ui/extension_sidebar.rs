// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{space, type_};
use elaris_ui::{Cursor, El, Phase, col, el, row, text};

use crate::app::AppState;
use crate::ui::components::controls::floating_icon_button;
use crate::ui::components::rule::hairline;
use crate::ui::theme::{self, Theme};
use crate::ui::{icons, peek, viewport};

pub(super) const PAGE: &str = "extension-sidebar-page";

const MIN_WIDTH: f32 = 180.0;

fn width(state: &AppState, preferred: f32) -> (f32, f32) {
    let (available, budget) = super::devtools::panel_space(state);
    let mut limit = (available * 0.6).max(MIN_WIDTH);
    if state
        .browser
        .active_tab()
        .is_some_and(|tab| tab.devtools.is_some())
    {
        // When both minima won't fit, keep the sidebar's close button reachable.
        let header =
            theme::PAGE_GROUP_PADDING + 2.0 * space::S2 + theme::ICON_BUTTON + state.page_inset();
        let remaining = (budget - super::devtools::MIN_WIDTH).max(header);
        limit = limit.min(remaining).min(budget);
    }
    (preferred.max(MIN_WIDTH).min(limit), limit)
}

pub(in crate::ui) fn panel_width(state: &AppState) -> f32 {
    state
        .browser
        .shown_sidebar()
        .map_or(0.0, |panel| width(state, panel.width).0)
}

pub(super) fn view(state: &AppState, theme: &Theme) -> Option<El> {
    let panel = state.browser.shown_sidebar()?;
    let id = panel.page.id();
    let (width, limit) = width(state, panel.width);
    let content = peek::page_input(id, PAGE)
        .label(panel.name.clone())
        .on_screen_layout_tx(move |state: &mut AppState, rect, tx| {
            state.browser.layout_extension_sidebar(id, rect);
            // An open form picker is placed over the page that asked for it.
            if state.form_picker.is_none() {
                tx.live_only();
            }
        });
    let content = if panel.page.page_covered {
        content.inert().a11y_hidden()
    } else {
        viewport::page_hover(
            viewport::page_surface(content, &panel.page.surface, theme),
            &panel.page,
            theme,
        )
        .children(viewport::ime_cursor(
            state,
            &panel.page,
            "sidebar-ime-caret",
        ))
    };
    let close = floating_icon_button(
        "extension-sidebar-close",
        "Close extension sidebar",
        &icons::CLOSE,
        theme::ICON_BUTTON,
        theme,
    )
    .on_press_tx(|state: &mut AppState, tx| {
        if state.browser.close_extension_sidebar() {
            tx.focus(viewport::page_focus_key(&state.browser), false);
        }
    });
    let header = row()
        .w_full()
        .py(space::S2)
        .pl(theme::PAGE_GROUP_PADDING)
        .pr(space::S2)
        .gap(space::S2)
        .center_y()
        .child(
            text(&panel.name)
                .font(type_::TITLE)
                .color(theme.text)
                .min_w(0.0)
                .grow(1.0)
                .truncate(),
        )
        .child(close);
    let handle = el()
        .key("extension-sidebar-resize")
        .absolute(-4.0, 0.0)
        .w(8.0)
        .h_full()
        .cursor(Cursor::ResizeColumn)
        .label("Resize extension sidebar")
        .on_drag(move |state: &mut AppState, drag, tx| {
            tx.instant();
            match drag.phase {
                Phase::Down => drag.data = width,
                Phase::Move | Phase::Up => {
                    let target = if drag.cancelled() {
                        drag.data
                    } else {
                        drag.data - drag.dx
                    };
                    if limit > MIN_WIDTH {
                        state
                            .browser
                            .resize_extension_sidebar(target.clamp(MIN_WIDTH, limit));
                    }
                }
            }
        });
    let inset = state.page_inset();
    let right = state.sidebar_on_right() && !state.sidebar.collapsed;
    let panel = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(theme.overlay_panel)
        .border(1.0, theme.overlay_border)
        .radius(state.page_radius())
        .continuous_corners()
        .clip_rounded(state.page_radius())
        .child(header)
        .child(hairline(theme.separator))
        .child(content.h(0.0).grow(1.0).min_h(0.0));
    Some(
        col()
            .key("extension-sidebar")
            .w(width)
            .h_full()
            .pt(viewport::top_inset(state))
            .pb(inset)
            .pl(if right { inset } else { 0.0 })
            .pr(if right { 0.0 } else { inset })
            .child(panel)
            .child(handle),
    )
}
