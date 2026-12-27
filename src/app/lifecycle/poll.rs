// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::Tx;

use super::super::{APP_NAME, AppState};
use crate::tab::{Tab, TabId, TabSection};
use elaris_session::internal::InternalPage;

/// Rune's per-frame hook: forwards UI changes to the browser and shows what it reported.
pub(crate) fn poll(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    if state.poll_profile_switch(tx) {
        return true;
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if super::super::termination::take_request() {
        // A SIGTERM quits as the Quit command does, so the session is saved first.
        tx.quit();
    }
    state.follow_space_profile();
    state.report_incomplete_quit_cleanup(tx);
    state.offer_session_recovery(tx);
    let profile_deleted = state.poll_profile_deletion(tx);
    let startup_data_changed = state.poll_startup_data();
    let filter_file_import_changed = state.poll_filter_file_import(tx);
    let bookmark_import_changed = state.poll_bookmark_import(tx);
    let default_browser_changed = state.poll_default_browser();
    let feedback_changed = state.feedback.poll();
    state.browser.sync_pointer_lock(clock, tx);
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
            if super::super::linux_updates::request_restart() && state.update_can_restart(tx) {
                super::super::linux_updates::preflight_restart();
            }
            tx.animated();
        }
        changed
    };
    #[cfg(target_os = "macos")]
    let deactivated_drag = super::super::transfer::in_progress()
        && !crate::platform::macos::window::application_active()
        && super::cancel_deactivated_drag(state, tx);
    #[cfg(not(target_os = "macos"))]
    let deactivated_drag = false;
    // Before a released drag from another window picks its target.
    if state.browser.section_root(TabSection::Pinned).is_empty() {
        state
            .tab_drag
            .forget_empty_pinned(state.browser.shown_tabs());
    }
    state.tab_drag.sync_membership(&state.browser);
    if state
        .renaming_tab
        .is_some_and(|tab| state.browser.tab(tab).is_none())
    {
        state.cancel_tab_rename();
    }
    let incoming_drag = super::super::cross_window_drag::poll(state, tx);
    let transferred = state.advance_tab_transfer(tx);
    #[cfg(target_os = "macos")]
    let native_preview_changed = crate::platform::macos::drag_overlay::poll(state, tx);
    #[cfg(not(target_os = "macos"))]
    let native_preview_changed = false;
    #[cfg(elaris_ui = "macos")]
    let customize_changed = crate::platform::macos::customize::poll(state)
        | crate::platform::macos::folder_style::poll(state)
        | crate::platform::macos::site_controls::poll(state, tx);
    #[cfg(not(elaris_ui = "macos"))]
    let customize_changed = false;
    super::super::detach::poll(state, tx);
    let page_key = crate::ui::viewport::page_focus_key(&state.browser);
    let focused = tx.focused() == Some(page_key);
    let focus_changed = state.browser.set_viewport_focus(focused);
    // A press on plain chrome clears focus; keys go back to the page unless something else took it.
    let refocusing = focus_changed && tx.focused().is_none();
    if refocusing {
        tx.focus_when_shown(page_key, false);
    }
    // Before this frame's page updates, so a load that starts now is drawn empty once first.
    let load_released = state.browser.release_load_progress();
    let settling = crate::ui::settle_sidebar(state, tx);
    let link_copy_settled = crate::ui::settle_copy_link(state, clock);
    #[cfg(not(target_os = "linux"))]
    let font_changed = state.sync_font(tx);
    let peek_settled = crate::ui::settle_sidebar_peek(state, clock, tx);
    let site_action_settled = crate::ui::settle_site_action(state, clock);
    let highlight_settled = state.settle_settings_highlight(clock, tx);
    let press_ripple_advanced = crate::ui::press_ripple::advance(state, clock, tx);
    let zoom_chip_settled = crate::ui::settle_zoom_chip(state, clock);
    let animated_icons_settled = crate::ui::components::animated_icon::settle(state, clock, tx);
    let cpu_notice = !state.cpu_notice_shown && crate::engine::cpu_fallback();
    if cpu_notice {
        state.cpu_notice_shown = true;
        state.toasts.show(
            tx,
            crate::toast::Toast::new("GPU unavailable. Using CPU rendering")
                .icon(&crate::ui::icons::INFO)
                .detail("Scrolling and animations may be slower.")
                .persistent(),
        );
    }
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
    let previous_peek = state.browser.peek.as_ref().map(|peek| peek.page.id());
    let tab_count = state.browser.tabs().len();
    let previous_fullscreen = state.browser.fullscreen_tab().is_some();
    state.browser.expire_fullscreen_resize(clock);
    // A restarted engine starts from nothing, so it takes the settings before its pages open.
    let restarted = state.browser.notice_restart();
    #[cfg(feature = "ladybird-bridge")]
    if restarted {
        state.set_up_restarted_engine();
    }
    let mut polled = state.browser.poll_noticed();
    // A prepared foreground link can activate its opener's space inside poll.
    state.follow_space_profile();
    polled.changed |= state.poll_extension_windows(restarted, tx);
    if state.finish_pending_new_tab() {
        state.omnibox.close();
        state.focus_after_navigation(tx);
        polled.changed = true;
    }
    polled.changed |= state.return_to_link_source();
    polled.changed |= state.poll_shields_picker(&polled, tx);
    let content_blocking_changed = state.poll_content_blocker_results(&polled, tx);
    let mini_changed = super::super::mini::poll(state, tx);
    open_popups(state, &mut polled);
    if let Some(tab) = polled.activate
        && state.browser.tab(tab).is_some()
    {
        state.browser.dismiss_peek();
        state.activate(tab);
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(window) = crate::app::native_window(state.window_id) {
            window.focus();
        }
        polled.changed = true;
    }
    for tab in std::mem::take(&mut state.sidebar.pending_background_rows) {
        if state.browser.tab(tab).is_some()
            && state.browser.selection.active() != Some(tab)
            && !state.tab_drag.row_in_view(tab)
        {
            state
                .toasts
                .show(tx, crate::toast::Toast::background_tab(tab));
            polled.changed = true;
        }
    }
    for &tab in &polled.background_tabs {
        if state.sidebar.collapsed || state.is_mini() || state.browser.fullscreen_tab().is_some() {
            state
                .toasts
                .show(tx, crate::toast::Toast::background_tab(tab));
        } else {
            state.sidebar.pending_background_rows.push(tab);
            tx.wake_after(std::time::Duration::ZERO);
        }
    }
    present_screenshots(state, &polled, tx);
    if !polled.downloads_changed.is_empty() && state.downloads_open {
        crate::ui::reconcile_downloads_panel(state, tx);
    }
    recover_from_crashes(state, &mut polled, tx);
    let shelf_settled = crate::ui::settle_downloads_shelf(state, clock, tx);
    state.poll_tab_close(&polled, tx);
    polled.changed |= state.poll_archive(tx);
    let page_fullscreen = state.browser.fullscreen_tab().is_some();
    let new_page_key = crate::ui::viewport::page_focus_key(&state.browser);
    if previous_fullscreen != page_fullscreen && page_key != new_page_key {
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
    if cfg!(target_os = "linux")
        && (window_change.is_some() || previous_fullscreen != page_fullscreen)
    {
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
    crate::ui::form_picker::poll(state, &mut polled, tx);
    state.poll_download_prompts(&mut polled, tx);
    let peek_changed = update_peek(state, previous_peek, clock, tx);
    close_site_controls_after_navigation(state, &polled);
    let page_menu_closed = close_page_menu_after_navigation(state, &polled, tx);
    let page_ui_closed = state.sync_page_ui() || page_menu_closed;
    if page_ui_closed {
        // The native site controls popover was polled above, and closes on the next poll.
        tx.wake_after(std::time::Duration::ZERO);
    }

    let context_menu_changed = crate::ui::components::menu::poll_highlight(state, tx);
    let context_menu_open =
        state.context_menu().is_some() || state.page_menu.open() || state.reload_menu.is_some();
    crate::ui::components::menu::present_native(state, tx, context_menu_open);
    let switcher_changed = crate::ui::tab_switcher::reconcile(state, tx);
    state.sync_find_tab();
    state.sync_downloads_filter();
    state.sync_omnibox_tab();
    update_find_selection(state, &polled);
    let folders_opened = state
        .browser
        .set_open_folders_on_peek(state.horizontal_tabs());
    if folders_opened {
        tx.animated();
    }
    state.follow_space_profile();
    // A reload can break up a split, which the drag then has to see before the view builds.
    let configuration_changed = update_configuration(state, &polled, tx);
    let tab_drag_changed = update_tab_drag(state, clock, tx);
    let shows_privacy = |tab: &Tab| {
        tab.internal.as_ref().is_some_and(|route| {
            route.page() == Some(InternalPage::Settings)
                && crate::ui::internal::settings_category(route.section()) == "settings-privacy"
        })
    };
    let showing_privacy_settings = state.browser.displayed_split().map_or_else(
        || state.browser.active_tab().is_some_and(shows_privacy),
        |split| {
            split
                .panes()
                .iter()
                .flatten()
                .any(|&id| state.browser.tab(id).is_some_and(shows_privacy))
        },
    );
    let browsing_data_changed =
        update_browsing_data_size(state, clock, tx, showing_privacy_settings);
    let shared_settings_changed = state.sync_shared_settings() | state.sync_separate_favourites();
    state.follow_keybindings();
    let gpc = showing_privacy_settings.then(|| state.gpc_switch_value());
    let gpc_changed = std::mem::replace(&mut state.displayed_gpc, gpc) != gpc && gpc.is_some();

    #[cfg(target_os = "linux")]
    {
        use elaris_ui::WindowBackdrop;

        polled.changed |= state.blur.poll();
        let backdrop = if state.settings.glass_enabled && !state.blur.disabled && !page_fullscreen {
            WindowBackdrop::Blur
        } else {
            WindowBackdrop::None
        };
        if state.requested_backdrop != Some(backdrop) {
            tx.set_window_backdrop(backdrop);
            state.requested_backdrop = Some(backdrop);
        }
    }
    // A page leaving fullscreen goes back to the window's own drawing while it still looks the same.
    let can_host =
        !crate::ui::theme::glass(&state.settings) || (page_fullscreen && wants_fullscreen);
    let hosted_pages_allowed = if cfg!(target_os = "linux") {
        can_host
    } else {
        cfg!(target_os = "macos") || (!state.settings.rune_compositor && can_host)
    };
    state.browser.set_hosted_pages_allowed(hosted_pages_allowed);
    #[cfg(target_os = "linux")]
    let font_changed =
        crate::platform::linux::appearance::sync(&mut state.settings) | state.sync_font(tx);
    let profiles_changed = state.sync_profile_directory();
    let sidebar_widened = crate::ui::widen_sidebar(state, tx);
    let shared_permissions_changed = state.sync_shared_permissions();
    let guards_changed = crate::ui::permission_prompt::poll(state, clock, tx);
    for &profile in &polled.downloads_changed {
        state.persist_download_history(profile);
    }
    // A profile kept only for its last transfer, or for a history write waiting on its launch
    // data, can close once that finishes.
    if startup_data_changed || !polled.downloads_changed.is_empty() {
        state.retire_unused_profiles();
    }
    let accessibility = state.browser.take_accessibility_changes();
    for tree in accessibility.removed {
        tx.remove_accessibility_subtree(tree);
    }
    for update in accessibility.updates {
        tx.update_accessibility_subtree(update);
    }
    polled.changed |= state.poll_omnibox_navigation(&polled, tx);
    record_history_updates(state, &polled);
    refresh_find_after_navigation(state, &polled);
    state.persist_session_if_changed();
    let (history_page_changed, history_changed) = poll_history(state, &polled, tx);
    if history_changed {
        state.complete_pending_omnibox();
    }
    polled.changed |= state.poll_search_suggestions(std::time::Instant::now(), tx);
    state.note_tab_memory(&polled);
    let task_manager_changed = state.poll_task_manager(&mut polled, tx);
    let extensions_changed = state.poll_extensions(&mut polled);
    state.poll_memory_saver(tx);
    let bookmarks_changed = state.poll_bookmarks() | state.poll_bookmark_details(&polled, tx);
    let passport_changed = state.poll_passport(clock, tx);
    let fonts_changed = state.poll_installed_fonts();
    apply_page_updates(state, &mut polled, tx);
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
    // A poll commit lands at once unless asked, which would snap the load bar to its progress.
    if load_released || polled.progress_changed || state.browser.tabs().len() != tab_count {
        tx.animated();
    }
    let folder_panel_changed = crate::ui::poll_folder_panel(state, clock, tx);
    let toolbar_changed = state.compact_toolbar()
        && state
            .browser
            .active_tab()
            .is_some_and(|tab| polled.thumbnails_ready.contains(&tab.id()));
    if toolbar_changed {
        // The row takes the colour under it, so a new colour crossfades in.
        tx.color_motion(crate::ui::theme::TOOLBAR_COLOR_MOTION);
    }
    let preview_changed = folder_panel_changed | crate::ui::poll_tab_preview(state, clock, tx)
        || crate::ui::displayed_tab_preview(state)
            .is_some_and(|id| polled.thumbnails_ready.contains(&id));
    if cfg!(target_os = "linux") && previous_fullscreen != page_fullscreen {
        // The page already has its new layout, so the sidebar must not slide after it.
        tx.instant();
    }
    let swipe_interrupted = std::mem::take(&mut state.spaces_ui.settle_pending);
    // After every tab change above, so a tab opened this frame has its row in this frame's commit.
    let tab_revealed = crate::ui::reveal_active_tab(state, tx);
    // Let page notices such as validation errors take the foreground first.
    announce_downloads(state, &mut polled, tx);
    let changed = deactivated_drag
        || swipe_interrupted
        || profile_deleted
        || startup_data_changed
        || filter_file_import_changed
        || bookmark_import_changed
        || default_browser_changed
        || feedback_changed
        || mini_changed
        || native_preview_changed
        || customize_changed
        || incoming_drag
        || transferred
        || polled.changed
        || content_blocking_changed
        || guards_changed
        || peek_changed
        || shelf_settled
        || toolbar_changed
        || preview_changed
        || history_changed
        || history_page_changed
        || task_manager_changed
        || extensions_changed
        || bookmarks_changed
        || passport_changed
        || fonts_changed
        || settling
        || link_copy_settled
        || font_changed
        || peek_settled
        || site_action_settled
        || highlight_settled
        || press_ripple_advanced
        || zoom_chip_settled
        || zoom_chip_shown
        || animated_icons_settled
        || cpu_notice
        || toast_settled
        || focus_changed
        || load_released
        || configuration_changed
        || browsing_data_changed
        || shared_settings_changed
        || profiles_changed
        || sidebar_widened
        || shared_permissions_changed
        || context_menu_changed
        || switcher_changed
        || page_ui_closed
        || tab_drag_changed
        || folders_opened;
    // A reveal needs that commit even in an inactive window: it finds the row in what was built.
    idle_changed || tab_revealed || gpc_changed || (changed && state.window_active != Some(false))
}

fn update_browsing_data_size(
    state: &mut AppState,
    clock: f64,
    tx: &mut Tx,
    showing_privacy_settings: bool,
) -> bool {
    if !tx.window_visible() {
        state.browsing_data_refresh_at = 0.0;
    } else if showing_privacy_settings && clock >= state.browsing_data_refresh_at {
        const REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);
        state.browsing_data_refresh_at = clock + REFRESH_INTERVAL.as_secs_f64();
        tx.wake_after(REFRESH_INTERVAL);
        if let Some(storage) = &state.storage {
            storage.request_browsing_data_size();
        }
    }

    let size = state
        .storage
        .as_ref()
        .and_then(|storage| storage.browsing_data_size());
    if state.browsing_data_size_bytes == size {
        return false;
    }
    state.browsing_data_size_bytes = size;
    true
}

