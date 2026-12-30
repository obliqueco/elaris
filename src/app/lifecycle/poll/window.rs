// SPDX-License-Identifier: GPL-3.0-only

use crate::app::AppState;
use crate::tab::TabSection;
use elaris_ui::Tx;

pub(super) fn poll_idle(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let idle_changed = state.poll_idle(tx) | crate::ui::viewport::poll_handle(state, clock, tx);
    #[cfg(any(
        all(feature = "update-preview", debug_assertions),
        all(target_os = "linux", feature = "linux-updates"),
        all(target_os = "macos", feature = "sparkle")
    ))]
    let idle_changed = idle_changed | {
        let revision = crate::ui::updates::revision();
        let changed = state.update_revision != revision;
        if changed {
            state.update_revision = revision;
            crate::ui::updates::sync_outline(&state.update_outline_trim);
            #[cfg(all(
                target_os = "macos",
                feature = "sparkle",
                not(all(feature = "update-preview", debug_assertions))
            ))]
            elaris_updater::sparkle::install(true);
            #[cfg(all(
                target_os = "linux",
                feature = "linux-updates",
                not(all(feature = "update-preview", debug_assertions))
            ))]
            if crate::app::linux_updates::request_restart() && state.update_can_restart(tx) {
                crate::app::quit::begin(crate::app::quit::Action::Restart, None);
            }
            tx.animated();
        }
        changed
    };
    idle_changed
}

pub(super) fn poll_interactions(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut changed = false;
    #[cfg(target_os = "macos")]
    {
        changed |= crate::app::transfer::in_progress()
            && !crate::platform::macos::window::application_active()
            && super::super::cancel_deactivated_drag(state, tx);
    }
    // Before a released drag from another window picks its target.
    if state.browser.section_root(TabSection::Pinned).is_empty() {
        state
            .tab_drag
            .forget_empty_pinned(state.browser.shown_tabs());
    }
    crate::ui::measure_row(state);
    state.tab_drag.sync_membership(&state.browser);
    if state
        .renaming_tab
        .is_some_and(|tab| state.browser.tab(tab).is_none())
    {
        state.cancel_tab_rename();
    }
    changed |= crate::app::cross_window_drag::poll(state, tx);
    changed |= state.advance_tab_transfer(tx);
    #[cfg(target_os = "macos")]
    {
        changed |= crate::platform::macos::drag_overlay::poll(state, tx);
    }
    #[cfg(elaris_ui = "macos")]
    {
        changed |= crate::platform::macos::customize::poll(state);
        changed |= crate::platform::macos::folder_style::poll(state);
        changed |= crate::platform::macos::space_icons::poll(state);
        changed |= crate::platform::macos::site_controls::poll(state, tx);
    }
    crate::app::detach::poll(state, tx);
    changed
}

pub(super) fn settle_chrome(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = crate::ui::settle_sidebar(state, tx);
    changed |= crate::ui::settle_copy_link(state, clock);
    #[cfg(not(target_os = "linux"))]
    {
        changed |= state.sync_font(tx);
    }
    changed |= crate::ui::settle_site_action(state, clock);
    changed |= crate::ui::spaces::icon_picker::settle(state, clock, tx);
    changed |= state.settle_settings_highlight(clock, tx);
    changed |= crate::ui::press_ripple::advance(state, clock, tx);
    let zoom_chip_settled = crate::ui::settle_zoom_chip(state, clock);
    changed |= crate::ui::components::animated_icon::settle(state, clock, tx);
    let toast_settled = state.toasts.settle(clock);
    if toast_settled {
        tx.animated();
    }
    let zoom_chip_shown = match state.browser.take_zoom_changed() {
        Some(id) => {
            state.zoom_chip = Some((id, clock + crate::ui::theme::ZOOM_CHIP_SECONDS));
            tx.wake_after(std::time::Duration::from_secs_f64(
                crate::ui::theme::ZOOM_CHIP_SECONDS,
            ));
            true
        }
        None => false,
    };
    // A poll commit mounts and unmounts at once unless asked: the chip's enter and exit need this.
    if zoom_chip_settled || zoom_chip_shown {
        tx.animated();
    }
    changed || toast_settled || zoom_chip_settled || zoom_chip_shown
}

