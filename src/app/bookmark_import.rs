// SPDX-License-Identifier: GPL-3.0-only

mod files;
mod load;
mod migration;
mod report;

#[cfg(test)]
mod commit_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod message_tests;
#[cfg(test)]
mod migration_tests;
#[cfg(test)]
use report::imported_message;

use elaris_bookmark_import::{Error, OpenTab, Source, Summary, TabKind};
use elaris_core::context::ProfileId;
use elaris_session::spaces::SpaceId;
use elaris_ui::{Latest, LiveRegion, Tx};
use report::{Report, Tally};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::thread::JoinHandle;

use super::AppState;
use crate::browser::folders::IncomingTab;
use crate::storage::Storage;
use crate::tab::TabSection;
use crate::toast::Toast;
use load::Loaded;

thread_local! {
    // Rune runs every window's quit hook on the same event loop. Accepted saves
    // outlive their window, including those still preparing the original tree.
    static SAVES: RefCell<Vec<JoinHandle<()>>> = const { RefCell::new(Vec::new()) };
}

struct Saving {
    data: Loaded,
    result: mpsc::Receiver<Result<Report, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImportOptions {
    pub bookmarks: bool,
    pub tabs: bool,
    pub history: bool,
}

impl ImportOptions {
    pub const ALL: Self = Self {
        bookmarks: true,
        tabs: true,
        history: true,
    };

    pub fn for_source(self, source: Source) -> Self {
        Self {
            history: self.history && source != Source::Ardia,
            ..self
        }
    }

    pub fn any(self) -> bool {
        self.bookmarks || self.tabs || self.history
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Destination {
    profile: ProfileId,
    space: SpaceId,
}

#[derive(Default)]
pub(crate) struct BookmarkImport {
    work: Latest<Result<Loaded, Error>>,
    saving: Option<Saving>,
    waker: Option<elaris_ui::Waker>,
    /// Bookmarks and history belong to the profile, tabs to the space that requested them.
    destination: Option<Destination>,
    pub(crate) skip_tabs: bool,
    pub(crate) include_history: bool,
    /// What the read in flight is from, which the page shows while it runs.
    pub(crate) running: Option<String>,
    /// Whether the read in flight, or last finished, was a picked file rather than a browser.
    from_file: bool,
    /// Whether the read began in setup, which may close before the read ends.
    pub(super) from_setup: bool,
    /// How the last import or export went, kept on the page until the next one.
    pub(crate) status: Option<Status>,
    /// The browsers found on this device, looked for once.
    available: OnceCell<Vec<Source>>,
}

/// What became of one kind of item, such as "Bookmarks" and "12 added".
pub(crate) struct Row {
    pub(crate) name: &'static str,
    pub(crate) outcome: String,
}

#[derive(Default)]
pub(crate) struct Status {
    /// Whether it came from a picked file, so the page shows it beside the file control.
    pub(crate) from_file: bool,
    pub(crate) message: String,
    pub(crate) failed: bool,
    /// The system is hiding the file; Full Disk Access would let Elaris read it.
    pub(crate) needs_disk_access: bool,
    pub(crate) dia_export: bool,
    pub(crate) partial: bool,
    /// It worked, but Elaris had everything already.
    pub(crate) nothing_new: bool,
    /// Each kind of item in turn; empty when nothing came over.
    pub(crate) rows: Vec<Row>,
    /// The browser read; `None` for a picked file.
    pub(crate) source: Option<Source>,
    /// Where the items came from, with how many profiles and spaces.
    pub(crate) origin: String,
    /// Why something is missing, one sentence each.
    pub(crate) notes: Vec<String>,
}

impl BookmarkImport {
    pub(super) fn set_waker(&mut self, waker: elaris_ui::Waker) {
        self.work.set_waker(waker.clone());
        self.waker = Some(waker);
    }

    fn save(
        &mut self,
        data: Loaded,
        save: impl FnOnce() -> Result<Report, String> + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        let wake = self.waker.clone();
        match std::thread::Builder::new()
            .name("bookmark-import".into())
            .spawn(move || {
                if send.send(save()).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            }) {
            Ok(job) => {
                SAVES.with_borrow_mut(|saves| {
                    saves.retain(|job| !job.is_finished());
                    saves.push(job);
                });
                self.saving = Some(Saving {
                    data,
                    result: receive,
                });
            }
            Err(error) => self.fail(
                format!("Couldn't start the bookmark import: {error}"),
                false,
            ),
        }
    }

    fn take_saved(&mut self) -> Option<Loaded> {
        let result = match self.saving.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("The import worker stopped unexpectedly.".into())
            }
        };
        let mut data = self.saving.take()?.data;
        match result {
            Ok(saved) => data.report.absorb(saved),
            Err(reason) => {
                data.report.bookmarks.incomplete = true;
                data.report.history.incomplete = true;
                data.report
                    .warnings
                    .push(format!("Couldn't import bookmarks. {reason}"));
            }
        }
        Some(data)
    }

