// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::Tx;

use super::super::{APP_NAME, AppState};
use crate::browser::Polled;
use crate::tab::{Tab, TabId};
use elaris_session::internal::InternalPage;

mod window;

/// Rune's per-frame hook: forwards UI changes to the browser and shows what it reported.
pub(crate) fn poll(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if super::super::termination::take_request() {
        // A SIGTERM quits as the Quit command does, so the session is saved first.
        tx.quit();
    }
    state.follow_space_profile();
    state.report_incomplete_quit_cleanup(tx);
    state.offer_session_recovery(tx);
    let mut changed = state.poll_site_erase(tx);
    let startup_data_changed = state.poll_startup_data();
    changed |= startup_data_changed;
    changed |= state.poll_filter_file_import(tx);
    changed |= state.poll_bookmark_import(tx);
    changed |= state.poll_default_browser_prompt(tx);
    changed |= state.feedback.poll();
    state.browser.sync_pointer_lock(clock, tx);
    let idle_changed = window::poll_idle(state, clock, tx);
    changed |= window::poll_interactions(state, tx);

    let page_key = crate::ui::viewport::page_focus_key(&state.browser);
    let focused = tx.focused() == Some(page_key);
    let focus_changed = state.browser.set_viewport_focus(focused);
    // A chrome press can blur the page before the new tab's omnibox focus commits.
    let refocusing = focus_changed && tx.focused().is_none() && !state.omnibox.open;
    if refocusing {
        tx.focus_when_shown(page_key, false);
    }
    changed |= focus_changed;
    // Before this frame's page updates, so a load that starts now is drawn empty once first.
    let load_released = state.browser.release_load_progress();
    changed |= load_released;
    changed |= window::settle_chrome(state, clock, tx);
    let peek_settled = crate::ui::settle_sidebar_peek(state, clock, tx);

    let previous_peek = state.browser.peek.as_ref().map(|peek| peek.page.id());
    let tab_count = state.browser.tabs().len();
    let previous_fullscreen = state.browser.fullscreen_tab().is_some();
    state.browser.expire_fullscreen_resize(clock);
    state.browser.expire_sidebar_resize(clock);
    let mut polled = poll_browser(state, tx);
    let (players_changed, next_player) =
        state.browser.poll_players(std::time::Instant::now(), clock);
    changed |= players_changed;
    if let Some(wait) = next_player {
        tx.wake_after(wait);
    }
    if !state.reduced_motion() {
        state
            .swipe_motion
            .tick(state.browser.swipe().map(|s| s.armed), clock, tx);
        let space = state
            .new_space_pull()
            .map(|pull| pull >= crate::app::space_swipe::NEW_FILL);
        state.space_swipe_motion.tick(space, clock, tx);
    }
    changed |= state.poll_content_blocker_results(&polled, tx);
    changed |= super::super::mini::poll(state, tx);
    open_popups(state, &mut polled);
    present_opened_tabs(state, &mut polled, tx);
    present_screenshots(state, &polled, tx);
    if !polled.downloads_changed.is_empty() && state.downloads_open {
        crate::ui::reconcile_downloads_panel(state, tx);
    }
    recover_from_crashes(state, &mut polled, tx);
    changed |= crate::ui::settle_downloads_shelf(state, clock, tx);
    state.poll_tab_close(&polled, tx);
    polled.changed |= state.poll_archive(tx);
    let page_fullscreen = state.browser.fullscreen_tab().is_some();
    let fullscreen_changed = previous_fullscreen != page_fullscreen;
    let wants_fullscreen =
        window::sync_fullscreen(state, clock, tx, fullscreen_changed, page_key, refocusing);
    changed |= poll_page_controls(state, clock, tx, &mut polled, previous_peek);

    // A reload can break up a split, which the drag then has to see before the view builds.
    changed |= update_configuration(state, &polled, tx);
    changed |= update_tab_drag(state, clock, tx);
    let showing_privacy_settings = shows_privacy_settings(state);
    changed |= update_browsing_data_size(state, clock, tx, showing_privacy_settings);
    changed |= state.sync_shared_settings();
    changed |= state.sync_extension_access();
    // Another window may have changed them, and a click can come before the next poll.
    apply_link_settings(state);
    changed |= state.sync_separate_favourites();
    changed |= state.poll_webpage_theme(&polled, clock, tx);
    changed |= state.settle_space_glass(clock, tx);
    state.follow_keybindings();
    let gpc = showing_privacy_settings.then(|| state.gpc_switch_value());
    let gpc_changed = std::mem::replace(&mut state.displayed_gpc, gpc) != gpc && gpc.is_some();
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        polled.changed |= window::poll_backdrop(state, clock, tx, page_fullscreen);
    }
    window::sync_hosted_pages(state, page_fullscreen, wants_fullscreen);
    #[cfg(target_os = "linux")]
    {
        changed |= crate::platform::linux::appearance::sync(&mut state.settings);
        changed |= state.sync_font(tx);
    }
    changed |= state.sync_profile_directory();
    changed |= crate::ui::widen_sidebar(state, tx);
    changed |= state.sync_shared_permissions();
    changed |= crate::ui::permission_prompt::poll(state, clock, tx);
    persist_downloads(state, &polled, startup_data_changed);
    update_accessibility(state, tx);

    polled.changed |= state.poll_omnibox_navigation(&polled, tx);
    record_history_updates(state, &polled);
    refresh_find_after_navigation(state, &polled);
    state.persist_session_if_changed();
    changed |= poll_services(state, clock, tx, &mut polled);
    apply_page_updates(state, &mut polled, tx);
    window::sync_wake_lock(state, tx);
    // A poll commit lands at once unless asked, which would snap the load bar to its progress.
    if load_released || polled.progress_changed || state.browser.tabs().len() != tab_count {
        tx.animated();
    }
    changed |= poll_previews(state, clock, tx, &polled);
    if cfg!(target_os = "linux") && fullscreen_changed {
        // The page already has its new layout, so the sidebar must not slide after it.
        tx.instant();
    }
    changed |= std::mem::take(&mut state.spaces_ui.settle_pending);
    // After every tab change above, so a tab opened this frame has its row in this frame's commit.
    let tab_revealed = crate::ui::reveal_active_tab(state, tx);
    // Let page notices such as validation errors take the foreground first.
    announce_downloads(state, &mut polled, tx);
    changed |= polled.changed;
    // A reveal needs that commit even in an inactive window: it finds the row in what was built.
    // A floating sidebar slides out of one the pointer left for another app.
    idle_changed
        || tab_revealed
        || gpc_changed
        || peek_settled
        || (changed && state.window_active != Some(false))
}

