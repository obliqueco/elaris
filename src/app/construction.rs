// SPDX-License-Identifier: GPL-3.0-only

//! Building an `AppState`: where storage, config and saved sessions come from, and which pages open
//! first.

use super::AppState;
#[cfg(elaris_ui = "linux")]
use super::LinuxTitlebar;
use super::history::HistoryPage;
use super::registry::mark_private_window;
use super::window_sessions::{beside_pins, kept_beside, seed_window_session};
use crate::browser::Browser;
use crate::omnibox;
use crate::storage;
use crate::tab::TabId;
use crate::ui::SidebarState;
use elaris_core::address::Destination;
use elaris_core::context::ProfileId;
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::{Settings, StartupMode};
use elaris_session::internal::InternalPage;
use elaris_session::{Session, WindowSessions};
use elaris_ui::TextEdit;
#[cfg(not(test))]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

impl AppState {
    /// Opens the supplied page, or shows the omnibox in an empty window.
    pub(crate) fn new(start: Option<&str>) -> Self {
        Self::build(start, true)
    }

    /// A window of the profile that owns `shared`, as production builds one.
    #[cfg(test)]
    pub(crate) fn new_in(
        shared: &Arc<crate::profiles::ProfileShared>,
        start: Option<&str>,
    ) -> Self {
        Self::build_state(start, true, Some(Arc::clone(shared)), None)
    }

    /// Every window a launch with `start` opens, as `main` opens them.
    #[cfg(test)]
    pub(crate) fn launch(
        services: Arc<crate::profiles::ProfileServices>,
        start: Option<&str>,
    ) -> Vec<Self> {
        let mut first = Self::build_state(start, true, None, Some(Ok(services)));
        let others: Vec<_> = first
            .take_restored_windows()
            .into_iter()
            .filter_map(|session| first.new_window_from_session(session))
            .collect();
        std::iter::once(first).chain(others).collect()
    }

    pub(super) fn build(start: Option<&str>, restore: bool) -> Self {
        crate::startup_perf::measure_once("application_state_construction", || {
            Self::build_inner(start, restore, ProfileId::DEFAULT)
        })
    }

    /// A window of `profile`, on the storage this process opened for it.
    pub(super) fn build_inner(start: Option<&str>, restore: bool, profile: ProfileId) -> Self {
        #[cfg(test)]
        let source = crate::profiles::opened().map(|host| host.services(profile));
        #[cfg(not(test))]
        let source = Some(
            crate::startup_perf::measure_once("profile_path_resolution", resolve_paths).and_then(
                |paths| {
                    crate::startup_perf::measure_once("storage_initialization", || {
                        crate::profiles::host(paths)?.services(profile)
                    })
                },
            ),
        );
        Self::build_state(start, restore, None, source)
    }

