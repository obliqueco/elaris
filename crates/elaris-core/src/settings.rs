// SPDX-License-Identifier: GPL-3.0-only

//! The browser's single typed set of user preferences.

use std::collections::{BTreeMap, BTreeSet};

/// A site's force-dark choice relative to the browser-wide setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiteForceDark {
    /// Use the global Force Dark Mode setting.
    #[default]
    FollowGlobal,
    /// Force dark rendering for the site.
    ForceOn,
    /// Keep the site's rendering light even when the global setting is on.
    ForceOff,
}

impl SiteForceDark {
    /// Available choices in the order shown by site controls.
    pub const ALL: [Self; 3] = [Self::FollowGlobal, Self::ForceOn, Self::ForceOff];

    /// Returns the TOML key for an explicit override, or `None` when it follows the global setting.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::FollowGlobal => None,
            Self::ForceOn => Some("on"),
            Self::ForceOff => Some("off"),
        }
    }

    /// Returns the engine override, or `None` when the site follows the global setting.
    pub fn enabled(self) -> Option<bool> {
        match self {
            Self::FollowGlobal => None,
            Self::ForceOn => Some(true),
            Self::ForceOff => Some(false),
        }
    }

    /// Parses a persisted explicit override.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "on" => Some(Self::ForceOn),
            "off" => Some(Self::ForceOff),
            _ => None,
        }
    }
}
use std::path::PathBuf;

use crate::address::{CustomSearchEngine, SearchEngine};
use crate::appearance::{Accent, AccentColor, GlassStyle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartupMode {
    #[default]
    RestoreSession,
    BlankWindow,
}

impl StartupMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::RestoreSession => "Restore previous session",
            Self::BlankWindow => "Open a blank window",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabLayout {
    #[default]
    Vertical,
    Horizontal,
}

impl TabLayout {
    pub const ALL: [Self; 2] = [Self::Vertical, Self::Horizontal];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vertical => "Vertical",
            Self::Horizontal => "Horizontal",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BookmarksBar {
    #[default]
    Hidden,
    Always,
    NewTab,
}

impl BookmarksBar {
    pub const ALL: [Self; 3] = [Self::Hidden, Self::Always, Self::NewTab];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hidden => "Always Hide",
            Self::Always => "Always Show",
            Self::NewTab => "Only Show on New Tab Page",
        }
    }
}

/// A named arrangement of the browser chrome, available from the browser's context menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutPreset {
    pub id: LayoutPresetId,
    pub label: &'static str,
    pub tab_layout: TabLayout,
    pub address_bar: AddressBarPosition,
    pub compact_tabs: bool,
    pub show_tab_strip_when_empty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutPresetId {
    Horizontal,
    Dynamic,
    Compact,
    CompactToolbar,
    Vertical,
}

/// The single registry for named browser layouts. Consumers should use this to display or apply
/// presets rather than re-creating their settings in UI code.
pub const LAYOUT_PRESETS: [LayoutPreset; 5] = [
    LayoutPreset {
        id: LayoutPresetId::Horizontal,
        label: "Horizontal",
        tab_layout: TabLayout::Horizontal,
        address_bar: AddressBarPosition::Toolbar,
        compact_tabs: false,
        show_tab_strip_when_empty: true,
    },
    LayoutPreset {
        id: LayoutPresetId::Dynamic,
        label: "Dynamic",
        tab_layout: TabLayout::Horizontal,
        address_bar: AddressBarPosition::Toolbar,
        compact_tabs: false,
        show_tab_strip_when_empty: false,
    },
    LayoutPreset {
        id: LayoutPresetId::Compact,
        label: "Compact",
        tab_layout: TabLayout::Horizontal,
        address_bar: AddressBarPosition::Toolbar,
        compact_tabs: true,
        show_tab_strip_when_empty: false,
    },
    LayoutPreset {
        id: LayoutPresetId::CompactToolbar,
        label: "Compact toolbar",
        tab_layout: TabLayout::Vertical,
        address_bar: AddressBarPosition::CompactToolbar,
        compact_tabs: false,
        show_tab_strip_when_empty: false,
    },
    LayoutPreset {
        id: LayoutPresetId::Vertical,
        label: "Vertical",
        tab_layout: TabLayout::Vertical,
        address_bar: AddressBarPosition::Sidebar,
        compact_tabs: false,
        show_tab_strip_when_empty: false,
    },
];

impl LayoutPresetId {
    pub fn preset(self) -> &'static LayoutPreset {
        LAYOUT_PRESETS
            .iter()
            .find(|preset| preset.id == self)
            .expect("every layout preset id is registered")
    }
}

/// Where the vertical layout puts the address bar: atop the sidebar, or in a toolbar above the
/// page. The horizontal layout always uses its toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddressBarPosition {
    #[default]
    Sidebar,
    Toolbar,
    CompactToolbar,
}

impl AddressBarPosition {
    pub const ALL: [Self; 3] = [Self::Sidebar, Self::Toolbar, Self::CompactToolbar];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sidebar => "Sidebar",
            Self::Toolbar => "Toolbar",
            Self::CompactToolbar => "Compact",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Toolbar => "toolbar",
            Self::CompactToolbar => "compact-toolbar",
        }
    }
}

/// A button the toolbar can hold. [`Toolbar`] places each one at most once, except spacers; one
/// left out is hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarItem {
    SidebarToggle,
    Back,
    Forward,
    Reload,
    NewTab,
    Downloads,
    Bookmarks,
    History,
    Settings,
    /// The dock of spaces, which switches between them and makes another.
    Spaces,
    /// One button for each extension pinned to the toolbar.
    Extensions,
    Menu,
    /// Empty room between groups of buttons. A row holds as many as it has room for.
    Spacer,
}

