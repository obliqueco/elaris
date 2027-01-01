// SPDX-License-Identifier: GPL-3.0-only

//! The page-zoom chip and the compact stepper popover that changes it.

use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{
    Align, Color, El, Icon, LiveRegion, Side, Transition, Tx, col, el, icon, row, text,
};

use crate::app::AppState;
use crate::tab::TabId;
use crate::ui::components::controls::{icon_button, keyboard_reachable};
use crate::ui::components::menu::Popover;
use crate::ui::components::widgets::block_pointer;
use crate::ui::theme::{self, Theme};
use crate::ui::{find, icons, viewport};

pub(in crate::ui) const MIN_ZOOM: u16 = 30;
pub(in crate::ui) const MAX_ZOOM: u16 = 500;

const INDICATOR_PADDING: f32 = space::S1 + 2.0;

/// The width the address bar keeps for the chip, also while the page shows the zoom instead.
pub(in crate::ui) fn zoom_indicator_width(state: &AppState) -> Option<f32> {
    let tab = state.browser.page_zoom_target()?;
    let zoom = if state.zoom_menu == Some((tab.id(), ZoomAnchor::AddressBar)) {
        state.browser.page_zoom(tab)
    } else {
        state.browser.custom_zoom(tab)?
    };
    let label = elaris_ui::text::advance(&format!("{zoom}%"), type_::LABEL.features("'tnum' 1"));
    Some(label.ceil() + 2.0 * INDICATOR_PADDING)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomAnchor {
    AddressBar,
    Hud,
}

/// Ends the transient feedback without moving an open stepper.
pub(crate) fn settle_zoom_chip(state: &mut AppState, clock: f64) -> bool {
    match state.zoom_chip {
        Some((_, until)) if clock >= until => {
            state.zoom_chip = None;
            true
        }
        _ => false,
    }
}

pub(in crate::ui) fn zoom_hud(
    state: &AppState,
    theme: &Theme,
    [left, top]: [f32; 2],
    overlays: &mut Vec<El>,
) {
    let index = overlays.len();
    let Some(hud) = zoom_control(state, theme, overlays, ZoomAnchor::Hud) else {
        return;
    };
    let inset = theme::FIND_INSET;
    let right_gap = viewport::pane_right_gap(state);
    let inline = inline_compact_position(state, left, right_gap);
    let (hud_left, hud_top, hud_right) = if let Some((y, right)) = inline {
        (left + inset, y, right)
    } else {
        let offset = if state.find_open {
            theme::FIND_HEIGHT + inset
        } else {
            0.0
        };
        let window = crate::ui::window::size(state)[0];
        let (left, mut right) = find::horizontal_insets(window, left, right_gap);
        if viewport::floating_toolbar(state) && super::shown(state) {
            let controls = viewport::header_right_gap(state) + super::compact_controls_width(state);
            right = right.max(controls + inset);
        }
        (left, top + inset + offset, right)
    };
    // Keep the trigger below the popover's dismissal layer.
    overlays.insert(
        index,
        row()
            .key("zoom-position")
            .pin(Some(hud_left), Some(hud_top), Some(hud_right), None)
            .h(theme::COMPACT_PILL_HEIGHT)
            .justify_end()
            .center_y()
            .child(hud),
    );
}

fn inline_compact_position(state: &AppState, left: f32, right_gap: f32) -> Option<(f32, f32)> {
    if !state.compact_toolbar()
        || state.is_mini()
        || !super::shown(state)
        || state.find_open
        || state.browser.fullscreen_tab().is_some()
        || state.browser.displayed_split().is_some()
        || right_gap > viewport::header_right_gap(state)
    {
        return None;
    }
    let controls = super::compact_controls_width(state);
    let lead = elaris_ui::memo::layout_size("header-lead")
        .map_or(left, |size| size[0])
        .max(left);
    let bar_width = crate::ui::window::size(state)[0] - lead - right_gap - controls;
    let side_gap = (bar_width - viewport::field_width(state)) / 2.0;
    let pill_width = elaris_ui::memo::layout_size("zoom-hud")
        .map_or(theme::ZOOM_VALUE_MIN_WIDTH + 2.0 * space::S2, |size| {
            size[0]
        });
    if side_gap < pill_width + theme::FIND_INSET + theme::ROW_PADDING {
        return None;
    }
    let y = viewport::top_inset(state)
        + (theme::COMPACT_TOOLBAR_HEIGHT - theme::COMPACT_PILL_HEIGHT) / 2.0;
    Some((y, theme::FIND_INSET + right_gap + controls))
}

pub(in crate::ui) fn zoom_indicator(
    state: &AppState,
    theme: &Theme,
    overlays: &mut Vec<El>,
) -> Option<El> {
    zoom_control(state, theme, overlays, ZoomAnchor::AddressBar)
}

fn zoom_control(
    state: &AppState,
    theme: &Theme,
    overlays: &mut Vec<El>,
    anchor: ZoomAnchor,
) -> Option<El> {
    let tab = state.browser.page_zoom_target()?;
    let id = tab.id();
    let flashing = state.zoom_chip.is_some_and(|(shown, _)| shown == id);
    let menu = state.zoom_menu.filter(|(tab, _)| *tab == id);
    let after_close = if flashing {
        Some(ZoomAnchor::Hud)
    } else {
        state
            .browser
            .custom_zoom(tab)
            .map(|_| ZoomAnchor::AddressBar)
    };
    let visible = menu.map(|(_, pinned)| pinned).or(after_close)?;
    if visible != anchor {
        return None;
    }
    let open = menu.is_some();
    let hud = anchor == ZoomAnchor::Hud;
    let zoom = state.browser.page_zoom(tab);
    let default = state.browser.default_zoom(tab);
    let caption = format!("{zoom}%");
    let reduced = state.reduced_motion();
    let key = if hud { "zoom-hud" } else { "zoom-indicator" };
    let pill = if hud {
        block_pointer(el())
            .fill(theme.overlay_panel)
            .shadow(
                theme::FIND_SHADOW_Y,
                theme::FIND_SHADOW_BLUR,
                theme.overlay_shadow,
            )
            .radius(theme::COMPACT_PILL_HEIGHT / 2.0)
            .px(space::S2)
    } else {
        el().fill(if open { theme.press } else { theme.hover })
            .radius(radius::SM)
            .px(INDICATOR_PADDING)
    };
    let muted = if hud || state.connected_tabs() {
        theme.text_muted
    } else {
        theme.control_muted()
    };
    let pill = if muted == theme.text_muted {
        pill.hover(theme.press).press(theme.press)
    } else {
        // On glass the pill already has a tint, and the sidebar launcher can highlight too.
        pill.hover_fill(theme.press)
            .press(elaris_ui_kit::press_over(theme.hover, theme.press))
    };
    let trigger = keyboard_reachable(pill)
        .key(key)
        .h(theme::COMPACT_PILL_HEIGHT)
        .transition(if reduced {
            Transition::opacity()
        } else {
            Transition::scale(0.96).combined(Transition::opacity())
        })
        .center()
        .continuous_corners()
        .border(1.0, theme.overlay_border)
        .press_scale(if reduced { 1.0 } else { theme::PRESS_SCALE })
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .live_region(if hud && !open {
            LiveRegion::Polite
        } else {
            LiveRegion::Off
        })
        .label(format!("Page zoom {caption}"))
        .help("Page zoom")
        .child(
            text(caption.clone())
                .font(type_::LABEL.features("'tnum' 1"))
                .color(if open || hud { theme.text } else { muted })
                .single_line(),
        )
        .on_press_tx(move |state: &mut AppState, tx: &mut Tx| {
            state.dismiss_context_menu();
            state.dismiss_navigation_menu();
            state.dismiss_page_menu();
            let opening = state.zoom_menu != Some((id, anchor));
            state.zoom_menu = opening.then_some((id, anchor));
            if opening && tx.focused() == Some(key) {
                tx.focus("page-zoom-out", true);
            }
        });

    let popover = Popover::new(if hud {
        "page-zoom"
    } else {
        "address-page-zoom"
    })
    .trigger(trigger)
    .label("Page zoom")
    .placement(Side::Bottom, Align::End)
    .open(open);
    if !open {
        return Some(popover.build(state, theme, overlays));
    }
    let return_to = match after_close {
        Some(ZoomAnchor::Hud) => "zoom-hud",
        Some(ZoomAnchor::AddressBar)
            if !state.is_mini()
                && state.browser.fullscreen_tab().is_none()
                && !viewport::toolbar_shrunk(state)
                && !crate::ui::omnibox::crowded_out(state)
                && (!state.toolbar_hidden() || state.sidebar.peeking) =>
        {
            "zoom-indicator"
        }
        _ => viewport::page_focus_key(&state.browser),
    };
    let can_reset = zoom != default || tab.zoom_override.is_some();
    let reset_label = format!("Reset to {default}%");
    let stepper = row()
        .w_full()
        .center_y()
        .gap(space::S1)
        .child(step_button(
            "page-zoom-out",
            "Zoom Out",
            &icons::MINIMIZE,
            zoom <= MIN_ZOOM,
            id,
            -10,
            theme,
        ))
        .child(
            el().key("page-zoom-value")
                .grow(1.0)
                .min_w(theme::ZOOM_VALUE_MIN_WIDTH)
                .h(theme::ICON_BUTTON)
                .center()
                .child(
                    text(caption)
                        .font(type_::TITLE)
                        .color(theme.text)
                        .single_line()
                        .live_region(LiveRegion::Polite),
                ),
        )
        .child(step_button(
            "page-zoom-in",
            "Zoom In",
            &icons::PLUS,
            zoom >= MAX_ZOOM,
            id,
            10,
            theme,
        ));

    let reset = el()
        .key("page-zoom-reset")
        .w_full()
        .h(theme::MENU_ROW_HEIGHT)
        .px(theme::MENU_ROW_PADDING)
        .center()
        .radius(theme::MENU_ITEM_RADIUS)
        .continuous_corners()
        .role("button")
        .label(reset_label.clone())
        .focusable(can_reset)
        .disabled(!can_reset)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .hover(if can_reset {
            theme.hover
        } else {
            Color::TRANSPARENT
        })
        .press(if can_reset {
            theme.press
        } else {
            Color::TRANSPARENT
        })
        .opacity(if can_reset {
            1.0
        } else {
            theme.disabled_opacity
        })
        .child(
            text(reset_label)
                .font(type_::LABEL)
                .color(theme.text)
                .single_line(),
        );
    let reset = if can_reset {
        reset.on_press_tx(move |state: &mut AppState, tx: &mut Tx| {
            state.zoom_menu = None;
            if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
                state.change_page_zoom(id, 0);
                tx.focus(viewport::page_focus_key(&state.browser), false);
            }
        })
    } else {
        reset
    };

    let body = col()
        .w_full()
        .py(space::S1)
        .gap(space::S1)
        .child(stepper)
        .child(reset);

    let popover = popover
        .focus_return(return_to)
        .on_close_anywhere(|state: &mut AppState| state.zoom_menu = None)
        .child(body);
    Some(popover.build(state, theme, overlays))
}

fn step_button(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    disabled: bool,
    id: TabId,
    delta: i16,
    theme: &Theme,
) -> El {
    if disabled {
        // Keep the button in the Tab order via `aria_disabled` so reaching 30% or 500% from the
        // keyboard never drops focus out of the popover, while suppressing pointer feedback.
        return el()
            .key(key)
            .size(theme::ICON_BUTTON, theme::ICON_BUTTON)
            .center()
            .radius(theme::ICON_BUTTON_RADIUS)
            .continuous_corners()
            .role("button")
            .label(label)
            .help(label)
            .focusable(true)
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .aria_disabled(true)
            .opacity(theme.disabled_opacity)
            .child(icon(glyph, theme::ICON).color(theme.icon));
    }
    icon_button(key, label, glyph, theme::ICON_BUTTON, theme)
        .focusable(true)
        .preserve_focus_on_press(true)
        .on_press(move |state: &mut AppState| {
            if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
                state.change_page_zoom(id, delta);
            }
        })
}
