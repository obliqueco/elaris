// SPDX-License-Identifier: GPL-3.0-only

use std::path::PathBuf;

use crate::engine::{
    Command, PRIVATE_PERMISSION_KINDS, PrivateForceDarkChange, PrivatePermissionChange, ViewCommand,
};
use crate::tab::TabId;
use elaris_core::address::SearchEngine;
#[cfg(not(elaris_ui = "linux"))]
use elaris_core::appearance::GlassStyle;
use elaris_core::appearance::{Accent, AccentColor};
use elaris_core::config::{ConfigLoad, ResetScope};
use elaris_core::context::ProfileId;
use elaris_core::permissions::{AutoplayPolicy, PermissionKind, PermissionState, PermissionStore};
#[cfg(elaris_ui = "linux")]
use elaris_core::settings::WindowDecorations;
use elaris_core::settings::{
    AddressBarPosition, BookmarksBar, CompactToolbarStyle, ContentBlockList, DownloadDirectory,
    LAYOUT_PRESETS, LayoutPresetId, NewTabPosition, NewTabTarget, PageStyle, PeekClick,
    PinnedClose, Settings, SettingsChange, SidebarSide, SiteForceDark, StartupMode, TabLayout,
    Toolbar,
};
use elaris_core::shared_settings::SettingsGroup;
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_session::spaces::{SpaceId, SpaceTheme};

/// Whose window effects a control edits. A slider can receive its cancelled release after the
/// window has switched spaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectOwner {
    Space(SpaceId),
    Profile(ProfileId),
}

/// A profile can remember a strength even while its slider reads Off.
pub(super) enum MaterialDrag {
    ProfileGrain(ProfileId, bool, u8),
    SpaceGrain(SpaceId, u8),
    Transparency(EffectOwner, u8),
}

impl EffectOwner {
    /// Tells controls of different owners apart. A held drag follows a rebuilt control with the
    /// same key, and a new owner ends it.
    pub(crate) fn key(self, control: &str) -> String {
        match self {
            Self::Space(id) => format!("{control}-space-{}", id.raw()),
            Self::Profile(id) => format!("{control}-profile-{}", id.raw()),
        }
    }

    fn theme(self, state: &super::AppState) -> Option<SpaceTheme> {
        match self {
            Self::Space(id) => state.browser.spaces().get(id)?.theme,
            Self::Profile(_) => None,
        }
    }

    fn edit_theme(self, state: &mut super::AppState, edit: impl FnOnce(&mut SpaceTheme)) {
        let Self::Space(id) = self else {
            return;
        };
        // Closing Customize can replace this Space's theme with another window's edit.
        if state.customize.is_some_and(|open| open.space == id) && self.theme(state).is_some() {
            state.close_customize();
        }
        let Some(mut mix) = self.theme(state) else {
            return;
        };
        edit(&mut mix);
        state.browser.set_space_theme(id, Some(mix));
    }

    pub(crate) fn begin_grain_drag(self, state: &mut super::AppState) {
        state.material_drag = Some(match self {
            Self::Space(id) => MaterialDrag::SpaceGrain(id, self.grain(state)),
            Self::Profile(id) => {
                let settings = state.settings_of(id);
                MaterialDrag::ProfileGrain(id, settings.grain_enabled, settings.grain)
            }
        });
    }

    pub(crate) fn begin_transparency_drag(self, state: &mut super::AppState) {
        state.material_drag = Some(MaterialDrag::Transparency(self, self.transparency(state)));
    }

    pub(crate) fn grain(self, state: &super::AppState) -> u8 {
        match self {
            Self::Space(_) => self.theme(state).map_or(0, |mix| mix.noise),
            Self::Profile(id) => {
                let settings = state.settings_of(id);
                if settings.grain_enabled {
                    settings.grain
                } else {
                    0
                }
            }
        }
    }

    pub(crate) fn set_grain(self, state: &mut super::AppState, grain: u8) {
        match self {
            Self::Profile(id) => {
                let _ = state.as_profile(id, |state| {
                    state.set_grain_enabled(grain > 0);
                    if grain > 0 {
                        state.set_grain(grain);
                    }
                });
            }
            Self::Space(_) => self.edit_theme(state, |mix| mix.noise = grain.min(100)),
        }
    }

    pub(crate) fn glass(self, state: &super::AppState) -> bool {
        match self {
            Self::Space(_) => self.theme(state).is_some_and(|mix| mix.glass),
            Self::Profile(id) => state.settings_of(id).glass_enabled,
        }
    }

    pub(crate) fn set_glass(self, state: &mut super::AppState, enabled: bool) {
        match self {
            Self::Space(_) => self.edit_theme(state, |mix| mix.glass = enabled),
            Self::Profile(id) => {
                let _ = state.as_profile(id, |state| state.set_glass_enabled(enabled));
            }
        }
    }

    /// The inverse of the tint strength, which for a space is also the slider in Customize.
    pub(crate) fn transparency(self, state: &super::AppState) -> u8 {
        let tint = match self {
            Self::Space(_) => self.theme(state).map_or(100, |mix| mix.intensity),
            Self::Profile(id) => state.settings_of(id).tint_opacity,
        };
        100u8.saturating_sub(tint)
    }

    pub(crate) fn set_transparency(self, state: &mut super::AppState, transparency: u8) {
        let tint = 100u8.saturating_sub(transparency);
        match self {
            Self::Space(_) => self.edit_theme(state, |mix| mix.intensity = tint),
            Self::Profile(id) => {
                let _ = state.as_profile(id, |state| state.set_tint_opacity(tint));
            }
        }
    }
}

impl super::AppState {
    pub(crate) fn global_privacy_control(&self) -> bool {
        self._profile
            .as_ref()
            .map_or(self.settings.global_privacy_control, |profile| {
                profile.global_privacy_control()
            })
    }

    /// Editable switches follow the latest click. Read-only views and the engine use the saved choice.
    pub(crate) fn gpc_switch_value(&self) -> bool {
        if self.engine_owner().default_session()
            && let Some(requested) = self
                .storage
                .as_ref()
                .and_then(|storage| storage.pending_gpc())
        {
            return requested;
        }
        self.global_privacy_control()
    }

    pub(crate) fn set_global_privacy_control(&mut self, enabled: bool) {
        if !self.engine_owner().default_session() {
            return;
        }
        self.displayed_gpc = None;
        self.queue_config_change(|storage| {
            storage.save_setting(SettingsChange::GlobalPrivacyControl(enabled))
        });
    }

    pub(crate) fn set_confirm_quit(&mut self, enabled: bool) {
        if self.settings.confirm_quit != enabled {
            self.settings.confirm_quit = enabled;
            self.save_setting(SettingsChange::ConfirmQuit(enabled));
        }
    }

    pub(crate) fn set_confirm_folder_delete(&mut self, enabled: bool) {
        if self.settings.confirm_folder_delete != enabled {
            self.settings.confirm_folder_delete = enabled;
            self.save_setting(SettingsChange::ConfirmFolderDelete(enabled));
        }
    }
    pub(crate) fn set_show_space_name(&mut self, enabled: bool) {
        if self.settings.show_space_name != enabled {
            self.spaces_ui.menu_open = false;
            self.settings.show_space_name = enabled;
            self.save_setting(SettingsChange::ShowSpaceName(enabled));
        }
    }