/// Tells the user when a page or the web engine crashed, and brings back what it can without
/// being asked: a crashed page reloads in the background, unless it ran out of memory or already
/// crashed again straight after such a reload, and a restarted engine reopens the tabs.
fn recover_from_crashes(state: &mut AppState, polled: &mut crate::browser::Polled, tx: &mut Tx) {
    use crate::toast::Toast;
    use crate::ui::icons;
    for (id, crash) in std::mem::take(&mut polled.crashed) {
        let site = elaris_core::permissions::PermissionStore::origin(&crash.url).map_or_else(
            || crash.url.clone(),
            |origin| origin.split("://").nth(1).unwrap_or(&origin).to_owned(),
        );
        let toast = if crash.out_of_memory {
            Toast::new("A page ran out of memory").icon(&icons::ACTIVITY)
        } else if state.browser.allow_crash_reload(id) {
            state.reload(id);
            polled.progress_changed = true;
            Toast::new("A page crashed, reloading it").icon(&icons::RELOAD)
        } else {
            Toast::new("A page keeps crashing").icon(&icons::INFO)
        };
        state.toasts.show(tx, toast.detail(site));
    }
    if polled.engine_restarted {
        state.toasts.show(
            tx,
            Toast::new("The web engine stopped and was restarted")
                .icon(&icons::RELOAD)
                .detail("Your tabs are reopening"),
        );
    }
    if let Some(error) = polled.engine_failed.take() {
        state.toasts.show(
            tx,
            Toast::new("The web engine stopped")
                .icon(&icons::INFO)
                .detail(error),
        );
    }
}

