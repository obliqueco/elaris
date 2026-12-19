// SPDX-License-Identifier: GPL-3.0-only

//! The `Storage` handle the app uses to read launch state and queue asynchronous saves.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use elaris_core::bookmarks::Bookmarks;
use elaris_core::config::{self, ConfigLoad};
use elaris_core::passport::{Passport, PassportId};
use elaris_core::paths::{Paths, display_path};
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::SettingsChange;

use super::bookmarks::SaveError;
use super::history::HistoryHandle;
use super::history_cache::{Notify, SharedHistory};
use super::queue::QueueMetrics;
#[cfg(test)]
use super::queue::QueueMetricsSnapshot;
use super::session;
#[cfg(test)]
use super::worker::WORKERS;
use super::worker::{Command, ProfileFiles, register_worker, run_worker};
use elaris_session::Session;

const STORAGE_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) struct Storage {
    session: Mutex<Option<Vec<Session>>>,
    /// Cleared when the saved sessions cannot be used, so the file is never replaced by saves
    /// that did not come from it.
    session_writable: AtomicBool,
    startup_data: Arc<Mutex<Option<StartupData>>>,
    startup_data_applied: AtomicBool,
    startup_download_history_clear: Mutex<Option<Option<std::time::SystemTime>>>,
    bookmarks_path: std::path::PathBuf,
    bookmarks_save_error: SaveError,
    config_load: Mutex<Option<Result<ConfigLoad, String>>>,
    commands: Sender<Command>,
    metrics: Arc<QueueMetrics>,
    history: HistoryHandle,
    config_events: Arc<Mutex<Vec<ConfigEvent>>>,
    browsing_data_size: Arc<Mutex<Option<u64>>>,
    quit_cleanup_marker: std::path::PathBuf,
    previous_quit_cleanup_incomplete: bool,
    browsing_data_requested_at: Mutex<Option<std::time::Instant>>,
    browsing_data_measurement_pending: Arc<AtomicBool>,
}

pub(crate) struct StartupData {
    pub(crate) download_history: Vec<elaris_core::downloads::Download>,
    pub(crate) bookmarks: Bookmarks,
    pub(crate) passport: LoadedPassport,
}

/// The profile's Passport as launch found it.
pub(crate) struct LoadedPassport {
    pub(crate) passport: Passport,
    /// False when the file is from a newer Elaris, which this one must not overwrite.
    pub(crate) writable: bool,
    /// Made this launch, so its first stamp is newly awarded.
    pub(crate) created: bool,
}

pub(crate) enum ConfigEvent {
    Saved(Result<(), String>),
    /// Boxed because the loaded settings dwarf the other variant.
    Reloaded(Result<Box<ConfigLoad>, String>),
}