fn apply_link_settings(state: &mut AppState) {
    state.browser.switch_to_link_tabs = state.settings.switch_to_link_tabs;
    state.browser.peek_click = state.settings.peek_click;
}

fn poll_browser(state: &mut AppState, tx: &mut Tx) -> Polled {
    // A restarted engine starts from nothing, so it takes the settings before its pages open.
    let restarted = state.browser.notice_restart();
    #[cfg(feature = "ladybird-bridge")]
    if restarted {
        state.set_up_restarted_engine();
    }
    apply_link_settings(state);
    let loading = state
        .browser
        .active_tab()
        .filter(|tab| tab.loading)
        .map(Tab::id);
    let mut polled = state.browser.poll_noticed();
    if let Some(id) = state.browser.active_tab().map(|tab| tab.id()) {
        if loading == Some(id)
            && state.browser.tab(id).is_some_and(|tab| !tab.loading)
            && (state.site_permissions_open || state.page_menu.has_page_actions())
        {
            state.browser.check_reader(id);
        }
        if polled.committed.iter().any(|(tab, ..)| *tab == id) {
            state.browser.reset_wheel_zoom();
        } else {
            for (tab, step) in polled.wheel_zooms.drain(..) {
                if tab == id {
                    state.change_page_zoom(id, step);
                    polled.changed = true;
                }
            }
        }
    }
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
    if let Some((id, reason)) = polled.reader_unavailable
        && state.browser.input_page() == Some(id)
    {
        state.toasts.show(
            tx,
            crate::toast::Toast::new("Reader View unavailable").detail(reason),
        );
    }
    polled
}