/// Shows finished screenshots in the downloads panel. One the panel does not list, or cannot show
/// over what is open, is confirmed with a toast.
fn present_screenshots(state: &mut AppState, polled: &crate::browser::Polled, tx: &mut Tx) {
    if polled.screenshots.is_empty() {
        return;
    }
    let saved = polled.screenshots.iter().all(|(_, saved)| *saved);
    let shown = state.browser.downloads_owner();
    let listed = polled.screenshots.iter().any(|(owner, _)| *owner == shown);
    if !listed
        || state.omnibox.open
        || state.shortcut_cheatsheet_open
        || state.tab_switcher.is_some()
        || state.browser.peek.is_some()
    {
        let message = if saved {
            "Screenshot saved"
        } else {
            "Could not save screenshot"
        };
        state.toasts.show(tx, message);
        tx.announce(message, elaris_ui::LiveRegion::Polite);
    } else if !state.downloads_open {
        crate::ui::toggle_downloads(state, tx);
    }
}

/// Completion is visible in every layout. Only show progress when the downloads button is hidden.
fn announce_downloads(state: &mut AppState, polled: &mut crate::browser::Polled, tx: &mut Tx) {
    use elaris_core::downloads::Notice;

    let listed = state.browser.downloads_owner();
    let on_screen = state.browser.active_tab().map(Tab::profile);
    let visible = |owner| owner == listed || Some(owner) == on_screen;
    let notices = std::mem::take(&mut polled.download_notices);
    state.toasts.shown.retain(|shown| {
        shown
            .toast
            .download
            .is_none_or(|(owner, id)| visible(owner) && !notices.contains_key(&id))
    });
    let mut started = Vec::new();
    for (id, (owner, notice)) in notices {
        if !visible(owner) {
            continue;
        }
        let Notice::Started(filename) = notice else {
            continue;
        };
        if state.horizontal_tabs() || !state.sidebar.collapsed {
            started.push(filename);
            continue;
        }
        state.toasts.show_progress(tx, owner, id, filename);
    }
    if let Some(message) = started_message(&started) {
        tx.announce(message, elaris_ui::LiveRegion::Polite);
    }
    if let Some((owner, id)) = state.toasts.interrupted_download.take() {
        state.browser.defer_download_completion(owner, id);
    }
    if tx.window_visible()
        && state.window_active != Some(false)
        && state.toasts.can_show_completion()
        && let Some((owner, id, filename)) = state.browser.take_download_completion()
    {
        state.toasts.show_completion(tx, owner, id, filename);
        polled.changed = true;
    }
}