    fn build_state(
        start: Option<&str>,
        restore: bool,
        #[cfg_attr(not(test), allow(unused_variables))] provided: Option<
            Arc<crate::profiles::ProfileShared>,
        >,
        source: Option<std::io::Result<Arc<crate::profiles::ProfileServices>>>,
    ) -> Self {
        let (profile, _storage_error) = match source {
            Some(Ok(services)) => (Some(services), None),
            Some(Err(error)) => {
                let message = format!("Cannot open browser storage: {error}");
                elaris_core::log::error!("storage", "{message}");
                (None, Some(message))
            }
            None => (None, None),
        };
        #[cfg(feature = "ladybird-bridge")]
        let profile_dir = profile
            .as_ref()
            .map(|services| services.engine_root.clone());
        let storage = profile
            .as_ref()
            .map(|services| Arc::clone(services.storage()));
        let config_file = profile
            .as_ref()
            .map(|services| services.paths().config_file.clone());
        let config_load = storage
            .as_ref()
            .and_then(|storage| storage.take_config_load());
        let LaunchSessions {
            windows: mut sessions,
            skipped: mut kept_windows,
            recoverable: recoverable_windows,
            recovery_incomplete: session_recovery_incomplete,
            opened: _opened,
        } = profile
            .as_ref()
            .map_or_else(LaunchSessions::default, |services| {
                launch_sessions(services.storage(), restore, services.id())
            });
        let permission_store = config_load
            .as_ref()
            .and_then(|load| load.as_ref().ok())
            .map_or_else(PermissionStore::default, |load| load.permissions.clone());
        let shared = profile.as_ref().map_or_else(
            || {
                #[cfg(test)]
                {
                    provided.unwrap_or_else(crate::profiles::ProfileShared::for_test_window)
                }
                #[cfg(not(test))]
                Arc::default()
            },
            |profile| Arc::clone(profile.shared()),
        );
        let (permission_store, shared_permissions_revision) = shared.permissions(permission_store);
        let (settings, mut configuration_issue) = match config_load.as_ref() {
            Some(Ok(load)) => (
                load.settings.clone(),
                (!load.issues.is_empty()).then(|| load.issues.join("\n")),
            ),
            Some(Err(error)) => (Settings::default(), Some(error.clone())),
            None => (
                Settings {
                    global_privacy_control: _storage_error.is_none(),
                    ..Settings::default()
                },
                None,
            ),
        };
        let (settings, shared_settings_revision) = shared.settings(settings);
        let seen_shared_groups = shared.sharing().groups();
        let sidebar = SidebarState::remembered(&settings);
        let issues: Vec<_> = configuration_issue
            .into_iter()
            .chain(shared.sharing().take_issue())
            .chain(crate::shortcuts::keybinding_issues(&settings.keybindings))
            .collect();
        configuration_issue = (!issues.is_empty()).then(|| issues.join("\n"));
        let launch_link = start
            .filter(|_| restore && !settings.link_routes.is_empty())
            .and_then(super::mini::web_address);
        let start = start.filter(|_| launch_link.is_none());
        if restore
            && storage
                .as_ref()
                .is_some_and(|store| store.legacy_default_profile().is_some())
        {
            super::space_catalog::index_saved_spaces(
                &mut shared.sessions().catalog,
                sessions.iter_mut().chain(&mut kept_windows),
            );
        }
        let initial_session = sessions.first().cloned();
        let other_windows = sessions.into_iter().skip(1);
        let (restored_windows, skipped): (Vec<_>, Vec<_>) =
            if start.is_none() && settings.startup == StartupMode::BlankWindow {
                other_windows.partition(Session::has_pins)
            } else {
                (other_windows.collect(), Vec::new())
            };
        if restore {
            shared
                .sessions()
                .guard_skipped(kept_windows.into_iter().chain(skipped));
        }
        let default_download_directory = storage::default_download_directory();
        #[cfg_attr(test, allow(unused_mut))]
        let mut download_directory_override = None;
        #[cfg(not(test))]
        if let Some(path) = std::env::var_os("ELARIS_DOWNLOAD_DIR").map(PathBuf::from) {
            if path.is_absolute() {
                download_directory_override = Some(path);
            } else {
                configuration_issue = Some("ELARIS_DOWNLOAD_DIR must be an absolute path".into());
            }
        }
        let owner = profile
            .as_ref()
            .map_or(ProfileId::DEFAULT, |services| services.id());
        let window_id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
        let mut state = Self {
            window_id,
            extension_window: super::extension_windows::Window::new(restore),
            omnibox: omnibox::State::new(owner),
            gallery: Default::default(),
            bookmark_hint_cache: std::cell::RefCell::new(None),
            suggestion_cache: std::cell::RefCell::new(None),
            omnibox_history_revision: None,
            page_guards: Default::default(),
            fullscreen: Default::default(),
            #[cfg(target_os = "linux")]
            window_size: None,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            requested_backdrop: None,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            backdrop_release_at: None,
            #[cfg(target_os = "linux")]
            compositor: Default::default(),
            clear_data: None,
            clear_data_failures: Default::default(),
            clear_data_answers: Vec::new(),
            cache_clear_answer: None,
            content_blocking_dialog: None,
            shields: Default::default(),
            content_blocking_error: None,
            filter_file_import: elaris_ui::Latest::default(),
            content_blocking_url: TextEdit::default(),
            custom_content_blocker_filters: TextEdit::default(),
            custom_content_blocker_lists: Vec::new(),
            custom_filter_validation: elaris_ui::Latest::default(),
            filter_undo: None,
            filter_save: None,
            filter_editor_original: None,
            shields_picker: None,
            find_open: false,
            tab_switcher: None,
            tab_search_input: TextEdit::default(),
            find_input: TextEdit::default(),
            applied_font: None,
            font_search: TextEdit::default(),
            installed_fonts: Vec::new(),
            folder_move_search: TextEdit::default(),
            find_tab: None,
            omnibox_tab: None,
            page_ui_tab: None,
            find_selection_request: 0,
            settings,
            shared,
            _profile: profile,
            represented: Default::default(),
            represented_settings_revisions: Default::default(),
            represented_shields: Default::default(),
            shared_settings_revision,
            seen_shared_groups,
            shared_permissions_revision,
            browsing_data_size_bytes: None,
            displayed_gpc: None,
            browsing_data_refresh_at: 0.0,
            address_error: None,
            browser: Browser::in_window(window_id),
            downloads_open: false,
            download_dialog_open: false,
            feedback: Default::default(),
            shortcut_cheatsheet_open: false,
            shortcut_cheatsheet_selected: 0,
            downloads_shelf: Default::default(),
            site_permissions_open: false,
            #[cfg(elaris_ui = "macos")]
            site_controls_anchor: None,
            customize: None,
            space_grain: Default::default(),
            site_controls_page: crate::site_controls::SiteControlsPage::Main,
            site_action_done: None,
            permission_store,
            page_menu: Default::default(),
            // `start_workers` gives it the window's waker.
            images: elaris_ui::ImageCache::new(std::sync::Arc::new(|| {})),
            copying_image: None,
            form_picker: None,
            system_reduced_motion: Default::default(),
            webpage_theme: Default::default(),
            webpage_tint: Default::default(),
            hover_none: Default::default(),
            sidebar,
            hover_highlight: None,
            animated_icon_hover: None,
            animated_icon_pressed: None,
            animated_icon_runs: Default::default(),
            animated_icon_sequence: 0,
            context_menu_highlight: None,
            open_menu_submenu: None,
            context_menu_focus: None,
            split_rect: [0.0; 4],
            peek_presentation: Default::default(),
            split_preview: None,
            pane_grip: None,
            pane_handle: Default::default(),
            swipe_motion: Default::default(),
            space_swipe_motion: Default::default(),
            pane_menu: None,
            switch_drag: Default::default(),
            pane_drag: None,
            divider_drag_start: None,
            pane_drag_card: elaris_ui::Live::new([0.0, 0.0]),
            split_selection: None,
            tab_selection: Vec::new(),
            tab_drag: crate::ui::TabDragState::default(),
            settings_search: TextEdit::default(),
            layout_preview: Default::default(),
            expanded_search_groups: Vec::new(),
            clear_on_quit_expanded: false,
            route_editor: Default::default(),
            site_filter: TextEdit::default(),
            spaces_ui: Default::default(),
            container_editor: None,
            container_delete: None,
            space_actions_menu: None,
            containers: Default::default(),
            profile_directory: Vec::new(),
            profile_directory_revision: 0,
            profile_error: None,
            shortcut_filter: TextEdit::default(),
            settings_reset_confirm: false,
            sharing_editor: None,
            settings_highlight: None,
            press_ripples: Vec::new(),
            press_ripple_id: 0,
            open_dropdown: None,
            dropdown_generation: 0,
            #[cfg(elaris_ui = "linux")]
            restart_notice: false,
            quit_confirmation: false,
            #[cfg(elaris_ui = "linux")]
            titlebar: LinuxTitlebar::default(),
            storage,
            workers_started: false,
            #[cfg(any(
                all(feature = "update-preview", debug_assertions),
                all(target_os = "linux", feature = "linux-updates"),
                all(target_os = "macos", feature = "sparkle")
            ))]
            update_revision: 0,
            update_outline_trim: elaris_ui::Live::new([0.0, 0.0]),
            window_was_closed: false,
            pending_detach: false,
            merged_away: false,
            holds_transfer_profiles: false,
            launched: Default::default(),
            saved_session_revision: 0,
            mini: false,
            window_start: None,
            launch_link,
            #[cfg(feature = "ladybird-bridge")]
            profile_dir,
            config_file,
            default_download_directory,
            download_directory_override,
            configuration_issue,
            configuration_save_issue: None,
            default_browser: None,
            default_browser_error: None,
            default_browser_banner: None,
            #[cfg(feature = "ladybird-bridge")]
            storage_error: _storage_error,
            last_saved_session: initial_session.clone(),
            #[cfg(any(test, feature = "ladybird-bridge"))]
            restored_session_profiles: Default::default(),
            restored_windows,
            recoverable_windows,
            session_recovery_incomplete,
            history_page: HistoryPage::new(owner),
            archive: Default::default(),
            downloads_page: Default::default(),
            task_manager: Default::default(),
            extensions_page: Default::default(),
            memory_saver: Default::default(),
            window_active: None,
            search_engine_form: Default::default(),
            keyword_form: Default::default(),
            shortcut_recorder: Default::default(),
            window_title: None,
            zoom_menu: None,
            translate_menu: None,
            bookmarks: Default::default(),
            setup: None,
            bookmark_import: Default::default(),
            passport: Default::default(),
            zoom_chip: None,
            toasts: Default::default(),
            close_prompt: None,
            navigation_menu: None,
            reload_menu: None,
            context_menu: None,
            context_menu_openings: 0,
            native_menus: Default::default(),
            context_folder: None,
            context_new_tab: false,
            folder_style_picker: None,
            folder_close_prompt: None,
            folder_close_dont_ask: false,
            closed_toasts: Vec::new(),
            renaming_folder: None,
            folder_name_input: TextEdit::default(),
            renaming_tab: None,
            tab_name_input: TextEdit::default(),
            tab_name_start: String::new(),
            closed_layouts: Vec::new(),
            recently_closed: Vec::new(),
            closed_overflow: Default::default(),
            next_closed_order: 0,
            closing_tabs: Vec::new(),
            last_tab_closed: false,
            toolbar_customize: None,
        };
        state.browser.split_view_limit = state.settings.split_view_limit;
        state.browser.set_zoom_preferences(
            state.window_profile(),
            state.settings.page_zoom,
            &state.settings.site_zoom,
        );
        #[cfg(not(test))]
        state
            .browser
            .share_downloads(state.window_profile(), state.shared.downloads());
        {
            let has_storage = state.storage.is_some();
            state.bookmarks =
                super::bookmarks::BookmarksState::with_list(state.shared.bookmarks(has_storage));
            state.passport =
                super::passport::PassportState::with_shared(state.shared.passport(has_storage));
        }
        state.adopt_window_profile();
        state.browser.catalog = Arc::clone(&state.session_shared().sessions().catalog);
        state.sync_separate_favourites();
        if restore || start.is_some() {
            state.open_start_page(start, initial_session.as_ref());
        }
        if restore
            && start.is_none()
            && state.launch_link.is_none()
            && state.address_error.is_none()
        {
            state.ensure_horizontal_start_tab();
        }
        if let Some(start) = start {
            // The page opens in one window. The others stay saved for the next launch.
            let mut kept = state.take_restored_windows();
            // An address that could not open restored the first window here instead.
            if state.address_error.is_none() {
                if let Some(tab) = state.browser.active_tab() {
                    state.launched.set(Some(super::session::Launch {
                        tab: tab.id(),
                        link: start.to_owned(),
                        at: std::time::Instant::now(),
                        navigations: state.browser.navigations,
                        opened: state.session_snapshot(),
                    }));
                }
                // This window took the first one's pins, so only its other tabs are kept.
                if let Some(first) = initial_session.as_ref().and_then(beside_pins) {
                    kept.insert(0, first);
                }
                kept = kept_beside(kept, &state.session_snapshot());
            }
            for session in kept {
                let id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
                seed_window_session(&state.session_shared(), id, session);
            }
        } else if let Some(session) = initial_session {
            seed_window_session(&state.session_shared(), state.window_id, session);
        }
        if restore || start.is_some() {
            state.retire_default_profile();
        }
        #[cfg(any(test, feature = "ladybird-bridge"))]
        if restore {
            let restores = state.restores_own_default_cookies();
            state
                .session_shared()
                .launch_restores_cookies
                .store(restores, Ordering::Relaxed);
        }
        state.follow_keybindings();
        super::registry::note_window_profile(state.window_id, state.engine_owner().profile);
        state
    }

    /// Restore the profile on first use. A missing, deleted or fenced profile never falls
    /// back to another profile's storage.
    #[cfg(test)]
    pub(crate) fn new_window_for_profile(profile: ProfileId) -> Result<Self, String> {
        let mut state = crate::startup_perf::measure_once("application_state_construction", || {
            Self::build_inner(None, false, profile)
        });
        if state._profile.as_ref().map(|services| services.id()) != Some(profile) {
            super::unregister_window(state.window_id);
            #[cfg(feature = "ladybird-bridge")]
            if let Some(error) = state.storage_error.take() {
                return Err(error);
            }
            return Err("the Space’s data could not be opened".into());
        }
        {
            // A closed window's pins stay saved for the next launch. Without this, the first
            // save of this window would drop them.
            let shared = state.session_shared();
            let mut windows = shared.sessions();
            if let Some(closed) = windows.take_closed_with_pins() {
                windows.seed(NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed), closed);
            }
        }
        state.enter_preferred_space(profile);
        if state.browser.active_tab().is_none() {
            if let Err(error) = state.open_tab_in_front(InternalPage::NewTab.address()) {
                super::unregister_window(state.window_id);
                return Err(error.to_string());
            }
            state.open_omnibox(omnibox::Mode::New);
        }
        Ok(state)
    }

    pub(crate) fn new_window() -> Self {
        let mut state = Self::build(None, false);
        state.adopt_closed_pins();
        let result = state.select_start_space(false).and_then(|()| {
            let new_tab = InternalPage::NewTab.address();
            if !state
                .browser
                .active_tab()
                .is_some_and(|tab| tab.url == new_tab)
            {
                state.open_tab_in_front(new_tab)?;
            }
            Ok(())
        });
        state.open_omnibox(omnibox::Mode::New);
        state.address_error = result.err().map(|error| error.to_string());
        state
    }

    /// Brings in the pins of the last window if it has closed. That window's session
    /// stays saved under this one until this window's first save replaces it.
    pub(super) fn adopt_closed_pins(&mut self) {
        if self.browser.private {
            return;
        }
        let shared = self.session_shared();
        let closed = shared.sessions().take_closed_with_pins();
        if let Some(session) = closed {
            self.restore_persistent_tabs(&session);
            seed_window_session(&shared, self.window_id, session);
        }
    }

    pub(crate) fn open_related_window(
        &mut self,
        url: Option<&str>,
        private: bool,
        tx: &mut elaris_ui::Tx,
    ) {
        let window = self.related_window(url, private);
        self.show_related_window(window, tx);
    }

    /// Opens a link of the page in `source` in a window of that page's profile.
    pub(crate) fn open_link_window(
        &mut self,
        source: TabId,
        url: &str,
        private: bool,
        tx: &mut elaris_ui::Tx,
    ) {
        let window = self.link_window(source, url, private);
        self.show_related_window(window, tx);
    }

    /// Opens the saved history of this window's profile in a regular window, for a private window,
    /// which has none of its own.
    pub(crate) fn open_saved_history(&mut self, tx: &mut elaris_ui::Tx) {
        let window = self.saved_history_window();
        self.show_related_window(window, tx);
    }

    pub(super) fn saved_history_window(&self) -> Option<Self> {
        let window = self.empty_regular_window()?;
        Some(window.start_related(Some(InternalPage::History.address()), false))
    }

    fn show_related_window(&mut self, window: Option<Self>, tx: &mut elaris_ui::Tx) {
        if let Some(window) = window {
            crate::queue_browser_window(window, None);
        } else {
            self.toasts.show(tx, "Could not open a new window");
        }
    }

    pub(super) fn related_window(&self, url: Option<&str>, private: bool) -> Option<Self> {
        if url.is_none()
            && !private
            && !self.browser.private
            && self
                .session_shared()
                .sessions()
                .catalog
                .start_in()
                .is_some()
        {
            return Some(Self::new_window());
        }
        Some(self.empty_related_window()?.start_related(url, private))
    }

    pub(super) fn link_window(&self, source: TabId, url: &str, private: bool) -> Option<Self> {
        let page = self.browser.page(source)?;
        let mut window = self.empty_window_in(page.profile())?;
        if !private && !window.browser.private {
            window.adopt_closed_pins();
            window.enter_preferred_space(page.profile());
            let space = window.browser.active_space();
            match window.browser.restore_tab_into(
                url,
                "",
                false,
                crate::tab::TabSection::Regular,
                space,
                page.site(),
            ) {
                Ok(tab) => window.browser.activate_tab(tab),
                Err(error) => {
                    window.open_omnibox(omnibox::Mode::New);
                    window.address_error = Some(error.to_string());
                }
            }
            return Some(window);
        }
        Some(window.start_related(Some(url), private))
    }

    /// An explicit URL keeps the window's profile. A blank tab uses the Space on screen
    /// after restoring pins, even when those pins brought another Space with them.
    fn start_related(mut self, url: Option<&str>, private: bool) -> Self {
        if private && !self.browser.private {
            self.make_private();
        }
        let profile = self.browser.active_profile();
        self.adopt_closed_pins();
        if !self.browser.private {
            self.enter_preferred_space(profile);
        }
        if let Some(url) = url {
            if let Err(error) = self.open_tab_as(url, profile) {
                self.open_omnibox(omnibox::Mode::New);
                self.address_error = Some(error.to_string());
            }
        } else {
            if let Err(error) = self.open_tab_in_front(InternalPage::NewTab.address()) {
                self.address_error = Some(error.to_string());
            }
            self.open_omnibox(omnibox::Mode::New);
        }
        self
    }

    /// A window whose pages share the private session and leave no history or saved session.
    #[cfg(any(test, target_os = "macos"))]
    pub(crate) fn new_private_window() -> Self {
        let mut state = Self::build(None, false);
        state.discard_startup_tab();
        state.make_private();
        state
            .open_tab_in_front(InternalPage::NewTab.address())
            .expect("valid built-in New Tab route");
        state.open_omnibox(omnibox::Mode::New);
        state
    }

    /// A private window that opens `url` in its first tab.
    #[cfg(test)]
    pub(crate) fn new_private_window_with_url(url: &str) -> Self {
        let mut state = Self::build(None, false);
        state.omnibox.close();
        state.discard_startup_tab();
        state.make_private();
        if let Err(error) = state.browser.open_tab(url) {
            state.open_omnibox(omnibox::Mode::New);
            state.address_error = Some(error.to_string());
        }
        state
    }

    /// Drops the startup new tab `build` may have opened, so a window that
    /// opens its own URL starts empty.
    pub(super) fn discard_startup_tab(&mut self) {
        let startup: Vec<_> = self
            .browser
            .tabs()
            .iter()
            .map(crate::tab::Tab::id)
            .collect();
        for tab in startup {
            self.browser.close_tab(tab);
        }
    }

    /// Marks an empty window as private before any page opens in it.
    pub(crate) fn make_private(&mut self) {
        debug_assert!(self.browser.tabs().is_empty());
        self.browser.enter_private_mode();
        self.browser.catalog = Arc::default();
        mark_private_window(self.window_id);
    }

    /// A detached tab must land in an empty window of its own profile and privacy mode.
    pub(super) fn new_window_for_detach(&self) -> Option<Self> {
        self.empty_related_window()
    }

    /// An empty window of `profile` in this window's privacy mode. None when that profile cannot
    /// open, and for another profile than a private window's own.
    pub(super) fn empty_window_in(&self, profile: ProfileId) -> Option<Self> {
        if profile == self.window_profile() {
            return self.empty_related_window();
        }
        if self.browser.private {
            return None;
        }
        let mut window = Self::build_inner(None, false, profile);
        if window.window_profile() != profile {
            super::unregister_window(window.window_id);
            return None;
        }
        window.discard_startup_tab();
        window.omnibox.close();
        Some(window)
    }

    pub(super) fn empty_related_window(&self) -> Option<Self> {
        let mut state = self.empty_regular_window()?;
        if self.browser.private {
            state.make_private();
        }
        Some(state)
    }

    /// An empty window of this window's profile that is not private, even when this one is.
    pub(super) fn empty_regular_window(&self) -> Option<Self> {
        let mut state = Self::build_state(
            None,
            false,
            Some(Arc::clone(&self.shared)),
            self._profile.clone().map(Ok),
        );
        if !Arc::ptr_eq(&self.shared, &state.shared) {
            super::unregister_window(state.window_id);
            return None;
        }
        state.discard_startup_tab();
        state.omnibox.close();
        Some(state)
    }

    /// An additional window restored from the application's session file. Its spaces open the
    /// profiles they name; a window whose session cannot be used opens nothing.
    pub(crate) fn new_window_from_session(&self, session: Session) -> Option<Self> {
        self.window_from_session(session, |state, session| {
            state.extension_window.startup = self.extension_window.startup.clone();
            if state.app_setting(|settings| settings.startup) == StartupMode::RestoreSession {
                state.restore_session(session);
            } else {
                state.restore_persistent_tabs(session);
            }
        })
    }

    /// A window for each of `sessions` with all its tabs, whatever the startup setting, saved
    /// with the open windows. History cleared since the offer was made stays out.
    pub(super) fn recover_windows(&self, mut sessions: Vec<Session>) -> Vec<Self> {
        let Some(storage) = self.session_storage() else {
            return Vec::new();
        };
        super::space_profiles::drop_cleared_history(&storage, &mut sessions);
        sessions
            .into_iter()
            .filter_map(|session| self.reopen_window(session))
            .collect()
    }

    /// A window for every saved window `wanted` picks that this launch left closed, saved with the
    /// open ones. A window that cannot open stays saved and closed.
    pub(super) fn reopen_skipped_windows(&self, wanted: impl Fn(&Session) -> bool) -> Vec<Self> {
        let shared = self.session_shared();
        let skipped: Vec<_> = shared
            .sessions()
            .skipped()
            .filter(|session| wanted(session))
            .cloned()
            .collect();
        skipped
            .into_iter()
            .filter_map(|session| {
                // Out of the closed ones first, so its first save holds it once.
                if !shared.sessions().take_skipped(&session) {
                    return None;
                }
                let window = self.reopen_window(session.clone());
                if window.is_none() {
                    shared.sessions().guard_skipped([session]);
                }
                window
            })
            .collect()
    }

    fn reopen_window(&self, session: Session) -> Option<Self> {
        let mut window = self.window_from_session(session, Self::restore_session)?;
        window.persist_session();
        Some(window)
    }

    fn window_from_session(
        &self,
        session: Session,
        restore: impl FnOnce(&mut Self, &Session),
    ) -> Option<Self> {
        let mut state = self.empty_related_window()?;
        let Some(session) = state.restorable(&session) else {
            super::unregister_window(state.window_id);
            return None;
        };
        state.omnibox.close();
        restore(&mut state, &session);
        state.last_saved_session = Some(session.clone());
        state.ensure_horizontal_start_tab();
        seed_window_session(&state.session_shared(), state.window_id, session);
        Some(state)
    }

    pub(super) fn ensure_horizontal_start_tab(&mut self) {
        if self.horizontal_tabs() && self.browser.active_tab().is_none() {
            match self.open_tab_in_front(InternalPage::NewTab.address()) {
                Ok(_) => self.sync_omnibox_tab(),
                Err(error) => self.address_error = Some(error.to_string()),
            }
        }
    }

    pub(crate) fn take_restored_windows(&mut self) -> Vec<Session> {
        std::mem::take(&mut self.restored_windows)
    }

    pub(super) fn open_start_page(&mut self, start: Option<&str>, session: Option<&Session>) {
        let restore_tabs = start.is_none()
            && self.app_setting(|settings| settings.startup) == StartupMode::RestoreSession;
        if let Some(session) = session {
            if restore_tabs {
                self.restore_session(session);
            } else {
                self.restore_persistent_tabs(session);
            }
        }
        let opened = self
            .adopt_default_profile()
            .and_then(|()| self.select_start_space(restore_tabs))
            .and_then(|()| {
                start
                    .map(|address| self.open_start_argument(address))
                    .transpose()
            });
        if let Err(error) = opened {
            // A deferred external link must not retry in a mini window with other containers.
            self.launch_link = None;
            if start.is_some()
                && let Some(session) = session
            {
                self.discard_startup_tab();
                self.restore_session(session);
            }
            self.open_omnibox(omnibox::Mode::New);
            self.address_error = Some(error.to_string());
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn open_launch_args(
        &mut self,
        launch: elaris_ui::LaunchArgs,
        tx: &mut elaris_ui::Tx,
    ) {
        // Registering on_open_args also takes over launches without a page from on_reopen.
        let Some(input) = forwarded_page(&launch.args) else {
            if let Some(window) = super::registry::ordinary_native_window() {
                window.open();
            } else {
                crate::open_browser_window();
            }
            return;
        };
        if let Some(url) = super::mini::web_address(input) {
            // Rune also calls on_open_url unless leading whitespace hid the scheme.
            if input.starts_with(char::is_whitespace) {
                super::open_external_url(self, &url, tx);
            }
            return;
        }
        // The address bar accepts spaces in paths, but an invalid host must not open a tab.
        let trimmed = input.trim();
        if let Some(authority) = super::mini::web_authority(trimmed)
            && (authority.is_empty()
                || trimmed.chars().any(char::is_control)
                || reqwest::Url::parse(trimmed).is_err())
        {
            self.toasts.show(tx, "Invalid web address");
            return;
        }
        if !self.has_spaces() {
            if let Some(handle) = super::registry::ordinary_handle() {
                handle.update(move |state, tx| state.open_launch_args(launch, tx));
            } else {
                let mut window = Self::build(None, false);
                window.adopt_closed_pins();
                window.open_start_page(Some(input), None);
                crate::queue_browser_window(window, None);
            }
            return;
        }
        match self.open_start_argument(input) {
            Ok(_) => super::focus_opened_tab(self, tx),
            Err(error) => self.toasts.show(tx, error.to_string()),
        }
        if let Some(window) = super::native_window(self.window_id) {
            window.open();
        }
    }

    /// Opens the page or search given on the command line, read as the address bar reads what is
    /// typed into it.
    fn open_start_argument(&mut self, start: &str) -> Result<TabId, crate::browser::Error> {
        let url = match omnibox::destination_for_input(start) {
            Ok(Destination::Url(url)) => url,
            Ok(Destination::Search(query)) => {
                let (settings, engine) = self.plain_search(self.browser.active_profile());
                settings.search_url_with(engine, &query)
            }
            Err(error) => return Err(crate::browser::Error::Address(error)),
        };
        self.open_tab_in_front(&url)
    }
}

/// Rune forwards raw arguments. Its startup parser sets process-wide state and can exit.
#[cfg(target_os = "linux")]
fn forwarded_page(args: &[std::ffi::OsString]) -> Option<&str> {
    use elaris_ui::tooling::{FlagValue, flags};

    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        let arg = arg.to_str()?;
        let Some(flag) = flags()
            .iter()
            .find(|flag| flag.name == arg || flag.short == Some(arg))
        else {
            return Some(arg);
        };
        args.next_if(|next| match flag.value {
            FlagValue::Required(_) => true,
            FlagValue::Optional("CORNER") => matches!(
                next.to_str(),
                Some("top" | "top-left" | "top-right" | "bottom" | "bottom-left" | "bottom-right")
            ),
            FlagValue::Optional(_) => !next.as_encoded_bytes().starts_with(b"--"),
            _ => false,
        });
    }
    None
}