fn present_opened_tabs(state: &mut AppState, polled: &mut Polled, tx: &mut Tx) {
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
}

fn poll_page_controls(
    state: &mut AppState,
    clock: f64,
    tx: &mut Tx,
    polled: &mut Polled,
    previous_peek: Option<TabId>,
) -> bool {
    crate::ui::form_picker::poll(state, polled, tx);
    state.poll_download_prompts(polled, tx);
    let mut changed = update_peek(state, previous_peek, clock, tx);
    close_site_controls_after_navigation(state, polled);
    let page_menu_closed = close_page_menu_of_left_page(state, polled, tx);
    let page_ui_closed = state.sync_page_ui() || page_menu_closed;
    if page_ui_closed {
        // The native site controls popover was polled above, and closes on the next poll.
        tx.wake_after(std::time::Duration::ZERO);
    }

    changed |= crate::ui::components::menu::poll_highlight(state, tx);
    if let Some(deadline) = state.page_menu.reader_deadline
        && (clock >= deadline || !state.browser.active_tab().is_some_and(Tab::checking_reader))
    {
        state.page_menu.reader_deadline = None;
        changed = true;
        // The view queues the popup after this poll. Present it without waiting for more input.
        tx.wake_after(std::time::Duration::ZERO);
    }
    let context_menu_open = state.context_menu().is_some()
        || (state.page_menu.open() && state.page_menu.reader_deadline.is_none())
        || state.reload_menu.is_some();
    crate::ui::components::menu::present_native(state, tx, context_menu_open);
    changed |= crate::ui::tab_switcher::reconcile(state, tx);
    state.sync_find_tab();
    state.sync_downloads_filter();
    state.sync_omnibox_tab();
    update_find_selection(state, polled);
    let folders_opened = state
        .browser
        .set_open_folders_on_peek(state.horizontal_tabs());
    if folders_opened {
        tx.animated();
    }
    state.follow_space_profile();
    changed || page_ui_closed || folders_opened
}

fn shows_privacy_settings(state: &AppState) -> bool {
    let shows_privacy = |tab: &Tab| {
        tab.internal.as_ref().is_some_and(|route| {
            route.page() == Some(InternalPage::Settings)
                && crate::ui::internal::settings_category(route.section()) == "settings-privacy"
        })
    };
    state.browser.displayed_split().map_or_else(
        || state.browser.active_tab().is_some_and(shows_privacy),
        |split| {
            split
                .panes()
                .iter()
                .flatten()
                .any(|&id| state.browser.tab(id).is_some_and(shows_privacy))
        },
    )
}

fn persist_downloads(state: &mut AppState, polled: &Polled, startup_data_changed: bool) {
    for &profile in &polled.downloads_changed {
        state.persist_download_history(profile);
    }
    // A profile kept only for its last transfer, or for a history write waiting on its launch
    // data, can close once that finishes.
    if startup_data_changed || !polled.downloads_changed.is_empty() {
        state.retire_unused_profiles();
    }
}

fn update_accessibility(state: &mut AppState, tx: &mut Tx) {
    let accessibility = state.browser.take_accessibility_changes();
    for tree in accessibility.removed {
        tx.remove_accessibility_subtree(tree);
    }
    for update in accessibility.updates {
        tx.update_accessibility_subtree(update);
    }
}

