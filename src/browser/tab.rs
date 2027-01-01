// SPDX-License-Identifier: GPL-3.0-only

//! A tab: its stable identity, what the interface shows about its page, and what the engine was
//! last told about it. The browser owns every tab and is the only one to change them.

mod favicon_colors;
mod player;
mod surface;

use crate::engine::{TabUpdate, Thumbnail};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::permissions::{PermissionKind, PermissionState, PermissionStore};
use elaris_core::profiles::{ContainerInfo, ProfileLease};
use elaris_core::settings::SiteForceDark;
pub(crate) use elaris_session::find::FindState;
use elaris_session::internal::InternalRoute;
use elaris_session::spaces::SpaceId;
pub(crate) use elaris_session::tabs::{FolderId, TabId, TabSection};
use elaris_ui::{Live, Pixels};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

pub(crate) use favicon_colors::FaviconColors;

/// How far and how fast scrolling must go to fold the floating toolbar. Returning takes more
/// than shrinking, and a change holds for a while, so a bounce at the end of a scroll or a
/// wavering trackpad cannot make the toolbar flicker.
pub(crate) struct ToolbarScroll {
    pub(crate) shrink_after: f32,
    pub(crate) return_after: f32,
    pub(crate) hold: std::time::Duration,
}

/// How the floating compact toolbar follows a tab's scrolling: it shrinks as the page scrolls
/// down, and comes back when the page scrolls up or the pointer reaches it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ToolbarFold {
    pub(crate) shrunk: bool,
    pub(crate) hovered: bool,
    /// Net scrolling since the direction last changed, in points; positive moves content down.
    run: f32,
    /// When scrolling last shrank or returned the toolbar.
    changed: Option<std::time::Instant>,
}

impl ToolbarFold {
    /// Follows a wheel step at `now`. Whether the toolbar's layout changed.
    pub(crate) fn scrolled(
        &mut self,
        dy: f32,
        rules: &ToolbarScroll,
        now: std::time::Instant,
    ) -> bool {
        if dy == 0.0 {
            return false;
        }
        if self.run.signum() != dy.signum() {
            self.run = 0.0;
        }
        self.run += dy;
        let held = self
            .changed
            .is_some_and(|at| now.saturating_duration_since(at) < rules.hold);
        if held {
            return false;
        }
        if self.run <= -rules.shrink_after && !self.shrunk {
            self.shrunk = true;
        } else if self.run >= rules.return_after && self.shrunk {
            self.shrunk = false;
        } else {
            return false;
        }
        self.changed = Some(now);
        self.run = 0.0;
        true
    }

    /// The page is back at its top, as after a navigation or a jump to the start.
    pub(crate) fn reset(&mut self) {
        *self = Self {
            hovered: self.hovered,
            ..Self::default()
        };
    }
}

#[derive(Debug)]
pub(crate) struct TabExtensionButton {
    pub(crate) serial: u64,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) icon: Option<Pixels>,
}

impl PartialEq for TabExtensionButton {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
            && self.id == other.id
            && self.name == other.name
            && self.enabled == other.enabled
            && self.icon.as_ref().map(Pixels::signature)
                == other.icon.as_ref().map(Pixels::signature)
    }
}

impl Eq for TabExtensionButton {}

pub(crate) struct ExtensionReview {
    pub(crate) visit: u64,
    /// Installation list revision for each request, in engine reply order.
    pub(crate) pending: std::collections::VecDeque<u64>,
    pub(crate) packages: std::collections::VecDeque<std::path::PathBuf>,
    pub(crate) install_warning: bool,
    pub(crate) download: Option<tempfile::TempPath>,
    pub(crate) prompts: std::collections::VecDeque<elaris::ladybird::ExtensionPrompt>,
}

impl Default for ExtensionReview {
    fn default() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_VISIT: AtomicU64 = AtomicU64::new(1);
        Self {
            visit: NEXT_VISIT.fetch_add(1, Ordering::Relaxed),
            pending: Default::default(),
            packages: Default::default(),
            install_warning: false,
            download: None,
            prompts: Default::default(),
        }
    }
}

/// What a New Tab opened before its window knew of an extension's page waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExtensionPageWait {
    #[default]
    None,
    /// The first answer the engine gives. If it names no page, the tab keeps its own, even when
    /// an extension with one is installed before the tab is shown.
    FirstAnswer,
    /// The page the engine had already named when the window connected.
    #[cfg_attr(not(any(feature = "ladybird-bridge", test)), allow(dead_code))]
    Named,
}

#[derive(Clone)]
pub(crate) struct Site {
    pub(crate) profile: ProfileId,
    pub(crate) container: Option<std::sync::Arc<ProfileLease>>,
}

impl Site {
    pub(crate) fn key(&self) -> (ProfileId, ContainerId) {
        (self.profile, self.container_id())
    }

    pub(crate) fn container_id(&self) -> ContainerId {
        self.container
            .as_ref()
            .map_or(ContainerId::DEFAULT, |lease| lease.container_id())
    }
}

impl From<ProfileId> for Site {
    fn from(profile: ProfileId) -> Self {
        Self {
            profile,
            container: None,
        }
    }
}

/// Ladybird reports device pixels including page zoom. The window supplies the display
/// scale when it binds the caret, including after a move to another display.
pub(crate) struct ImeCaret {
    pixels: [i32; 4],
    scale: Cell<f32>,
    area: Live<[f32; 4]>,
}

impl ImeCaret {
    pub(crate) fn sync_area(&self, scale: f32) -> &Live<[f32; 4]> {
        self.scale.set(scale);
        let [x, y, w, h] = self.pixels.map(|v| v as f32 / scale);
        self.area.set([x, y, w.max(1.0), h.max(1.0)]);
        &self.area
    }
}

#[derive(Default)]
pub(crate) struct WebpageColors {
    theme: Option<[u8; 3]>,
    background: Option<[u8; 3]>,
    pub(crate) settled: Option<[u8; 3]>,
    pub(crate) provisional_until: Option<f64>,
}

#[derive(Default)]
struct PageScroll {
    view: RefCell<String>,
    offset: Rc<Cell<f32>>,
}

