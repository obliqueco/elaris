// SPDX-License-Identifier: GPL-3.0-only

//! The sidebar: the header beside the window controls, the search launcher and status, the open
//! tabs, and compact controls at its foot.
//!
//! - `header`: the titlebar row, its sidebar toggle and navigation buttons. The window draws it
//!   over the sidebar, so it stays when the sidebar collapses.
//! - `tabs`: the tab list and the new-tab button.
//! - `reveal`: scrolling the tab list to the active tab.
//! - `resize`: dragging the sidebar's edge.

pub(crate) mod drag;
pub(crate) mod folder_panel;
pub(crate) mod header;
pub(crate) mod hover;
mod player;
pub(crate) mod resize;
pub(crate) mod reveal;
pub(crate) mod spaces;
pub(super) mod tabs;

use elaris_ui::SystemMaterial;
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, MotionSource, PointerButton, Transition, Tx, col, el, icon, row, text};

use super::icons;
use super::permission_prompt;
use super::theme::{self, Theme};
use crate::app::{self, AppState};
use crate::platform::haptics::{self, Haptic};
use crate::ui::components::controls::{CommandHint, row_button_titled, row_title};
use crate::ui::components::frosted::Frosted;
use elaris_core::settings::{AddressBarPosition, ToolbarArea};

/// How the sidebar is laid out: what the window shows of it, not of the browser.
pub(crate) struct SidebarState {
    /// Its width in points, which dragging its edge changes.
    pub(crate) width: f32,
    /// Released past its width's limits, and yet to spring back.
    resize_motion: resize::ResizeMotion,
    /// Hidden, leaving the page the window's width.
    pub(crate) collapsed: bool,
    collapsing: bool,
    toggling: bool,
    tab_navigation: elaris_ui_kit::RovingFocus,
    pub(crate) pending_background_rows: Vec<crate::tab::TabId>,
    players: player::Stack,
    reveal: reveal::Reveal,
    pager: spaces::Pager,
    /// Collapsed, but floating over the page while the pointer is on it.
    pub(crate) peeking: bool,
    /// The floating sidebar is sliding out and still owns its native glass surface.
    peek_closing: bool,
    /// Rearms the settled observer for each close or promotion.
    close_revision: u64,
    /// A hovered panel being pinned into the expanded sidebar.
    pub(in crate::ui) promoting_peek: bool,
    /// The pointer is on the floating sidebar.
    pub(in crate::ui) peek_inside: bool,
    /// The pointer's last position in the window, until it leaves.
    peek_pointer: Option<[f32; 2]>,
    /// How far in from the sidebar's own edge of the window the pointer last was, while leaving
    /// from there can only cross that edge.
    peek_exit: Option<f32>,
    /// The pointer left the window across that edge, which keeps the floating sidebar until it
    /// comes back.
    peek_left_across: bool,
    /// When the floating sidebar leaves, on the window clock, once the pointer has left it.
    pub(in crate::ui) peek_hide_at: Option<f64>,
    /// Where the floating sidebar sits in the window.
    pub(in crate::ui) peek_rect: [f32; 4],
    peek_area_rect: [f32; 4],
    /// Where the last frame drew that area, which slides.
    peek_area_drawn: elaris_ui::Live<[f32; 4]>,
    pub(in crate::ui) horizontal_strip_width: Option<f32>,
    /// The width the sidebar keeps from each toolbar row, by [`ToolbarArea`] (`Start`, `End`),
    /// once laid out.
    ///
    /// [`ToolbarArea`]: elaris_core::settings::ToolbarArea
    pub(in crate::ui) toolbar_reserved: [Option<f32>; 2],
    pub(in crate::ui) overflow_menu_open: bool,
    pub(in crate::ui) strip_widths: std::cell::RefCell<crate::ui::horizontal_tabs::StripWidths>,
    pub(in crate::ui) hover: hover::Hover,
    pub(crate) folder_panel: folder_panel::FolderPanel,
    /// The part of a split item under the pointer, by key: a badge grows.
    pub(in crate::ui) split_hover_part: Option<String>,
    /// The pointer is over the sidebar, which reveals the omnibox's buttons.
    pub(in crate::ui) pointer_inside: bool,
    /// Focus is on the button that clears regular tabs, which shows it with the pointer away.
    pub(in crate::ui) clear_focused: bool,
    pub(in crate::ui) compact_bar_hovered: bool,
    /// When the copy-link button stops showing its tick, on the window clock.
    pub(in crate::ui) link_copied_until: Option<f64>,
    /// The copy-link button showed its tick since the buttons appeared, so its chain morphs back;
    /// otherwise it arrives with the other buttons.
    pub(in crate::ui) link_tick_shown: bool,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            width: theme::SIDEBAR_WIDTH,
            resize_motion: resize::ResizeMotion::default(),
            collapsed: false,
            collapsing: false,
            toggling: false,
            tab_navigation: elaris_ui_kit::RovingFocus::both(),
            pending_background_rows: Vec::new(),
            players: Default::default(),
            reveal: reveal::Reveal::default(),
            pager: spaces::Pager::default(),
            peeking: false,
            peek_closing: false,
            close_revision: 0,
            promoting_peek: false,
            peek_inside: false,
            peek_pointer: None,
            peek_exit: None,
            peek_left_across: false,
            peek_hide_at: None,
            peek_rect: [0.0; 4],
            peek_area_rect: [0.0; 4],
            peek_area_drawn: elaris_ui::Live::new([0.0; 4]),
            horizontal_strip_width: None,
            toolbar_reserved: [None; 2],
            overflow_menu_open: false,
            strip_widths: Default::default(),
            hover: hover::Hover::default(),
            folder_panel: folder_panel::FolderPanel::default(),
            split_hover_part: None,
            pointer_inside: false,
            clear_focused: false,
            compact_bar_hovered: false,
            link_copied_until: None,
            link_tick_shown: false,
        }
    }
}

