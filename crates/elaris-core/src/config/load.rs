// SPDX-License-Identifier: GPL-3.0-only

//! Loads `config.toml` into typed settings, collecting recoverable validation issues.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item};

use crate::address::{CustomSearchEngine, SearchEngine};
use crate::appearance::{AccentColor, GlassStyle};
use crate::extension_access::{ExtensionAccess, Grant};
use crate::keybindings::{Chord, KeyBindings};
use crate::permissions::{AutoplayPolicy, PermissionKind, PermissionState, PermissionStore};
use crate::pinned_extensions::{PinnedExtension, PinnedExtensions};
use crate::settings::{
    AddressBarPosition, BookmarksBar, BrowsingDataKind, CompactToolbarStyle, ContentBlockList,
    DownloadDirectory, MAX_CUSTOM_CONTENT_BLOCKER_FILTERS_BYTES, NewTabPosition, NewTabTarget,
    PageStyle, PeekClick, PinnedClose, Settings, SidebarSide, SiteForceDark, StartupMode,
    TabLayout, Toolbar, ToolbarArea, ToolbarItem, WindowDecorations,
};
use crate::shared_settings::{SettingsGroup, SharedSettings};
use elaris_memory_saver::MemorySaver;

use super::write::{ConfigChange, overlay, write_atomic};
use super::{AUTOPLAY_KEY, DEFAULT_CONFIG, SHARING_GROUPS, SHARING_TABLE, editable_document};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigLoad {
    pub settings: Settings,
    pub permissions: PermissionStore,
    pub issues: Vec<String>,
    /// Consumed once by session storage, never applied as a setting.
    pub legacy_default_profile: Option<crate::context::ProfileId>,
}

pub fn load_or_create(path: &Path) -> Result<ConfigLoad, String> {
    load_with(path, &[])
}

/// Loads the file as it reads once it holds `changes`, without writing them to it. The issues are
/// those of the file as it is.
pub fn load_with(path: &Path, changes: &[ConfigChange]) -> Result<ConfigLoad, String> {
    let mut document = editable_document(&read_or_create(path)?)?;
    let load = read(&document);
    if changes.is_empty() {
        return Ok(load);
    }
    overlay(&mut document, changes);
    Ok(ConfigLoad {
        issues: load.issues,
        ..read(&document)
    })
}

fn read_or_create(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let contents = editable_document(DEFAULT_CONFIG)?.to_string();
            match write_atomic(path, None, &contents) {
                Ok(()) => Ok(contents),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    fs::read_to_string(path)
                }
                Err(error) => {
                    return Err(format!(
                        "cannot create configuration {}: {error}",
                        crate::paths::display_path(path)
                    ));
                }
            }
        }
        result => result,
    }
    .map_err(|error| {
        format!(
            "cannot read configuration {}: {error}",
            crate::paths::display_path(path)
        )
    })
}

/// Loads the settings every profile shares, with what is wrong with them. A missing file shares
/// nothing.
pub fn load_shared(path: &Path) -> Result<(SharedSettings, Vec<String>), String> {
    let name = crate::paths::display_path(path);
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(format!("cannot read shared settings {name}: {error}")),
    };
    let document = editable_document(&contents)
        .map_err(|error| format!("cannot read shared settings {name}: {error}"))?;
    let load = read(&document);
    let mut issues = load.issues;
    let mut groups = std::collections::BTreeSet::new();
    match document
        .get(SHARING_TABLE)
        .and_then(|sharing| sharing.get(SHARING_GROUPS))
        .and_then(Item::as_array)
    {
        Some(listed) => {
            for group in listed {
                match group.as_str().and_then(SettingsGroup::from_key) {
                    Some(group) => {
                        groups.insert(group);
                    }
                    None => issues.push(format!("[sharing].groups holds an unknown group {group}")),
                }
            }
        }
        None => issues.push("[sharing].groups must be a list".to_owned()),
    }
    let issues = issues
        .into_iter()
        .map(|issue| format!("Shared settings: {issue}"))
        .collect();
    Ok((SharedSettings::new(groups, load.settings), issues))
}

/// Parses valid settings independently so one invalid value does not discard other preferences.
pub fn parse(contents: &str) -> Result<ConfigLoad, String> {
    Ok(read(&editable_document(contents)?))
}

