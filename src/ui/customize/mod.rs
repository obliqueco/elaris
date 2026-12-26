// SPDX-License-Identifier: GPL-3.0-only

//! The Customize popover: what fills the window behind the interface. On macOS it is a native
//! popover beside the sidebar (`platform::macos::customize`); elsewhere a Rune panel in the same
//! place. Both draw [`panel`].

mod controls;

use std::f32::consts::FRAC_PI_2;

use crate::app::AppState;
use crate::ui::theme::{self, Theme};
use controls::{labelled, slider};
use elaris_core::settings::Settings;
use elaris_ui::{Cx, El, Side, Tx, col, el};

/// The open popover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Customize {
    /// The anchor in global screen points, once laid out, for the native popover.
    pub(crate) screen_anchor: Option<[f32; 4]>,
}

/// One edit from the popover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    #[cfg(target_os = "linux")]
    Glass(bool),
    /// Glass tint, 0 through 100. On macOS this also blends in the frosted material.
    Blur(u8),
}

#[cfg(elaris_ui = "macos")]
impl Change {
    pub(crate) fn apply(self, settings: &mut Settings) {
        let Self::Blur(value) = self;
        settings.set_tint_opacity(value);
    }
}
#[cfg(elaris_ui = "macos")]
pub(crate) fn size() -> (f32, f32) {
    (
        theme::CUSTOMIZE_WIDTH,
        theme::CUSTOMIZE_PADDING * 2.0
            + theme::CUSTOMIZE_THUMB
            + theme::CUSTOMIZE_LABEL_GAP
            + theme::CUSTOMIZE_LABEL_HEIGHT,
    )
}
/// The rect the popover points at in window points, and the side it opens on.
pub(crate) fn anchor(state: &AppState, window: [f32; 2]) -> ([f32; 4], Side) {
    if state.horizontal_tabs() {
        let height = crate::ui::horizontal_tabs::chrome_height(state);
        return ([0.0, 0.0, window[0], height], Side::Bottom);
    }
    let rect = if crate::ui::sidebar::floating(state) {
        let [x, y, width, height] = state.sidebar.peek_rect;
        let edge = if state.sidebar_on_right() {
            x - 1.0
        } else {
            x + width
        };
        [edge, y, 1.0, height]
    } else if state.sidebar_on_right() {
        [window[0] - state.sidebar.width - 1.0, 0.0, 1.0, window[1]]
    } else {
        [state.sidebar.width, 0.0, 1.0, window[1]]
    };
    (rect, side(state))
}

/// The side of its anchor the popover opens on: over the page, away from the sidebar.
pub(crate) fn side(state: &AppState) -> Side {
    if state.sidebar_on_right() {
        Side::Left
    } else {
        Side::Right
    }
}

/// Lays out an empty element over the anchor, so the native popover learns where it is on screen.
#[cfg(elaris_ui = "macos")]
pub(crate) fn screen_anchor(state: &AppState, layer: &mut Vec<El>) {
    if state.customize.is_none() {
        return;
    }
    let ([x, y, w, h], _) = anchor(state, crate::ui::window::size(state));
    layer.push(
        el().key("customize-anchor")
            .absolute(x, y)
            .size(w, h)
            .a11y_hidden()
            .on_screen_layout(|state: &mut AppState, rect| {
                if let Some(open) = &mut state.customize
                    && open.screen_anchor != Some(rect)
                {
                    open.screen_anchor = Some(rect);
                    crate::engine::wake_all_windows();
                }
            }),
    );
}