pub(crate) struct Tab {
    pub(crate) reader: super::reader::Reader,
    pub(crate) devtools: Option<Box<super::devtools::State>>,
    id: TabId,
    section: TabSection,
    /// The space a pinned or regular tab belongs to. For a favourite it means nothing: see
    /// `favourite_space`.
    space: SpaceId,
    /// The space a favourite shows in while favourites are separate. Kept while they are shared,
    /// so separating them again finds each where it was. None until it was first given one.
    favourite_space: Option<SpaceId>,
    site: Site,
    /// The window folder holding the tab. [`crate::browser::Browser`] keeps each folder's tabs
    /// one unbroken run of pinned or regular tabs.
    folder: Option<FolderId>,
    /// Where a favourite or pinned tab was pinned, which resetting it goes back to. Only
    /// favourites and pinned tabs have one.
    pinned_page: Option<Box<elaris_session::PinnedPage>>,
    /// The browser asked to load the pinned page, so the next commit is where it lands.
    awaiting_pinned_landing: bool,
    /// The page's address, once Ladybird has committed it; the address asked for until then.
    pub(crate) url: String,
    /// Last top-level URL Ladybird confirmed as committed.
    pub(crate) committed_url: String,
    /// The shown document's own URL. Unlike `committed_url` it follows fragments and history
    /// state, and unlike `url` it never names a load that is still pending.
    pub(crate) document_url: String,
    pub(crate) omnibox_navigation: Option<crate::omnibox::Navigation>,
    /// The page's own title, which history, bookmarks and the session keep.
    pub(crate) title: String,
    /// The name the user gave the tab, shown in place of `title`. Navigating keeps it.
    custom_title: Option<String>,
    pub(crate) loading: bool,
    first_load_finished: bool,
    /// Sticky even if a page replaces its only history entry and then returns.
    pub(crate) left_landing_page: bool,
    pub(crate) load_progress: LoadProgress,
    pub(crate) ime_caret: Option<ImeCaret>,
    pub(crate) hovered_link: String,
    pub(crate) toolbar_fold: ToolbarFold,
    /// Whether the hovered-link bubble has moved to the right to stay clear of the pointer.
    pub(crate) hovered_link_right: bool,
    pub(crate) tooltip: String,
    pub(crate) page_cursor: elaris_ui::Cursor,
    pub(crate) page_dialog: Option<Box<PageDialog>>,
    pub(crate) authentication: Option<Box<AuthenticationDialog>>,
    pub(crate) page_covered: bool,
    pub(crate) permission_prompt: Option<std::sync::Arc<elaris::engine_api::PermissionPrompt>>,
    /// Read-back for the open private Site Control Centre, never written to storage.
    pub(crate) private_site_permissions: Option<[PermissionState; PermissionKind::ALL.len()]>,
    /// Read-back for the private site's temporary force-dark choice.
    pub(crate) private_site_force_dark: SiteForceDark,
    pub(crate) external_url: Option<std::sync::Arc<elaris::engine_api::ExternalUrl>>,
    /// The step of a site's passkey ceremony that waits for the user.
    pub(crate) passkey: Option<Box<crate::passkey::PasskeyState>>,
    pub(super) accessibility: Option<Box<super::accessibility::TabAccessibility>>,
    /// Whether the page shows in fullscreen.
    pub(crate) web_fullscreen: bool,
    /// The fullscreen state the page is laying out for, while its old layout still shows.
    pub(crate) fullscreen_change: Option<bool>,
    pub(crate) playing_audio: bool,
    pub(crate) screen_wake_lock: bool,
    pub(crate) playback: Option<elaris::engine_api::Playback>,
    player: player::Standing,
    pub(crate) artwork: Option<Pixels>,
    /// The user muted the tab. The engine forgets it with the view, so each new view gets it again.
    pub(crate) muted: bool,
    /// The page's process crashed or ran out of memory; a reload recovers it.
    pub(crate) crash: Option<elaris::engine_api::Crash>,
    pub(crate) shields_blocked: bool,
    /// The page shown is the engine's error page, whatever stopped it from loading.
    pub(crate) load_failed: bool,
    /// When a crash last reloaded this page by itself, so a page that keeps crashing isn't
    /// reloaded in a loop.
    pub(crate) crash_reloaded: Option<std::time::Instant>,
    /// What the page can be translated into.
    pub(crate) translation: elaris::engine_api::Translation,
    /// Memory Saver closed the page's view; it loads again when next shown.
    pub(crate) asleep: bool,
    /// Why Ladybird last kept the tab loaded when asked to put it to sleep, until it is next shown.
    pub(crate) kept_awake: Vec<elaris_memory_saver::AwakeReason>,
    /// When the tab was last shown, from which Memory Saver judges how idle it is.
    pub(crate) last_seen: std::time::Instant,
    /// A history clear excludes older pages from session restore until they navigate.
    pub(crate) navigated_at: std::time::Instant,
    pub(crate) permissions_in_use: [bool; PermissionKind::ALL.len()],
    pub(crate) awaiting_close: bool,
    /// Move Back and Space reloads can leave this page interactive while another page decides.
    pub(crate) move_preflight_intact: Cell<bool>,
    pub(crate) favicon: Option<Pixels>,
    pub(crate) colors: WebpageColors,
    pub(crate) extensions: Option<Vec<std::sync::Arc<TabExtensionButton>>>,
    pub(crate) extension_prompt: Option<elaris::ladybird::ExtensionPrompt>,
    pub(crate) extension_review: Option<Box<ExtensionReview>>,
    greyscale_favicon: OnceLock<Pixels>,
    favicon_colors: OnceLock<Option<FaviconColors>>,
    pub(crate) favicon_data: Option<std::sync::Arc<elaris_session::SessionFavicon>>,
    pub(crate) shields: Option<elaris::engine_api::ShieldsSnapshot>,
    pub(crate) error: Option<String>,
    pub(crate) internal: Option<InternalRoute>,
    page_scroll: OnceCell<Box<PageScroll>>,
    /// The internal pages this tab has shown, so Back and Forward work between them. Web pages
    /// keep their history in the engine instead.
    internal_trail: Trail,
    /// What the engine last said Back and Forward can do. Kept apart from `can_go_back` and
    /// `can_go_forward`, which also count the internal pages around the website; see
    /// [`Tab::sync_history`].
    web_history: (bool, bool),
    /// Whether the omnibox is showing on this tab, so it is there again when the tab is. Only a
    /// tab with no address to edit keeps it; a New Tab starts with it showing.
    pub(crate) omnibox_open: bool,
    pub(crate) zoom_override: Option<u16>,
    /// Whether an extension's page may replace this New Tab once it is shown.
    pub(crate) extension_page_wait: ExtensionPageWait,
    pub(crate) navigation_items: Vec<elaris::engine_api::NavigationItem>,
    pub(crate) navigation_request: u64,
    pub(crate) can_go_back: bool,
    /// The tab whose link Back returns to, once this page has no history of its own.
    pub(crate) link_source: Option<TabId>,
    /// The tab whose page opened this one, popups included; see [`super::Browser::close_tab`].
    pub(super) opener: Option<TabId>,
    pub(crate) can_go_forward: bool,
    /// The query and latest acknowledged Ladybird result for this tab.
    pub(crate) find: FindState,
    /// Where the engine shows the page's frames, which the viewport scales to its bounds.
    pub(crate) surface: surface::TabSurface,
    /// Weak handle to the engine's last cached preview, scoped to this surface.
    pub(crate) thumbnail: Option<Thumbnail>,
    /// Old page updates are ignored until the engine confirms it has closed this view.
    pub(crate) pending_view_reset: Option<u64>,
    pub(crate) engine: Applied,
}

/// What the engine was last told about the tab, so the browser sends only what changed.
#[derive(Default)]
pub(crate) struct Applied {
    /// Whether the engine has a view for this tab.
    pub(crate) opened: bool,
    /// The first page, held until the view can lay it out at its real size.
    pub(crate) pending_load: Option<String>,
    /// Restored background tabs wait until selected before their first layout and load.
    pub(crate) deferred_load: bool,
    /// The device-pixel size and scale the view was last given.
    pub(crate) viewport: Option<(i32, i32, f64)>,
    pub(crate) screen_origin: Option<[i32; 2]>,
    /// A fullscreen request needs a resize reply even when the viewport stays the same.
    pub(crate) fullscreen_resize_pending: bool,
    /// The logical page size before fullscreen, restored at the current display scale.
    pub(crate) windowed: Option<[f32; 2]>,
    pub(crate) focused: bool,
    /// Views start visible.
    pub(crate) hidden: bool,
    /// The Compositor shows the view's frames in a layer of its own (`ViewCommand::HostLayer`).
    pub(crate) hosted: bool,
    /// The page selection colours the view was last given, light then dark. They stay with the
    /// view as its tab moves, so another window sends only a difference.
    pub(crate) selection_colors: Cell<Option<[u32; 2]>>,
    /// The surface's frame count at the last poll.
    pub(crate) frames: u64,
    #[cfg(target_os = "linux")]
    pub(crate) bitmap: bool,
    #[cfg(target_os = "linux")]
    pub(crate) graphics_error: bool,
    /// Asked to sleep, and waiting for Ladybird's answer.
    pub(crate) sleep_requested: bool,
    /// The URL to restore if the engine closes this view, even if the address changes meanwhile.
    pub(crate) closing_for_sleep: Option<String>,
    /// Navigation requested while the engine decides whether to close or retain the view.
    pub(crate) after_sleep: Vec<crate::engine::Command>,
    /// The user asked for this sleep while Memory Saver's request was out, so it sleeps even if
    /// Ladybird keeps it awake.
    pub(crate) force_sleep: bool,
    /// The first page is a sleeping tab's, whose history Ladybird restores.
    pub(crate) restore: bool,
    /// The screenshot the view was asked for, listed under this profile and address when it
    /// answers. It goes with the view, so a moved tab keeps it and a closed view forgets it.
    pub(crate) screenshot: Option<(ProfileId, String)>,
    /// Save requests waiting for a dialog. The bridge holds their responses until this view
    /// answers or closes, including while the tab is between windows.
    pub(crate) download_prompts: std::collections::VecDeque<(u64, String)>,
    /// The dialog callback may be in a different window after a tab transfer.
    pub(crate) download_dialog: std::sync::Weak<()>,
}