fn read(document: &DocumentMut) -> ConfigLoad {
    let defaults = Settings::default();
    let mut settings = defaults.clone();
    let mut issues = Vec::new();

    if let Some(value) = bool_value(document, "updates", "automatic_checks", &mut issues) {
        settings.automatic_update_checks = value;
    }
    if let Some(value) = bool_value(document, "updates", "automatic_downloads", &mut issues) {
        settings.automatic_update_downloads = value;
    }
    if let Some(value) = bool_value(document, "general", "confirm_quit", &mut issues) {
        settings.confirm_quit = value;
    }
    if let Some(value) = bool_value(document, "general", "confirm_folder_delete", &mut issues) {
        settings.confirm_folder_delete = value;
    }
    if let Some(value) = bool_value(document, "appearance", "show_space_name", &mut issues) {
        settings.show_space_name = value;
    }
    if let Some(value) = string_value(document, "appearance", "tab_layout", &mut issues) {
        if let Some(layout) = TabLayout::ALL
            .into_iter()
            .find(|layout| layout.config_key() == value)
        {
            settings.tab_layout = layout;
        } else {
            issues.push(format!("Invalid value for [appearance].tab_layout: {value:?}; expected vertical or horizontal"));
        }
    }
    if let Some(value) = string_value(document, "appearance", "address_bar", &mut issues) {
        if let Some(position) = AddressBarPosition::ALL
            .into_iter()
            .find(|position| position.config_key() == value)
        {
            settings.address_bar = position;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].address_bar: {value:?}; expected sidebar or toolbar"
            ));
        }
    }
    if let Some(value) = bool_value(document, "appearance", "compact_tabs", &mut issues) {
        settings.compact_tabs = value;
    }
    if let Some(value) = string_value(document, "appearance", "font", &mut issues) {
        let value = value.trim();
        if !value.is_empty() {
            settings.set_font(value);
        }
    }
    if let Some(value) = bool_value(document, "appearance", "collapsed_toolbar", &mut issues) {
        settings.collapsed_toolbar = value;
    }
    if let Some(value) = bool_value(
        document,
        "appearance",
        "show_tab_strip_when_empty",
        &mut issues,
    ) {
        settings.show_tab_strip_when_empty = value;
    }
    if let Some(value) = bool_value(
        document,
        "appearance",
        "horizontal_full_pinned_tabs",
        &mut issues,
    ) {
        settings.horizontal_full_pinned_tabs = value;
    }
    if let Some(value) = bool_value(document, "appearance", "pinned_tabs_grid", &mut issues) {
        settings.pinned_tabs_grid = value;
    }
    if let Some(value) = scalar_item(document, "appearance", "bookmarks_bar", &mut issues) {
        match (value.as_bool(), value.as_str()) {
            (Some(false), _) => settings.bookmarks_bar = BookmarksBar::Hidden,
            (Some(true), _) => settings.bookmarks_bar = BookmarksBar::Always,
            (_, Some("new_tab")) => settings.bookmarks_bar = BookmarksBar::NewTab,
            _ => issues
                .push("[appearance].bookmarks_bar must be false, true or \"new_tab\"".to_owned()),
        }
    }
    if let Some(value) = bool_value(
        document,
        "appearance",
        "horizontal_connected_tabs",
        &mut issues,
    ) {
        settings.horizontal_connected_tabs = value;
    }
    if let Some(value) = bool_value(
        document,
        "appearance",
        "close_window_with_last_tab",
        &mut issues,
    ) {
        settings.close_window_with_last_tab = value;
    }
    if let Some(value) = string_value(document, "appearance", "sidebar_side", &mut issues) {
        if let Some(side) = SidebarSide::ALL
            .into_iter()
            .find(|side| side.config_key() == value)
        {
            settings.sidebar_side = side;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].sidebar_side: {value:?}; expected left or right"
            ));
        }
    }
    if let Some(value) = string_value(document, "appearance", "new_tab_position", &mut issues) {
        if let Some(position) = NewTabPosition::ALL
            .into_iter()
            .find(|position| position.config_key() == value)
        {
            settings.new_tab_position = position;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].new_tab_position: {value:?}; expected top, bottom, or none"
            ));
        }
    }
    if let Some(value) = string_value(document, "appearance", "new_tab_opens", &mut issues) {
        if let Some(target) = NewTabTarget::ALL
            .into_iter()
            .find(|target| target.config_key() == value)
        {
            settings.new_tab_opens = target;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].new_tab_opens: {value:?}; expected command-bar or new-tab-page"
            ));
        }
    }
    if let Some(value) = string_value(document, "pinned_tabs", "close", &mut issues) {
        if let Some(close) = PinnedClose::ALL
            .into_iter()
            .find(|close| close.config_key() == value)
        {
            settings.pinned_close = close;
        } else {
            issues.push(format!(
                "Invalid value for [pinned_tabs].close: {value:?}; expected reset-hibernate-switch, hibernate-switch, reset-switch, switch, reset or close"
            ));
        }
    }
    if let Some(value) = bool_value(document, "pinned_tabs", "restore_pinned_page", &mut issues) {
        settings.pinned_restore_home = value;
    }
    if let Some(value) = bool_value(
        document,
        "pinned_tabs",
        "other_sites_in_new_tab",
        &mut issues,
    ) {
        settings.pinned_other_sites_in_new_tab = value;
    }
    if let Some(value) = bool_value(document, "pinned_tabs", "separate_favourites", &mut issues) {
        settings.separate_favourites = value;
    }
    if let Some(value) = bool_value(document, "tabs", "switch_to_link_tabs", &mut issues) {
        settings.switch_to_link_tabs = value;
    }
    if let Some(value) = string_value(document, "tabs", "peek_click", &mut issues) {
        if let Some(click) = PeekClick::ALL
            .into_iter()
            .find(|click| click.config_key() == value)
        {
            settings.peek_click = click;
        } else {
            issues.push(format!(
                "Invalid value for [tabs].peek_click: {value:?}; expected shift, alt, or off"
            ));
        }
    }
    if let Some(hours) = integer_value(document, "tabs", "archive_hours", &mut issues) {
        match hours {
            0 | 12 | 24 | 72 | 168 | 720 => settings.archive_hours = hours as u16,
            _ => issues.push("tabs.archive_hours must be 0, 12, 24, 72, 168 or 720".into()),
        }
    }
    if let Some(routes) = scalar_item(document, "tabs", "link_routes", &mut issues) {
        if let Some(routes) = routes.as_array() {
            for entry in routes {
                if let Some(rule) = entry.as_inline_table()
                    && let Some(host) = rule.get("host").and_then(|v| v.as_str())
                    && let Some(space) = rule.get("space").and_then(|v| v.as_str())
                    && !host.is_empty()
                {
                    settings
                        .link_routes
                        .push((host.to_ascii_lowercase(), space.to_owned()));
                } else {
                    issues.push("Each link route needs a host and space".into());
                }
            }
        } else {
            issues.push("tabs.link_routes must be an array".into());
        }
    }
    for (table, toolbar) in [
        ("toolbar", &mut settings.toolbar),
        ("horizontal_toolbar", &mut settings.horizontal_toolbar),
    ] {
        let mut start_listed = false;
        for area in [ToolbarArea::Start, ToolbarArea::End] {
            let key = area.config_key();
            let Some(item) = scalar_item(document, table, key, &mut issues) else {
                continue;
            };
            let Some(keys) = item.as_array() else {
                issues.push(format!("[{table}].{key} must be a list of buttons"));
                continue;
            };
            let mut items = Vec::new();
            for value in keys {
                match value.as_str().and_then(ToolbarItem::from_key) {
                    Some(item) if item == ToolbarItem::Spacer || !items.contains(&item) => {
                        items.push(item);
                    }
                    Some(_) => {}
                    None => issues.push(format!("Unknown button in [{table}].{key}: {value}")),
                }
            }
            match area {
                ToolbarArea::Start => {
                    toolbar.start = items;
                    start_listed = true;
                }
                ToolbarArea::End => toolbar.end = items,
            }
        }
        // A button listed in both areas keeps its first place, and a listed area wins over the other
        // one's defaults. Spacers repeat, but not side by side.
        let Toolbar { start, end } = toolbar;
        let (kept, other) = if start_listed {
            (start, end)
        } else {
            (end, start)
        };
        other.retain(|item| *item == ToolbarItem::Spacer || !kept.contains(item));
        toolbar.tidy();
    }
    if let Some(value) = integer_value(document, "appearance", "sidebar_width", &mut issues) {
        if let Ok(width) = u16::try_from(value) {
            settings.sidebar_width = Some(width);
        } else {
            issues.push(format!(
                "Invalid value for [appearance].sidebar_width: {value}; expected a width in points"
            ));
        }
    }
    if let Some(value) = bool_value(document, "appearance", "sidebar_collapsed", &mut issues) {
        settings.sidebar_collapsed = value;
    }
    if let Some(value) = bool_value(document, "appearance", "show_feedback_bar", &mut issues) {
        settings.show_feedback_bar = value;
    }
    if let Some(value) = string_value(document, "appearance", "page_style", &mut issues) {
        if let Some(style) = PageStyle::ALL
            .into_iter()
            .find(|style| style.config_key() == value)
        {
            settings.page_style = style;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].page_style: {value:?}; expected card or edge_to_edge"
            ));
        }
    }
    if let Some(value) = string_value(document, "appearance", "compact_toolbar_style", &mut issues)
    {
        if let Some(style) = CompactToolbarStyle::ALL
            .into_iter()
            .find(|style| style.config_key() == value)
        {
            settings.compact_toolbar_style = style;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].compact_toolbar_style: {value:?}; expected docked or floating"
            ));
        }
    }
    if let Some(value) = string_value(document, "linux", "decorations", &mut issues) {
        if let Some(mode) = WindowDecorations::from_config_key(&value) {
            settings.window_decorations = mode;
        } else {
            issues.push(format!(
                "Invalid value for [linux].decorations: {value:?}; expected auto, system or elaris"
            ));
        }
    }
    if let Some(value) = bool_value(document, "linux", "rune_compositor", &mut issues) {
        settings.rune_compositor = value;
    }
    if let Some(value) = bool_value(document, "macos", "show_dock_tag", &mut issues) {
        settings.show_dock_tag = value;
    }
    if let Some(value) = bool_value(document, "split_view", "all_titles", &mut issues) {
        settings.split_all_titles = value;
    }
    if let Some(value) = integer_value(document, "split_view", "max_panes", &mut issues) {
        if (2..=64).contains(&value) {
            settings.split_view_limit = value as usize;
        } else {
            issues.push(format!(
                "Invalid value for [split_view].max_panes: {value}; expected 2 through 64"
            ));
        }
    }
    if let Some(value) = string_value(document, "appearance", "accent", &mut issues)
        && let Err(issue) = load_accent(&mut settings, &value, cfg!(target_os = "linux"))
    {
        issues.push(issue);
    }
    if let Some(value) = bool_value(document, "appearance", "glass", &mut issues) {
        settings.glass_enabled = value;
    }
    if let Some(value) = integer_value(document, "appearance", "tint_opacity", &mut issues) {
        if (0..=100).contains(&value) {
            settings.tint_opacity = value as u8;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].tint_opacity: {value}; expected 0 through 100"
            ));
        }
    }
    if let Some(value) = string_value(document, "appearance", "glass_style", &mut issues) {
        settings.glass_style = GlassStyle::from_config_key(&value).unwrap_or_else(|| {
            issues.push(format!(
                "Invalid value for [appearance].glass_style: {value:?}; expected frosted or liquid"
            ));
            defaults.glass_style
        });
    }
    if let Some(value) = bool_value(document, "appearance", "grain_enabled", &mut issues) {
        settings.grain_enabled = value;
    }
    if let Some(value) = integer_value(document, "appearance", "grain", &mut issues) {
        if (0..=100).contains(&value) {
            settings.grain = value as u8;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].grain: {value}; expected 0 through 100"
            ));
        }
    }
    if let Some(value) = integer_value(document, "appearance", "ui_scale", &mut issues) {
        if let Ok(percent) = u16::try_from(value)
            && crate::settings::UI_SCALES.contains(&percent)
        {
            settings.ui_scale = percent;
        } else {
            issues.push(format!(
                "Invalid value for [appearance].ui_scale: {value}; expected 75 through 125 in steps of 5"
            ));
        }
    }
    if let Some(value) = integer_value(document, "pages", "zoom", &mut issues) {
        if (30..=500).contains(&value) {
            settings.page_zoom = value as u16;
        } else {
            issues.push(format!(
                "Invalid value for [pages].zoom: {value}; expected 30 through 500"
            ));
        }
    }
    if let Some(item) = document.get("site_zoom") {
        if let Some(table) = item.as_table() {
            for (origin, value) in table.iter() {
                match (PermissionStore::origin(origin), value.as_integer()) {
                    (Some(canonical), Some(value))
                        if canonical == origin && (30..=500).contains(&value) =>
                    {
                        settings.site_zoom.insert(canonical, value as u16);
                    }
                    _ => issues.push(format!(
                        "Invalid [site_zoom] entry {origin:?}; expected a canonical HTTP(S) origin and a percentage from 30 to 500"
                    )),
                }
            }
        } else {
            issues.push("[site_zoom] must be a TOML table".to_owned());
        }
    }
    if let Some(item) = document.get("site_force_dark") {
        if let Some(table) = item.as_table() {
            for (host, value) in table.iter() {
                let candidate = format!("https://{host}");
                match (
                    PermissionStore::host(&candidate),
                    value.as_str().and_then(SiteForceDark::from_key),
                ) {
                    (Some(canonical), Some(choice)) if canonical == host => {
                        settings.site_force_dark.insert(host.to_owned(), choice);
                    }
                    _ => issues.push(format!(
                        "Invalid [site_force_dark] entry {host:?}; expected a canonical host and on or off"
                    )),
                }
            }
        } else {
            issues.push("[site_force_dark] must be a TOML table".to_owned());
        }
    }
    if let Some(value) = string_value(document, "pages", "autoplay", &mut issues) {
        settings.autoplay = AutoplayPolicy::from_key(&value).unwrap_or_else(|| {
            issues.push(format!(
                "Invalid value for [pages].autoplay: {value:?}; expected allow, block-audio or block"
            ));
            defaults.autoplay
        });
    }
    if let Some(value) = bool_value(document, "pages", "force_dark", &mut issues) {
        settings.force_dark = value;
    }
    if let Some(value) = bool_value(document, "performance", "reduce_motion", &mut issues) {
        settings.reduce_motion = value;
    }
    if let Some(value) = bool_value(document, "experimental", "webpage_themes", &mut issues) {
        settings.webpage_themes = value;
    }
    if let Some(value) = bool_value(document, "experimental", "containers", &mut issues) {
        settings.containers_enabled = value;
    }
    if let Some(value) = bool_value(document, "performance", "keep_spare_renderer", &mut issues) {
        settings.keep_spare_renderer = value;
    }
    // Only an absent preference gets the default. Never send a signal for an unreadable choice.
    if let Some(privacy) = document.get("privacy")
        && (!privacy.is_table() || privacy.get("global_privacy_control").is_some())
    {
        settings.global_privacy_control =
            bool_value(document, "privacy", "global_privacy_control", &mut issues).unwrap_or(false);
    }
    if let Some(item) = scalar_item(document, "privacy", "clear_on_quit", &mut issues) {
        if let Some(kinds) = item.as_array() {
            // An unrecognized category in a destructive preference disables it until corrected.
            let parsed = kinds
                .iter()
                .map(|kind| kind.as_str().and_then(BrowsingDataKind::from_key))
                .collect::<Option<_>>();
            if let Some(kinds) = parsed {
                settings.clear_on_quit = kinds;
            } else {
                issues.push("[privacy].clear_on_quit contains an unknown category".to_owned());
            }
        } else {
            issues.push("[privacy].clear_on_quit must be a list of categories".to_owned());
        }
    }
    if let Some(value) = bool_value(
        document,
        "extensions",
        "install_warning_acknowledged",
        &mut issues,
    ) {
        settings.extension_warning_acknowledged = value;
    }
    if let Some(item) = scalar_item(document, "extensions", "pinned", &mut issues) {
        match item.as_array() {
            Some(pins) => {
                let mut listed = Vec::new();
                for pin in pins {
                    let field = |key| {
                        pin.as_inline_table()
                            .and_then(|table| table.get(key))
                            .and_then(|value| value.as_str())
                            .filter(|value| !value.is_empty())
                    };
                    match (field("id"), field("name")) {
                        (Some(id), Some(name)) => listed.push(PinnedExtension {
                            id: id.to_owned(),
                            name: name.to_owned(),
                            address_bar: field("location") == Some("address-bar"),
                        }),
                        _ => issues.push(format!(
                            "Invalid pin in [extensions].pinned: {pin}; expected {{ id = \"...\", name = \"...\" }}"
                        )),
                    }
                }
                settings.pinned_extensions = PinnedExtensions::new(listed);
            }
            None => issues.push("[extensions].pinned must be a list of extensions".to_owned()),
        }
    }
    if let Some(item) = scalar_item(document, "extensions", "works_in", &mut issues) {
        match item.as_array() {
            Some(grants) => {
                let mut listed = Vec::new();
                for (index, grant) in grants.iter().enumerate() {
                    let table = grant.as_inline_table();
                    let field = |key| table.and_then(|table| table.get(key));
                    let number = |key| {
                        field(key)
                            .and_then(|value| value.as_integer())
                            .and_then(|value| u64::try_from(value).ok())
                    };
                    let saved = field("id")
                        .and_then(|value| value.as_str())
                        .zip(number("profile"))
                        .zip(number("container"))
                        .and_then(|((id, profile), container)| {
                            Grant::saved(id, profile, container)
                        });
                    match saved {
                        Some(grant) => listed.push(grant),
                        None => issues.push(format!(
                            "Entry {} in [extensions].works_in needs an extension ID and a valid container.", index + 1
                        )),
                    }
                }
                settings.extension_access = ExtensionAccess::new(listed);
            }
            None => issues.push("[extensions].works_in must be a list of containers".to_owned()),
        }
    }
    // `keep_awake` is the older name for `never_hibernate`.
    let never_hibernate = ["never_hibernate", "keep_awake"]
        .into_iter()
        .find(|key| {
            document
                .get("performance")
                .and_then(|table| table.get(key))
                .is_some()
        })
        .unwrap_or("never_hibernate");
    if let Some(item) = scalar_item(document, "performance", never_hibernate, &mut issues) {
        match item.as_array() {
            Some(sites) => {
                for site in sites {
                    match site.as_str().and_then(elaris_memory_saver::site_of) {
                        Some(site) if !settings.keep_awake_sites.contains(&site) => {
                            settings.keep_awake_sites.push(site);
                        }
                        Some(_) => {}
                        None => issues.push(format!(
                            "Invalid site in [performance].{never_hibernate}: {site}"
                        )),
                    }
                }
            }
            None => issues.push(format!(
                "[performance].{never_hibernate} must be a list of sites"
            )),
        }
    }
    if let Some(value) = string_value(document, "performance", "memory_saver", &mut issues) {
        if let Some(mode) = MemorySaver::from_config_key(&value) {
            settings.memory_saver = mode;
        } else {
            issues.push(format!(
                "Invalid value for [performance].memory_saver: {value:?}; expected off, balanced or maximum"
            ));
        }
    }
    if let Some(value) = bool_value(document, "content_blocking", "enabled", &mut issues) {
        settings.content_blocking.enabled = value;
    }
    if let Some(value) = bool_value(document, "content_blocking", "aggressive", &mut issues) {
        settings.content_blocking.aggressive = value;
    }
    if let Some(sources) = scalar_item(document, "content_blocking", "ad_sources", &mut issues) {
        if let Some(sources) = sources.as_array() {
            let mut selected = std::collections::BTreeSet::new();
            for value in sources {
                if let Some(source) = crate::settings::AdSource::ALL
                    .into_iter()
                    .find(|source| value.as_str() == Some(source.config_key()))
                {
                    selected.insert(source);
                } else {
                    issues
                        .push("Ignored an unknown source in [content_blocking].ad_sources".into());
                }
            }
            if sources.is_empty() || !selected.is_empty() {
                settings.content_blocking.ad_sources = selected;
            }
        } else {
            issues.push("[content_blocking].ad_sources must be an array of filter sources".into());
        }
    }
    if let Some(sites) = document
        .get("content_blocking")
        .and_then(|t| t.get("disabled_sites"))
    {
        if let Some(array) = sites.as_array() {
            for value in array {
                if let Some(host) = value.as_str()
                    && !host.ends_with('.')
                    && PermissionStore::host(&format!("https://{host}")).as_deref() == Some(host)
                {
                    settings
                        .content_blocking
                        .disabled_sites
                        .insert(host.to_owned());
                } else {
                    issues.push("Ignored a non-canonical Shields exception".into());
                }
            }
        } else {
            issues.push("[content_blocking].disabled_sites must be an array of hosts".into());
        }
    }
    for list in ContentBlockList::ALL {
        if let Some(value) =
            bool_value(document, "content_blocking", list.config_key(), &mut issues)
        {
            if value {
                settings.content_blocking.lists.insert(list);
            } else {
                settings.content_blocking.lists.remove(&list);
            }
        }
    }
    if let Some(filters) = string_value(document, "content_blocking", "custom_filters", &mut issues)
    {
        if filters.len() <= MAX_CUSTOM_CONTENT_BLOCKER_FILTERS_BYTES {
            settings.content_blocking.custom_filters = filters;
        } else {
            issues.push("[content_blocking].custom_filters must not exceed 4 MiB".to_owned());
        }
    }
    settings.custom_search_engines = parse_search_engines(document, &mut issues);
    load_search_keywords(document, &mut settings, &mut issues);
    if let Some(value) = bool_value(document, "search", "suggest_copied_links", &mut issues) {
        settings.suggest_copied_links = value;
    }
    if let Some(value) = string_value(document, "search", "engine", &mut issues) {
        let custom = &settings.custom_search_engines;
        settings.search_engine =
            SearchEngine::from_config_key(&value, custom).unwrap_or_else(|| {
                let mut expected = String::from("duckduckgo, google, bing, brave");
                for engine in custom {
                    expected.push_str(", ");
                    expected.push_str(engine.key());
                }
                issues.push(format!(
                    "Invalid value for [search].engine: {value:?}; expected one of {expected}"
                ));
                defaults.search_engine
            });
    }
    if let Some(value) = string_value(document, "downloads", "directory", &mut issues) {
        settings.download_directory = if value == "default" {
            DownloadDirectory::Default
        } else {
            match DownloadDirectory::custom(PathBuf::from(&value)) {
                Ok(directory) => directory,
                Err(error) => {
                    issues.push(format!(
                        "Invalid value for [downloads].directory: {value:?}; {error}"
                    ));
                    defaults.download_directory
                }
            }
        };
    }
    if let Some(value) = bool_value(document, "downloads", "ask_where_to_save", &mut issues) {
        settings.ask_download_location = value;
    }
    if let Some(value) = bool_value(document, "downloads", "hide_idle_button", &mut issues) {
        settings.hide_idle_downloads_button = value;
    }
    if let Some(value) = string_value(document, "startup", "mode", &mut issues) {
        settings.startup = match value.as_str() {
            "restore" => StartupMode::RestoreSession,
            "blank" => StartupMode::BlankWindow,
            _ => {
                issues.push(format!(
                    "Invalid value for [startup].mode: {value:?}; expected restore or blank"
                ));
                defaults.startup
            }
        };
    }
    let legacy_default_profile = document
        .get("profiles")
        .and_then(|profiles| profiles.get("default"))
        .and_then(Item::as_integer)
        .and_then(|id| u64::try_from(id).ok())
        .and_then(crate::context::ProfileId::from_raw);
    settings.keybindings = parse_keybindings(document, &mut issues);
    let permissions = parse_permissions(document, &mut issues);
    ConfigLoad {
        settings,
        permissions,
        issues,
        legacy_default_profile,
    }
}

