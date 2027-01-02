// SPDX-License-Identifier: GPL-3.0-only

use crate::tab::Site;
use elaris_ui::{Key, KeyEvent, Tx};

use super::AppState;
mod poll;
#[cfg(any(test, feature = "ladybird-bridge"))]
use crate::engine::Engine;
use crate::omnibox;
use crate::ui::viewport::focus_key;
use elaris_session::internal::InternalPage;
pub(crate) use poll::poll;
#[cfg(test)]
pub(super) use poll::update_configuration;

/// Connect worker notifications once Rune can schedule a poll.
pub(crate) fn start_workers(state: &mut AppState, waker: elaris_ui::Waker) {
    crate::engine::register_window_waker(state.window_id, waker.clone());
    #[cfg(target_os = "linux")]
    if !elaris_ui::is_headless() {
        crate::platform::linux::appearance::start();
        crate::platform::linux::package_update::start();
    }
    #[cfg(all(feature = "update-preview", debug_assertions))]
    crate::ui::updates::start_preview();
    #[cfg(all(
        target_os = "macos",
        feature = "sparkle",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    if !elaris_ui::is_headless() {
        elaris_updater::sparkle::start(
            env!("ELARIS_BUILD_VERSION"),
            env!("ELARIS_CHANNEL"),
            crate::engine::wake_all_windows,
            state.settings.automatic_update_checks,
            state.settings.automatic_update_downloads,
        );
    }
    #[cfg(all(
        target_os = "linux",
        feature = "linux-updates",
        not(all(feature = "update-preview", debug_assertions))
    ))]
    if !elaris_ui::is_headless() {
        super::linux_updates::start(
            state.settings.automatic_update_checks,
            state.settings.automatic_update_downloads,
        );
    }
    state.images = elaris_ui::ImageCache::new(waker.clone());
    set_worker_wakers(state, waker);
    // Rune's real-time replays call both the headless setup and the native ready hook.
    if std::mem::replace(&mut state.workers_started, true) {
        return;
    }
    state.wake_on_storage_results();
    if !elaris_ui::is_headless() && !state.browser.private && !state.is_mini() {
        state.start_default_browser();
    }
    #[cfg(feature = "ladybird-bridge")]
    if let Some(profile) = &state._profile {
        state.shared.shields.configure(
            profile.lease(),
            &state.settings.content_blocking,
            state.browser.private,
        );
        for (id, services) in &state.represented {
            if *id != profile.id() {
                super::shields::configure(services);
            }
        }
    }
    #[cfg(feature = "ladybird-bridge")]
    start_engine(state);
}

fn set_worker_wakers(state: &mut AppState, waker: elaris_ui::Waker) {
    state.bookmark_import.set_waker(waker.clone());
    state.filter_file_import.set_waker(waker.clone());
    state.feedback.set_waker(waker.clone());
    state.extensions_page.catalog.set_waker(waker.clone());
    state.custom_filter_validation.set_waker(waker);
}