impl ToolbarItem {
    pub const ALL: [Self; 13] = [
        Self::SidebarToggle,
        Self::Back,
        Self::Forward,
        Self::Reload,
        Self::NewTab,
        Self::Downloads,
        Self::Bookmarks,
        Self::History,
        Self::Settings,
        Self::Spaces,
        Self::Extensions,
        Self::Menu,
        Self::Spacer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SidebarToggle => "Sidebar",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::Reload => "Reload",
            Self::NewTab => "New Tab",
            Self::Downloads => "Downloads",
            Self::Bookmarks => "Bookmarks",
            Self::History => "History",
            Self::Settings => "Settings",
            Self::Spaces => "Spaces",
            Self::Extensions => "Pinned Extensions",
            Self::Menu => "Browser menu",
            Self::Spacer => "Spacer",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::SidebarToggle => "sidebar",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::Reload => "reload",
            Self::NewTab => "new_tab",
            Self::Downloads => "downloads",
            Self::Bookmarks => "bookmarks",
            Self::History => "history",
            Self::Settings => "settings",
            Self::Spaces => "spaces",
            Self::Extensions => "extensions",
            Self::Menu => "menu",
            Self::Spacer => "spacer",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.config_key() == key)
    }

    /// Whether the button moves through the page's history, the only kind a mini window shows.
    pub fn navigates(self) -> bool {
        matches!(self, Self::Back | Self::Forward | Self::Reload)
    }
}

/// Where toolbar buttons sit. With vertical tabs: the row atop the sidebar, and the row below its
/// tabs. With horizontal tabs: before the address bar, and after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarArea {
    Start,
    End,
}

impl ToolbarArea {
    pub fn config_key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
        }
    }
}

/// A place on the toolbar: an area and an index in it.
pub type ToolbarSlot = (ToolbarArea, usize);

/// The toolbar's buttons in each area, in order. A button sits in at most one place. Spacers
/// repeat, but never two side by side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toolbar {
    pub start: Vec<ToolbarItem>,
    pub end: Vec<ToolbarItem>,
}

impl Default for Toolbar {
    fn default() -> Self {
        Self {
            start: vec![
                ToolbarItem::SidebarToggle,
                ToolbarItem::Spacer,
                ToolbarItem::Back,
                ToolbarItem::Forward,
                ToolbarItem::Reload,
            ],
            end: vec![
                ToolbarItem::Downloads,
                ToolbarItem::Spacer,
                ToolbarItem::Spaces,
                ToolbarItem::Spacer,
                ToolbarItem::Menu,
            ],
        }
    }
}

impl Toolbar {
    pub fn horizontal() -> Self {
        Self {
            start: vec![ToolbarItem::Back, ToolbarItem::Forward, ToolbarItem::Reload],
            end: vec![
                ToolbarItem::Downloads,
                ToolbarItem::Extensions,
                ToolbarItem::Menu,
            ],
        }
    }

    pub fn area(&self, area: ToolbarArea) -> &[ToolbarItem] {
        match area {
            ToolbarArea::Start => &self.start,
            ToolbarArea::End => &self.end,
        }
    }

    pub fn contains(&self, item: ToolbarItem) -> bool {
        self.start.contains(&item) || self.end.contains(&item)
    }

    fn area_mut(&mut self, area: ToolbarArea) -> &mut Vec<ToolbarItem> {
        match area {
            ToolbarArea::Start => &mut self.start,
            ToolbarArea::End => &mut self.end,
        }
    }

    /// The place `item` leaves. The toolbar can change during a drag, so only a spacer, which
    /// repeats, goes by the place `from` it was picked up at.
    fn source(&self, item: ToolbarItem, from: Option<ToolbarSlot>) -> Option<ToolbarSlot> {
        if item == ToolbarItem::Spacer {
            return from;
        }
        [ToolbarArea::Start, ToolbarArea::End]
            .into_iter()
            .find_map(|area| {
                Some((
                    area,
                    self.area(area).iter().position(|&placed| placed == item)?,
                ))
            })
    }

    /// Takes `item` off the toolbar from wherever it sits. `from` tells which spacer to take.
    pub fn remove(&mut self, item: ToolbarItem, from: Option<ToolbarSlot>) {
        if let Some((area, index)) = self.source(item, from) {
            let items = self.area_mut(area);
            if items.get(index) == Some(&item) {
                items.remove(index);
            }
        }
        self.tidy();
    }

    /// Puts `item` at `to`, its index counted before the move, from wherever it sits. `from` tells
    /// which spacer to move: one from nowhere is new, and one no longer there moves nothing.
    pub fn place(&mut self, item: ToolbarItem, from: Option<ToolbarSlot>, to: ToolbarSlot) {
        let (area, mut index) = to;
        if let Some((from_area, from_index)) = self.source(item, from) {
            let items = self.area_mut(from_area);
            if items.get(from_index) != Some(&item) {
                return;
            }
            items.remove(from_index);
            if from_area == area && from_index < index {
                index -= 1;
            }
        }
        let items = self.area_mut(area);
        items.insert(index.min(items.len()), item);
        self.tidy();
    }

    /// Merges spacers left side by side into one.
    pub fn tidy(&mut self) {
        for area in [ToolbarArea::Start, ToolbarArea::End] {
            self.area_mut(area)
                .dedup_by(|a, b| *a == ToolbarItem::Spacer && *b == ToolbarItem::Spacer);
        }
    }
}

/// Which edge of the window the vertical sidebar sits against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarSide {
    #[default]
    Left,
    Right,
}

impl SidebarSide {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewTabTarget {
    #[default]
    CommandBar,
    Page,
}

impl NewTabTarget {
    pub const ALL: [Self; 2] = [Self::CommandBar, Self::Page];

    pub fn config_key(self) -> &'static str {
        match self {
            Self::CommandBar => "command-bar",
            Self::Page => "new-tab-page",
        }
    }
}

/// Where the New Tab button sits in the vertical sidebar's tab list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewTabPosition {
    #[default]
    Top,
    Bottom,
    None,
}