    #[cfg(any(
        all(target_os = "linux", feature = "linux-updates"),
        all(target_os = "macos", feature = "sparkle")
    ))]
    pub(crate) fn save_automatic_update(&mut self, checks: bool, enabled: bool) {
        if checks {
            self.settings.automatic_update_checks = enabled;
        } else {
            self.settings.automatic_update_downloads = enabled;
        }
        self.save_setting(SettingsChange::AutomaticUpdate { checks, enabled });
    }

    pub(crate) fn compact_toolbar(&self) -> bool {
        !self.horizontal_tabs()
            && !self.is_mini()
            && self.toolbar_customize.is_none()
            && self.settings.address_bar == AddressBarPosition::CompactToolbar
    }

    pub(crate) fn horizontal_tabs(&self) -> bool {
        !self.is_mini() && self.settings.tab_layout == TabLayout::Horizontal
    }

    pub(crate) fn set_tab_layout(&mut self, layout: TabLayout) {
        if self.settings.tab_layout != layout {
            self.reset_chrome();
            self.settings.tab_layout = layout;
            self.save_setting(SettingsChange::TabLayout(layout));
        }
    }

    pub(crate) fn layout_preset(&self) -> Option<LayoutPresetId> {
        LAYOUT_PRESETS
            .iter()
            .find(|preset| {
                self.settings.tab_layout == preset.tab_layout
                    && match preset.tab_layout {
                        TabLayout::Vertical => self.settings.address_bar == preset.address_bar,
                        TabLayout::Horizontal => {
                            self.settings.compact_tabs == preset.compact_tabs
                                && (preset.compact_tabs
                                    || self.settings.show_tab_strip_when_empty
                                        == preset.show_tab_strip_when_empty)
                        }
                    }
            })
            .map(|preset| preset.id)
    }

    pub(crate) fn set_layout_preset(&mut self, id: LayoutPresetId) {
        self.sync_shared_settings();
        let preset = id.preset();
        self.set_tab_layout(preset.tab_layout);
        self.set_address_bar(preset.address_bar);
        if preset.tab_layout == TabLayout::Vertical {
            return;
        }
        self.set_compact_tabs(preset.compact_tabs);
        self.set_show_tab_strip_when_empty(preset.show_tab_strip_when_empty);
        self.ensure_horizontal_start_tab();
    }

    /// Page fullscreen hides the toolbar, so use the same floating editor as the compact toolbar.
    pub(crate) fn inline_omnibox(&self) -> bool {
        self.browser.fullscreen_tab().is_none()
            && self.toolbar_address_bar()
            && !self.compact_toolbar()
    }

    /// The horizontal layout always has its toolbar, and a hidden
    /// sidebar hands its address bar to the toolbar. Mini windows have no address bar.
    pub(crate) fn toolbar_address_bar(&self) -> bool {
        !self.is_mini()
            && (self.horizontal_tabs()
                || self.settings.address_bar != AddressBarPosition::Sidebar
                || (self.sidebar.collapsed && self.settings.collapsed_toolbar))
    }

    /// Whether a hidden sidebar leaves the horizontal layout's toolbar, without its tabs, in the
    /// title bar. The compact toolbar keeps its own style.
    pub(crate) fn collapsed_bar(&self) -> bool {
        self.sidebar.collapsed
            && !self.horizontal_tabs()
            && self.toolbar_address_bar()
            && !self.compact_toolbar()
    }

    /// Whether the address bar takes the horizontal layout's style.
    pub(crate) fn horizontal_bar(&self) -> bool {
        self.inline_omnibox() && (self.horizontal_tabs() || self.sidebar.collapsed)
    }

    /// Whether the hidden sidebar takes the toolbar with it, leaving the page the whole window.
    pub(crate) fn toolbar_hidden(&self) -> bool {
        self.sidebar.collapsed && !self.is_mini() && !self.toolbar_address_bar()
    }

    pub(crate) fn set_collapsed_toolbar(&mut self, kept: bool) {
        if self.settings.collapsed_toolbar != kept {
            self.reset_chrome();
            self.settings.collapsed_toolbar = kept;
            self.save_setting(SettingsChange::CollapsedToolbar(kept));
        }
    }

    pub(crate) fn set_address_bar(&mut self, position: AddressBarPosition) {
        if self.settings.address_bar != position {
            self.reset_chrome();
            self.settings.address_bar = position;
            self.save_setting(SettingsChange::AddressBar(position));
        }
    }

    /// Whether the horizontal layout folds its toolbar into the tab strip, as a single row.
    pub(crate) fn compact_tabs(&self) -> bool {
        self.horizontal_tabs() && self.settings.compact_tabs
    }

    pub(crate) fn set_compact_tabs(&mut self, compact: bool) {
        if self.settings.compact_tabs != compact {
            self.reset_chrome();
            self.settings.compact_tabs = compact;
            self.save_setting(SettingsChange::CompactTabs(compact));
        }
    }

    /// Gives the interface the font settings name, once per change.
    pub(crate) fn sync_font(&mut self, tx: &mut elaris_ui::Tx) -> bool {
        if self.applied_font.as_deref() == Some(self.settings.font.as_str()) {
            return false;
        }
        Self::apply_interface_font(tx, &self.settings.font);
        self.applied_font = Some(self.settings.font.clone());
        true
    }

    pub(crate) fn apply_interface_font(tx: &mut elaris_ui::Tx, font: &str) {
        let default = elaris_core::settings::DEFAULT_FONT;
        let sans = if font == default {
            default.to_owned()
        } else {
            format!("{font}, {default}")
        };
        tx.set_window_font_families(sans, default);
    }

    pub(crate) fn set_font(&mut self, font: &str) {
        if self.settings.set_font(font) {
            self.save_setting(SettingsChange::Font(font.to_owned()));
        }
    }

    pub(crate) const FONT_PICKER: &'static str = "settings-font";

    pub(crate) fn prepare_font_picker(&mut self) {
        self.font_search = elaris_ui::TextEdit::default();
        super::fonts::scan();
        self.poll_installed_fonts();
    }

    /// Takes in the installed families once the background scan has listed them, while the
    /// picker is open. Returns whether the list changed.
    pub(crate) fn poll_installed_fonts(&mut self) -> bool {
        if self.open_dropdown != Some(Self::FONT_PICKER) || !self.installed_fonts.is_empty() {
            return false;
        }
        let Some(families) = super::fonts::installed() else {
            return false;
        };
        self.installed_fonts = families.to_vec();
        !self.installed_fonts.is_empty()
    }

    /// The families the font picker offers for its search: the current font first, then the
    /// bundled one, then installed families containing the search text, ignoring case.
    pub(crate) fn font_choices(&self) -> Vec<String> {
        let needle = self.font_search.text.trim().to_lowercase();
        let current = self.settings.font.as_str();
        let default = elaris_core::settings::DEFAULT_FONT;
        let matches = |family: &str| needle.is_empty() || contains_ignoring_case(family, &needle);
        let mut choices = vec![current.to_owned()];
        if default != current && matches(default) {
            choices.push(default.to_owned());
        }
        choices.extend(
            self.installed_fonts
                .iter()
                .filter(|family| family.as_str() != current && family.as_str() != default)
                .filter(|family| matches(family))
                .cloned(),
        );
        choices
    }

    pub(crate) fn set_show_tab_strip_when_empty(&mut self, shown: bool) {
        if self.settings.show_tab_strip_when_empty != shown {
            self.reset_chrome();
            self.settings.show_tab_strip_when_empty = shown;
            self.save_setting(SettingsChange::ShowTabStripWhenEmpty(shown));
        }
    }

    pub(crate) fn connected_tabs(&self) -> bool {
        self.horizontal_tabs() && !self.compact_tabs() && self.settings.horizontal_connected_tabs
    }

    pub(crate) fn set_horizontal_connected_tabs(&mut self, connected: bool) {
        if self.settings.horizontal_connected_tabs != connected {
            self.settings.horizontal_connected_tabs = connected;
            self.save_setting(SettingsChange::HorizontalConnectedTabs(connected));
        }
    }

    pub(crate) fn set_close_window_with_last_tab(&mut self, close: bool) {
        if self.settings.close_window_with_last_tab != close {
            self.settings.close_window_with_last_tab = close;
            self.save_setting(SettingsChange::CloseWindowWithLastTab(close));
        }
    }

    pub(crate) fn set_horizontal_full_pinned_tabs(&mut self, full: bool) {
        if self.settings.horizontal_full_pinned_tabs != full {
            self.reset_tab_chrome();
            self.settings.horizontal_full_pinned_tabs = full;
            self.save_setting(SettingsChange::HorizontalFullPinnedTabs(full));
        }
    }

    /// Whether the sidebar shows pinned tabs as a grid of icons.
    pub(crate) fn pinned_grid(&self) -> bool {
        !self.horizontal_tabs() && self.settings.pinned_tabs_grid
    }

    pub(crate) fn set_pinned_tabs_grid(&mut self, grid: bool) {
        if self.settings.pinned_tabs_grid != grid {
            self.reset_tab_chrome();
            self.settings.pinned_tabs_grid = grid;
            self.save_setting(SettingsChange::PinnedTabsGrid(grid));
        }
    }

    pub(crate) fn bookmarks_bar_visible(&self) -> bool {
        !self.is_mini() && self.browser.fullscreen_tab().is_none() && self.bookmarks_bar_on_page()
    }

    fn bookmarks_bar_on_page(&self) -> bool {
        match self.settings.bookmarks_bar {
            BookmarksBar::Hidden => false,
            BookmarksBar::Always => true,
            BookmarksBar::NewTab => self.browser.active_tab().is_some_and(|tab| {
                tab.internal.as_ref().is_some_and(InternalRoute::is_new_tab)
                    || (tab.url.starts_with("moz-extension://")
                        && self
                            .browser
                            .extension_new_tab_in(tab.profile(), tab.container_id())
                            .as_deref()
                            == Some(tab.url.as_str()))
            }),
        }
    }

    pub(crate) fn toggled_bookmarks_bar(&self) -> BookmarksBar {
        if self.bookmarks_bar_on_page() {
            BookmarksBar::Hidden
        } else {
            BookmarksBar::Always
        }
    }

    pub(crate) fn toggle_bookmarks_bar(&mut self) {
        self.follow_space_profile();
        self.set_bookmarks_bar(self.toggled_bookmarks_bar());
    }

    pub(crate) fn set_bookmarks_bar(&mut self, mode: BookmarksBar) {
        if self.is_mini() || self.settings.bookmarks_bar == mode {
            return;
        }
        self.bookmarks.close_bar_menus();
        self.settings.bookmarks_bar = mode;
        self.save_setting(SettingsChange::BookmarksBar(mode));
    }

    pub(crate) fn sidebar_on_right(&self) -> bool {
        !self.horizontal_tabs() && self.settings.sidebar_side == SidebarSide::Right
    }

    pub(crate) fn set_sidebar_side(&mut self, side: SidebarSide) {
        if self.settings.sidebar_side != side {
            self.reset_tab_chrome();
            self.sidebar.forget_exit();
            self.settings.sidebar_side = side;
            self.save_setting(SettingsChange::SidebarSide(side));
        }
    }

    /// Saves the window frame. The open windows keep theirs, so a change that would give a
    /// different frame asks for a restart.
    #[cfg(elaris_ui = "linux")]
    pub(crate) fn set_window_decorations(&mut self, mode: WindowDecorations) {
        if self.settings.window_decorations == mode {
            return;
        }
        self.settings.window_decorations = mode;
        self.save_setting(SettingsChange::WindowDecorations(mode));
        let running = super::LinuxDecorations::current();
        let next = super::LinuxDecorations::for_setting(
            super::LinuxDecorations::override_setting().unwrap_or(mode),
        );
        self.restart_notice = next != running;
    }

    pub(crate) fn set_pinned_close(&mut self, behaviour: PinnedClose) {
        if self.settings.pinned_close != behaviour {
            self.forget_close_prompt();
            self.settings.pinned_close = behaviour;
            self.save_setting(SettingsChange::PinnedClose(behaviour));
        }
    }

    pub(crate) fn set_pinned_restore_home(&mut self, enabled: bool) {
        if self.settings.pinned_restore_home != enabled {
            self.settings.pinned_restore_home = enabled;
            self.save_setting(SettingsChange::PinnedRestoreHome(enabled));
        }
    }

    pub(crate) fn set_pinned_other_sites_in_new_tab(&mut self, enabled: bool) {
        if self.settings.pinned_other_sites_in_new_tab != enabled {
            self.settings.pinned_other_sites_in_new_tab = enabled;
            self.save_setting(SettingsChange::PinnedOtherSitesInNewTab(enabled));
        }
    }

    pub(crate) fn set_suggest_copied_links(&mut self, enabled: bool) {
        if self.settings.suggest_copied_links != enabled {
            self.settings.suggest_copied_links = enabled;
            self.save_setting(SettingsChange::SuggestCopiedLinks(enabled));
        }
    }

    pub(crate) fn set_switch_to_link_tabs(&mut self, enabled: bool) {
        if self.settings.switch_to_link_tabs != enabled {
            self.settings.switch_to_link_tabs = enabled;
            self.save_setting(SettingsChange::SwitchToLinkTabs(enabled));
        }
    }

    pub(crate) fn set_peek_click(&mut self, click: PeekClick) {
        if self.settings.peek_click != click {
            self.settings.peek_click = click;
            self.save_setting(SettingsChange::PeekClick(click));
        }
    }

    pub(crate) fn set_new_tab_position(&mut self, position: NewTabPosition) {
        if self.settings.new_tab_position != position {
            self.settings.new_tab_position = position;
            self.save_setting(SettingsChange::NewTabPosition(position));
        }
    }

    pub(crate) fn set_new_tab_opens(&mut self, target: NewTabTarget) {
        if self.settings.new_tab_opens != target {
            self.settings.new_tab_opens = target;
            self.save_setting(SettingsChange::NewTabOpens(target));
        }
    }

    pub(crate) fn defers_new_tab(&self) -> bool {
        !self.horizontal_tabs()
            && self.settings.new_tab_opens == NewTabTarget::CommandBar
            && self.browser.extension_new_tab().is_none()
    }

    /// Opens Customize Toolbar, showing a hidden sidebar so its bottom row can take buttons. The
    /// settings still remember it hidden.
    pub(crate) fn open_toolbar_customize(&mut self, tx: &mut elaris_ui::Tx) {
        if self.toolbar_customize.is_some() {
            return;
        }
        let sidebar_was_hidden =
            !self.horizontal_tabs() && !self.is_mini() && self.sidebar.collapsed;
        if sidebar_was_hidden {
            crate::ui::flip_sidebar(self, tx);
        }
        self.toolbar_customize = Some(crate::ui::toolbar::Customizing::new(sidebar_was_hidden));
        tx.animated();
    }

    /// Ends Customize Toolbar, hiding the sidebar again if opening it showed it.
    pub(crate) fn close_toolbar_customize(&mut self, tx: &mut elaris_ui::Tx) {
        let Some(customizing) = self.toolbar_customize.take() else {
            return;
        };
        if customizing.sidebar_was_hidden && !self.sidebar.collapsed {
            crate::ui::flip_sidebar(self, tx);
        }
        tx.animated();
    }

    pub(crate) fn toolbar(&self) -> &Toolbar {
        if self.horizontal_tabs() {
            &self.settings.horizontal_toolbar
        } else {
            &self.settings.toolbar
        }
    }

    pub(crate) fn edit_toolbar(&mut self, edit: impl FnOnce(&mut Toolbar)) {
        // Another window may have moved buttons since this one last polled.
        self.sync_shared_settings();
        if self.horizontal_tabs() {
            edit(&mut self.settings.horizontal_toolbar);
            self.save_setting(SettingsChange::HorizontalToolbar(
                self.settings.horizontal_toolbar.clone(),
            ));
        } else {
            edit(&mut self.settings.toolbar);
            self.save_setting(SettingsChange::Toolbar(self.settings.toolbar.clone()));
        }
    }

    /// Puts the toolbar back to its default buttons and saves it.
    pub(crate) fn reset_toolbar(&mut self) {
        let defaults = if self.horizontal_tabs() {
            Toolbar::horizontal()
        } else {
            Toolbar::default()
        };
        self.edit_toolbar(|toolbar| *toolbar = defaults);
    }

    /// Remembers the sidebar's width for new windows and the next launch.
    pub(crate) fn remember_sidebar_width(&mut self, width: f32) {
        let width = width.round() as u16;
        if !self.is_mini() && self.settings.sidebar_width != Some(width) {
            self.settings.sidebar_width = Some(width);
            self.save_setting(SettingsChange::SidebarWidth(width));
        }
    }

    /// Remembers whether the sidebar is hidden, for new windows and the next launch.
    pub(crate) fn remember_sidebar_collapsed(&mut self) {
        let collapsed = self.sidebar.collapsed;
        if !self.is_mini() && self.settings.sidebar_collapsed != collapsed {
            self.settings.sidebar_collapsed = collapsed;
            self.save_setting(SettingsChange::SidebarCollapsed(collapsed));
        }
    }

    pub(crate) fn set_page_style(&mut self, style: PageStyle) {
        if self.settings.page_style != style {
            self.settings.page_style = style;
            self.save_setting(SettingsChange::PageStyle(style));
        }
    }

    pub(crate) fn set_compact_toolbar_style(&mut self, style: CompactToolbarStyle) {
        if self.settings.compact_toolbar_style != style {
            self.settings.compact_toolbar_style = style;
            self.save_setting(SettingsChange::CompactToolbarStyle(style));
        }
    }

    pub(crate) fn page_style(&self) -> PageStyle {
        if self.connected_tabs() {
            PageStyle::EdgeToEdge
        } else {
            self.settings.page_style
        }
    }

    /// How far the page sits in from the window and sidebar edges; nothing when edge to edge.
    pub(crate) fn page_inset(&self) -> f32 {
        match self.page_style() {
            PageStyle::Card if self.horizontal_tabs() => {
                crate::ui::theme::HORIZONTAL_VIEWPORT_INSET
            }
            PageStyle::Card => crate::ui::theme::VIEWPORT_INSET,
            PageStyle::EdgeToEdge => 0.0,
        }
    }

    /// The corner radius of the browser's own chrome (omnibox, hover surfaces, floating
    /// panels), which the page style does not change.
    pub(crate) fn chrome_radius(&self) -> f32 {
        if self.horizontal_tabs() {
            crate::ui::theme::HORIZONTAL_VIEWPORT_RADIUS
        } else {
            crate::ui::theme::VIEWPORT_RADIUS
        }
    }

    /// The page's corner radius; square when edge to edge.
    pub(crate) fn page_radius(&self) -> f32 {
        match self.page_style() {
            PageStyle::EdgeToEdge => 0.0,
            PageStyle::Card => self.chrome_radius(),
        }
    }

    /// Resets the chrome before `next` settings move the tabs or the address bar.
    pub(super) fn prepare_chrome(&mut self, next: &Settings) {
        let shape = |settings: &Settings| {
            (
                settings.tab_layout,
                settings.address_bar,
                settings.compact_tabs,
                settings.collapsed_toolbar,
                settings.horizontal_full_pinned_tabs,
                settings.pinned_tabs_grid,
            )
        };
        if shape(&self.settings) != shape(next) {
            self.reset_chrome();
        }
        if self.settings.sidebar_side != next.sidebar_side {
            self.sidebar.forget_exit();
        }
        if self.settings.pinned_close != next.pinned_close {
            self.forget_close_prompt();
        }
        if let Some(open) = &mut self.customize
            && (self.settings.grain_enabled, self.settings.grain)
                != (next.grain_enabled, next.grain)
        {
            open.previous_grain = None;
        }
    }

    /// Takes away the close shortcut's toast, which names what the old close setting would do.
    pub(crate) fn forget_close_prompt(&mut self) {
        if let Some((_, toast)) = self.close_prompt.take() {
            self.toasts.dismiss(toast);
        }
    }

    /// Drops the tab chrome and closes the address bar, which draws differently in its new place.
    fn reset_chrome(&mut self) {
        self.reset_tab_chrome();
        self.bookmarks.bar_context = None;
        self.bookmarks.open_folders.clear();
        self.bookmarks.sidebar_menu = false;
        self.omnibox.close();
    }

    pub(crate) fn set_separate_favourites(&mut self, enabled: bool) {
        if self.app_setting(|settings| settings.separate_favourites) != enabled {
            self.save_app_setting(SettingsChange::SeparateFavourites(enabled), |settings| {
                settings.separate_favourites = enabled;
            });
            self.sync_separate_favourites();
        }
    }

    /// Shows this window's favourites the way the app-wide setting says, whichever window,
    /// profile or configuration file changed it. Runs on every poll, so it copies no settings
    /// once they are loaded. Returns whether the window changed.
    pub(super) fn sync_separate_favourites(&mut self) -> bool {
        if self.browser.private {
            return false;
        }
        let shared = (self.window_profile() != ProfileId::DEFAULT)
            .then(|| self.session_shared().separate_favourites())
            .flatten();
        let separate =
            shared.unwrap_or_else(|| self.app_setting(|settings| settings.separate_favourites));
        if self.browser.separate_favourites() == separate {
            return false;
        }
        self.reset_tab_chrome();
        self.browser.set_separate_favourites(separate)
    }

    /// Drops drags, menus and anchors that belong to where the tabs were drawn before a move.
    fn reset_tab_chrome(&mut self) {
        self.cancel_tab_drag();
        self.hover_highlight = None;
        // A sidebar list that stays where it is doesn't report its layout again.
        let viewport = self.tab_drag.sidebar_viewport();
        let viewport = viewport.filter(|_| !self.horizontal_tabs());
        self.tab_drag = Default::default();
        if let Some(viewport) = viewport {
            self.tab_drag.set_viewport(viewport);
        }
        self.dismiss_context_menu();
        self.dismiss_page_menu();
        crate::ui::dismiss_tab_preview(self);
        self.sidebar.folder_panel.reset();
        self.sidebar.reset_strip();
        #[cfg(elaris_ui = "macos")]
        {
            self.site_controls_anchor = None;
        }
        self.site_permissions_open = false;
    }

    pub(crate) fn space_theme(&self) -> Option<SpaceTheme> {
        if self.settings.webpage_themes {
            return self.webpage_theme.for_tab(self.browser.active_tab()?);
        }
        self.browser
            .spaces()
            .get(self.browser.active_space())?
            .theme
    }

    pub(crate) fn color_mix(&self) -> Option<SpaceTheme> {
        self.space_theme().filter(|mix| !mix.noise_only)
    }

    pub(crate) fn set_space_theme(&mut self, theme: Option<SpaceTheme>) {
        self.browser
            .set_space_theme(self.browser.active_space(), theme);
    }

    /// The theme saved on the active space, or `None` while webpages choose the theme.
    pub(crate) fn own_space_theme(&self) -> Option<SpaceTheme> {
        self.space_theme().filter(|_| !self.settings.webpage_themes)
    }

    pub(crate) fn finish_material_drag(&mut self, cancelled: bool) {
        let Some(start) = self.material_drag.take().filter(|_| cancelled) else {
            return;
        };
        match start {
            MaterialDrag::ProfileGrain(id, enabled, grain) => {
                let _ = self.as_profile(id, |state| {
                    state.set_grain_enabled(enabled);
                    state.set_grain(grain);
                });
            }
            MaterialDrag::SpaceGrain(id, grain) => EffectOwner::Space(id).set_grain(self, grain),
            MaterialDrag::Transparency(owner, value) => owner.set_transparency(self, value),
        }
    }

    pub(crate) fn grain_owner(&self) -> EffectOwner {
        self.effect_owner(self.own_space_theme().is_some())
    }

    /// The owner of glass and transparency. A theme with only grain leaves them to the profile.
    pub(crate) fn glass_owner(&self) -> EffectOwner {
        self.effect_owner(self.own_space_theme().is_some_and(|mix| !mix.noise_only))
    }

    fn effect_owner(&self, space: bool) -> EffectOwner {
        if space {
            EffectOwner::Space(self.browser.active_space())
        } else {
            EffectOwner::Profile(self.window_profile())
        }
    }

    /// The accent the user gave the space on screen, if it is one Elaris knows.
    fn space_accent(&self) -> Option<AccentColor> {
        if self.settings.webpage_themes {
            return None;
        }
        let spaces = self.browser.spaces();
        let color = spaces.get(self.browser.active_space())?.color.as_deref()?;
        AccentColor::from_config_key(color)
    }

    /// The accent this window is drawn with: its space's, else the profile's.
    pub(crate) fn accent(&self) -> Accent {
        self.space_accent()
            .map_or_else(|| self.settings.accent(), Accent::Named)
    }

    pub(crate) fn accent_chosen(&self) -> bool {
        self.space_accent().is_some() || self.settings.accent_chosen
    }

    /// The settings for a surface that draws from a copy of them, with [`Self::accent`]. Never
    /// saved: the space's accent would become the profile's.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn drawn_settings(&self) -> Settings {
        let mut settings = self.settings.clone();
        if let Some(accent) = self.space_accent() {
            settings.set_accent_color(accent);
        }
        settings
    }

    /// Whether the space keeps an accent and no colours of its own, picked before Customize set both.
    pub(crate) fn has_removable_accent(&self) -> bool {
        self.color_mix().is_none() && self.space_accent().is_some()
    }

    pub(crate) fn remove_space_accent(&mut self) {
        if self.has_removable_accent() {
            self.browser.clear_space_accent(self.browser.active_space());
        }
    }

    pub(crate) fn settings_tab(&mut self) -> TabId {
        self.refresh_default_browser();
        if let Some(tab) = self.browser.internal_tab(InternalPage::Settings) {
            return tab;
        }
        self.browser
            .open_tab(InternalPage::Settings.address())
            .expect("the built-in settings route is valid")
    }

    pub(crate) fn set_search_engine(&mut self, search_engine: SearchEngine) {
        let Some(search_engine) = self.current_search_engine(search_engine) else {
            return;
        };
        if self.settings.search_engine == search_engine {
            return;
        }
        self.settings.set_search_engine(search_engine);
        self.save_setting(self.settings.search_engine_change());
    }

    pub(crate) fn choose_download_directory(&mut self, tx: &mut elaris_ui::Tx) {
        let options = elaris_ui::FileDialogOptions {
            title: "Choose Download Folder".into(),
            directory: Some(self.download_directory()),
            ..Default::default()
        };
        tx.open_folder(
            options,
            self.profile_dialog(|state: &mut Self, result, _| match result {
                Ok(Some(path)) => match DownloadDirectory::custom(path) {
                    Ok(directory) => state.set_download_directory(directory),
                    Err(error) => state.configuration_issue = Some(error),
                },
                Ok(None) => {}
                Err(error) => state.configuration_issue = Some(error.to_string()),
            }),
        );
    }

    pub(crate) fn set_download_directory(&mut self, directory: DownloadDirectory) {
        if let Err(error) = self.settings.set_download_directory(directory.clone()) {
            self.configuration_issue = Some(error);
            return;
        }
        self.browser
            .set_download_directory(self.engine_download_directory());
        self.save_setting(SettingsChange::DownloadDirectory(directory));
    }

    /// Hides the feedback button until the next launch without changing the saved setting.
    pub(crate) fn dismiss_feedback_bar(&mut self) {
        super::feedback::dismiss_bar();
    }

    pub(crate) fn set_show_feedback_bar(&mut self, enabled: bool) {
        self.settings.show_feedback_bar = enabled;
        self.save_setting(SettingsChange::ShowFeedbackBar(enabled));
    }

    pub(crate) fn set_ask_download_location(&mut self, enabled: bool) {
        self.settings.ask_download_location = enabled;
        self.sync_download_prompt();
        self.save_setting(SettingsChange::AskDownloadLocation(enabled));
    }

    pub(super) fn sync_download_prompt(&self) {
        if let Some(engine) = self.browser.engine() {
            engine.in_mode(false).send(Command::SetDownloadPrompt(
                self.settings.ask_download_location,
            ));
        }
    }

    pub(crate) fn set_hide_idle_downloads_button(&mut self, enabled: bool) {
        self.settings.hide_idle_downloads_button = enabled;
        self.save_setting(SettingsChange::HideIdleDownloadsButton(enabled));
    }

    pub(crate) fn download_directory(&self) -> PathBuf {
        self.engine_download_directory()
            .unwrap_or_else(|| self.default_download_directory.clone())
    }

    pub(super) fn engine_download_directory(&self) -> Option<PathBuf> {
        self.download_directory_with(&self.settings)
    }

    /// The folder the engine is given for a profile with `settings`, or None for its own default.
    pub(super) fn download_directory_with(&self, settings: &Settings) -> Option<PathBuf> {
        self.download_directory_override
            .clone()
            .or_else(|| match &settings.download_directory {
                DownloadDirectory::Default => None,
                DownloadDirectory::Custom(path) => Some(path.clone()),
            })
    }

    pub(crate) fn set_startup(&mut self, startup: StartupMode) {
        if self.app_setting(|settings| settings.startup) != startup {
            self.save_app_setting(SettingsChange::Startup(startup), |settings| {
                settings.set_startup(startup);
            });
        }
    }

    #[cfg(elaris_ui = "macos")]
    pub(crate) fn set_show_dock_tag(&mut self, enabled: bool) {
        if self.settings.show_dock_tag == enabled {
            return;
        }
        self.settings.set_show_dock_tag(enabled);
        #[cfg(target_os = "macos")]
        crate::platform::macos::dock_tag::set_enabled(enabled);
        self.save_setting(SettingsChange::ShowDockTag(enabled));
    }

    pub(crate) fn set_glass_enabled(&mut self, enabled: bool) {
        if self.settings.glass_enabled == enabled {
            return;
        }
        self.settings.set_glass_enabled(enabled);
        self.save_setting(SettingsChange::GlassEnabled(enabled));
    }

    #[cfg(not(elaris_ui = "linux"))]
    pub(crate) fn set_glass_style(&mut self, style: GlassStyle) {
        if self.settings.glass_style == style {
            return;
        }
        self.settings.set_glass_style(style);
        self.save_setting(SettingsChange::GlassStyle(style));
    }

    pub(crate) fn set_tint_opacity(&mut self, opacity: u8) {
        let opacity = opacity.min(100);
        if self.settings.tint_opacity == opacity {
            return;
        }
        self.settings.set_tint_opacity(opacity);
        self.save_setting(SettingsChange::TintOpacity(opacity));
    }

    pub(crate) fn open_customize(&mut self) {
        use crate::ui::customize::Customize;
        if self.settings.webpage_themes {
            self.settings_tab();
            self.settings_search.clear();
            self.show_settings_category("settings-experimental");
            return;
        }
        self.close_customize();
        self.customize = Some(Customize::new(self));
        #[cfg(elaris_ui = "macos")]
        crate::platform::macos::customize::claim(self.window_id);
    }

    pub(crate) fn apply_customize(&mut self, change: crate::ui::customize::Change) {
        use crate::ui::customize::Change;
        let Some(open) = &self.customize else {
            return;
        };
        let change = if open.space == self.browser.active_space() {
            change
        } else {
            Change::Close
        };
        if matches!(
            change,
            Change::Cancel | Change::Noise(_) | Change::FinishNoise
        ) || open.mixer.grain_preview.is_some()
        {
            self.sync_shared_settings();
        } else if change == Change::Close {
            self.sync_space_catalog();
        }
        let Some(open) = &mut self.customize else {
            return;
        };
        match change {
            Change::Close => {
                let preview = open.mixer.grain_preview;
                self.customize = None;
                if let Some((enabled, grain)) = preview {
                    self.set_grain_from_dial(enabled, grain);
                }
            }
            Change::Cancel => {
                let previous = open.previous;
                let previous_grain = open.previous_grain;
                self.customize = None;
                self.set_space_theme(previous);
                if let Some((enabled, grain)) = previous_grain {
                    self.set_grain_enabled(enabled);
                    self.set_grain(grain);
                }
            }
            _ => {
                let grain = open.mixer.apply(change, &self.settings);
                let next = open.mixer.theme;
                self.set_space_theme(next);
                if let Some((enabled, grain)) = grain {
                    self.set_grain_from_dial(enabled, grain);
                }
            }
        }
    }

    pub(crate) fn close_customize(&mut self) {
        self.apply_customize(crate::ui::customize::Change::Close);
    }

    pub(crate) fn set_grain_from_dial(&mut self, enabled: bool, grain: u8) {
        if let Some(open) = &mut self.customize {
            open.previous_grain
                .get_or_insert((self.settings.grain_enabled, self.settings.grain));
        }
        self.set_grain_enabled(enabled);
        self.set_grain(grain);
    }

    pub(crate) fn set_grain_enabled(&mut self, enabled: bool) {
        if self.settings.grain_enabled == enabled {
            return;
        }
        self.settings.set_grain_enabled(enabled);
        self.save_setting(SettingsChange::GrainEnabled(enabled));
    }

    pub(crate) fn set_grain(&mut self, grain: u8) {
        let grain = grain.min(100);
        if self.settings.grain == grain {
            return;
        }
        self.settings.set_grain(grain);
        self.save_setting(SettingsChange::Grain(grain));
    }

    pub(crate) fn set_containers_enabled(&mut self, enabled: bool) {
        if self.settings.containers_enabled != enabled {
            self.settings.containers_enabled = enabled;
            self.container_delete = None;
            self.save_setting(SettingsChange::Containers(enabled));
        }
    }

    pub(crate) fn set_webpage_themes(&mut self, enabled: bool) {
        if self.settings.webpage_themes != enabled {
            self.settings.webpage_themes = enabled;
            self.webpage_theme = Default::default();
            self.webpage_tint = Default::default();
            self.save_setting(SettingsChange::WebpageThemes(enabled));
        }
    }

    pub(crate) fn set_ui_scale(&mut self, percent: u16) {
        if self.settings.ui_scale != percent {
            self.settings.ui_scale = percent;
            self.save_setting(SettingsChange::UiScale(percent));
        }
    }

    pub(crate) fn set_reduce_motion(&mut self, enabled: bool) {
        if self.settings.reduce_motion == enabled {
            return;
        }
        self.settings.set_reduce_motion(enabled);
        self.save_setting(SettingsChange::ReduceMotion(enabled));
    }

    pub(super) fn set_keep_awake_sites(&mut self, sites: Vec<String>) {
        self.settings.keep_awake_sites.clone_from(&sites);
        self.save_setting(SettingsChange::KeepAwakeSites(sites));
    }

    pub(crate) fn set_memory_saver(&mut self, mode: elaris_memory_saver::MemorySaver) {
        if self.settings.memory_saver == mode {
            return;
        }
        self.settings.memory_saver = mode;
        // The next poll checks at once under the new mode.
        self.memory_saver.check_now();
        self.save_setting(SettingsChange::MemorySaver(mode));
    }

    /// The engine keeps one spare renderer for the whole app, which the default profile decides
    /// on unless every profile does.
    pub(crate) fn can_set_spare_renderer(&self) -> bool {
        self.engine_owner() == crate::engine::Owner::DEFAULT
            || (!self.browser.private && self.shares_settings(SettingsGroup::Performance))
    }

    pub(crate) fn set_keep_spare_renderer(&mut self, enabled: bool) {
        if !self.can_set_spare_renderer() || self.settings.keep_spare_renderer == enabled {
            return;
        }
        self.settings.keep_spare_renderer = enabled;
        self.sync_engine_spare_renderer();
        self.save_setting(SettingsChange::KeepSpareRenderer(enabled));
    }

    pub(super) fn sync_engine_spare_renderer(&self) {
        if self.can_set_spare_renderer() {
            self.browser
                .set_spare_renderer(self.settings.keep_spare_renderer);
        }
    }

    pub(crate) fn set_page_zoom(&mut self, zoom: u16) {
        self.sync_shared_settings();
        if self.settings.page_zoom != zoom {
            self.settings.page_zoom = zoom;
            self.browser.set_zoom_preferences(
                self.window_profile(),
                zoom,
                &self.settings.site_zoom,
            );
            self.save_setting(SettingsChange::PageZoom(zoom));
        }
    }

    pub(crate) fn change_page_zoom(&mut self, id: TabId, delta: i16) {
        self.sync_shared_settings();
        let preference = self.browser.change_zoom(id, delta);
        self.refresh_element_preview(id, None);
        if let Some((profile, origin, zoom)) = preference {
            if profile != self.window_profile() {
                self.save_profile_site_zoom(profile, origin, zoom);
                return;
            }
            if let Some(zoom) = zoom {
                self.settings.site_zoom.insert(origin.clone(), zoom);
            } else {
                self.settings.site_zoom.remove(&origin);
            }
            self.save_setting(SettingsChange::SiteZoom(origin, zoom));
        }
    }

    pub(crate) fn set_autoplay_default(&mut self, policy: AutoplayPolicy) {
        if self.settings.autoplay != policy {
            self.settings.autoplay = policy;
            self.sync_engine_autoplay();
            self.save_setting(SettingsChange::Autoplay(policy));
        }
    }

    /// Sets the current site's autoplay exception; `None` follows the browser default.
    pub(crate) fn set_site_autoplay(&mut self, policy: Option<AutoplayPolicy>) {
        // Ladybird's autoplay site list is process-wide.
        if self.browser.private {
            return;
        }
        let Some(origin) = self.current_permission_origin() else {
            return;
        };
        self.permission_store = self
            .shared
            .decide_permissions(&origin, &[], |store| store.set_autoplay(&origin, policy));
        self.sync_engine_autoplay();
        if let Some(storage) = &self.storage
            && let Err(error) = storage.save_autoplay(origin, policy)
        {
            self.configuration_issue = Some(error);
        }
    }

    /// Turns force dark mode on or off, and sends the engine its state.
    pub(crate) fn set_force_dark(&mut self, enabled: bool) {
        if self.settings.force_dark == enabled {
            return;
        }
        self.settings.force_dark = enabled;
        self.sync_engine_force_dark();
        self.save_setting(SettingsChange::ForceDark(enabled));
    }

    pub(crate) fn sync_engine_force_dark(&self) {
        self.browser
            .send_engine(super::space_profiles::force_dark_command(&self.settings));
    }

    pub(crate) fn set_site_force_dark(&mut self, choice: SiteForceDark) {
        let Some(origin) = self.current_permission_origin() else {
            return;
        };
        if self.browser.private {
            let Some(tab_id) = self.browser.active_tab().map(|tab| tab.id()) else {
                return;
            };
            if let Some(tab) = self.browser.tab_mut(tab_id) {
                tab.private_site_force_dark = choice;
            }
            self.browser.send_engine(Command::PrivateSiteForceDark(
                tab_id,
                origin,
                PrivateForceDarkChange::Set(choice),
            ));
            return;
        }
        let Some(host) = PermissionStore::host(&origin) else {
            return;
        };
        let previous = self
            .settings
            .site_force_dark
            .get(&host)
            .copied()
            .unwrap_or(SiteForceDark::FollowGlobal);
        if previous == choice {
            return;
        }
        match choice {
            SiteForceDark::FollowGlobal => {
                self.settings.site_force_dark.remove(&host);
            }
            SiteForceDark::ForceOn | SiteForceDark::ForceOff => {
                self.settings.site_force_dark.insert(host.clone(), choice);
            }
        }
        self.sync_engine_force_dark();
        self.save_setting(SettingsChange::SiteForceDark(host, choice));
    }

    /// Turns content blocking on or off, and sends the engine its state.
    pub(crate) fn set_content_blocking(&mut self, enabled: bool) {
        if self.browser.private {
            return;
        }
        self.sync_shared_settings();
        if self.settings.content_blocking.enabled == enabled {
            return;
        }
        if enabled && let Some(error) = self.shared.shields.failure() {
            self.configuration_issue = Some(error.into());
            // Retry loading with the current setting. Do not advertise or save protection
            // that a live session cannot install.
            self.sync_engine_content_blocking();
            return;
        }
        self.settings.content_blocking.enabled = enabled;
        self.sync_engine_content_blocking();
        self.save_setting(SettingsChange::ContentBlocking(enabled));
    }

    /// Enables or disables one built-in filter list, and sends the engine the change.
    pub(crate) fn set_content_blocking_list(&mut self, list: ContentBlockList, enabled: bool) {
        if self.browser.private {
            return;
        }
        self.sync_shared_settings();
        let lists = &mut self.settings.content_blocking.lists;
        if lists.contains(&list) == enabled {
            return;
        }
        if enabled {
            lists.insert(list);
        } else {
            lists.remove(&list);
        }
        self.sync_engine_content_blocking();
        self.save_setting(SettingsChange::ContentBlockingList(list, enabled));
    }

    pub(crate) fn sync_engine_content_blocking(&self) {
        if (self.browser.engine_ready() || self.shared.shields.started())
            && let Some(profile) = &self._profile
        {
            self.shared.shields.configure(
                profile.lease(),
                &self.settings.content_blocking,
                self.browser.private,
            );
            self.send_shields_policy();
        }
    }

    /// Sends the engine the autoplay default and every site exception.
    pub(crate) fn sync_engine_autoplay(&self) {
        let sites = self
            .permission_store
            .autoplay_entries()
            .map(|(origin, policy)| (origin.to_owned(), policy))
            .collect();
        self.browser
            .send_engine(crate::engine::Command::SetAutoplay(
                self.settings.autoplay,
                sites,
            ));
    }

    pub(crate) fn set_split_all_titles(&mut self, enabled: bool) {
        if self.settings.split_all_titles != enabled {
            self.settings.split_all_titles = enabled;
            self.save_setting(SettingsChange::SplitAllTitles(enabled));
        }
    }

    pub(crate) fn set_split_view_limit(&mut self, limit: usize) {
        let limit = limit.clamp(2, 4);
        if self.settings.split_view_limit == limit {
            return;
        }
        self.settings.split_view_limit = limit;
        self.browser.set_split_view_limit(limit);
        self.save_setting(SettingsChange::SplitViewLimit(limit));
    }

    pub(super) fn save_setting(&mut self, change: SettingsChange) {
        let saved = self.shared.save_setting(
            &self.settings,
            self.shared_settings_revision,
            change,
            self.storage.as_deref(),
        );
        if let Err(error) = saved {
            self.configuration_issue = Some(error);
        }
    }

    fn queue_config_change(
        &mut self,
        change: impl FnOnce(&crate::storage::Storage) -> Result<(), String>,
    ) {
        let result = self
            .storage
            .as_deref()
            .ok_or_else(|| "Configuration storage is unavailable".to_owned())
            .and_then(change);
        if let Err(error) = result {
            self.configuration_issue = Some(error);
        }
    }

    pub(crate) fn reload_configuration(&mut self) {
        self.queue_config_change(crate::storage::Storage::reload_configuration);
    }

    /// Puts every setting back to its default, shared ones for every profile, keeping site
    /// permissions and custom search providers, then loads the result. The profile's spaces in
    /// this window follow its accent again. Queued behind earlier saves so none can overwrite the
    /// restored defaults.
    pub(crate) fn reset_settings(&mut self) {
        self.settings_reset_confirm = false;
        let profile = self.window_profile();
        let spaces = self.browser.spaces().all();
        let coloured: Vec<_> = spaces
            .iter()
            .filter(|space| space.color.is_some() || space.theme.is_some())
            .map(|space| space.id)
            .filter(|space| self.browser.space_profile(*space) == profile)
            .collect();
        for space in coloured {
            self.browser.set_space_color(space, None);
        }
        let scope = if self.engine_owner().default_session() {
            ResetScope::All
        } else {
            ResetScope::KeepGlobalPrivacyControl
        };
        let shared = std::sync::Arc::clone(&self.shared);
        self.queue_config_change(|storage| {
            storage.reset_settings(scope)?;
            // The file records a choice of what to share, so resetting must not create one.
            if shared.sharing().groups().is_empty() {
                return Ok(());
            }
            shared.sharing().reset();
            shared.save_sharing(Some(storage))
        });
    }

    pub(crate) fn open_config_file(&mut self) {
        let Some(path) = &self.config_file else {
            self.configuration_issue = Some("Configuration file path is unavailable".into());
            return;
        };
        if let Err(error) = open_path(path) {
            self.configuration_issue = Some(format!("Cannot open config.toml: {error}"));
        }
    }

    /// Shows the folder holding `config.toml` in the file manager.
    pub(crate) fn open_config_folder(&mut self) {
        let Some(folder) = self
            .config_file
            .as_deref()
            .and_then(std::path::Path::parent)
        else {
            self.configuration_issue = Some("Configuration folder is unavailable".into());
            return;
        };
        if let Err(error) = open_path(folder) {
            self.configuration_issue =
                Some(format!("Cannot open the configuration folder: {error}"));
        }
    }

    /// Applies a reload asked for after `writes` changes were queued. One that a later change,
    /// from any window or page of the profile, may have missed is read again instead.
    pub(super) fn apply_config_load(
        &mut self,
        mut load: ConfigLoad,
        writes: u64,
        tx: &mut elaris_ui::Tx,
    ) {
        let storage = self.storage.clone();
        let Some(previous) = self.shared.publish_permissions(&load.permissions, || {
            storage.is_none_or(|storage| !storage.config_changed_since(writes))
        }) else {
            self.reload_configuration();
            return;
        };
        let previous_download_directory = self.engine_download_directory();
        let page_key = crate::ui::viewport::page_focus_key(&self.browser);
        #[cfg(target_os = "macos")]
        let dock_tag_changed = self.settings.show_dock_tag != load.settings.show_dock_tag;
        if let Some(error) = self.shared.load_settings(&load.settings) {
            load.issues.push(error.into());
        }
        let (settings, _) = self.shared.settings(load.settings);
        self.prepare_chrome(&settings);
        self.settings = settings;
        #[cfg(target_os = "macos")]
        if dock_tag_changed {
            crate::platform::macos::dock_tag::set_enabled(self.settings.show_dock_tag);
        }
        self.browser.set_zoom_preferences(
            self.window_profile(),
            self.settings.page_zoom,
            &self.settings.site_zoom,
        );
        self.browser
            .set_split_view_limit(self.settings.split_view_limit);
        self.keep_page_focus(page_key, tx);
        self.permission_store = load.permissions;
        self.sync_engine_permissions(&previous);
        self.sync_engine_autoplay();
        self.sync_engine_content_blocking();
        self.sync_engine_force_dark();
        self.sync_engine_spare_renderer();
        self.sync_download_prompt();
        let download_directory = self.engine_download_directory();
        if previous_download_directory != download_directory {
            self.browser.set_download_directory(download_directory);
        }
        let mut issues = load.issues;
        issues.extend(crate::shortcuts::keybinding_issues(
            &self.settings.keybindings,
        ));
        self.follow_keybindings();
        self.configuration_issue = (!issues.is_empty()).then(|| issues.join("\n"));
    }

    /// Sends the engine every site decision and default that changed since `previous`.
    fn sync_engine_permissions(&self, previous: &PermissionStore) {
        let next = &self.permission_store;
        let changed_sites = previous
            .entries()
            .chain(next.entries())
            .filter(|&(origin, kind, _)| previous.state(origin, kind) != next.state(origin, kind))
            .map(|(origin, kind, _)| (origin, kind))
            .collect::<std::collections::BTreeSet<_>>();
        for (origin, kind) in changed_sites {
            self.browser
                .set_site_permission(origin.to_owned(), kind, next.state(origin, kind));
        }
        for kind in PermissionKind::ALL {
            let blocked = next.default_blocked(kind);
            if blocked != previous.default_blocked(kind) {
                self.browser.set_permission_default(kind, blocked);
            }
        }
    }

    pub(crate) fn current_permission_origin(&self) -> Option<String> {
        self.browser
            .active_tab()
            .and_then(|tab| PermissionStore::origin(&tab.committed_url))
    }

    /// Returns the saved decision for a request; `Prompt` means the engine must ask the user.
    pub(crate) fn refresh_private_site_permissions(&mut self) {
        if !self.browser.private {
            return;
        }
        if let Some(id) = self.browser.active_tab().map(|tab| tab.id())
            && let Some(tab) = self.browser.tab_mut(id)
        {
            tab.private_site_permissions = None;
            tab.private_site_force_dark = SiteForceDark::FollowGlobal;
        }
        self.send_private_site_permissions(PrivatePermissionChange::Read);
        self.send_private_site_force_dark(PrivateForceDarkChange::Read);
    }

    fn send_private_site_permissions(&self, change: PrivatePermissionChange) {
        if let (Some(tab), Some(origin)) =
            (self.browser.active_tab(), self.current_permission_origin())
        {
            self.browser
                .send_engine(Command::PrivateSitePermissions(tab.id(), origin, change));
        }
    }

    fn send_private_site_force_dark(&self, change: PrivateForceDarkChange) {
        if let (Some(tab), Some(origin)) =
            (self.browser.active_tab(), self.current_permission_origin())
        {
            self.browser
                .send_engine(Command::PrivateSiteForceDark(tab.id(), origin, change));
        }
    }

    pub(crate) fn set_site_permission(
        &mut self,
        kind: PermissionKind,
        permission: PermissionState,
    ) {
        if self.browser.private {
            if PRIVATE_PERMISSION_KINDS.contains(&kind) {
                self.send_private_site_permissions(PrivatePermissionChange::Set(kind, permission));
            }
            return;
        }
        let Some(origin) = self.current_permission_origin() else {
            return;
        };
        self.browser
            .send_engine(crate::engine::Command::SetPermission(
                origin.clone(),
                kind,
                permission,
            ));
        self.save_permission_choice(origin, kind, permission);
    }

    /// Answers the permission question the page in `id` asks. A lasting answer becomes its profile's
    /// decision for the site once the engine has given it to the page that asked, unless the site or
    /// the permission's default was decided since. A page that moved on takes no answer.
    pub(crate) fn answer_permission(&mut self, id: TabId, request_id: u64, choice: Option<bool>) {
        let answer = choice.and_then(|allow| {
            let state = if allow {
                PermissionState::Allow
            } else {
                PermissionState::Block
            };
            self.permission_answer(id, request_id, state)
        });
        self.browser.send(
            id,
            ViewCommand::ReplyToPermission {
                request_id,
                choice,
                answer,
            },
        );
    }

    pub(crate) fn save_permission_choice(
        &mut self,
        origin: String,
        kind: PermissionKind,
        permission: PermissionState,
    ) {
        self.permission_store = self.shared.decide_permissions(&origin, &[kind], |store| {
            store.set(&origin, kind, permission)
        });
        if let Some(storage) = &self.storage
            && let Err(error) = storage.save_permission(origin, kind, permission)
        {
            self.configuration_issue = Some(error);
        }
    }

    pub(crate) fn reset_site_permissions(&mut self) {
        if self.browser.private {
            self.send_private_site_permissions(PrivatePermissionChange::Reset);
            self.set_site_force_dark(SiteForceDark::FollowGlobal);
            return;
        }
        let Some(origin) = self.current_permission_origin() else {
            return;
        };
        self.reset_origin_permissions(origin);
        self.set_site_force_dark(SiteForceDark::FollowGlobal);
    }

    /// Returns every saved permission and the autoplay exception of `origin` to the defaults.
    pub(super) fn reset_origin_permissions(&mut self, origin: String) {
        let mut had_autoplay = false;
        let kinds = PermissionKind::ALL;
        self.permission_store = self.shared.decide_permissions(&origin, &kinds, |store| {
            had_autoplay = store.autoplay(&origin).is_some();
            store.reset(&origin);
        });
        if had_autoplay {
            self.sync_engine_autoplay();
            if let Some(storage) = &self.storage
                && let Err(error) = storage.save_autoplay(origin.clone(), None)
            {
                self.configuration_issue = Some(error);
            }
        }
        for kind in kinds {
            self.browser
                .set_site_permission(origin.clone(), kind, PermissionState::Ask);
            if let Some(storage) = &self.storage
                && let Err(error) =
                    storage.save_permission(origin.clone(), kind, PermissionState::Ask)
            {
                self.configuration_issue = Some(error);
            }
        }
    }
}