    /// Whether `source` has importable data on this device.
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

    /// Reads into `destination`, unless another read is running.
    fn start(
        &mut self,
        name: &str,
        from_file: bool,
        destination: Destination,
        read: impl FnOnce() -> Result<Loaded, Error> + Send + 'static,
    ) {
        if self.running.is_some() {
            return;
        }
        self.running = Some(name.to_owned());
        self.from_file = from_file;
        self.destination = Some(destination);
        self.from_setup = false;
        self.status = None;
        self.work.request((), move |()| read());
    }

    fn fail(&mut self, message: String, denied: bool) {
        self.running = None;
        self.status = Some(Status {
            from_file: self.from_file,
            message,
            failed: true,
            needs_disk_access: cfg!(target_os = "macos") && denied,
            ..Default::default()
        });
    }
}

impl AppState {
    fn import_destination(&self) -> Destination {
        Destination {
            profile: self.window_profile(),
            space: self.browser.active_space(),
        }
    }

    fn at_import_destination(&self) -> bool {
        self.bookmark_import.destination == Some(self.import_destination())
            && self.browser.active_profile() == self.window_profile()
    }

    /// The last window can close before quit. Its tabs must be in the saved
    /// session before the views disappear, even if the bookmark write fails.
    pub(super) fn keep_import_tabs_on_close(&mut self) {
        if !self.session_persistence_blocked()
            && self.at_import_destination()
            && let Some(saving) = &mut self.bookmark_import.saving
        {
            let tabs = std::mem::take(&mut saving.data.tabs);
            self.restore_imported_tabs(tabs);
        }
    }

    pub(super) fn finish_bookmark_saves(&mut self) {
        for save in SAVES.take() {
            if save.join().is_err() {
                elaris_core::log::error!("bookmarks", "bookmark import worker panicked");
            }
        }
        // Each window consumes only its own accepted save. Never advance a read
        // or a Dia prompt while quitting.
        if let Some(data) = self.bookmark_import.take_saved() {
            self.bookmark_import.running = None;
            if !self.session_persistence_blocked() && self.at_import_destination() {
                self.restore_imported_tabs(data.tabs);
            }
        }
    }

    pub(crate) fn import_bookmarks_from(&mut self, source: Source) {
        if self.bookmark_import.running.is_none() {
            let history = std::mem::take(&mut self.bookmark_import.include_history);
            self.import_browser_data(
                source,
                ImportOptions {
                    bookmarks: true,
                    tabs: !self.bookmark_import.skip_tabs,
                    history,
                },
            );
        }
    }

    pub(super) fn import_browser_data(&mut self, source: Source, options: ImportOptions) {
        let destination = self.import_destination();
        self.bookmark_import
            .start(source.label(), false, destination, move || {
                Loaded::browser(source, options.for_source(source))
            });
    }

