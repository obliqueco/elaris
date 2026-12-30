// SPDX-License-Identifier: GPL-3.0-only

//! The active space's theme mixer. Both the native popover and the in-window version draw [`panel`].

mod controls;
mod entry;
#[cfg(test)]
mod interactions;
mod mixer;

pub(crate) use entry::ColorInput;
pub(crate) use mixer::{Change, Mixer};

use crate::app::AppState;
use crate::ui::theme::{self, Theme};
use elaris_session::spaces::{SpaceId, SpaceTheme};
use elaris_ui::{Cx, El, Side, Tx, el};

/// The open popover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Customize {
    pub(crate) space: SpaceId,
    pub(crate) previous: Option<SpaceTheme>,
    /// The profile value before our first dial edit, until another window changes it.
    pub(crate) previous_grain: Option<(bool, u8)>,
    pub(crate) mixer: Mixer,
    /// The anchor in global screen points, once laid out, for the native popover.
    pub(crate) screen_anchor: Option<[f32; 4]>,
}

impl Customize {
    pub(crate) fn new(state: &AppState) -> Self {
        let previous = state.space_theme();
        Self {
            space: state.browser.active_space(),
            previous,
            previous_grain: None,
            mixer: Mixer::new(previous),
            screen_anchor: None,
        }
    }
}

pub(crate) fn profile_grain(settings: &elaris_core::settings::Settings) -> u8 {
    if settings.grain_enabled {
        settings.grain
    } else {
        0
    }
}

#[cfg(elaris_ui = "macos")]
pub(crate) fn size() -> (f32, f32) {
    (theme::CUSTOMIZE_WIDTH, theme::CUSTOMIZE_HEIGHT)
}

fn anchor(state: &AppState, cx: &Cx<AppState>) -> ([f32; 4], Side) {
    let (width, height) = cx.window_size();
    let side = side(state);
    if side == Side::Bottom {
        let bar_height = if state.horizontal_tabs() {
            crate::ui::horizontal_tabs::chrome_height(state)
        } else if crate::ui::sidebar::header::shown(state) {
            crate::ui::sidebar::header::height(state)
        } else {
            1.0
        };
        return ([0.0, 0.0, width, bar_height], side);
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
        [width - state.sidebar.width - 1.0, 0.0, 1.0, height]
    } else {
        [state.sidebar.width, 0.0, 1.0, height]
    };
    (rect, side)
}

/// The side of its anchor the popover opens on: over the page, away from the sidebar.
pub(crate) fn side(state: &AppState) -> Side {
    if state.horizontal_tabs() || (state.sidebar.collapsed && !crate::ui::sidebar::floating(state))
    {
        Side::Bottom
    } else if state.sidebar_on_right() {
        Side::Left
    } else {
        Side::Right
    }
}

/// Lays out an empty element over the anchor, so the native popover learns where it is on screen.
#[cfg(elaris_ui = "macos")]
pub(crate) fn screen_anchor(state: &AppState, cx: &Cx<AppState>, layer: &mut Vec<El>) {
    if state.customize.is_none() {
        return;
    }
    let ([x, y, w, h], side) = anchor(state, cx);
    let (y, h) = if side == Side::Bottom {
        (y, h)
    } else {
        (y + h / 2.0 - 1.0, 2.0)
    };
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
    let Some(open) = state.customize else { return };
    let ([ax, ay, aw, ah], side) = anchor(state, cx);
    let gap = theme::CUSTOMIZE_ANCHOR_GAP;
    layer.push(
        el().key("customize-point")
            .absolute(ax, ay)
            .size(aw, ah)
            .instant_changes(),
    );
    let close = |state: &mut AppState| state.apply_customize(Change::Close);
    let (scrim, _) = dismissal("customize", close);
    let content = panel(
        open.mixer,
        &state.customize_color_input,
        |state: &mut AppState| &mut state.customize_color_input,
        profile_grain(&state.settings),
        theme,
        theme::CUSTOMIZE_PADDING - theme::MENU_INSET,
        |state: &mut AppState, change, tx| {
            tx.motion(theme::CUSTOMIZE_SPRING);
            state.apply_customize(change);
        },
    );
    let top = if side == Side::Bottom {
        ay + ah + gap
    } else {
        0.0
    };
    let content = if cx.window_size().1 - top < theme::CUSTOMIZE_HEIGHT + 104.0 {
        elaris_ui::col()
            .key("customize-scroll")
            .w(theme::CUSTOMIZE_WIDTH - 2.0 * theme::MENU_INSET)
            .shrink()
            .min_h(0.0)
            .scroll(elaris_ui::ScrollSpec::default())
            .child(content)
    } else {
        content
    };
    let align = elaris_ui::Align::Center;
    let panel = surface(
        "customize",
        "dialog",
        theme::CUSTOMIZE_WIDTH,
        23.0,
        reveal(reduced, origin(side, align)),
        theme.overlay_panel,
        state,
        theme,
        content,
    )
    .label("Customize this space");
    layer.push(scrim);
    layer.push(panel.anchored_fit("customize-point", side, align, gap));
}

pub(crate) fn panel<S: 'static>(
    mixer: Mixer,
    input: &ColorInput,
    edit: fn(&mut S) -> &mut ColorInput,
    profile_grain: u8,
    theme: &Theme,
    padding: f32,
    apply: fn(&mut S, Change, &mut Tx),
) -> El {
    let mix = mixer.theme.unwrap_or_default();
    let noise = match mixer.grain_preview {
        Some((true, value)) => value,
        Some((false, _)) => 0,
        None => mixer.theme.map_or(profile_grain, |theme| theme.noise),
    };
    let inset = (theme::CUSTOMIZE_PADDING - padding) * 2.0;
    el().key("customize")
        .on_escape(move |state, tx| apply(state, Change::Cancel, tx))
        .size(
            theme::CUSTOMIZE_WIDTH - inset,
            theme::CUSTOMIZE_HEIGHT - inset,
        )
        .child(
            el().absolute(-inset / 2.0, -inset / 2.0)
                .size(theme::CUSTOMIZE_WIDTH, theme::CUSTOMIZE_HEIGHT)
                .child(
                    controls::field(mixer, theme, apply)
                        .absolute(theme::CUSTOMIZE_PADDING, theme::CUSTOMIZE_PADDING),
                )
                .child(entry::view(mixer, input, edit, theme, apply))
                .child(controls::presets(mixer, theme, apply))
                .child(controls::wave(mix, theme, apply))
                .child(controls::noise(noise, theme, apply)),
        )
}

#[cfg(all(test, not(elaris_ui = "macos")))]
mod tests {
    use super::*;
    use elaris_ui::{Env, Runtime};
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
            runtime.frame(0.0);
            runtime.frame(1.0);
            runtime.update_if(|state, tx| crate::ui::settle_sidebar_peek(state, tx.clock(), tx));
            runtime.frame(0.0);
            runtime.frame(1.0);
            let tab = runtime.state.browser.active_tab().unwrap().id();
            let [tx, ty, tw, th] = runtime.presented(&format!("tab-{}", tab.raw())).unwrap().0;
            let [_, py, _, ph] = runtime.presented("sidebar-peek").unwrap().0;
            assert!(runtime.find("customize-button").is_none());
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
