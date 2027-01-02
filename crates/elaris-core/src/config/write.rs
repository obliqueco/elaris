// SPDX-License-Identifier: GPL-3.0-only

//! Saves single settings and site permissions without losing comments, then replaces the file atomically.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::address::{CustomSearchEngine, SearchEngine};
use crate::keybindings::KeyBindings;
use crate::permissions::{AutoplayPolicy, PermissionKind, PermissionState, PermissionStore};
use crate::settings::{
    BookmarksBar, DownloadDirectory, MAX_CUSTOM_CONTENT_BLOCKER_FILTERS_BYTES, SettingsChange,
    StartupMode, ToolbarArea, ToolbarItem,
};
use crate::shared_settings::SharedSettings;

use super::{AUTOPLAY_KEY, DEFAULT_CONFIG, SHARING_GROUPS, SHARING_TABLE, editable_document};

/// Why a change was not saved.
#[derive(Debug)]
pub enum WriteError {
    /// The file could not be read or replaced. The same change may be saved later.
    File(String),
    /// The change is valid, but the file holds something else where it belongs. It may be saved once
    /// the user corrects the file. Other changes can still be saved.
    Structure(String),
    /// The change is invalid or has no place in the file.
    Refused(String),
}

impl WriteError {
    pub fn into_message(self) -> String {
        match self {
            Self::File(error) | Self::Structure(error) | Self::Refused(error) => error,
        }
    }

    fn not_a_table(name: &str) -> Self {
        Self::Structure(format!("{name} must be a TOML table"))
    }
}

impl From<String> for WriteError {
    fn from(error: String) -> Self {
        Self::Refused(error)
    }
}

/// One change to the configuration file.
#[derive(Clone, Debug)]
pub enum ConfigChange {
    Setting(SettingsChange),
    /// The session now holds the starting Space chosen for this profile.
    RetireDefaultProfile(crate::context::ProfileId),
    /// A site's decision for one permission. [`PermissionState::Ask`] removes it.
    Permission(String, PermissionKind, PermissionState),
    /// A site's autoplay exception. `None` removes it.
    Autoplay(String, Option<AutoplayPolicy>),
}

impl ConfigChange {
    /// Whether saving this change makes saving the older one pointless.
    pub fn replaces(&self, older: &Self) -> bool {
        match (self, older) {
            (Self::Setting(new), Self::Setting(old)) => new.replaces(old),
            (Self::Permission(site, kind, _), Self::Permission(old_site, old_kind, _)) => {
                site == old_site && kind == old_kind
            }
            (Self::Autoplay(site, _), Self::Autoplay(old_site, _)) => site == old_site,
            _ => false,
        }
    }

    /// Never fails with [`WriteError::File`]. A refused change leaves the document alone.
    fn apply(&self, document: &mut DocumentMut) -> Result<(), WriteError> {
        match self {
            Self::Setting(change) => set_setting(document, change),
            Self::RetireDefaultProfile(profile) => {
                if let Some(profiles) = document
                    .get_mut("profiles")
                    .and_then(Item::as_table_like_mut)
                    && profiles
                        .get("default")
                        .and_then(Item::as_integer)
                        .and_then(|id| u64::try_from(id).ok())
                        == Some(profile.raw())
                {
                    profiles.remove("default");
                    if profiles.is_empty() {
                        document.remove("profiles");
                    }
                }
                Ok(())
            }
            Self::Permission(origin, kind, state) => {
                let value = (*state != PermissionState::Ask).then(|| state.key());
                set_site(document, origin, kind.key(), value)
            }
            Self::Autoplay(origin, policy) => {
                let value = policy.map(AutoplayPolicy::key);
                set_site(document, origin, AUTOPLAY_KEY, value)
            }
        }
    }
}

/// Saves `changes` in order, writing the file at most once and keeping its comments, formatting and
/// unrelated keys. A missing file is created with the defaults once it takes a change. Returns how
/// each change went, or [`WriteError::File`] when none was saved.
pub fn write_changes(
    path: &Path,
    changes: &[ConfigChange],
) -> Result<Vec<Result<(), WriteError>>, WriteError> {
    let (source, mut document) = read_document(path)?;
    let before = document.to_string();
    let written: Vec<_> = changes
        .iter()
        .map(|change| change.apply(&mut document))
        .collect();
    let after = document.to_string();
    if after != before || (source.original.is_none() && written.iter().any(Result::is_ok)) {
        source.save(&after)?;
    }
    Ok(written)
}

