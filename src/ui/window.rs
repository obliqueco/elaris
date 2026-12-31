// SPDX-License-Identifier: GPL-3.0-only

//! Assemble one browser frame. Keep the base layout, transient overlay stack and
//! native glass decision separate: the order here also determines keyboard focus.

use crate::app::AppState;
use elaris_core::appearance::GlassStyle;
use elaris_core::settings::Settings;
use elaris_session::spaces::SpaceTheme;
use elaris_ui::{Cx, El, MotionSource, SystemMaterial, row};

#[cfg(debug_assertions)]
use super::gallery;
#[cfg(not(elaris_ui = "macos"))]
use super::site_permissions;
use super::{
    WINDOW_MIN_SIZE, components, customize, downloads, extension_sidebar, feedback, find,
    folder_close, folder_style, form_picker, mini, omnibox, page_dialog, peek, permission_prompt,
    profiles, quit_dialog, shortcuts_panel, sidebar, spaces, tab_name, tab_preview, tab_switcher,
    theme, toast, toolbar, viewport,
};

/// Paints the header over the sidebar and the page it comes before in the tree.
const HEADER_PAINT_ORDER: i16 = 1;

pub(crate) fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    #[cfg(elaris_ui = "macos")]
    crate::platform::macos::menu::refresh(state);
    state.system_reduced_motion.set(cx.system_reduced_motion());
    state.hover_none.set(cx.hover_none());
    // `./elaris run --ui --gallery`: the component sheet in place of the browser, for UI work.
    #[cfg(debug_assertions)]
    if gallery::requested() {
        return gallery::view(state, cx);
    }
    let ui_zoom = f32::from(state.settings.ui_scale) / 100.0;
    cx.zoom(ui_zoom);
    theme::follow_system(state, cx);
    let mut theme = theme::for_window(state, cx.system_dark());
    if state.settings.webpage_themes {
        state
            .webpage_tint
            .present(state, &mut theme, cx.system_dark());
    }
    if state.settings.reduce_motion {
        cx.reduced_motion(true);
    }
    #[cfg(target_os = "windows")]
    if crate::app::LinuxDecorations::current() == crate::app::LinuxDecorations::Elaris {
        state.titlebar.caption_active.set(cx.caption_active());
        let horizontal = state.horizontal_tabs() || state.collapsed_bar();
        let visible = state.browser.fullscreen_tab().is_none()
            && (state.setup.is_some()
                || state.is_mini()
                || horizontal
                || (sidebar::header::header_revealed(state)
                    && (!state.compact_toolbar() || state.titlebar.is_visible())));
        let height = if horizontal {
            theme::HORIZONTAL_STRIP_HEIGHT
        } else {
            theme::HEADER_HEIGHT
        };
        cx.set_titlebar(elaris_ui::Titlebar::new(height).controls(visible));
        cx.caption_color(theme.icon);
    }
    // Return activates a focused button, as it does in every other browser's chrome.
    cx.press_on_return();
    let reduced_motion = cx.is_reduced_motion();
    // Keep the same overlay mounted while the browser replaces the empty base.
    let onboarding = state.setup.as_ref().map(|setup| {
        super::onboarding::view(state, setup, cx)
            .absolute(0., 0.)
            .paint_order(100)
    });
    if state.setup.as_ref().is_some_and(|setup| !setup.finishing) {
        let mut overlays: Vec<_> = onboarding.into_iter().collect();
        overlays.extend(
            toast::view(state, &theme, size(state)[0], reduced_motion)
                .map(|stack| stack.paint_order(101)),
        );
        return root(elaris_ui::el(), overlays, reduced_motion);
    }
    state.browser.note_scale(cx.window_scale(), ui_zoom);
    state.browser.note_dark(cx.system_dark());
    let (light_selection, dark_selection) = theme::page_selection_colors(state.accent());
    state
        .browser
        .note_selection_colors(light_selection, dark_selection);
    crate::platform::note_page_backdrop(
        state
            .browser
            .active_tab()
            .filter(|tab| !tab.is_internal())
            .map_or(theme.web_page(), |tab| {
                tab.surface.background_or(theme.web_page())
            }),
    );
    if state.is_mini() {
        return mini::view(state, cx, &theme, reduced_motion);
    }
    #[cfg(elaris_ui = "macos")]
    cx.set_titlebar(theme::native_titlebar(
        if state.horizontal_tabs() {
            theme::HORIZONTAL_STRIP_HEIGHT
        } else {
            sidebar::header::height(state)
        },
        sidebar::peek_controls_inset(state),
    ));
    let mut overlays = Vec::new();
    let mut window = layout(state, cx, &theme, reduced_motion, &mut overlays);
    let show_panels = state.browser.peek.is_none() && state.tab_switcher.is_none();
    collect_overlays(
        state,
        cx,
        &theme,
        reduced_motion,
        show_panels,
        &mut overlays,
    );
    if show_panels {
        let frontmost = overlays.is_empty() && onboarding.is_none();
        window = window.children(hosted_panels(state, cx, &theme, frontmost));
    }
    overlays.extend(onboarding);
    // With focus in the toolbar, or nowhere, the page keys are the page's, as they are in the page
    // itself: they never page the tab list.
    root(window, overlays, reduced_motion).keys_scroll(viewport::focus_key(&state.browser))
}