pub(super) fn load_accent(settings: &mut Settings, value: &str, linux: bool) -> Result<(), String> {
    let accent = match value {
        // Outside Linux, generated files and deliberate Blue picks both used "blue".
        "blue" if !linux => return Ok(()),
        super::TINTED_BLUE => AccentColor::Blue,
        _ => AccentColor::from_config_key(value).ok_or_else(|| format!(
            "Invalid value for [appearance].accent: {value:?}; expected blue, tinted-blue, purple, pink, orange, green or gray"
        ))?,
    };
    settings.set_accent_color(accent);
    Ok(())
}

/// Reads `[search.engines.<key>]` tables, each with a `url` holding `%s` and an optional `name`.
fn parse_search_engines(
    document: &DocumentMut,
    issues: &mut Vec<String>,
) -> Vec<CustomSearchEngine> {
    let Some(item) = document
        .get("search")
        .and_then(|search| search.get("engines"))
    else {
        return Vec::new();
    };
    let Some(engines) = item.as_table() else {
        issues.push("[search.engines] must be a TOML table".to_owned());
        return Vec::new();
    };
    let mut parsed = Vec::new();
    for (key, item) in engines {
        let Some(table) = item.as_table() else {
            issues.push(format!("[search.engines.{key}] must be a TOML table"));
            continue;
        };
        let Some(url) = table.get("url").and_then(Item::as_str) else {
            issues.push(format!("[search.engines.{key}].url must be a string"));
            continue;
        };
        let name = match table.get("name") {
            None => "",
            Some(name) => match name.as_str() {
                Some(name) => name,
                None => {
                    issues.push(format!("[search.engines.{key}].name must be a string"));
                    ""
                }
            },
        };
        match CustomSearchEngine::new(key, name, url) {
            Ok(engine) => parsed.push(engine),
            Err(error) => issues.push(format!("Ignoring search engine {key:?}: {error}")),
        }
    }
    parsed
}

