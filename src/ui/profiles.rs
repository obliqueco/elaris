// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::appearance::AccentColor;
use elaris_ui::{El, icon};

mod editor;
pub(super) use editor::view as editor;

use super::theme::{self, Theme};

use super::components::menu::{Menu, MenuItem, Submenu};
use crate::app::{AppState, CopySource};
use elaris_ui::tok::type_;

pub(super) fn container_glyph(token: Option<&str>) -> &'static elaris_ui::Icon {
    super::spaces::symbol(token).unwrap_or_else(|| super::spaces::symbol(Some("person")).unwrap())
}

pub(super) fn container_icon(info: crate::app::Container, theme: &Theme) -> El {
    icon(container_glyph(info.icon), 14.0)
        .color(theme.text_muted.mix(theme::accent_color(info.color), 0.45))
        .inert()
        .a11y_hidden()
}

/// Painted over the normal fill so grain, selection and hover remain visible.
pub(super) fn container_fade(
    surface: El,
    color: Option<AccentColor>,
    tile: bool,
    theme: &Theme,
) -> El {
    let Some(color) = color else { return surface };
    let color = theme::accent_color(color);
    let peak = if !theme.dark {
        0.24
    } else if theme.wash.is_some() {
        0.28
    } else {
        0.20
    };
    let (angle, start, middle) = if tile {
        (std::f32::consts::PI, 0.25, 0.65)
    } else {
        (std::f32::consts::FRAC_PI_2, 0.32, 0.72)
    };
    surface.linear_gradient(
        angle,
        [
            (start, color.alpha(0.0)),
            (middle, color.alpha(peak * 0.42)),
            (1.0, color.alpha(peak)),
        ],
    )
}

pub(super) fn container_menu(state: &AppState, menu: Menu, source: CopySource, url: &str) -> Menu {
    if !state.settings.containers_enabled
        || !state.has_spaces()
        || !crate::app::opens_in_containers(url)
    {
        return menu;
    }
    let active = state.browser.active_space();
    let current = source
        .tab()
        .and_then(|tab| state.browser.tab(tab))
        .map(|tab| (tab.profile(), tab.container_id()))
        .or_else(|| state.browser.space_container_key(active));
    let profile = current.map_or(state.browser.active_profile(), |key| key.0);
    let can_create = state
        .browser
        .profile_lease(state.browser.active_profile())
        .is_some();
    let containers = state.containers();
    let has_containers = can_create || containers.iter().any(|s| Some(s.key()) != current);
    if !has_containers {
        return menu;
    }

    // Measure before filtering. The tab and the Space can have different current containers.
    const NEW: &str = "New Container…";
    let width = containers
        .iter()
        .map(|s| s.menu_label(profile))
        .chain(can_create.then_some(NEW))
        .map(|label| elaris_ui::text::advance(label, type_::BODY))
        .fold(0.0, f32::max)
        .ceil()
        .min(theme::HORIZONTAL_TAB_MAX);
    let item = |name: &str| MenuItem::new(name).label_width(width);
    let new_tab = matches!(source, CopySource::NewTab);
    let mut choices = Submenu::new(if new_tab { "New Tab in" } else { "Open in" });
    let mut listed = false;
    for info in containers.into_iter().filter(|s| Some(s.key()) != current) {
        let label = info.menu_label(profile);
        let (profile, container) = info.key();
        let url = url.to_owned();
        let symbol = container_glyph(info.icon);
        let glyph = icon(symbol, 14.0)
            .color(theme::accent_color(info.color))
            .a11y_hidden();
        choices = choices.item(
            item(label)
                .description(if container == elaris_core::context::ContainerId::DEFAULT {
                    "Use this profile in the current Space"
                } else {
                    "Use this container in the current Space"
                })
                .icon(symbol)
                .lead(glyph)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.copy_address(source, &url, tx, |state, tx| {
                        state.open_in_container(profile, container, &url, tx);
                    })
                }),
        );
        listed = true;
    }
    if can_create {
        if listed {
            choices = choices.separator();
        }
        let url = url.to_owned();
        choices = choices.item(item(NEW).on_select_tx(move |state: &mut AppState, tx| {
            state.copy_address(source, &url, tx, |state, _| state.new_container(&url));
        }));
    }
    if new_tab && state.new_tab_menu_open() {
        menu.inline(choices)
    } else {
        menu.nested(choices)
    }
}
