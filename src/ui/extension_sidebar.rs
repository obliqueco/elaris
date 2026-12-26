// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{space, type_};
use elaris_ui::{Cursor, El, Phase, col, el, row, text};

use crate::app::AppState;
use crate::ui::components::controls::floating_icon_button;
use crate::ui::components::rule::hairline;
use crate::ui::theme::{self, Theme};
use crate::ui::{icons, peek, viewport};

pub(super) const PAGE: &str = "extension-sidebar-page";

pub(super) fn view(state: &AppState, theme: &Theme) -> Option<El> {
    let panel = state.browser.shown_sidebar()?;
    let id = panel.page.id();
    let available = super::window::size(state)[0]
        - if state.horizontal_tabs() || state.sidebar.collapsed {
            0.0
        } else {
            state.sidebar.width
        };
    let limit = (available * 0.6).max(180.0);
    let width = panel.width.clamp(180.0, limit);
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
            viewport::page_surface(content, &panel.page.surface),
            &panel.page,
            theme,
        )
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
                    state
                        .browser
                        .resize_extension_sidebar(target.clamp(180.0, limit));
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