/// Reads the `keyword` of each custom engine, then `[search.keywords]` for the built-in ones, where
/// `""` turns a default off. A keyword that is invalid or already taken is left out.
fn load_search_keywords(document: &DocumentMut, settings: &mut Settings, issues: &mut Vec<String>) {
    let Some(search) = document.get("search") else {
        return;
    };
    let mut found = Vec::new();
    for (index, engine) in settings.custom_search_engines.iter().enumerate() {
        let key = engine.key();
        if let Some(keyword) = search["engines"][key].get("keyword") {
            let place = format!("[search.engines.{key}].keyword");
            found.push((SearchEngine::Custom(index), place, keyword));
        }
    }
    if let Some(item) = search.get("keywords") {
        if !item.is_table() {
            issues.push("[search.keywords] must be a TOML table".to_owned());
        }
        for (key, keyword) in item.as_table().into_iter().flatten() {
            let place = format!("[search.keywords].{key}");
            match SearchEngine::from_config_key(key, &[]) {
                Some(engine) => found.push((engine, place, keyword)),
                None => issues.push(format!(
                    "Ignoring {place}: expected duckduckgo, google, bing or brave; a custom engine's keyword goes in its own table"
                )),
            }
        }
    }
    for (engine, place, keyword) in found {
        match keyword.as_str() {
            None => issues.push(format!("{place} must be a string")),
            Some(keyword) => {
                if let Err(error) = settings.load_search_keyword(engine, keyword) {
                    issues.push(format!("Ignoring {place}: {error}"));
                }
            }
        }
    }
}