impl Storage {
    pub(crate) fn open(paths: Paths) -> io::Result<Self> {
        crate::startup_perf::measure_once("profile_directory_initialization", || {
            paths.create_directories()?;
            elaris_core::context::adopt_storage(&paths, |path, bytes| {
                session::create_private_atomic(path, bytes, "layout")
            })
        })?;
        let config_load = Some(crate::startup_perf::measure_once(
            "configuration_load",
            || config::load_or_create(&paths.config_file),
        ));
        let quit_cleanup_marker = paths.application_dir.join("quit-cleanup-pending");
        let previous_quit_cleanup_incomplete = quit_cleanup_marker.exists();
        let (session, session_writable) =
            match crate::startup_perf::measure_once("session_deserialization", || {
                session::load_sessions(&paths.session_file)
            }) {
                Ok(session) => (session, true),
                Err(error) => {
                    elaris_core::log::warn!(
                        "storage",
                        "leaving unreadable session untouched {}: {error}",
                        display_path(&paths.session_file)
                    );
                    (None, false)
                }
            };
        let (commands, receiver) = mpsc::channel();
        let metrics = Arc::new(QueueMetrics {
            report: elaris_core::dev::var("ELARIS_STORAGE_PERF").is_some(),
            ..QueueMetrics::default()
        });
        let shared = Arc::new(SharedHistory::default());
        let worker_shared = Arc::clone(&shared);
        let config_events = Arc::new(Mutex::new(Vec::new()));
        let worker_config_events = Arc::clone(&config_events);
        let browsing_data_size = Arc::new(Mutex::new(None));
        let worker_browsing_data_size = Arc::clone(&browsing_data_size);
        let browsing_data_measurement_pending = Arc::new(AtomicBool::new(false));
        let worker_browsing_data_measurement_pending =
            Arc::clone(&browsing_data_measurement_pending);
        let worker_metrics = Arc::clone(&metrics);
        let worker_paths = paths.clone();
        let startup_data = Arc::new(Mutex::new(None));
        let worker_startup_data = Arc::clone(&startup_data);
        let bookmarks_save_error = SaveError::default();
        let worker_bookmarks_save_error = Arc::clone(&bookmarks_save_error);
        let worker = std::thread::Builder::new()
            .name("elaris-storage".to_owned())
            .spawn(move || {
                run_worker(
                    receiver,
                    worker_shared,
                    ProfileFiles {
                        paths: worker_paths,
                        startup_data: worker_startup_data,
                        bookmarks_save_error: worker_bookmarks_save_error,
                    },
                    worker_config_events,
                    worker_metrics,
                    worker_browsing_data_size,
                    worker_browsing_data_measurement_pending,
                );
            })?;
        register_worker(commands.clone(), Arc::clone(&metrics), worker);
        Ok(Self {
            session: Mutex::new(session),
            session_writable: AtomicBool::new(session_writable),
            startup_data,
            startup_data_applied: AtomicBool::new(false),
            startup_download_history_clear: Mutex::new(None),
            bookmarks_path: paths.bookmarks_file,
            bookmarks_save_error,
            config_load: Mutex::new(config_load),
            commands: commands.clone(),
            metrics: Arc::clone(&metrics),
            history: HistoryHandle {
                commands,
                metrics,
                shared,
            },
            config_events,
            browsing_data_size,
            quit_cleanup_marker,
            previous_quit_cleanup_incomplete,
            browsing_data_requested_at: Mutex::new(None),
            browsing_data_measurement_pending,
        })
    }

    /// Launch data read on the storage thread, once.
    pub(crate) fn take_startup_data(&self) -> Option<StartupData> {
        let mut data = self
            .startup_data
            .lock()
            .expect("startup storage data lock poisoned")
            .take()?;
        if let Some(since) = *self
            .startup_download_history_clear
            .lock()
            .expect("download history startup clear lock poisoned")
        {
            data.download_history
                .retain(|download| since.is_some_and(|since| download.started_at < since));
        }
        Some(data)
    }

    pub(crate) fn mark_startup_data_applied(&self) {
        self.startup_data_applied.store(true, Ordering::Release);
    }

    pub(crate) fn startup_data_applied(&self) -> bool {
        self.startup_data_applied.load(Ordering::Acquire)
    }

    pub(crate) fn clear_startup_download_history(&self, since: Option<std::time::SystemTime>) {
        let mut requested = self
            .startup_download_history_clear
            .lock()
            .expect("download history startup clear lock poisoned");
        *requested = Some(match (*requested, since) {
            (Some(None), _) | (_, None) => None,
            (Some(Some(previous)), Some(current)) => Some(previous.min(current)),
            (None, since) => since,
        });
    }