pub(super) fn root(window: El, overlays: Vec<El>, reduced_motion: bool) -> El {
    let (hover_enter, hover_exit) = if reduced_motion {
        (elaris_ui::Anim::INSTANT, elaris_ui::Anim::INSTANT)
    } else {
        (theme::HOVER_ENTER, theme::HOVER_EXIT)
    };
    elaris_ui_kit::root(
        window
            .diagnostic_animation_source(MotionSource::BrowserChrome)
            .hover_motion_within(hover_enter, hover_exit),
        overlays,
    )
}

fn layout(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &theme::Theme,
    reduced_motion: bool,
    overlays: &mut Vec<El>,
) -> El {
    let fullscreen = state.browser.fullscreen_tab().is_some();
    #[cfg(not(elaris_ui = "linux"))]
    let titlebar_inset = cx.titlebar_inset();
    #[cfg(elaris_ui = "linux")]
    let titlebar_inset = 0.0;
    let mut window = toolbar::track_drags(state, surface(state, theme, cx.env().scale));
    if !state.horizontal_tabs() {
        window = sidebar::observe_edges(window, state);
    }
    if fullscreen {
        window = window.child(viewport::view(state, cx, theme, overlays, reduced_motion));
    } else if state.horizontal_tabs() {
        let chrome = super::horizontal_tabs::view(state, cx, theme, overlays, reduced_motion);
        let body = row()
            .key("horizontal-body")
            .w_full()
            .h(0.0)
            .grow(1.0)
            .min_h(0.0)
            .child(viewport::view(state, cx, theme, overlays, reduced_motion))
            .children(super::devtools::view(state, cx, theme, overlays))
            .children(extension_sidebar::view(state, theme));
        let bar = state
            .bookmarks_bar_visible()
            .then(|| super::bookmarks::bar(state, theme, overlays));
        window = window.child(
            elaris_ui::col()
                .w_full()
                .h_full()
                .child(chrome)
                .children(bar)
                .child(body),
        );
    } else {
        let entrance = state.setup.as_ref().and_then(|setup| setup.entrance());
        let sidebar = assemble(
            sidebar::view(state, cx, theme, overlays, reduced_motion),
            entrance,
            (0.16, 0.68),
            [if state.sidebar_on_right() { 16. } else { -16. }, 0.],
        );
        let page = assemble(
            viewport::view(state, cx, theme, overlays, reduced_motion),
            entrance,
            (0.25, 0.88),
            [0., 8.],
        );
        let header = sidebar::header::shown(state).then(|| {
            assemble(
                sidebar::header::view(state, theme, cx, overlays, reduced_motion),
                entrance,
                (0.22, 0.72),
                [0., -8.],
            )
        });
        // First in the tree, so Tab and screen readers meet the browser controls before the tabs
        // and the page; `paint_order` keeps them drawn over both.
        window = window.children(header.map(|header| header.paint_order(HEADER_PAINT_ORDER)));
        let panel = extension_sidebar::view(state, theme);
        let tools = super::devtools::view(state, cx, theme, overlays);
        window = if state.sidebar_on_right() {
            window
                .child(page)
                .children(tools)
                .children(panel)
                .child(sidebar)
        } else {
            window
                .child(sidebar)
                .child(page)
                .children(tools)
                .children(panel)
        };
        if state.sidebar.collapsed {
            window = window.child(sidebar::peek(
                state,
                cx,
                theme,
                titlebar_inset,
                overlays,
                reduced_motion,
            ));
        } else {
            window = window.child(sidebar::resize::handle(state, 0.0));
        }
    }
    if !fullscreen {
        sidebar::tabs::drag_overlay(state, theme, overlays, reduced_motion);
    }
    peek::with_layer(window, state, theme, reduced_motion)
}