/// What a screen reader says for downloads that just began: the file's name, or how many.
fn started_message(started: &[String]) -> Option<String> {
    match started {
        [] => None,
        [filename] => Some(format!("Downloading {filename}")),
        several => Some(format!("Downloading {} files", several.len())),
    }
}

/// Headless tooling opens no windows, so a popup is a tab there.
fn open_popups(state: &mut AppState, polled: &mut crate::browser::Polled) {
    for (source, url, request) in std::mem::take(&mut polled.mini_links) {
        state.open_mini_link(source, url, request);
        polled.changed = true;
    }
    for (source, request, activate) in std::mem::take(&mut polled.popups) {
        if !elaris_ui::is_headless()
            && let Some(popup) = state.popup_window(source, request)
        {
            crate::queue_browser_window(popup, None);
        } else {
            // Keep the popup in its original context if a matching window cannot be built.
            state.browser.insert_popup(source, request, activate);
            polled.changed = true;
        }
    }
}

fn update_peek(state: &mut AppState, previous: Option<TabId>, clock: f64, tx: &mut Tx) -> bool {
    if state
        .browser
        .peek
        .as_ref()
        .is_some_and(|peek| Some(peek.page.id()) != previous)
    {
        if state.browser.extension_popup().is_some() {
            state.peek_presentation.open_extension(clock);
        } else {
            state.peek_presentation.open(clock);
        }
        state.dismiss_page_menu();
        crate::ui::dismiss_tab_preview(state);
        tx.focus_when_shown(crate::ui::peek::PAGE, false);
        tx.animated();
    }
    crate::ui::peek::advance(state, clock, tx)
}

fn close_site_controls_after_navigation(state: &mut AppState, polled: &crate::browser::Polled) {
    if state.site_permissions_open
        && let Some(active_tab) = state.browser.active_tab().map(Tab::id)
        && polled.committed.iter().any(|(tab, ..)| *tab == active_tab)
    {
        state.site_permissions_open = false;
    }
}

/// Closes the page menu of a tab that loaded another document, a reload of the same address
/// included, and forgets a press the page has yet to answer. Whether there was one.
fn close_page_menu_after_navigation(
    state: &mut AppState,
    polled: &crate::browser::Polled,
    tx: &mut Tx,
) -> bool {
    let left = polled
        .committed
        .iter()
        .any(|(tab, ..)| state.page_menu.belongs_to(*tab));
    if left {
        state.dismiss_page_menu();
        tx.animated();
    }
    left
}