/// A filter editor or Undo may have been open while the file changed. Compare and
/// edit the same document, preserving unrelated settings and their formatting.
pub fn replace_custom_filters(
    path: &Path,
    expected: &str,
    filters: String,
) -> Result<(), WriteError> {
    let (source, mut document) = read_document(path)?;
    let current = document
        .get("content_blocking")
        .and_then(|section| section.get("custom_filters"))
        .map_or(Some(""), Item::as_str);
    if current != Some(expected) {
        return Err(WriteError::Refused(
            "Custom filters changed on disk. Reload the configuration and try again.".into(),
        ));
    }
    set_setting(
        &mut document,
        &SettingsChange::ContentBlockingCustomFilters(filters),
    )?;
    source.save(&document.to_string())
}

/// Replaces the shared settings file with `shared`, unless it can't be read. It takes the same keys
/// as `config.toml`.
pub fn save_shared(path: &Path, shared: &SharedSettings) -> Result<(), WriteError> {
    let (source, _) = read_document(path)?;
    let mut document = editable_document("# Settings shared by all Spaces\n")?;
    let groups: toml_edit::Array = shared.groups().iter().map(|group| group.key()).collect();
    let mut sharing = Table::new();
    sharing.insert(SHARING_GROUPS, Item::Value(groups.into()));
    document.insert(SHARING_TABLE, Item::Table(sharing));
    for change in shared.changes() {
        set_setting(&mut document, &change)?;
    }
    source.save(&document.to_string())
}

/// Applies `changes` to a document that is only read. A table one belongs in replaces whatever else
/// the document holds there, which never loads as anything.
pub(super) fn overlay(document: &mut DocumentMut, changes: &[ConfigChange]) {
    document.as_table_mut().retain(|_, item| item.is_table());
    if let Some(search) = document.get_mut("search").and_then(Item::as_table_mut) {
        for key in ["keywords", "engines"] {
            if search.get(key).is_some_and(|item| !item.is_table()) {
                search.remove(key);
            }
        }
    }
    if let Some(sites) = document.get_mut("permissions").and_then(Item::as_table_mut) {
        sites.retain(|_, item| item.is_table());
    }
    for change in changes {
        // Only a refused change still fails here, and the file will not take it either.
        let _ = change.apply(document);
    }
}

pub enum ResetScope {
    All,
    KeepGlobalPrivacyControl,
}

/// Restores preferences to their defaults, keeping the user's permissions, custom search
/// providers and custom content filters, which are data rather than preferences.
pub fn reset_settings(path: &Path, scope: ResetScope) -> Result<(), WriteError> {
    let mut document = editable_document(DEFAULT_CONFIG)?;
    let (source, previous) = read_document(path)?;
    if source.original.is_some() {
        if matches!(scope, ResetScope::KeepGlobalPrivacyControl)
            && let Some(privacy) = previous.get("privacy")
        {
            let table = privacy
                .as_table()
                .ok_or_else(|| WriteError::not_a_table("[privacy]"))?;
            if let Some(choice) = table.get("global_privacy_control") {
                document["privacy"]["global_privacy_control"] = choice.clone();
            }
        }
        if let Some(permissions) = previous.get("permissions") {
            document["permissions"] = permissions.clone();
        }
        // A pending starting Space belongs to the session, even before its first successful save.
        if let Some(profile) = previous
            .get("profiles")
            .and_then(|profiles| profiles.get("default"))
            .and_then(Item::as_integer)
            .filter(|id| *id > 0)
        {
            set(&mut document, "profiles", "default", Value::from(profile))?;
        }
        if let Some(engines) = previous
            .get("search")
            .and_then(|search| search.get("engines"))
            && let Some(search) = document["search"].as_table_mut()
        {
            search.insert("engines", engines.clone());
        }
        if let Some(filters) = previous
            .get("content_blocking")
            .and_then(|blocking| blocking.get("custom_filters"))
        {
            if document.get("content_blocking").is_none() {
                document["content_blocking"] = Item::Table(Table::new());
            }
            if let Some(blocking) = document["content_blocking"].as_table_mut() {
                blocking.insert("custom_filters", filters.clone());
            }
        }
    }
    source.save(&document.to_string())
}