/// Reads `[keybindings]`: each action takes one chord, a list of them, or `""` to remove its keys.
/// An action with any invalid chord keeps its default keys.
fn parse_keybindings(document: &DocumentMut, issues: &mut Vec<String>) -> KeyBindings {
    let mut bindings = KeyBindings::new();
    let Some(item) = document.get("keybindings") else {
        return bindings;
    };
    let Some(table) = item.as_table() else {
        issues.push("[keybindings] must be a TOML table".to_owned());
        return bindings;
    };
    for (action, value) in table {
        // `sleep_tab` is the older name for `hibernate_tab`, which wins when both are set.
        let action = match action {
            "sleep_tab" if table.contains_key("hibernate_tab") => continue,
            "sleep_tab" => "hibernate_tab",
            action => action,
        };
        let texts: Option<Vec<&str>> = match value.as_value() {
            Some(toml_edit::Value::String(text)) => Some(vec![text.value().as_str()]),
            Some(toml_edit::Value::Array(list)) => list.iter().map(|item| item.as_str()).collect(),
            _ => None,
        };
        let Some(texts) = texts else {
            issues.push(format!(
                "[keybindings].{action} must be a chord such as \"mod+t\", or a list of them"
            ));
            continue;
        };
        let chords: Result<Vec<Chord>, String> = texts
            .into_iter()
            .filter(|text| !text.trim().is_empty())
            .map(Chord::parse)
            .collect();
        match chords {
            Ok(chords) => {
                bindings.insert(action.to_owned(), chords);
            }
            Err(error) => issues.push(format!("Invalid chord for [keybindings].{action}: {error}")),
        }
    }
    bindings
}