pub(super) fn sync_fullscreen(
    state: &mut AppState,
    clock: f64,
    tx: &mut Tx,
    fullscreen_changed: bool,
    page_key: &'static str,
    refocusing: bool,
) -> bool {
    let new_page_key = crate::ui::viewport::page_focus_key(&state.browser);
    if fullscreen_changed && page_key != new_page_key {
        // A split's active page moves to the only pane and back.
        if refocusing {
            tx.focus_when_shown(new_page_key, false);
        } else if tx.focused() == Some(page_key) {
            tx.return_focus(new_page_key, false);
        }
    }
    let wants_fullscreen = state
        .browser
        .active_tab()
        .is_some_and(crate::tab::Tab::wants_fullscreen);
    let window_change = state.fullscreen.update_page(wants_fullscreen);
    if let Some(fullscreen) = window_change {
        tx.set_full_screen(fullscreen);
    }
    if cfg!(target_os = "linux") && (window_change.is_some() || fullscreen_changed) {
        // The page area has its old size until the window lays out anew. A compositor may decline
        // the request or keep the same window size.
        let timeout = std::time::Duration::from_millis(50);
        state
            .browser
            .defer_fullscreen_resize(clock + timeout.as_secs_f64());
        tx.wake_after(timeout);
    }
    #[cfg(target_os = "linux")]
    state.browser.answer_fullscreen_resize();
    wants_fullscreen
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn poll_backdrop(
    state: &mut AppState,
    clock: f64,
    tx: &mut Tx,
    page_fullscreen: bool,
) -> bool {
    use elaris_ui::WindowBackdrop;
    #[cfg(target_os = "linux")]
    let (changed, supported, material) = (
        state.compositor.poll(),
        !state.compositor.blur_disabled(),
        WindowBackdrop::Blur,
    );
    #[cfg(target_os = "windows")]
    let (changed, supported, material) = (false, true, WindowBackdrop::Acrylic);

    let enabled = supported && !page_fullscreen && crate::ui::theme::window_glass_requested(state);
    let focused = state.browser.window_focused();
    // Keep the material behind the fading fill until the window is fully opaque.
    if enabled && !focused && !state.reduced_motion() && state.requested_backdrop == Some(material)
    {
        let delay = f64::from(crate::ui::theme::WINDOW_FOCUS_FADE);
        let release = *state.backdrop_release_at.get_or_insert(clock + delay);
        if clock < release {
            tx.wake_after(std::time::Duration::from_secs_f64(release - clock));
            return changed;
        }
    }
    state.backdrop_release_at = None;
    let backdrop = if enabled && focused {
        material
    } else {
        WindowBackdrop::None
    };
    if state.requested_backdrop != Some(backdrop) {
        tx.set_window_backdrop(backdrop);
        state.requested_backdrop = Some(backdrop);
    }
    changed
}

pub(super) fn sync_hosted_pages(
    state: &mut AppState,
    page_fullscreen: bool,
    wants_fullscreen: bool,
) {
    // A page leaving fullscreen goes back to the window's own drawing while it still looks the same.
    let can_host = !crate::ui::theme::window_glass(state) || (page_fullscreen && wants_fullscreen);
    let hosted_pages_allowed = if cfg!(target_os = "linux") {
        can_host
    } else {
        cfg!(target_os = "macos") || (!state.settings.rune_compositor && can_host)
    };
    state.browser.set_hosted_pages_allowed(hosted_pages_allowed);
}

pub(super) fn sync_wake_lock(state: &AppState, tx: &mut Tx) {
    let holds_lock = |id| {
        state
            .browser
            .tab(id)
            .is_some_and(|tab| tab.screen_wake_lock)
    };
    tx.set_keep_awake(
        state.browser.selection.active().is_some_and(holds_lock)
            || state
                .browser
                .displayed_split()
                .is_some_and(|split| split.panes().iter().flatten().copied().any(holds_lock)),
    );
}