pub(crate) struct PageDialog {
    pub(crate) request_id: u64,
    pub(crate) kind: elaris::engine_api::PageDialogKind,
    pub(crate) message: String,
    pub(crate) response: elaris_ui::TextEdit,
}

pub(crate) struct AuthenticationDialog {
    pub(crate) request: elaris::engine_api::AuthenticationRequest,
    pub(crate) username: elaris_ui::TextEdit,
    pub(crate) password: elaris_ui::TextEdit,
}

impl Tab {
    pub(crate) fn new(id: TabId, url: String) -> Self {
        let mut tab = Self::base(id, url);
        tab.committed_url = "about:blank".into();
        tab.engine.pending_load = Some(tab.url.clone());
        tab
    }

    pub(crate) fn new_internal(id: TabId, route: InternalRoute) -> Self {
        let mut tab = Self::base(id, route.address());
        tab.show_route(route.clone());
        tab.omnibox_open = route.is_new_tab();
        tab.internal_trail = Trail::new(route);
        tab.sync_history();
        tab
    }

    /// Shows `route` on a tab that is already showing an internal page, so Back returns to the
    /// page it replaces. The tab keeps its other state: mute, zoom, section and the like.
    pub(crate) fn push_route(&mut self, route: InternalRoute) {
        self.omnibox_open = route.is_new_tab();
        self.internal_trail.push(route.clone());
        self.show_route(route);
        self.sync_history();
    }

    /// Shows `route` in place of the current page, so Back skips the page it replaced. For
    /// changes within a page, such as typing in its filter.
    pub(crate) fn replace_route(&mut self, route: InternalRoute) {
        self.internal_trail.replace(route.clone());
        self.show_route(route);
    }

    pub(crate) fn history_route(&self, steps: isize) -> Option<&InternalRoute> {
        let trail = &self.internal_trail;
        trail.routes.get(trail.index.checked_add_signed(steps)?)
    }

    /// Moves `steps` through the internal pages shown here; false when there is nowhere to go.
    pub(crate) fn step_route(&mut self, steps: isize) -> bool {
        let Some(route) = self.internal_trail.step(steps) else {
            return false;
        };
        self.show_route(route);
        self.sync_history();
        true
    }

    fn show_route(&mut self, route: InternalRoute) {
        self.navigated_at = std::time::Instant::now();
        self.url = route.address();
        self.title = route.title().to_owned();
        self.page_scroll.take();
        self.internal = Some(route);
    }

    /// How far down the internal page is scrolled, to come back to after a tab switch. `view` names
    /// what the page shows, such as its search; another view starts at the top.
    pub(crate) fn page_scroll(&self, view: &str) -> Rc<Cell<f32>> {
        let saved = self.page_scroll.get_or_init(Default::default);
        if *saved.view.borrow() != view {
            view.clone_into(&mut saved.view.borrow_mut());
            saved.offset.set(0.0);
        }
        saved.offset.clone()
    }

    /// Opens the internal page at its top next time.
    pub(crate) fn forget_page_scroll(&self) {
        if let Some(saved) = self.page_scroll.get() {
            saved.offset.set(0.0);
        }
    }

    /// Works out what Back and Forward can do. On an internal page that is the trail; on a website
    /// it is the engine's answer, plus Back to the internal page the tab came from once the
    /// engine has no earlier entry. Ladybird's entries are never copied, only these boundaries.
    fn sync_history(&mut self) {
        let (web_back, web_forward) = self.web_history;
        let (trail_back, trail_forward) = self.internal_trail.can_step();
        (self.can_go_back, self.can_go_forward) = if self.internal.is_some() {
            (
                trail_back,
                trail_forward || self.internal_trail.web_forward.is_some(),
            )
        } else {
            (web_back || !self.internal_trail.is_empty(), web_forward)
        };
    }

    /// The tab is on a website whose earliest entry follows an internal page, so Back returns to
    /// that page rather than asking the engine.
    pub(crate) fn backs_into_internal(&self) -> bool {
        self.internal.is_none() && !self.web_history.0 && !self.internal_trail.is_empty()
    }

    /// Notes that the tab shows a website (set `internal` to none first), which follows the internal pages shown so far and
    /// replaces any website Forward would have returned to.
    pub(crate) fn leave_for_web(&mut self) {
        self.page_scroll.take();
        self.internal_trail.web_forward = None;
        self.web_history = (false, false);
        self.internal_trail.truncate_forward();
        self.sync_history();
    }

    /// The website to load when Forward leaves the last internal page, if the tab came from one.
    pub(crate) fn take_web_forward(&mut self) -> Option<String> {
        let at_end = !self.internal_trail.can_step().1;
        at_end
            .then(|| self.internal_trail.web_forward.take())
            .flatten()
    }

    /// The internal page a website's first entry follows, and the website to return to with
    /// Forward.
    pub(crate) fn return_to_internal(&mut self) -> Option<(InternalRoute, Trail)> {
        let route = self.internal_trail.current()?.clone();
        let mut trail = std::mem::take(&mut self.internal_trail);
        trail.web_forward = Some(self.url.clone());
        Some((route, trail))
    }

    /// Takes the trail from a tab about to be rebuilt.
    pub(crate) fn take_trail(&mut self) -> Trail {
        std::mem::take(&mut self.internal_trail)
    }

    /// Continues `earlier`'s trail on this freshly built internal tab, with its page as the next
    /// entry.
    pub(crate) fn continue_trail(&mut self, mut earlier: Trail) {
        earlier.web_forward = None;
        if let Some(route) = self.internal.clone() {
            earlier.push(route);
        }
        self.internal_trail = earlier;
        self.sync_history();
    }

    /// Resumes `trail` unchanged on this freshly built internal tab, which shows its current page.
    pub(crate) fn resume_trail(&mut self, trail: Trail) {
        self.internal_trail = trail;
        self.sync_history();
    }