    pub(crate) fn save_download_history(&self, encoded: String) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveDownloads(encoded))
            .map_err(|_| "download history storage worker has stopped".to_owned())
    }

    pub(crate) fn save_bookmarks(&self, encoded: String) -> Result<(), String> {
        let (finished, pending) = mpsc::channel();
        self.enqueue_bookmarks(encoded, Some(finished))?;
        pending
            .recv()
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())?
    }

    pub(crate) fn save_bookmark_details(&self, encoded: String) -> Result<(), String> {
        self.enqueue_bookmarks(encoded, None)
    }

    fn enqueue_bookmarks(
        &self,
        encoded: String,
        finished: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveBookmarks(encoded, finished))
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())
    }

    pub(crate) fn bookmarks_path(&self) -> &std::path::Path {
        &self.bookmarks_path
    }

    pub(crate) fn bookmarks_save_error(&self) -> Option<String> {
        self.bookmarks_save_error
            .lock()
            .expect("bookmark storage status lock")
            .clone()
    }

    /// The explicit reload runs after any preceding save requests.
    pub(crate) fn reload_bookmarks(&self, previous: Bookmarks) -> Result<Bookmarks, String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(
                &self.commands,
                Command::ReloadBookmarks(Box::new(previous), finished),
            )
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())?;
        pending
            .recv()
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())?
    }

    pub(crate) fn save_passport(&self, encoded: String) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SavePassport(encoded))
            .map_err(|_| "passport storage worker has stopped".to_owned())
    }

    pub(crate) fn take_sessions(&self) -> Option<Vec<Session>> {
        self.session.lock().expect("session lock poisoned").take()
    }

    pub(crate) fn history(&self) -> &HistoryHandle {
        &self.history
    }

    pub(crate) fn take_config_load(&self) -> Option<Result<ConfigLoad, String>> {
        self.config_load
            .lock()
            .expect("configuration load lock poisoned")
            .clone()
    }

    pub(crate) fn save_setting(&self, change: SettingsChange) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveSetting(change))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    pub(crate) fn save_permission(
        &self,
        origin: String,
        kind: PermissionKind,
        state: PermissionState,
    ) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SavePermission(origin, kind, state))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    pub(crate) fn save_autoplay(
        &self,
        origin: String,
        policy: Option<elaris_core::permissions::AutoplayPolicy>,
    ) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveAutoplay(origin, policy))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    pub(crate) fn reload_configuration(&self) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::ReloadConfig)
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    pub(crate) fn take_config_events(&self) -> Vec<ConfigEvent> {
        std::mem::take(
            &mut *self
                .config_events
                .lock()
                .expect("configuration event lock poisoned"),
        )
    }

    /// Requests an asynchronous size measurement of the web profile and browsing history.
    pub(crate) fn request_browsing_data_size(&self) {
        const REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);
        let now = std::time::Instant::now();
        let mut requested_at = self
            .browsing_data_requested_at
            .lock()
            .expect("browsing data request lock poisoned");
        if requested_at.is_some_and(|previous| now.duration_since(previous) < REFRESH_INTERVAL) {
            return;
        }
        if self
            .browsing_data_measurement_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        *requested_at = Some(now);
        if self
            .metrics
            .enqueue(&self.commands, Command::MeasureBrowsingData)
            .is_err()
        {
            self.browsing_data_measurement_pending
                .store(false, Ordering::Release);
            *requested_at = None;
        }
    }

    pub(crate) fn browsing_data_size(&self) -> Option<u64> {
        *self
            .browsing_data_size
            .lock()
            .expect("browsing data size lock poisoned")
    }

    pub(crate) fn save_sessions_for_launch(
        &self,
        sessions: Vec<Session>,
        restore_on_launch: bool,
    ) -> Result<(), String> {
        self.ensure_session_writable()?;
        self.metrics
            .enqueue(
                &self.commands,
                Command::SaveSessions(sessions, restore_on_launch, None, std::time::Instant::now()),
            )
            .map_err(|_| "session storage worker has stopped".to_owned())
    }

    /// Keeps the saved sessions exactly as they are. Used when a window refuses one it cannot
    /// restore, since the next save would otherwise replace it with an empty session.
    pub(crate) fn hold_session_file(&self) {
        self.session_writable.store(false, Ordering::Release);
    }

    fn ensure_session_writable(&self) -> Result<(), String> {
        if self.session_writable.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("the existing session could not be used and will not be overwritten".to_owned())
        }
    }

    /// Waits for the atomic replacement before an emptied window can close.
    pub(crate) fn commit_merged_session(&self, sessions: Vec<Session>) -> Result<(), String> {
        self.ensure_session_writable()?;
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(
                &self.commands,
                Command::SaveSessions(sessions, true, Some(finished), std::time::Instant::now()),
            )
            .map_err(|_| "session storage worker has stopped".to_owned())?;
        pending
            .recv()
            .map_err(|_| "session storage worker has stopped".to_owned())?
    }

    #[cfg(test)]
    pub(crate) fn save_session(&self, session: Session) -> Result<(), String> {
        self.save_sessions_for_launch(vec![session], true)
    }

    /// Give pending saves a chance to finish before the native host exits.
    pub(crate) fn flush_on_close(&self) -> Result<(), String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(&self.commands, Command::Flush(finished))
            .map_err(|_| "storage worker has stopped".to_owned())?;
        pending
            .recv_timeout(STORAGE_FLUSH_TIMEOUT)
            .map_err(|error| format!("waiting for pending storage writes: {error}"))
    }

    /// Queues a write-ordering barrier without waiting for the storage worker.
    pub(crate) fn queue_close_flush(&self) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::FlushBarrier)
            .map_err(|_| "storage worker has stopped".to_owned())
    }

    pub(crate) fn previous_quit_cleanup_incomplete(&self) -> bool {
        self.previous_quit_cleanup_incomplete
    }

    pub(crate) fn mark_quit_cleanup_pending(&self) -> io::Result<()> {
        session::write_private_atomic(&self.quit_cleanup_marker, b"pending\n", "quit cleanup")
    }

    pub(crate) fn mark_quit_cleanup_complete(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.quit_cleanup_marker) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    /// Queue after normal saves so they cannot overwrite the on-quit clear.
    pub(crate) fn clear_on_quit(&self, history: bool, downloads: bool) -> Result<(), String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(
                &self.commands,
                Command::ClearOnQuit(history, downloads, finished),
            )
            .map_err(|_| "browsing data storage worker has stopped".to_owned())?;
        pending
            .recv_timeout(STORAGE_FLUSH_TIMEOUT)
            .map_err(|error| format!("waiting for browsing data storage: {error}"))?
    }

    pub(crate) fn set_notify(&self, notify: Notify) {
        let _ = self.history.shared.notify.set(notify);
        let ready = self
            .startup_data
            .lock()
            .expect("startup storage data lock poisoned")
            .is_some();
        if ready {
            super::history_cache::notify(&self.history.shared);
        }
    }

    #[cfg(test)]
    pub(crate) fn queue_metrics(&self) -> QueueMetricsSnapshot {
        self.metrics.snapshot()
    }
}