struct Source<'a> {
    path: &'a Path,
    // Parsing can migrate the document or normalize line endings.
    original: Option<String>,
}

fn read_document(path: &Path) -> Result<(Source<'_>, DocumentMut), WriteError> {
    let original = match fs::read_to_string(path) {
        Ok(contents) => Some(contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(WriteError::File(format!(
                "cannot read configuration: {error}"
            )));
        }
    };
    let document = editable_document(original.as_deref().unwrap_or(DEFAULT_CONFIG))
        .map_err(WriteError::File)?;
    Ok((Source { path, original }, document))
}

impl Source<'_> {
    fn save(self, contents: &str) -> Result<(), WriteError> {
        write_atomic(self.path, self.original.as_deref(), contents).map_err(|error| {
            WriteError::File(format!(
                "cannot save configuration {}: {error}",
                crate::paths::display_path(self.path)
            ))
        })
    }
}

/// The table at `key`, created if missing. `name` is how the file writes its header.
fn table_at<'a>(parent: &'a mut Table, key: &str, name: &str) -> Result<&'a mut Table, WriteError> {
    parent
        .entry(key)
        .or_insert(Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| WriteError::not_a_table(name))
}

/// Changes `key` for `origin` in every table the file loads as that site, however it spells the
/// origin, so no other spelling keeps an older value. An entry that is not a table stays as it is
/// and fails the change, but only once every other spelling has it.
fn set_site(
    document: &mut DocumentMut,
    origin: &str,
    key: &str,
    value: Option<&str>,
) -> Result<(), WriteError> {
    let origin = PermissionStore::origin(origin)
        .ok_or_else(|| "website permissions require an HTTP or HTTPS origin".to_owned())?;
    let sites = table_at(document.as_table_mut(), "permissions", "[permissions]")?;
    if value.is_some() && sites.get(&origin).is_none() {
        sites.insert(&origin, Item::Table(Table::new()));
    }
    let spellings: Vec<String> = sites
        .iter()
        .map(|(spelling, _)| spelling)
        .filter(|spelling| PermissionStore::origin(spelling).as_ref() == Some(&origin))
        .map(str::to_owned)
        .collect();
    let mut malformed = None;
    for spelling in spellings {
        let Some(site) = sites.get_mut(&spelling).and_then(Item::as_table_mut) else {
            malformed.get_or_insert(spelling);
            continue;
        };
        match value {
            Some(value) if spelling == origin => {
                site.insert(key, Value::from(value).into());
            }
            _ => {
                site.remove(key);
            }
        }
        if site.is_empty() {
            sites.remove(&spelling);
        }
    }
    if sites.is_empty() {
        document.as_table_mut().remove("permissions");
    }
    match malformed {
        Some(spelling) => Err(WriteError::not_a_table(&format!(
            "[permissions.{spelling:?}]"
        ))),
        None => Ok(()),
    }
}

