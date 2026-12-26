// SPDX-License-Identifier: GPL-3.0-only

//! The storage worker thread: its command protocol, registry, and command loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;

use elaris_core::bookmarks::Bookmarks;
use elaris_core::config::{ConfigChange, ResetScope};
use elaris_core::downloads::{Download, DownloadList};
use elaris_core::history::{Cursor, History};
use elaris_core::paths::{Paths, display_path};
use elaris_core::settings::SettingsChange;

use super::bookmarks::{BookmarkFile, SaveError};
use super::browsing_data;
use super::config_saves::ConfigSaves;
use super::history::{DownloadClear, HistoryEvent, HistoryMutation};
use super::history_cache::{
    SharedHistory, notify, publish_history, refresh_history, update_search_cache,
};
use super::history_titles::HistoryTitles;
use super::queue::QueueMetrics;
use super::session;
use super::session_saves::{SessionSaves, Snapshot};
use super::store::{ConfigState, StartupData, load_passport};

pub(super) static WORKERS: Mutex<Vec<Worker>> = Mutex::new(Vec::new());
static REGISTER_EXIT: Once = Once::new();

pub(super) enum Command {
    RecordVisit(String, String),
    /// Another browser's history: `(url, title, last visited in µs, visit count)`.
    ImportHistory(
        Vec<(String, String, i64, i64)>,
        std::sync::mpsc::Sender<Result<usize, String>>,
    ),
    UpdateTitle(String, String),
    Search(String),
    HistoryPage(u64, u64, String, Option<Cursor>, bool),
    Archive(
        Vec<elaris_core::history::ArchivedTab>,
        i64,
        Option<Sender<bool>>,
    ),
    HistoryMutation(u64, HistoryMutation),
    /// Clears visits since a time in microseconds since the Unix epoch, or everything.
    ClearHistory(Option<i64>, Sender<Result<(), String>>),
    SaveSessions(Snapshot, Option<Sender<Result<(), String>>>),
    SaveConfig(ConfigChange),
    SaveSharing(Arc<crate::profiles::Sharing>),
    /// A profile's ordinary downloads; only the finished ones are written.
    SaveDownloads(Vec<Download>),
    ClearDownloads(DownloadClear, Sender<Result<(), String>>),
    StartupApplied,
    SaveBookmarks(String, Option<Sender<Result<(), String>>>),
    ReloadBookmarks(Box<Bookmarks>, Sender<Result<Bookmarks, String>>),
    /// The Passport as `Passport::encode` wrote it.
    SavePassport(String),
    RecordLaunch(&'static str, Box<dyn FnOnce() + Send>),
    MeasureBrowsingData,
    /// Restores the default settings in a scope if asked, loads the configuration, and answers with
    /// how many changes had been queued by then.
    ReloadConfig(u64, Option<ResetScope>),
    ClearOnQuit(bool, bool, Sender<Result<(), String>>),
    /// Reports whether every ordinary session snapshot is saved.
    Flush(Sender<Result<(), String>>),
    FlushBarrier,
    /// Drops what it carries, after every earlier write.
    Release(Box<dyn Send>),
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
    {
        let mut workers = WORKERS
            .lock()
            .expect("storage worker registry lock poisoned");
        // Keep draining workers joinable at exit without waiting on the opening thread.
        workers.retain(|worker| !worker.thread.is_finished());
        workers.push(Worker {
            commands,
            metrics,
            thread,
        });
    }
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
    pub(super) config_saves: ConfigSaves,
    pub(super) global_privacy_control: Option<Arc<AtomicBool>>,
    pub(super) startup_data: Arc<Mutex<Option<StartupData>>>,
    pub(super) bookmarks_save_error: SaveError,
    pub(super) session_writable: Arc<AtomicBool>,
}

pub(super) fn run_worker(
    receiver: mpsc::Receiver<Command>,
    shared: Arc<SharedHistory>,
    files: ProfileFiles,
    config: Arc<Mutex<ConfigState>>,
    metrics: Arc<QueueMetrics>,
    browsing_data_size: Arc<Mutex<Option<u64>>>,
    browsing_data_measurement_pending: Arc<AtomicBool>,
) {
    let ProfileFiles {
        paths,
        mut config_saves,
        global_privacy_control,
        startup_data,
        bookmarks_save_error,
        session_writable,
    } = files;
    let (mut bookmark_file, bookmarks) =
        crate::startup_perf::measure_once("bookmark_loading", || {
            BookmarkFile::open_with_error(&paths, bookmarks_save_error)
        });
    let Paths {
        application_dir,
        history_file,
        profile_dir,
        session_file,
        download_history_file,
        passport_file,
        ..
    } = paths;
    let download_history = crate::startup_perf::measure_once("download_history_loading", || {
        elaris_core::download_history::load(&download_history_file)
    });
    // A later successful read would still leave this session's snapshot incomplete.
    let mut downloads_protected = download_history.is_err();
    let download_history = download_history.unwrap_or_else(|error| {
        elaris_core::log::warn!(
            "storage",
            "protecting unreadable download history {} from writes: {error}",
            display_path(&download_history_file)
        );
        Vec::new()
    });
    // Until StartupApplied, snapshots sent by the UI contain only this session's downloads.
    let mut startup_downloads = Arc::new(download_history);
    let passport =
        crate::startup_perf::measure_once("passport_loading", || load_passport(&passport_file));
    let passport_writable = passport.writable;
    let original_version =
        (!passport.created).then(|| passport.passport.created().app_version.clone());
    *startup_data
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(StartupData {
        download_history: Arc::clone(&startup_downloads),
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
    let mut session_saves = SessionSaves::new(session_file, session_writable, Arc::clone(&metrics));
    let mut history_titles = HistoryTitles::default();
    let mut pending_command = None;
    loop {
        // Checked before every command, so a busy queue cannot hold up a due write.
        if let Err(error) = session_saves.retry_if_due() {
            elaris_core::log::error!("storage", "{error}");
        }
        if let Some(history) = &history {
            history_titles.write_if_due(history, &shared);
        }
        let command = if let Some(command) = pending_command.take() {
            metrics.dequeued();
            command
        } else {
            let next_write = [session_saves.retry_in(), history_titles.due_in()]
                .into_iter()
                .flatten()
                .min();
            let received = match next_write {
                Some(wait) => receiver.recv_timeout(wait),
                None => receiver.recv().map_err(RecvTimeoutError::from),
            };
            match received {
                Ok(command) => {
                    metrics.dequeued();
                    command
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };
        // These read or change history, or end the wait, so waiting titles go first.
        if matches!(
            &command,
            Command::RecordVisit(..)
                | Command::ImportHistory(..)
                | Command::Search(..)
                | Command::HistoryPage(..)
                | Command::Archive(..)
                | Command::HistoryMutation(..)
                | Command::ClearHistory(..)
                | Command::ClearOnQuit(true, ..)
                | Command::Flush(..)
                | Command::FlushBarrier
        ) && let Some(history) = &history
        {
            if matches!(&command, Command::Flush(..) | Command::FlushBarrier) {
                history_titles.write_now(history, &shared);
            } else {
                history_titles.write(history, &shared);
            }
        }
        match command {
            Command::RecordVisit(url, title) => {
                if let Some(history) = &history {
                    match history.record_visit(&url, &title) {
                        Ok(true) => history_titles.forget(&url),
                        Ok(_) => {}
                        Err(error) => {
                            elaris_core::log::warn!(
                                "storage",
                                "cannot record history visit: {error}"
                            );
                        }
                    }
                    refresh_history(history, &shared);
                }
            }
            Command::ImportHistory(visits, done) => {
                let result = if let Some(history) = &history {
                    let rows = visits
                        .iter()
                        .map(|(url, title, at, count)| (url.as_str(), title.as_str(), *at, *count));
                    let result = history.import(rows).map_err(|error| error.to_string());
                    if result.is_ok() {
                        for (url, ..) in &visits {
                            history_titles.forget(url);
                        }
                    }
                    refresh_history(history, &shared);
                    result
                } else {
                    Err("history storage is unavailable".to_owned())
                };
                let _ = done.send(result);
            }
            Command::UpdateTitle(url, title) => {
                if let Some(history) = &history {
                    history_titles.update(history, &shared, url, title);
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
                    mutate_history(history, &shared, &mut history_titles, &mutation).ok()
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
            Command::SaveSessions(mut latest, None) => {
                // Ordinary snapshots supersede adjacent snapshots. Keep the latest complete
                // multi-window state, but stop at every other storage command and at explicit
                // acknowledgements so ordering and transfer commit semantics remain intact.
                while let Ok(command) = receiver.try_recv() {
                    match command {
                        Command::SaveSessions(snapshot, None) => {
                            metrics.dequeued();
                            latest = snapshot;
                        }
                        command => {
                            pending_command = Some(command);
                            break;
                        }
                    }
                }
                if let Err(error) = session_saves.save(latest) {
                    elaris_core::log::error!("storage", "{error}");
                }
            }
            Command::SaveSessions(snapshot, Some(finished)) => {
                let _ = finished.send(session_saves.commit(&snapshot));
            }
            Command::SaveConfig(change) => {
                let privacy_control = matches!(
                    change,
                    ConfigChange::Setting(SettingsChange::GlobalPrivacyControl(_))
                );
                let result = config_saves.save(change);
                let mut state = config.lock().expect("configuration lock poisoned");
                if privacy_control {
                    state.pending_gpc_writes -= 1;
                    if let (Some(enabled), Some(choice)) =
                        (config_saves.take_saved_gpc(), &global_privacy_control)
                    {
                        choice.store(enabled, Ordering::Relaxed);
                    }
                }
                state.save_issue = result.err().map(Into::into);
                drop(state);
                notify(&shared);
            }
            Command::SaveSharing(sharing) => {
                let result = sharing.save();
                config
                    .lock()
                    .expect("configuration lock poisoned")
                    .sharing_issue = result.err().map(Into::into);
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
                if passport_writable
                    && let Err(error) = session::write_private_atomic(
                        &passport_file,
                        encoded.as_bytes(),
                        "passport",
                    )
                {
                    elaris_core::log::error!("storage", "could not save the Passport: {error}");
                }
            }
            Command::RecordLaunch(version, on_upgrade) => {
                match record_launch(&application_dir, original_version.as_deref(), version) {
                    Ok(true) => on_upgrade(),
                    Ok(false) => {}
                    Err(error) => {
                        elaris_core::log::warn!("storage", "cannot record launch: {error}")
                    }
                }
            }
            Command::SaveDownloads(_) if downloads_protected => {
                elaris_core::log::warn!(
                    "storage",
                    "not saving download history over the unreadable {}",
                    display_path(&download_history_file)
                );
            }
            Command::SaveDownloads(mut downloads) => {
                forget_cleared(&mut downloads, &shared);
                if let Err(error) = write_download_history(&download_history_file, &downloads) {
                    elaris_core::log::error!("storage", "could not save download history: {error}");
                }
            }
            Command::ClearHistory(since, finished) => {
                let mutation = since.map_or(HistoryMutation::Clear, HistoryMutation::ClearSince);
                let result = match &history {
                    Some(history) => {
                        mutate_history(history, &shared, &mut history_titles, &mutation)
                    }
                    None => Err("the history could not be opened".to_owned()),
                };
                answer_clear(&shared, &finished, "browsing history", result);
            }
            Command::ClearDownloads(clear, finished) => {
                let result = clear_download_history(
                    &download_history_file,
                    clear,
                    &mut downloads_protected,
                    &startup_downloads,
                    &shared,
                )
                .map_err(|error| error.to_string());
                answer_clear(&shared, &finished, "download history", result);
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
            Command::ReloadConfig(writes, reset) => {
                let result = match reset {
                    Some(scope) => config_saves.reset(scope),
                    None => config_saves.load(),
                };
                if let (Ok(load), Some(choice)) = (&result, &global_privacy_control) {
                    choice.store(load.settings.global_privacy_control, Ordering::Relaxed);
                }
                let mut state = config.lock().expect("configuration lock poisoned");
                if result.is_ok() {
                    state.save_issue = None;
                }
                state.reloads.push((result, writes));
                drop(state);
                notify(&shared);
            }
            Command::StartupApplied => startup_downloads = Arc::default(),
            Command::ClearOnQuit(clear_history, clear_downloads, finished) => {
                let history_cleared = !clear_history
                    || history.as_ref().is_some_and(|history| {
                        history.clear().map(|()| history_titles.clear()).is_ok()
                    });
                let downloads_cleared = !clear_downloads
                    || clear_download_history(
                        &download_history_file,
                        DownloadClear::default(),
                        &mut downloads_protected,
                        &startup_downloads,
                        &shared,
                    )
                    .inspect_err(|error| {
                        elaris_core::log::error!(
                            "storage",
                            "could not clear the download history: {error}"
                        );
                    })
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
                let _ = finished.send(session_saves.retry());
            }
            Command::FlushBarrier => {
                if let Err(error) = session_saves.retry() {
                    elaris_core::log::error!("storage", "{error}");
                }
            }
            Command::Release(held) => drop(held),
            Command::Shutdown => break,
        }
    }
    if let Some(history) = &history {
        history_titles.write_now(history, &shared);
    }
    if let Err(error) = session_saves.retry() {
        elaris_core::log::error!("storage", "{error}");
    }
    // The reason can quote the file, whose lines name sites and searches.
    if config_saves.finish().is_err() {
        elaris_core::log::error!(
            "storage",
            "some configuration changes are unsaved, as the configuration file cannot take them"
        );
    }
}

fn mutate_history(
    history: &History,
    shared: &SharedHistory,
    titles: &mut HistoryTitles,
    mutation: &HistoryMutation,
) -> Result<(), String> {
    let result = match mutation {
        HistoryMutation::Remove(urls) => history.remove_all(urls),
        HistoryMutation::RemoveArchived(urls) => history.remove_archived(urls),
        HistoryMutation::Clear => history.clear(),
        HistoryMutation::ClearSince(since) => history.clear_since(*since),
    };
    result.map_err(|error| error.to_string())?;
    match mutation {
        HistoryMutation::Remove(urls) => {
            for url in urls {
                titles.forget(url);
            }
        }
        HistoryMutation::Clear | HistoryMutation::ClearSince(_) => titles.clear(),
        HistoryMutation::RemoveArchived(_) => {}
    }
    // Deleted visits must disappear even from searches not requested again.
    let mut snapshot = shared
        .snapshot
        .write()
        .expect("history snapshot lock poisoned");
    for entries in snapshot.searches.values_mut() {
        entries.clear();
    }
    drop(snapshot);
    refresh_history(history, shared);
    Ok(())
}

/// Logs how a clear of `what` failed, answers whoever asked for it and wakes their window.
fn answer_clear(
    shared: &SharedHistory,
    finished: &Sender<Result<(), String>>,
    what: &str,
    result: Result<(), String>,
) {
    if let Err(error) = &result {
        elaris_core::log::error!("storage", "could not clear the {what}: {error}");
    }
    let _ = finished.send(result);
    notify(shared);
}

fn write_download_history(path: &std::path::Path, downloads: &[Download]) -> std::io::Result<()> {
    let encoded = elaris_core::download_history::encode(downloads)?;
    session::write_private_atomic(path, encoded.as_bytes(), "downloads")
}

/// Drops finished downloads whose clear reached the disk. One the engine resumed since is kept.
fn forget_cleared(downloads: &mut Vec<Download>, shared: &SharedHistory) {
    let cleared = shared
        .cleared_downloads
        .lock()
        .expect("cleared downloads lock poisoned");
    downloads.retain(|download| download.status.is_active() || !cleared.contains(&download.id));
}

/// Records what was cleared only once the file is written, so a failed clear loses nothing.
fn clear_download_history(
    path: &std::path::Path,
    clear: DownloadClear,
    protected: &mut bool,
    startup: &[Download],
    shared: &SharedHistory,
) -> std::io::Result<()> {
    let DownloadClear { downloads, since } = clear;
    if *protected && since.is_some() {
        return Err(std::io::Error::other("the download history is unreadable"));
    }
    // A reloaded profile keeps its identifiers, so a launch record can be a transfer that is
    // running again.
    let mut list = DownloadList::default();
    for download in downloads {
        list.push(download);
    }
    list.prepend_history(startup.to_vec());
    let mut known = list.all().to_vec();
    forget_cleared(&mut known, shared);
    let (cleared, retained): (Vec<_>, Vec<_>) = known.into_iter().partition(|download| {
        !download.status.is_active() && since.is_none_or(|since| download.started_at >= since)
    });
    write_download_history(path, &retained)?;
    *protected = false;
    shared
        .cleared_downloads
        .lock()
        .expect("cleared downloads lock poisoned")
        .extend(cleared.iter().map(|download| download.id));
    notify(shared);
    Ok(())
}

fn record_launch(
    directory: &std::path::Path,
    original: Option<&str>,
    version: &str,
) -> std::io::Result<bool> {
    use elaris_updater::Version;
    use std::io;

    let current = Version::parse(version).map_err(io::Error::other)?;
    let path = directory.join("last-launched-version");
    let previous = match std::fs::read_to_string(&path) {
        Ok(saved) => Version::parse(saved.trim()).ok(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            original.and_then(|v| Version::parse(v).ok())
        }
        Err(error) => return Err(error),
    };
    if previous
        .as_ref()
        .is_some_and(|seen| !current.cmp_precedence(seen).is_gt())
    {
        return Ok(false);
    }
    session::write_private_atomic(&path, version.as_bytes(), "version")?;
    Ok(previous.is_some())
}
