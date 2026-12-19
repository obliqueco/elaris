// SPDX-License-Identifier: GPL-3.0-only

//! The browsers Elaris imports from, and where each keeps its bookmarks.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Error, Import, MAX_FILE_BYTES, arc, ardia, chromium, firefox, safari};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Arc,
    Dia,
    Ardia,
    Helium,
    Chrome,
    Safari,
    Firefox,
}

impl Source {
    pub const ALL: [Self; 7] = [
        Self::Arc,
        Self::Dia,
        Self::Ardia,
        Self::Helium,
        Self::Chrome,
        Self::Safari,
        Self::Firefox,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Arc => "Arc",
            Self::Dia => "Dia",
            Self::Ardia => "Ardia",
            Self::Helium => "Helium",
            Self::Chrome => "Chrome",
            Self::Safari => "Safari",
            Self::Firefox => "Firefox",
        }
    }

    /// Whether this browser's bookmarks are on this device.
    pub fn is_available(self) -> bool {
        self.find().is_some()
    }

    /// Reads this browser's bookmarks.
    pub fn load(self) -> Result<Import, Error> {
        let path = self.find().ok_or(Error::NotFound(self.label()))?;
        self.read(&path).map_err(|error| match error {
            // Reading failed on a file macOS may be hiding, not one that's broken.
            Error::Invalid(_) if !readable(&path) => Error::Denied(self.label()),
            other => other,
        })
    }

    fn read(self, path: &Path) -> Result<Import, Error> {
        match self {
            Self::Arc => arc::parse(&read_limited(path)?),
            Self::Safari => safari::parse(&read_limited(path)?),
            Self::Ardia => ardia::parse(&read_limited(path)?),
            Self::Firefox => firefox::read(path),
            Self::Dia | Self::Helium | Self::Chrome => {
                chromium::parse(&String::from_utf8_lossy(&read_limited(path)?))
            }
        }
    }

    /// The file holding the bookmarks, when it exists.
    fn find(self) -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let support = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"))
        };
        match self {
            Self::Arc => existing(support.join("Arc/StorableSidebar.json")),
            Self::Safari => {
                // Newer macOS keeps it in Safari's container. Both are hidden from apps without
                // Full Disk Access, so with Safari installed, offer the import and say why it fails.
                let plain = home.join("Library/Safari/Bookmarks.plist");
                let contained = home.join(
                    "Library/Containers/com.apple.Safari/Data/Library/Safari/Bookmarks.plist",
                );
                protected(plain.clone())
                    .or_else(|| protected(contained))
                    .or_else(|| {
                        Path::new("/Applications/Safari.app")
                            .is_dir()
                            .then_some(plain)
                    })
            }
            Self::Firefox => {
                let profiles = if cfg!(target_os = "macos") {
                    support.join("Firefox/Profiles")
                } else {
                    home.join(".mozilla/firefox")
                };
                newest(profile_files(&profiles, |_| true, "places.sqlite"))
            }
            Self::Chrome => chromium_file(&if cfg!(target_os = "macos") {
                support.join("Google/Chrome")
            } else {
                support.join("google-chrome")
            }),
            Self::Helium => chromium_file(&support.join(if cfg!(target_os = "macos") {
                "net.imput.helium"
            } else {
                "helium"
            })),
            Self::Dia => chromium_file(&support.join("Dia/User Data")),
            Self::Ardia => existing(support.join("com.ardia.browser/bookmarks-cache.json")),
        }
    }
}

/// The most recently used profile's bookmarks in a Chromium user data directory.
fn chromium_file(data: &Path) -> Option<PathBuf> {
    newest(profile_files(
        data,
        |name| name == "Default" || name.starts_with("Profile "),
        "Bookmarks",
    ))
}

/// `file` inside each subdirectory of `dir` whose name passes `keep`, where it exists.
fn profile_files(dir: &Path, keep: impl Fn(&str) -> bool, file: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| keep(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| existing(entry.path().join(file)))
        .collect()
}

fn existing(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

/// Like [`existing`], but a file macOS hides from apps without Full Disk Access still counts, so
/// importing can say what is wrong instead of claiming the browser is missing.
fn protected(path: PathBuf) -> Option<PathBuf> {
    match fs::metadata(&path) {
        Ok(meta) => meta.is_file().then_some(path),
        Err(error) => (error.kind() == io::ErrorKind::PermissionDenied).then_some(path),
    }
}

fn newest(paths: Vec<PathBuf>) -> Option<PathBuf> {
    paths.into_iter().max_by_key(|path| {
        fs::metadata(path)
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    })
}

fn readable(path: &Path) -> bool {
    fs::File::open(path).is_ok()
}

/// A file's bytes, refusing one larger than any real bookmark export.
pub(crate) fn read_limited(path: &Path) -> Result<Vec<u8>, Error> {
    let denied = |error: io::Error| match error.kind() {
        io::ErrorKind::PermissionDenied => Error::Invalid("it can't be read".to_owned()),
        _ => Error::invalid(error),
    };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(denied)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(denied)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::invalid("it is too large"));
    }
    Ok(bytes)
}