/// Updates one known setting while preserving unrelated keys, comments and formatting.
fn set_setting(document: &mut DocumentMut, change: &SettingsChange) -> Result<(), WriteError> {
    if let SettingsChange::SiteForceDark(host, choice) = change {
        let candidate = format!("https://{host}");
        if PermissionStore::host(&candidate).as_deref() != Some(host.as_str()) {
            return Err(WriteError::Refused(
                "invalid site force-dark host".to_owned(),
            ));
        }
        if let Some(key) = choice.key() {
            return set(document, "site_force_dark", host, Value::from(key));
        }
        let Some(item) = document.get_mut("site_force_dark") else {
            return Ok(());
        };
        let table = item
            .as_table_mut()
            .ok_or_else(|| WriteError::not_a_table("[site_force_dark]"))?;
        table.remove(host);
        if table.is_empty() {
            document.as_table_mut().remove("site_force_dark");
        }
        return Ok(());
    }
    if let SettingsChange::SiteZoom(origin, zoom) = change {
        if PermissionStore::origin(origin).as_deref() != Some(origin.as_str())
            || zoom.is_some_and(|zoom| !(30..=500).contains(&zoom))
        {
            return Err(WriteError::Refused("invalid site zoom entry".to_owned()));
        }
        if let Some(zoom) = zoom {
            return set(document, "site_zoom", origin, Value::from(i64::from(*zoom)));
        }
        let Some(item) = document.get_mut("site_zoom") else {
            return Ok(());
        };
        let table = item
            .as_table_mut()
            .ok_or_else(|| WriteError::not_a_table("[site_zoom]"))?;
        table.remove(origin);
        return Ok(());
    }
    if let SettingsChange::SearchEngines(engines) = change {
        return set_search_engines(document, engines);
    }
    if let SettingsChange::SearchKeyword(engine, keyword) = change {
        return set_search_keyword(document, engine, keyword.as_deref());
    }
    if let SettingsChange::KeyBindings(bindings) = change {
        return set_keybindings(document, bindings);
    }
    if let SettingsChange::AutomaticUpdate { checks, enabled } = change {
        let key = if *checks {
            "automatic_checks"
        } else {
            "automatic_downloads"
        };
        return set(document, "updates", key, Value::from(*enabled));
    }
    if let SettingsChange::ConfirmQuit(enabled) = change {
        return set(document, "general", "confirm_quit", Value::from(*enabled));
    }
    if let SettingsChange::GlobalPrivacyControl(enabled) = change {
        return set(
            document,
            "privacy",
            "global_privacy_control",
            Value::from(*enabled),
        );
    }
    if let SettingsChange::ClearOnQuit(kinds) = change {
        let kinds: toml_edit::Array = kinds.iter().map(|kind| kind.key()).collect();
        return set(document, "privacy", "clear_on_quit", Value::Array(kinds));
    }
    if let SettingsChange::PinnedExtensions(pinned) = change {
        let pins: toml_edit::Array = pinned
            .iter()
            .map(|pin| {
                let mut entry = toml_edit::InlineTable::new();
                entry.insert("id", Value::from(pin.id.as_str()));
                entry.insert("name", Value::from(pin.name.as_str()));
                if pin.address_bar {
                    entry.insert("location", Value::from("address-bar"));
                }
                Value::InlineTable(entry)
            })
            .collect();
        return set(document, "extensions", "pinned", Value::Array(pins));
    }
    if let SettingsChange::ExtensionAccess(access) = change {
        let mut grants = toml_edit::Array::new();
        for grant in access.grants() {
            let mut entry = toml_edit::InlineTable::new();
            entry.insert("id", Value::from(grant.extension.as_str()));
            for (key, id) in [("profile", grant.profile), ("container", grant.container)] {
                let id = i64::try_from(id).map_err(|_| format!("{key} is too large to save"))?;
                entry.insert(key, Value::from(id));
            }
            grants.push(Value::InlineTable(entry));
        }
        return set(document, "extensions", "works_in", Value::Array(grants));
    }
    if let SettingsChange::LinkRoutes(routes) = change {
        let mut entries = toml_edit::Array::new();
        for (host, space) in routes {
            let mut rule = toml_edit::InlineTable::new();
            rule.insert("host", Value::from(host.as_str()));
            rule.insert("space", Value::from(space.as_str()));
            entries.push(rule);
        }
        return set(document, "tabs", "link_routes", Value::Array(entries));
    }
    if let SettingsChange::KeepAwakeSites(sites) = change {
        let sites: toml_edit::Array = sites.iter().map(String::as_str).collect();
        if let Some(table) = document.get_mut("performance").and_then(Item::as_table_mut) {
            table.remove("keep_awake");
        }
        return set(
            document,
            "performance",
            "never_hibernate",
            Value::Array(sites),
        );
    }
    if let SettingsChange::Toolbar(toolbar) | SettingsChange::HorizontalToolbar(toolbar) = change {
        let section = if matches!(change, SettingsChange::HorizontalToolbar(_)) {
            "horizontal_toolbar"
        } else {
            "toolbar"
        };
        for (key, area) in [("start", ToolbarArea::Start), ("end", ToolbarArea::End)] {
            let keys = toolbar
                .area(area)
                .iter()
                .copied()
                .map(ToolbarItem::config_key);
            // An unchanged list stays as written, comments and all.
            let unchanged = document
                .get(section)
                .and_then(|table| table.get(key))
                .and_then(Item::as_array)
                .is_some_and(|saved| {
                    saved.len() == keys.len()
                        && saved
                            .iter()
                            .zip(keys.clone())
                            .all(|(old, key)| old.as_str() == Some(key))
                });
            if !unchanged {
                set(document, section, key, Value::Array(keys.collect()))?;
            }
        }
        return Ok(());
    }
    if let SettingsChange::ShieldsAdSources(sources) = change {
        let keys = sources.iter().map(|source| source.config_key()).collect();
        return set(
            document,
            "content_blocking",
            "ad_sources",
            Value::Array(keys),
        );
    }
    if let SettingsChange::ShieldsExceptions(sites) = change {
        let hosts = sites
            .iter()
            .map(String::as_str)
            .collect::<toml_edit::Array>();
        return set(
            document,
            "content_blocking",
            "disabled_sites",
            Value::Array(hosts),
        );
    }
    if let SettingsChange::ContentBlockingCustomFilters(filters) = change {
        if filters.len() > MAX_CUSTOM_CONTENT_BLOCKER_FILTERS_BYTES {
            return Err(WriteError::Refused(
                "custom content filters must not exceed 4 MiB".to_owned(),
            ));
        }
        return set(
            document,
            "content_blocking",
            "custom_filters",
            Value::from(filters.as_str()),
        );
    }
    let (section, key, value) = match change {
        SettingsChange::AutomaticUpdate { .. }
        | SettingsChange::ConfirmQuit(_)
        | SettingsChange::GlobalPrivacyControl(_)
        | SettingsChange::ClearOnQuit(_)
        | SettingsChange::KeepAwakeSites(_)
        | SettingsChange::LinkRoutes(_)
        | SettingsChange::PinnedExtensions(_)
        | SettingsChange::ExtensionAccess(_)
        | SettingsChange::Toolbar(_)
        | SettingsChange::HorizontalToolbar(_)
        | SettingsChange::ContentBlockingCustomFilters(_)
        | SettingsChange::ShieldsAdSources(_)
        | SettingsChange::ShieldsExceptions(_)
        | SettingsChange::SearchEngines(_)
        | SettingsChange::SearchKeyword(..)
        | SettingsChange::SiteZoom(..)
        | SettingsChange::SiteForceDark(..)
        | SettingsChange::KeyBindings(_) => unreachable!("lists and tables are saved above"),
        SettingsChange::ExtensionWarningAcknowledged => {
            return set(
                document,
                "extensions",
                "install_warning_acknowledged",
                Value::from(true),
            );
        }
        SettingsChange::PageZoom(value) => ("pages", "zoom", value.to_string()),
        SettingsChange::Autoplay(value) => ("pages", "autoplay", value.key().to_owned()),
        SettingsChange::TabLayout(value) => {
            ("appearance", "tab_layout", value.config_key().to_owned())
        }
        SettingsChange::AddressBar(value) => {
            ("appearance", "address_bar", value.config_key().to_owned())
        }
        SettingsChange::CompactTabs(value) => ("appearance", "compact_tabs", value.to_string()),
        SettingsChange::Font(value) => ("appearance", "font", value.clone()),
        SettingsChange::CollapsedToolbar(value) => {
            ("appearance", "collapsed_toolbar", value.to_string())
        }
        SettingsChange::ShowTabStripWhenEmpty(value) => {
            ("appearance", "show_tab_strip_when_empty", value.to_string())
        }
        SettingsChange::BookmarksBar(mode) => {
            let value = match mode {
                BookmarksBar::Hidden => Value::from(false),
                BookmarksBar::Always => Value::from(true),
                BookmarksBar::NewTab => Value::from("new_tab"),
            };
            return set(document, "appearance", "bookmarks_bar", value);
        }
        SettingsChange::HorizontalFullPinnedTabs(value) => (
            "appearance",
            "horizontal_full_pinned_tabs",
            value.to_string(),
        ),
        SettingsChange::PinnedTabsGrid(value) => {
            ("appearance", "pinned_tabs_grid", value.to_string())
        }
        SettingsChange::HorizontalConnectedTabs(value) => {
            ("appearance", "horizontal_connected_tabs", value.to_string())
        }
        SettingsChange::CloseWindowWithLastTab(value) => (
            "appearance",
            "close_window_with_last_tab",
            value.to_string(),
        ),
        SettingsChange::SidebarSide(value) => {
            ("appearance", "sidebar_side", value.config_key().to_owned())
        }
        SettingsChange::NewTabPosition(value) => (
            "appearance",
            "new_tab_position",
            value.config_key().to_owned(),
        ),
        SettingsChange::NewTabOpens(value) => {
            ("appearance", "new_tab_opens", value.config_key().to_owned())
        }
        SettingsChange::PinnedClose(value) => {
            ("pinned_tabs", "close", value.config_key().to_owned())
        }
        SettingsChange::PinnedRestoreHome(value) => {
            ("pinned_tabs", "restore_pinned_page", value.to_string())
        }
        SettingsChange::ConfirmFolderDelete(value) => {
            ("general", "confirm_folder_delete", value.to_string())
        }
        SettingsChange::ShowSpaceName(value) => {
            ("appearance", "show_space_name", value.to_string())
        }
        SettingsChange::ArchiveHours(hours) => ("tabs", "archive_hours", hours.to_string()),
        SettingsChange::SwitchToLinkTabs(value) => {
            ("tabs", "switch_to_link_tabs", value.to_string())
        }
        SettingsChange::PeekClick(value) => ("tabs", "peek_click", value.config_key().into()),
        SettingsChange::PinnedOtherSitesInNewTab(value) => {
            ("pinned_tabs", "other_sites_in_new_tab", value.to_string())
        }
        SettingsChange::SeparateFavourites(value) => {
            ("pinned_tabs", "separate_favourites", value.to_string())
        }
        SettingsChange::SidebarWidth(value) => ("appearance", "sidebar_width", value.to_string()),
        SettingsChange::ShowFeedbackBar(value) => {
            ("appearance", "show_feedback_bar", value.to_string())
        }
        SettingsChange::SidebarCollapsed(value) => {
            ("appearance", "sidebar_collapsed", value.to_string())
        }
        SettingsChange::PageStyle(value) => {
            ("appearance", "page_style", value.config_key().to_owned())
        }
        SettingsChange::CompactToolbarStyle(value) => (
            "appearance",
            "compact_toolbar_style",
            value.config_key().to_owned(),
        ),
        SettingsChange::WindowDecorations(value) => {
            ("linux", "decorations", value.config_key().to_owned())
        }
        SettingsChange::RuneCompositor(value) => ("linux", "rune_compositor", value.to_string()),
        SettingsChange::ShowDockTag(value) => ("macos", "show_dock_tag", value.to_string()),
        SettingsChange::SplitAllTitles(value) => ("split_view", "all_titles", value.to_string()),
        SettingsChange::SplitViewLimit(value) => {
            ("split_view", "max_panes", (*value).clamp(2, 64).to_string())
        }
        SettingsChange::SearchEngine(key) => ("search", "engine", key.clone()),
        SettingsChange::SuggestCopiedLinks(value) => {
            ("search", "suggest_copied_links", value.to_string())
        }
        SettingsChange::DownloadDirectory(value) => (
            "downloads",
            "directory",
            match value {
                DownloadDirectory::Default => "default".to_owned(),
                DownloadDirectory::Custom(path) => path
                    .to_str()
                    .ok_or_else(|| "download path is not valid UTF-8".to_owned())?
                    .to_owned(),
            },
        ),
        SettingsChange::AskDownloadLocation(value) => {
            ("downloads", "ask_where_to_save", value.to_string())
        }
        SettingsChange::HideIdleDownloadsButton(value) => {
            ("downloads", "hide_idle_button", value.to_string())
        }
        SettingsChange::Startup(value) => (
            "startup",
            "mode",
            match value {
                StartupMode::RestoreSession => "restore".to_owned(),
                StartupMode::BlankWindow => "blank".to_owned(),
            },
        ),
        SettingsChange::GlassEnabled(value) => ("appearance", "glass", value.to_string()),
        SettingsChange::GlassStyle(value) => {
            ("appearance", "glass_style", value.config_key().to_owned())
        }
        SettingsChange::TintOpacity(value) => ("appearance", "tint_opacity", value.to_string()),
        SettingsChange::GrainEnabled(value) => ("appearance", "grain_enabled", value.to_string()),
        SettingsChange::Grain(value) => ("appearance", "grain", value.to_string()),
        SettingsChange::ForceDark(value) => ("pages", "force_dark", value.to_string()),
        SettingsChange::UiScale(value) => ("appearance", "ui_scale", value.to_string()),
        SettingsChange::ReduceMotion(value) => ("performance", "reduce_motion", value.to_string()),
        SettingsChange::Containers(value) => ("experimental", "containers", value.to_string()),
        SettingsChange::WebpageThemes(value) => {
            ("experimental", "webpage_themes", value.to_string())
        }
        SettingsChange::KeepSpareRenderer(value) => {
            ("performance", "keep_spare_renderer", value.to_string())
        }
        SettingsChange::MemorySaver(value) => {
            ("performance", "memory_saver", value.config_key().to_owned())
        }
        SettingsChange::ContentBlocking(value) => {
            ("content_blocking", "enabled", value.to_string())
        }
        SettingsChange::ShieldsAggressive(value) => {
            ("content_blocking", "aggressive", value.to_string())
        }
        SettingsChange::ContentBlockingList(list, value) => {
            ("content_blocking", list.config_key(), value.to_string())
        }
    };
    let new_value = if section == "content_blocking"
        || key == "glass"
        || key == "grain_enabled"
        || key == "reduce_motion"
        || key == "keep_spare_renderer"
        || key == "webpage_themes"
        || key == "containers"
        || key == "force_dark"
        || key == "sidebar_collapsed"
        || key == "show_feedback_bar"
        || key == "compact_tabs"
        || key == "collapsed_toolbar"
        || key == "ask_where_to_save"
        || key == "hide_idle_button"
        || key == "show_tab_strip_when_empty"
        || key == "horizontal_full_pinned_tabs"
        || key == "pinned_tabs_grid"
        || key == "horizontal_connected_tabs"
        || key == "close_window_with_last_tab"
        || key == "show_dock_tag"
        || key == "rune_compositor"
        || key == "all_titles"
        || key == "restore_pinned_page"
        || key == "other_sites_in_new_tab"
        || key == "separate_favourites"
        || key == "confirm_folder_delete"
        || key == "show_space_name"
        || key == "switch_to_link_tabs"
        || key == "suggest_copied_links"
    {
        Value::from(value == "true")
    } else if matches!(
        key,
        "tint_opacity"
            | "grain"
            | "max_panes"
            | "ui_scale"
            | "zoom"
            | "sidebar_width"
            | "archive_hours"
    ) {
        Value::from(
            value
                .parse::<i64>()
                .map_err(|_| format!("{key} must be a whole number"))?,
        )
    } else {
        Value::from(value)
    };
    set(document, section, key, new_value)
}

