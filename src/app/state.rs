// SPDX-License-Identifier: GPL-3.0-only

//! The `AppState` struct: the state each Rune window holds, and the record of recently closed tabs.

#[cfg(elaris_ui = "linux")]
use super::LinuxTitlebar;
use super::clear_data;
use super::downloads_page::DownloadsPage;
use super::extensions::ExtensionsPage;
use super::history::HistoryPage;
use super::mini::WindowStart;
use super::omnibox_actions::SuggestionCacheKey;
use super::tabs;
use super::task_manager::TaskManagerPage;
use crate::browser::Browser;
use crate::browser::folders::Node;
use crate::omnibox;
use crate::storage::Storage;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::SidebarState;
use elaris_core::context::ProfileId;
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::Settings;
use elaris_core::shared_settings::SettingsGroup;
use elaris_session::Session;
use elaris_ui::{PointerPress, TextEdit};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;

/// The window's title when the page has none.
pub(crate) const APP_NAME: &str = "Elaris";
pub(super) const RECENTLY_CLOSED_LIMIT: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentlyClosedTab {
    pub(super) id: TabId,
    pub(super) url: String,
    pub(super) title: String,
    pub(super) favicon: Option<std::sync::Arc<elaris_session::SessionFavicon>>,
    pub(super) section: TabSection,
    pub(super) pinned_page: Option<elaris_session::PinnedPage>,
    pub(super) custom_title: Option<String>,
    /// The profile it browsed with, which it reopens in.
    pub(super) profile: elaris_core::context::ProfileId,
    pub(super) container: elaris_core::context::ContainerId,
    /// Reopening puts the tab back in this folder when it is still open in the same section.
    pub(super) folder: Option<FolderId>,
    pub(super) space: elaris_session::spaces::SpaceId,
    /// The space a favourite is kept in while favourites are separate, even if they were shared
    /// when it closed.
    pub(super) favourite_space: Option<elaris_session::spaces::SpaceId>,
    /// Targets close right to left, so the next node survives the group. Keep both
    /// neighbours for overlapping closes and the slot for when neither survives.
    pub(super) neighbours: Rc<Cell<[Option<Node>; 2]>>,
    pub(super) slot: usize,
    /// Set once this entry is reopened. Clones share it, so a folder's Undo can tell which of
    /// its tabs came back already and which entry in the list is its own.
    pub(super) reopened: Rc<Cell<bool>>,
    /// When it joined the list; newer entries count higher. A folder's Undo merges entries
    /// back by it.
    pub(super) order: u64,
}

impl RecentlyClosedTab {
    pub(super) fn from_tab(tab: &Tab, browser: &Browser) -> Self {
        let space = if tab.section() == TabSection::Favourite {
            browser
                .favourite_home(tab)
                .unwrap_or_else(|| browser.active_space())
        } else {
            tab.space()
        };
        let mut siblings = Self::siblings(browser, tab.section(), tab.folder(), space);
        let mut previous = None;
        let slot = siblings.position(|node| {
            if node == Node::Tab(tab.id()) {
                return true;
            }
            previous = Some(node);
            false
        });
        let neighbours = [previous, siblings.next()];
        Self {
            id: tab.id(),
            neighbours: Rc::new(Cell::new(neighbours)),
            space,
            favourite_space: tab.favourite_space(),
            slot: slot.unwrap_or(usize::MAX),
            url: tab.url.clone(),
            title: tab.title.clone(),
            favicon: tab.favicon_data.clone(),
            section: tab.section(),
            pinned_page: tab.pinned_page().cloned(),
            custom_title: tab.custom_title().map(str::to_owned),
            profile: tab.profile(),
            container: tab.container_id(),
            folder: tab.folder(),
            reopened: Rc::default(),
            order: 0,
        }
    }