fn parse_permissions(document: &DocumentMut, issues: &mut Vec<String>) -> PermissionStore {
    let mut store = PermissionStore::default();
    if let Some(item) = document.get("permission_defaults") {
        if let Some(table) = item.as_table() {
            for (key, value) in table {
                match (PermissionKind::from_key(key), value.as_str()) {
                    (Some(kind), Some("block")) if kind != PermissionKind::Camera => {
                        store.block_by_default(kind)
                    }
                    (Some(kind), Some("ask")) if kind != PermissionKind::Camera => {}
                    _ => issues.push(format!("Ignoring invalid permission default {key}")),
                }
            }
        } else {
            issues.push("[permission_defaults] must be a TOML table".to_owned());
        }
    }
    let Some(item) = document.get("permissions") else {
        return store;
    };
    let Some(sites) = item.as_table() else {
        issues.push("[permissions] must be a TOML table".to_owned());
        return store;
    };
    for (origin, item) in sites {
        let Some(normalized) = PermissionStore::origin(origin) else {
            issues.push(format!("Ignoring invalid permission origin {origin:?}"));
            continue;
        };
        let Some(values) = item.as_table() else {
            issues.push(format!("[permissions.{origin:?}] must be a TOML table"));
            continue;
        };
        for (name, value) in values {
            if name == AUTOPLAY_KEY {
                match value.as_str().and_then(AutoplayPolicy::from_key) {
                    Some(policy) => store.set_autoplay(&normalized, Some(policy)),
                    None => issues.push(format!(
                        "[permissions.{origin:?}].autoplay must be allow, block-audio or block"
                    )),
                }
                continue;
            }
            let Some(kind) = PermissionKind::from_key(name) else {
                issues.push(format!("Ignoring unknown permission {name:?} for {origin}"));
                continue;
            };
            match value.as_str().and_then(PermissionState::from_key) {
                Some(PermissionState::Ask) => {}
                Some(state) => store.set(&normalized, kind, state),
                None => issues.push(format!(
                    "[permissions.{origin:?}].{name} must be allow, block or ask"
                )),
            }
        }
    }
    store
}