/// The popover as a Rune panel beside its anchor, for platforms without a native one.
#[cfg(not(elaris_ui = "macos"))]
pub(crate) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    layer: &mut Vec<El>,
    reduced: bool,
) {
    use crate::ui::components::menu::{dismissal, origin, reveal, surface};
    if state.customize.is_none() {
        return;
    }
    let ([ax, ay, aw, ah], side) = anchor(state, crate::ui::window::size(state));
    let gap = theme::CUSTOMIZE_ANCHOR_GAP;
    // The popover changes height as glass is enabled or becomes unavailable.
    layer.push(
        el().key("customize-point")
            .absolute(ax, ay)
            .size(aw, ah)
            .instant_changes(),
    );
    let close = |state: &mut AppState| state.customize = None;
    let (scrim, escape) = dismissal("customize", close);
    let content = panel(
        cx,
        &state.settings,
        theme,
        theme::CUSTOMIZE_PADDING - theme::MENU_INSET,
        |state: &mut AppState, change, _| state.apply_customize(change),
    );
    let panel = surface(
        "customize",
        "dialog",
        theme::CUSTOMIZE_WIDTH,
        reveal(reduced, origin(side, elaris_ui::Align::Center)),
        theme.overlay_panel,
        theme,
        content,
    )
    .label("Customize");
    layer.push(scrim);
    layer.push(escape(panel).anchored_fit("customize-point", side, elaris_ui::Align::Center, gap));
}

pub(crate) fn panel<S: 'static>(
    cx: &mut Cx<S>,
    settings: &Settings,
    theme: &Theme,
    padding: f32,
    apply: fn(&mut S, Change, &mut Tx),
) -> El {
    let panel = col()
        .key("customize")
        .w(theme::CUSTOMIZE_WIDTH - (theme::CUSTOMIZE_PADDING - padding) * 2.0)
        .padding(padding)
        .items_start();
    if !theme::glass_supported() {
        return panel.child(elaris_ui::text("Glass unavailable").color(theme.text_muted));
    }
    #[cfg(target_os = "linux")]
    let panel = {
        let material = elaris_ui_kit::SegmentedControl::new(
            &["Solid", "Frosted"],
            Some(usize::from(settings.glass_enabled)),
        )
        .width(None)
        .label("Window background")
        .on_pick(move |state: &mut S, index, tx| apply(state, Change::Glass(index == 1), tx))
        .build(&theme.kit(theme.overlay_panel));
        let panel = panel.gap(theme::CUSTOMIZE_PADDING).child(material);
        if !settings.glass_enabled {
            return panel;
        }
        panel
    };
    panel.child(glass(cx, settings, theme, apply))
}
fn glass<S: 'static>(
    cx: &mut Cx<S>,
    settings: &Settings,
    theme: &Theme,
    apply: fn(&mut S, Change, &mut Tx),
) -> El {
    let linux = cfg!(elaris_ui = "linux");
    let label = if linux { "Transparency" } else { "Blur" };
    let convert = move |value| {
        if linux {
            100u8.saturating_sub(value)
        } else {
            value
        }
    };
    let value = convert(settings.tint_opacity);
    let track = el().fill(theme.overlay_control).linear_gradient(
        FRAC_PI_2,
        [(0.0, theme.overlay_control), (1.0, theme.text_muted)],
    );
    let slider = slider(
        cx,
        theme,
        "customize-blur",
        label,
        value,
        track,
        move |state, next, tx| apply(state, Change::Blur(convert(next)), tx),
    );
    labelled("customize-glass", slider, label, value, theme)
}