    fn base(id: TabId, url: String) -> Self {
        Self {
            id,
            section: TabSection::Regular,
            space: SpaceId::FIRST,
            favourite_space: None,
            site: ProfileId::DEFAULT.into(),
            folder: None,
            pinned_page: None,
            awaiting_pinned_landing: false,
            url,
            committed_url: String::new(),
            document_url: String::new(),
            navigated_at: std::time::Instant::now(),
            omnibox_navigation: None,
            title: String::new(),
            custom_title: None,
            loading: false,
            first_load_finished: false,
            left_landing_page: false,
            load_progress: LoadProgress::default(),
            ime_caret: None,
            hovered_link: String::new(),
            toolbar_fold: ToolbarFold::default(),
            hovered_link_right: false,
            tooltip: String::new(),
            page_cursor: elaris_ui::Cursor::Default,
            page_dialog: None,
            authentication: None,
            devtools: None,
            reader: Default::default(),
            page_covered: false,
            permission_prompt: None,
            private_site_permissions: None,
            private_site_force_dark: SiteForceDark::FollowGlobal,
            external_url: None,
            passkey: None,
            accessibility: None,
            web_fullscreen: false,
            fullscreen_change: None,
            playing_audio: false,
            screen_wake_lock: false,
            playback: None,
            player: Default::default(),
            artwork: None,
            muted: false,
            crash: None,
            shields_blocked: false,
            load_failed: false,
            crash_reloaded: None,
            translation: Default::default(),
            asleep: false,
            kept_awake: Vec::new(),
            last_seen: std::time::Instant::now(),
            permissions_in_use: [false; PermissionKind::ALL.len()],
            awaiting_close: false,
            move_preflight_intact: Cell::new(false),
            favicon: None,
            colors: WebpageColors::default(),
            extensions: None,
            extension_prompt: None,
            extension_review: None,
            greyscale_favicon: OnceLock::new(),
            favicon_colors: OnceLock::new(),
            favicon_data: None,
            shields: None,
            error: None,
            omnibox_open: false,
            internal: None,
            page_scroll: Default::default(),
            internal_trail: Trail::default(),
            web_history: (false, false),
            zoom_override: None,
            extension_page_wait: ExtensionPageWait::None,
            navigation_items: Vec::new(),
            navigation_request: 0,
            can_go_back: false,
            link_source: None,
            opener: None,
            can_go_forward: false,
            find: FindState::default(),
            surface: Default::default(),
            thumbnail: None,
            pending_view_reset: None,
            engine: Default::default(),
        }
    }

    pub(crate) fn is_internal(&self) -> bool {
        self.internal.is_some()
    }

    pub(crate) fn webpage_color(&self) -> Option<[u8; 3]> {
        self.colors.theme.or(self.colors.background)
    }

    pub(crate) fn id(&self) -> TabId {
        self.id
    }

    /// Whether this is still a New Tab that has gone nowhere else, which an
    /// extension's page can replace.
    pub(crate) fn is_fresh_new_tab(&self) -> bool {
        self.internal
            .as_ref()
            .is_some_and(InternalRoute::is_new_tab)
            && self.section() == TabSection::Regular
            && !self.can_go_back
            && !self.can_go_forward
    }

    pub(crate) fn section(&self) -> TabSection {
        self.section
    }

    pub(crate) fn space(&self) -> SpaceId {
        self.space
    }

    pub(crate) fn set_space(&mut self, space: SpaceId) {
        self.space = space;
    }

    pub(crate) fn favourite_space(&self) -> Option<SpaceId> {
        self.favourite_space
    }

    pub(crate) fn set_favourite_space(&mut self, space: Option<SpaceId>) {
        self.favourite_space = space;
    }

    pub(crate) fn profile(&self) -> ProfileId {
        self.site.profile
    }

    pub(crate) fn site(&self) -> Site {
        self.site.clone()
    }

    pub(crate) fn container(&self) -> Option<&ContainerInfo> {
        self.site.container.as_ref()?.container()
    }

    pub(crate) fn container_id(&self) -> ContainerId {
        self.site.container_id()
    }

    pub(crate) fn default_context(&self) -> bool {
        self.profile() == ProfileId::DEFAULT && self.container().is_none()
    }

    pub(super) fn set_site(&mut self, site: Site) {
        self.site = site;
    }

    /// Only before the view opens: an open view stays in the profile it opened in.
    pub(crate) fn set_profile(&mut self, profile: ProfileId) {
        self.site = profile.into();
    }

    pub(crate) fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    /// Only [`crate::browser::Browser`]'s placement should call this, so folders stay unbroken.
    pub(crate) fn set_folder(&mut self, folder: Option<FolderId>) {
        self.folder = folder;
    }

    pub(super) fn view_opened(&mut self) {
        self.engine.opened = true;
        if self.asleep {
            self.asleep = false;
            self.engine.deferred_load = false;
            self.greyscale_favicon.take();
        }
    }

    /// Cache a sleeping tab's greyscale favicon without changing its saved favicon.
    pub(crate) fn sleeping_favicon(&self) -> Option<&Pixels> {
        if !self.asleep {
            return None;
        }
        let favicon = self.favicon_data.as_ref()?;
        Some(
            self.greyscale_favicon.get_or_init(|| {
                greyscale_icon(favicon.width, favicon.height, favicon.rgba().to_vec())
            }),
        )
    }

    /// The colours of the favicon, worked out once for each favicon.
    pub(crate) fn favicon_colors(&self) -> Option<FaviconColors> {
        let favicon = self.favicon_data.as_ref()?;
        *self
            .favicon_colors
            .get_or_init(|| FaviconColors::of(favicon.width, favicon.height, favicon.rgba()))
    }

    /// Moves the tab into `section`. A tab entering Favourites or Pinned from the regular list is
    /// pinned on its current page; one going back to the list forgets its pinned page.
    pub(crate) fn set_section(&mut self, section: TabSection) {
        self.section = section;
        if section != TabSection::Favourite {
            self.favourite_space = None;
        }
        if section != TabSection::Regular {
            self.link_source = None;
            self.opener = None;
        }
        if section == TabSection::Regular {
            self.set_pinned_page(None);
        } else if self.pinned_page.is_none() {
            self.pin_current_page();
        }
    }

    /// Makes the page the tab shows now the one it goes back to.
    pub(crate) fn pin_current_page(&mut self) {
        self.set_pinned_page(Some(elaris_session::PinnedPage {
            url: self.url.clone(),
            title: self.title.clone(),
            favicon: self.favicon_data.clone(),
            landing: None,
        }));
    }

    pub(crate) fn pinned_page(&self) -> Option<&elaris_session::PinnedPage> {
        self.pinned_page.as_deref()
    }

    pub(crate) fn set_pinned_page(&mut self, page: Option<elaris_session::PinnedPage>) {
        self.pinned_page = page.map(Box::new);
    }

    pub(crate) fn clear_navigation_items(&mut self) -> u64 {
        self.navigation_items = Vec::new();
        self.navigation_request = self.navigation_request.wrapping_add(1);
        self.navigation_request
    }

    /// Notes that the browser asked the view to load `url`. A load of the pinned page lands on
    /// the address the tab commits next, which a server redirect may have changed.
    pub(crate) fn note_load(&mut self, url: &str) {
        self.awaiting_pinned_landing = self
            .pinned_page
            .as_ref()
            .is_some_and(|pinned| same_page(&pinned.url, url));
    }

    /// Whether the tab has moved off its pinned page. Fragments don't count, as in Zen, and nor
    /// does where the site sent the pinned page when it last loaded.
    pub(crate) fn left_pinned_page(&self) -> bool {
        self.pinned_page.as_ref().is_some_and(|pinned| {
            !same_page(&pinned.url, &self.url)
                && pinned
                    .landing
                    .as_deref()
                    .is_none_or(|landing| !same_page(landing, &self.url))
        })
    }

    /// Shows `favicon`, which the session keeps with the tab.
    pub(crate) fn set_favicon(
        &mut self,
        favicon: Option<std::sync::Arc<elaris_session::SessionFavicon>>,
    ) {
        self.greyscale_favicon.take();
        self.favicon_colors.take();
        self.favicon = favicon.as_deref().map(favicon_pixels);
        self.favicon_data = favicon;
    }

    /// The address the address bar shows for this tab: none for a blank tab or an internal page
    /// that hides its route, such as New Tab.
    pub(crate) fn display_address(&self) -> Option<&str> {
        let hidden = self
            .internal
            .as_ref()
            .is_some_and(|route| !route.shows_address());
        (!hidden && !self.url.is_empty() && self.url != "about:blank").then_some(self.url.as_str())
    }

