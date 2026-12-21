// SPDX-License-Identifier: GPL-3.0-only

//! Bringing bookmarks in from other browsers, and writing them out for them. Reading happens off
//! the UI thread; the result is merged into the shared list when it lands.

use std::cell::OnceCell;
use std::path::PathBuf;

use elaris_bookmark_import::{Error, Import, Source, Visit};
use elaris_ui::{FileDialogOptions, Latest, Tx};

use super::AppState;

/// The file types an import accepts and an export writes.
const IMPORT_TYPES: [&str; 5] = ["html", "htm", "json", "plist", ""];
const EXPORT_NAME: &str = "Elaris Bookmarks.html";

/// A read that finished: the name its folder takes, the bookmarks, and any history with them.
type Loaded = Result<(String, Import, Vec<Visit>), Error>;

#[derive(Default)]
pub(crate) struct BookmarkImport {
    work: Latest<Loaded>,
    /// What the read in flight is from, which the page shows while it runs.
    pub(crate) running: Option<String>,
    /// Whether the read in flight, or last finished, was a picked file rather than a browser.
    from_file: bool,
    /// How the last import or export went, kept on the page until the next one.
    pub(crate) status: Option<Status>,
    /// The browsers found on this device, looked for once.
    available: OnceCell<Vec<Source>>,
}

pub(crate) struct Status {
    /// Whether it came from a picked file, so the page shows it beside the file control.
    pub(crate) from_file: bool,
    pub(crate) message: String,
    pub(crate) failed: bool,
    /// The system is hiding the file; Full Disk Access would let Elaris read it.
    pub(crate) needs_disk_access: bool,
}

impl BookmarkImport {
    /// Whether `source` has bookmarks on this device.
    pub(crate) fn is_available(&self, source: Source) -> bool {
        self.available
            .get_or_init(|| {
                Source::ALL
                    .into_iter()
                    .filter(|s| s.is_available())
                    .collect()
            })
            .contains(&source)
    }

    fn finish(&mut self, message: String, failed: bool) {
        self.running = None;
        self.status = Some(Status {
            from_file: self.from_file,
            message,
            failed,
            needs_disk_access: false,
        });
    }

    fn fail(&mut self, error: &Error) {
        self.finish(error.to_string(), true);
        if let Some(status) = &mut self.status {
            status.needs_disk_access = matches!(error, Error::Denied(_));
        }
    }
}

impl AppState {
    /// Imports `source`'s bookmarks in one step.
    pub(crate) fn import_bookmarks_from(&mut self, source: Source) {
        self.import_browser_data(source, false);
    }

    pub(super) fn import_browser_data(&mut self, source: Source, include_history: bool) {
        if self.bookmark_import.running.is_some() {
            return;
        }
        self.bookmark_import.status = None;
        self.bookmark_import.from_file = false;
        self.bookmark_import.running = Some(source.label().to_owned());
        let with_history = include_history && self.storage.is_some();
        self.bookmark_import.work.request((), move |()| {
            // Only read history when the user explicitly included it.
            let history = if with_history {
                source.load_history()
            } else {
                Ok(Vec::new())
            };
            let import = match (source.load(), &history) {
                (Ok(import), _) => import,
                (Err(Error::NotFound(_) | Error::Empty), Ok(visits)) if !visits.is_empty() => {
                    Import::default()
                }
                (Err(error), _) => return Err(error),
            };
            Ok((
                source.label().to_owned(),
                import,
                history.unwrap_or_default(),
            ))
        });
    }

    /// Asks for a bookmarks file, then imports it.
    pub(crate) fn import_bookmarks_from_file(&mut self, tx: &mut Tx, arc_tabs: bool) {
        if self.bookmark_import.running.is_some() {
            return;
        }
        let options = FileDialogOptions {
            title: if arc_tabs {
                "Choose Arc’s StorableSidebar.json"
            } else {
                "Import Bookmarks"
            }
            .to_owned(),
            ..Default::default()
        }
        .filter(
            "Bookmarks",
            if arc_tabs {
                &["json"][..]
            } else {
                &IMPORT_TYPES
            },
        );
        tx.open_file(
            options,
            move |state: &mut AppState, result, _| match result {
                Ok(Some(path)) => state.import_bookmark_file(path, arc_tabs),
                Ok(None) => {}
                Err(error) => {
                    state.bookmark_import.from_file = true;
                    state.bookmark_import.finish(error.to_string(), true);
                }
            },
        );
    }

