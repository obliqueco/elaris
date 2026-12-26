// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use elaris_bookmark_import::{Error, read_dia_export, read_file_labeled, recover_arc_tabs};
use elaris_ui::{FileDialogOptions, Tx};

use super::{AppState, Loaded};

#[derive(Clone, Copy)]
enum File {
    BrowserExport,
    ArcTabs,
    DiaTabs,
}

impl File {
    fn options(self) -> FileDialogOptions {
        let (title, types): (_, &[&str]) = match self {
            Self::BrowserExport => (
                "Import bookmarks or Dia tabs",
                &["html", "htm", "json", "plist", "md", "markdown", ""],
            ),
            Self::ArcTabs => ("Choose Arc’s StorableSidebar.json", &["json"]),
            Self::DiaTabs => ("Choose Dia’s tab export", &["md", "markdown", "json"]),
        };
        FileDialogOptions {
            title: title.into(),
            ..Default::default()
        }
        .filter(title, types)
    }

    fn read(self, path: &Path) -> Result<Loaded, Error> {
        let mut data = Loaded::default();
        let dia_export = path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
        }) || path.ends_with("StorableProfileContainers.json");
        match self {
            Self::ArcTabs => {
                data.name = "Arc Unpinned Tabs".into();
                data.bookmarks = recover_arc_tabs(path)?;
            }
            Self::BrowserExport if !dia_export => {
                let (label, bookmarks) = read_file_labeled(path)?;
                data.name = label.map(str::to_owned).unwrap_or_else(|| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                data.bookmarks = bookmarks;
            }
            _ => {
                data.name = "Dia".into();
                data.tabs = read_dia_export(path)?;
            }
        }
        Ok(data)
    }
}

impl AppState {
    pub(crate) fn import_dia_tabs(&mut self, tx: &mut Tx) {
        self.choose_import_file(tx, File::DiaTabs);
    }

    pub(crate) fn import_browser_export(&mut self, tx: &mut Tx) {
        self.choose_import_file(tx, File::BrowserExport);
    }

    pub(crate) fn recover_arc_tabs(&mut self, tx: &mut Tx) {
        self.choose_import_file(tx, File::ArcTabs);
    }

    fn choose_import_file(&mut self, tx: &mut Tx, file: File) {
        if self.bookmark_import.running.is_some() {
            return;
        }
        let profile = self.window_profile();
        tx.open_file(file.options(), move |state: &mut AppState, result, _| {
            if state.bookmark_import.running.is_some() {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    if let Some(setup) = state.setup.as_mut() {
                        setup.transfer = None;
                    }
                    state
                        .bookmark_import
                        .start("File", true, profile, move || file.read(&path));
                }
                Ok(None) => {}
                Err(error) => state.file_error(error.to_string()),
            }
        });
    }

    /// Reads a picked bookmarks file into `profile`, without the dialog.
    #[cfg(test)]
    pub(in crate::app) fn import_bookmark_file(
        &mut self,
        path: std::path::PathBuf,
        profile: elaris_core::context::ProfileId,
    ) {
        self.bookmark_import.start("File", true, profile, move || {
            File::BrowserExport.read(&path)
        });
    }

    fn file_error(&mut self, message: String) {
        self.bookmark_import.from_file = true;
        self.bookmark_import.fail(message, false);
    }

    pub(crate) fn export_bookmarks(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Export Bookmarks".into(),
            file_name: Some("Elaris Bookmarks.html".into()),
            ..Default::default()
        }
        .filter("Bookmarks HTML", &["html"]);
        tx.save_file(
            options,
            self.profile_dialog(|state, result, tx| match result {
                Ok(Some(path)) => {
                    let html = elaris_bookmark_import::export_html(&state.bookmarks());
                    match crate::storage::write_private_atomic(&path, html.as_bytes(), "bookmarks")
                    {
                        Ok(()) => {
                            state.bookmark_import.status = None;
                            state.toasts.show(tx, "Bookmarks exported");
                        }
                        Err(error) => state.file_error(format!("Couldn't save the file: {error}")),
                    }
                }
                Ok(None) => {}
                Err(error) => state.file_error(error.to_string()),
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_picker_accepts_dia_and_bookmark_exports() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("tabs.MD");
        std::fs::write(&path, "[Notes](https://notes.test)").unwrap();
        let data = File::BrowserExport.read(&path).unwrap();
        assert_eq!(data.name, "Dia");
        assert_eq!(data.tabs.len(), 1);
        assert!(!data.try_dia);
        let path = root.path().join("bookmarks.html");
        std::fs::write(
            &path,
            r#"<DL><p>
<DT><A HREF="https://notes.test">Notes</A>
</DL><p>"#,
        )
        .unwrap();
        let data = File::BrowserExport.read(&path).unwrap();
        assert_eq!(data.bookmarks.link_count(), 1);
        assert!(data.tabs.is_empty());
    }
}