impl SidebarState {
    pub(crate) fn reset_strip(&mut self) {
        self.horizontal_strip_width = None;
        self.overflow_menu_open = false;
        self.reveal.reset();
        self.strip_widths.take();
    }

    /// Forgets how the pointer left or may leave the window, which counts only for the side the
    /// sidebar was on.
    pub(crate) fn forget_exit(&mut self) {
        self.peek_exit = None;
        self.peek_left_across = false;
    }

    /// The sidebar as the user last left it.
    pub(crate) fn remembered(settings: &elaris_core::settings::Settings) -> Self {
        Self {
            width: settings
                .sidebar_width
                .map_or(theme::SIDEBAR_WIDTH, |width| {
                    resize::settled(f32::from(width), theme::SIDEBAR_MIN_WIDTH)
                }),
            collapsed: settings.sidebar_collapsed,
            ..Self::default()
        }
    }
}

/// Shows or hides the sidebar as the user asked, and remembers it.
pub(crate) fn toggle(state: &mut AppState, tx: &mut Tx) {
    if state.horizontal_tabs() || state.is_mini() {
        return;
    }
    flip(state, tx);
    state.remember_sidebar_collapsed();
    // The user's choice outlasts Customize Toolbar.
    if let Some(customizing) = &mut state.toolbar_customize {
        customizing.sidebar_was_hidden = false;
    }
}

/// Release the resize hold as the 250 ms sidebar spring nears rest, avoiding a late tail snap.
const SIDEBAR_RESIZE_HOLD_TIMEOUT: f64 = 0.23;

pub(crate) fn toggling(state: &AppState) -> bool {
    state.sidebar.toggling
}

/// Shows or hides the sidebar for now, springing the page to its new width.
pub(crate) fn flip(state: &mut AppState, tx: &mut Tx) {
    state.site_permissions_open = false;
    #[cfg(elaris_ui = "macos")]
    if state.cancel_tab_drag() {
        tx.animated();
        tx.motion(theme::TAB_REORDER_MOTION);
    }
    let inline = state.inline_omnibox();
    let was_collapsed = state.sidebar.collapsed;
    let promoting_peek = was_collapsed && state.sidebar.peeking;
    let reduced = state.reduced_motion();
    state.sidebar.promoting_peek = promoting_peek;
    state.sidebar.collapsed = !was_collapsed;
    state.sidebar.collapsing = !was_collapsed;
    state.sidebar.toggling = !reduced;
    state.sidebar.close_revision = state.sidebar.close_revision.wrapping_add(1);
    state.sidebar.peeking = false;
    state.sidebar.peek_closing = false;
    state.sidebar.forget_exit();
    state.sidebar.peek_hide_at = None;
    if reduced {
        state.browser.release_sidebar_resize();
    } else {
        state
            .browser
            .hold_sidebar_resize(tx.clock() + SIDEBAR_RESIZE_HOLD_TIMEOUT);
    }
    // The address bar moves between the toolbar and the sidebar's overlay, so close it mid-edit.
    if state.inline_omnibox() != inline && state.omnibox.open {
        state.omnibox.close();
        tx.focus(super::viewport::focus_key(&state.browser), false);
    }
    tx.animated();
    tx.motion(theme::SIDEBAR_TOGGLE);
    if promoting_peek {
        // The dock starts at zero width, but the floating panel is already fully visible.
        tx.unclipped_flights();
    }
}

/// Match the window-sized paint separately so the docking spring moves only its clip.
fn space_backdrop(state: &AppState, theme: &Theme, scale: f32, inset: f32, top: f32) -> Option<El> {
    let frosted = theme::sidebar_peek_glass(state);
    if state.settings.webpage_themes || !(frosted || super::window::has_space_tint(state)) {
        return None;
    }
    let [width, height] = super::window::size(state);
    let right = state.sidebar_on_right();
    let grain = super::window::space_grain(state, scale, frosted).key("sidebar-grain");
    let tint = super::window::space_tint(state, theme, "sidebar-tint");
    Some(
        super::window::space_paint(state, tint)
            .pin(
                (!right).then_some(-inset),
                Some(-top),
                right.then_some(-inset),
                None,
            )
            .size(width, height)
            .matched("sidebar-tint")
            .matched_in_place()
            .matched_motion(theme::SIDEBAR_TOGGLE)
            .child(grain),
    )
}

/// The blurred page behind a frosted floating sidebar, under its tint. Docking fades both out
/// over the window, which shows the same tint.
fn frost(
    state: &AppState,
    theme: &Theme,
    corners: [f32; 4],
    tint: Option<El>,
    reduced_motion: bool,
) -> El {
    let mut layer = super::window::backdrop_layer("sidebar-frost-tint")
        .corners(corners)
        .continuous_corners()
        .clip_corners(corners)
        .children(tint);
    if state.settings.webpage_themes {
        layer = state
            .webpage_tint
            .peek(layer.fill(theme.window), theme.window, reduced_motion);
    }
    super::window::backdrop_layer("sidebar-frost")
        // Rounder than its tint, so the blur's antialiased edge can't show past it as a bright rim.
        .corners(corners.map(|radius| radius + 2.0))
        .continuous_corners()
        .backdrop_blur(theme::SIDEBAR_PEEK_BLUR)
        .matched("sidebar-frost")
        .matched_in_place()
        .matched_motion(theme::SIDEBAR_FROST_DOCK)
        .child(layer)
}

