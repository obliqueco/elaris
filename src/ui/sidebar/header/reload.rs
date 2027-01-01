// SPDX-License-Identifier: GPL-3.0-only

//! The reload control shows a static reload or stop glyph depending on the active tab's state.

use elaris_ui::{El, el, icon};

use crate::app::AppState;
use crate::browser::Browser;
use crate::ui::components::controls::{self, CommandHint};
use crate::ui::components::hover_highlight;
use crate::ui::components::menu::{MenuItem, context_menu};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

use super::Navigate;

pub(super) fn button(state: &AppState, theme: &Theme) -> El {
    let tab = state.browser.active_tab();
    let loading = tab.is_some_and(|tab| tab.loading);
    let enabled = tab.is_some_and(|tab| !tab.is_internal());
    let (label, navigate): (&str, Navigate) = if loading {
        ("Stop loading", Browser::stop_loading)
    } else {
        ("Reload", Browser::reload)
    };
    let frame = controls::icon_button_frame("reload", label, theme::ICON_BUTTON, theme);
    let frame = if enabled && !loading {
        frame.command_hint(crate::shortcuts::Shortcut::Reload)
    } else {
        frame
    };
    let button = if enabled {
        hover_highlight::attach(frame)
            .on_press(move |state: &mut AppState| state.with_active_tab(navigate))
    } else {
        frame.disabled(true).opacity(theme.disabled_opacity)
    };
    let button = if enabled {
        button.on_secondary_press(|state: &mut AppState, point, _| {
            let Some(id) = state.browser.active_tab().map(crate::tab::Tab::id) else {
                return;
            };
            state.dismiss_context_menu();
            state.dismiss_page_menu();
            state.dismiss_navigation_menu();
            state.zoom_menu = None;
            state.reload_menu = Some((id, point));
        })
    } else {
        button
    };
    let glyph = if loading {
        &icons::CLOSE
    } else {
        &icons::RELOAD
    };
    let inset = (theme::ICON_BUTTON - theme::ICON) / 2.0;
    button.child(
        icon(glyph, theme::ICON)
            .color(theme.icon)
            .absolute(inset, inset),
    )
}

pub(super) fn menu(state: &AppState, theme: &Theme, layer: &mut Vec<El>) {
    let Some((id, point)) = state.reload_menu else {
        return;
    };
    if !state
        .browser
        .active_tab()
        .is_some_and(|tab| tab.id() == id && !tab.is_internal())
    {
        return;
    }

    let window_height = crate::ui::window::size(state)[1];
    let menu = context_menu("reload-menu", el(), Some(point), window_height)
        .native(move |state| state.reload_menu == Some((id, point)))
        .on_close(|state: &mut AppState| state.reload_menu = None)
        .item(
            MenuItem::new("Normal Reload")
                .icon(&icons::RELOAD)
                .shortcut_of(crate::shortcuts::Shortcut::Reload)
                .on_select(move |state: &mut AppState| {
                    state.reload_menu = None;
                    if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
                        state.browser.reload(id);
                    }
                }),
        )
        .item(
            MenuItem::new("Hard Reload")
                .icon(&icons::RELOAD_FRESH)
                .shortcut_of(crate::shortcuts::Shortcut::ReloadBypassingCache)
                .on_select(move |state: &mut AppState| {
                    state.reload_menu = None;
                    if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
                        state.browser.reload_bypassing_cache(id);
                    }
                }),
        )
        .item(
            MenuItem::new("Empty Cache and Hard Reload")
                .icon(&icons::TRASH)
                .on_select(move |state: &mut AppState| {
                    state.reload_menu = None;
                    if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
                        state.browser.reload_clearing_cache(id);
                    }
                }),
        );
    menu.build(state, theme, layer);
}
