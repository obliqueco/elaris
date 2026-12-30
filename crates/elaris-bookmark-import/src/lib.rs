// SPDX-License-Identifier: GPL-3.0-only

//! Bookmark import and export between Elaris and other browsers, and history import from them.
//!
//! Each reader turns one browser's own storage into a neutral [`Import`] tree; [`merge`] adds
//! that tree to the Elaris bookmarks without touching what is there, and [`export_html`] writes
//! them in the Netscape bookmark file format every browser can import.

mod arc;
mod ardia;
mod chromium;
mod error;
mod firefox;
mod history;
mod merge;
mod migration;
mod netscape;
mod safari;
mod source;
mod tabs;

#[cfg(test)]
mod tests;

pub use arc::recover_arc_tabs;
pub use error::Error;
pub use history::{MAX_VISITS, Visit};
pub use merge::{Summary, merge, merge_ref, restore_roots};
pub use migration::{BrowserData, BrowserProfile, BrowserSpace, Categories};
pub use netscape::export_html;
pub use source::Source;
pub use tabs::{OpenTab, TabFolder, TabKind, read_dia_export};

use std::path::Path;

/// The largest bookmark file read, which no real export comes near.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A bookmark or folder read from another browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub title: String,
    /// The address; none for a folder.
    pub url: Option<String>,
    /// When it was added, in seconds since the Unix epoch; 0 when unknown.
    pub added: u64,
    pub children: Vec<Node>,
}

impl Node {
    pub(crate) fn link(title: impl Into<String>, url: impl Into<String>, added: u64) -> Self {
        Self {
            title: title.into(),
            url: Some(url.into()),
            added,
            children: Vec::new(),
        }
    }

    pub(crate) fn folder(title: impl Into<String>, added: u64, children: Vec<Self>) -> Self {
        Self {
            title: title.into(),
            url: None,
            added,
            children,
        }
    }
}

/// What a browser held: its bookmarks bar, and everything else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Import {
    pub bar: Vec<Node>,
    pub other: Vec<Node>,
}

impl Import {
    pub(crate) fn extend(&mut self, other: Self) {
        self.bar.extend(other.bar);
        self.other.extend(other.other);
    }

    /// How many links have an address, counting those inside folders.
    pub fn link_count(&self) -> usize {
        fn count(nodes: &[Node]) -> usize {
            nodes
                .iter()
                .map(|node| {
                    usize::from(node.url.as_ref().is_some_and(|url| !url.trim().is_empty()))
                        + count(&node.children)
                })
                .sum()
        }
        count(&self.bar) + count(&self.other)
    }
}

/// Reads bookmarks from a file a user picked: a Netscape HTML export (what Chrome, Safari,
/// Firefox and most others export), a Chromium `Bookmarks` file, a Safari `Bookmarks.plist` or
/// an Arc `StorableSidebar.json`.
pub fn read_file(path: &Path) -> Result<Import, Error> {
    read_file_labeled(path).map(|(_, import)| import)
}

/// Like [`read_file`], and also names the browser the file came from when its format says so
/// (Arc's sidebar file does), so results read as "from Arc" rather than by file name.
pub fn read_file_labeled(path: &Path) -> Result<(Option<&'static str>, Import), Error> {
    let bytes = source::read_limited(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let head = text.trim_start();
    let mut label = None;
    let import = if bytes.starts_with(b"bplist") || head.starts_with("<?xml") {
        safari::parse(&bytes)?
    } else if head.starts_with('{') {
        let is_arc = serde_json::from_slice::<serde_json::Value>(&bytes)
            .is_ok_and(|document| arc::is_sidebar(&document));
        if is_arc {
            label = Some(Source::Arc.label());
            arc::parse(&bytes)?
        } else {
            chromium::parse(&text)?
        }
    } else {
        netscape::parse(&text)
    };
    if import.link_count() == 0 {
        return Err(Error::Empty);
    }
    Ok((label, import))
}