/// The sidebar below the header's room. Collapsing springs its width to zero; its contents
/// keep their width meanwhile, clipped, so they slide away rather than reflow.
pub(crate) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced_motion: bool,
) -> El {
    let collapsed = state.sidebar.collapsed;
    let native_controls_glass =
        !collapsed && cfg!(elaris_ui = "macos") && !cx.system_reduced_transparency();
    let top = if header::yields_to_sidebar(state) {
        theme::SIDEBAR_PAGE_PADDING
    } else {
        theme::HEADER_HEIGHT
    };
    let docked = !collapsed || state.sidebar.collapsing;
    let surface = docked.then(|| {
        let mut surface = col()
            .key("sidebar-surface")
            .w_full()
            .grow(1.0)
            .clip_soft(0.0);
        if state.sidebar.promoting_peek && theme::sidebar_peek_glass(state) {
            let tinted = theme.over_page();
            let tint = space_backdrop(state, &tinted, cx.env().scale, 0.0, top);
            let frost = frost(state, &tinted, [0.0; 4], tint, reduced_motion);
            surface = surface
                .child(frost.opacity(0.0))
                .matched("sidebar-surface")
                .matched_motion(theme::SIDEBAR_TOGGLE);
        } else if state.sidebar.promoting_peek {
            // A live fill skips interpolation from the translucent native glass tint.
            surface = surface
                .live_fill(&elaris_ui::Live::new(theme.window.alpha(1.0)))
                .children(space_backdrop(state, theme, cx.env().scale, 0.0, top))
                .matched("sidebar-surface")
                .matched_motion(theme::SIDEBAR_TOGGLE);
        }
        surface.child(body(
            state,
            cx,
            theme,
            overlays,
            reduced_motion,
            native_controls_glass,
        ))
    });
    let sidebar = col()
        .key("sidebar")
        .role("navigation")
        .label("Sidebar")
        .w(if collapsed { 0.0 } else { state.sidebar.width })
        .h_full()
        .window_drag()
        .clip_soft(0.0)
        // Shows what the sidebar keeps back until the pointer is on it.
        .hover_group_pointer()
        .pt(top)
        .on_hover_change(|state: &mut AppState, inside, tx| {
            if state.sidebar.pointer_inside != inside {
                state.sidebar.pointer_inside = inside;
                if !inside {
                    state.sidebar.link_tick_shown = false;
                }
                tx.animated();
            }
        })
        // While it peeks, the floating panel holds the body.
        .children(surface);
    let sidebar =
        if state.sidebar.collapsing || state.sidebar.promoting_peek || state.sidebar.toggling {
            let revision = state.sidebar.close_revision;
            sidebar.on_motion_settled_tx(revision, move |state: &mut AppState, _, tx| {
                if state.sidebar.close_revision == revision {
                    state.sidebar.collapsing = false;
                    state.sidebar.promoting_peek = false;
                    state.sidebar.toggling = false;
                    state.browser.release_sidebar_resize();
                    tx.instant();
                }
            })
        } else {
            sidebar
        };
    let sidebar = if collapsed {
        sidebar.a11y_hidden()
    } else {
        sidebar
    };
    sidebar.diagnostic_animation_source(MotionSource::Sidebar)
}

