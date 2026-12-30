// SPDX-License-Identifier: GPL-3.0-only

//! Groups of settings the user has every profile share. The shared values are kept apart from each
//! profile's own, so a profile gets its own back once a group is no longer shared.

use std::collections::BTreeSet;

use crate::settings::{Settings, SettingsChange};
use elaris_memory_saver::MemorySaver;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsGroup {
    Appearance,
    Tabs,
    Search,
    Performance,
    Keyboard,
}

impl SettingsGroup {
    pub const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Tabs,
        Self::Search,
        Self::Performance,
        Self::Keyboard,
    ];

    /// What profiles share until the user chooses. Search stays with each profile, since its
    /// engines can belong to a workplace.
    pub const BY_DEFAULT: [Self; 4] = [
        Self::Appearance,
        Self::Tabs,
        Self::Performance,
        Self::Keyboard,
    ];

    /// Its name in the file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Tabs => "tabs",
            Self::Search => "search",
            Self::Performance => "performance",
            Self::Keyboard => "keyboard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Tabs => "Tabs & sidebar",
            Self::Search => "Search",
            Self::Performance => "Performance",
            Self::Keyboard => "Keyboard shortcuts",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.key() == key)
    }
}

/// Lists each group's settings once, as `SettingsChange` variants and their fields. Settings on the
/// `apart` lines are not saved by cloning their field: see [`apart_changes`]. A setting in no group
/// is never shared.
macro_rules! groups {
    ($($group:ident {
        $($change:ident => $field:ident,)*
        ; apart { $($(#[$cfg:meta])* $apart:ident,)* }
    })* ; own {
        $($local:ident => $own:ident,)*
    }) => {
        /// Copies the settings of `group`, and nothing else.
        fn copy(group: SettingsGroup, from: &Settings, to: &mut Settings) {
            match group {
                $(SettingsGroup::$group => {
                    $(to.$field.clone_from(&from.$field);)*
                    $($(#[$cfg])* { to.$apart.clone_from(&from.$apart); })*
                })*
            }
        }

        /// Everything that saves the settings of `group`.
        #[allow(clippy::clone_on_copy)]
        fn changes(group: SettingsGroup, settings: &Settings) -> Vec<SettingsChange> {
            let mut changes = apart_changes(group, settings);
            match group {
                $(SettingsGroup::$group => {
                    $(changes.push(SettingsChange::$change(settings.$field.clone()));)*
                })*
            }
            changes
        }

        fn plain_group(change: &SettingsChange) -> Option<SettingsGroup> {
            match change {
                $($(SettingsChange::$change(..) => Some(SettingsGroup::$group),)*)*
                _ => None,
            }
        }

        impl SettingsChange {
            pub fn apply_to_latest(&self, latest: &mut Settings, edited: &Settings) {
                match self {
                    $($(Self::$change(value) => latest.$field.clone_from(value),)*)*
                    $(Self::$local(value) => latest.$own.clone_from(value),)*
                    Self::SidebarWidth(width) => latest.sidebar_width = Some(*width),
                    Self::Font(font) => {
                        latest.set_font(font);
                    }
                    Self::SearchEngine(_) | Self::SearchEngines(_) | Self::SearchKeyword(..) => {
                        copy(SettingsGroup::Search, edited, latest);
                    }
                    Self::AutomaticUpdate {
                        checks: true,
                        enabled,
                    } => latest.automatic_update_checks = *enabled,
                    Self::AutomaticUpdate {
                        checks: false,
                        enabled,
                    } => latest.automatic_update_downloads = *enabled,
                    Self::SiteZoom(origin, Some(zoom)) => {
                        latest.site_zoom.insert(origin.clone(), *zoom);
                    }
                    Self::SiteZoom(origin, None) => {
                        latest.site_zoom.remove(origin);
                    }
                    Self::AccentColor(value) => {
                        latest.set_accent_color(*value);
                    }
                    Self::ExtensionWarningAcknowledged => {
                        latest.extension_warning_acknowledged = true;
                    }
                    Self::SiteForceDark(host, crate::settings::SiteForceDark::FollowGlobal) => {
                        latest.site_force_dark.remove(host);
                    }
                    Self::SiteForceDark(host, choice) => {
                        latest.site_force_dark.insert(host.clone(), *choice);
                    }
                    Self::ContentBlocking(value) => latest.content_blocking.enabled = *value,
                    Self::ShieldsAggressive(value) => latest.content_blocking.aggressive = *value,
                    Self::ShieldsExceptions(value) => {
                        latest.content_blocking.disabled_sites.clone_from(value)
                    }
                    Self::ContentBlockingList(list, true) => {
                        latest.content_blocking.lists.insert(*list);
                    }
                    Self::ContentBlockingList(list, false) => {
                        latest.content_blocking.lists.remove(list);
                    }
                    Self::ContentBlockingCustomFilters(value) => {
                        latest.content_blocking.custom_filters.clone_from(value)
                    }
                    Self::ShieldsAdSources(sources) => {
                        latest.content_blocking.ad_sources.clone_from(sources)
                    }
                }
            }
        }
    };
}

groups! {
    Appearance {
        PageStyle => page_style,
        ForceDark => force_dark,
        GlassEnabled => glass_enabled,
        GlassStyle => glass_style,
        TintOpacity => tint_opacity,
        GrainEnabled => grain_enabled,
        Grain => grain,
        ReduceMotion => reduce_motion,
        ; apart {
            font,
            #[cfg(target_os = "linux")]
            follow_desktop_font,
        }
    }
    Tabs {
        TabLayout => tab_layout,
        AddressBar => address_bar,
        CompactTabs => compact_tabs,
        CollapsedToolbar => collapsed_toolbar,
        ShowTabStripWhenEmpty => show_tab_strip_when_empty,
        HorizontalFullPinnedTabs => horizontal_full_pinned_tabs,
        HorizontalConnectedTabs => horizontal_connected_tabs,
        PinnedTabsGrid => pinned_tabs_grid,
        BookmarksBar => bookmarks_bar,
        CloseWindowWithLastTab => close_window_with_last_tab,
        ConfirmFolderDelete => confirm_folder_delete,
        ShowSpaceName => show_space_name,
        SidebarSide => sidebar_side,
        SidebarCollapsed => sidebar_collapsed,
        NewTabPosition => new_tab_position,
        NewTabOpens => new_tab_opens,
        CompactToolbarStyle => compact_toolbar_style,
        PinnedClose => pinned_close,
        PinnedRestoreHome => pinned_restore_home,
        PinnedOtherSitesInNewTab => pinned_other_sites_in_new_tab,
        SwitchToLinkTabs => switch_to_link_tabs,
        PeekClick => peek_click,
        Toolbar => toolbar,
        HorizontalToolbar => horizontal_toolbar,
        SplitViewLimit => split_view_limit,
        SplitAllTitles => split_all_titles,
        ; apart { sidebar_width, }
    }
    Search {
        ; apart { search_engine, custom_search_engines, built_in_keywords, }
    }
    Performance {
        MemorySaver => memory_saver,
        KeepSpareRenderer => keep_spare_renderer,
        ; apart {}
    }
    Keyboard {
        KeyBindings => keybindings,
        ; apart {}
    }
    ; own {
        ConfirmQuit => confirm_quit,
        GlobalPrivacyControl => global_privacy_control,
        ClearOnQuit => clear_on_quit,
        PageZoom => page_zoom,
        Autoplay => autoplay,
        SeparateFavourites => separate_favourites,
        ArchiveHours => archive_hours,
        LinkRoutes => link_routes,
        ShowFeedbackBar => show_feedback_bar,
        WindowDecorations => window_decorations,
        RuneCompositor => rune_compositor,
        ShowDockTag => show_dock_tag,
        DownloadDirectory => download_directory,
        AskDownloadLocation => ask_download_location,
        HideIdleDownloadsButton => hide_idle_downloads_button,
        Startup => startup,
        PinnedExtensions => pinned_extensions,
        ExtensionAccess => extension_access,
        KeepAwakeSites => keep_awake_sites,
        WebpageThemes => webpage_themes,
        Containers => containers_enabled,
    }
}

/// The changes that save settings which leave their key out, or take more than one.
fn apart_changes(group: SettingsGroup, settings: &Settings) -> Vec<SettingsChange> {
    let mut changes = Vec::new();
    match group {
        SettingsGroup::Appearance => {
            // Without its key a setting follows the desktop.
            #[cfg(target_os = "linux")]
            let follow_font = settings.follow_desktop_font;
            #[cfg(not(target_os = "linux"))]
            let follow_font = false;
            if !follow_font {
                changes.push(SettingsChange::Font(settings.font.clone()));
            }
        }
        SettingsGroup::Tabs => {
            changes.extend(settings.sidebar_width.map(SettingsChange::SidebarWidth));
        }
        SettingsGroup::Search => {
            // The chosen engine and the keywords can name an engine from the list.
            changes.push(SettingsChange::SearchEngines(
                settings.custom_search_engines.clone(),
            ));
            changes.push(settings.search_engine_change());
            changes.extend(settings.built_in_keywords.iter().map(|(engine, keyword)| {
                SettingsChange::SearchKeyword(engine.clone(), keyword.clone())
            }));
        }
        SettingsGroup::Performance | SettingsGroup::Keyboard => {}
    }
    changes
}

impl SettingsChange {
    /// The group this setting is shared with, or None for one each profile always keeps itself.
    pub fn group(&self) -> Option<SettingsGroup> {
        match self {
            Self::Font(_) => Some(SettingsGroup::Appearance),
            Self::SidebarWidth(_) => Some(SettingsGroup::Tabs),
            Self::SearchEngine(_) | Self::SearchEngines(_) | Self::SearchKeyword(..) => {
                Some(SettingsGroup::Search)
            }
            _ => plain_group(self),
        }
    }
}

/// Which groups every profile shares, and their values. The `Default` one shares nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharedSettings {
    groups: BTreeSet<SettingsGroup>,
    /// Only the settings of `groups` mean anything.
    values: Settings,
}

impl SharedSettings {
    pub(crate) fn new(groups: BTreeSet<SettingsGroup>, values: Settings) -> Self {
        Self { groups, values }
    }

    pub fn groups(&self) -> &BTreeSet<SettingsGroup> {
        &self.groups
    }

    pub fn shares(&self, group: SettingsGroup) -> bool {
        self.groups.contains(&group)
    }

    /// The Memory Saver mode every profile shares, or None while each has its own.
    pub fn memory_saver(&self) -> Option<MemorySaver> {
        self.shares(SettingsGroup::Performance)
            .then_some(self.values.memory_saver)
    }

    /// Shares exactly `groups`. One already shared keeps its values, and a new one starts from
    /// `settings`.
    pub fn choose(&mut self, groups: BTreeSet<SettingsGroup>, settings: &Settings) {
        for &group in groups.difference(&self.groups) {
            copy(group, settings, &mut self.values);
        }
        self.groups = groups;
    }

    /// Takes the shared values of `group` from `settings`.
    pub fn update(&mut self, group: SettingsGroup, settings: &Settings) {
        copy(group, settings, &mut self.values);
    }

    pub fn update_setting(&mut self, change: &SettingsChange, settings: &Settings) -> bool {
        if !change.group().is_some_and(|group| self.shares(group)) {
            return false;
        }
        change.apply_to_latest(&mut self.values, settings);
        true
    }

    /// Puts the shared values over a profile's own.
    pub fn apply_to(&self, settings: &mut Settings) {
        for &group in &self.groups {
            copy(group, &self.values, settings);
        }
    }

    /// `settings`, as a window has them, with what `own` says for every shared group.
    pub fn without_shared(&self, settings: &Settings, own: &Settings) -> Settings {
        let mut settings = settings.clone();
        for &group in &self.groups {
            copy(group, own, &mut settings);
        }
        settings
    }

    /// Restores the default values, keeping the user's search engines as resetting a profile does.
    pub fn reset(&mut self) {
        self.values = Settings {
            custom_search_engines: std::mem::take(&mut self.values.custom_search_engines),
            ..Settings::default()
        };
    }

    /// Everything that saves the shared values.
    pub(crate) fn changes(&self) -> impl Iterator<Item = SettingsChange> + '_ {
        self.groups
            .iter()
            .flat_map(|&group| changes(group, &self.values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::SearchEngine;
    use crate::appearance::AccentColor;

    fn settings() -> Settings {
        let mut settings = Settings::default();
        settings.set_accent_color(AccentColor::Purple);
        settings.set_font("Serif");
        settings.compact_tabs = true;
        settings.sidebar_width = Some(300);
        settings
            .add_custom_search_engine("Kagi", "https://kagi.com/search?q=%s", "k")
            .unwrap();
        settings.search_engine = SearchEngine::Custom(0);
        settings.keep_spare_renderer = true;
        settings.page_zoom = 150;
        settings.site_zoom.insert("https://a.test".into(), 150);
        settings.keep_awake_sites = vec!["a.test".into()];
        settings.archive_hours = 12;
        settings
    }

    #[test]
    fn every_saved_change_belongs_to_the_group_it_saves() {
        for group in SettingsGroup::ALL {
            for change in changes(group, &settings()) {
                assert_eq!(change.group(), Some(group), "{change:?}");
            }
        }
        for change in [
            SettingsChange::AccentColor(AccentColor::Purple),
            SettingsChange::SiteZoom("https://a.test".into(), None),
            SettingsChange::KeepAwakeSites(Vec::new()),
            SettingsChange::LinkRoutes(Vec::new()),
            SettingsChange::ClearOnQuit(BTreeSet::new()),
            SettingsChange::ArchiveHours(1),
            SettingsChange::SeparateFavourites(true),
            SettingsChange::ContentBlocking(false),
        ] {
            assert_eq!(change.group(), None, "{change:?}");
        }
    }

    #[test]
    fn a_profile_keeps_what_is_private_or_not_shared() {
        let mut shared = SharedSettings::default();
        shared.choose(SettingsGroup::ALL.into(), &settings());
        let mut other = Settings::default();
        let accent = other.accent();
        shared.apply_to(&mut other);
        assert_eq!(other.accent(), accent, "each profile has its own accent");
        assert_eq!(other.font, "Serif");
        assert_eq!(other.search_engine, SearchEngine::Custom(0));
        assert_eq!(other.custom_search_engines.len(), 1);
        assert!(other.compact_tabs && other.keep_spare_renderer);
        assert!(other.site_zoom.is_empty() && other.keep_awake_sites.is_empty());
        assert_eq!((other.page_zoom, other.archive_hours), (100, 0));

        let own = shared.without_shared(&other, &Settings::default());
        assert_eq!(own, Settings::default());
    }

    #[test]
    fn choosing_again_keeps_shared_values_and_starts_only_new_groups() {
        let mut shared = SharedSettings::default();
        shared.choose([SettingsGroup::Appearance].into(), &settings());
        let now = Settings::default();
        shared.choose(
            [SettingsGroup::Appearance, SettingsGroup::Tabs].into(),
            &now,
        );
        let mut seen = settings();
        shared.apply_to(&mut seen);
        assert_eq!(seen.font, "Serif");
        assert!(!seen.compact_tabs);

        shared.choose([SettingsGroup::Tabs].into(), &now);
        shared.choose(SettingsGroup::ALL.into(), &now);
        shared.apply_to(&mut seen);
        assert_eq!(seen.font, now.font);
    }
}