#[cfg(test)]
impl Storage {
    pub(crate) fn startup_data_ready(&self) -> bool {
        self.startup_data
            .lock()
            .expect("startup storage data lock poisoned")
            .is_some()
    }

    pub(crate) fn wait_startup_data(&self) -> Option<StartupData> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(data) = self.take_startup_data() {
                return Some(data);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "storage worker did not finish launch data loading"
            );
            std::thread::yield_now();
        }
    }

    pub(crate) fn take_bookmarks(&self) -> Option<Bookmarks> {
        self.wait_startup_data().map(|data| data.bookmarks)
    }

    pub(crate) fn take_passport(&self) -> Option<LoadedPassport> {
        self.wait_startup_data().map(|data| data.passport)
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        let _ = self.metrics.enqueue(&self.commands, Command::Shutdown);
        #[cfg(test)]
        {
            // Tests can remove their temporary profile as soon as Storage is dropped.
            let worker = {
                let mut workers = WORKERS
                    .lock()
                    .expect("storage worker registry lock poisoned");
                workers
                    .iter()
                    .position(|worker| Arc::ptr_eq(&worker.metrics, &self.metrics))
                    .map(|index| workers.swap_remove(index))
            };
            if let Some(worker) = worker {
                worker.thread.join().expect("storage worker completes");
            }
        }
    }
}

/// Reads the Passport, or creates and saves one on first launch. Nothing here stops the browser
/// from starting: an unreadable file is kept aside and replaced, and a file from a newer Elaris is
/// left untouched while this run uses a Passport it doesn't save.
pub(super) fn load_passport(path: &std::path::Path) -> LoadedPassport {
    let create = || {
        Passport::new(
            PassportId::generate(),
            elaris_core::passport::now(),
            env!("ELARIS_BUILD_VERSION"),
        )
    };
    let passport = match Passport::load(path) {
        Ok(Some(passport)) => {
            return LoadedPassport {
                passport,
                writable: true,
                created: false,
            };
        }
        Ok(None) => create(),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            elaris_core::log::warn!(
                "storage",
                "Passport {} is from a newer Elaris ({error}); it is left as it is",
                display_path(path)
            );
            return LoadedPassport {
                passport: create(),
                writable: false,
                created: false,
            };
        }
        Err(error) => {
            let aside = path.with_file_name("passport.unreadable.json");
            match std::fs::rename(path, &aside) {
                Ok(()) => elaris_core::log::warn!(
                    "storage",
                    "Passport {} could not be read ({error}); kept as {}",
                    display_path(path),
                    display_path(&aside)
                ),
                Err(rename) => elaris_core::log::warn!(
                    "storage",
                    "Passport {} could not be read ({error}) or kept aside ({rename})",
                    display_path(path)
                ),
            }
            create()
        }
    };
    if let Err(error) =
        super::session::write_private_atomic(path, passport.encode().as_bytes(), "passport")
    {
        elaris_core::log::error!("storage", "could not save the new Passport: {error}");
    }
    LoadedPassport {
        passport,
        writable: true,
        created: true,
    }
}
