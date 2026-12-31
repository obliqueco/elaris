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
    let y = state.page_inset() + (theme::COMPACT_TOOLBAR_HEIGHT - theme::COMPACT_PILL_HEIGHT) / 2.0;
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

#[cfg(test)]
mod tests {
    use elaris_ui::{Env, Key, KeyEvent, Mods, Runtime};

    use super::ZoomAnchor;
    use crate::app::AppState;

    fn click(runtime: &mut Runtime<AppState>, key: &str) {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|el| !el.exiting && el.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
            .rect;
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        for _ in 0..20 {
            runtime.frame(1.0 / 60.0);
        }
    }

    fn flashing(state: AppState) -> Runtime<AppState> {
        flashing_by(state, 10)
    }

    fn flashing_by(mut state: AppState, delta: i16) -> Runtime<AppState> {
        #[cfg(elaris_ui = "linux")]
        {
            state.titlebar = crate::app::LinuxTitlebar::hover_for_tests();
        }
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, delta);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            crate::app::poll(state, 0.0, tx);
        });
        runtime.frame(1.0);
        runtime.frame(1.0);
        assert!(runtime.presented("zoom-hud").is_some());
        assert!(runtime.presented("zoom-indicator").is_none());
        runtime
    }

    fn expire(runtime: &mut Runtime<AppState>) {
        runtime.update(|state, _| {
            assert!(super::settle_zoom_chip(
                state,
                super::theme::ZOOM_CHIP_SECONDS
            ))
        });
        runtime.frame(1.0);
        runtime.frame(1.0);
    }

    /// Ctrl + wheel over the page is the site's page zoom, as Ctrl + is: it shows the zoom and
    /// is kept for the site, so a later navigation there keeps it instead of falling back to 100%.
    #[test]
    fn ctrl_wheel_over_the_page_zooms_the_site() {
        let mut state = AppState::new(Some("https://example.org"));
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().committed_url = "https://example.org/".into();
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let [x, y, w, h] = runtime.presented(crate::ui::VIEWPORT).unwrap().0;
        for _ in 0..2 {
            runtime.magnify_event(
                elaris_ui::MagnifyEvent::new(0.2)
                    .at(x + w / 2.0, y + h / 2.0)
                    .wheel(true),
            );
            runtime.frame(1.0 / 60.0);
        }
        let tab = runtime.state.browser.tab(id).unwrap();
        assert_eq!(runtime.state.browser.page_zoom(tab), 120);
        assert_eq!(
            runtime
                .state
                .settings
                .site_zoom
                .values()
                .copied()
                .collect::<Vec<_>>(),
            [120],
            "the zoom is saved for the site"
        );
        runtime.update(|state, tx| {
            crate::app::poll(state, 0.0, tx);
        });
        runtime.frame(1.0);
        assert!(runtime.presented("zoom-hud").is_some(), "the zoom shows");
    }

    /// Ctrl + wheel over the pane of a split that isn't focused zooms that pane alone, counts its
    /// notches from nothing and shows the zoom it changed.
    #[test]
    fn ctrl_wheel_over_an_unfocused_pane_zooms_and_focuses_it() {
        let mut state = AppState::new(Some("https://left.example"));
        let left = state.browser.active_tab().unwrap().id();
        let right = state.browser.open_tab("https://right.example").unwrap();
        for (id, url) in [
            (left, "https://left.example/"),
            (right, "https://right.example/"),
        ] {
            state.browser.tab_mut(id).unwrap().committed_url = url.into();
        }
        state.tab_selection = vec![left, right];
        state.split_selected_tabs();
        assert_eq!(state.browser.active_tab().map(|tab| tab.id()), Some(left));
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        // Half a notch of a precise scroll.
        let half_notch_over = |runtime: &mut Runtime<AppState>, key: &str| {
            let [x, y, w, h] = runtime.presented(key).unwrap().0;
            runtime.magnify_event(
                elaris_ui::MagnifyEvent::new(0.1)
                    .at(x + w / 2.0, y + h / 2.0)
                    .wheel(true),
            );
            runtime.frame(1.0 / 60.0);
        };
        let zoom = |runtime: &Runtime<AppState>, id| {
            let browser = &runtime.state.browser;
            browser.page_zoom(browser.tab(id).unwrap())
        };

        half_notch_over(&mut runtime, crate::ui::VIEWPORT);
        half_notch_over(&mut runtime, "right-page-viewport");
        assert_eq!(
            [zoom(&runtime, left), zoom(&runtime, right)],
            [100, 100],
            "half a notch over each pane zooms neither"
        );
        half_notch_over(&mut runtime, "right-page-viewport");
        assert_eq!([zoom(&runtime, left), zoom(&runtime, right)], [100, 110]);
        runtime.update(|state, tx| {
            crate::app::poll(state, 0.0, tx);
        });
        runtime.frame(1.0);
        assert!(runtime.presented("zoom-hud").is_some(), "the zoom shows");
    }

    #[test]
    fn zoom_hud_yields_to_the_address_bar_unless_its_stepper_is_open() {
        let mut runtime = flashing(AppState::new(Some("https://example.org")));
        expire(&mut runtime);
        assert!(runtime.presented("zoom-hud").is_none());
        assert!(runtime.presented("zoom-indicator").is_some());
        click(&mut runtime, "zoom-indicator");
        assert!(runtime.presented("page-zoom-in").is_some());

        let mut runtime = flashing(AppState::new(Some("https://example.org")));
        let hud = runtime.presented("zoom-hud").unwrap().0;
        click(&mut runtime, "zoom-hud");
        assert!(!crate::ui::sidebar::peek_held(&runtime.state));
        #[cfg(elaris_ui = "linux")]
        assert!(!super::super::header_revealed_with_decorations(
            &runtime.state,
            crate::app::LinuxDecorations::Elaris
        ));
        expire(&mut runtime);
        assert_eq!(runtime.presented("zoom-hud").unwrap().0, hud);
        assert!(runtime.presented("zoom-indicator").is_none());
        let [x, y, _, _] = runtime.presented("page-zoom-in").unwrap().0;
        assert!(x > 900.0 && y >= hud[1] + hud[3]);
        click(&mut runtime, "page-zoom-in");
        assert_eq!(
            runtime.state.browser.active_tab().unwrap().zoom_override,
            Some(120)
        );
        runtime.pointer_down(600.0, 400.0);
        runtime.pointer_up(600.0, 400.0);
        runtime.frame(1.0);
        assert!(runtime.state.zoom_menu.is_none());
        assert!(runtime.presented("zoom-indicator").is_some());
    }

    fn escape_expired_hud(mut runtime: Runtime<AppState>, reset: bool) -> Option<String> {
        runtime.set_full_keyboard_access(true);
        click(&mut runtime, "zoom-hud");
        runtime.update(|state, tx| {
            if reset {
                state.change_page_zoom(state.browser.active_tab().unwrap().id(), 0);
            }
            tx.focus("page-zoom-out", true);
        });
        runtime.frame(1.0);
        expire(&mut runtime);
        assert!(runtime.state.zoom_menu.is_some());
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        runtime.frame(1.0);
        runtime.frame(1.0);
        assert!(runtime.state.zoom_menu.is_none());
        runtime.elements().into_iter().find(|el| el.focused)?.key
    }

    #[test]
    fn escape_from_expired_zoom_hud_focuses_the_chip_or_page() {
        let normal = || flashing(AppState::new(Some("https://example.org")));
        assert_eq!(
            escape_expired_hud(normal(), false).as_deref(),
            Some("zoom-indicator")
        );
        assert_eq!(
            escape_expired_hud(normal(), true).as_deref(),
            Some(crate::ui::VIEWPORT)
        );

        let mut hidden = AppState::new(Some("https://example.org"));
        hidden.sidebar.collapsed = true;
        hidden.settings.collapsed_toolbar = false;
        let focus = escape_expired_hud(flashing(hidden), false);
        assert_eq!(focus.as_deref(), Some(crate::ui::VIEWPORT));

        let mut compact = AppState::new(Some("https://example.org"));
        compact.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
        compact.set_compact_toolbar_style(elaris_core::settings::CompactToolbarStyle::Floating);
        let mut runtime = flashing(compact);
        runtime.wheel_event(
            elaris_ui::WheelEvent::new(0.0, -super::theme::TOOLBAR_SCROLL.shrink_after * 2.0)
                .at(600.0, 400.0),
        );
        runtime.frame(2.0);
        runtime.frame(3.0);
        assert!(super::viewport::toolbar_shrunk(&runtime.state));
        assert_eq!(
            escape_expired_hud(runtime, false).as_deref(),
            Some(crate::ui::VIEWPORT)
        );
    }

    #[test]
    fn zoom_hud_tracks_the_focused_pane_below_find() {
        let mut state = AppState::new(Some("https://example.org"));
        state.settings.sidebar_side = elaris_core::settings::SidebarSide::Right;
        let first = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("https://example.net").unwrap();
        state.activate(first);
        state.place_split_tab(second, 1);
        state.activate(first);
        state.find_open = true;
        state.find_tab = Some(first);
        let runtime = flashing(state);
        let [x, y, w, _] = runtime.presented("zoom-hud").unwrap().0;
        let [fx, fy, fw, fh] = runtime.presented("find-bar").unwrap().0;
        let [left, _, width, _] = runtime.state.split_rect;
        assert!((x + w - fx - fw).abs() < 1.0);
        assert!(x > left && x + w <= left + width / 2.0);
        assert!(y >= fy + fh);
    }

    #[test]
    fn zoom_hud_appears_in_fullscreen() {
        let mut state = AppState::new(Some("https://example.org"));
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().web_fullscreen = true;
        let runtime = flashing(state);
        let [x, y, w, _] = runtime.presented("zoom-hud").unwrap().0;
        assert!(x + w > 1040.0 && y == super::theme::FIND_INSET);
        assert_eq!(
            escape_expired_hud(runtime, false).as_deref(),
            Some(crate::ui::VIEWPORT)
        );
    }

    #[test]
    fn zoom_hud_aligns_with_compact_toolbar_when_room_allows() {
        let mut state = AppState::new(Some("https://example.org"));
        state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
        let mut runtime = flashing(state);
        let bar = runtime.presented("toolbar-address-bar").unwrap().0;
        let hud = runtime.presented("zoom-hud").unwrap().0;
        assert!(((hud[1] + hud[3] / 2.0) - (bar[1] + bar[3] / 2.0)).abs() <= 0.5);
        assert!(hud[0] >= bar[0] + bar[2] + super::theme::ROW_PADDING);

        // When the window is too narrow, it falls back below the compact toolbar.
        runtime.set_viewport((780.0, 720.0), 1.0);
        runtime.frame(1.0);
        runtime.frame(1.0);
        let bar = runtime.presented("toolbar-address-bar").unwrap().0;
        let hud = runtime.presented("zoom-hud").unwrap().0;
        assert!(hud[1] >= bar[1] + bar[3]);

        runtime.update(|state, _| {
            state.settings.compact_toolbar_style =
                elaris_core::settings::CompactToolbarStyle::Floating;
        });
        runtime.frame(1.0);
        runtime.frame(1.0);
        let bar = runtime.presented("toolbar-address-bar").unwrap().0;
        let hud = runtime.presented("zoom-hud").unwrap().0;
        assert!(hud[1] >= bar[1] + bar[3]);
    }

    fn site(url: &str) -> (AppState, crate::tab::TabId) {
        let mut state = AppState::new(Some(url));
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().committed_url = url.into();
        (state, id)
    }

    #[test]
    fn stepping_back_to_the_default_saves_nothing_and_hides_the_chip() {
        let (mut state, id) = site("https://example.org/");
        state.change_page_zoom(id, 10);
        assert_eq!(state.settings.site_zoom.len(), 1);
        let mut runtime = flashing_by(state, -10);
        assert!(runtime.state.settings.site_zoom.is_empty());
        expire(&mut runtime);
        assert!(runtime.presented("zoom-hud").is_none());
        assert!(runtime.presented("zoom-indicator").is_none());
    }

    #[test]
    fn the_chip_shows_only_while_a_saved_zoom_differs_from_the_default() {
        let (mut state, id) = site("https://example.org/");
        state.settings.site_zoom = [("https://example.org".to_owned(), 100)].into();
        state.browser.set_zoom_preferences(
            elaris_core::context::ProfileId::DEFAULT,
            100,
            &state.settings.site_zoom,
        );
        assert_eq!(state.browser.tab(id).unwrap().zoom_override, Some(100));
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        for (default, shown) in [(100, false), (120, true), (100, false)] {
            runtime.update(|state, _| state.set_page_zoom(default));
            runtime.frame(1.0);
            runtime.frame(1.0);
            assert_eq!(
                runtime.presented("zoom-indicator").is_some(),
                shown,
                "default {default}"
            );
            assert_eq!(
                super::zoom_indicator_width(&runtime.state).is_some(),
                shown,
                "default {default}"
            );
            assert_eq!(runtime.state.settings.site_zoom.len(), 1);
        }
    }

    #[test]
    fn an_open_stepper_stays_put_while_passing_the_default() {
        let (mut state, id) = site("https://example.org/");
        state.change_page_zoom(id, 10);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);
        click(&mut runtime, "zoom-indicator");
        runtime.frame(1.0);
        let [x, top, w, _] = runtime.presented("zoom-indicator").unwrap().0;
        let right = x + w;
        for (step, zoom) in [
            ("page-zoom-out", 100),
            ("page-zoom-out", 90),
            ("page-zoom-in", 100),
        ] {
            click(&mut runtime, step);
            runtime.frame(1.0);
            let tab = runtime.state.browser.tab(id).unwrap();
            assert_eq!(runtime.state.browser.page_zoom(tab), zoom);
            assert_eq!(runtime.state.zoom_menu, Some((id, ZoomAnchor::AddressBar)));
            assert!(super::zoom_indicator_width(&runtime.state).is_some());
            // The stepper hangs from the chip's right edge.
            let [x, y, w, _] = runtime.presented("zoom-indicator").unwrap().0;
            assert!((x + w - right).abs() < 0.5 && y == top, "{zoom}%");
            assert!(runtime.presented("page-zoom-out").is_some());
        }
        runtime.update(|state, _| state.zoom_menu = None);
        runtime.frame(1.0);
        runtime.frame(1.0);
        assert!(runtime.presented("zoom-indicator").is_none());
        assert!(super::zoom_indicator_width(&runtime.state).is_none());
    }

    #[test]
    fn zoom_popover_steps_repeatedly_and_resets() {
        let mut state = AppState::new(Some("https://example.com"));
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, 10);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);

        click(&mut runtime, "zoom-indicator");
        assert_eq!(runtime.state.zoom_menu, Some((id, ZoomAnchor::AddressBar)));
        assert!(
            !runtime.state.omnibox.open,
            "clicking the zoom chip should not open the omnibox"
        );

        click(&mut runtime, "page-zoom-in");
        assert_eq!(runtime.state.zoom_menu, Some((id, ZoomAnchor::AddressBar)));
        assert_eq!(
            runtime
                .state
                .browser
                .page_zoom(runtime.state.browser.tab(id).unwrap()),
            120
        );

        click(&mut runtime, "page-zoom-out");
        assert_eq!(runtime.state.zoom_menu, Some((id, ZoomAnchor::AddressBar)));
        assert_eq!(
            runtime
                .state
                .browser
                .page_zoom(runtime.state.browser.tab(id).unwrap()),
            110
        );

        click(&mut runtime, "page-zoom-reset");
        assert_eq!(runtime.state.zoom_menu, None);
        assert_eq!(
            runtime
                .state
                .browser
                .page_zoom(runtime.state.browser.tab(id).unwrap()),
            100
        );
    }

    #[test]
    fn keyboard_zoom_returns_focus_to_chip_on_escape_and_page_on_reset() {
        let mut state = AppState::new(Some("https://example.com"));
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, 10);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.set_full_keyboard_access(true);
        runtime.frame(0.0);
        runtime.frame(1.0);

        let focused = |rt: &Runtime<AppState>| {
            rt.elements()
                .into_iter()
                .find(|el| el.focused)
                .and_then(|el| el.key)
        };
        let mut reached = false;
        for _ in 0..30 {
            runtime.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            runtime.frame(1.0 / 60.0);
            if focused(&runtime).as_deref() == Some("zoom-indicator") {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab should reach zoom-indicator");

        runtime.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.zoom_menu, Some((id, ZoomAnchor::AddressBar)));
        assert_eq!(focused(&runtime).as_deref(), Some("page-zoom-out"));

        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(runtime.state.zoom_menu, None);
        assert_eq!(focused(&runtime).as_deref(), Some("zoom-indicator"));

        runtime.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(focused(&runtime).as_deref(), Some("page-zoom-out"));
        runtime.key(KeyEvent {
            key: Key::End,
            mods: Mods::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert_eq!(focused(&runtime).as_deref(), Some("page-zoom-reset"));
        runtime.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.zoom_menu, None);
        assert_eq!(
            focused(&runtime).as_deref(),
            Some(crate::ui::viewport::page_focus_key(&runtime.state.browser))
        );
    }

    #[test]
    fn stepping_to_zoom_limit_keeps_focus_on_step_button() {
        let mut state = AppState::new(Some("https://example.com"));
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, -60); // 40%
        state.zoom_menu = Some((id, ZoomAnchor::AddressBar));
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.set_full_keyboard_access(true);
        runtime.frame(0.0);
        runtime.update(|_, tx| tx.focus("page-zoom-out", true));
        runtime.frame(1.0 / 60.0);

        // One more step reaches MIN_ZOOM (30%); button becomes aria-disabled without dropping focus.
        runtime.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        for _ in 0..10 {
            runtime.frame(1.0 / 60.0);
        }
        assert_eq!(
            runtime
                .state
                .browser
                .page_zoom(runtime.state.browser.tab(id).unwrap()),
            super::MIN_ZOOM
        );
        let focused = runtime
            .elements()
            .into_iter()
            .find(|el| el.focused)
            .and_then(|el| el.key);
        assert_eq!(focused.as_deref(), Some("page-zoom-out"));
    }

    #[test]
    fn reset_respects_custom_default_zoom_and_explicit_override() {
        let mut state = AppState::new(Some("https://example.com"));
        state.set_page_zoom(125);
        let id = state.browser.active_tab().unwrap().id();
        // Open popover at default zoom (125%) with no override: Reset is disabled.
        state.zoom_menu = Some((id, ZoomAnchor::AddressBar));
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);
        let reset = runtime
            .elements()
            .into_iter()
            .find(|el| !el.exiting && el.key.as_deref() == Some("page-zoom-reset"))
            .expect("reset button rendered");
        assert_eq!(reset.label.as_deref(), Some("Reset to 125%"));
        click(&mut runtime, "page-zoom-reset");
        assert_eq!(
            runtime.state.zoom_menu,
            Some((id, ZoomAnchor::AddressBar)),
            "disabled reset should not close popover"
        );

        // Give the tab an explicit override equal to default (Some(125)): Reset is enabled and clears it.
        runtime.update(|state, _| {
            state.browser.tab_mut(id).unwrap().zoom_override = Some(125);
        });
        runtime.frame(1.0 / 60.0);
        click(&mut runtime, "page-zoom-reset");
        assert_eq!(runtime.state.zoom_menu, None);
        assert_eq!(runtime.state.browser.tab(id).unwrap().zoom_override, None);
    }

    #[test]
    fn zoom_chip_keeps_its_width_beside_a_long_url_and_hovered_actions() {
        let mut state = AppState::new(Some(
            "https://very-long-subdomain-for-testing-truncation.example.com/some/deep/path",
        ));
        state.settings.sidebar_width = Some(crate::ui::theme::SIDEBAR_MIN_WIDTH as u16);
        state.sidebar = crate::ui::SidebarState::remembered(&state.settings);
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, 400);
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        runtime.frame(1.0);

        let [x, y, w, h] = runtime.presented("omnibox-launcher").unwrap().0;
        let idle = runtime.presented("zoom-indicator").unwrap().0;
        runtime.pointer_move(x + 12.0, y + h / 2.0);
        for _ in 0..20 {
            runtime.frame(1.0 / 60.0);
        }

        let buttons = runtime.presented("omnibox-buttons").unwrap().0;
        let [cx, cy, cw, ch] = runtime.presented("zoom-indicator").unwrap().0;
        assert_eq!(cw, idle[2]);
        assert_eq!(ch, 22.0);
        assert!(cx > x && cx + cw < x + w && cy > y && cy + ch < y + h);
        assert!(cx + cw < buttons[0]);
    }

    #[test]
    fn zoom_chip_fits_the_toolbar_and_keeps_the_compact_address_centered() {
        use elaris_core::settings::AddressBarPosition::{CompactToolbar, Toolbar};

        for position in [CompactToolbar, Toolbar] {
            let mut state = AppState::new(Some("https://example.org"));
            state.set_address_bar(position);
            let id = state.browser.active_tab().unwrap().id();
            state.change_page_zoom(id, 10);
            let mut runtime =
                Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
            runtime.frame(0.0);
            runtime.frame(1.0);

            let [x, y, w, h] = runtime.presented("toolbar-address-bar").unwrap().0;
            let [cx, cy, cw, ch] = runtime.presented("zoom-indicator").unwrap().0;
            if position == CompactToolbar {
                assert!(cx + cw < runtime.presented("reload").unwrap().0[0]);
                let centered = |runtime: &Runtime<AppState>| {
                    let [ax, _, aw, _] = runtime.presented("compact-address").unwrap().0;
                    assert!((ax + aw / 2.0 - (x + w / 2.0)).abs() <= 0.5);
                };
                centered(&runtime);
                runtime.pointer_move(x + w / 2.0, y + h / 2.0);
                runtime.frame(1.0);
                assert!(runtime.presented("omnibox-buttons").is_some());
                centered(&runtime);
            }
            assert_eq!(ch, 22.0);
            assert_eq!(cy - y, (h - ch) / 2.0);
            assert!(cy > y && cy + ch < y + h);
        }
    }
}