fn update_find_selection(state: &mut AppState, polled: &crate::browser::Polled) {
    for (tab, request_id, text) in &polled.find_selections {
        if state.find_open
            && state.find_tab == Some(*tab)
            && state.find_selection_request == *request_id
            && state.find_input.text.is_empty()
            && !text.is_empty()
        {
            state.replace_find_input(text.clone(), true);
            state.find_input_changed();
        }
    }
}

fn update_tab_drag(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = state.tab_drag.cancel_missing_settle(&state.browser);
    if state.tab_drag.rows_changed(&state.browser) {
        changed |= state.tab_drag.cancel();
        tx.animated();
        tx.motion(crate::ui::TAB_REORDER_MOTION);
    }
    if state.tab_drag.is_dragging() {
        match state.tab_drag.refresh_target(state.browser.shown_tabs()) {
            crate::ui::TabDragMoveResult::PreviewChanged => {
                tx.animated();
                tx.motion(crate::ui::TAB_REORDER_MOTION);
                changed = true;
            }
            crate::ui::TabDragMoveResult::Cancelled => {
                state.split_preview = None;
                changed = true;
            }
            crate::ui::TabDragMoveResult::NoChange => {}
        }
        if let Some(folder) = state.tab_drag.folder_to_open(clock, tx)
            && state
                .browser
                .folder(folder)
                .is_some_and(|folder| folder.collapsed && !folder.children.is_empty())
        {
            state.browser.set_folder_collapsed(folder, false);
            state.sync_folder_outline();
            state.tab_drag.refresh_target(state.browser.shown_tabs());
            tx.animated();
            changed = true;
        }
        if let Some(y) = state.tab_drag.scroll_target(clock) {
            if state.horizontal_tabs() {
                tx.scroll_to_instant(crate::ui::horizontal_tabs::SCROLL, y, 0.0);
            } else {
                tx.scroll_to_instant("tabs-scroll", 0.0, y);
            }
            tx.wake_after(std::time::Duration::ZERO);
        }
    }
    changed
}

pub(in crate::app) fn update_configuration(
    state: &mut AppState,
    polled: &crate::browser::Polled,
    tx: &mut Tx,
) -> bool {
    let window = state.window_profile();
    let directory_error = polled
        .download_directory_errors
        .iter()
        .rfind(|(profile, _)| *profile == window);
    if let Some((_, error)) = directory_error {
        state.configuration_issue = Some(error.clone());
    }
    let mut changed = directory_error.is_some();
    let Some(storage) = &state.storage else {
        return changed;
    };
    let updates = storage.take_config_updates();
    if state.configuration_save_issue != updates.save_issue {
        state.configuration_save_issue = updates.save_issue;
        changed = true;
    }
    for (reload, writes) in updates.reloads {
        changed = true;
        match reload {
            Ok(load) => state.apply_config_load(load, writes, tx),
            Err(error) => state.configuration_issue = Some(error),
        }
    }
    changed
}

fn record_history_updates(state: &AppState, polled: &crate::browser::Polled) {
    if state.browser.private {
        return;
    }
    // Each visit goes to the history of the profile its page browses with.
    for (_, profile, url, title) in &polled.committed {
        if let Some(storage) = state.profile_storage(*profile)
            && let Err(error) = storage.history().record_visit(url, title)
        {
            elaris_core::log::warn!("storage", "cannot record a history visit: {error}");
        }
    }
    for (profile, url, title) in &polled.titles {
        if let Some(storage) = state.profile_storage(*profile)
            && let Err(error) = storage.history().update_title(url, title)
        {
            elaris_core::log::warn!("storage", "cannot update a history title: {error}");
        }
    }
}

fn refresh_find_after_navigation(state: &mut AppState, polled: &crate::browser::Polled) {
    if state.find_open
        && let Some(id) = state.find_tab
        && polled.committed.iter().any(|(tab, ..)| *tab == id)
        && !state.find_input.text.is_empty()
    {
        let query = state.find_input.text.clone();
        let _ = state.browser.find(id, &query);
    }
}

fn poll_history(
    state: &mut AppState,
    polled: &crate::browser::Polled,
    tx: &mut Tx,
) -> (bool, bool) {
    // Pages of any profile here can be on screen, so a change to any of their histories counts.
    let revision = state.history_storages().fold(0u64, |sum, (_, storage)| {
        sum.wrapping_add(storage.history().revision())
    });
    let history_changed = std::mem::replace(&mut state.history_revision, revision) != revision;
    let page_changed = state.poll_history_page(
        tx,
        history_changed || !polled.committed.is_empty() || !polled.titles.is_empty(),
    );
    let cleared = state.poll_clear_data(tx);
    (page_changed || cleared, history_changed)
}

/// Copies the image Copy Image asked for once Rune has prepared it, which wakes the window.
fn copy_ready_image(state: &mut AppState, tx: &mut Tx) {
    let Some(image) = state.copying_image.take_if(|image| image.is_ready()) else {
        return;
    };
    match image.error() {
        Some(error) => {
            elaris_core::log::warn!("platform", "the image could not be copied: {error}")
        }
        None => tx.copy_image(&image),
    }
}

