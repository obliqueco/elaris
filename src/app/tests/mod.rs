// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Takes a container's ownership marker, so its storage can no longer be verified or opened.
pub(super) fn damage_container(
    lease: &elaris_core::profiles::ProfileLease,
    id: elaris_core::context::ContainerId,
) {
    let roots = lease.in_container(id).unwrap().native_roots(id).unwrap();
    let marker = roots
        .unwrap()
        .data
        .ancestors()
        .map(|folder| folder.join(".elaris-profile-owner"))
        .find(|marker| marker.exists())
        .unwrap();
    std::fs::remove_file(marker).unwrap();
    assert!(lease.in_container(id).is_err());
}

pub(super) fn active_url(state: &AppState) -> &str {
    &state.browser.active_tab().unwrap().url
}

fn start_element_picker(window: &mut elaris_ui::Runtime<AppState>) -> crate::tab::TabId {
    use crate::engine::TabUpdate;

    let id = window.state.browser.active_tab().unwrap().id();
    window.update(|state, tx| {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.update(TabUpdate::NavigationCommitted(tab.url.clone()));
        tab.update(TabUpdate::Loading(false));
        state.start_shields_picker(tx);
    });
    window.frame(0.016);
    assert!(window.state.picking_element(id));
    id
}

fn settle(runtime: &mut elaris_ui::Runtime<AppState>) {
    runtime.frame(0.0);
    runtime.frame(1.0);
    runtime.frame(0.0);
}

/// Serializes tests that read or write the process-wide session registry. Hold the guard for the
/// whole test: it resets the registry on entry and again on drop, even after a panic.
pub(crate) fn session_registry_guard() -> SessionRegistryGuard {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let lock = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::profiles::ProfileShared::reset_test_windows();
    SessionRegistryGuard { _lock: lock }
}

pub(crate) struct SessionRegistryGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for SessionRegistryGuard {
    fn drop(&mut self) {
        crate::profiles::ProfileShared::reset_test_windows();
    }
}

mod accessibility;
pub(super) mod bookmarks;
mod chrome;
mod compact_layout;
mod containers;
mod customize;
mod extensions;
mod file_drop;
mod find;
mod folder_close;
mod folder_motion;
mod folder_states;
mod folders;
mod fullscreen;
mod history;
mod history_swipe;
mod horizontal_folders;
mod horizontal_split_drag;
mod horizontal_tabs;
mod layers;
mod memory_saver;
mod new_tab_profiles;
mod omnibox;
mod omnibox_cache;
mod omnibox_focus_regressions;
mod omnibox_keywords;
mod omnibox_motion;
mod page_input;
mod page_keys;
mod page_menu;
mod page_paste;
mod page_undo;
mod pages;
mod passkey_sheet;
mod passkey_shots;
mod passport;
mod pinned_tabs;
mod pointer_lock;
mod profiles;
mod quit_shortcut;
mod resting_pointer;
mod screen_costs;
mod scroll_copies;
mod selection_drag;
mod session;
mod settings;
mod settings_isolation;
mod settings_shots;
mod shot_diff;
mod sidebar;
mod site_controls;
mod space_delete;
mod space_swipe;
mod split_drag_card;
mod split_marker;
mod split_view;
mod startup;
mod tab_rename;
mod tab_rescue;
mod tabs;
mod task_manager;
mod themes;
mod toolbar;
mod ui_crash_regressions;
mod wide_font;
