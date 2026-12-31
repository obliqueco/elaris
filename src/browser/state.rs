// SPDX-License-Identifier: GPL-3.0-only

//! The browser's state: what it owns, and how it starts.

use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::{folders, input_routing, peek, spaces::SpaceMemory, split};
use crate::engine::Engine;
use crate::tab::{FolderId, Tab, TabId};
use elaris_core::context::ProfileId;
use elaris_core::downloads::{DownloadId, DownloadList, Notice};
use elaris_core::extension_access::ExtensionAccess;
use elaris_core::profiles::ProfileLease;
use elaris_core::settings::PeekClick;
use elaris_session::spaces::{SpaceId, Spaces};

/// What one poll found.
#[derive(Default)]
pub(crate) struct Polled {
    pub(crate) wheel_zooms: Vec<(TabId, i16)>,
    /// Some tab's state changed, so the interface needs building again.
    pub(crate) changed: bool,
    pub(crate) progress_changed: bool,
    /// The profiles whose download lists changed, so their kept history may need saving.
    pub(crate) downloads_changed: Vec<ProfileId>,
    /// A transfer may start and finish in the same poll. Only its last notice is relevant.
    pub(crate) download_notices: BTreeMap<DownloadId, (ProfileId, Notice)>,
    pub(crate) clipboard: Option<elaris::ladybird::ClipboardText>,
    pub(crate) validation_message: Option<String>,
    /// An image a page menu's Copy Image asked for.
    pub(crate) clipboard_image: Option<elaris::engine_api::Favicon>,
    pub(crate) close_decisions: Vec<(TabId, bool)>,
    pub(crate) form_pickers: Vec<(TabId, Option<(u64, elaris::engine_api::FormPicker)>)>,
    pub(crate) download_path_rejected: bool,
    /// Page menus of the active tab, each naming the press it answers.
    pub(crate) menus: Vec<(TabId, elaris::engine_api::PageMenu)>,
    /// A visible tab showed a frame since the last poll, so it is likely animating.
    pub(crate) animating: bool,
    /// New preview handles. Pixel updates to existing handles wake Rune directly.
    pub(crate) thumbnails_ready: Vec<TabId>,
    /// URLs Ladybird confirmed as committed, with the profile the page browsed with and the
    /// title currently known for each tab. The tab may have closed in the same poll.
    pub(crate) committed: Vec<(TabId, elaris_core::context::ProfileId, String, String)>,
    /// Titles reported for a tab's last committed URL, with the profile whose history holds it.
    pub(crate) titles: Vec<(elaris_core::context::ProfileId, String, String)>,
    /// Asynchronously returned webpage selections requested by the open find bar.
    pub(crate) find_selections: Vec<(TabId, u64, String)>,
    /// Download directories the engine could not apply, with the profile that chose each. The
    /// error names the directory, so only that profile's windows may show it.
    pub(crate) download_directory_errors: Vec<(ProfileId, String)>,
    pub(crate) element_overlays: Vec<(TabId, u64, String)>,
    pub(crate) picked_elements: Vec<(TabId, u64, String)>,
    /// Why Reader View didn't open.
    pub(crate) reader_unavailable: Option<(TabId, &'static str)>,
    /// User rules rejected by Ladybird's parser.
    pub(crate) content_blocker_rules_errors: Vec<String>,
    /// Links opened in new tabs without switching to them.
    pub(crate) background_tabs: Vec<TabId>,
    pub(crate) activate: Option<TabId>,
    /// Popups pages opened, as (opener, request, activate), for the app to give a window.
    pub(crate) popups: Vec<(TabId, u64, bool)>,
    pub(crate) mini_links: Vec<(TabId, String, u64)>,
    /// Clicked links to open in a new window.
    pub(crate) window_links: Vec<(TabId, String, u64)>,
    /// What pages loaded in hidden views reported.
    pub(crate) fetched: Vec<super::Fetched>,
    /// Bytes freed by each tab that fell asleep, zero if unknown.
    pub(crate) slept: Vec<u64>,
    /// The finished screenshots this window asked for: the profile that lists each, and whether
    /// it was saved.
    pub(crate) screenshots: Vec<(ProfileId, bool)>,
    /// The engine's processes, for the Task Manager in this tab.
    pub(crate) processes: Option<(TabId, Result<Vec<elaris_core::processes::Process>, String>)>,
    /// Why a process the Task Manager in this tab asked to end could not be ended.
    pub(crate) processes_error: Option<(TabId, String)>,
    pub(crate) extension_installs: Vec<(String, Vec<TabId>)>,
    pub(crate) extensions: Vec<(
        TabId,
        crate::engine::ExtensionTarget,
        Result<elaris::ladybird::ExtensionList, String>,
    )>,
    /// Pages whose process crashed or ran out of memory in this poll.
    pub(crate) crashed: Vec<(TabId, elaris::engine_api::Crash)>,
    /// The engine failed and was started again, so this window's tabs open again.
    pub(crate) engine_restarted: bool,
    /// The engine failed and stays down, with the reason.
    pub(crate) engine_failed: Option<String>,
}

pub(crate) struct Browser {
    /// In the order the sidebar shows them.
    pub(super) tabs: Vec<Tab>,
    pub(super) tab_slots: OnceCell<HashMap<TabId, usize>>,
    pub(super) last_tab_slot: Cell<usize>,
    /// Sorted slots of pages with a view or an immediate first load. Rebuilt after reordering.
    pub(super) view_slots: Option<Vec<usize>>,
    /// The order or availability of the views reported to extensions may have changed.
    pub(super) extension_tabs_changed: bool,
    /// The containers that extensions were turned on for, as this window last read them.
    pub(crate) extension_access: ExtensionAccess,
    pub(super) resetting_loads: std::collections::HashSet<TabId>,
    /// Earliest possible player qualification and the window clock wake armed for it.
    pub(super) player_due: Option<Instant>,
    pub(super) player_wake: Option<f64>,
    /// Bumped whenever the tabs change in a way the omnibox suggestions read: the list itself,
    /// or a tab's URL, title or section. The suggestion cache reuses results while this stays
    /// the same. Every reorder must bump this revision so `session_selection` cannot reuse
    /// a stale tab order.
    pub(super) tabs_revision: u64,
    pub(super) tab_membership_revision: u64,
    /// The active tab in this window.
    pub(crate) selection: elaris_session::tabs::Selection,
    /// Opens every page in the shared private session.
    pub(crate) private: bool,
    /// An assistive client reads this window, so pages report their accessibility trees.
    pub(super) accessibility: bool,
    /// The page trees last handed to Rune, to forget those of closed tabs.
    pub(super) accessibility_trees: std::collections::HashSet<elaris_ui::accesskit::TreeId>,
    pub(crate) peek: Option<peek::PeekState>,
    pub(crate) extension_sidebar: Option<super::extension_sidebar::ExtensionSidebar>,
    pub(super) hidden_sidebars: Vec<super::extension_sidebar::ExtensionSidebar>,
    pub(super) peek_origin: Option<(TabId, [f32; 2])>,
    /// The window's settings of the same names, copied as each poll starts and again once it has
    /// other windows' changes.
    pub(crate) switch_to_link_tabs: bool,
    pub(crate) peek_click: PeekClick,
    pub(super) promoted_visit: Option<(TabId, elaris_core::context::ProfileId, String, String)>,
    pub(crate) split: Option<split::Split>,
    /// Splits put away while another page is on screen. Each comes back when one of its tabs is
    /// shown again. A tab is in at most one of these and `split`.
    pub(crate) parked_splits: Vec<split::Split>,
    /// The window's tab folders in sidebar order, empty ones included.
    pub(super) folders: Vec<folders::Folder>,
    pub(super) folder_slots: OnceCell<HashMap<FolderId, usize>>,
    /// The pinned and regular sections' root entries; see [`folders`].
    pub(super) folder_roots: [Vec<folders::Node>; 2],
    /// The window's spaces. Private windows keep only the default one.
    pub(super) spaces: Spaces,
    pub(crate) catalog: Arc<elaris_session::SpaceCatalog>,
    /// The space on screen. `folder_roots` and the sidebar's tabs are this space's.
    pub(super) active_space: SpaceId,
    /// The roots of every other space, which swap with `folder_roots` when one comes on screen.
    pub(super) parked_roots: std::collections::HashMap<SpaceId, [Vec<folders::Node>; 2]>,
    /// What each space remembers while another is on screen.
    pub(super) space_memory: std::collections::HashMap<SpaceId, SpaceMemory>,
    /// Spaces in the order they were last left, most recent last.
    pub(super) visited_spaces: Vec<SpaceId>,
    /// A tab coming on screen inside a closed regular folder opens it instead of peeking out,
    /// as the horizontal tab strip shows no tab outside its closed folder.
    pub(super) open_folders_on_peek: bool,
    /// Splits after and before Add Pane, so cancellation restores the original layout.
    pub(crate) added_pane: Option<(split::Split, split::Split)>,
    /// The Maximum panes limit of the window's own profile.
    pub(crate) split_view_limit: usize,
    /// The Maximum panes limit of each other profile, which its spaces' splits keep.
    pub(super) split_limits: HashMap<ProfileId, usize>,
    /// Each favourite shows in its own space only, not in every space of its profile.
    pub(super) separate_favourites: bool,
    /// The window's current page shape and chrome can cover the edges of a hosted surface.
    pub(super) hosted_pages_allowed: bool,
    /// Each profile's page zoom, which its own tabs use wherever they are.
    pub(super) zoom: HashMap<ProfileId, Zoom>,
    /// The current display and refresh rate for this window's pages and video.
    pub(super) display: elaris::engine_api::DisplayMetadata,
    /// The tab whose zoom changed since the window last polled.
    pub(super) zoom_changed: Option<TabId>,
    pub(super) input: input_routing::Held,
    pub(super) pending_link_back: Option<TabId>,
    /// The active space's profile's handle. None until the app connects one, and in a build
    /// without an engine.
    pub(super) engine: Option<Engine>,
    /// A handle for each profile in `profiles`, once connected. A tab's commands go through its
    /// own profile's, which the engine requires.
    pub(super) engines: std::collections::HashMap<ProfileId, Engine>,
    /// The profiles this window's spaces may use, with the lease that keeps each one's native
    /// session open.
    pub(super) profiles: Vec<(ProfileId, Option<Arc<ProfileLease>>)>,
    /// Why there is no engine, which every tab shows.
    pub(super) engine_error: Option<String>,
    /// Whether the last engine restart noticed still has to be reported by a poll.
    pub(super) restart_unreported: bool,
    pub(super) engine_failure_revision: u64,
    /// Downloads belong to the browser process, not to the tab that requested them.
    pub(super) downloads: Arc<Mutex<DownloadList>>,
    /// Each profile's download list, for transfers its pages start in spaces off screen.
    pub(super) profile_downloads: std::collections::HashMap<ProfileId, Arc<Mutex<DownloadList>>>,
    /// The profile whose list `downloads` is, whose handle acts on its rows.
    pub(super) downloads_owner: ProfileId,
    pub(super) download_revision: (bool, u64),
    /// Skip looking through the pages on every frame when no Save dialog is waiting.
    pub(super) download_prompts_pending: bool,
    pub(super) window: Window,
    /// Development timing: the last poll.
    pub(super) last_poll: Option<Instant>,
    /// Changes to the fields saved in a browser session.
    pub(super) session_revision: u64,
    /// A requested navigation can change the URL before the engine reports a session change.
    /// Reuse the last snapshot only while its tab revision still matches.
    pub(super) snapshot_tabs_revision: Option<u64>,
    /// Loads the user asked for in any tab. Redirects and links followed inside a page don't
    /// count.
    pub(crate) navigations: u64,
    /// Pages loading in hidden views for their title and icon.
    pub(super) fetches: Vec<super::fetch::Fetch>,
}

/// Tabs that keep their applied viewport while the sidebar docks.
pub(super) struct SidebarResizeHold {
    pub(super) tabs: Vec<TabId>,
    pub(super) deadline: f64,
}

/// Display state and the available area for all visible panes.
pub(super) struct Window {
    pub(super) id: Option<u64>,
    /// Interface size relative to the desktop.
    pub(super) ui_zoom: Cell<f32>,
    /// Device pixels per window point, before interface scaling.
    pub(super) display_scale: Cell<f32>,
    /// Whether the interface is dark, as the view last drew it, and what the engine was told.
    /// Unknown until the view first builds, and nothing is sent until then.
    pub(super) dark: Cell<Option<bool>>,
    pub(super) applied_dark: Cell<Option<bool>>,
    /// The page selection colours of the window's accent, light then dark, as the view last drew
    /// it. Each tab keeps what its own view was told.
    pub(super) selection_colors: Cell<Option<[u32; 2]>>,
    /// The window's size in points.
    pub(super) size: [f32; 2],
    /// The viewport's size in points, from layout.
    pub(super) viewport: [f32; 2],
    /// Wait for the window bounds to change before resizing an already loaded page.
    pub(super) fullscreen_resize_deadline: Option<f64>,
    pub(super) sidebar_resize_hold: Option<SidebarResizeHold>,
    /// Whether the window, and the viewport within it, have focus.
    pub(super) focused: bool,
    pub(super) viewport_focused: bool,
    pub(super) synced_input: Option<TabId>,
    /// The native window is off-screen or the app has explicitly put it to rest.
    pub(super) suspended: bool,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            tab_slots: OnceCell::new(),
            last_tab_slot: Cell::new(0),
            view_slots: None,
            extension_tabs_changed: false,
            extension_access: Default::default(),
            resetting_loads: Default::default(),
            player_due: None,
            player_wake: None,
            tabs_revision: 0,
            tab_membership_revision: 0,
            selection: Default::default(),
            private: false,
            accessibility: false,
            accessibility_trees: Default::default(),
            peek: None,
            extension_sidebar: None,
            hidden_sidebars: Vec::new(),
            peek_origin: None,
            switch_to_link_tabs: false,
            peek_click: PeekClick::default(),
            promoted_visit: None,
            split: None,
            parked_splits: Vec::new(),
            folders: Vec::new(),
            folder_slots: OnceCell::new(),
            folder_roots: Default::default(),
            spaces: Spaces::default(),
            catalog: Arc::default(),
            active_space: SpaceId::FIRST,
            parked_roots: Default::default(),
            space_memory: Default::default(),
            visited_spaces: Vec::new(),
            open_folders_on_peek: false,
            added_pane: None,
            split_view_limit: 2,
            split_limits: HashMap::new(),
            separate_favourites: false,
            hosted_pages_allowed: cfg!(target_os = "macos"),
            zoom: HashMap::new(),
            display: 60.0.into(),
            zoom_changed: None,
            input: Default::default(),
            pending_link_back: None,
            engine: None,
            engines: Default::default(),
            profiles: vec![(ProfileId::DEFAULT, None)],
            engine_error: None,
            restart_unreported: false,
            engine_failure_revision: 0,
            downloads: Default::default(),
            profile_downloads: Default::default(),
            downloads_owner: ProfileId::DEFAULT,
            download_revision: (false, 0),
            download_prompts_pending: false,
            window: Window {
                id: None,
                display_scale: Cell::new(1.0),
                ui_zoom: Cell::new(1.0),
                dark: Cell::new(None),
                applied_dark: Cell::new(None),
                selection_colors: Cell::new(None),
                size: [0.0; 2],
                viewport: [0.0; 2],
                fullscreen_resize_deadline: None,
                sidebar_resize_hold: None,
                focused: true,
                viewport_focused: false,
                synced_input: None,
                suspended: false,
            },
            last_poll: None,
            session_revision: 0,
            snapshot_tabs_revision: None,
            navigations: 0,
            fetches: Vec::new(),
        }
    }
}