fn apply_page_updates(state: &mut AppState, polled: &mut crate::browser::Polled, tx: &mut Tx) {
    if let Some(message) = polled.validation_message.take() {
        state.toasts.show(
            tx,
            crate::toast::Toast::new("Check this field").detail(message),
        );
    }
    if let Some(copy) = polled.clipboard.take() {
        // A newer text copy wins over an image still being prepared.
        state.copying_image = None;
        if copy.from_extension {
            tx.copy_secret(copy.text, std::time::Duration::from_secs(60));
        } else if copy.html.is_some() || copy.png.is_some() {
            let mut content = elaris_ui::ClipboardContent::new(copy.text);
            if let Some(html) = copy.html {
                content = content.with_html(html);
            }
            if let Some(image) = copy.png.and_then(elaris_ui::ClipboardImage::from_png) {
                content = content.with_image(image);
            }
            if !content.is_empty() {
                tx.copy_rich(content);
            }
        } else {
            tx.copy(copy.text);
        }
    }
    if let Some(image) = polled.clipboard_image.take() {
        state.copying_image = Some(state.images.rgba(image.width, image.height, image.rgba));
    }
    copy_ready_image(state, tx);
    for (id, menu) in std::mem::take(&mut polled.menus) {
        if !state.omnibox.open && state.page_menu.receive(id, menu) {
            // The menu arrives from the engine rather than from input, so ask Rune to animate it.
            tx.animated();
            // `present_native` already ran this poll without this menu, so the poll that shows it
            // must not wait for the next input.
            tx.wake_after(std::time::Duration::ZERO);
        }
    }
    // While the page animates, Rune keeps drawing at the display's rate; a frame's pixels alone
    // would only wake it, which can miss every other refresh.
    if polled.animating {
        tx.wake_after(std::time::Duration::ZERO);
    }
    if let Some(title) = new_window_title(state) {
        tx.set_title(title);
    }
}