/// A collapsed sidebar's edge of the window, which floats the sidebar over the page while the
/// pointer is on it. It sits flush against the window's edge and the toolbar, or, with the toolbar
/// hidden, spans the window's height and brings the toolbar's buttons along.
pub(crate) fn peek(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    titlebar_inset: f32,
    overlays: &mut Vec<El>,
    reduced_motion: bool,
) -> El {
    let closing = state.sidebar.peek_closing && !state.sidebar.peeking;
    let native_peek_glass = (state.sidebar.peeking || closing)
        && !state.toolbar_address_bar()
        && cfg!(elaris_ui = "macos")
        && !cx.system_increased_contrast()
        && !cx.system_reduced_transparency();
    let right = state.sidebar_on_right();
    let show_peek_header = state.toolbar_hidden();
    let top = if show_peek_header {
        0.0
    } else {
        header::height(state)
    };
    // Pin the hot zone to its edge so resizing a collapsed window doesn't need a view run.
    let along_edge = |el: El| {
        el.pin(
            (!right).then_some(0.0),
            Some(top),
            right.then_some(0.0),
            Some(0.0),
        )
    };
    let radius = state.chrome_radius();
    if !state.sidebar.peeking && !closing {
        let width = theme::SIDEBAR_HOT_ZONE;
        #[cfg(all(target_os = "linux", elaris_ui = "linux"))]
        let width = if crate::app::LinuxDecorations::current()
            == crate::app::LinuxDecorations::Elaris
            && !cx.is_maximized()
            && !cx.is_full_screen()
        {
            width + elaris_ui::ResizeEdges::WIDTH
        } else {
            width
        };
        return along_edge(el().key("sidebar-peek-zone"))
            .w(width)
            .observes_resize_edges()
            // Opens on the next frame. Any wait above zero also ignores a pointer that comes with
            // a button held, as when a selection is dragged to the window's edge.
            .hover_delays(
                std::time::Duration::from_nanos(1),
                std::time::Duration::ZERO,
            )
            .on_hover_change(|state: &mut AppState, inside, tx| {
                if !inside {
                    tx.live_only();
                    return;
                }
                float_in(state, tx);
            });
    }
    let inset = state.page_inset();
    let width = state.sidebar.width;
    let area_width = width + 2.0 * inset;
    let slide = if right { area_width } else { -area_width };
    let motion = if reduced_motion {
        elaris_ui::Spring::NONE
    } else {
        theme::SIDEBAR_PEEK_MOTION
    };
    let sliding = |layer: El, distance| {
        layer
            .offset(if closing { distance } else { 0.0 }, 0.0)
            .offset_motion(motion)
            .transition(if reduced_motion || closing {
                Transition::none()
            } else {
                Transition::offset(distance, 0.0)
                    .springs(elaris_ui::SpringPair::new(motion, motion))
            })
    };
    // Tighter than the page's corners at the window's edge, so antialiasing can't let the page
    // show around them.
    let outer = (state.page_radius() - inset).max(0.0);
    let corners = if right {
        [radius, outer, outer, radius]
    } else {
        [outer, radius, radius, outer]
    };
    let frosted = theme::sidebar_peek_glass(state);
    let tinted = frosted.then(|| theme.over_page());
    let backdrop = space_backdrop(
        state,
        tinted.as_ref().unwrap_or(theme),
        cx.env().scale,
        inset,
        if show_peek_header { inset } else { top },
    );
    let glass_tint = if native_peek_glass {
        super::window::space_effect(state, |_, mix| {
            f32::from(
                state.settings.webpage_themes
                    || mix.is_none_or(|mix| mix.noise_only || mix.count == 1),
            )
        })
    } else {
        0.0
    };
    let peek_color = theme
        .window
        .alpha(1.0 - glass_tint * (1.0 - theme::SIDEBAR_PEEK_TINT_ALPHA));
    let shadow = |layer: El| {
        layer.shadow(
            theme::SIDEBAR_PEEK_SHADOW_Y,
            theme::SIDEBAR_PEEK_SHADOW_BLUR,
            theme.overlay_shadow,
        )
    };
    let fixed = super::window::space_paint(
        state,
        super::window::backdrop_layer("sidebar-peek-backdrop").opacity(1.0 - glass_tint),
    )
    .children(backdrop);
    let fixed = sliding(fixed, -slide);
    let mut panel = col()
        .key("sidebar-peek")
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            let changed = state.sidebar.peek_rect != rect;
            state.sidebar.peek_rect = rect;
            // An open Customize popover reads this anchor. Relayout it when the floating
            // sidebar's geometry changes instead of leaving the previous anchor on screen.
            if !changed || state.customize.is_none() {
                tx.live_only();
            }
        })
        .w_full()
        .h_full()
        .corners(corners)
        .continuous_corners()
        .clip_corners(corners)
        .matched("sidebar-surface")
        .matched_motion(theme::SIDEBAR_TOGGLE);
    let frost = if let Some(tinted) = &tinted {
        Some(shadow(frost(
            state,
            tinted,
            corners,
            Some(fixed),
            reduced_motion,
        )))
    } else {
        // Keep the page covered even when glass blur is enabled.
        panel = shadow(panel.fill(peek_color).liquid_glass(
            native_peek_glass,
            theme.overlay_glass,
            theme::SIDEBAR_PEEK_BLUR,
        ));
        if state.settings.webpage_themes {
            panel = state.webpage_tint.peek(panel, peek_color, reduced_motion);
        }
        panel = panel.child(fixed);
        None
    };
    if show_peek_header && !header::peek_row_empty(state) {
        // The native controls move in with the panel, so their placeholders start at its edge.
        let controls = (titlebar_inset - peek_controls_inset(state)).max(0.0);
        panel = panel.child(header::peek_row(state, theme, controls, overlays));
    } else {
        panel = panel.pt(theme::SIDEBAR_PAGE_PADDING);
    }
    if native_peek_glass {
        panel = panel.child(
            super::window::space_paint(
                state,
                el().key("sidebar-peek-glass-tint").opacity(glass_tint),
            )
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(
                theme
                    .overlay_glass
                    .alpha(theme::SIDEBAR_PEEK_GLASS_TINT_ALPHA),
            )
            .a11y_hidden(),
        );
    }
    if native_peek_glass {
        panel = theme.native_glass_panel(cx, true, "sidebar-peek", radius, panel);
    }
    // The padded area around the panel, from the window's edge, holds it while the pointer is on
    // any of it, so the gap that brought it in doesn't count as leaving.
    let mut area = sliding(along_edge(col().key("sidebar-peek-area")), slide)
        .w(area_width)
        .padding(inset)
        .hover_group_pointer()
        .pt(if show_peek_header { inset } else { 0.0 })
        .drawn_rect_into(&state.sidebar.peek_area_drawn)
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            let near = peek_near(state);
            state.sidebar.peek_area_rect = rect;
            // It can move out from under a resting pointer.
            schedule_hide(state, tx);
            if !state.sidebar.peeking || peek_near(state) == near {
                tx.live_only();
            }
        })
        .observes_resize_edges()
        .on_hover_change(|state: &mut AppState, inside, tx| {
            state.sidebar.peek_inside = inside;
            if !inside {
                state.sidebar.link_tick_shown = false;
            } else if state.sidebar.peek_closing {
                state.sidebar.peeking = true;
                state.sidebar.peek_closing = false;
                tx.animated();
            }
            schedule_hide(state, tx);
        });
    if closing {
        let revision = state.sidebar.close_revision;
        area = area.on_motion_settled_tx(revision, move |state: &mut AppState, _, tx| {
            if state.sidebar.peek_closing && state.sidebar.close_revision == revision {
                state.sidebar.peek_closing = false;
                tx.instant();
            }
        });
    }
    let panel = panel.child(body(state, cx, theme, overlays, reduced_motion, false));
    // Behind the panel rather than on it, so docking can fade the frost under a steady tab list.
    let panel = match frost {
        Some(frost) => elaris_ui::el().w_full().h_full().child(frost).child(panel),
        None => panel,
    };
    area.child(panel).child(resize::handle(state, inset))
}