fn string_value(
    document: &DocumentMut,
    section: &str,
    key: &str,
    issues: &mut Vec<String>,
) -> Option<String> {
    let section_item = document.get(section)?;
    let Some(table) = section_item.as_table() else {
        issues.push(format!("[{section}] must be a TOML table"));
        return None;
    };
    let item = table.get(key)?;
    match item.as_str() {
        Some(value) => Some(value.to_owned()),
        None => {
            issues.push(format!("[{section}].{key} must be a string"));
            None
        }
    }
}

fn scalar_item<'a>(
    document: &'a DocumentMut,
    section: &str,
    key: &str,
    issues: &mut Vec<String>,
) -> Option<&'a Item> {
    let section_item = document.get(section)?;
    let Some(table) = section_item.as_table() else {
        issues.push(format!("[{section}] must be a TOML table"));
        return None;
    };
    table.get(key)
}

fn bool_value(
    document: &DocumentMut,
    section: &str,
    key: &str,
    issues: &mut Vec<String>,
) -> Option<bool> {
    let item = scalar_item(document, section, key, issues)?;
    match item.as_bool() {
        Some(value) => Some(value),
        None => {
            issues.push(format!("[{section}].{key} must be a boolean"));
            None
        }
    }
}

fn integer_value(
    document: &DocumentMut,
    section: &str,
    key: &str,
    issues: &mut Vec<String>,
) -> Option<i64> {
    let item = scalar_item(document, section, key, issues)?;
    match item.as_integer() {
        Some(value) => Some(value),
        None => {
            issues.push(format!("[{section}].{key} must be an integer"));
            None
        }
    }
}