impl NewTabPosition {
    pub const ALL: [Self; 3] = [Self::Top, Self::Bottom, Self::None];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Above",
            Self::Bottom => "Below",
            Self::None => "Hidden",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::None => "none",
        }
    }
}

/// Which click on a page's link previews it in Peek.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeekClick {
    #[default]
    Shift,
    /// Option on macOS.
    Alt,
    Off,
}

impl PeekClick {
    pub const ALL: [Self; 3] = [Self::Shift, Self::Alt, Self::Off];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shift => "Shift-click",
            Self::Alt if cfg!(target_os = "macos") => "Option-click",
            Self::Alt => "Alt-click",
            Self::Off => "Off",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Alt => "alt",
            Self::Off => "off",
        }
    }
}

/// What closing a pinned or favourite tab does. Only `Close` removes it; the rest keep it in place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PinnedClose {
    #[default]
    ResetSleepSwitch,
    SleepSwitch,
    ResetSwitch,
    Switch,
    Reset,
    Close,
}

impl PinnedClose {
    pub const ALL: [Self; 6] = [
        Self::ResetSleepSwitch,
        Self::SleepSwitch,
        Self::ResetSwitch,
        Self::Switch,
        Self::Reset,
        Self::Close,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ResetSleepSwitch => "Reset, hibernate and switch",
            Self::SleepSwitch => "Hibernate and switch",
            Self::ResetSwitch => "Reset and switch",
            Self::Switch => "Switch only",
            Self::Reset => "Reset only",
            Self::Close => "Close the tab",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::ResetSleepSwitch => "reset-hibernate-switch",
            Self::SleepSwitch => "hibernate-switch",
            Self::ResetSwitch => "reset-switch",
            Self::Switch => "switch",
            Self::Reset => "reset",
            Self::Close => "close",
        }
    }

    pub fn resets(self) -> bool {
        matches!(
            self,
            Self::ResetSleepSwitch | Self::ResetSwitch | Self::Reset
        )
    }

    pub fn sleeps(self) -> bool {
        matches!(self, Self::ResetSleepSwitch | Self::SleepSwitch)
    }

    pub fn switches(self) -> bool {
        !matches!(self, Self::Reset | Self::Close)
    }
}

/// How the web page sits in the window: inset as a rounded card, or filling its area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageStyle {
    #[default]
    Card,
    EdgeToEdge,
}

impl PageStyle {
    pub const ALL: [Self; 2] = [Self::Card, Self::EdgeToEdge];

    pub fn label(self) -> &'static str {
        match self {
            Self::Card => "As a card",
            Self::EdgeToEdge => "Edge to edge",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::EdgeToEdge => "edge_to_edge",
        }
    }
}

/// How the compact toolbar sits over the page: in a row of its own above it, or floating on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompactToolbarStyle {
    #[default]
    Docked,
    Floating,
}

impl CompactToolbarStyle {
    pub const ALL: [Self; 2] = [Self::Docked, Self::Floating];

    pub fn label(self) -> &'static str {
        match self {
            Self::Docked => "Docked",
            Self::Floating => "Floating",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Docked => "docked",
            Self::Floating => "floating",
        }
    }
}

/// Who draws the window frame on Linux and Windows. Changes apply after a restart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowDecorations {
    /// System decorations on tiling window managers, Elaris's own elsewhere.
    #[default]
    Auto,
    /// The compositor's frame, or none at all on tiling window managers.
    System,
    /// Elaris draws the title bar and window controls.
    Elaris,
}

impl WindowDecorations {
    pub const ALL: [Self; 3] = [Self::Auto, Self::System, Self::Elaris];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::System => "System",
            Self::Elaris => "Elaris",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::System => "system",
            Self::Elaris => "elaris",
        }
    }

    pub fn from_config_key(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.config_key().eq_ignore_ascii_case(value))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DownloadDirectory {
    #[default]
    Default,
    Custom(PathBuf),
}

impl DownloadDirectory {
    pub fn custom(path: PathBuf) -> Result<Self, String> {
        if !path.is_absolute() {
            return Err("Download directory must be an absolute path".to_owned());
        }
        if path.to_str().is_none() {
            return Err(
                "Download directory must be representable as UTF-8 in config.toml".to_owned(),
            );
        }
        Ok(Self::Custom(path))
    }
}

/// Maximum size of user-authored filter rules sent to the content blocker.
pub const MAX_CUSTOM_CONTENT_BLOCKER_FILTERS_BYTES: usize = 4 * 1024 * 1024;
/// Maximum size of a local filter list imported into the content blocker.
pub const MAX_CONTENT_BLOCKER_LIST_BYTES: u64 = 64 * 1024 * 1024;

/// Validates manual rules against the syntax supported by the pinned Ladybird engine.
pub fn validate_content_blocker_rules(rules: &str) -> Result<(), String> {
    crate::shields::validate_rules(rules)
}

/// A built-in list with a stable identity independent of the rendering engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContentBlockList {
    EasyList,
    EasyPrivacy,
    CookieNotices,
    Annoyances,
    German,
    French,
    Spanish,
}

impl ContentBlockList {
    pub const ALL: [Self; 7] = [
        Self::EasyList,
        Self::EasyPrivacy,
        Self::CookieNotices,
        Self::Annoyances,
        Self::German,
        Self::French,
        Self::Spanish,
    ];

