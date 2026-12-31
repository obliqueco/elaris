// SPDX-License-Identifier: GPL-3.0-only

mod installed;
mod profiles;
mod registry;
mod windows;

pub(crate) use profiles::profile_dirs;
pub(crate) use profiles::{ardia_dir, chromium_file, chromium_profile};
use profiles::{existing, has_chromium_data, support_dir};
pub(crate) use registry::Layout;
pub use registry::Source;

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::{Error, Import, MAX_FILE_BYTES, arc, ardia, chromium, firefox, safari};

impl Source {
    pub(crate) fn layout(self) -> Layout {
        self.browser().layout
    }

    /// Whether this browser has data that can be imported.
    pub fn is_available(self) -> bool {
        let layout = self.layout();
        if matches!(layout, Layout::Firefox(..)) {
            return self.firefox_profile().is_some();
        }
        if matches!(layout, Layout::Dia) && self.app().is_some() {
            return true;
        }
        if let Some(data) = self.chromium_data() {
            let has_sidebar = match layout {
                Layout::Arc => self.find().is_some(),
                Layout::Dia => data
                    .parent()
                    .is_some_and(|dir| dir.join("StorableProfileContainers.json").is_file()),
                _ => false,
            };
            return has_sidebar || has_chromium_data(&data);
        }
        self.find().is_some() || self.tab_file().is_some() || self.has_history()
    }

    /// Reads this browser's bookmarks.
    pub fn load(self) -> Result<Import, Error> {
        let path = self.find().ok_or(Error::NotFound(self.label()))?;

        match self.layout() {
            Layout::Arc => arc::parse(&read_limited_for(&path, Some(self))?),
            Layout::Safari => safari::parse(&read_limited_for(&path, Some(self))?),
            Layout::Ardia => ardia::parse(&read_limited_for(&path, Some(self))?),
            Layout::Firefox(..) => firefox::read(&path, self),
            Layout::Dia | Layout::Chromium(..) => {
                let mut trees = self.profile_bookmarks(&path);
                let mut result = trees.next().ok_or(Error::NotFound(self.label()))??;
                for tree in trees {
                    result.extend(tree?);
                }
                Ok(result)
            }
        }
    }

    pub(crate) fn profile_bookmarks(
        self,
        dir: &Path,
    ) -> impl Iterator<Item = Result<Import, Error>> {
        let gecko = matches!(self.layout(), Layout::Firefox(..));
        let files: &[&str] = if gecko {
            &["places.sqlite"]
        } else {
            &["Bookmarks", "AccountBookmarks"]
        };
        files
            .iter()
            .map(|file| dir.join(file))
            .filter(|path| path.is_file())
            .map(move |path| {
                if gecko {
                    firefox::read(&path, self)
                } else {
                    let bytes = read_limited_for(&path, Some(self))?;
                    chromium::parse(&String::from_utf8_lossy(&bytes))
                }
            })
    }

    /// The bookmark file, or the profile directory for Chromium bookmark stores.
    pub(crate) fn find(self) -> Option<PathBuf> {
        let home = || std::env::var_os("HOME").map(PathBuf::from);
        match self.layout() {
            Layout::Arc if cfg!(windows) => {
                existing(self.chromium_data()?.parent()?.join("StorableSidebar.json"))
            }
            Layout::Arc => existing(support_dir(&home()?).join("Arc/StorableSidebar.json")),
            Layout::Ardia => existing(ardia_dir(&home()?).join("bookmarks-cache.json")),
            Layout::Safari => {
                let home = home()?;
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
            Layout::Firefox(..) => existing(self.firefox_profile()?.join("places.sqlite")),
            Layout::Dia | Layout::Chromium(..) => chromium_profile(&self.chromium_data()?),
        }
    }
}

/// Like [`existing`], but a file macOS hides from apps without Full Disk Access still counts, so
/// importing can say what is wrong instead of claiming the browser is missing.
pub(crate) fn protected(path: PathBuf) -> Option<PathBuf> {
    match fs::metadata(&path) {
        Ok(meta) => meta.is_file().then_some(path),
        Err(error) => (error.kind() == io::ErrorKind::PermissionDenied).then_some(path),
    }
}

/// A file's bytes, refusing one larger than any real bookmark export.
pub(crate) fn read_limited(path: &Path) -> Result<Vec<u8>, Error> {
    read_limited_for(path, None)
}

pub(crate) fn read_limited_for(path: &Path, source: Option<Source>) -> Result<Vec<u8>, Error> {
    let denied = |error| Error::file(error, source);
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