    pub(crate) fn custom_title(&self) -> Option<&str> {
        self.custom_title.as_deref()
    }

    /// Names the tab `name`, or gives it back its page's title when `name` is blank. Returns
    /// whether the name changed.
    pub(crate) fn set_custom_title(&mut self, name: Option<&str>) -> bool {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if self.custom_title.as_deref() == name {
            return false;
        }
        self.custom_title = name.map(str::to_owned);
        true
    }

    /// The tab's name as the interface shows it: the user's name for it, else the page's title.
    pub(crate) fn display_title(&self) -> &str {
        self.custom_title.as_deref().unwrap_or(&self.title)
    }

    pub(crate) fn sidebar_title(&self) -> &str {
        let title = self.label();
        if self.custom_title.is_some() || self.title.trim().is_empty() {
            return title;
        }
        let Some((name, site)) = [" - ", " – ", " · "]
            .into_iter()
            .filter_map(|separator| title.rsplit_once(separator))
            .max_by_key(|(name, _)| name.len())
        else {
            return title;
        };
        let domain = match site {
            "Wikipedia" => "wikipedia.org",
            "Figma" => "figma.com",
            "YouTube" => "youtube.com",
            "GitHub" => "github.com",
            "Google Docs" | "Google Sheets" | "Google Slides" => "docs.google.com",
            "Notion" => "notion.so",
            "Stack Overflow" => "stackoverflow.com",
            _ => return title,
        };
        if !name.trim().is_empty()
            && elaris_core::permissions::PermissionStore::host(&self.url).is_some_and(|host| {
                host.strip_suffix(domain)
                    .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
            })
        {
            name.trim_end()
        } else {
            title
        }
    }

    /// What the sidebar calls the tab: its name, or its site until it has one.
    pub(crate) fn label(&self) -> &str {
        match (self.display_title().trim(), self.url.as_str()) {
            ("", "" | "about:blank") => "New Tab",
            ("", url) => elaris_core::address::compact_address(url),
            (title, _) => title,
        }
    }

    /// Moves the hovered-link bubble to the side away from a pointer in the page's bottom strip,
    /// and reports whether it moved.
    pub(crate) fn dodge_hovered_link(&mut self, [x, y]: [f32; 2], [w, h]: [f32; 2]) -> bool {
        let right = y > h - crate::ui::theme::HOVERED_LINK_DODGE_HEIGHT && x < w / 2.0;
        std::mem::replace(&mut self.hovered_link_right, right) != right
    }

    pub(crate) fn clear_page_hover(&mut self) -> bool {
        let changed = self.hovered_link_right
            || !self.hovered_link.is_empty()
            || !self.tooltip.is_empty()
            || self.page_cursor != elaris_ui::Cursor::Default;
        self.hovered_link_right = false;
        self.hovered_link.clear();
        self.tooltip.clear();
        self.page_cursor = elaris_ui::Cursor::Default;
        changed
    }

    pub(crate) fn favicon_matches(&self, favicon: Option<&elaris::engine_api::Favicon>) -> bool {
        match (self.favicon_data.as_deref(), favicon) {
            (None, None) => true,
            (Some(current), Some(next)) => {
                current.width == next.width
                    && current.height == next.height
                    && current.rgba() == next.rgba
            }
            _ => false,
        }
    }

    /// Takes in an engine update and reports whether the window should rebuild.
    /// Whether the page is in fullscreen or on its way there.
    pub(crate) fn wants_fullscreen(&self) -> bool {
        self.fullscreen_change.unwrap_or(self.web_fullscreen)
    }

    pub(crate) fn leave_fullscreen(&mut self) {
        self.web_fullscreen = false;
        self.fullscreen_change = None;
        self.engine.fullscreen_resize_pending = false;
    }

