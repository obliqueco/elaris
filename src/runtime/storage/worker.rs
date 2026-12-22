// SPDX-License-Identifier: GPL-3.0-only

//! The storage worker thread: its command protocol, registry, and command loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;

use elaris_core::bookmarks::Bookmarks;
use elaris_core::config;
use elaris_core::history::{Cursor, History};
use elaris_core::paths::{Paths, display_path};
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::SettingsChange;

use super::bookmarks::{BookmarkFile, SaveError};
use super::browsing_data;
use super::history::{HistoryEvent, HistoryMutation};
use super::history_cache::{
    SharedHistory, notify, publish_history, refresh_history, update_search_cache,
};
use super::queue::QueueMetrics;
use super::session::{self, write_sessions_atomic};
use super::store::{ConfigEvent, StartupData, load_passport};
use elaris_session::Session;

pub(super) static WORKERS: Mutex<Vec<Worker>> = Mutex::new(Vec::new());
static REGISTER_EXIT: Once = Once::new();

pub(super) enum Command {
    RecordVisit(String, String),
    /// Another browser's history: `(url, title, last visited in µs, visit count)`.
    ImportHistory(Vec<(String, String, i64, i64)>),
    UpdateTitle(String, String),
    Search(String),
    HistoryPage(u64, u64, String, Option<Cursor>, bool),
    Archive(
        Vec<elaris_core::history::ArchivedTab>,
        i64,
        Option<Sender<bool>>,
    ),
    HistoryMutation(u64, HistoryMutation),
    SaveSessions(
        Vec<Session>,
        bool,
        Option<Sender<Result<(), String>>>,
        std::time::Instant,
    ),
    SaveSetting(SettingsChange),
    SavePermission(String, PermissionKind, PermissionState),
    SaveAutoplay(String, Option<elaris_core::permissions::AutoplayPolicy>),
    /// The download history as `download_history::encode` wrote it.
    SaveDownloads(String),
    SaveBookmarks(String, Option<Sender<Result<(), String>>>),
    ReloadBookmarks(Box<Bookmarks>, Sender<Result<Bookmarks, String>>),
    /// The Passport as `Passport::encode` wrote it.
    SavePassport(String),
    MeasureBrowsingData,
    ReloadConfig,
    ClearOnQuit(bool, bool, Sender<Result<(), String>>),
    Flush(Sender<()>),
    FlushBarrier,
    Shutdown,
}

pub(super) struct Worker {
    commands: Sender<Command>,
    pub(super) metrics: Arc<QueueMetrics>,
    pub(super) thread: JoinHandle<()>,
}

pub(super) fn register_worker(
    commands: Sender<Command>,
    metrics: Arc<QueueMetrics>,
    thread: JoinHandle<()>,
) {
    WORKERS
        .lock()
        .expect("storage worker registry lock poisoned")
        .push(Worker {
            commands,
            metrics,
            thread,
        });
    REGISTER_EXIT.call_once(|| {
        // SAFETY: the callback is a process-lifetime function with no captured state.
        unsafe {
            atexit(finish_workers_at_exit);
        }
    });
}

unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> i32;
}