/// Watches the pointer across the whole window, without putting a hit target above page controls,
/// for the collapsed sidebar and, on Linux, the strip that reveals the header.
pub(crate) fn observe_edges(window: El, state: &AppState) -> El {
    let side = state.sidebar.collapsed.then(|| state.sidebar_on_right());
    #[cfg(elaris_ui = "linux")]
    let reveal = state
        .titlebar
        .reveals_on_hover()
        .then(|| header::reveal_height(state));
    #[cfg(not(elaris_ui = "linux"))]
    let reveal = None;
    if side.is_none() && reveal.is_none() {
        return window;
    }
    let top = if state.toolbar_hidden() {
        0.0
    } else {
        header::height(state)
    };
    let window = if side.is_some() {
        window
            // Going out with a button held is a drag, even if the pointer never moves in between.
            .on_any_press(|state: &mut AppState, _, _, tx| {
                state.sidebar.peek_exit = None;
                tx.live_only();
            })
            .on_pointer_exit(|state: &mut AppState, tx| {
                if !leave_window(state, tx) {
                    tx.live_only();
                }
            })
    } else {
        window
    };
    window
        .observes_resize_edges()
        .on_pointer_move_local(move |state: &mut AppState, point, tx| {
            let mut changed = reveal.is_some_and(|height| {
                header::set_top_hover(state, (0.0..height).contains(&point.y), tx)
            });
            if let Some(right) = side {
                let distance = if right { point.w - point.x } else { point.x };
                // Clear of the corners, which resize the window diagonally.
                let from_corner = point.y.min(point.h - point.y);
                let crosses = !point.pressing
                    && point.y >= top
                    && from_corner > theme::SIDEBAR_PEEK_CORNER
                    && distance < from_corner;
                state.sidebar.peek_exit = crosses.then_some(distance);
                changed |= track_pointer(state, Some([point.x, point.y]), tx);
            }
            if !changed {
                tx.live_only();
            }
        })
        .on_hover_change(move |state: &mut AppState, inside, tx| {
            let left = !inside;
            let mut changed = left && reveal.is_some() && header::set_top_hover(state, false, tx);
            if side.is_some() {
                if left {
                    // The pointer went onto something above the window's content.
                    if tx.hovered().is_some() {
                        state.sidebar.peek_exit = None;
                    }
                    changed |= track_pointer(state, None, tx);
                } else {
                    state.sidebar.peek_left_across = false;
                    schedule_hide(state, tx);
                }
            }
            if !changed {
                tx.live_only();
            }
        })
}

/// Floats the collapsed sidebar over the page.
fn float_in(state: &mut AppState, tx: &mut Tx) {
    state.sidebar.peeking = true;
    state.sidebar.collapsing = false;
    state.sidebar.peek_closing = false;
    schedule_hide(state, tx);
    tx.animated();
}

/// Whether the window has a place for the floating sidebar.
fn can_float(state: &AppState) -> bool {
    state.sidebar.collapsed
        && !state.horizontal_tabs()
        && !state.is_mini()
        && state.browser.fullscreen_tab().is_none()
}

/// The pointer left the window. Across the sidebar's own edge, from on the floating sidebar or
/// right by the edge, that floats it in and keeps it. Returns whether the view changes with it.
fn leave_window(state: &mut AppState, tx: &mut Tx) -> bool {
    let shown = state.sidebar.peeking;
    let reach = if shown {
        state.page_inset() + state.sidebar.width
    } else {
        theme::SIDEBAR_PEEK_EXIT
    };
    let crossed = state
        .sidebar
        .peek_exit
        .take()
        .is_some_and(|from| from <= reach);
    if !crossed || !can_float(state) || (!shown && peek_held(state)) {
        return false;
    }
    state.sidebar.peek_pointer = None;
    state.sidebar.peek_left_across = true;
    if shown {
        schedule_hide(state, tx);
    } else {
        float_in(state, tx);
    }
    !shown
}

/// Returns whether the view changes with it.
fn track_pointer(state: &mut AppState, point: Option<[f32; 2]>, tx: &mut Tx) -> bool {
    let near = peek_near(state);
    state.sidebar.peek_pointer = point;
    if point.is_some() {
        state.sidebar.peek_left_across = false;
    }
    if state.sidebar.peek_closing && peek_near(state) {
        state.sidebar.peeking = true;
        state.sidebar.peek_closing = false;
        tx.animated();
        return true;
    }
    schedule_hide(state, tx);
    state.sidebar.peeking && peek_near(state) != near
}

/// The pointer is on the floating sidebar or no more than [`theme::SIDEBAR_PEEK_SLOP`] past it,
/// or past what still shows of one sliding out.
fn peek_near(state: &AppState) -> bool {
    let [left, top, width, _] = if state.sidebar.peek_closing {
        state.sidebar.peek_area_drawn.get()
    } else {
        state.sidebar.peek_area_rect
    };
    let slop = theme::SIDEBAR_PEEK_SLOP - state.page_inset();
    state.sidebar.peek_pointer.is_some_and(|[x, y]| {
        y >= top - theme::SIDEBAR_PEEK_SLOP
            && if state.sidebar_on_right() {
                x >= left - slop
            } else {
                x <= left + width + slop
            }
    })
}