    pub const fn identifier(self) -> &'static str {
        match self {
            Self::EasyList => "easyList",
            Self::EasyPrivacy => "easyPrivacy",
            Self::CookieNotices => "easyListCookie",
            Self::Annoyances => "fanboyAnnoyances",
            Self::German => "easyListGermany",
            Self::French => "listeFr",
            Self::Spanish => "easyListSpanish",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::EasyList => "easylist",
            Self::EasyPrivacy => "easyprivacy",
            Self::CookieNotices => "cookie_notices",
            Self::Annoyances => "annoyances",
            Self::German => "german",
            Self::French => "french",
            Self::Spanish => "spanish",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::EasyList => "Ads",
            Self::EasyPrivacy => "Trackers",
            Self::CookieNotices => "Cookie banners",
            Self::Annoyances => "Pop-ups and distractions",
            Self::German => "German",
            Self::French => "French",
            Self::Spanish => "Spanish",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::EasyList => "Block ads with the filter sources you choose below.",
            Self::EasyPrivacy => {
                "Block known third-party trackers and fingerprinting scripts, even before lists download."
            }
            Self::CookieNotices => "Hide requests to accept cookies.",
            Self::Annoyances => "Hide newsletter prompts, social widgets and other distractions.",
            Self::German => "Add filters for German-language sites.",
            Self::French => "Add filters for French-language sites.",
            Self::Spanish => "Add filters for Spanish-language sites.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdSource {
    EasyList,
    UBlockOrigin,
    Brave,
    UrlHaus,
}

impl AdSource {
    pub const ALL: [Self; 4] = [
        Self::EasyList,
        Self::UBlockOrigin,
        Self::Brave,
        Self::UrlHaus,
    ];

    pub fn config_key(self) -> &'static str {
        match self {
            Self::EasyList => "easylist",
            Self::UBlockOrigin => "ublock",
            Self::Brave => "brave",
            Self::UrlHaus => "urlhaus",
        }
    }
}

/// Whether the content blocker is on, which built-in lists it uses, and any user-authored rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentBlocking {
    pub enabled: bool,
    pub aggressive: bool,
    pub disabled_sites: BTreeSet<String>,
    pub lists: BTreeSet<ContentBlockList>,
    pub ad_sources: BTreeSet<AdSource>,
    /// User-authored filter rules in the engine's adblock syntax.
    pub custom_filters: String,
}

impl Default for ContentBlocking {
    fn default() -> Self {
        Self {
            enabled: true,
            aggressive: false,
            disabled_sites: BTreeSet::new(),
            lists: BTreeSet::from([ContentBlockList::EasyList, ContentBlockList::EasyPrivacy]),
            ad_sources: AdSource::ALL.into(),
            custom_filters: String::new(),
        }
    }
}

/// The bundled interface font.
pub const DEFAULT_FONT: &str = "Inter";

pub const UI_SCALES: [u16; 11] = [75, 80, 85, 90, 95, 100, 105, 110, 115, 120, 125];

/// Categories offered by manual and on-quit browsing-data cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BrowsingDataKind {
    History,
    SiteData,
    Cache,
    DownloadHistory,
}