    pub(super) fn siblings(
        browser: &Browser,
        section: TabSection,
        folder: Option<FolderId>,
        space: elaris_session::spaces::SpaceId,
    ) -> impl Iterator<Item = Node> + '_ {
        let favourites = (section == TabSection::Favourite)
            .then(|| browser.section_tabs(section).map(|tab| Node::Tab(tab.id())));
        let nodes = folder.and_then(|id| browser.folder(id)).map_or_else(
            || browser.space_root(section, space),
            |folder| &folder.children[..],
        );
        favourites
            .into_iter()
            .flatten()
            .chain(nodes.iter().copied())
    }

    /// Whether `other` is a clone of this very entry, not just one that looks the same.
    pub(super) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.reopened, &other.reopened)
    }
}

/// A temporary ripple, anchored to an opted-in interactable's press point.
pub(crate) struct PressRipple {
    pub(crate) key: String,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) radius: f32,
    pub(crate) scale: elaris_ui::Live<f32>,
    pub(crate) opacity: elaris_ui::Live<f32>,
    pub(crate) id: u64,
    pub(crate) started: f64,
    pub(crate) until: f64,
}

type BookmarkHintCache = ((ProfileId, u64, Option<u64>), Rc<[omnibox::BookmarkHint]>);

/// State for one Rune window. Its Browser owns its tabs; process services are shared separately.
pub(crate) struct AppState {
    pub(crate) window_id: u64,
    pub(super) extension_window: super::extension_windows::Window,
    /// The window a profile switch opened, and since when this one waits for it to be ready
    /// before it closes.
    pub(super) profile_switch: Option<(elaris_ui::WindowHandle, std::time::Instant)>,
    /// The profile the user confirmed deleting, and when, until its last writes finish.
    pub(super) profile_deletion: Option<(ProfileId, std::time::Instant)>,
    /// A profile switch asked this window to close once its replacement was ready.
    pub(super) replaced_by_window: bool,
    pub(crate) omnibox: omnibox::State,
    pub(crate) gallery: crate::ui::internal::Gallery,
    pub(super) bookmark_hint_cache: RefCell<Option<BookmarkHintCache>>,
    /// The last omnibox suggestions, with every input they were computed from, so a frame that
    /// changed none of them reuses the result instead of recomputing it.
    pub(crate) suggestion_cache: RefCell<Option<(SuggestionCacheKey, Rc<[omnibox::Suggestion]>)>>,
    pub(super) omnibox_history_revision: Option<(ProfileId, (u64, u64))>,
    /// The open Clear Browsing Data dialog.
    pub(crate) clear_data: Option<clear_data::ClearDataDialog>,
    /// Why the last Clear Browsing Data request of a profile failed.
    pub(super) clear_data_failures: HashMap<ProfileId, String>,
    /// The parts of each profile's Clear Browsing Data request that have not answered yet.
    pub(super) clear_data_answers: Vec<clear_data::ClearAnswer>,
    /// Where the engine tells how the last request to clear a site page's cache went.
    pub(crate) cache_clear_answer: Option<Receiver<Result<(), String>>>,
    /// The content-blocking dialog currently open in Settings.
    pub(crate) content_blocking_dialog: Option<super::ContentBlockingDialog>,
    pub(crate) shields: crate::shields::Window,
    /// Validation or import error shown in the content-blocking dialog.
    pub(crate) content_blocking_error: Option<String>,
    /// A selected filter list being read away from the UI thread.
    pub(crate) filter_file_import: elaris_ui::Latest<Result<(String, String), String>>,
    /// Draft URL for a custom filter subscription.
    pub(crate) content_blocking_url: TextEdit,
    /// Draft custom content-blocking rules.
    pub(crate) custom_content_blocker_filters: TextEdit,
    /// Custom subscriptions and imported lists in this profile's Shields cache.
    pub(crate) custom_content_blocker_lists: Vec<elaris::engine_api::CustomContentBlockerList>,
    /// Checks a proposed ruleset against the supported syntax off the UI thread.
    pub(crate) custom_filter_validation: elaris_ui::Latest<(String, Result<(), String>)>,
    /// The page that can undo the last picker edit and its toast once storage confirms it.
    pub(super) filter_undo: Option<(TabId, Option<u64>)>,
    pub(super) filter_save: Option<super::content_blocking::FilterSave>,
    pub(super) filter_editor_original: Option<String>,
    pub(super) shields_picker: Option<super::shields_picker::Picker>,
    /// Clock guards for website permission prompts and fullscreen.
    pub(crate) page_guards: crate::ui::permission_prompt::Guards,
    pub(super) fullscreen: super::fullscreen::PageFullscreen,
    #[cfg(target_os = "linux")]
    pub(crate) window_size: Option<crate::platform::window_size::WindowSize>,
    #[cfg(target_os = "linux")]
    pub(super) requested_backdrop: Option<elaris_ui::WindowBackdrop>,
    #[cfg(target_os = "linux")]
    pub(crate) compositor: crate::platform::linux::appearance::Compositor,
    /// Whether the floating Find in Page bar is mounted.
    pub(crate) find_open: bool,
    pub(crate) tab_switcher: Option<crate::ui::tab_switcher::Switcher>,
    /// The active tab's find input. Each tab separately remembers its last query.
    pub(crate) find_input: TextEdit,
    /// The font family the interface was last given, so a change applies once.
    pub(crate) applied_font: Option<String>,
    /// The tab whose query currently backs the floating bar.
    pub(crate) find_tab: Option<TabId>,
    /// The tab the omnibox's state belongs to; see `sync_omnibox_tab`.
    pub(crate) omnibox_tab: Option<TabId>,
    /// The active tab, if any, that the page menus, site controls and address error belong to; see
    /// `sync_page_ui`. Unset until the window's first page is noted.
    pub(crate) page_ui_tab: Option<Option<TabId>>,
    /// Identifies asynchronous selected-text reads so previous tabs cannot seed this query.
    pub(super) find_selection_request: u64,
    pub(crate) settings: Settings,
    /// The settings, permissions and downloads this window shares with the other windows of the
    /// active space's profile.
    pub(crate) shared: std::sync::Arc<crate::profiles::ProfileShared>,
    /// The active space's profile. Its storage stays open while this window exists.
    pub(super) _profile: Option<std::sync::Arc<crate::profiles::ProfileServices>>,
    /// Every profile this window's spaces browse with, kept open while the window exists.
    pub(super) represented: std::collections::HashMap<
        elaris_core::context::ProfileId,
        std::sync::Arc<crate::profiles::ProfileServices>,
    >,
    /// Last revision of the profile's settings copied into this window.
    pub(super) shared_settings_revision: u64,
    /// The groups every profile shares, as this window last drew them.
    pub(super) seen_shared_groups:
        std::collections::BTreeSet<elaris_core::shared_settings::SettingsGroup>,
    /// Last settings revision of each other represented profile whose zoom its tabs follow.
    pub(super) represented_settings_revisions:
        std::collections::HashMap<elaris_core::context::ProfileId, u64>,
    /// What this window last read of each other represented profile's filters.
    pub(super) represented_shields:
        std::collections::HashMap<elaris_core::context::ProfileId, crate::shields::Window>,
    /// Last revision of the profile's permissions copied into this window.
    pub(super) shared_permissions_revision: u64,
    /// The last measured size of the persistent web profile and browsing history.
    pub(crate) browsing_data_size_bytes: Option<u64>,
    /// The last value observed on the privacy page, shared across profile boundaries.
    pub(super) displayed_gpc: Option<bool>,
    /// When the active privacy settings page should request another size measurement.
    pub(super) browsing_data_refresh_at: f64,
    /// Why the last submitted query could not be opened, until the next is.
    pub(crate) address_error: Option<String>,
    pub(crate) browser: Browser,
    /// Whether the downloads panel is open.
    pub(crate) downloads_open: bool,
    pub(super) download_dialog_open: bool,
    pub(crate) feedback: super::feedback::Feedback,
    /// Whether the keyboard shortcut cheatsheet is open.
    pub(crate) shortcut_cheatsheet_open: bool,
    /// Selected action in the shortcut cheatsheet.
    pub(crate) shortcut_cheatsheet_selected: usize,
    /// The sidebar's recent-downloads shelf: what holds it on screen.
    pub(crate) downloads_shelf: crate::ui::DownloadsShelf,
    /// Whether the site controls popover is mounted.
    pub(crate) site_permissions_open: bool,
    /// Bounds of the site controls button in screen points for the native popover.
    #[cfg(elaris_ui = "macos")]
    pub(crate) site_controls_anchor: Option<[f32; 4]>,
    /// The Customize popover, while open.
    pub(crate) customize: Option<crate::ui::customize::Customize>,
    /// The strength each space's own grain had when Settings last turned it off, to turn it back on at.
    /// A space theme saves only the strength, so this lasts as long as the window.
    pub(super) space_grain: HashMap<elaris_session::spaces::SpaceId, u8>,
    /// Customize Toolbar, while the page area shows its workbench.
    pub(crate) toolbar_customize: Option<crate::ui::toolbar::Customizing>,
    /// The page currently shown inside the site controls popover.
    pub(crate) site_controls_page: crate::site_controls::SiteControlsPage,
    /// The site action showing its confirmation, and when it returns to its glyph on the window clock.
    pub(crate) site_action_done: Option<(crate::site_controls::SiteControlAction, f64)>,
    /// Per-origin permission choices loaded from config.toml.
    pub(crate) permission_store: PermissionStore,
    pub(crate) page_menu: crate::ui::PageMenuState,
    /// Prepares images the window copies off the UI thread, waking it when one is ready.
    pub(crate) images: elaris_ui::ImageCache,
    /// An image Copy Image asked for, copied once Rune has prepared it.
    pub(crate) copying_image: Option<elaris_ui::Image>,
    pub(crate) form_picker: Option<crate::ui::form_picker::ActivePicker>,
    /// Last host preference, sampled at the window root for callbacks between frames.
    pub(crate) system_reduced_motion: Cell<bool>,
    pub(super) webpage_theme: super::webpage_theme::WebpageTheme,
    pub(crate) webpage_tint: crate::ui::theme::WebpageTint,
    /// The window is driven by touch, so what a pointer reveals on hover shows without it.
    pub(crate) hover_none: Cell<bool>,
    pub(crate) sidebar: SidebarState,
    pub(crate) hover_highlight: Option<crate::ui::components::hover_highlight::Target>,
    /// The animated icon under the pointer, which plays its motion glyph.
    pub(crate) animated_icon_hover: Option<String>,
    /// The icon whose pointer press is currently held.
    pub(crate) animated_icon_pressed: Option<String>,
    /// Motion glyphs stay mounted until their current SMIL run has finished.
    pub(crate) animated_icon_runs: HashMap<String, crate::ui::components::animated_icon::Run>,
    pub(crate) animated_icon_sequence: u64,
    pub(crate) context_menu_highlight: Option<String>,
    /// The menu key and row index for the open in-window submenu.
    pub(crate) open_menu_submenu: Option<(String, usize)>,
    /// The menu row focus was last seen on, so polls only follow focus changes.
    pub(crate) context_menu_focus: Option<String>,
    pub(crate) split_rect: [f32; 4],
    pub(crate) peek_presentation: crate::ui::peek::Presentation,
    pub(crate) split_preview: Option<crate::ui::viewport::DropPreview>,
    /// The split pane whose handle shows, the pointer being near its top.
    pub(crate) pane_grip: Option<usize>,
    /// Whether the focused pane's handle shows after focus moved to it.
    pub(crate) pane_handle: crate::ui::viewport::PaneHandle,
    pub(crate) swipe_motion: Box<crate::ui::viewport::SwipeMotion>,
    pub(crate) space_swipe_motion: Box<crate::ui::viewport::SwipeMotion>,
    /// The tab whose split pane menu is open.
    pub(crate) pane_menu: Option<TabId>,
    pub(crate) pane_drag: Option<crate::ui::viewport::PaneDrag>,
    /// The split as a divider press found it. A cancelled drag puts the stored split back to it
    /// while only that divider has changed.
    pub(crate) divider_drag_start: Option<crate::browser::split::Split>,
    /// Where the card of a dragged pane sits in the window, moved without rebuilding the view.
    pub(crate) pane_drag_card: elaris_ui::Live<[f32; 2]>,
    pub(crate) split_selection: Option<TabId>,
    /// Tabs picked with Ctrl-click (Cmd-click on macOS) or Shift-click, cleared by the next plain
    /// activation. A Shift-click selects from the last one.
    pub(crate) tab_selection: Vec<TabId>,
    pub(crate) tab_drag: crate::ui::TabDragState,
    /// The query typed into Settings' search field.
    pub(crate) settings_search: TextEdit,
    pub(crate) expanded_search_groups: Vec<&'static str>,
    pub(crate) clear_on_quit_expanded: bool,
    pub(crate) route_editor: super::link_routes::RouteEditor,
    pub(super) launch_link: Option<String>,
    /// The host filter above Settings' list of saved site settings.
    pub(crate) site_filter: TextEdit,
    pub(crate) spaces_ui: super::space_actions::SpaceUi,
    pub(crate) profile_editor: bool,
    pub(crate) container_editor: Option<elaris_core::context::ProfileId>,
    pub(crate) container_delete: Option<(
        elaris_core::context::ProfileId,
        elaris_core::context::ContainerId,
    )>,
    pub(super) containers: super::containers::Directory,
    pub(crate) profile_picker_open: bool,
    pub(crate) profile_target: Option<elaris_core::context::ProfileId>,
    pub(crate) profile_color: Option<String>,
    pub(crate) profile_icon: Option<String>,
    pub(crate) profile_actions_menu: Option<elaris_core::context::ProfileId>,
    pub(crate) profile_name: TextEdit,
    /// The profile whose deletion the settings page is asking to confirm.
    pub(crate) profile_delete_confirm: Option<elaris_core::context::ProfileId>,
    /// The profiles as last read, for the switcher and the window's own identity. Reading them is
    /// a read of the registry file and opens no profile.
    pub(crate) profile_directory: Vec<elaris_core::profiles::ProfileInfo>,
    pub(super) profile_directory_revision: u64,
    /// Why the last profile operation failed, until the next one.
    pub(crate) profile_error: Option<String>,
    /// The filter above Settings' list of keyboard shortcuts.
    pub(crate) shortcut_filter: TextEdit,
    /// Settings is asking whether to put every setting back to its default.
    pub(crate) settings_reset_confirm: bool,
    /// The groups picked in the shared settings dialog while it is open.
    pub(crate) sharing_editor: Option<BTreeSet<SettingsGroup>>,
    pub(crate) settings_highlight: Option<(String, super::settings_search::Highlight)>,
    /// Active ripples for interactables that opt into the shared press feedback.
    pub(crate) press_ripples: Vec<PressRipple>,
    pub(crate) press_ripple_id: u64,
    /// Stable key of the one expanded dropdown in this window.
    pub(crate) open_dropdown: Option<&'static str>,
    /// A deferred platform result belongs to one opening, not just a widget's stable key.
    pub(super) dropdown_generation: u64,
    /// The interface font picker search text, and the installed families it lists,
    /// read from the system the first time it opens.
    pub(crate) font_search: TextEdit,
    pub(crate) installed_fonts: Vec<String>,
    /// The search text of a long "Move to" folder list in the sidebar menu.
    pub(crate) folder_move_search: TextEdit,
    /// The window frame setting changed and applies the next time Elaris opens.
    #[cfg(elaris_ui = "linux")]
    pub(crate) restart_notice: bool,
    /// Linux asks before the last window closes with tabs open; macOS uses its native quit alert.
    pub(crate) quit_confirmation: bool,
    #[cfg(elaris_ui = "linux")]
    pub(crate) titlebar: LinuxTitlebar,
    pub(super) storage: Option<std::sync::Arc<Storage>>,
    pub(super) workers_started: bool,
    #[cfg(any(
        all(feature = "update-preview", debug_assertions),
        all(target_os = "linux", feature = "linux-updates"),
        all(target_os = "macos", feature = "sparkle")
    ))]
    pub(super) update_revision: u64,
    pub(crate) update_outline_trim: elaris_ui::Live<[f32; 2]>,
    /// Whether this window was closed before the application shut down.
    pub(super) window_was_closed: bool,
    pub(super) pending_detach: bool,
    pub(super) merged_away: bool,
    /// Profiles this window opened to receive a tab move, let go once no move involves it.
    pub(super) holds_transfer_profiles: bool,
    /// The page an outside launch opened, until a snapshot finds the window changed.
    pub(super) launched: std::cell::Cell<Option<super::session::Launch>>,
    /// Browser revision represented by `last_saved_session`.
    pub(super) saved_session_revision: u64,
    /// Whether this is a compact single-page window rather than a full browser window.
    pub(super) mini: bool,
    /// What a window opens as soon as it can.
    pub(super) window_start: Option<WindowStart>,
    #[cfg(feature = "ladybird-bridge")]
    pub(super) profile_dir: Option<PathBuf>,
    pub(super) config_file: Option<PathBuf>,
    pub(super) default_download_directory: PathBuf,
    pub(super) download_directory_override: Option<PathBuf>,
    pub(crate) configuration_issue: Option<String>,
    pub(crate) configuration_save_issue: Option<std::sync::Arc<str>>,
    /// Whether Elaris is the default web browser, as last read from the system.
    pub(crate) default_browser: Option<bool>,
    /// Why the last request to become the default browser failed, until the next request.
    pub(crate) default_browser_error: Option<String>,
    pub(crate) default_browser_banner: Option<super::DefaultBrowserBanner>,
    #[cfg(feature = "ladybird-bridge")]
    pub(super) storage_error: Option<String>,
    pub(super) last_saved_session: Option<Session>,
    /// The profiles whose saved web pages this window restored, which need the session cookies
    /// they were left with.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(super) restored_session_profiles:
        std::collections::HashSet<(ProfileId, elaris_core::context::ContainerId)>,
    pub(super) restored_windows: Vec<Session>,
    /// Windows from before profiles shared one session file, which has since gone missing. They
    /// open only if the user asks.
    pub(super) recoverable_windows: Vec<Session>,
    /// Whether some profile's older windows could not be read, so the ones above are not all.
    pub(super) session_recovery_incomplete: bool,
    pub(crate) history_page: HistoryPage,
    pub(super) archive: super::archive::ArchiveState,
    pub(crate) downloads_page: DownloadsPage,
    pub(crate) task_manager: TaskManagerPage,
    pub(crate) extensions_page: ExtensionsPage,
    pub(crate) memory_saver: super::memory_saver::MemorySaverState,
    /// Whether this window was last visible and active for page rendering.
    pub(super) window_active: Option<bool>,
    pub(crate) search_engine_form: super::search_engines::SearchEngineForm,
    pub(crate) keyword_form: super::search_engines::KeywordForm,
    pub(crate) shortcut_recorder: super::keyboard::ShortcutRecorder,
    /// The page title the window shows.
    pub(super) window_title: Option<String>,
    pub(crate) zoom_menu: Option<(TabId, crate::ui::ZoomAnchor)>,
    /// The tab whose translate menu is open in the address field.
    pub(crate) translate_menu: Option<TabId>,
    pub(crate) bookmarks: super::bookmarks::BookmarksState,
    /// Importing bookmarks from other browsers, and the page that offers it.
    pub(crate) setup: Option<super::onboarding::Setup>,
    pub(crate) bookmark_import: super::bookmark_import::BookmarkImport,
    /// The profile's Passport and its dialogs.
    pub(crate) passport: super::passport::PassportState,
    /// The tab whose zoom chip shows, and the clock time it hides.
    pub(crate) zoom_chip: Option<(TabId, f64)>,
    /// The toasts on screen, shown over the window.
    pub(crate) toasts: crate::toast::Toasts,
    /// The pinned tab or favourite the close shortcut last asked about, and the toast asking.
    pub(crate) close_prompt: Option<(TabId, u64)>,
    pub(crate) navigation_menu: Option<(TabId, PointerPress)>,
    pub(crate) reload_menu: Option<(TabId, PointerPress)>,
    pub(super) context_menu: Option<(Option<TabId>, PointerPress)>,
    /// How many times a sidebar menu has opened. The keyboard opens a row's menu at the same place
    /// every time, so only this tells two of them apart.
    pub(super) context_menu_openings: u64,
    pub(crate) native_menus: crate::ui::components::menu::NativeMenus,
    /// The folder the open sidebar menu is for.
    pub(super) context_folder: Option<FolderId>,
    /// The sidebar menu is the New Tab button's list of profiles.
    pub(super) context_new_tab: bool,
    /// The folder whose icon picker is open, and where its menu was opened.
    pub(super) folder_style_picker: Option<(FolderId, PointerPress)>,
    /// The folder Delete Folder is asking about.
    pub(crate) folder_close_prompt: Option<FolderId>,
    /// The prompt's Don't Ask Again box is ticked.
    pub(crate) folder_close_dont_ask: bool,
    /// The Undo toasts for folders that just closed, shown once a `Tx` is at hand.
    pub(crate) closed_toasts: Vec<crate::toast::Toast>,
    /// The folder whose name field is open in the sidebar, editing `folder_name_input`.
    pub(crate) renaming_folder: Option<FolderId>,
    pub(crate) folder_name_input: TextEdit,
    /// The tab whose name field is open, editing `tab_name_input` from `tab_name_start`.
    pub(crate) renaming_tab: Option<TabId>,
    pub(crate) tab_name_input: TextEdit,
    pub(crate) tab_name_start: String,
    /// Window-local layout metadata, never part of a saved session.
    pub(super) closed_layouts: Vec<super::tab_rescue::ClosedLayout>,
    pub(super) recently_closed: Vec<RecentlyClosedTab>,
    pub(super) closed_overflow: Rc<RefCell<super::tab_rescue::ClosedOverflow>>,
    /// The order the next entry in `recently_closed` gets.
    pub(super) next_closed_order: u64,
    /// Pending unload checks. Each holds its own tabs, so a page asking on one tab never blocks
    /// an action on another.
    pub(super) closing_tabs: Vec<tabs::ClosingTabs>,
    /// Closing the last tab closes this window, once a `Tx` is at hand.
    pub(super) last_tab_closed: bool,
}

impl AppState {
    pub(crate) fn reduced_motion(&self) -> bool {
        self.settings.reduce_motion || self.system_reduced_motion.get()
    }

    pub(crate) fn open_keyed_dropdown(&mut self, key: &'static str) -> u64 {
        self.dropdown_generation = self.dropdown_generation.wrapping_add(1);
        self.open_dropdown = Some(key);
        self.dropdown_generation
    }

    pub(crate) fn finish_keyed_dropdown(&mut self, key: &'static str, generation: u64) -> bool {
        self.dropdown_generation == generation
            && self
                .open_dropdown
                .take_if(|current| *current == key)
                .is_some()
    }
}

impl Default for AppState {
    fn default() -> Self {
        // The first argument Rune leaves alone is a page to open.
        Self::new(elaris_ui::extra_args().first().map(String::as_str))
    }
}