extern "C" fn finish_workers_at_exit() {
    let workers = std::mem::take(
        &mut *WORKERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for worker in &workers {
        let _ = worker.metrics.enqueue(&worker.commands, Command::Shutdown);
    }
    for worker in workers {
        let _ = worker.thread.join();
    }
}

pub(super) struct ProfileFiles {
    pub(super) paths: Paths,
    pub(super) startup_data: Arc<Mutex<Option<StartupData>>>,
    pub(super) bookmarks_save_error: SaveError,
}

pub(super) fn run_worker(
    receiver: mpsc::Receiver<Command>,
    shared: Arc<SharedHistory>,
    files: ProfileFiles,
    config_events: Arc<Mutex<Vec<ConfigEvent>>>,
    metrics: Arc<QueueMetrics>,
    browsing_data_size: Arc<Mutex<Option<u64>>>,
    browsing_data_measurement_pending: Arc<AtomicBool>,
) {
    let ProfileFiles {
        paths,
        startup_data,
        bookmarks_save_error,
    } = files;
    let (mut bookmark_file, bookmarks) =
        crate::startup_perf::measure_once("bookmark_loading", || {
            BookmarkFile::open_with_error(&paths, bookmarks_save_error)
        });
    let Paths {
        history_file,
        profile_dir,
        session_file,
        config_file,
        download_history_file,
        passport_file,
        ..
    } = paths;
    let download_history = crate::startup_perf::measure_once("download_history_loading", || {
        elaris_core::download_history::load(&download_history_file).unwrap_or_else(|error| {
            elaris_core::log::warn!(
                "storage",
                "ignoring unreadable download history {}: {error}",
                display_path(&download_history_file)
            );
            Vec::new()
        })
    });
    let passport =
        crate::startup_perf::measure_once("passport_loading", || load_passport(&passport_file));
    *startup_data
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(StartupData {
        download_history,
        bookmarks,
        passport,
    });
    notify(&shared);

    let history = crate::startup_perf::measure_once("database_open_and_migrations", || {
        History::open(&history_file)
    });
    let mut history = match history {
        Ok(history) => Some(history),
        Err(error) => {
            elaris_core::log::error!(
                "storage",
                "cannot open history {}: {error}",
                display_path(&history_file)
            );
            None
        }
    };
    if let Some(history) = &history {
        refresh_history(history, &shared);
    }
    let mut pending_command = None;
    loop {
        let command = if let Some(command) = pending_command.take() {
            metrics.dequeued();
            command
        } else {
            match receiver.recv() {
                Ok(command) => {
                    metrics.dequeued();
                    command
                }
                Err(_) => break,
            }
        };
        match command {
            Command::RecordVisit(url, title) => {
                if let Some(history) = &history {
                    if let Err(error) = history.record_visit(&url, &title) {
                        elaris_core::log::warn!("storage", "cannot record history visit: {error}");
                    }
                    refresh_history(history, &shared);
                }
            }
            Command::ImportHistory(visits) => {
                if let Some(history) = &history {
                    let rows = visits
                        .iter()
                        .map(|(url, title, at, count)| (url.as_str(), title.as_str(), *at, *count));
                    if let Err(error) = history.import(rows) {
                        elaris_core::log::warn!("storage", "cannot import history: {error}");
                    }
                    refresh_history(history, &shared);
                }
            }
            Command::UpdateTitle(url, title) => {
                if let Some(history) = &history {
                    if let Err(error) = history.update_title(&url, &title) {
                        elaris_core::log::warn!("storage", "cannot update history title: {error}");
                    }
                    refresh_history(history, &shared);
                }
            }
            Command::Search(query) => {
                update_search_cache(history.as_ref(), &shared, query);
            }
            Command::Archive(tabs, time, done) => {
                let saved = history
                    .as_ref()
                    .is_some_and(|db| db.archive(&tabs, time).is_ok());
                if saved {
                    let mut snapshot = shared
                        .snapshot
                        .write()
                        .expect("history snapshot lock poisoned");
                    snapshot.revision = snapshot.revision.wrapping_add(1);
                } else {
                    elaris_core::log::warn!("storage", "could not save tab archive");
                }
                if let Some(done) = done {
                    let _ = done.send(saved);
                }
                notify(&shared);
            }
            Command::HistoryPage(window, revision, query, after, archive) => {
                if shared
                    .page_revisions
                    .lock()
                    .expect("history page revisions poisoned")
                    .get(&window)
                    != Some(&revision)
                {
                    continue;
                }
                if history.is_none() {
                    history = History::open(&history_file).ok();
                    if let Some(history) = &history {
                        refresh_history(history, &shared);
                    }
                }
                let result = history
                    .as_ref()
                    .and_then(|history| history.list_page(&query, after.as_ref(), archive).ok())
                    .ok_or_else(|| "Could not load browsing history.".to_owned());
                if shared
                    .page_revisions
                    .lock()
                    .expect("history page revisions poisoned")
                    .get(&window)
                    == Some(&revision)
                {
                    publish_history(&shared, HistoryEvent::Page(window, revision, result));
                }
            }
            Command::HistoryMutation(window, mutation) => {
                let result = history.as_ref().and_then(|history| {
                    let result = match &mutation {
                        HistoryMutation::Remove(urls) => history.remove_all(urls),
                        HistoryMutation::RemoveArchived(urls) => history.remove_archived(urls),
                        HistoryMutation::Clear => history.clear(),
                        HistoryMutation::ClearSince(since) => history.clear_since(*since),
                    };
                    if result.is_ok() {
                        // Deleted visits must disappear even from searches not requested again.
                        let mut snapshot = shared
                            .snapshot
                            .write()
                            .expect("history snapshot lock poisoned");
                        for entries in snapshot.searches.values_mut() {
                            entries.clear();
                        }
                        drop(snapshot);
                        refresh_history(history, &shared);
                    }
                    result.ok()
                });
                let message = match mutation {
                    HistoryMutation::Remove(_) => "Could not remove these addresses from history.",
                    HistoryMutation::RemoveArchived(_) => {
                        "Could not remove links from the archive."
                    }
                    HistoryMutation::Clear | HistoryMutation::ClearSince(_) => {
                        "Could not clear browsing history."
                    }
                };
                let active = shared
                    .active_windows
                    .lock()
                    .expect("history window registry poisoned")
                    .contains(&window);
                if active {
                    publish_history(
                        &shared,
                        HistoryEvent::Mutation(
                            window,
                            result.map(|()| mutation).ok_or_else(|| message.to_owned()),
                        ),
                    );
                }
            }
            Command::SaveSessions(sessions, restore_on_launch, None, queued_at) => {
                // Ordinary snapshots supersede adjacent snapshots. Keep the latest complete
                // multi-window state, but stop at every other storage command and at explicit
                // acknowledgements so ordering and transfer commit semantics remain intact.
                let mut latest = (sessions, restore_on_launch, queued_at);
                while let Ok(command) = receiver.try_recv() {
                    match command {
                        Command::SaveSessions(sessions, restore_on_launch, None, queued_at) => {
                            metrics.dequeued();
                            latest = (sessions, restore_on_launch, queued_at);
                        }
                        command => {
                            pending_command = Some(command);
                            break;
                        }
                    }
                }
                if let Err(error) = write_sessions_atomic(&session_file, &latest.0, latest.1)
                    .map_err(|error| format!("cannot save session: {error}"))
                {
                    elaris_core::log::error!("storage", "{error}");
                }
                metrics.session_write_finished(latest.2);
            }
            Command::SaveSessions(sessions, restore_on_launch, Some(finished), queued_at) => {
                let result = write_sessions_atomic(&session_file, &sessions, restore_on_launch)
                    .map_err(|error| format!("cannot save session: {error}"));
                metrics.session_write_finished(queued_at);
                let _ = finished.send(result);
            }
            Command::SaveSetting(change) => {
                let result = config::write_change(&config_file, &change);
                config_events
                    .lock()
                    .expect("configuration event lock poisoned")
                    .push(ConfigEvent::Saved(result));
                notify(&shared);
            }
            Command::SaveBookmarks(encoded, finished) => {
                let result = bookmark_file.save(encoded, finished.is_some());
                if let Some(finished) = finished {
                    let _ = finished.send(result);
                }
                notify(&shared);
            }
            Command::ReloadBookmarks(previous, finished) => {
                let result = bookmark_file
                    .reload(Some(&previous))
                    .map_err(|error| format!("Cannot reload bookmarks.toml: {error}"));
                let _ = finished.send(result);
            }
            Command::SavePassport(encoded) => {
                if let Err(error) =
                    session::write_private_atomic(&passport_file, encoded.as_bytes(), "passport")
                {
                    elaris_core::log::error!("storage", "could not save the Passport: {error}");
                }
            }
            Command::SaveDownloads(encoded) => {
                if let Err(error) = session::write_private_atomic(
                    &download_history_file,
                    encoded.as_bytes(),
                    "downloads",
                ) {
                    elaris_core::log::error!("storage", "could not save download history: {error}");
                }
            }
            Command::MeasureBrowsingData => {
                let profile_dir = profile_dir.clone();
                let history_file = history_file.clone();
                let download_history_file = download_history_file.clone();
                let browsing_data_size = Arc::clone(&browsing_data_size);
                let measurement_pending = Arc::clone(&browsing_data_measurement_pending);
                let measurement_shared = Arc::clone(&shared);
                if let Err(error) = std::thread::Builder::new()
                    .name("elaris-data-size".to_owned())
                    .spawn(move || {
                        let size = browsing_data::measure(
                            &profile_dir,
                            &history_file,
                            &download_history_file,
                        );
                        *browsing_data_size
                            .lock()
                            .expect("browsing data size lock poisoned") = Some(size);
                        measurement_pending.store(false, Ordering::Release);
                        notify(&measurement_shared);
                    })
                {
                    browsing_data_measurement_pending.store(false, Ordering::Release);
                    elaris_core::log::warn!(
                        "storage",
                        "cannot start browsing data size measurement: {error}"
                    );
                }
            }
            Command::SaveAutoplay(origin, policy) => {
                let result = config::write_autoplay(&config_file, &origin, policy);
                config_events
                    .lock()
                    .expect("configuration event lock poisoned")
                    .push(ConfigEvent::Saved(result));
                notify(&shared);
            }
            Command::SavePermission(origin, kind, state) => {
                let result = config::write_permission(&config_file, &origin, kind, state);
                config_events
                    .lock()
                    .expect("configuration event lock poisoned")
                    .push(ConfigEvent::Saved(result));
                notify(&shared);
            }
            Command::ReloadConfig => {
                let result = config::load_or_create(&config_file).map(Box::new);
                config_events
                    .lock()
                    .expect("configuration event lock poisoned")
                    .push(ConfigEvent::Reloaded(result));
                notify(&shared);
            }
            Command::ClearOnQuit(clear_history, clear_downloads, finished) => {
                let history_cleared = !clear_history
                    || history
                        .as_ref()
                        .is_some_and(|history| history.clear().is_ok());
                let downloads_cleared = !clear_downloads
                    || session::write_private_atomic(
                        &download_history_file,
                        elaris_core::download_history::encode(&[]).as_bytes(),
                        "downloads",
                    )
                    .is_ok();
                let result = match (history_cleared, downloads_cleared) {
                    (true, true) => Ok(()),
                    (false, true) => Err("could not clear browsing history".to_owned()),
                    (true, false) => Err("could not clear download history".to_owned()),
                    (false, false) => {
                        Err("could not clear browsing or download history".to_owned())
                    }
                };
                let _ = finished.send(result);
            }
            Command::Flush(finished) => {
                let _ = finished.send(());
            }
            Command::FlushBarrier => {}
            Command::Shutdown => break,
        }
    }
}