/// Stagger a browser region in behind the closing setup: it slides from `from` and fades in
/// across the `window` share of the exit.
fn assemble(el: El, entrance: Option<f32>, window: (f32, f32), from: [f32; 2]) -> El {
    let Some(p) = entrance else {
        return el;
    };
    let t = ((p - window.0) / (window.1 - window.0)).clamp(0., 1.);
    let rest = (1. - t).powi(3);
    el.offset(from[0] * rest, from[1] * rest).opacity(1. - rest)
}

/// The window's content size, known on the first view run. Reading it runs the view on every step
/// of a window resize, so read it only once something that needs it is on screen, and pin to an
/// edge where that will do. Outside a view build it is the smallest size the window can have.
pub(super) fn size(state: &AppState) -> [f32; 2] {
    let smallest = if state.is_mini() {
        theme::MINI_WINDOW_MIN_SIZE
    } else {
        WINDOW_MIN_SIZE
    };
    elaris_ui::memo::window_size().unwrap_or(smallest).into()
}

pub(super) fn toasts(
    state: &AppState,
    theme: &theme::Theme,
    reduced_motion: bool,
    overlays: &mut Vec<El>,
) {
    if !state.toasts.shown.is_empty() {
        overlays.extend(toast::view(state, theme, size(state)[0], reduced_motion));
    }
}

fn page_overlay_origin(state: &AppState) -> [f32; 2] {
    let mut origin = viewport::page_origin(state);
    if state.browser.peek.is_none()
        && viewport::floating_toolbar(state)
        && sidebar::header::shown(state)
    {
        origin[1] = origin[1].max(state.page_inset() + theme::COMPACT_TOOLBAR_HEIGHT);
    }
    origin
}

pub(super) fn page_overlays(
    state: &AppState,
    theme: &theme::Theme,
    reduced_motion: bool,
    overlays: &mut Vec<El>,
) {
    let origin = page_overlay_origin(state);
    overlays.extend(find::view(state, reduced_motion, origin));
    sidebar::header::zoom_hud(state, theme, origin, overlays);
}

fn collect_overlays(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &theme::Theme,
    reduced_motion: bool,
    show_panels: bool,
    overlays: &mut Vec<El>,
) {
    if show_panels {
        page_overlays(state, theme, reduced_motion, overlays);
    }
    overlays.extend(tab_preview::view(state, cx, theme, reduced_motion));
    overlays.extend(sidebar::folder_panel::view(
        state,
        cx,
        theme,
        reduced_motion,
    ));
    viewport::menu::view(state, theme, overlays);
    sidebar::tabs::context_menu(state, theme, overlays);
    overlays.extend(tab_name::card(state, cx, theme));
    #[cfg(elaris_ui = "macos")]
    customize::screen_anchor(state, cx, overlays);
    #[cfg(not(elaris_ui = "macos"))]
    customize::view(state, cx, theme, overlays, reduced_motion);
    sidebar::header::history_menu(state, theme, overlays);
    sidebar::header::reload_menu(state, theme, overlays);
    overlays.extend(tab_switcher::view(state, cx, theme, reduced_motion));
    toasts(state, theme, reduced_motion, overlays);
    #[cfg(not(elaris_ui = "macos"))]
    site_permissions::view(cx, state, theme, overlays, reduced_motion);
    overlays.extend(permission_prompt::view(
        state,
        theme,
        page_overlay_origin(state),
    ));
    form_picker::view(state, theme, overlays, reduced_motion);
    page_dialog::view(state, theme, overlays);
    folder_style::view(state, cx, theme, overlays);
    folder_close::view(state, theme, overlays);
    if state.container_editor.is_some() {
        profiles::editor(state, theme, overlays);
    } else {
        overlays.extend(spaces::editor(state, theme));
    }
    feedback::view(state, theme, overlays);
    quit_dialog::view(state, theme, overlays);
}