#[cfg(all(test, not(elaris_ui = "macos")))]
mod tests {
    use super::*;
    use elaris_ui::{Env, Runtime};
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_customize_follows_blur_support_and_displays_transparency_not_tint() {
        let mut state = AppState::new(None);
        state.open_customize();
        let mut ui = Runtime::new(state, crate::ui::view, (1000.0, 720.0), Env::default());
        ui.set_system_reduced_motion(true);
        ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
        ui.frame(0.016);
        ui.frame(0.016);
        let option = |ui: &Runtime<AppState>, label: &str| {
            ui.elements()
                .into_iter()
                .find(|e| !e.exiting && e.role == "radio" && e.label.as_deref() == Some(label))
        };
        let pick = |ui: &mut Runtime<AppState>, label: &str| {
            let [x, y, w, h] = option(ui, label).unwrap().rect;
            let (x, y) = (x + w / 2., y + h / 2.);
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.016);
            ui.frame(0.016);
        };
        assert!(ui.find("customize-blur").is_none());
        pick(&mut ui, "Frosted");
        assert!(ui.state.settings.glass_enabled);
        let (x, y) = ui.find("customize-blur").unwrap();
        let (thumb, _) = ui.find("customize-blur-thumb").unwrap();
        assert!(thumb > x);
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.016);
        assert_eq!(ui.state.settings.tint_opacity, 50);
        pick(&mut ui, "Solid");
        assert!(!ui.state.settings.glass_enabled);
        assert!(ui.find("customize-blur").is_none());
        pick(&mut ui, "Frosted");
        assert_eq!(ui.state.settings.tint_opacity, 50);
        assert!(ui.find("customize-blur").is_some());
        ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, false);
        ui.frame(0.016);
        assert!(ui.state.settings.glass_enabled);
        assert!(option(&ui, "Frosted").is_none());
        assert!(ui.find("customize-blur").is_none());
        ui.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
        ui.frame(0.016);
        assert!(ui.find("customize-blur").is_some());
    }

    #[cfg(not(elaris_ui = "macos"))]
    #[test]
    fn customize_opens_beside_the_floating_sidebar_and_keeps_it_up() {
        use elaris_core::settings::SidebarSide;
        for side in [SidebarSide::Left, SidebarSide::Right] {
            let mut runtime = Runtime::new(
                AppState::new(Some("https://one.example/")),
                crate::ui::view,
                (1280.0, 800.0),
                Env::new(false, 1.0),
            );
            runtime.update(|state, _| {
                state.set_sidebar_side(side);
                state.sidebar.collapsed = true;
            });
            runtime.frame(0.0);
            let edge = if side == SidebarSide::Left {
                2.0
            } else {
                1278.0
            };
            runtime.pointer_move(edge, 320.0);
            runtime.frame(1.0);
            runtime.frame(1.0);
            let tab = runtime.state.browser.active_tab().unwrap().id();
            let [tx, ty, tw, th] = runtime.presented(&format!("tab-{}", tab.raw())).unwrap().0;
            let [_, py, _, ph] = runtime.presented("sidebar-peek").unwrap().0;
            // Right-click empty sidebar space below the tab to open the sidebar menu.
            let (x, y) = (tx + tw / 2.0, ((ty + th) + (py + ph)) / 2.0);
            runtime.secondary_down(x, y);
            runtime.secondary_up(x, y);
            runtime.frame(0.016);
            runtime.frame(0.3);
            let [x, y, w, h] = runtime
                .elements()
                .into_iter()
                .find(|element| {
                    element.role == "menuitem" && element.label.as_deref() == Some("Customize…")
                })
                .expect("Customize in the sidebar menu")
                .rect;
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.016);
            runtime.frame(0.3);

            // Off the sidebar onto the page, past the hide delay.
            runtime.pointer_move(640.0, 700.0);
            for _ in 0..2 {
                runtime.frame(1.0);
                runtime
                    .update_if(|state, tx| crate::ui::settle_sidebar_peek(state, tx.clock(), tx));
                runtime.frame(0.0);
                runtime.frame(1.0);
            }
            let assert_anchored = |runtime: &Runtime<AppState>| {
                let panel = runtime
                    .presented("sidebar-peek")
                    .expect("floating sidebar")
                    .0;
                let picker = runtime.presented("customize-menu").expect("Customize").0;
                let gap = theme::CUSTOMIZE_ANCHOR_GAP;
                if side == SidebarSide::Left {
                    assert_eq!(picker[0], panel[0] + panel[2] + 1.0 + gap, "{side:?}");
                } else {
                    assert_eq!(picker[0] + picker[2], panel[0] - 1.0 - gap, "{side:?}");
                }
                assert_eq!(
                    picker[1] + picker[3] / 2.0,
                    panel[1] + panel[3] / 2.0,
                    "{side:?}"
                );
            };
            assert_anchored(&runtime);
            // Keep the popover centered as the compositor's blur support changes.
            #[cfg(elaris_ui = "linux")]
            for supported in [true, false] {
                runtime.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, supported);
                runtime.frame(0.016);
                runtime.frame(1.0);
                assert_anchored(&runtime);
            }
        }
    }
}