/// The active tab's title, when it differs from what the window shows.
fn new_window_title(state: &mut AppState) -> Option<String> {
    let title = state
        .browser
        .active_tab()
        .map_or("", |tab| tab.display_title());
    let title = if title.is_empty() { APP_NAME } else { title };
    let profile = state
        .window_profile_info()
        .map(|profile| profile.name.as_str());
    let separator = match (profile, state.browser.private) {
        (None, _) => "",
        (_, true) => " — Private · ",
        _ => " — ",
    };
    let name = profile.unwrap_or_default();
    if state
        .window_title
        .as_deref()
        .and_then(|old| old.strip_prefix(title))
        .and_then(|rest| rest.strip_prefix(separator))
        == Some(name)
    {
        return None;
    }
    let title = format!("{title}{separator}{name}");
    state.window_title = Some(title.clone());
    Some(title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::context::ProfileId;
    use elaris_core::downloads::{DownloadId, Notice, Status};
    use elaris_ui::{Env, Runtime};

    #[test]
    fn visits_and_titles_go_to_the_history_of_the_page_profile() {
        let root = tempfile::tempdir().unwrap();
        let profiles =
            crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(root.path()))
                .unwrap();
        let work = profiles.registry().create("Work").unwrap();
        let home = profiles.services(ProfileId::DEFAULT).unwrap();
        let away = profiles.services(work).unwrap();
        let mut state = AppState::new_in(home.shared(), Some("https://home.example/"));
        state.storage = Some(std::sync::Arc::clone(home.storage()));
        state._profile = Some(std::sync::Arc::clone(&home));
        state.browser.add_profile(work, None);
        state.represented.insert(work, std::sync::Arc::clone(&away));
        let space = state
            .browser
            .create_space("Work", None, None, work)
            .unwrap();
        state.browser.focus_space(space);
        let tab = state.browser.open_tab("https://work.example/").unwrap();
        state.browser.focus_space(state.browser.spaces().first());

        let mut polled = crate::browser::Polled::default();
        let url = "https://work.example/".to_owned();
        // A popup can commit and close in one poll: its visit still goes to its own profile.
        state.browser.close_tab(tab);
        polled
            .committed
            .push((tab, work, url.clone(), "Work".into()));
        polled.titles.push((work, url.clone(), "Renamed".into()));
        record_history_updates(&state, &polled);
        for services in [&home, &away] {
            services.storage().flush_on_close().unwrap();
        }

        let titles = |services: &crate::profiles::ProfileServices| -> Vec<String> {
            let db = rusqlite::Connection::open(&services.paths().history_file).unwrap();
            // A profile that never recorded anything may not have made its table yet.
            let Ok(mut query) = db.prepare("SELECT title FROM history") else {
                return Vec::new();
            };
            query
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(titles(&away), ["Renamed"]);
        assert!(titles(&home).is_empty());
    }

    #[test]
    fn a_started_download_is_named_or_counted() {
        assert_eq!(started_message(&[]), None);
        assert_eq!(
            started_message(&["report.pdf".to_owned()]).as_deref(),
            Some("Downloading report.pdf")
        );
        assert_eq!(
            started_message(&["a.zip".to_owned(), "b.zip".to_owned()]).as_deref(),
            Some("Downloading 2 files")
        );
    }

    #[test]
    fn a_download_is_announced_even_with_the_sidebar_in_view() {
        let mut runtime = Runtime::new(
            AppState::new(Some("example.com")),
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(
            !runtime.state.sidebar.collapsed,
            "the downloads button is in view"
        );
        runtime.update(|state, tx| {
            let mut polled = crate::browser::Polled::default();
            let owner = state.browser.downloads_owner();
            polled.download_notices.insert(
                DownloadId::next().unwrap(),
                (owner, Notice::Started("report.pdf".into())),
            );
            let elsewhere = crate::profiles::other_profile_id();
            polled.download_notices.insert(
                DownloadId::next().unwrap(),
                (elsewhere, Notice::Started("payslip.pdf".into())),
            );
            announce_downloads(state, &mut polled, tx);
            assert!(state.toasts.shown.is_empty());
        });
        runtime.frame(1.0 / 60.0);
        let tree = runtime.accessibility_json();
        let mut spoken = Vec::new();
        collect(&tree, &mut spoken);
        assert!(
            spoken.iter().any(|name| name == "Downloading report.pdf"),
            "{spoken:?}"
        );
        assert!(
            !spoken.iter().any(|name| name.contains("payslip")),
            "{spoken:?}"
        );
    }

    fn completed(filename: &str) -> elaris_core::downloads::Update {
        elaris_core::downloads::Update {
            filename: filename.into(),
            source_url: "blob:ladybird/sample".into(),
            destination: Some(filename.into()),
            status: Status::Completed,
            bytes_downloaded: 0,
            total_bytes: None,
            error: None,
            private: false,
            can_resume: false,
            retrying: false,
            announced: true,
            native_id: 1,
        }
    }

    #[test]
    fn a_background_profile_update_leaves_completion_for_a_window_showing_it() {
        use elaris_core::context::{ContainerId, ContextKey};

        let mut background = AppState::new(Some("home.example"));
        let mut visible = AppState::new(Some("work.example"));
        let (engine, fake) = crate::engine::Engine::fake();
        background.browser.connect(engine);
        let work = crate::profiles::other_profile_id();
        background.browser.add_profile(work, None);
        let list = std::sync::Arc::default();
        background
            .browser
            .share_profile_downloads(work, std::sync::Arc::clone(&list));
        visible.browser.share_downloads(work, list);
        let id = DownloadId::next().unwrap();
        fake.updates
            .send(crate::engine::Update::Download(
                id,
                completed("work.pdf"),
                ContextKey::Persistent(work, ContainerId::DEFAULT),
            ))
            .unwrap();
        let mut tx = Tx::default();
        let mut polled = background.browser.poll();
        assert!(polled.download_notices.contains_key(&id));
        announce_downloads(&mut background, &mut polled, &mut tx);
        assert!(background.toasts.shown.is_empty());
        visible.window_active = Some(false);
        announce_downloads(&mut visible, &mut polled, &mut tx);
        assert!(visible.toasts.shown.is_empty());
        visible.window_active = Some(true);
        announce_downloads(&mut visible, &mut polled, &mut tx);
        assert_eq!(visible.toasts.shown[0].toast.download, Some((work, id)));
        assert_eq!(visible.browser.take_download_completion(), None);
    }

    #[test]
    fn an_instant_pdf_download_has_one_completion_in_every_layout() {
        use elaris_core::settings::TabLayout::{Horizontal, Vertical};

        for (layout, collapsed) in [(Vertical, false), (Vertical, true), (Horizontal, false)] {
            let mut state = AppState::new(Some("example.com"));
            state.settings.tab_layout = layout;
            state.sidebar.collapsed = collapsed;
            let (engine, fake) = crate::engine::Engine::fake();
            state.browser.connect(engine);
            let report = |id, status| {
                fake.updates
                    .send(crate::engine::Update::Download(
                        id,
                        elaris_core::downloads::Update {
                            status,
                            announced: status == Status::Downloading,
                            native_id: id.get(),
                            ..completed("sample (1).pdf")
                        },
                        elaris_core::context::ContextKey::DEFAULT,
                    ))
                    .unwrap();
            };
            let saved = DownloadId::next().unwrap();
            report(saved, Status::Downloading);
            report(saved, Status::Completed);
            for status in [Status::Failed, Status::Cancelled] {
                let id = DownloadId::next().unwrap();
                report(id, Status::Downloading);
                report(id, status);
            }
            let mut runtime = Runtime::new(state, crate::ui::view, (1280., 800.), Env::default());
            runtime.update(|state, tx| {
                let mut polled = state.browser.poll();
                announce_downloads(state, &mut polled, tx);
            });
            runtime.frame(0.0);
            assert_eq!(runtime.state.toasts.shown.len(), 1);
            let toast = &runtime.state.toasts.shown[0].toast;
            assert_eq!(toast.message, "Download complete");
            assert_eq!(toast.detail.as_deref(), Some("sample (1).pdf"));
            assert!(toast.icon.is_some() && toast.action.is_none() && !toast.persistent);
            let mut spoken = Vec::new();
            collect(&runtime.accessibility_json(), &mut spoken);
            let expected = "Download complete: sample (1).pdf";
            assert_eq!(spoken.iter().filter(|name| *name == expected).count(), 1);
            assert!(!spoken.iter().any(|name| name.starts_with("Downloading")));
            report(saved, Status::Completed);
            assert!(runtime.state.browser.poll().download_notices.is_empty());
        }
    }

    #[test]
    fn a_page_notice_gets_its_turn_before_a_simultaneous_completion() {
        let mut state = AppState::new(Some("example.com"));
        state.settings.tab_layout = elaris_core::settings::TabLayout::Vertical;
        state.sidebar.collapsed = true;
        let mut tx = Tx::default();
        let mut polled = crate::browser::Polled::default();
        let owner = state.browser.downloads_owner();
        let id = DownloadId::next().unwrap();
        let list = std::sync::Arc::default();
        state
            .browser
            .share_downloads(owner, std::sync::Arc::clone(&list));
        assert_eq!(
            list.lock().unwrap().apply(id, completed("file.pdf"), false),
            Some(Notice::Completed)
        );
        polled.validation_message = Some("Enter a name".into());
        polled.download_notices.insert(
            DownloadId::next().unwrap(),
            (owner, Notice::Started("other.pdf".into())),
        );
        apply_page_updates(&mut state, &mut polled, &mut tx);
        announce_downloads(&mut state, &mut polled, &mut tx);
        assert_eq!(state.toasts.shown.len(), 2);
        assert_eq!(state.toasts.shown[0].toast.message, "Downloading");
        assert_eq!(state.toasts.shown[1].toast.message, "Check this field");
        state.toasts.settle(f64::INFINITY);
        announce_downloads(&mut state, &mut polled, &mut tx);
        assert_eq!(state.toasts.shown[0].toast.download, Some((owner, id)));
    }

    #[test]
    fn an_interrupted_completion_waits_behind_undo_without_displacing_it() {
        use crate::toast::{MAX_VISIBLE, Toast};

        let mut state = AppState::new(Some("example.com"));
        let mut tx = Tx::default();
        let mut polled = crate::browser::Polled::default();
        let owner = state.browser.downloads_owner();
        let id = DownloadId::next().unwrap();
        let list = std::sync::Arc::default();
        state
            .browser
            .share_downloads(owner, std::sync::Arc::clone(&list));
        assert_eq!(
            list.lock().unwrap().apply(id, completed("work.pdf"), false),
            Some(Notice::Completed)
        );
        for _ in 1..MAX_VISIBLE {
            let notice = Toast::new("Keep").action("Undo", |_, _| {}).persistent();
            state.toasts.show(&mut tx, notice);
        }
        for notice in [
            Toast::new("Closed tab").action("Undo", |_, _| {}),
            Toast::new("Copied"),
        ] {
            announce_downloads(&mut state, &mut polled, &mut tx);
            assert_eq!(
                state.toasts.shown.last().unwrap().toast.download,
                Some((owner, id))
            );
            state.toasts.show(&mut tx, notice);
            announce_downloads(&mut state, &mut polled, &mut tx);
            assert_eq!(state.toasts.shown.len(), MAX_VISIBLE);
            assert!(state.toasts.shown.last().unwrap().toast.download.is_none());
            state.toasts.settle(f64::INFINITY);
            assert_eq!(state.toasts.shown.len(), MAX_VISIBLE - 1);
        }
        announce_downloads(&mut state, &mut polled, &mut tx);
        assert_eq!(
            state.toasts.shown.last().unwrap().toast.download,
            Some((owner, id))
        );
        assert_eq!(state.browser.take_download_completion(), None);
    }

    #[test]
    fn a_burst_of_completions_waits_for_space_and_each_gets_a_turn() {
        use crate::toast::{MAX_VISIBLE, Toast};

        let mut state = AppState::new(Some("example.com"));
        let mut tx = Tx::default();
        let mut polled = crate::browser::Polled::default();
        let owner = state.browser.downloads_owner();
        let list = std::sync::Arc::default();
        state
            .browser
            .share_downloads(owner, std::sync::Arc::clone(&list));
        for _ in 0..MAX_VISIBLE {
            state.toasts.show(&mut tx, Toast::new("Keep").persistent());
        }
        let ids: Vec<_> = (0..=MAX_VISIBLE)
            .map(|_| DownloadId::next().unwrap())
            .collect();
        for &id in &ids {
            assert_eq!(
                list.lock().unwrap().apply(id, completed("x.pdf"), false),
                Some(Notice::Completed)
            );
        }
        announce_downloads(&mut state, &mut polled, &mut tx);
        assert!(state.toasts.shown.iter().all(|s| s.toast.persistent));
        let first = state.toasts.shown[0].id;
        state.toasts.dismiss(first);
        for id in ids {
            announce_downloads(&mut state, &mut polled, &mut tx);
            announce_downloads(&mut state, &mut polled, &mut tx);
            assert_eq!(state.toasts.shown.len(), MAX_VISIBLE);
            assert_eq!(
                state.toasts.shown.last().unwrap().toast.download,
                Some((owner, id))
            );
            state.toasts.settle(f64::INFINITY);
        }
        assert_eq!(state.browser.take_download_completion(), None);
    }

    #[test]
    fn completion_replaces_progress_only_for_the_same_transfer() {
        let mut state = AppState::new(Some("example.com"));
        state.settings.tab_layout = elaris_core::settings::TabLayout::Vertical;
        state.sidebar.collapsed = true;
        let owner = state.browser.downloads_owner();
        let first = DownloadId::next().unwrap();
        let second = DownloadId::next().unwrap();
        let mut polled = crate::browser::Polled::default();
        let mut tx = Tx::default();
        for id in [first, second] {
            polled
                .download_notices
                .insert(id, (owner, Notice::Started("file.zip".into())));
        }
        announce_downloads(&mut state, &mut polled, &mut tx);
        let list = std::sync::Arc::default();
        state
            .browser
            .share_downloads(owner, std::sync::Arc::clone(&list));
        assert_eq!(
            list.lock()
                .unwrap()
                .apply(first, completed("file.zip"), false),
            Some(Notice::Completed)
        );
        announce_downloads(&mut state, &mut polled, &mut tx);
        let shown = &state.toasts.shown;
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].toast.download, Some((owner, second)));
        assert_eq!(shown[0].toast.message, "Downloading");
        assert_eq!(shown[1].toast.message, "Download complete");
    }

    #[test]
    fn a_screenshot_opens_the_downloads_panel_only_for_the_profile_it_lists() {
        let mut runtime = Runtime::new(
            AppState::new(Some("example.com")),
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let own = runtime.state.browser.downloads_owner();
        for (owner, opens) in [(crate::profiles::other_profile_id(), false), (own, true)] {
            runtime.update(|state, tx| {
                state.omnibox.close();
                let polled = crate::browser::Polled {
                    screenshots: vec![(owner, true)],
                    ..Default::default()
                };
                present_screenshots(state, &polled, tx);
            });
            assert_eq!(runtime.state.downloads_open, opens);
        }
    }

    fn collect(node: &serde_json::Value, out: &mut Vec<String>) {
        if node["role"] == "status"
            && let Some(name) = node["name"].as_str()
        {
            out.push(name.to_owned());
        }
        for child in node["children"].as_array().into_iter().flatten() {
            collect(child, out);
        }
    }
}