/// Rewrites `[search.engines]`, one `[search.engines.<key>]` table per provider.
fn set_search_engines(
    document: &mut DocumentMut,
    engines: &[CustomSearchEngine],
) -> Result<(), WriteError> {
    let search = table_at(document.as_table_mut(), "search", "[search]")?;
    if engines.is_empty() {
        search.remove("engines");
    } else {
        let table = emptied_table(search, "engines", "[search.engines]")?;
        // Only the providers' own headers show, not a bare [search.engines].
        table.set_implicit(true);
        for engine in engines {
            let mut entry = Table::new();
            entry.insert("name", Item::Value(Value::from(engine.name())));
            entry.insert("url", Item::Value(Value::from(engine.url())));
            if let Some(keyword) = engine.keyword() {
                entry.insert("keyword", Item::Value(Value::from(keyword)));
            }
            table.insert(engine.key(), Item::Table(entry));
        }
    }
    Ok(())
}

/// Saves one provider's keyword and leaves the rest of the file alone. A custom provider keeps it in
/// its own table; a built-in one in `[search.keywords]`, with `""` when it is off.
fn set_search_keyword(
    document: &mut DocumentMut,
    engine: &str,
    keyword: Option<&str>,
) -> Result<(), WriteError> {
    if SearchEngine::from_config_key(engine, &[]).is_some() {
        let search = table_at(document.as_table_mut(), "search", "[search]")?;
        let table = table_at(search, "keywords", "[search.keywords]")?;
        set_value(table, engine, Value::from(keyword.unwrap_or_default()));
        return Ok(());
    }
    let own = format!("[search.engines.{engine}]");
    let mut table = document.as_table_mut();
    for (key, name) in [
        ("search", "[search]"),
        ("engines", "[search.engines]"),
        (engine, own.as_str()),
    ] {
        table = table
            .get_mut(key)
            .ok_or_else(|| format!("{own} is no longer in the file"))?
            .as_table_mut()
            .ok_or_else(|| WriteError::not_a_table(name))?;
    }
    match keyword {
        Some(keyword) => set_value(table, "keyword", Value::from(keyword)),
        None => _ = table.remove("keyword"),
    }
    Ok(())
}