/// How far the native window controls move in to sit on the floating sidebar's header, which
/// holds them while the toolbar is hidden.
pub(crate) fn peek_controls_inset(state: &AppState) -> f32 {
    if floating(state)
        && state.toolbar_hidden()
        && !state.sidebar_on_right()
        && !state.horizontal_tabs()
    {
        state.page_inset()
    } else {
        0.0
    }
}

/// Whether the sidebar floats over the page.
pub(in crate::ui) fn floating(state: &AppState) -> bool {
    state.sidebar.collapsed && state.sidebar.peeking
}

/// The pointer is on the sidebar, docked or floating, which reveals the address field's buttons.
fn pointer_on_sidebar(state: &AppState) -> bool {
    if state.sidebar.collapsed {
        state.sidebar.peeking && (state.sidebar.peek_inside || peek_near(state))
    } else {
        state.sidebar.pointer_inside
    }
}

/// Whether `point` in the window lands on the floating sidebar, so the page under it takes no drop.
pub(in crate::ui) fn covers(state: &AppState, point: [f32; 2]) -> bool {
    let [x, y, width, height] = state.sidebar.peek_area_rect;
    state.sidebar.peeking
        && point[0] >= x
        && point[0] < x + width
        && point[1] >= y
        && point[1] < y + height
}

/// Something the floating sidebar opened, or a tab dragged from it, keeps it over the page.
fn peek_held(state: &AppState) -> bool {
    state.tab_drag.is_dragging()
        || state.renaming_folder.is_some()
        || state.context_menu().is_some()
        || state.folder_style_picker().is_some()
        || state.folder_close_prompt().is_some()
        || state.spaces_ui.menu_open
        || state.spaces_ui.editor.is_some()
        || state.container_editor.is_some()
        || state.feedback.open
        || state.customize.is_some()
        || state.sidebar.overflow_menu_open
        || state.downloads_open
        || state.omnibox.open
        || (state.toolbar_hidden() && address_popover_open(state))
        || state.navigation_menu.is_some()
        || state.reload_menu.is_some()
        || (state.bookmarks.sidebar_menu && super::toolbar::bookmarks_in_sidebar(state))
        || state.renaming_tab.is_some()
}

pub(super) fn address_popover_open(state: &AppState) -> bool {
    #[cfg(elaris_ui = "macos")]
    if permission_prompt::popover::needs_anchor(state) {
        return true;
    }
    state.site_permissions_open
        || matches!(
            state.zoom_menu,
            Some((_, crate::ui::ZoomAnchor::AddressBar))
        )
        || state.address_bookmark_editor_open()
        || state.browser.extension_popup().is_some()
}

/// Keeps the floating sidebar while the pointer is on it or out of the window past its edge, or
/// something holds it, and otherwise gives the pointer a moment to come back.
fn schedule_hide(state: &mut AppState, tx: &mut Tx) {
    if !can_float(state) {
        state.sidebar.peek_left_across = false;
    }
    if !state.sidebar.peeking
        || state.sidebar.peek_inside
        || state.sidebar.peek_left_across
        || peek_near(state)
        || peek_held(state)
    {
        state.sidebar.peek_hide_at = None;
        return;
    }
    if state.sidebar.peek_hide_at.is_none() {
        let due = tx.clock() + theme::SIDEBAR_PEEK_KEEP;
        state.sidebar.peek_hide_at = Some(due);
        tx.wake_at(due);
    }
}

/// Slides the floating sidebar out once the pointer has been gone for long enough with nothing
/// holding it open.
pub(crate) fn settle_peek(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    schedule_hide(state, tx);
    if state.sidebar.peek_hide_at.is_none_or(|at| clock < at) {
        return false;
    }
    state.sidebar.peeking = false;
    state.sidebar.peek_closing = true;
    state.sidebar.close_revision = state.sidebar.close_revision.wrapping_add(1).max(1);
    state.sidebar.peek_hide_at = None;
    tx.animated();
    true
}

/// The sidebar's padding on its left and right: the same on both sides, docked, hovering or
/// closed, and matching the page's inset.
pub(in crate::ui) fn leading_padding(_state: &AppState) -> f32 {
    theme::SIDEBAR_PAGE_PADDING
}

pub(in crate::ui) fn trailing_padding(_state: &AppState) -> f32 {
    theme::SIDEBAR_PAGE_PADDING
}