impl BrowsingDataKind {
    pub const ALL: [Self; 4] = [
        Self::History,
        Self::SiteData,
        Self::Cache,
        Self::DownloadHistory,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::SiteData => "site_data",
            Self::Cache => "cache",
            Self::DownloadHistory => "download_history",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::History => "Browsing history",
            Self::SiteData => "Cookies and site data",
            Self::Cache => "Cached files",
            Self::DownloadHistory => "Download history",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub confirm_quit: bool,
    /// Deleting a folder that holds tabs asks first.
    pub confirm_folder_delete: bool,
    pub show_space_name: bool,
    pub automatic_update_checks: bool,
    pub automatic_update_downloads: bool,
    pub global_privacy_control: bool,
    pub clear_on_quit: BTreeSet<BrowsingDataKind>,
    pub page_zoom: u16,
    pub site_zoom: BTreeMap<String, u16>,
    /// Explicit force-dark choices keyed by canonical host; absent hosts follow `force_dark`.
    pub site_force_dark: BTreeMap<String, SiteForceDark>,
    pub autoplay: crate::permissions::AutoplayPolicy,
    /// Darkens pages that don't provide a dark theme of their own.
    pub force_dark: bool,
    pub tab_layout: TabLayout,
    pub address_bar: AddressBarPosition,
    /// The horizontal layout puts its tabs, navigation and address bar in a single row.
    pub compact_tabs: bool,
    /// The interface's font family: a CSS family list naming installed or bundled fonts.
    pub font: String,
    #[cfg(target_os = "linux")]
    pub follow_desktop_font: bool,
    /// A hidden vertical sidebar leaves a toolbar above the page. Off, with the address bar in the
    /// sidebar, the page fills the window and the sidebar floats in with the address bar.
    pub collapsed_toolbar: bool,
    /// Keeps the horizontal tab row visible when no tabs are open.
    pub show_tab_strip_when_empty: bool,
    /// The horizontal layout shows pinned tabs as full tabs with titles instead of icons.
    pub horizontal_full_pinned_tabs: bool,
    /// The sidebar shows pinned tabs as a grid of icons instead of one row each.
    pub pinned_tabs_grid: bool,
    pub bookmarks_bar: BookmarksBar,
    pub horizontal_connected_tabs: bool,
    /// Closing the only tab of a horizontal window closes the window. Off, a New Tab replaces it.
    pub close_window_with_last_tab: bool,
    pub sidebar_side: SidebarSide,
    pub new_tab_position: NewTabPosition,
    pub new_tab_opens: NewTabTarget,
    pub page_style: PageStyle,
    pub compact_toolbar_style: CompactToolbarStyle,
    /// What closing a pinned or favourite tab does.
    pub pinned_close: PinnedClose,
    /// Restored pinned and favourite tabs open their pinned page instead of the last one shown.
    pub pinned_restore_home: bool,
    /// An address typed into a pinned or favourite tab opens in a new tab when it is on another site.
    pub pinned_other_sites_in_new_tab: bool,
    /// Each favourite shows in one space instead of in every space of its profile.
    pub separate_favourites: bool,
    pub archive_hours: u16,
    /// A link a page opens in a background tab comes to the front instead, and one it opens in
    /// front stays in the background.
    pub switch_to_link_tabs: bool,
    /// Which click on a link previews it in Peek.
    pub peek_click: PeekClick,
    pub link_routes: Vec<(String, String)>,
    pub toolbar: Toolbar,
    pub horizontal_toolbar: Toolbar,
    /// The vertical sidebar's width in points, as last dragged; none keeps the built-in width.
    pub sidebar_width: Option<u16>,
    /// The vertical sidebar was last left hidden, so new windows open with it hidden.
    pub sidebar_collapsed: bool,
    /// Show the sidebar feedback button. Dismissing it only hides it until the next launch.
    pub show_feedback_bar: bool,
    pub window_decorations: WindowDecorations,
    /// Legacy setting retained for config compatibility; Linux no longer draws page frames in Rune.
    pub rune_compositor: bool,
    /// Whether development and alpha builds show their channel tag on the macOS Dock icon.
    pub show_dock_tag: bool,
    pub split_view_limit: usize,
    /// Whether every pane of a split shows its title; otherwise only the focused pane does.
    pub split_all_titles: bool,
    pub accent_color: AccentColor,
    /// Whether the user picked the accent, rather than keeping the default or the desktop's.
    pub accent_chosen: bool,
    #[cfg(target_os = "linux")]
    pub desktop_accent: Option<[u8; 3]>,
    pub search_engine: SearchEngine,
    /// The user's own providers from `[search.engines]`, in config order.
    pub custom_search_engines: Vec<CustomSearchEngine>,
    /// Keywords the user gave the built-in providers, by config key, from `[search.keywords]`.
    /// `None` turns one off; providers not listed keep their defaults.
    pub built_in_keywords: BTreeMap<String, Option<String>>,
    /// The address bar and new-tab search offer to open a web link the user copied.
    pub suggest_copied_links: bool,
    pub download_directory: DownloadDirectory,
    pub ask_download_location: bool,
    pub hide_idle_downloads_button: bool,
    pub startup: StartupMode,
    pub glass_enabled: bool,
    pub glass_style: GlassStyle,
    /// How much of the window's colour tints the glass, 0 through 100. The settings page shows
    /// the inverse as transparency.
    pub tint_opacity: u8,
    /// Whether the still noise over the window is shown. It works with or without glass.
    pub grain_enabled: bool,
    /// How strong the still noise is, 0 through 100.
    pub grain: u8,
    /// Interface size as a percentage of the desktop scale, independent of page zoom.
    pub ui_scale: u16,
    pub reduce_motion: bool,
    /// Extensions pinned to the toolbar, in order.
    pub pinned_extensions: crate::pinned_extensions::PinnedExtensions,
    pub extension_access: crate::extension_access::ExtensionAccess,
    pub extension_warning_acknowledged: bool,
    pub memory_saver: elaris_memory_saver::MemorySaver,
    /// Sites whose tabs Memory Saver never puts to sleep, as [`elaris_memory_saver::site_of`] names them.
    pub keep_awake_sites: Vec<String>,
    pub keep_spare_renderer: bool,
    pub webpage_themes: bool,
    pub containers_enabled: bool,
    pub content_blocking: ContentBlocking,
    /// Keyboard shortcut overrides from `[keybindings]`; actions not listed keep their defaults.
    pub keybindings: crate::keybindings::KeyBindings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            confirm_quit: true,
            confirm_folder_delete: true,
            show_space_name: true,
            automatic_update_checks: true,
            automatic_update_downloads: true,
            global_privacy_control: true,
            clear_on_quit: BTreeSet::new(),
            page_zoom: 100,
            site_zoom: BTreeMap::new(),
            site_force_dark: BTreeMap::new(),
            autoplay: crate::permissions::AutoplayPolicy::Allow,
            force_dark: false,
            tab_layout: TabLayout::default(),
            address_bar: AddressBarPosition::default(),
            compact_tabs: false,
            font: DEFAULT_FONT.to_owned(),
            #[cfg(target_os = "linux")]
            follow_desktop_font: true,
            collapsed_toolbar: true,
            show_tab_strip_when_empty: false,
            horizontal_full_pinned_tabs: true,
            pinned_tabs_grid: false,
            bookmarks_bar: BookmarksBar::default(),
            horizontal_connected_tabs: false,
            close_window_with_last_tab: true,
            sidebar_side: SidebarSide::default(),
            new_tab_position: NewTabPosition::default(),
            new_tab_opens: NewTabTarget::default(),
            page_style: PageStyle::default(),
            compact_toolbar_style: CompactToolbarStyle::default(),
            pinned_close: PinnedClose::default(),
            pinned_restore_home: false,
            pinned_other_sites_in_new_tab: true,
            separate_favourites: false,
            archive_hours: 0,
            switch_to_link_tabs: false,
            peek_click: PeekClick::Shift,
            link_routes: Vec::new(),
            toolbar: Toolbar::default(),
            horizontal_toolbar: Toolbar::horizontal(),
            sidebar_width: None,
            sidebar_collapsed: false,
            show_feedback_bar: true,
            window_decorations: WindowDecorations::default(),
            rune_compositor: false,
            show_dock_tag: true,
            split_view_limit: 2,
            split_all_titles: true,
            accent_color: AccentColor::Blue,
            accent_chosen: false,
            #[cfg(target_os = "linux")]
            desktop_accent: None,
            search_engine: SearchEngine::Google,
            custom_search_engines: Vec::new(),
            built_in_keywords: BTreeMap::new(),
            suggest_copied_links: false,
            download_directory: DownloadDirectory::Default,
            ask_download_location: false,
            hide_idle_downloads_button: false,
            startup: StartupMode::RestoreSession,
            glass_enabled: !cfg!(target_os = "linux"),
            glass_style: GlassStyle::Frosted,
            tint_opacity: 20,
            grain_enabled: false,
            grain: 40,
            ui_scale: 100,
            reduce_motion: false,
            pinned_extensions: Default::default(),
            extension_access: Default::default(),
            extension_warning_acknowledged: false,
            memory_saver: elaris_memory_saver::MemorySaver::default(),
            keep_awake_sites: Vec::new(),
            keep_spare_renderer: false,
            webpage_themes: false,
            containers_enabled: false,
            content_blocking: ContentBlocking::default(),
            keybindings: Default::default(),
        }
    }
}