// AppKit draws hosted glass above the entire Metal layer. A menu or prompt
// must win, so decide whether glass can be frontmost after collecting overlays.
fn hosted_panels(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &theme::Theme,
    frontmost: bool,
) -> Vec<El> {
    let floating = !state.inline_omnibox();
    let mut panels = Vec::new();
    if floating {
        panels.push(omnibox::view(state, cx, theme, frontmost));
    }
    if !(floating && state.omnibox.open) {
        panels.extend(
            shortcuts_panel::view(state, cx, theme, frontmost)
                .or_else(|| downloads::view(state, cx, theme, frontmost)),
        );
    }
    panels
}

/// The window's background, glass included.
pub(super) fn surface(state: &AppState, theme: &theme::Theme, scale: f32) -> El {
    let mut window = row()
        .key("window")
        .w_full()
        .h_full()
        // Window bounds change before the child page reports its final layout.
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.browser.window_resized([rect[2], rect[3]]);
            tx.live_only();
        });
    let look = &state.settings;
    let mix = state.color_mix();
    let glass_enabled = theme::window_glass(state);
    if mix.is_some() && state.browser.fullscreen_tab().is_some() {
        return window.fill(theme.web_page());
    }

    let variable_tint = look.webpage_themes || has_space_tint(state);
    let base = theme.window.alpha(1.0);
    // macOS glass replaces the fill, while compositor blur keeps it as a tint. The tint layers
    // already tint the glass, so only the fallback fill stays here.
    let base_fill = |layer: El| state.webpage_tint.base(layer.fill(base));
    window = if glass_enabled && !cfg!(elaris_ui = "macos") {
        window.fill(elaris_ui::Color::TRANSPARENT)
    } else {
        base_fill(window)
    };
    if cfg!(elaris_ui = "macos") && glass_enabled {
        window = window.system_material(if variable_tint {
            SystemMaterial::Glass
        } else {
            glass_material(look.glass_style)
        });
    }
    // Keep the effect layers mounted as their settings change. Stable children let the renderer
    // update their opacity in place instead of rebuilding the window's content tree.
    // A solid floor for when glass is off. The window's own fill and the layers above it ease
    // between translucent and opaque colours while the material is added or removed at once,
    // which would leave the desktop showing through for the length of the ease. The floor snaps
    // opaque the moment the material goes, and fades away behind the glass as it arrives.
    let unfocused =
        cfg!(any(target_os = "windows", target_os = "linux")) && !state.browser.window_focused();
    let floor = state.webpage_tint.base(tint_layer(
        "window-solid",
        base,
        !glass_enabled || unfocused,
    ));
    let fade = if !glass_enabled || state.reduced_motion() {
        elaris_ui::Anim::INSTANT
    } else if cfg!(elaris_ui = "macos") {
        theme::SPACE_SETTLE.into()
    } else {
        elaris_ui::Anim::new(elaris_ui::Curve::tween(
            theme::WINDOW_FOCUS_FADE,
            elaris_ui::Easing::EASE_OUT,
        ))
    };
    window = window.child(floor.opacity_motion(fade));
    if cfg!(elaris_ui = "macos") {
        let frost = elaris_ui::el()
            .key("window-frost")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full();
        let opacity = |look: &Settings, mix: Option<SpaceTheme>| {
            if !glass_enabled {
                return 0.0;
            }
            match mix.filter(|mix| !mix.noise_only) {
                Some(mix) => f32::from(mix.intensity) / 100.0,
                None if look.glass_style == GlassStyle::Liquid => {
                    f32::from(look.tint_opacity) / 100.0
                }
                None => f32::from(variable_tint),
            }
        };
        let frost = space_paint(state, frost.opacity(space_effect(state, opacity)));
        window = window.child(if glass_enabled {
            base_fill(frost).system_material(SystemMaterial::Popover)
        } else {
            frost
        });
    }
    let tint = if look.webpage_themes {
        let layer = tint_layer("window-tint", base, true).opacity(theme.window.a);
        state.webpage_tint.window(layer)
    } else if variable_tint {
        space_tint(state, theme, "window-tint")
    } else {
        tint_layer("window-tint", theme.window, glass_enabled)
    };
    let grain = space_grain(state, scale, true);
    window.child(space_paint(state, tint)).child(grain)
}

pub(super) fn space_effect(
    state: &AppState,
    value: impl Fn(&Settings, Option<SpaceTheme>) -> f32,
) -> f32 {
    let start = value(&state.settings, state.space_theme());
    sidebar::spaces::preview(state).fold(start, |start, (space, t)| {
        let target = state.space_appearance(space.id, |look| value(look, space.theme));
        start + (target - start) * t
    })
}