#[derive(Default)]
struct LaunchSessions {
    /// The windows to reopen.
    windows: Vec<Session>,
    /// Saved windows that stay closed.
    skipped: Vec<Session>,
    /// Older windows that open only if the user asks.
    recoverable: Vec<Session>,
    /// Whether some profile's older windows could not be read.
    recovery_incomplete: bool,
    /// The other profiles whose own session files were read, held open until the window that shows
    /// their spaces has taken them.
    opened: Vec<Arc<crate::profiles::ProfileServices>>,
}

fn launch_sessions(
    storage: &storage::Storage,
    restore: bool,
    profile: ProfileId,
) -> LaunchSessions {
    use storage::SessionMigration;
    if !restore {
        return LaunchSessions::default();
    }
    let mut skipped = storage.take_skipped_windows();
    if profile != ProfileId::DEFAULT {
        return LaunchSessions {
            skipped,
            ..LaunchSessions::default()
        };
    }
    let mut windows = storage.take_sessions().unwrap_or_default();
    let mut recoverable = Vec::new();
    let mut recovery_incomplete = false;
    let mut opened = Vec::new();
    let commit = |windows: &[Session], skipped: &[Session]| {
        let mut merged: WindowSessions = windows.iter().cloned().collect();
        merged.catalog = Arc::clone(&storage.space_catalog);
        merged.guard_skipped(skipped.iter().cloned());
        storage.commit_merged_session(&merged)
    };
    let merged = match storage.session_migration() {
        // Commit before an external link can replace the launch window. Retry incomplete
        // migrations on the next launch without overwriting the original sessions.
        SessionMigration::Pending => {
            let complete = super::space_profiles::fold_profile_sessions(
                &mut windows,
                &mut skipped,
                &mut opened,
            );
            super::space_profiles::drop_cleared_history(storage, &mut windows);
            super::space_profiles::drop_cleared_history(storage, &mut skipped);
            if !complete {
                storage.hold_session_file();
                false
            } else if let Err(error) = commit(&windows, &skipped) {
                storage.hold_session_file();
                elaris_core::log::error!(
                    "storage",
                    "cannot save the merged window sessions: {error}"
                );
                false
            } else {
                true
            }
        }
        SessionMigration::Unrecorded => true,
        SessionMigration::Done => false,
        SessionMigration::SnapshotLost => {
            elaris_core::log::warn!("storage", "the merged window sessions are missing");
            recoverable = std::mem::take(&mut windows);
            let mut closed = std::mem::take(&mut skipped);
            if !(recoverable.is_empty() && closed.is_empty())
                && let Err(error) = storage.keep_unmerged_session()
            {
                storage.hold_session_file();
                elaris_core::log::error!("storage", "cannot keep the older session file: {error}");
            }
            recovery_incomplete = !super::space_profiles::fold_profile_sessions(
                &mut recoverable,
                &mut closed,
                &mut opened,
            );
            recoverable.append(&mut closed);
            super::space_profiles::drop_cleared_history(storage, &mut recoverable);
            false
        }
    };
    // Unrecorded, the next launch finds the merged file and tries again.
    if merged && let Err(error) = storage.record_session_migration() {
        elaris_core::log::error!("storage", "cannot record the session migration: {error}");
    }
    LaunchSessions {
        windows,
        skipped,
        recoverable,
        recovery_incomplete,
        opened,
    }
}

#[cfg(not(test))]
fn resolve_paths() -> std::io::Result<storage::Paths> {
    #[cfg(all(target_os = "macos", feature = "sparkle-test-feed"))]
    {
        let executable = std::env::current_exe()?;
        let install_dir = executable.ancestors().nth(4).ok_or_else(|| {
            std::io::Error::other("Sparkle fixture requires an application bundle")
        })?;
        if executable
            .ancestors()
            .nth(3)
            .and_then(std::path::Path::file_name)
            != Some(std::ffi::OsStr::new("Elaris Sparkle Fixture.app"))
        {
            return Err(std::io::Error::other(
                "Sparkle fixture requires an isolated application bundle",
            ));
        }
        storage::Paths::resolve_with(
            elaris_core::paths::Platform::MacOs,
            Some(&install_dir.join("profile")),
            None,
            None,
            None,
            None,
            true,
        )
    }
    #[cfg(not(all(target_os = "macos", feature = "sparkle-test-feed")))]
    storage::Paths::resolve()
}