impl Settings {
    pub fn set_font(&mut self, font: &str) -> bool {
        let changed = self.font != font;
        #[cfg(target_os = "linux")]
        let changed = std::mem::take(&mut self.follow_desktop_font) || changed;
        if changed {
            font.clone_into(&mut self.font);
        }
        changed
    }

    pub fn set_accent_color(&mut self, accent_color: AccentColor) -> bool {
        let changed = self.accent_color != accent_color || !self.accent_chosen;
        #[cfg(target_os = "linux")]
        {
            self.desktop_accent = None;
        }
        self.accent_chosen = true;
        self.accent_color = accent_color;
        changed
    }
    pub fn accent(&self) -> Accent {
        #[cfg(target_os = "linux")]
        if let Some(rgb) = self.desktop_accent {
            return Accent::Desktop(rgb);
        }
        Accent::Named(self.accent_color)
    }
    pub fn set_search_engine(&mut self, search_engine: SearchEngine) {
        self.search_engine = search_engine;
    }

    /// The name of a search provider, built in or the user's own.
    pub fn search_engine_label(&self, engine: SearchEngine) -> &str {
        engine.label(&self.custom_search_engines)
    }

    /// The URL that searches for `query` with the chosen provider.
    pub fn search_url(&self, query: &str) -> String {
        self.search_url_with(self.search_engine, query)
    }

    pub fn search_url_with(&self, engine: SearchEngine, query: &str) -> String {
        crate::address::search_url(engine, &self.custom_search_engines, query)
    }

    /// The keyword that searches with `engine`. A built-in provider's default gives way to the
    /// same keyword set for another provider.
    pub fn search_keyword(&self, engine: SearchEngine) -> Option<&str> {
        match engine.default_keyword() {
            Some(default) if !self.built_in_keywords.contains_key(engine.config_key(&[])) => {
                Some(default).filter(|keyword| self.chosen_keyword_owner(keyword).is_none())
            }
            _ => self.chosen_keyword(engine),
        }
    }

    /// The provider whose keyword is exactly `typed`, in any case.
    pub fn engine_for_keyword(&self, typed: &str) -> Option<SearchEngine> {
        let typed = typed.to_lowercase();
        SearchEngine::all(&self.custom_search_engines)
            .find(|engine| self.search_keyword(*engine) == Some(typed.as_str()))
    }

    /// The keyword the user set for `engine`, leaving out defaults.
    fn chosen_keyword(&self, engine: SearchEngine) -> Option<&str> {
        match engine {
            SearchEngine::Custom(index) => self.custom_search_engines.get(index)?.keyword(),
            built_in => self
                .built_in_keywords
                .get(built_in.config_key(&[]))?
                .as_deref(),
        }
    }

    fn chosen_keyword_owner(&self, keyword: &str) -> Option<SearchEngine> {
        SearchEngine::all(&self.custom_search_engines)
            .find(|engine| self.chosen_keyword(*engine) == Some(keyword))
    }

    /// Gives `engine` a keyword no other provider uses, or none when `keyword` is blank.
    pub fn set_search_keyword(
        &mut self,
        engine: SearchEngine,
        keyword: &str,
    ) -> Result<(), String> {
        crate::address::parse_keyword(keyword)
            .and_then(|keyword| {
                let owner = keyword
                    .as_deref()
                    .and_then(|keyword| self.engine_for_keyword(keyword));
                self.assign_keyword(engine, keyword, owner)
            })
            .map_err(|error| error.replacen("the keyword", "The keyword", 1) + ".")
    }

    /// As [`Self::set_search_keyword`], for a keyword from the config file, which may take a
    /// built-in provider's default.
    pub(crate) fn load_search_keyword(
        &mut self,
        engine: SearchEngine,
        keyword: &str,
    ) -> Result<(), String> {
        let keyword = crate::address::parse_keyword(keyword)?;
        let owner = keyword
            .as_deref()
            .and_then(|keyword| self.chosen_keyword_owner(keyword));
        self.assign_keyword(engine, keyword, owner)
    }

    fn assign_keyword(
        &mut self,
        engine: SearchEngine,
        keyword: Option<String>,
        owner: Option<SearchEngine>,
    ) -> Result<(), String> {
        if let (Some(keyword), Some(owner)) = (&keyword, owner.filter(|owner| *owner != engine)) {
            return Err(format!(
                "the keyword {keyword} is already used by {}",
                self.search_engine_label(owner)
            ));
        }
        match engine {
            SearchEngine::Custom(index) => {
                if let Some(engine) = self.custom_search_engines.get_mut(index) {
                    engine.keyword = keyword;
                }
            }
            built_in => {
                self.built_in_keywords
                    .insert(built_in.config_key(&[]).to_owned(), keyword);
            }
        }
        Ok(())
    }