pub(super) fn space_grain(state: &AppState, scale: f32, window: bool) -> El {
    let strength = space_effect(state, |look, mix| {
        if let Some(mix) = mix {
            return f32::from(mix.noise);
        }
        let (enabled, grain) = state
            .customize
            .and_then(|open| open.mixer.grain_preview)
            .unwrap_or((look.grain_enabled, look.grain));
        if window && enabled {
            f32::from(grain)
        } else {
            0.0
        }
    });
    let grain = components::grain::layer(true, strength.round() as u8, scale);
    space_paint(state, grain)
}

pub(super) fn space_paint(state: &AppState, layer: El) -> El {
    if state.reduced_motion() || (state.spaces_ui.swiping() && !state.settings.webpage_themes) {
        // A separate revision lets a cancelled gesture animate back even
        // when another handler requests an instant commit on release.
        layer
            .animate_paint_on(0)
            .motion(elaris_ui::Spring::NONE)
            .opacity_motion(elaris_ui::Anim::INSTANT)
    } else {
        layer
            .animate_paint_on(state.browser.active_space().raw())
            .motion(theme::SPACE_SETTLE)
    }
}

pub(super) fn has_space_tint(state: &AppState) -> bool {
    state
        .browser
        .spaces()
        .all()
        .iter()
        .any(|space| space.theme.is_some_and(|mix| !mix.noise_only))
}

pub(super) fn space_tint(state: &AppState, theme: &theme::Theme, key: &'static str) -> El {
    let angle = if state.horizontal_tabs() {
        98.0_f32
    } else {
        175.0
    };
    let [start, middle, end] = theme.wash.map_or([theme.window; 3], |wash| wash.colors);
    backdrop_layer(key).linear_gradient(
        angle.to_radians(),
        [(0.0, start), (0.5, middle), (1.0, end)],
    )
}

pub(super) fn backdrop_layer(key: &'static str) -> El {
    elaris_ui::el()
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
}

fn tint_layer(key: &'static str, color: elaris_ui::Color, shown: bool) -> El {
    backdrop_layer(key)
        .opacity(if shown { 1.0 } else { 0.0 })
        .fill(color)
}