    /// A background job over the window's storage. It keeps the profile open until it is done:
    /// holding the storage alone would leave the profile unable to open again meanwhile.
    fn storage_job<R, F>(&self, job: F) -> impl FnOnce() -> R + Send + use<R, F>
    where
        F: FnOnce(Option<&Storage>) -> R + Send,
    {
        let profile = self._profile.clone();
        let storage = self.storage.clone();
        move || {
            let result = job(storage.as_deref());
            // The storage goes first, so the profile's handle is the last to let go of it.
            drop(storage);
            drop(profile);
            result
        }
    }

    pub(super) fn poll_bookmark_import(&mut self, tx: &mut Tx) -> bool {
        let changed = self.advance_import(tx);
        if changed
            && self.setup.is_none()
            && self.bookmark_import.from_setup
            && self.bookmark_import.running.is_none()
        {
            self.show_missed_import(tx);
        }
        changed
    }

    /// Says how an import went when setup moved on before showing it. Settings keeps the details.
    pub(super) fn show_missed_import(&mut self, tx: &mut Tx) {
        let Some(status) = &self.bookmark_import.status else {
            return;
        };
        let message = if status.failed {
            "Nothing was imported during setup".to_owned()
        } else {
            status.message.clone()
        };
        tx.announce(message.clone(), LiveRegion::Polite);
        let toast = Toast::new(message).action("Details", |state, tx| {
            super::open_settings(state, tx);
            state.show_settings_category("settings-bookmarks");
        });
        self.toasts.show(tx, toast);
    }

    fn advance_import(&mut self, tx: &mut Tx) -> bool {
        let result = if self.bookmark_import.saving.is_some() {
            self.bookmark_import.take_saved().map(Ok)
        } else {
            self.bookmark_import.work.take()
        };
        let Some(result) = result else {
            return false;
        };
        if self.bookmark_import.destination.map(|d| d.profile) != Some(self.window_profile()) {
            // A save already accepted by the original profile cannot be undone. Keep
            // its paths, source name and any pending tabs out of the new profile.
            if let Ok(data) = result
                && data.report.added() > 0
            {
                let partial = !data.tabs.is_empty()
                    || !data.bookmarks.bar.is_empty()
                    || !data.bookmarks.other.is_empty()
                    || !data.report.warnings.is_empty()
                    || data.try_dia;
                self.bookmark_import.running = None;
                self.bookmark_import.status = Some(Status {
                    from_file: self.bookmark_import.from_file,
                    message: if partial {
                        "Some items were imported. Return to the Space where you started to import the rest."
                    } else {
                        "The import finished in the Space where you started."
                    }.to_owned(),
                    partial,
                    ..Default::default()
                });
            } else {
                self.bookmark_import.fail(
                    "The import destination changed. Start the import again.".to_owned(),
                    false,
                );
            }
            return true;
        }
        match result {
            Err(error) => {
                let denied = matches!(error, Error::Denied(_));
                self.bookmark_import.fail(error.to_string(), denied);
                if denied {
                    self.open_disk_access_settings();
                }
            }
            #[cfg(target_os = "macos")]
            Ok(mut data) if data.try_dia && Source::Dia.app().is_some() => {
                use crate::platform::macos::dia;
                if dia::confirm() {
                    self.bookmark_import.work.request(data, |mut data| {
                        data.dia_response(dia::open_tabs());
                        Ok(data)
                    });
                } else {
                    data.skip_dia_tabs();
                    self.apply_import(data, tx);
                }
            }
            Ok(mut data) => {
                if data.try_dia {
                    data.dia_response(None);
                }
                self.apply_import(data, tx);
            }
        }
        true
    }