    /// Adds a provider named `name` that searches with `url`, keyed by a slug of its name that no
    /// other provider uses. `keyword` may be blank. Returns the new provider.
    pub fn add_custom_search_engine(
        &mut self,
        name: &str,
        url: &str,
        keyword: &str,
    ) -> Result<SearchEngine, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name for the search engine.".to_owned());
        }
        let slug: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .split('-')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let base = if slug.is_empty() {
            "engine".to_owned()
        } else {
            slug
        };
        let taken =
            |key: &str| SearchEngine::from_config_key(key, &self.custom_search_engines).is_some();
        let key = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base}-{n}")))
            .find(|key| !taken(key))
            .expect("an unused key exists");
        let engine = CustomSearchEngine::new(&key, name, url.trim()).map_err(|error| {
            let mut error = error.replacen("its url", "The address", 1);
            error.push('.');
            error
        })?;
        self.custom_search_engines.push(engine);
        let engine = SearchEngine::Custom(self.custom_search_engines.len() - 1);
        if let Err(error) = self.set_search_keyword(engine, keyword) {
            self.custom_search_engines.pop();
            return Err(error);
        }
        Ok(engine)
    }

    /// Removes one of the user's providers. Choosing it falls back to the default provider, and
    /// later providers keep pointing at the same engines.
    pub fn remove_custom_search_engine(&mut self, index: usize) {
        if index >= self.custom_search_engines.len() {
            return;
        }
        self.custom_search_engines.remove(index);
        self.search_engine = match self.search_engine {
            SearchEngine::Custom(chosen) if chosen == index => SearchEngine::default(),
            SearchEngine::Custom(chosen) if chosen > index => SearchEngine::Custom(chosen - 1),
            other => other,
        };
    }

    /// Records the chosen provider as `[search].engine` would name it.
    pub fn search_engine_change(&self) -> SettingsChange {
        SettingsChange::SearchEngine(
            self.search_engine
                .config_key(&self.custom_search_engines)
                .to_owned(),
        )
    }

    pub fn set_download_directory(
        &mut self,
        download_directory: DownloadDirectory,
    ) -> Result<(), String> {
        if let DownloadDirectory::Custom(path) = &download_directory {
            DownloadDirectory::custom(path.clone())?;
        }
        self.download_directory = download_directory;
        Ok(())
    }

    pub fn set_startup(&mut self, startup: StartupMode) {
        self.startup = startup;
    }

    pub fn set_glass_enabled(&mut self, enabled: bool) {
        self.glass_enabled = enabled;
    }

    pub fn set_glass_style(&mut self, style: GlassStyle) {
        self.glass_style = style;
    }

    pub fn set_tint_opacity(&mut self, opacity: u8) {
        self.tint_opacity = opacity.min(100);
    }

    pub fn set_grain_enabled(&mut self, enabled: bool) {
        self.grain_enabled = enabled;
    }

    pub fn set_grain(&mut self, grain: u8) {
        self.grain = grain.min(100);
    }

    pub fn set_reduce_motion(&mut self, enabled: bool) {
        self.reduce_motion = enabled;
    }

    pub fn set_show_dock_tag(&mut self, enabled: bool) {
        self.show_dock_tag = enabled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsChange {
    ConfirmQuit(bool),
    ConfirmFolderDelete(bool),
    ShowSpaceName(bool),
    AutomaticUpdate {
        checks: bool,
        enabled: bool,
    },
    GlobalPrivacyControl(bool),
    ClearOnQuit(BTreeSet<BrowsingDataKind>),
    PageZoom(u16),
    SiteZoom(String, Option<u16>),
    Autoplay(crate::permissions::AutoplayPolicy),
    TabLayout(TabLayout),
    AddressBar(AddressBarPosition),
    CompactTabs(bool),
    Font(String),
    CollapsedToolbar(bool),
    ShowTabStripWhenEmpty(bool),
    HorizontalFullPinnedTabs(bool),
    PinnedTabsGrid(bool),
    BookmarksBar(BookmarksBar),
    HorizontalConnectedTabs(bool),
    CloseWindowWithLastTab(bool),
    SidebarSide(SidebarSide),
    NewTabPosition(NewTabPosition),
    NewTabOpens(NewTabTarget),
    PageStyle(PageStyle),
    CompactToolbarStyle(CompactToolbarStyle),
    PinnedClose(PinnedClose),
    PinnedRestoreHome(bool),
    PinnedOtherSitesInNewTab(bool),
    SeparateFavourites(bool),
    ArchiveHours(u16),
    SwitchToLinkTabs(bool),
    PeekClick(PeekClick),
    LinkRoutes(Vec<(String, String)>),
    Toolbar(Toolbar),
    HorizontalToolbar(Toolbar),
    SidebarWidth(u16),
    SidebarCollapsed(bool),
    ShowFeedbackBar(bool),
    WindowDecorations(WindowDecorations),
    RuneCompositor(bool),
    ShowDockTag(bool),
    /// The provider's `[search].engine` key.
    SearchEngine(String),
    /// The whole `[search.engines]` table.
    SearchEngines(Vec<CustomSearchEngine>),
    /// The keyword of the provider with this config key, or `None` to turn it off.
    SearchKeyword(String, Option<String>),
    SuggestCopiedLinks(bool),
    /// The whole `[keybindings]` table.
    KeyBindings(crate::keybindings::KeyBindings),
    DownloadDirectory(DownloadDirectory),
    AskDownloadLocation(bool),
    HideIdleDownloadsButton(bool),
    Startup(StartupMode),
    GlassEnabled(bool),
    GlassStyle(GlassStyle),
    TintOpacity(u8),
    GrainEnabled(bool),
    Grain(u8),
    UiScale(u16),
    ReduceMotion(bool),
    PinnedExtensions(crate::pinned_extensions::PinnedExtensions),
    ExtensionAccess(crate::extension_access::ExtensionAccess),
    ExtensionWarningAcknowledged,
    ForceDark(bool),
    /// Adds or removes one host's force-dark override.
    SiteForceDark(String, SiteForceDark),
    MemorySaver(elaris_memory_saver::MemorySaver),
    KeepAwakeSites(Vec<String>),
    KeepSpareRenderer(bool),
    WebpageThemes(bool),
    Containers(bool),
    SplitViewLimit(usize),
    SplitAllTitles(bool),
    ContentBlocking(bool),
    ShieldsAggressive(bool),
    ShieldsExceptions(BTreeSet<String>),
    ShieldsAdSources(BTreeSet<AdSource>),
    ContentBlockingList(ContentBlockList, bool),
    ContentBlockingCustomFilters(String),
}

impl SettingsChange {
    /// Whether saving this change leaves nothing of `older` in the file.
    pub fn replaces(&self, older: &Self) -> bool {
        match (self, older) {
            (Self::SiteZoom(new, _), Self::SiteZoom(old, _))
            | (Self::SiteForceDark(new, _), Self::SiteForceDark(old, _))
            | (Self::SearchKeyword(new, _), Self::SearchKeyword(old, _)) => new == old,
            (Self::ContentBlockingList(new, _), Self::ContentBlockingList(old, _)) => new == old,
            (
                Self::AutomaticUpdate { checks: new, .. },
                Self::AutomaticUpdate { checks: old, .. },
            ) => new == old,
            // A custom provider's keyword is saved in its own table.
            (Self::SearchEngines(_), Self::SearchKeyword(engine, _)) => {
                SearchEngine::from_config_key(engine, &[]).is_none()
            }
            _ => std::mem::discriminant(self) == std::mem::discriminant(older),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_replaces_only_older_ones_to_the_same_value() {
        let zoom = |site: &str, zoom| SettingsChange::SiteZoom(site.to_owned(), zoom);
        assert!(zoom("https://a.test", None).replaces(&zoom("https://a.test", Some(150))));
        assert!(!zoom("https://a.test", None).replaces(&zoom("https://b.test", Some(150))));
        assert!(SettingsChange::PageZoom(90).replaces(&SettingsChange::PageZoom(120)));
        assert!(!SettingsChange::PageZoom(90).replaces(&SettingsChange::ForceDark(true)));

        let update = |checks| SettingsChange::AutomaticUpdate {
            checks,
            enabled: true,
        };
        assert!(update(true).replaces(&update(true)));
        assert!(!update(true).replaces(&update(false)));

        let engines = SettingsChange::SearchEngines(Vec::new());
        let keyword = |engine: &str| SettingsChange::SearchKeyword(engine.to_owned(), None);
        assert!(engines.replaces(&keyword("kagi")));
        assert!(!engines.replaces(&keyword("google")));
    }

    #[test]
    fn keywords_are_unique_and_ignore_case() {
        let mut settings = Settings::default();
        let url = "https://github.com/search?q=%s";
        let github = settings
            .add_custom_search_engine("GitHub", url, " GH ")
            .unwrap();
        assert_eq!(settings.search_keyword(github), Some("gh"));
        assert_eq!(settings.engine_for_keyword("Gh"), Some(github));
        assert_eq!(
            settings.engine_for_keyword("@G"),
            Some(SearchEngine::Google)
        );
        assert_eq!(settings.engine_for_keyword("g"), None);
        assert_eq!(settings.engine_for_keyword(""), None);
        assert_eq!(
            settings.search_url_with(github, "a&b c#\u{e9}"),
            "https://github.com/search?q=a%26b%20c%23%C3%A9"
        );

        // A refused keyword adds nothing.
        let error = settings
            .add_custom_search_engine("Other", url, "gh")
            .unwrap_err();
        assert_eq!(error, "The keyword gh is already used by GitHub.");
        assert_eq!(settings.custom_search_engines.len(), 1);
        let error = settings.set_search_keyword(github, "@g").unwrap_err();
        assert_eq!(error, "The keyword @g is already used by Google.");
        for invalid in ["g h", "g/h", ">gh"] {
            assert!(settings.set_search_keyword(github, invalid).is_err());
        }
        assert_eq!(settings.search_keyword(github), Some("gh"));

        // Turning a default off frees it for another provider.
        settings
            .set_search_keyword(SearchEngine::Google, "")
            .unwrap();
        assert_eq!(settings.search_keyword(SearchEngine::Google), None);
        settings.set_search_keyword(github, "@g").unwrap();
        assert_eq!(settings.engine_for_keyword("@g"), Some(github));
    }

    #[test]
    fn custom_engines_get_unique_keys_and_removal_keeps_the_choice() {
        let mut settings = Settings::default();
        let url = "https://example.com/?q=%s";
        settings
            .add_custom_search_engine("My Engine!", url, "")
            .unwrap();
        let second = settings
            .add_custom_search_engine("my engine", url, "")
            .unwrap();
        settings
            .add_custom_search_engine("Google", url, "")
            .unwrap();
        let keys: Vec<_> = settings
            .custom_search_engines
            .iter()
            .map(|e| e.key())
            .collect();
        assert_eq!(keys, ["my-engine", "my-engine-2", "google-2"]);
        assert!(settings.add_custom_search_engine(" ", url, "").is_err());
        let error = settings
            .add_custom_search_engine("X", "example.com", "")
            .unwrap_err();
        assert!(error.starts_with("The address must start"), "{error}");

        settings.set_search_engine(second);
        settings.remove_custom_search_engine(0);
        assert_eq!(settings.search_engine, SearchEngine::Custom(0));
        assert_eq!(
            settings.search_engine_label(settings.search_engine),
            "my engine"
        );
        settings.remove_custom_search_engine(0);
        assert_eq!(settings.search_engine, SearchEngine::default());
    }

    #[test]
    fn defaults_are_sensible_and_download_paths_are_validated() {
        let settings = Settings::default();
        assert_eq!(settings.search_engine, SearchEngine::Google);
        assert_eq!(settings.download_directory, DownloadDirectory::Default);
        assert!(!settings.ask_download_location);
        assert_eq!(settings.startup, StartupMode::RestoreSession);

        assert!(DownloadDirectory::custom(PathBuf::from("relative")).is_err());
        assert_eq!(
            DownloadDirectory::custom(PathBuf::from("/tmp/downloads")),
            Ok(DownloadDirectory::Custom(PathBuf::from("/tmp/downloads")))
        );
    }

    #[test]
    fn content_blocker_validation_accepts_supported_rules_and_comments() {
        let rules = "! personal rules\n[Adblock Plus 2.0]\n||ads.example^\n@@||safe.example^\nexample.com##.advert\n";
        assert_eq!(validate_content_blocker_rules(rules), Ok(()));
    }

    #[test]
    fn content_blocker_validation_reports_unsupported_line_without_applying_it() {
        let error =
            validate_content_blocker_rules("||ads.example^\n||broken.example^$unknownoption")
                .unwrap_err();
        assert!(error.starts_with("Line 2:"), "{error}");
    }
}
