// SPDX-License-Identifier: GPL-3.0-only

//! The `Storage` handle the app uses to read launch state and queue asynchronous saves.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use elaris_core::bookmarks::Bookmarks;
use elaris_core::config::{ConfigChange, ConfigLoad, ResetScope};
use elaris_core::context::ProfileId;
use elaris_core::downloads::Download;
use elaris_core::passport::{Passport, PassportId};
use elaris_core::paths::{Paths, display_path};
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::SettingsChange;

use super::bookmarks::SaveError;
use super::config_saves::{ConfigSaves, UnsavedConfig};
use super::history::{DownloadClear, HistoryHandle};
use super::history_cache::{Notify, SharedHistory};
use super::queue::QueueMetrics;
#[cfg(test)]
use super::queue::QueueMetricsSnapshot;
use super::session;
use super::session_saves::Snapshot;
#[cfg(test)]
use super::worker::WORKERS;
use super::worker::{Command, ProfileFiles, register_worker, run_worker};
use elaris_session::{Session, WindowSessions};

pub(crate) const STORAGE_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

fn quit_cleanup_marker(paths: &Paths) -> std::path::PathBuf {
    paths.application_dir.join("quit-cleanup-pending")
}

fn history_cleared_marker(directory: &std::path::Path, profile: u64) -> std::path::PathBuf {
    directory.join(format!("session-cleared-{profile}"))
}

pub(crate) struct Storage {
    #[cfg(test)]
    pub(super) join_on_drop: bool,
    skipped_windows: Mutex<Vec<Session>>,
    pub(crate) space_catalog: Arc<elaris_session::SpaceCatalog>,
    session: Mutex<Option<Vec<Session>>>,
    session_migration: SessionMigration,
    /// Exists once a session file holding every profile's windows has been saved.
    session_migration_marker: std::path::PathBuf,
    application_dir: std::path::PathBuf,
    session_file: std::path::PathBuf,
    /// Cleared when the saved sessions cannot be used, so the file is never replaced by saves
    /// that did not come from it.
    session_writable: Arc<AtomicBool>,
    startup_data: Arc<Mutex<Option<StartupData>>>,
    startup_data_applied: AtomicBool,
    bookmarks_path: std::path::PathBuf,
    bookmarks_save_error: SaveError,
    config_load: Mutex<Option<Result<ConfigLoad, String>>>,
    commands: Sender<Command>,
    metrics: Arc<QueueMetrics>,
    history: HistoryHandle,
    config: Arc<Mutex<ConfigState>>,
    /// How many changes to the configuration were queued.
    config_writes: AtomicU64,
    browsing_data_size: Arc<Mutex<Option<u64>>>,
    quit_cleanup_marker: std::path::PathBuf,
    previous_quit_cleanup_incomplete: bool,
    browsing_data_requested_at: Mutex<Option<std::time::Instant>>,
    browsing_data_measurement_pending: Arc<AtomicBool>,
}

/// How far moving every profile's saved windows into the default profile's session file has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionMigration {
    /// The windows still live in each profile's own file.
    Pending,
    /// The merged file is saved, but its completion is not recorded.
    Unrecorded,
    /// Nothing to do. Also when the session file could not be read.
    Done,
    /// The migration completed, yet the merged file is gone, or a build from before it wrote its
    /// own file there. Nothing reopens unless the user asks.
    SnapshotLost,
}

pub(crate) struct StartupData {
    pub(crate) download_history: Arc<Vec<Download>>,
    pub(crate) bookmarks: Bookmarks,
    pub(crate) passport: LoadedPassport,
}

/// The profile's Passport as launch found it.
pub(crate) struct LoadedPassport {
    pub(crate) passport: Passport,
    /// False for a newer Passport or one we couldn't preserve for recovery.
    pub(crate) writable: bool,
    /// Made this launch, so its first stamp is newly awarded.
    pub(crate) created: bool,
}

#[derive(Default)]
pub(super) struct ConfigState {
    /// Each with how many changes were queued when it was asked for: see
    /// [`Storage::config_changed_since`].
    pub(super) reloads: Vec<(Result<ConfigLoad, String>, u64)>,
    pub(super) save_issue: Option<Arc<str>>,
    /// Why what every profile shares is unsaved.
    pub(super) sharing_issue: Option<Arc<str>>,
    pub(super) pending_gpc_writes: usize,
    requested_gpc: bool,
}

pub(crate) struct ConfigUpdates {
    pub(crate) reloads: Vec<(Result<ConfigLoad, String>, u64)>,
    pub(crate) save_issue: Option<Arc<str>>,
}