fn poll_services(state: &mut AppState, clock: f64, tx: &mut Tx, polled: &mut Polled) -> bool {
    let mut changed = state.poll_history_page(tx);
    changed |= state.poll_clear_data(tx);
    changed |= state.poll_omnibox_history();
    changed |= state.poll_copied_link(tx);
    super::super::memory_saver::note_tab_memory(polled);
    changed |= state.poll_task_manager(polled, tx);
    changed |= state.poll_extensions(polled, tx);
    state.poll_memory_saver(tx);
    changed |= state.poll_bookmarks();
    changed |= state.poll_bookmark_edit(tx);
    changed |= state.poll_bookmark_details(polled.changed);
    changed |= state.poll_passport(clock, tx);
    changed |= state.poll_installed_fonts();
    changed
}

fn poll_previews(state: &mut AppState, clock: f64, tx: &mut Tx, polled: &Polled) -> bool {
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
    toolbar_changed || preview_changed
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
fn recover_from_crashes(state: &mut AppState, polled: &mut Polled, tx: &mut Tx) {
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
fn present_screenshots(state: &mut AppState, polled: &Polled, tx: &mut Tx) {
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
fn announce_downloads(state: &mut AppState, polled: &mut Polled, tx: &mut Tx) {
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
fn open_popups(state: &mut AppState, polled: &mut Polled) {
    for (source, url, request) in std::mem::take(&mut polled.window_links) {
        state.open_prepared_link(source, url, request, false);
        polled.changed = true;
    }
    for (source, url, request) in std::mem::take(&mut polled.mini_links) {
        state.open_prepared_link(source, url, request, true);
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

fn close_site_controls_after_navigation(state: &mut AppState, polled: &Polled) {
    if state.site_permissions_open
        && let Some(active_tab) = state.browser.active_tab().map(Tab::id)
        && polled.committed.iter().any(|(tab, ..)| *tab == active_tab)
    {
        state.site_permissions_open = false;
    }
}

/// Closes the page menu of a tab that loaded another document, a reload of the same address
/// included, or that now shows Reader View, and forgets a press the page has yet to answer.
/// Whether there was one.
fn close_page_menu_of_left_page(state: &mut AppState, polled: &Polled, tx: &mut Tx) -> bool {
    let mut committed = polled.committed.iter().map(|(tab, ..)| *tab);
    let mut reading = state
        .browser
        .tabs()
        .iter()
        .filter(|tab| tab.reading())
        .map(Tab::id);
    let left = committed.any(|tab| state.page_menu.belongs_to(tab))
        || reading.any(|tab| state.page_menu.belongs_to(tab));
    if left {
        state.dismiss_page_menu();
        tx.animated();
    }
    left
}

fn update_find_selection(state: &mut AppState, polled: &Polled) {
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
    if state.tab_drag.is_dragging() && !tx.drag_pending() {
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
        state
            .tab_drag
            .scroll_at_edge(None, state.browser.display_refresh_rate(), tx);
    }
    changed
}

pub(in crate::app) fn update_configuration(
    state: &mut AppState,
    polled: &Polled,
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

fn record_history_updates(state: &AppState, polled: &Polled) {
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

fn refresh_find_after_navigation(state: &mut AppState, polled: &Polled) {
    if state.find_open
        && let Some(id) = state.find_tab
        && polled.committed.iter().any(|(tab, ..)| *tab == id)
        && !state.find_input.text.is_empty()
    {
        let query = state.find_input.text.clone();
        let _ = state.browser.find(id, &query);
    }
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

fn apply_page_updates(state: &mut AppState, polled: &mut Polled, tx: &mut Tx) {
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
        if !state.omnibox.open && state.receive_page_menu(id, menu, tx) {
            if state.page_menu.has_page_actions() {
                state.browser.check_reader(id);
                if crate::ui::components::menu::native_menus(state)
                    && state.browser.tab(id).is_some_and(Tab::checking_reader)
                {
                    let deadline = tx.clock() + 0.100;
                    state.page_menu.reader_deadline = Some(deadline);
                    tx.wake_at(deadline);
                }
            }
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
mod tests;