    pub(crate) fn update(&mut self, update: TabUpdate) -> bool {
        use crate::omnibox::Navigation;
        if matches!(
            update,
            TabUpdate::Navigation(_)
                | TabUpdate::NavigationCommitted(_)
                | TabUpdate::Loading(true)
                | TabUpdate::Crashed(Some(_))
                | TabUpdate::LoadError(_)
                | TabUpdate::Error(_)
                | TabUpdate::FullscreenAsked(true)
                | TabUpdate::WebFullscreen(true)
        ) {
            self.forget_reader();
        }
        if self.first_load_finished
            && let TabUpdate::Navigation(url) | TabUpdate::NavigationCommitted(url) = &update
            && url != &self.url
        {
            self.left_landing_page = true;
        }
        let lookup = self
            .omnibox_navigation
            .as_ref()
            .is_some_and(Navigation::lookup_started);
        let invalidated = match &update {
            TabUpdate::LoadError(_) | TabUpdate::Crashed(Some(_)) | TabUpdate::Error(_) => true,
            TabUpdate::Navigation(url) => lookup && url != &self.committed_url,
            TabUpdate::NavigationCommitted(_) | TabUpdate::Loading(true) => lookup,
            _ => false,
        };
        if invalidated {
            self.omnibox_navigation = None;
        }
        match update {
            TabUpdate::Shields(snapshot) => {
                if self.shields.as_ref() == Some(&snapshot) {
                    return false;
                }
                self.shields = Some(snapshot);
            }
            TabUpdate::SearchHost { request, url } => {
                if !matches!(self.omnibox_navigation, Some(Navigation::Checking(id)) if id == request)
                {
                    return false;
                }
                self.omnibox_navigation = Some(Navigation::Resolved(request, url));
            }
            TabUpdate::FindResult { request_id, result } => {
                return self.find.apply_result(request_id, result);
            }
            TabUpdate::ImeCaret(None) => return self.ime_caret.take().is_some(),
            TabUpdate::ImeCaret(Some(pixels)) => {
                if let Some(caret) = &mut self.ime_caret {
                    caret.pixels = pixels;
                    caret.sync_area(caret.scale.get());
                    return false;
                }
                self.ime_caret = Some(ImeCaret {
                    pixels,
                    scale: Cell::new(1.0),
                    area: Live::new([0.0; 4]),
                });
            }
            TabUpdate::FullscreenAsked(active) => {
                if active && !self.web_fullscreen && self.fullscreen_change.is_none() {
                    self.engine.windowed = self.engine.viewport.map(|(width, height, scale)| {
                        [width, height].map(|pixels| (f64::from(pixels) / scale) as f32)
                    });
                }
                self.engine.fullscreen_resize_pending = true;
                self.fullscreen_change = Some(active);
                return false;
            }
            TabUpdate::WebFullscreen(active) => {
                self.engine.fullscreen_resize_pending = false;
                self.fullscreen_change = None;
                return std::mem::replace(&mut self.web_fullscreen, active) != active;
            }
            TabUpdate::ScreenWakeLock(held) => {
                return std::mem::replace(&mut self.screen_wake_lock, held) != held;
            }
            TabUpdate::PlayingAudio(playing) => {
                return std::mem::replace(&mut self.playing_audio, playing) != playing;
            }
            TabUpdate::Playback(playback) => self.set_playback(playback),
            TabUpdate::Artwork(artwork) => {
                self.artwork =
                    artwork.map(|image| Pixels::from_rgba(image.width, image.height, image.rgba));
            }
            TabUpdate::Translation(translation) => self.translation = translation,
            // The browser takes these before they reach a tab.
            TabUpdate::Slept { .. } => return false,
            TabUpdate::Crashed(crash) => {
                if crash.is_some() {
                    self.authentication = None;
                    self.page_covered = false;
                }
                self.thumbnail = None;
                self.loading = false;
                self.load_progress = LoadProgress::default();
                self.playing_audio = false;
                self.screen_wake_lock = false;
                self.permissions_in_use = [false; PermissionKind::ALL.len()];
                self.set_playback(None);
                self.crash = crash;
            }
            // The browser's swipe tracking takes these before they reach a tab.
            TabUpdate::WheelResult { .. } => {}
            TabUpdate::RemoteLayer(context_id) => {
                #[cfg(target_os = "macos")]
                if let Some(surface) = self.surface.current()
                    && let Some(gpu) = &surface.gpu
                {
                    gpu.show_remote_layer(context_id);
                }
                #[cfg(not(target_os = "macos"))]
                let _ = context_id;
            }
            TabUpdate::PermissionPrompt(prompt) => {
                self.permission_prompt = prompt.map(std::sync::Arc::new)
            }
            TabUpdate::PrivateSitePermissions(origin, permissions) => {
                if PermissionStore::origin(&self.committed_url).as_deref() != Some(origin.as_str())
                {
                    return false;
                }
                self.private_site_permissions = Some(permissions);
            }
            TabUpdate::PrivateSiteForceDark(origin, choice) => {
                if PermissionStore::origin(&self.committed_url).as_deref() != Some(origin.as_str())
                {
                    return false;
                }
                self.private_site_force_dark = choice;
            }
            TabUpdate::ExternalUrl(request) => self.external_url = request.map(std::sync::Arc::new),
            TabUpdate::Passkey(prompt) => {
                crate::passkey::PasskeyState::apply(&mut self.passkey, prompt)
            }
            TabUpdate::Accessibility(event) => {
                if self.asleep {
                    return false;
                }
                self.accessibility
                    .get_or_insert_default()
                    .pending
                    .push(event);
            }
            TabUpdate::PermissionUse(kind, visible) => {
                return std::mem::replace(&mut self.permissions_in_use[kind.index()], visible)
                    != visible;
            }
            TabUpdate::Authentication(request) => {
                self.authentication = request.map(|request| {
                    Box::new(AuthenticationDialog {
                        request,
                        username: elaris_ui::TextEdit::default(),
                        password: elaris_ui::TextEdit::default().secure(),
                    })
                });
            }
            TabUpdate::PageCover(covered) => self.page_covered = covered,
            TabUpdate::PageDialog(dialog) => {
                self.page_dialog = dialog.map(|request| {
                    // The reply takes the dialog out of the tab before sending its command.
                    if !self.awaiting_close
                        || request.kind != elaris::engine_api::PageDialogKind::BeforeUnload
                    {
                        self.move_preflight_intact.set(false);
                    }
                    let mut response = elaris_ui::TextEdit::default();
                    response.replace_text(request.default_text);
                    Box::new(PageDialog {
                        request_id: request.request_id,
                        kind: request.kind,
                        message: request.message,
                        response,
                    })
                });
            }
            TabUpdate::HoveredLink(url) => {
                if self.hovered_link == url {
                    return false;
                }
                self.hovered_link = url;
            }
            TabUpdate::Tooltip(text) => {
                let text = if text.chars().any(char::is_control) {
                    text.replace(char::is_control, " ")
                } else {
                    text
                };
                if self.tooltip == text {
                    return false;
                }
                self.tooltip = text;
            }
            TabUpdate::Cursor(name) => {
                use elaris_ui::Cursor;
                let cursor = match name.as_str() {
                    "Hidden" => Cursor::Hidden,
                    "Crosshair" | "Eyedropper" => Cursor::Crosshair,
                    "IBeam" => Cursor::Text,
                    "ResizeHorizontal" | "ResizeColumn" => Cursor::ResizeColumn,
                    "ResizeVertical" | "ResizeRow" => Cursor::ResizeRow,
                    "Hand" => Cursor::Pointer,
                    "OpenHand" => Cursor::Grab,
                    "Drag" | "DragCopy" => Cursor::Grabbing,
                    "Move" => Cursor::Move,
                    "Disallowed" => Cursor::NotAllowed,
                    "Zoom" => Cursor::ZoomIn,
                    _ => Cursor::Default,
                };
                return std::mem::replace(&mut self.page_cursor, cursor) != cursor;
            }
            TabUpdate::DocumentUrl(url) => {
                self.document_url = url;
                return false;
            }
            TabUpdate::Navigation(url) => {
                self.toolbar_fold.reset();
                self.thumbnail = None;
                self.clear_page_hover();
                self.url = url;
                self.error = None;
            }
            TabUpdate::NavigationCommitted(url) => {
                self.colors = WebpageColors {
                    settled: self
                        .colors
                        .settled
                        .filter(|_| same_page(&self.document_url, &url)),
                    ..WebpageColors::default()
                };
                self.shields_blocked = false;
                self.load_failed = false;
                self.navigated_at = std::time::Instant::now();
                self.shields = None;
                self.authentication = None;
                if std::mem::take(&mut self.awaiting_pinned_landing)
                    && let Some(pinned) = &mut self.pinned_page
                {
                    pinned.landing = (!same_page(&pinned.url, &url)).then(|| url.clone());
                }
                self.toolbar_fold.reset();
                self.thumbnail = None;
                self.clear_page_hover();
                self.url.clone_from(&url);
                self.document_url.clone_from(&url);
                self.committed_url = url;
                self.load_progress.reach(LoadProgress::COMMITTED);
                self.private_site_permissions = None;
                self.private_site_force_dark = SiteForceDark::FollowGlobal;
                self.error = None;
            }
            TabUpdate::Title(title) => {
                let progress = self.load_progress;
                self.load_progress.reach(LoadProgress::TITLED);
                if self.title == title {
                    return self.load_progress != progress;
                }
                self.title = title;
            }
            TabUpdate::Loading(loading) => {
                if loading {
                    self.shields = None;
                }
                let progress = self.load_progress;
                if loading && !self.loading {
                    self.colors.provisional_until = None;
                    self.load_progress.start();
                } else if !loading {
                    self.first_load_finished = true;
                    self.load_progress.finish();
                }
                let changed = self.loading != loading || self.load_progress != progress;
                self.loading = loading;
                return changed;
            }
            TabUpdate::Extension(None) => self.extensions = Some(Vec::new()),
            TabUpdate::Extension(Some(button)) => {
                if let Some(buttons) = &mut self.extensions {
                    buttons.push(std::sync::Arc::new(TabExtensionButton {
                        serial: button.serial,
                        id: button.id,
                        name: button.name,
                        enabled: button.enabled,
                        icon: button
                            .icon
                            .map(|icon| Pixels::from_rgba(icon.width, icon.height, icon.rgba)),
                    }));
                }
            }
            TabUpdate::ExtensionPrompt(prompt) => self.extension_prompt = prompt,
            TabUpdate::BackgroundColor(color) => {
                self.colors.background = color;
                return false;
            }
            TabUpdate::ThemeColor(color) => {
                self.colors.theme = color;
                return false;
            }
            TabUpdate::Favicon(favicon) => {
                let progress = self.load_progress;
                self.load_progress.reach(LoadProgress::DECORATED);
                if self.favicon_matches(favicon.as_ref()) {
                    return self.load_progress != progress;
                }
                self.set_favicon(favicon.map(|favicon| {
                    std::sync::Arc::new(elaris_session::SessionFavicon::new(
                        favicon.width,
                        favicon.height,
                        favicon.rgba,
                    ))
                }));
            }
            TabUpdate::NavigationItems { request, items } => {
                if request != self.navigation_request {
                    return false;
                }
                self.navigation_items = items;
            }
            TabUpdate::History { back, forward } => {
                if self.web_history == (back, forward) {
                    return false;
                }
                self.web_history = (back, forward);
                self.sync_history();
            }
            TabUpdate::LoadError(reason) => {
                self.load_failed = true;
                self.shields_blocked = reason == "Elaris Shields blocked this page.";
            }
            TabUpdate::Error(error) => self.error = Some(error),
        }
        true
    }
}

