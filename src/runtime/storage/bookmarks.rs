// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use elaris_core::bookmarks::Bookmarks;
use elaris_core::paths::Paths;

use super::session::create_private_atomic;

mod replace;

pub(super) type SaveError = Arc<Mutex<Option<String>>>;

/// Keeps the last-known text and saves a recovery copy if an external edit overlaps a write.
pub(super) struct BookmarkFile {
    path: PathBuf,
    loaded: Option<String>,
    preserve_formatting: bool,
    error: SaveError,
    notice: Option<String>,
}

impl BookmarkFile {
    pub(super) fn open_with_error(paths: &Paths, error: SaveError) -> (Self, Bookmarks) {
        let mut file = Self {
            path: paths.bookmarks_file.clone(),
            loaded: None,
            preserve_formatting: false,
            error,
            notice: None,
        };
        let legacy = paths.application_dir.join("bookmarks.json");
        let bookmarks = match file.start(&legacy) {
            Ok(bookmarks) => bookmarks,
            Err(issue) => {
                file.report(Some(format!("Cannot load bookmarks.toml: {issue}")));
                Bookmarks::default()
            }
        };
        (file, bookmarks)
    }

    fn start(&mut self, legacy: &Path) -> io::Result<Bookmarks> {
        match self.reload(None) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (bookmarks, notice) = match Bookmarks::load_legacy(legacy) {
                    Ok(bookmarks) => (bookmarks, None),
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => (
                        Bookmarks::default(),
                        Some("Could not import bookmarks.json. The original file was kept in the data folder.".into()),
                    ),
                    Err(error) => return Err(error),
                };
                let text = bookmarks.encode_toml();
                match create_private_atomic(&self.path, text.as_bytes(), "bookmarks") {
                    Ok(()) => {
                        self.loaded = Some(text);
                        self.notice = notice;
                        self.report(None);
                        Ok(bookmarks)
                    }
                    // An editor or another Elaris process created it during startup.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.reload(None),
                    Err(error) => Err(error),
                }
            }
            result => result,
        }
    }

    pub(super) fn reload(&mut self, previous: Option<&Bookmarks>) -> io::Result<Bookmarks> {
        let text = fs::read_to_string(&self.path)?;
        let bookmarks = Bookmarks::decode_toml(&text, previous)?;
        self.preserve_formatting = text != bookmarks.encode_toml();
        self.loaded = Some(text);
        self.notice = None;
        self.report(None);
        Ok(bookmarks)
    }

    pub(super) fn save(&mut self, encoded: String, explicit: bool) -> Result<(), String> {
        if !explicit && self.preserve_formatting {
            // Background icon/title discovery should not reformat a hand-edited file.
            return Ok(());
        }
        let result = self
            .write(encoded)
            .map_err(|error| format!("Bookmarks not saved: {error}"));
        self.report(result.as_ref().err().cloned());
        result
    }

    fn write(&mut self, encoded: String) -> io::Result<()> {
        let Some(loaded) = &self.loaded else {
            return Err(io::Error::other("Fix and reload bookmarks.toml first"));
        };
        match fs::read_to_string(&self.path) {
            Ok(current) if current == *loaded => {}
            Ok(_) => {
                return Err(io::Error::other(
                    "bookmarks.toml changed on disk. Reload it first",
                ));
            }
            Err(error) => return Err(error),
        }
        if encoded != *loaded {
            let prepared = replace::PreparedSave::new(&self.path, encoded.as_bytes())?;
            if let Some(recovery) = prepared.commit(&self.path, loaded)? {
                self.notice = Some(format!(
                    "An overlapping edit was saved for recovery at {}",
                    recovery.display()
                ));
            }
            self.loaded = Some(encoded);
            self.preserve_formatting = false;
        }
        Ok(())
    }

    fn report(&self, message: Option<String>) {
        *self.error.lock().expect("bookmark storage status lock") =
            message.or_else(|| self.notice.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;
    use elaris_core::bookmarks::BookmarkId;
    use elaris_core::paths::Platform;

    fn paths(root: &Path) -> Paths {
        Paths::resolve_with(Platform::MacOs, Some(root), None, None, None, None, false).unwrap()
    }

    #[test]
    fn legacy_migration_is_one_time_and_leaves_the_json_untouched() {
        let temp = super::super::tests::TempDir::new();
        let paths = paths(&temp.0);
        let legacy = paths.application_dir.join("bookmarks.json");
        let json = r#"{
            "version": 1, "next_id": 4,
            "bar": {"id": 1, "title": "Bookmarks Bar", "type": "folder", "children": [
                {"id": 3, "title": "Legacy", "type": "link", "url": "https://example.com/"}
            ]},
            "other": {"id": 2, "title": "Other Bookmarks", "type": "folder", "children": []}
        }"#;
        fs::write(&legacy, json).unwrap();

        let storage = Storage::open(paths.clone()).unwrap();
        let mut loaded = storage.take_bookmarks().unwrap();
        assert_eq!(loaded.bar()[0].label(), "Legacy");
        loaded.remove(loaded.bar()[0].id).unwrap();
        storage.save_bookmarks(loaded.encode_toml()).unwrap();
        drop(storage);

        assert_eq!(fs::read_to_string(&legacy).unwrap(), json);
        let storage = Storage::open(paths).unwrap();
        assert!(storage.take_bookmarks().unwrap().bar().is_empty());
    }

    #[test]
    fn malformed_legacy_json_leaves_the_original_and_allows_new_saves() {
        let temp = super::super::tests::TempDir::new();
        let paths = paths(&temp.0);
        let legacy = paths.application_dir.join("bookmarks.json");
        let corrupt = b"{broken json";
        fs::write(&legacy, corrupt).unwrap();

        let storage = Storage::open(paths.clone()).unwrap();
        let mut loaded = storage.take_bookmarks().unwrap();
        assert!(loaded.bar().is_empty());
        assert!(
            storage
                .bookmarks_save_error()
                .unwrap()
                .contains("Could not import")
        );
        loaded
            .add_link(BookmarkId::BAR, "New link", "https://example.com/", 1)
            .unwrap();
        storage.save_bookmarks(loaded.encode_toml()).unwrap();
        let reopened = storage.reload_bookmarks(loaded).unwrap();
        assert_eq!(reopened.bar()[0].label(), "New link");
        assert_eq!(fs::read(&legacy).unwrap(), corrupt);
    }

    #[test]
    fn external_edits_are_preserved_and_reload_recovers() {
        let temp = super::super::tests::TempDir::new();
        let paths = paths(&temp.0);
        let storage = Storage::open(paths.clone()).unwrap();
        let mut loaded = storage.take_bookmarks().unwrap();
        let id = loaded
            .add_link(BookmarkId::BAR, "Browser edit", "https://example.com/", 1)
            .unwrap();
        storage.save_bookmarks(loaded.encode_toml()).unwrap();

        let malformed = "[[bar]]\ntitle = [";
        fs::write(&paths.bookmarks_file, malformed).unwrap();
        assert!(storage.reload_bookmarks(loaded.clone()).is_err());
        assert!(storage.save_bookmarks(loaded.encode_toml()).is_err());
        assert_eq!(
            fs::read_to_string(&paths.bookmarks_file).unwrap(),
            malformed
        );

        let edited = "[[bar]]\ntitle = 'Manual edit'\nurl = 'https://example.org/'\n";
        fs::write(&paths.bookmarks_file, edited).unwrap();
        assert!(storage.save_bookmarks(loaded.encode_toml()).is_err());
        let mut replacement = storage.reload_bookmarks(loaded).unwrap();
        assert_eq!(replacement.bar()[0].label(), "Manual edit");
        assert!(replacement.get(id).is_none());
        storage
            .save_bookmark_details(replacement.encode_toml())
            .unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(fs::read_to_string(&paths.bookmarks_file).unwrap(), edited);

        let edit_id = replacement.bar()[0].id;
        replacement.edit(edit_id, "Browser rename", None).unwrap();
        storage.save_bookmarks(replacement.encode_toml()).unwrap();
        let reopened = storage.reload_bookmarks(replacement).unwrap();
        assert_eq!(reopened.bar()[0].label(), "Browser rename");
    }

    #[test]
    fn malformed_toml_at_startup_is_not_replaced_or_archived() {
        let temp = super::super::tests::TempDir::new();
        let paths = paths(&temp.0);
        let malformed = "version = 99";
        fs::write(&paths.bookmarks_file, malformed).unwrap();

        let storage = Storage::open(paths.clone()).unwrap();
        let _ = storage.take_bookmarks();
        assert!(storage.bookmarks_save_error().is_some());
        assert!(
            storage
                .save_bookmarks(Bookmarks::default().encode_toml())
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(&paths.bookmarks_file).unwrap(),
            malformed
        );
    }
}