    fn import_bookmark_file(&mut self, path: PathBuf, arc_tabs: bool) {
        let name = path.file_name().map_or_else(
            || "file".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        if self.bookmark_import.running.is_some() {
            return;
        }
        self.bookmark_import.status = None;
        self.bookmark_import.from_file = true;
        self.bookmark_import.running = Some(name.clone());
        self.bookmark_import.work.request((), move |()| {
            if arc_tabs {
                let tabs = elaris_bookmark_import::recover_arc_tabs(&path)?;
                return Ok(("Arc Unpinned Tabs".to_owned(), tabs, Vec::new()));
            }
            let (label, import) = elaris_bookmark_import::read_file_labeled(&path)?;
            Ok((label.map_or(name, str::to_owned), import, Vec::new()))
        });
    }

    /// Asks where to save the bookmarks, then writes them in the format other browsers import.
    pub(crate) fn export_bookmarks(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Export Bookmarks".to_owned(),
            file_name: Some(EXPORT_NAME.to_owned()),
            ..Default::default()
        }
        .filter("Bookmarks HTML", &["html"]);
        tx.save_file(options, |state: &mut AppState, result, tx| match result {
            Ok(Some(path)) => {
                let html = elaris_bookmark_import::export_html(&state.bookmarks());
                match crate::storage::write_private_atomic(&path, html.as_bytes(), "bookmarks") {
                    Ok(()) => {
                        state.bookmark_import.status = None;
                        state.toasts.show(tx, "Bookmarks exported");
                    }
                    Err(error) => {
                        state.bookmark_import.from_file = true;
                        state
                            .bookmark_import
                            .finish(format!("Couldn't save the file: {error}"), true);
                    }
                }
            }
            Ok(None) => {}
            Err(error) => state.bookmark_import.finish(error.to_string(), true),
        });
    }

    /// Merges a finished read into the bookmarks. Returns whether anything changed on screen.
    pub(super) fn poll_bookmark_import(&mut self, tx: &mut Tx) -> bool {
        let Some(loaded) = self.bookmark_import.work.take() else {
            return false;
        };
        let (name, import, visits) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                self.bookmark_import.fail(&error);
                // The attempt has just listed Elaris under Full Disk Access, so take them there.
                if matches!(error, Error::Denied(_)) {
                    self.open_disk_access_settings();
                }
                return true;
            }
        };
        let history = visits.len();
        if history > 0
            && let Some(storage) = &self.storage
        {
            let rows = visits
                .into_iter()
                .map(|v| (v.url, v.title, v.last_visited, v.visit_count))
                .collect();
            if let Err(error) = storage.history().import(rows) {
                elaris_core::log::warn!("bookmarks", "cannot import history: {error}");
            }
        }
        let now = super::bookmarks::now();
        let merged = if import.link_count() == 0 {
            Some(elaris_bookmark_import::Summary::default())
        } else {
            self.change_bookmarks(|bookmarks| {
                elaris_bookmark_import::merge(bookmarks, import, &name, now)
            })
        };
        match merged {
            Some(summary) => {
                self.bookmark_import.status = None;
                self.bookmark_import.running = None;
                let mut message = imported_message(summary.added, history, &name);
                if self.setup.is_some() {
                    if summary.skipped > 0 {
                        message.push_str(&format!(" · {} already in Elaris", summary.skipped));
                    }
                    self.bookmark_import.finish(message, false);
                    return true;
                }
                let mut toast =
                    crate::toast::Toast::new(message.clone()).icon(&crate::ui::icons::STAR);
                if summary.skipped > 0 {
                    let detail = format!("{} already in Elaris", summary.skipped);
                    message.push_str(&format!(". {detail}"));
                    toast = toast.detail(detail);
                }
                self.bookmark_import.finish(message, false);
                self.toasts.show(tx, toast);
            }
            None => {
                let reason = self.bookmarks.error.take().unwrap_or_default();
                self.bookmark_import
                    .finish(format!("Couldn't import bookmarks. {reason}"), true);
            }
        }
        true
    }

    /// Opens the system's Full Disk Access list, where Elaris can be switched on. macOS offers no
    /// prompt for it, and the setting applies once Elaris is reopened.
    pub(crate) fn open_disk_access_settings(&mut self) {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .spawn();
    }
}

/// "Imported 12 bookmarks and 3,400 history items from Chrome".
fn imported_message(bookmarks: usize, history: usize, from: &str) -> String {
    let count = |n: usize, one: &str, many: &str| {
        let digits = n.to_string();
        let mut grouped = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(c);
        }
        format!("{grouped} {}", if n == 1 { one } else { many })
    };
    let parts = match (bookmarks, history) {
        (_, 0) => count(bookmarks, "bookmark", "bookmarks"),
        (0, _) => count(history, "history item", "history items"),
        _ => format!(
            "{} and {}",
            count(bookmarks, "bookmark", "bookmarks"),
            count(history, "history item", "history items")
        ),
    };
    format!("Imported {parts} from {from}")
}

#[cfg(test)]
mod message_tests {
    #[test]
    fn import_message_names_what_came_over() {
        assert_eq!(
            super::imported_message(1, 0, "Arc"),
            "Imported 1 bookmark from Arc"
        );
        assert_eq!(
            super::imported_message(0, 24845, "Helium"),
            "Imported 24,845 history items from Helium"
        );
        assert_eq!(
            super::imported_message(3, 1, "Zen"),
            "Imported 3 bookmarks and 1 history item from Zen"
        );
    }
}