impl Browser {
    pub(crate) fn in_window(id: u64) -> Self {
        let mut browser = Self::default();
        browser.window.id = Some(id);
        browser
    }

    pub(crate) fn mark_session_changed(&mut self) {
        self.snapshot_tabs_revision = None;
        self.advance_session_revision();
    }

    pub(super) fn advance_session_revision(&mut self) {
        self.session_revision = self.session_revision.wrapping_add(1);
    }

    pub(crate) fn note_session_snapshot(&mut self) {
        self.snapshot_tabs_revision = Some(self.tabs_revision);
    }

    /// The current tab's position if only selection changed since the last snapshot.
    pub(crate) fn session_selection(&self) -> Option<usize> {
        if self.snapshot_tabs_revision != Some(self.tabs_revision) {
            return None;
        }
        self.tab_slot(self.selection.active()?)
    }

    pub(crate) fn session_revision(&self) -> u64 {
        self.session_revision
    }

    /// An empty browser that holds tabs between windows, in a space of this window's profile on
    /// screen, which every tab a drag carries browses with. It never notices a restart, so tabs it
    /// holds through one are known to have lost their views.
    pub(crate) fn transfer_buffer(&self) -> Self {
        Self {
            spaces: elaris_session::spaces::Spaces::starting_in(self.active_profile().raw()),
            engine: self.engine.as_ref().map(crate::engine::Engine::for_browser),
            engines: self
                .engines
                .iter()
                .map(|(profile, engine)| (*profile, engine.for_browser()))
                .collect(),
            profiles: self.profiles.clone(),
            private: self.private,
            display: self.display,
            zoom: self.zoom.clone(),
            ..Self::default()
        }
    }
}

/// A profile's page zoom: the default, and the sites that differ from it, saved in a normal
/// window and temporary in a private one.
#[derive(Clone)]
pub(super) struct Zoom {
    pub(super) default: u16,
    pub(super) sites: BTreeMap<String, u16>,
}

impl Zoom {
    pub(super) const NONE: Self = Self {
        default: 100,
        sites: BTreeMap::new(),
    };
}