/// Whether two addresses are the same page, fragments aside.
fn same_page(a: &str, b: &str) -> bool {
    fn page(url: &str) -> &str {
        url.split_once('#').map_or(url, |(page, _)| page)
    }
    page(a) == page(b)
}

pub(crate) fn greyscale_icon(width: u32, height: u32, mut rgba: Vec<u8>) -> Pixels {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(u16::from);
        let grey = ((54 * r + 183 * g + 19 * b + 128) / 256) as u8;
        pixel[..3].fill(grey);
    }
    Pixels::from_rgba(width, height, rgba)
}

pub(crate) fn favicon_pixels(favicon: &elaris_session::SessionFavicon) -> Pixels {
    Pixels::from_shared(favicon.width, favicon.height, favicon.shared_rgba())
}

/// How far the current page load has got. Ladybird reports no byte counts, so each milestone it
/// does report moves the estimate forward.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LoadProgress {
    pub(crate) value: f32,
    pub(crate) faded: bool,
    /// A load just started: the bar drops back to empty for one frame so it can grow from zero.
    pub(crate) resetting: bool,
    reload_pending: bool,
}

impl LoadProgress {
    const STARTED: f32 = 0.1;
    const COMMITTED: f32 = 0.35;
    const TITLED: f32 = 0.6;
    const DECORATED: f32 = 0.8;
    /// The furthest the bar creeps before Ladybird says the load is done.
    const CREEP_LIMIT: f32 = 0.92;
    /// How much of the gap to the next milestone the bar creeps across.
    const CREEP_SHARE: f32 = 0.85;

    fn start(&mut self) {
        self.value = Self::STARTED;
        self.faded = false;
        self.resetting = true;
        self.reload_pending = false;
    }

    pub(super) fn hold_until_poll(&mut self) {
        self.reload_pending = self.resetting;
    }

    /// Lets a just-started bar head for its progress, once it has been drawn empty.
    pub(crate) fn release(&mut self) -> bool {
        if std::mem::take(&mut self.reload_pending) {
            return false;
        }
        std::mem::take(&mut self.resetting)
    }

    /// Moves forward to `milestone` during a load; never backwards, and never once it is done.
    fn reach(&mut self, milestone: f32) {
        if self.value > 0.0 && self.value < 1.0 {
            self.value = self.value.max(milestone);
        }
    }

    fn finish(&mut self) {
        if self.value > 0.0 {
            self.value = 1.0;
        }
    }

    /// Where the bar heads while waiting for the next milestone: it creeps toward that milestone
    /// but never reaches it, so the bar always moves and each milestone still reads as a step.
    pub(crate) fn target(self) -> f32 {
        if self.done() {
            return 1.0;
        }
        let next = [
            Self::COMMITTED,
            Self::TITLED,
            Self::DECORATED,
            Self::CREEP_LIMIT,
        ]
        .into_iter()
        .find(|milestone| *milestone > self.value)
        .unwrap_or(Self::CREEP_LIMIT);
        self.value + (next - self.value) * Self::CREEP_SHARE
    }

    pub(crate) fn done(self) -> bool {
        self.faded || self.value >= 1.0
    }

    pub(crate) fn retire(&mut self) {
        if self.done() {
            self.value = 0.0;
            self.faded = true;
        }
    }
}

/// The internal routes a tab has shown, and where it is among them.
#[derive(Default)]
pub(crate) struct Trail {
    routes: Vec<InternalRoute>,
    index: usize,
    /// The website this trail's last page was left for with Back, which Forward loads again.
    web_forward: Option<String>,
}

impl Trail {
    fn new(route: InternalRoute) -> Self {
        Self {
            routes: vec![route],
            index: 0,
            web_forward: None,
        }
    }

    /// Drops the pages Forward would have returned to, then adds `route`.
    fn push(&mut self, route: InternalRoute) {
        self.web_forward = None;
        if self.routes.get(self.index) == Some(&route) {
            return;
        }
        self.routes
            .truncate(self.index + usize::from(!self.routes.is_empty()));
        self.routes.push(route);
        self.index = self.routes.len() - 1;
    }

    fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    fn current(&self) -> Option<&InternalRoute> {
        self.routes.get(self.index)
    }

    /// Drops the entries after the current one.
    fn truncate_forward(&mut self) {
        self.routes.truncate(self.index + 1);
    }

    fn replace(&mut self, route: InternalRoute) {
        match self.routes.get_mut(self.index) {
            Some(current) => *current = route,
            None => self.push(route),
        }
    }

    fn step(&mut self, steps: isize) -> Option<InternalRoute> {
        let index = self.index.checked_add_signed(steps)?;
        let route = self.routes.get(index)?.clone();
        self.index = index;
        Some(route)
    }

    fn can_step(&self) -> (bool, bool) {
        (self.index > 0, self.index + 1 < self.routes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(url: &str) -> Tab {
        Tab::new(TabId::from_raw(1), url.to_owned())
    }

    #[test]
    fn a_tab_is_called_by_its_title_or_site() {
        let mut tab = tab("about:blank");
        assert_eq!(tab.label(), "New Tab");
        tab.update(TabUpdate::Navigation("https://example.com/".into()));
        assert_eq!(tab.label(), "example.com");
        tab.update(TabUpdate::Title("Example".into()));
        assert_eq!(tab.label(), "Example");
    }

    #[test]
    fn a_custom_name_shows_over_the_page_title_until_cleared() {
        let mut tab = tab("https://example.com/");
        tab.update(TabUpdate::Title("Example".into()));
        assert!(tab.set_custom_title(Some("  Mail  ")));
        assert!(!tab.set_custom_title(Some("Mail")));
        assert_eq!((tab.label(), tab.display_title()), ("Mail", "Mail"));
        tab.update(TabUpdate::Navigation("https://example.org/".into()));
        tab.update(TabUpdate::Title("Inbox (3)".into()));
        assert_eq!((tab.label(), tab.title.as_str()), ("Mail", "Inbox (3)"));
        assert!(tab.set_custom_title(Some(" ")));
        assert_eq!((tab.custom_title(), tab.label()), (None, "Inbox (3)"));
    }

    #[test]
    fn displayed_favicon_shares_the_session_pixels() {
        let mut tab = tab("https://example.com/");
        let favicon = std::sync::Arc::new(elaris_session::SessionFavicon::new(
            1,
            1,
            vec![255, 0, 0, 255],
        ));
        tab.set_favicon(Some(favicon.clone()));
        tab.favicon
            .as_ref()
            .unwrap()
            .with_rgba(|_, _, rgba| {
                assert_eq!(rgba.as_ptr(), favicon.rgba().as_ptr());
            })
            .unwrap();
    }

    #[test]
    fn any_sleeping_tab_keeps_its_favicon_in_greyscale() {
        let mut tab = tab("https://example.com/");
        tab.asleep = true;
        assert!(tab.sleeping_favicon().is_none());

        let favicon = |rgba| {
            TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
                width: 1,
                height: 1,
                rgba,
            }))
        };
        tab.update(favicon(vec![255, 0, 0, 90]));
        let grey = tab.sleeping_favicon().unwrap();
        assert_eq!(grey.rgba(), [54, 54, 54, 90]);
        assert!(std::ptr::eq(grey, tab.sleeping_favicon().unwrap()));

        tab.view_opened();
        assert!(!tab.asleep);
        assert!(tab.sleeping_favicon().is_none());
        assert!(tab.greyscale_favicon.get().is_none());
        assert_eq!(tab.favicon.as_ref().unwrap().rgba(), [255, 0, 0, 90]);