#[test]
fn bookmark_import_completes_in_an_idle_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bookmarks.html");
    std::fs::write(&path, r#"<DL><DT><A HREF="https://docs.rs/">Docs</A></DL>"#).unwrap();
    let mut state = AppState::new(None);
    let (wake, events) = std::sync::mpsc::channel();
    set_worker_wakers(
        &mut state,
        std::sync::Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    state.import_bookmark_file(path, state.window_profile());
    while state.bookmark_import.running.is_some() {
        events
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("import did not wake the window");
        assert!(state.poll_bookmark_import(&mut Tx::default()));
    }
    assert!(!state.bookmark_import.status.as_ref().unwrap().failed);
    assert!(state.bookmarks().find_url("https://docs.rs/").is_some());
}

/// Ladybird starts on its own thread after Rune's first frame.
#[cfg(feature = "ladybird-bridge")]
fn start_engine(state: &mut AppState) {
    let Some(profile_dir) = state.profile_dir.clone() else {
        state.browser.fail(
            state
                .storage_error
                .clone()
                .unwrap_or_else(|| "Cannot locate the browser data folder".to_owned()),
        );
        return;
    };
    crate::startup_perf::mark_once("ladybird_connection_requested");
    match Engine::start_shared(
        crate::engine::wake_for_tab,
        profile_dir,
        state.engine_download_directory(),
        elaris::ladybird::StartupOptions {
            restore_session_cookies: state.restores_default_cookies(),
            global_privacy_control: state.global_privacy_control(),
        },
    ) {
        Ok(engine) if state._profile.is_some() => {
            // Initialize Ladybird alongside the profile workers. No views can open until
            // poll_shields has the first policy for every profile represented here.
            engine.register_extension_window(state.window_id);
            state.shields.starting = Some(engine);
            crate::engine::wake_all_windows();
        }
        Ok(engine) => connect_engine(state, engine),
        Err(error) => state.browser.fail(error),
    }
}

#[cfg(any(test, feature = "ladybird-bridge"))]
pub(super) fn connect_engine(state: &mut AppState, engine: Engine) {
    let owner = state.engine_owner();
    let lease = state._profile.as_ref().map(|profile| profile.lease());
    let engine = engine.owned_by(owner).leased_by(lease);
    state.with_shared_preferences(|state| {
        state.sync_extension_access();
        let pending = state.send_all_preferences(&engine);
        state
            .browser
            .connect_with_pending_profiles(engine, &pending);
        crate::startup_perf::mark_once("browser_connected_to_engine");
        state.sync_engine_spare_renderer();
    });
}

/// Headless tooling has no native `on_ready`, so connect workers during Rune's setup callback.
pub(crate) fn setup_headless(state: &mut AppState, waker: elaris_ui::Waker) {
    if elaris_ui::is_headless() {
        start_workers(state, waker);
    }
}

/// A query was submitted from the focused omnibox.
pub(crate) fn submit_omnibox(state: &mut AppState, tx: &mut Tx) {
    if !state.omnibox.open || !state.omnibox.armed() {
        return;
    }
    let suggestions = state.suggestions();
    if let Some(suggestion) = suggestions.get(state.omnibox.selected).cloned() {
        state.choose_suggestion(suggestion, tx);
    } else if !matches!(
        state.omnibox.scope,
        omnibox::Scope::Commands | omnibox::Scope::Engine | omnibox::Scope::Bookmarks
    ) {
        state.submit_omnibox();
        if state.address_error.is_none() {
            state.omnibox.close();
            state.focus_after_navigation(tx);
        }
    }
}

/// The sidebar launcher edits the current address.
pub(crate) fn open_from_launcher(state: &mut AppState, tx: &mut Tx) {
    state.open_omnibox(omnibox::Mode::Current);
    tx.focus("omnibox-input", false);
}

/// Only the vertical layout can defer creating a native tab until the user submits a URL.
pub(crate) fn open_new_tab_omnibox(state: &mut AppState, tx: &mut Tx) {
    if state.mini {
        return;
    }
    // The omnibox reuses a blank tab on screen, which may have been opened with other containers.
    let foreign_blank = state.browser.active_tab().is_some_and(|tab| {
        tab.url == InternalPage::NewTab.address() && state.browser.differs_from_space(tab)
    });
    if foreign_blank || !state.defers_new_tab() {
        new_tab(state, tx);
        return;
    }
    state.open_omnibox(omnibox::Mode::New);
    tx.focus("omnibox-input", false);
}

pub(crate) fn search_bookmarks(state: &mut AppState, tx: &mut Tx) {
    tx.animated();
    state.open_bookmark_search();
    tx.focus("omnibox-input", false);
}

/// Opens the configured New Tab page, browsing with the profile of the space on screen.
pub(crate) fn new_tab(state: &mut AppState, tx: &mut Tx) {
    new_tab_as(state, None, tx);
}

/// A secondary press offers containers and destinations in regular windows.
pub(crate) fn open_new_tab_menu(state: &mut AppState, point: elaris_ui::PointerPress, _: &mut Tx) {
    if state.settings.containers_enabled && state.has_spaces() {
        state.open_new_tab_menu(point);
    } else {
        state.open_context_menu(None, point);
    }
}

/// Opens a New Tab with the chosen container, defaulting to the active Space’s.
pub(super) fn new_tab_as(state: &mut AppState, site: Option<Site>, tx: &mut Tx) {
    if state.mini {
        return;
    }
    if state.cancel_tab_drag() {
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    let address = InternalPage::NewTab.address();
    let opened = match site {
        Some(site) => state.open_tab_in_front_as(address, site),
        None => state.open_tab_in_front(address),
    };
    if let Err(error) = opened {
        state.address_error = Some(error.to_string());
        return;
    }
    tx.animated();
    focus_opened_tab(state, tx);
}

/// Gives a tab just brought to the front focus. A New Tab carries the omnibox with it, so it shows
/// in this very call.
pub(crate) fn focus_opened_tab(state: &mut AppState, tx: &mut Tx) {
    state.sync_omnibox_tab();
    if state.omnibox.open {
        tx.focus("omnibox-input", false);
    } else {
        tx.focus(focus_key(&state.browser), false);
    }
}

/// Opens the existing settings tab, or creates it once, and returns focus to the native page.
pub(crate) fn open_settings(state: &mut AppState, tx: &mut Tx) {
    state.dismiss_find();
    state.omnibox.close();
    state.address_error = None;
    let tab = state.settings_tab();
    state.activate_internal_tab(tab, tx);
    tx.focus(focus_key(&state.browser), false);
}

pub(crate) fn open_history(state: &mut AppState, tx: &mut Tx) {
    state.dismiss_find();
    state.omnibox.close();
    // A history tab moved here from another profile keeps showing that profile's history.
    let profile = state.browser.active_profile();
    let tab = state
        .active_history_tab()
        .filter(|tab| {
            state
                .browser
                .tab(*tab)
                .is_some_and(|tab| tab.profile() == profile)
        })
        .or_else(|| {
            state
                .browser
                .internal_tab_of(InternalPage::History, profile)
        })
        .unwrap_or_else(|| {
            state
                .browser
                .open_tab_as(InternalPage::History.address(), profile)
                .expect("valid built-in History route")
        });
    state.activate_internal_tab(tab, tx);
    state.bind_history_page();
    state.scroll_history_to_top(tx);
    tx.focus(crate::ui::HISTORY_SEARCH, false);
}

pub(crate) fn open_privacy_notice(state: &mut AppState, tx: &mut Tx) {
    state.dismiss_find();
    state.omnibox.close();
    let tab = state
        .browser
        .internal_tab(InternalPage::Privacy)
        .unwrap_or_else(|| {
            state
                .browser
                .open_tab(InternalPage::Privacy.address())
                .expect("valid built-in Privacy route")
        });
    state.activate_internal_tab(tab, tx);
    tx.focus(focus_key(&state.browser), false);
}

/// Runs after each edit to the omnibox's text.
pub(crate) fn omnibox_input_change(state: &mut AppState, tx: &mut Tx) {
    tx.instant();
    state.omnibox.selected = 0;
    state.omnibox.selection_moved = false;
    tx.scroll_to_instant(crate::ui::OMNIBOX_RESULTS, 0.0, 0.0);
    state.omnibox_edited();
    if !state.inline_omnibox() && state.omnibox_list_shrinks() {
        tx.animated();
    }
    state.request_history_search();
}

/// Keyboard input the omnibox uses before the text editor handles it.
pub(crate) fn omnibox_input_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::ui::tab_switcher::cycle_key(state, event, tx) {
        return true;
    }
    state.omnibox.settle_completion();
    let plain = event.mods == Default::default();
    match &event.key {
        // Escape first gives up the search engine, keeping the text, then closes.
        Key::Escape if state.omnibox.scope == omnibox::Scope::Engine => {
            state.leave_omnibox_scope(tx);
            true
        }
        Key::Escape => {
            state.omnibox.close();
            tx.focus(focus_key(&state.browser), false);
            true
        }
        // Tab, → and End accept an inline completion as typed.
        Key::Tab | Key::Right | Key::End if plain && state.omnibox.accept_completion() => {
            state.request_history_search();
            tx.animated();
            true
        }
        // Tab switches between searching everything and searching bookmarks.
        Key::Tab if plain => {
            state.set_omnibox_scope(state.omnibox.scope.toggled(), tx);
            true
        }
        // Deleting past the start of an empty query leaves its scope. An engine is left from the
        // start of any query, since its keyword comes back before it.
        Key::Backspace
            if state.omnibox.scope != omnibox::Scope::All
                && (state.omnibox.input.text.is_empty()
                    || (state.omnibox.scope == omnibox::Scope::Engine
                        && state.omnibox.input.range() == (0, 0))) =>
        {
            state.leave_omnibox_scope(tx);
            true
        }
        Key::Up | Key::Down => {
            let count = state.suggestions().len();
            let direction = if event.key == Key::Up { -1 } else { 1 };
            state.omnibox.move_selection(count, direction);
            if count > 0 {
                tx.scroll_into_view(format!("omnibox-result-{}", state.omnibox.selected));
            }
            true
        }
        Key::Backspace | Key::Delete if state.omnibox.query().trim().is_empty() => {
            let Some(crate::omnibox::Suggestion {
                section: crate::omnibox::Section::Recent,
                action: crate::omnibox::Action::VisitRecent(url),
                ..
            }) = state.suggestions().get(state.omnibox.selected).cloned()
            else {
                return false;
            };
            state.remove_history_address(url);
            state.suggestion_cache.borrow_mut().take();
            state.omnibox.move_selection(state.suggestions().len(), 0);
            tx.animated();
            true
        }
        _ => false,
    }
}

pub(crate) fn on_window_focus(state: &mut AppState, focused: bool, tx: &mut Tx) {
    if focused
        && state.workers_started
        && !elaris_ui::is_headless()
        && !state.browser.private
        && !state.is_mini()
    {
        state.refresh_default_browser();
    }
    #[cfg(target_os = "linux")]
    if focused {
        crate::platform::linux::package_update::nudge();
    }
    #[cfg(target_os = "macos")]
    crate::platform::macos::menu::set_active_window(state.window_id, focused);
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if state.browser.window_focused() != focused
        && !state.reduced_motion()
        && crate::ui::theme::window_glass_requested(state)
    {
        tx.animated();
    }
    if focused && !state.browser.window_focused() {
        state.omnibox.refresh_copied_link();
    }
    state.browser.set_window_focus(focused);
    state.follow_keybindings();
    state.poll_idle(tx);
    if !focused {
        #[cfg(elaris_ui = "macos")]
        if let Some(setup) = &mut state.setup
            && setup.launch.as_ref().is_some_and(|launch| launch.showing())
        {
            setup.launch = None;
            if setup.intro() {
                setup.progress = 1.;
            }
        }
        // The window can return before Rune delivers the queued focus loss to the page.
        state.cancel_pending_key_menu(tx);
        if !state.native_menus.tracking(state.open_dropdown) {
            state.dismiss_context_menu();
            state.dismiss_page_menus();
            state.open_dropdown = None;
            state.spaces_ui.menu_open = false;
            state.space_actions_menu = None;
            state.bookmarks.close_bar_menus();
            state.bookmarks.row_menu = None;
            #[cfg(not(elaris_ui = "macos"))]
            {
                state.site_permissions_open = false;
            }
        }
        state.spaces_ui.cancel_swipe();
        crate::ui::dismiss_tab_preview(state);
        crate::ui::tab_switcher::finish(state, None, tx);
    }
    #[cfg(target_os = "macos")]
    let deactivated = !focused && !crate::platform::macos::window::application_active();
    #[cfg(not(target_os = "macos"))]
    let deactivated = false;
    #[cfg(target_os = "linux")]
    // Focus can move between the compositor's drop and the receiving
    // window's first poll. Only an outstanding hover is aborted by blur.
    if super::cross_window_drag::wayland::active(state.window_id)
        || super::cross_window_drag::release_pending(state.window_id)
    {
        return;
    }
    if deactivated {
        cancel_deactivated_drag(state, tx);
    } else if !focused && state.cancel_tab_drag() {
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
}

pub(super) fn cancel_deactivated_drag(state: &mut AppState, tx: &mut Tx) -> bool {
    let changed =
        super::detach::cancel(state) | state.cancel_tab_transfer() | state.cancel_tab_drag();
    if changed {
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    changed
}

pub(crate) fn shut_down(state: &mut AppState, _: &mut Tx) {
    state.close_extension_window();
    state.filter_file_import.cancel();
    #[cfg(target_os = "macos")]
    crate::platform::macos::drag_overlay::hide(state.window_id);
    super::detach::closing(state);
    super::cross_window_drag::clear(state.window_id);
    state.closing_tab_transfer();
    super::unregister_window(state.window_id);
    crate::engine::unregister_window_waker(state.window_id);
    for storage in state
        .represented
        .values()
        .map(|services| services.storage())
    {
        storage.history().forget_window(state.window_id);
    }
    if let Some(storage) = &state.storage {
        storage.history().forget_window(state.window_id);
    }
    #[cfg(target_os = "macos")]
    crate::platform::macos::menu::unregister_window(state.window_id);
    state.flush_bookmark_details();
    state.finish_bookmark_saves();
    state.persist_session();
    for storage in closing_stores(state) {
        let Err(error) = storage.flush_on_close() else {
            continue;
        };
        elaris_core::log::error!("lifecycle", "cannot flush storage on close: {error}");
        #[cfg(all(target_os = "linux", feature = "linux-updates"))]
        super::linux_updates::cancel_install();
        #[cfg(target_os = "linux")]
        crate::platform::linux::package_update::storage_failed();
    }
}

/// Each store this window can have queued writes in, once: the active profile's, the one its session
/// is saved in and those of its other open profiles.
pub(super) fn closing_stores(state: &AppState) -> Vec<std::sync::Arc<crate::storage::Storage>> {
    let others = state
        .represented
        .values()
        .map(|services| std::sync::Arc::clone(services.storage()));
    let mut stores: Vec<std::sync::Arc<crate::storage::Storage>> = Vec::new();
    for store in state
        .storage
        .clone()
        .into_iter()
        .chain(state.session_storage())
        .chain(others)
    {
        if !stores
            .iter()
            .any(|kept| std::sync::Arc::ptr_eq(kept, &store))
        {
            stores.push(store);
        }
    }
    stores
}

/// Reopen an existing queued window, or create a fresh one after the final window was closed.
pub(crate) fn on_reopen(_: &mut AppState, has_visible_windows: bool, _: &mut Tx) -> bool {
    if has_visible_windows {
        return false;
    }
    // A deliberately closed final macOS window was removed from the window registry. Create a
    // fresh Rune window on Dock activation; Rune then skips reopening its retained closed host.
    super::reopen_or_create_window();
    true
}

/// Saves the browser before Rune hides the last window but keeps the app available to reopen.
pub(crate) fn window_closed(state: &mut AppState, _: &mut Tx) {
    if state.window_was_closed || elaris_ui::quitting() {
        return;
    }
    state.close_extension_window();
    state.filter_file_import.cancel();
    #[cfg(elaris_ui = "macos")]
    if let Some(setup) = &mut state.setup {
        setup.launch = None;
    }
    #[cfg(target_os = "macos")]
    crate::platform::macos::drag_overlay::hide(state.window_id);
    super::detach::closing(state);
    super::cross_window_drag::clear(state.window_id);
    state.closing_tab_transfer();
    super::unregister_window(state.window_id);
    crate::engine::unregister_window_waker(state.window_id);
    let last_private =
        state.browser.private && super::private_windows_of(state.engine_owner().profile) == 0;
    if last_private {
        // Another profile's private windows keep theirs.
        state.shared.shields.clear_private();
        state.browser.forget_private_downloads();
    }
    for storage in state
        .represented
        .values()
        .map(|services| services.storage())
    {
        storage.history().forget_window(state.window_id);
    }
    if let Some(storage) = &state.storage {
        storage.history().forget_window(state.window_id);
    }
    #[cfg(target_os = "macos")]
    crate::platform::macos::menu::unregister_window(state.window_id);
    state.keep_import_tabs_on_close();
    state.persist_session();
    state.flush_bookmark_details();
    state.browser.close_window_views();
    if last_private {
        // The engine keeps the last policy it was sent, private filters and pauses included.
        state.send_shields_policy();
    }
    if !state.pending_detach
        && !state.merged_away
        && !state.mini
        && !state.browser.private
        && let Some(storage) = state.session_storage()
    {
        let shared = state.session_shared();
        if super::open_ordinary_windows() == 0 {
            super::save_closed_final_session(&shared, state.window_id, &storage);
        } else {
            super::remove_window_session(&shared, state.window_id, &storage);
        }
    }
    state.window_was_closed = true;
    for storage in closing_stores(state) {
        let Err(error) = storage.queue_close_flush() else {
            continue;
        };
        elaris_core::log::error!("lifecycle", "cannot queue the close flush: {error}");
    }
}