/// Everything below the header, inset from the sidebar's edges.
fn body(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    overlays: &mut Vec<El>,
    reduced_motion: bool,
    native_controls_glass: bool,
) -> El {
    let mut body = col()
        .key("sidebar-body")
        .keys_scroll("tabs-scroll")
        .w(state.sidebar.width)
        .grow(1.0)
        .min_h(0.0)
        .window_drag()
        .pl(leading_padding(state))
        .pr(trailing_padding(state))
        .pb(theme::VIEWPORT_INSET)
        .gap(theme::SIDEBAR_GAP)
        .on_button(|state: &mut AppState, button, tx| {
            if !state.has_spaces() {
                return false;
            }
            let offset = match button {
                PointerButton::Back => -1,
                PointerButton::Forward => 1,
                _ => return false,
            };
            state.switch_space_beside(offset, tx);
            true
        })
        .on_wheel({
            let width = state.sidebar.width;
            move |state: &mut AppState, wheel, tx| state.space_swipe(&wheel, width, tx)
        })
        // A tab dropped anywhere in the sidebar under the list lands in the list.
        .on_layout_tx(|state: &mut AppState, rect, tx| {
            state.tab_drag.set_sidebar_rect(rect);
            tx.live_only();
        });
    if state.sidebar.peeking || state.sidebar.promoting_peek {
        // Only the floating panel includes the header, so the rows have their own origin.
        body = body
            .matched("sidebar-body")
            .matched_motion(theme::SIDEBAR_TOGGLE);
    }
    body = body.children(spaces::edge(state, theme));
    if !state.toolbar_address_bar() {
        let increased_contrast = cx.system_increased_contrast();
        let launcher = search_launcher(
            state,
            theme,
            reduced_motion,
            (native_controls_glass && !increased_contrast).then_some(&mut *cx),
            overlays,
        )
        .corners(address_corners(state, cx));
        body = body.child(if increased_contrast {
            launcher.fill(theme.opaque_field())
        } else {
            launcher
        });
    } else if state.sidebar.collapsing && state.settings.address_bar == AddressBarPosition::Sidebar
    {
        body = body.child(el().h(theme::FIELD_HEIGHT));
    }
    if let Some(status) = state.status() {
        body = body.child(
            text(status)
                .key("status")
                .font(type_::LABEL)
                .color(theme.text_muted)
                .px(theme::FIELD_PADDING)
                .truncate(),
        );
    }
    let body = body
        .child(tabs::view(state, theme, reduced_motion, overlays))
        .children(super::downloads::strip(state, theme, reduced_motion))
        .children(super::updates::indicator(
            theme,
            reduced_motion,
            &state.update_outline_trim,
        ))
        .children(super::feedback::trigger(state, theme))
        .children(player::view(state, cx, theme));
    let controls = super::toolbar::area_with_glass(
        state,
        theme,
        ToolbarArea::End,
        super::toolbar::Bar::Vertical,
        overlays,
        native_controls_glass.then_some(cx),
    );
    let controls = match controls {
        Some(controls) => super::toolbar::measure(controls, ToolbarArea::End),
        // A taller tab list would clamp its scroll offset before the sidebar slides out.
        None if state.sidebar.collapsing && super::toolbar::holds_row(state, ToolbarArea::End) => {
            el().h(theme::ICON_BUTTON).inert()
        }
        // An intentionally empty toolbar keeps its bottom inset.
        None if state.toolbar().end.is_empty() => {
            return body.pb(theme::VIEWPORT_INSET
                + theme::SIDEBAR_GAP
                + 2.0 * theme::SIDEBAR_FOOT_PADDING);
        }
        None => return body,
    };
    body.child(
        row()
            .key("sidebar-bottom-controls")
            .w_full()
            .px(theme::ICON_BUTTON_INSET)
            .py(theme::SIDEBAR_FOOT_PADDING)
            .center_y()
            .child(controls),
    )
}

/// The address bar's corners. In the window's own corner, atop the docked sidebar, that one follows
/// the curve the desktop cuts there. Where the desktop doesn't tell its radius, all four stay alike.
fn address_corners(state: &AppState, cx: &Cx<AppState>) -> [f32; 4] {
    #[cfg(target_os = "linux")]
    let window = state.compositor.corner_radius();
    #[cfg(not(target_os = "linux"))]
    let window = None::<f32>;
    let mut corners = [theme::FIELD_RADIUS; 4];
    if let Some(window) = window
        && !state.sidebar.collapsed
        && header::yields_to_sidebar(state)
        && !cx.is_maximized()
        && !cx.is_full_screen()
    {
        corners[usize::from(state.sidebar_on_right())] = (window - theme::SIDEBAR_PAGE_PADDING)
            .clamp(theme::FIELD_RADIUS, theme::FIELD_HEIGHT / 2.0);
    }
    corners
}

fn search_launcher(
    state: &AppState,
    theme: &Theme,
    reduced: bool,
    native_glass_cx: Option<&mut Cx<AppState>>,
    overlays: &mut Vec<El>,
) -> El {
    let star = super::bookmarks::star(state, theme, overlays);
    let mut marks = state
        .browser
        .active_tab()
        .map(|tab| permission_prompt::address_indicators(tab, theme))
        .unwrap_or_default();
    marks.extend(super::translate::button(state, theme, overlays));
    marks.extend(header::zoom_indicator(state, theme, overlays));
    search_field(state, theme, reduced, native_glass_cx, marks, star)
}