/// Every installed font family, sorted and without duplicates.
/// Whether `haystack` contains the already-lowercased `needle`, allocating only for non-ASCII
/// text since the font picker runs this over every installed family each frame.
fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    if haystack.is_ascii() && needle.is_ascii() {
        haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        haystack.to_lowercase().contains(needle)
    }
}

/// Opens a file in its default app, or a folder in the file manager.
pub(super) fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let result = {
        // Configuration files should open in the user's editor. VISUAL is the conventional
        // full-screen editor override, with EDITOR as the usual fallback. Keep xdg-open for
        // folders and when neither variable is configured.
        let editor = path
            .is_file()
            .then(|| std::env::var_os("VISUAL").or_else(|| std::env::var_os("EDITOR")))
            .flatten();
        if let Some(editor) = editor {
            let editor = editor.to_string_lossy();
            let mut parts = editor.split_whitespace();
            if let Some(program) = parts.next() {
                let mut command = std::process::Command::new(program);
                command.args(parts).arg(path).spawn()
            } else {
                std::process::Command::new("xdg-open").arg(path).spawn()
            }
        } else {
            std::process::Command::new("xdg-open").arg(path).spawn()
        }
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let result: std::io::Result<std::process::Child> = {
        let _ = path;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Opening files is not supported on this platform",
        ))
    };
    result.map(|mut child| {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    })
}