fn glass_material(style: GlassStyle) -> SystemMaterial {
    match style {
        GlassStyle::Frosted => SystemMaterial::Popover,
        GlassStyle::Liquid => SystemMaterial::Glass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_session::spaces::SpaceTheme;
    use elaris_ui::{Env, Runtime, WindowBackdrop};

    #[test]
    fn switching_spaces_blends_the_glass_tint_and_frost_in_both_directions() {
        for count in [1, 3] {
            let mut state = AppState::new(Some("elaris://history"));
            state.settings.glass_enabled = true;
            state.settings.glass_style = GlassStyle::Frosted;
            state.settings.tint_opacity = 10;
            state.settings.grain_enabled = true;
            state.settings.grain = 100;
            let first = state.browser.active_space();
            let second = state
                .browser
                .create_space("Lab", None, None, state.browser.active_profile())
                .unwrap();
            state.browser.set_space_theme(
                second,
                Some(SpaceTheme {
                    count,
                    intensity: 60,
                    noise: 0,
                    ..Default::default()
                }),
            );
            state.browser.focus_space(first);
            let mut ui = Runtime::new(
                state,
                |state, cx| {
                    theme::follow_system(state, cx);
                    let theme = theme::for_window(state, cx.system_dark());
                    surface(state, &theme, 1.0)
                        .children(sidebar::spaces::dock(state, &theme, 120.0, None))
                },
                (120.0, 80.0),
                Env::new(true, 1.0),
            );
            ui.set_window_backdrop_supported(WindowBackdrop::Blur, true);
            ui.frame(0.0);
            ui.frame(1.0);
            let tint = |ui: &mut Runtime<AppState>| {
                ui.capture_subtree_pixels("window-tint").unwrap().rgba()[3]
            };
            let sample = |ui: &mut Runtime<AppState>| {
                let frost = ui
                    .system_materials()
                    .iter()
                    .find(|draw| draw.material == SystemMaterial::Popover)
                    .map(|draw| draw.opacity);
                let pill = ui
                    .elements()
                    .into_iter()
                    .find(|node| node.key.as_deref() == Some("space-pill"))
                    .unwrap()
                    .fill;
                let grain = ui
                    .capture_subtree_pixels("window-grain")
                    .map_or(0, |pixels| pixels.rgba()[3]);
                (tint(ui), frost, pill, grain)
            };
            let switch = |ui: &mut Runtime<AppState>, id, interrupt| {
                if interrupt {
                    ui.update(AppState::history_search_changed);
                }
                ui.update(|state, tx| state.switch_space(id, tx));
                let mut frames = Vec::new();
                for frame in 0..32 {
                    if interrupt && frame > 0 {
                        ui.update(|_, tx| tx.instant());
                    }
                    ui.frame(0.015);
                    frames.push(sample(ui));
                }
                ui.frame(1.0);
                assert_eq!(frames.last(), Some(&sample(ui)));
                frames
            };
            let plain = sample(&mut ui);
            let forward = switch(&mut ui, second, false);
            let mixed = sample(&mut ui);
            let back = switch(&mut ui, first, false);
            assert_eq!(sample(&mut ui), plain);
            for (id, expected) in [(second, forward), (first, back)] {
                let (alpha, frost, pill, grain) = expected[1];
                if cfg!(elaris_ui = "macos") {
                    assert!(frost.is_some_and(|f| 0.6 < f && f < 1.0), "{frost:?}");
                }
                assert_ne!(pill, plain.2);
                assert_ne!(pill, mixed.2);
                assert!(mixed.3 < grain && grain < plain.3, "{grain}");
                assert!(
                    plain.0 < alpha && alpha < mixed.0,
                    "{} < {alpha} < {}",
                    plain.0,
                    mixed.0
                );
                let actual = switch(&mut ui, id, true);
                for (i, frame) in expected.iter().enumerate() {
                    assert_eq!(&actual[i], frame, "frame {i} switching to {id:?}");
                }
            }
        }
    }

    #[test]
    fn wave_changes_the_material_and_dial_changes_only_the_grain() {
        let mut state = AppState::new(Some("elaris://newtab"));
        state.settings.glass_enabled = false;
        state.settings.grain_enabled = false;
        let mut ui = Runtime::new(state, view, (960.0, 640.0), Env::default());
        ui.set_system_reduced_motion(true);
        ui.set_window_backdrop_supported(WindowBackdrop::Blur, true);
        let opacity = |ui: &Runtime<AppState>, key: &str| {
            ui.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .opacity
        };
        let draw = |ui: &mut Runtime<AppState>, intensity, noise| {
            ui.update(move |state, tx| {
                state.set_space_theme(Some(SpaceTheme {
                    intensity,
                    noise,
                    ..Default::default()
                }));
                tx.instant();
            });
            ui.frame(0.016);
            theme::for_window(&ui.state, false)
        };
        ui.frame(0.016);
        assert!(ui.find("new-tab-planet").is_none());
        let low = draw(&mut ui, 20, 0);
        assert!(ui.find("new-tab-page").is_some());
        assert!(ui.find("new-tab-planet").is_none());
        assert!(low.wash.is_some());
        assert_eq!(opacity(&ui, "window-solid"), 0.0);
        assert_eq!(opacity(&ui, "window-grain"), 0.0);
        if cfg!(elaris_ui = "macos") {
            assert_eq!(opacity(&ui, "window-frost"), 0.2);
        }
        let high = draw(&mut ui, 80, 0);
        assert!(low.window.a < high.window.a && high.window.a < 1.0);
        assert_eq!(draw(&mut ui, 80, 100).digest(), high.digest());
        assert!(opacity(&ui, "window-grain") > 0.0);
        assert_eq!(opacity(&ui, "window-grain"), opacity(&ui, "pane-grain-0"));
        if cfg!(elaris_ui = "macos") {
            assert_eq!(opacity(&ui, "window-frost"), 0.8);
        }
        ui.set_system_reduced_transparency(true);
        ui.frame(0.016);
        assert_eq!(opacity(&ui, "window-solid"), 1.0);
        assert!(opacity(&ui, "window-grain") > 0.0);
        ui.set_system_reduced_transparency(false);
        let clear = draw(&mut ui, 0, 100);
        assert_eq!(opacity(&ui, "window-solid"), 0.0);
        assert!(clear.window.a < 0.2);
        ui.update(|state, _| state.glass_owner().set_glass(state, false));
        ui.frame(0.016);
        assert_eq!(opacity(&ui, "window-solid"), 1.0);
        assert_eq!(theme::for_window(&ui.state, false).window.a, 1.0);
        assert!(!ui.state.settings.glass_enabled && !ui.state.settings.grain_enabled);
    }
}
