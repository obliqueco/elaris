// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Layout, Source, read_limited};

impl Source {
    pub(crate) fn chromium_data(self) -> Option<PathBuf> {
        if cfg!(windows) {
            return super::windows::chromium_data(self);
        }
        let (mac, linux) = match self.layout() {
            Layout::Chromium(mac, linux) => (mac, linux),
            Layout::Arc => ("Arc/User Data", "arc"),
            Layout::Dia => ("Dia/User Data", "dia"),
            Layout::Firefox(..) | Layout::Ardia | Layout::Safari => return None,
        };
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(support_dir(&home).join(if cfg!(target_os = "macos") {
            mac
        } else {
            linux
        }))
    }

    pub(crate) fn firefox_profile(self) -> Option<PathBuf> {
        let Layout::Firefox(mac_dir, linux_dir, config_dir) = self.layout() else {
            return None;
        };
        let profile = |root: &Path| last_profile(root, |_| true, FIREFOX_FILES);
        if cfg!(windows) {
            return super::windows::firefox_roots(self)
                .filter_map(|root| profile(&root))
                .max()
                .map(|(_, path)| path);
        }
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let support = support_dir(&home);
        let legacy = home.join(linux_dir);
        let selected = if cfg!(target_os = "macos") {
            profile(&support.join(mac_dir).join("Profiles"))
        } else if cfg!(target_os = "linux") {
            let config = if support.is_absolute() {
                support
            } else {
                home.join(".config")
            };
            // These browsers keep using the legacy directory when present. Skip empty roots.
            let native = profile(&legacy).or_else(|| profile(&config.join(config_dir?)));
            if self == Self::Zen {
                // Compare the most recent profiles of the native and Flatpak installations.
                let flatpak = home.join(".var/app/app.zen_browser.zen");
                let packaged = profile(&flatpak.join(".zen"))
                    .or_else(|| profile(&flatpak.join("config/zen")))
                    .or_else(|| profile(&flatpak.join("zen")));
                native
                    .max(packaged)
                    .or_else(|| profile(&home.join(".var/app/io.github.zen_browser.zen/.zen")))
            } else {
                native
            }
        } else {
            profile(&legacy)
        };
        selected.map(|(_, path)| path)
    }
}

const FIREFOX_FILES: &[&str] = &[
    "places.sqlite",
    "zen-sessions.jsonlz4",
    "sessionstore.jsonlz4",
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore-backups/recovery.baklz4",
    "sessionstore-backups/previous.jsonlz4",
];

pub(crate) fn profile_dirs(root: &Path, firefox: bool) -> Vec<(String, String, PathBuf)> {
    let names = if firefox {
        firefox_names(root)
    } else {
        Vec::new()
    };
    let state: serde_json::Value = if firefox {
        serde_json::Value::Null
    } else {
        read_limited(&root.join("Local State"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    };
    let info = &state["profile"]["info_cache"];
    let order = state["profile"]["profiles_order"].as_array();
    let files = if firefox {
        FIREFOX_FILES
    } else {
        CHROMIUM_FILES
    };
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let Ok(key) = entry.file_name().into_string() else {
            continue;
        };
        if !entry.file_type().is_ok_and(|kind| kind.is_dir())
            || !firefox && !chromium_name(&key) && info.get(&key).is_none()
            || matches!(key.as_str(), "Guest Profile" | "System Profile")
            || info[&key]["is_ephemeral"] == true
            || !files.iter().any(|file| entry.path().join(file).exists())
        {
            continue;
        }
        let name = if firefox {
            names
                .iter()
                .find(|(dir, _)| dir == &key)
                .map(|(_, name)| name.as_str())
                .unwrap_or_else(|| key.split_once('.').map_or(&*key, |(_, name)| name))
        } else {
            info[&key]["name"].as_str().unwrap_or(&key)
        }
        .to_owned();
        dirs.push((key, name, entry.path()));
    }
    dirs.sort_by_cached_key(|(key, _, _)| {
        (
            order
                .and_then(|order| order.iter().position(|id| id == key))
                .or_else(|| names.iter().position(|(dir, _)| dir == key))
                .unwrap_or(usize::MAX),
            key.clone(),
        )
    });
    if !firefox && dirs.is_empty() && files.iter().any(|file| root.join(file).exists()) {
        dirs.push(("Default".into(), "Default".into(), root.to_owned()));
    }
    dirs
}

fn firefox_names(root: &Path) -> Vec<(String, String)> {
    let parent = if root.ends_with("Profiles") {
        root.parent().unwrap_or(root)
    } else {
        root
    };
    let Ok(bytes) = read_limited(&parent.join("profiles.ini")) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for section in String::from_utf8_lossy(&bytes).split("[Profile").skip(1) {
        let mut name = None;
        let mut path = None;
        for line in section
            .lines()
            .skip(1)
            .map(str::trim)
            .take_while(|s| !s.starts_with('['))
        {
            if let Some(value) = line.strip_prefix("Name=") {
                name = Some(value);
            }
            if let Some(value) = line.strip_prefix("Path=") {
                path = Some(parent.join(value));
            }
        }
        if let (Some(name), Some(path)) = (name, path)
            && path.parent() == Some(root)
            && let Some(key) = path.file_name().and_then(|s| s.to_str())
        {
            names.push((key.to_owned(), name.to_owned()));
        }
    }
    names
}

pub(super) fn has_chromium_data(data: &Path) -> bool {
    !profile_dirs(data, false).is_empty()
}

/// Where Ardia keeps its data, which on Linux is under another name.
pub(crate) fn ardia_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        return support_dir(home).join("com.ardia.browser");
    }
    std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
        .join("ardia-gpui")
}

/// Where browsers keep their data: Application Support on macOS, the XDG config home on Linux.
pub(crate) fn support_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
    }
}

pub(crate) fn chromium_file(data: &Path, file: &str) -> Option<PathBuf> {
    existing(chromium_profile(data)?.join(file))
}

const CHROMIUM_FILES: &[&str] = &[
    "Bookmarks",
    "AccountBookmarks",
    "History",
    "Sessions",
    "Current Session",
    "Last Session",
    "tabs.db",
];

fn chromium_name(name: &str) -> bool {
    name == "Default" || name.starts_with("Profile ") && !name.contains(['/', '\\'])
}

pub(crate) fn chromium_profile(data: &Path) -> Option<PathBuf> {
    if let Ok(bytes) = read_limited(&data.join("Local State"))
        && let Ok(state) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && let Some(name) = state.pointer("/profile/last_used").and_then(|v| v.as_str())
        && chromium_name(name)
        && data.join(name).is_dir()
    {
        return Some(data.join(name));
    }
    last_profile(data, chromium_name, CHROMIUM_FILES)
        .map(|(_, path)| path)
        .or_else(|| data.is_dir().then(|| data.to_owned()))
}

fn last_profile(
    dir: &Path,
    keep: impl Fn(&str) -> bool,
    files: &[&str],
) -> Option<(SystemTime, PathBuf)> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|entry| keep(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| {
            let path = entry.path();
            let modified = files
                .iter()
                .filter_map(|file| path.join(file).metadata().ok()?.modified().ok())
                .max()?;
            Some((modified, path))
        })
        .max()
}

pub(super) fn existing(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}