impl Storage {
    #[cfg(test)]
    pub(crate) fn open(paths: Paths) -> io::Result<Self> {
        let cutoff = Self::last_history_clear(&paths, elaris_core::context::ProfileId::DEFAULT);
        Self::open_holding(paths, Arc::default(), (), None, cutoff)
    }

    pub(crate) fn last_history_clear(
        home: &Paths,
        profile: elaris_core::context::ProfileId,
    ) -> Option<u64> {
        history_cleared_marker(&home.application_dir, profile.raw())
            .metadata()
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs())
    }

    /// Opens storage whose worker keeps `held` until every queued write has finished, which can be
    /// after this handle drops. Configuration changes in `unsaved` are saved together before the
    /// file loads. Those that fail stay there and count over what the file says.
    pub(crate) fn open_holding(
        paths: Paths,
        unsaved: Arc<UnsavedConfig>,
        held: impl Send + 'static,
        global_privacy_control: Option<Arc<AtomicBool>>,
        last_history_clear: Option<u64>,
    ) -> io::Result<Self> {
        crate::startup_perf::measure_once("profile_directory_initialization", || {
            paths.create_directories()?;
            elaris_core::context::adopt_storage(&paths, |path, bytes| {
                session::create_private_atomic(path, bytes, "layout")
            })
        })?;
        let mut config_saves = ConfigSaves::new(paths.config_file.clone(), unsaved);
        let config_load =
            crate::startup_perf::measure_once("configuration_load", || config_saves.open());
        if let Some(choice) = &global_privacy_control {
            choice.store(
                config_load
                    .as_ref()
                    .is_ok_and(|load| load.settings.global_privacy_control),
                Ordering::Relaxed,
            );
        }
        let quit_cleanup_marker = quit_cleanup_marker(&paths);
        let previous_quit_cleanup_incomplete = quit_cleanup_marker.exists();
        let session_migration_marker = paths.application_dir.join("session-migrated");
        // A marker that cannot be checked counts as present, so old files are never replayed.
        let migrated = !matches!(session_migration_marker.try_exists(), Ok(false));
        let migration = |merged| match (migrated, merged) {
            (true, true) => SessionMigration::Done,
            (true, false) => SessionMigration::SnapshotLost,
            (false, true) => SessionMigration::Unrecorded,
            (false, false) => SessionMigration::Pending,
        };
        let saved = crate::startup_perf::measure_once("session_deserialization", || {
            session::load_sessions(&paths.session_file)
        });
        let space_catalog = saved
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map(|windows| Arc::clone(&windows.catalog))
            .unwrap_or_default();
        let (session, skipped_windows, session_migration, session_writable) = match saved {
            Ok(Some(saved)) if !saved.restore_on_launch => {
                let mut skipped = saved.windows;
                skipped.extend(saved.skipped);
                (None, skipped, migration(saved.merged), true)
            }
            Ok(Some(saved)) => (
                (!saved.windows.is_empty()).then_some(saved.windows),
                saved.skipped,
                migration(saved.merged),
                true,
            ),
            Ok(None) if migrated => (None, Vec::new(), SessionMigration::SnapshotLost, true),
            Ok(None) => (None, Vec::new(), SessionMigration::Pending, true),
            Err(error) => {
                elaris_core::log::warn!(
                    "storage",
                    "leaving unreadable session untouched {}: {error}",
                    display_path(&paths.session_file)
                );
                (None, Vec::new(), SessionMigration::Done, false)
            }
        };
        let session_writable = Arc::new(AtomicBool::new(session_writable));
        let worker_session_writable = Arc::clone(&session_writable);
        let (commands, receiver) = mpsc::channel();
        let metrics = Arc::new(QueueMetrics {
            report: elaris_core::dev::var("ELARIS_STORAGE_PERF").is_some(),
            ..QueueMetrics::default()
        });
        let mut history = SharedHistory::default();
        history.snapshot.get_mut().unwrap().last_clear = last_history_clear;
        let shared = Arc::new(history);
        let worker_shared = Arc::clone(&shared);
        let config = Arc::new(Mutex::new(ConfigState::default()));
        let worker_config = Arc::clone(&config);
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
                let _held = held;
                run_worker(
                    receiver,
                    worker_shared,
                    ProfileFiles {
                        paths: worker_paths,
                        config_saves,
                        global_privacy_control,
                        startup_data: worker_startup_data,
                        bookmarks_save_error: worker_bookmarks_save_error,
                        session_writable: worker_session_writable,
                    },
                    worker_config,
                    worker_metrics,
                    worker_browsing_data_size,
                    worker_browsing_data_measurement_pending,
                );
            })?;
        register_worker(commands.clone(), Arc::clone(&metrics), worker);
        Ok(Self {
            #[cfg(test)]
            join_on_drop: true,
            skipped_windows: Mutex::new(skipped_windows),
            space_catalog,
            session: Mutex::new(session),
            session_migration,
            session_migration_marker,
            application_dir: paths.application_dir,
            session_file: paths.session_file,
            session_writable,
            startup_data,
            startup_data_applied: AtomicBool::new(false),
            bookmarks_path: paths.bookmarks_file,
            bookmarks_save_error,
            config_load: Mutex::new(Some(config_load)),
            commands: commands.clone(),
            metrics: Arc::clone(&metrics),
            history: HistoryHandle {
                commands,
                metrics,
                shared,
            },
            config,
            config_writes: AtomicU64::new(0),
            browsing_data_size,
            quit_cleanup_marker,
            previous_quit_cleanup_incomplete,
            browsing_data_requested_at: Mutex::new(None),
            browsing_data_measurement_pending,
        })
    }

    /// Launch data read on the storage thread, once.
    pub(crate) fn take_startup_data(&self) -> Option<StartupData> {
        self.startup_data
            .lock()
            .expect("startup storage data lock poisoned")
            .take()
    }

    pub(crate) fn mark_startup_data_applied(&self) {
        let _ = self
            .metrics
            .enqueue(&self.commands, Command::StartupApplied);
        self.startup_data_applied.store(true, Ordering::Release);
    }

    pub(crate) fn startup_data_applied(&self) -> bool {
        self.startup_data_applied.load(Ordering::Acquire)
    }

    /// Clears saved downloads after every write already queued. Only clearing all of them replaces
    /// a file that could not be read, as nothing is known about when its records started. The
    /// answer comes from the returned receiver, which disconnects when the worker is gone. Rows
    /// leave the list through [`HistoryHandle::cleared_downloads`].
    pub(crate) fn clear_download_history(
        &self,
        clear: DownloadClear,
    ) -> Receiver<Result<(), String>> {
        let (finished, answer) = mpsc::channel();
        if self
            .metrics
            .enqueue(&self.commands, Command::ClearDownloads(clear, finished))
            .is_err()
        {
            elaris_core::log::error!("storage", "download history storage worker has stopped");
        }
        answer
    }

    pub(crate) fn save_download_history(&self, downloads: Vec<Download>) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveDownloads(downloads))
            .map_err(|_| "download history storage worker has stopped".to_owned())
    }

    pub(crate) fn save_bookmarks(&self, encoded: String) -> Result<(), String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(&self.commands, Command::SaveBookmarks(encoded, finished))
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())?;
        pending
            .recv()
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())?
    }

    /// Publish an edit on the profile worker even if its window has gone away.
    /// Finish any details handed off by closing windows before the next flush.
    pub(crate) fn save_bookmark_edit(
        &self,
        tree: Bookmarks,
        finish: impl FnOnce(Result<Bookmarks, String>) -> Option<Arc<Bookmarks>> + Send + 'static,
    ) -> Result<(), String> {
        let edit = move |file: &mut super::bookmarks::BookmarkFile| {
            let saved = file.save(tree.encode_toml(), true);
            if let Some(details) = finish(saved.map(|()| tree)) {
                let _ = file.save(details.encode_toml(), false);
            }
        };
        self.metrics
            .enqueue(&self.commands, Command::EditBookmarks(Box::new(edit)))
            .map_err(|_| "Bookmarks storage worker has stopped".to_owned())
    }

    pub(crate) fn save_bookmark_details(&self, bookmarks: Arc<Bookmarks>) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveBookmarkDetails(bookmarks))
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

    pub(crate) fn record_launch(
        &self,
        version: &'static str,
        on_upgrade: impl FnOnce() + Send + 'static,
    ) {
        let command = Command::RecordLaunch(version, Box::new(on_upgrade));
        if self.metrics.enqueue(&self.commands, command).is_err() {
            elaris_core::log::warn!(
                "storage",
                "cannot record launch: storage worker has stopped"
            );
        }
    }

    pub(crate) fn take_sessions(&self) -> Option<Vec<Session>> {
        self.session.lock().expect("session lock poisoned").take()
    }

    pub(crate) fn take_skipped_windows(&self) -> Vec<Session> {
        std::mem::take(&mut *self.skipped_windows.lock().expect("session lock poisoned"))
    }

    pub(crate) fn session_migration(&self) -> SessionMigration {
        self.session_migration
    }

    /// Records that the merged session file is saved. Call only once that write is durable.
    pub(crate) fn record_session_migration(&self) -> io::Result<()> {
        session::write_private_atomic(
            &self.session_migration_marker,
            b"complete\n",
            "session migration",
        )
    }

    /// Keeps a second name for the session file before saves replace it, one for each version of
    /// the file however many launches find it. A name taken by anything else is left alone.
    pub(crate) fn keep_unmerged_session(&self) -> io::Result<()> {
        let source = std::fs::symlink_metadata(&self.session_file)?;
        let written = source
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut name = format!("session-unmerged-{written}.json");
        for copy in 1_u64.. {
            let kept = self.session_file.with_file_name(&name);
            match std::fs::hard_link(&self.session_file, &kept) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result,
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let taken = std::fs::symlink_metadata(&kept)?;
                if (taken.dev(), taken.ino()) == (source.dev(), source.ino()) {
                    return Ok(());
                }
            }
            #[cfg(windows)]
            if std::fs::symlink_metadata(&kept)?.is_file()
                && same_file::is_same_file(&self.session_file, &kept)?
            {
                return Ok(());
            }
            name = format!("session-unmerged-{written}-{copy}.json");
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// Records that `profile`'s history was cleared, so windows saved before profiles shared one
    /// session file never bring its regular tabs back. Never undone: those files stay on disk.
    pub(crate) fn record_history_cleared(&self, profile: u64) -> io::Result<()> {
        session::write_private_atomic(
            &history_cleared_marker(&self.application_dir, profile),
            b"cleared\n",
            "session cleared",
        )
    }

    /// Whether `profile`'s history was ever cleared. A marker that cannot be checked counts as
    /// present.
    pub(crate) fn history_cleared(&self, profile: u64) -> bool {
        !matches!(
            history_cleared_marker(&self.application_dir, profile).try_exists(),
            Ok(false)
        )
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

    /// The default profile an older version saved, until its starting Space is on disk.
    pub(crate) fn legacy_default_profile(&self) -> Option<ProfileId> {
        self.config_load
            .lock()
            .expect("configuration load lock poisoned")
            .as_ref()?
            .as_ref()
            .ok()?
            .legacy_default_profile
    }

    /// Order the cleanup with other settings writes, including any awaiting a retry.
    pub(crate) fn retire_legacy_default_profile(&self) -> Result<(), String> {
        let mut loaded = self
            .config_load
            .lock()
            .expect("configuration load lock poisoned");
        if let Some(Ok(load)) = loaded.as_mut()
            && let Some(profile) = load.legacy_default_profile
        {
            self.save_configuration(ConfigChange::RetireDefaultProfile(profile))?;
            load.legacy_default_profile = None;
        }
        Ok(())
    }

    pub(crate) fn save_setting(&self, change: SettingsChange) -> Result<(), String> {
        // Hold the lock through enqueue so even a fast completion observes the pending write.
        let request = match change {
            SettingsChange::GlobalPrivacyControl(enabled) => Some((
                self.config.lock().expect("configuration lock poisoned"),
                enabled,
            )),
            _ => None,
        };
        self.save_configuration(ConfigChange::Setting(change))?;
        if let Some((mut config, enabled)) = request {
            config.pending_gpc_writes += 1;
            config.requested_gpc = enabled;
        }
        Ok(())
    }

    pub(crate) fn replace_filters(
        &self,
        expected: String,
        filters: String,
    ) -> Result<Receiver<Result<(), String>>, String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(
                &self.commands,
                Command::ReplaceFilters(expected, filters, finished),
            )
            .map_err(|_| "Configuration storage worker has stopped".to_owned())?;
        self.config_writes.fetch_add(1, Ordering::Release);
        Ok(pending)
    }

    pub(crate) fn pending_gpc(&self) -> Option<bool> {
        let config = self.config.lock().expect("configuration lock poisoned");
        (config.pending_gpc_writes > 0).then_some(config.requested_gpc)
    }

    /// Queues a write of what every profile shares, reported like this profile's own saves.
    pub(crate) fn save_sharing(
        &self,
        sharing: Arc<crate::profiles::Sharing>,
    ) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::SaveSharing(sharing))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    pub(crate) fn save_permission(
        &self,
        origin: String,
        kind: PermissionKind,
        state: PermissionState,
    ) -> Result<(), String> {
        self.save_configuration(ConfigChange::Permission(origin, kind, state))
    }

    pub(crate) fn save_autoplay(
        &self,
        origin: String,
        policy: Option<elaris_core::permissions::AutoplayPolicy>,
    ) -> Result<(), String> {
        self.save_configuration(ConfigChange::Autoplay(origin, policy))
    }

    /// Queues a change to the configuration. Counted after it is queued, so a reload queued
    /// before it always sees the count move.
    fn save_configuration(&self, change: ConfigChange) -> Result<(), String> {
        let queued = self
            .metrics
            .enqueue(&self.commands, Command::SaveConfig(change))
            .map_err(|_| "configuration storage worker has stopped".to_owned());
        self.config_writes.fetch_add(1, Ordering::Release);
        queued
    }

    /// Whether the configuration changed since `writes` changes were queued, which a reload asked
    /// for then may have missed.
    pub(crate) fn config_changed_since(&self, writes: u64) -> bool {
        self.config_writes.load(Ordering::Acquire) != writes
    }

    pub(crate) fn reload_configuration(&self) -> Result<(), String> {
        let writes = self.config_writes.load(Ordering::Acquire);
        self.metrics
            .enqueue(&self.commands, Command::ReloadConfig(writes, None))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    /// Restores the default settings in `scope`, keeping site permissions, custom search providers
    /// and custom filters, then reloads the file. A reload asked for earlier may have missed it.
    pub(crate) fn reset_settings(&self, scope: ResetScope) -> Result<(), String> {
        let writes = self.config_writes.fetch_add(1, Ordering::AcqRel) + 1;
        self.metrics
            .enqueue(&self.commands, Command::ReloadConfig(writes, Some(scope)))
            .map_err(|_| "configuration storage worker has stopped".to_owned())
    }

    /// One window applies each reload to shared settings. Every window sees the last save result.
    pub(crate) fn take_config_updates(&self) -> ConfigUpdates {
        let mut config = self.config.lock().expect("configuration lock poisoned");
        ConfigUpdates {
            reloads: std::mem::take(&mut config.reloads),
            save_issue: config
                .save_issue
                .clone()
                .or_else(|| config.sharing_issue.clone()),
        }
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

    /// Queues a snapshot. The worker retries a failed write until it or a newer one is saved, and
    /// coalesces changes to the selected tab, titles and icons between writes.
    pub(crate) fn save_sessions_for_launch(&self, sessions: &WindowSessions) -> Result<(), String> {
        self.ensure_session_writable()?;
        self.metrics
            .enqueue(
                &self.commands,
                Command::SaveSessions(
                    Snapshot {
                        sessions: sessions.clone(),
                        queued_at: std::time::Instant::now(),
                    },
                    None,
                ),
            )
            .map_err(|_| "session storage worker has stopped".to_owned())
    }

    /// Keeps the saved sessions exactly as they are. Used when a window refuses one it cannot
    /// restore, since the next save would otherwise replace it with an empty session.
    pub(crate) fn hold_session_file(&self) {
        self.session_writable.store(false, Ordering::Release);
    }

    pub(crate) fn ensure_session_writable(&self) -> Result<(), String> {
        if self.session_writable.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("the existing session could not be used and will not be overwritten".to_owned())
        }
    }

    /// Waits for the atomic replacement before an emptied window can close.
    pub(crate) fn commit_merged_session(&self, sessions: &WindowSessions) -> Result<(), String> {
        self.ensure_session_writable()?;
        // An invalid window would make the whole merged file unreadable at the next launch.
        let mut windows = sessions.open().chain(sessions.skipped());
        if !windows.all(Session::is_supported) {
            return Err("a merged window is not valid".to_owned());
        }
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(
                &self.commands,
                Command::SaveSessions(
                    Snapshot {
                        sessions: sessions.clone(),
                        queued_at: std::time::Instant::now(),
                    },
                    Some(finished),
                ),
            )
            .map_err(|_| "session storage worker has stopped".to_owned())?;
        pending
            .recv()
            .map_err(|_| "session storage worker has stopped".to_owned())?
    }

    #[cfg(test)]
    pub(crate) fn save_session(&self, session: Session) -> Result<(), String> {
        self.save_sessions_for_launch(&std::iter::once(session).collect())
    }

    /// Waits for pending saves before the native host exits. An unsaved session is tried once
    /// without waiting, and its error returned if that fails.
    pub(crate) fn flush_on_close(&self) -> Result<(), String> {
        let (finished, pending) = mpsc::channel();
        self.metrics
            .enqueue(&self.commands, Command::Flush(finished))
            .map_err(|_| "storage worker has stopped".to_owned())?;
        pending
            .recv_timeout(STORAGE_FLUSH_TIMEOUT)
            .map_err(|error| format!("waiting for pending storage writes: {error}"))?
    }

    /// Queues a write-ordering barrier, which also retries an unsaved session, without waiting for
    /// the storage worker.
    pub(crate) fn queue_close_flush(&self) -> Result<(), String> {
        self.metrics
            .enqueue(&self.commands, Command::FlushBarrier)
            .map_err(|_| "storage worker has stopped".to_owned())
    }

    /// Keeps `held` until the writes queued so far have finished. `held` may own this handle.
    pub(crate) fn hold_until_written(&self, held: Box<dyn Send>) {
        // Tests join the worker as the last handle drops, which cannot happen on the worker.
        #[cfg(test)]
        if WORKERS
            .lock()
            .expect("storage worker registry lock poisoned")
            .iter()
            .any(|worker| Arc::ptr_eq(&worker.metrics, &self.metrics))
        {
            return;
        }
        let _ = self.metrics.enqueue(&self.commands, Command::Release(held));
    }

    pub(crate) fn previous_quit_cleanup_incomplete(&self) -> bool {
        self.previous_quit_cleanup_incomplete
    }

    pub(crate) fn mark_quit_cleanup_pending(&self) -> io::Result<()> {
        session::write_private_atomic(&self.quit_cleanup_marker, b"pending\n", "quit cleanup")
    }

    pub(crate) fn mark_missed_quit_cleanup(paths: &Paths) -> io::Result<()> {
        session::write_private_atomic(&quit_cleanup_marker(paths), b"pending\n", "quit cleanup")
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

    #[cfg(test)]
    pub(crate) fn notifies(&self) -> bool {
        self.history.shared.notify.get().is_some()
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
    /// Takes the worker out of the registry, so dropping this handle returns without joining it, as
    /// it does outside tests.
    pub(crate) fn detach_worker(&self) -> std::thread::JoinHandle<()> {
        let mut workers = WORKERS
            .lock()
            .expect("storage worker registry lock poisoned");
        let index = workers
            .iter()
            .position(|worker| Arc::ptr_eq(&worker.metrics, &self.metrics))
            .expect("storage worker is registered");
        workers.swap_remove(index).thread
    }

    /// Stalls the worker, like a slow disk, until the returned sender is used or dropped.
    pub(crate) fn stall(&self) -> mpsc::Sender<()> {
        struct Stall(Receiver<()>);
        impl Drop for Stall {
            fn drop(&mut self) {
                let _ = self.0.recv();
            }
        }
        let (resume, stalled) = mpsc::channel();
        let command = Command::Release(Box::new(Stall(stalled)));
        assert!(self.metrics.enqueue(&self.commands, command).is_ok());
        resume
    }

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
        if self.join_on_drop {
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

// A hard link never replaces an earlier copy. The atomic save then replaces only the original name.
fn preserve_passport(path: &std::path::Path) -> io::Result<std::path::PathBuf> {
    let mut aside = path.with_file_name("passport.unreadable.json");
    let mut number = 1_u64;
    loop {
        match std::fs::hard_link(path, &aside) {
            Ok(()) => return Ok(aside),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && aside.symlink_metadata()?.is_file() =>
            {
                aside.set_file_name(format!("passport.unreadable.{number}.json"));
                number += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Use an in-memory Passport when the original must stay untouched.
pub(super) fn load_passport(path: &std::path::Path) -> LoadedPassport {
    let create = || {
        Passport::new(
            PassportId::generate(),
            elaris_core::passport::now(),
            env!("ELARIS_BUILD_VERSION"),
        )
    };
    let read_only = || LoadedPassport {
        passport: create(),
        writable: false,
        created: false,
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
            return read_only();
        }
        Err(error) => {
            match preserve_passport(path) {
                Ok(aside) => elaris_core::log::warn!(
                    "storage",
                    "Passport {} could not be read ({error}); kept as {}",
                    display_path(path),
                    display_path(&aside)
                ),
                Err(preserve) => {
                    elaris_core::log::warn!(
                        "storage",
                        "Passport {} could not be read ({error}) or kept aside ({preserve})",
                        display_path(path)
                    );
                    return read_only();
                }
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