/// Rewrites `[keybindings]`: one chord as a string, several as a list, none as `""`.
fn set_keybindings(document: &mut DocumentMut, bindings: &KeyBindings) -> Result<(), WriteError> {
    if bindings.is_empty() {
        document.as_table_mut().remove("keybindings");
    } else {
        let table = emptied_table(document.as_table_mut(), "keybindings", "[keybindings]")?;
        for (action, chords) in bindings {
            let value = match chords.as_slice() {
                [] => Value::from(""),
                [chord] => Value::from(chord.to_string()),
                chords => Value::Array(chords.iter().map(ToString::to_string).collect()),
            };
            table.insert(action, Item::Value(value));
        }
    }
    Ok(())
}

/// The table at `key`, created if missing and emptied if not, so its header comment survives.
fn emptied_table<'a>(
    parent: &'a mut Table,
    key: &str,
    name: &str,
) -> Result<&'a mut Table, WriteError> {
    let table = table_at(parent, key, name)?;
    table.clear();
    Ok(table)
}

/// Sets one value, keeping the comments and spacing around the one it replaces.
fn set_value(table: &mut Table, key: &str, mut new_value: Value) {
    if let Some(item) = table.get_mut(key) {
        if let Some(old_value) = item.as_value() {
            *new_value.decor_mut() = old_value.decor().clone();
        }
        *item = Item::Value(new_value);
    } else {
        table.insert(key, Item::Value(new_value));
    }
}

pub(super) fn write_atomic(path: &Path, original: Option<&str>, contents: &str) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(contents.as_bytes())?;
    file.as_file().sync_all()?;
    #[cfg(test)]
    super::tests::before_commit(path);
    if let Some(original) = original {
        // Two Elaris writers must not both verify the old contents before either renames.
        static REPLACE: Mutex<()> = Mutex::new(());
        let _guard = REPLACE.lock().unwrap_or_else(PoisonError::into_inner);
        if fs::read_to_string(path)? != original {
            return Err(io::Error::other(
                "configuration changed on disk. Reload and try again.",
            ));
        }
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    if let Ok(directory) = File::open(parent) {
        let _ = directory.sync_all();
    }
    Ok(())
}

/// Sets `key` in `section`, keeping the old value's comments and spacing.
fn set(
    document: &mut DocumentMut,
    section: &str,
    key: &str,
    new_value: Value,
) -> Result<(), WriteError> {
    let table = table_at(document.as_table_mut(), section, &format!("[{section}]"))?;
    set_value(table, key, new_value);
    Ok(())
}