fn search_field(
    state: &AppState,
    theme: &Theme,
    reduced: bool,
    native_glass_cx: Option<&mut Cx<AppState>>,
    marks: Vec<El>,
    star: Option<El>,
) -> El {
    let address = state
        .browser
        .active_tab()
        .and_then(crate::tab::Tab::display_address);
    let label = address
        .map(crate::omnibox::compact_address)
        .unwrap_or("Search or type a URL".into());
    let title = row_title(
        &label,
        if address.is_some() {
            theme.text
        } else {
            theme.control_muted()
        },
    );
    let launcher = row_button_titled(
        "omnibox-launcher",
        address.is_none().then(|| {
            icon(&icons::SEARCH, theme::ICON)
                .key("search-icon")
                .color(theme.text_muted)
        }),
        &label,
        title,
        theme,
    )
    .token_motion(if reduced {
        elaris_ui::Spring::NONE
    } else {
        theme::OMNIBOX_MOTION
    })
    .h(theme::FIELD_HEIGHT)
    .radius(theme::FIELD_RADIUS)
    .continuous_corners()
    .fill(theme.address_field)
    .hover(theme.hover)
    .label("Search or type a URL")
    .help(address.unwrap_or("Open search and address suggestions"))
    .command_hint(crate::shortcuts::Shortcut::FocusOmnibox)
    .focusable(true)
    .on_press_tx(app::open_from_launcher)
    .children(marks)
    .children(state.browser.active_tab().and_then(|tab| {
        crate::ui::loading_bar::loading_bar(
            "sidebar-address",
            tab,
            theme::FIELD_RADIUS,
            theme,
            reduced,
        )
    }))
    .children(address_actions(
        state,
        theme,
        reduced,
        pointer_on_sidebar(state),
        star,
    ));

    let Some(cx) = native_glass_cx else {
        return launcher;
    };
    let launcher = if theme::window_glass(state) {
        launcher.system_material(SystemMaterial::Glass)
    } else {
        launcher
    };
    theme.native_glass_panel(cx, true, "omnibox-launcher", theme::FIELD_RADIUS, launcher)
}

pub(super) fn address_actions(
    state: &AppState,
    theme: &Theme,
    reduced: bool,
    hovered: bool,
    star: Option<El>,
) -> Option<El> {
    let address = state
        .browser
        .active_tab()
        .and_then(crate::tab::Tab::display_address);
    // Keep the buttons while site controls or the bookmark editor are open, since their popovers
    // are anchored to them.
    let revealed = hovered || address_popover_open(state);
    if state.browser.active_tab().is_none() || !revealed {
        return None;
    }
    let fade = if reduced {
        Transition::none()
    } else {
        Transition::opacity()
    };
    let mut buttons = row()
        .key("omnibox-buttons")
        .center_y()
        .transition(fade)
        .children(star)
        .children(super::toolbar::address_pins(state, theme));
    if let Some(url) = address {
        buttons = buttons.child(copy_link(state, url, theme, reduced));
    }
    Some(buttons.child(site_controls(theme, theme::ICON_BUTTON)))
}

/// Copies the page's address, then morphs its chain into a tick that draws itself on.
pub(super) fn copy_link(state: &AppState, url: &str, theme: &Theme, reduced: bool) -> El {
    let copied = state.sidebar.link_copied_until.is_some();
    // The chain only morphs back from the tick; arriving, it fades in with the other buttons.
    let morph = !reduced && (copied || state.sidebar.link_tick_shown);
    let size = theme::ICON_BUTTON;
    let inset = (size - theme::ICON) / 2.0;
    let glyph = crate::ui::components::controls::confirm_glyph(
        "copy-link",
        &icons::LINK,
        theme::ICON,
        copied,
        theme,
        !morph,
    );
    let glyph = if morph && !copied {
        glyph.enter_delay(theme::COPY_LINK_RETURN_DELAY)
    } else {
        glyph
    };
    let url = url.to_owned();
    crate::ui::components::hover_highlight::attach(
        elaris_ui::el()
            .key("copy-link")
            .size(size, size)
            .radius(theme::ICON_BUTTON_RADIUS)
            .hover(theme.hover)
            .press(theme.press)
            .press_scale(theme::PRESS_SCALE)
            .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
            .role("button")
            .focusable(true)
            .label("Copy link")
            .help(if copied { "Copied" } else { "Copy link" })
            .on_press_tx(move |state: &mut AppState, tx| {
                state.toasts.copy_url(tx, &url);
                haptics::play(Haptic::Tap);
                state.sidebar.link_copied_until = Some(tx.clock() + theme::COPY_LINK_CONFIRM);
                state.sidebar.link_tick_shown = true;
                tx.wake_after(std::time::Duration::from_secs_f64(theme::COPY_LINK_CONFIRM));
                tx.animated();
            })
            .child(glyph.size(theme::ICON, theme::ICON).absolute(inset, inset)),
    )
}

/// Returns the copy-link button to its chain once its tick has shown long enough.
pub(crate) fn settle_copy_link(state: &mut AppState, clock: f64) -> bool {
    match state.sidebar.link_copied_until {
        Some(until) if clock >= until => {
            state.sidebar.link_copied_until = None;
            true
        }
        _ => false,
    }
}

pub(super) fn site_controls(theme: &Theme, size: f32) -> El {
    let button = crate::ui::components::controls::icon_button(
        "site-controls",
        "Site permissions and page information",
        &icons::SITE_CONTROLS,
        size,
        theme,
    )
    .on_press_tx(move |state: &mut AppState, tx| {
        if state.toolbar_address_bar() && state.omnibox.open {
            state.omnibox.close();
            tx.focus(super::viewport::focus_key(&state.browser), false);
        }
        let open = !state.site_permissions_open;
        state.site_permissions_open = open;
        if open {
            state.refresh_private_site_permissions();
            if let Some(id) = state.browser.active_tab().map(|tab| tab.id()) {
                state.browser.check_reader(id);
            }
            #[cfg(elaris_ui = "macos")]
            crate::platform::macos::site_controls::claim(state.window_id);
        }
        state.site_controls_page = crate::site_controls::SiteControlsPage::Main;
    });
    #[cfg(elaris_ui = "macos")]
    let button = button.on_screen_layout(|state: &mut AppState, rect| {
        if state.site_controls_anchor != Some(rect) {
            state.site_controls_anchor = Some(rect);
            crate::engine::wake_all_windows();
        }
    });
    button
}