        tab.asleep = true;
        tab.section = TabSection::Pinned;
        tab.update(favicon(vec![0, 255, 0, 128]));
        assert_eq!(tab.sleeping_favicon().unwrap().rgba(), [182, 182, 182, 128],);
        tab.section = TabSection::Regular;
        assert_eq!(tab.sleeping_favicon().unwrap().rgba(), [182, 182, 182, 128]);
        tab.update(TabUpdate::Favicon(None));
        assert!(tab.sleeping_favicon().is_none());
    }

    #[test]
    fn only_a_shields_failure_offers_a_session_exception() {
        let mut tab = tab("https://example.com/");
        tab.update(TabUpdate::LoadError("Offline".into()));
        assert!(!tab.shields_blocked);
        tab.update(TabUpdate::LoadError(
            "Elaris Shields blocked this page.".into(),
        ));
        assert!(tab.shields_blocked);
        tab.update(TabUpdate::NavigationCommitted(
            "https://example.org/".into(),
        ));
        assert!(!tab.shields_blocked);
    }

    #[test]
    fn takes_in_what_the_engine_reports() {
        let mut tab = tab("https://example.com/");
        tab.error = Some("old".into());
        tab.update(TabUpdate::Loading(true));
        tab.update(TabUpdate::Navigation("https://example.com/a".into()));
        tab.update(TabUpdate::History {
            back: true,
            forward: false,
        });
        assert!(tab.loading);
        assert_eq!(tab.url, "https://example.com/a");
        assert_eq!(tab.error, None);
        assert!(tab.can_go_back && !tab.can_go_forward);
    }

    #[test]
    fn repeated_page_details_keep_pixels_but_still_advance_load_progress() {
        let mut tab = tab("https://example.com/");
        let icon = || {
            TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
                width: 1,
                height: 1,
                rgba: vec![9; 4],
            }))
        };
        assert!(tab.update(TabUpdate::Title("Example".into())));
        assert!(!tab.update(TabUpdate::Title("Example".into())));
        assert!(tab.update(icon()));
        let data = tab.favicon_data.clone().unwrap();
        assert!(!tab.update(icon()));
        assert!(std::sync::Arc::ptr_eq(
            &data,
            tab.favicon_data.as_ref().unwrap()
        ));
        tab.update(TabUpdate::Loading(true));
        assert!(tab.update(TabUpdate::Title("Example".into())));
        assert!(tab.update(icon()));
        assert!(!tab.update(icon()));
        assert!(std::sync::Arc::ptr_eq(
            &data,
            tab.favicon_data.as_ref().unwrap()
        ));
    }

    #[test]
    fn load_progress_moves_forward_through_milestones_and_restarts_per_load() {
        let mut tab = tab("https://example.com/");
        tab.update(TabUpdate::Title("Early".into()));
        assert_eq!(tab.load_progress.value, 0.0);
        tab.update(TabUpdate::Loading(true));
        let first = tab.load_progress;
        tab.update(TabUpdate::Title("Example".into()));
        assert!(tab.load_progress.value > first.value && !tab.load_progress.done());
        assert!(tab.load_progress.target() > tab.load_progress.value);
        assert!(tab.load_progress.target() < LoadProgress::DECORATED);
        tab.update(TabUpdate::Loading(false));
        assert!(tab.load_progress.done());
        tab.update(TabUpdate::Title("Later".into()));
        assert!(tab.load_progress.done());
        tab.update(TabUpdate::Loading(true));
        assert_eq!(tab.load_progress.value, first.value);
        assert!(tab.load_progress.resetting && tab.load_progress.release());
        assert!(!tab.load_progress.resetting);
    }

    #[test]
    fn a_crash_is_kept_until_a_reload_recovers_the_tab() {
        let mut tab = tab("https://example.com/");
        tab.loading = true;
        tab.permissions_in_use[PermissionKind::Camera.index()] = true;
        let crash = elaris::engine_api::Crash {
            url: "https://example.com/".into(),
            out_of_memory: true,
        };
        tab.update(TabUpdate::Crashed(Some(crash.clone())));
        assert_eq!(tab.crash, Some(crash));
        assert!(!tab.loading && tab.busy());
        assert!(!tab.permissions_in_use[PermissionKind::Camera.index()]);
        tab.update(TabUpdate::Crashed(None));
        assert_eq!(tab.crash, None);
    }

    #[test]
    fn leaving_a_page_reports_each_hover_change_once() {
        let mut tab = tab("https://example.com/");
        for update in [
            TabUpdate::Tooltip("Details".into()),
            TabUpdate::Cursor("Hand".into()),
            TabUpdate::HoveredLink("https://example.com/link".into()),
        ] {
            tab.update(update);
            assert!(tab.clear_page_hover());
            assert!(!tab.clear_page_hover());
        }
    }

    #[test]
    fn hovered_link_moves_right_for_a_pointer_in_the_bottom_left() {
        let mut tab = tab("https://example.com/");
        let page = [800.0, 600.0];
        assert!(tab.dodge_hovered_link([100.0, 590.0], page));
        assert!(tab.hovered_link_right);
        assert!(!tab.dodge_hovered_link([120.0, 595.0], page));
        assert!(tab.dodge_hovered_link([700.0, 590.0], page));
        assert!(!tab.hovered_link_right);
        assert!(!tab.dodge_hovered_link([100.0, 300.0], page));
    }

    #[test]
    fn takes_in_what_the_page_can_be_translated_into() {
        let json = r#"{"offered":true,"translated":false,"items":[
            {"language":"en","label":"Translate to English","checked":false,"download":false,"enabled":true},
            {"language":"de","label":"Download German to Translate…","checked":false,"download":true,"enabled":true}]}"#;
        let translation: elaris::engine_api::Translation = serde_json::from_str(json).unwrap();
        let mut tab = tab("https://example.fr/");
        tab.update(TabUpdate::Translation(translation));
        assert!(tab.translation.offered && !tab.translation.translated);
        assert_eq!(tab.translation.items[0].label, "Translate to English");
        assert!(tab.translation.items[1].download);
    }

    #[test]
    fn repeated_page_state_does_not_rebuild_the_window() {
        let mut tab = tab("https://example.com/");
        for flag in [true, false] {
            let updates: [fn(bool) -> TabUpdate; 4] = [
                TabUpdate::WebFullscreen,
                TabUpdate::PlayingAudio,
                TabUpdate::Loading,
                |visible| TabUpdate::PermissionUse(PermissionKind::Camera, visible),
            ];
            for update in updates {
                assert!(tab.update(update(flag)));
                assert!(!tab.update(update(flag)));
            }
        }
        assert!(tab.update(TabUpdate::Tooltip("Hello\nworld".into())));
        assert_eq!(tab.tooltip, "Hello world");
        assert!(!tab.update(TabUpdate::Tooltip("Hello\tworld".into())));
        assert!(tab.update(TabUpdate::Tooltip(String::new())));
    }

    #[test]
    fn repeated_pointer_and_caret_updates_do_not_rebuild_the_window() {
        let mut tab = tab("https://example.com/");
        let updates: [fn() -> TabUpdate; 3] = [
            || TabUpdate::Cursor("Hand".into()),
            || TabUpdate::HoveredLink("https://example.com/link".into()),
            || TabUpdate::ImeCaret(Some([10, 20, 1, 16])),
        ];
        for update in updates {
            assert!(tab.update(update()));
            assert!(!tab.update(update()));
        }
        assert!(tab.update(TabUpdate::Cursor("IBeam".into())));
        assert!(tab.update(TabUpdate::HoveredLink(String::new())));
        assert!(tab.update(TabUpdate::ImeCaret(None)));
    }
}