    fn apply_import(&mut self, mut data: Loaded, tx: &mut Tx) {
        if data.migration.is_some() {
            self.apply_migration(data, tx);
            return;
        }
        // The read has passed the profile check. Keep its list and storage together
        // until the save finishes, then check the profile again before restoring tabs.
        if !data.bookmarks.bar.is_empty() || !data.bookmarks.other.is_empty() {
            let list = self.bookmarks.shared_list();
            let import = std::mem::take(&mut data.bookmarks);
            let name = data.name.clone();
            let now = super::bookmarks::now();
            let save = self.storage_job(move |storage| {
                if import.link_count() == 0 {
                    return Ok(Summary::default());
                }
                list.import(storage, |bookmarks| {
                    elaris_bookmark_import::merge_ref(bookmarks, &import, &name, now)
                })
            });
            self.bookmark_import.save(data, move || {
                save().map(|summary| Report {
                    bookmarks: Tally::of(summary.added, summary.skipped),
                    ..Default::default()
                })
            });
            return;
        }
        let mut report = data.report;
        if !data.tabs.is_empty() {
            if self.at_import_destination() {
                let (tabs, skipped) = self.restore_imported_tabs(data.tabs);
                report.tabs.absorb(Tally::of(tabs, skipped));
            } else {
                report.tabs.incomplete = true;
                report.warnings.push(
                    "Tabs weren’t restored because the space changed. Switch back to import them."
                        .into(),
                );
            }
        }
        let status = report.status(&data.name, self.bookmark_import.from_file);
        if self.setup.is_none() && !self.bookmark_import.from_setup {
            self.toasts.show(tx, status.message.clone());
        }
        self.bookmark_import.running = None;
        self.bookmark_import.status = Some(status);
    }

    fn restore_imported_tabs(&mut self, tabs: Vec<OpenTab>) -> (usize, usize) {
        if tabs.is_empty() {
            return (0, 0);
        }
        // Counted by address, apart for tabs that are pinned: an ordinary tab on the same page
        // doesn't stand in for a pin. A pin counts as where it was pinned, not where it is now.
        // The space's tabs of other profiles don't stand in for pages of the one importing.
        let profile = self.browser.active_profile();
        let mut existing: HashMap<(bool, String), usize> = HashMap::new();
        let own = self.browser.space_tabs();
        for tab in own.filter(|tab| tab.profile() == profile) {
            let home = tab.pinned_page().map_or(&tab.url, |page| &page.url);
            let key = (tab.section() != TabSection::Regular, home.clone());
            *existing.entry(key).or_default() += 1;
        }
        let pins: HashSet<String> = existing
            .keys()
            .filter(|(pinned, _)| *pinned)
            .map(|(_, home)| home.clone())
            .collect();
        let mut take = |pinned: bool, url: &str| match existing.get_mut(&(pinned, url.to_owned())) {
            Some(count) if *count > 0 => {
                *count -= 1;
                true
            }
            _ => false,
        };
        let mut pages = Vec::with_capacity(tabs.len());
        let mut skipped = 0;
        for page in tabs {
            let section = match page.kind {
                TabKind::Favourite => TabSection::Favourite,
                TabKind::Pinned => TabSection::Pinned,
                TabKind::Regular => TabSection::Regular,
            };
            let home = page.pinned_url.as_ref().unwrap_or(&page.url);
            let pinned = section != TabSection::Regular;
            // An ordinary tab isn't needed where its page is pinned, and leaves that pin to match
            // the pin it came from.
            if take(pinned, home) || !pinned && pins.contains(home) {
                skipped += 1;
                continue;
            }
            pages.push(IncomingTab { section, page });
        }
        let added = pages.len();
        self.browser.append_deferred_tabs(pages);
        (added, skipped)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn an_import_keeps_its_profile_open_until_it_finishes() {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
        let work = host.create("Work").unwrap();
        let services = host.services(work).unwrap();
        let storage = Arc::downgrade(services.storage());
        let mut state = AppState::new(None);
        state.storage = Some(Arc::clone(services.storage()));
        state._profile = Some(services);
        let job = state.storage_job(|storage| storage.is_some());
        crate::app::unregister_window(state.window_id);
        drop(state);

        assert!(!host.saving(work));
        let reopened = host.services(work).unwrap();
        assert!(Arc::ptr_eq(reopened.storage(), &storage.upgrade().unwrap()));
        drop(reopened);
        assert!(job());
        assert!(storage.upgrade().is_none());
        host.delete(work).unwrap();
    }
}
