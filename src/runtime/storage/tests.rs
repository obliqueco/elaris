// SPDX-License-Identifier: GPL-3.0-only

use super::history_cache::HISTORY_SEARCH_CACHE_LIMIT;
use super::session::{load_session, load_sessions, write_session_atomic, write_sessions_atomic};
use super::session_saves::{SessionSaves, Snapshot};
use super::*;
use elaris_core::config::ResetScope;
use elaris_core::downloads::{Download, Status};
use elaris_core::history::History;
use elaris_core::paths::Platform;
use elaris_session::{PinnedPage, Session, SessionTab, WindowSessions};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("elaris-storage-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create temporary storage directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reopening_profile_reaps_finished_storage_workers() {
    use std::time::{Duration, Instant};

    let temp = TempDir::new();
    let primary = Storage::open(Paths::for_profile_root(&temp.0.join("primary"))).unwrap();
    let paths = Paths::for_profile_root(&temp.0.join("secondary"));
    let mut secondary = Storage::open(paths.clone()).unwrap();
    // Other tests register workers concurrently, so check only our profiles.
    let finished = |metrics: &Arc<queue::QueueMetrics>| {
        worker::WORKERS
            .lock()
            .unwrap()
            .iter()
            .find(|worker| Arc::ptr_eq(&worker.metrics, metrics))
            .map(|worker| worker.thread.is_finished())
    };
    for _ in 0..32 {
        secondary.flush_on_close().unwrap();
        let previous = Arc::clone(&secondary.history().metrics);
        // Exercise normal asynchronous shutdown, bypassing temporary-directory cleanup.
        secondary.join_on_drop = false;
        drop(secondary);

        let deadline = Instant::now() + Duration::from_secs(5);
        while finished(&previous) == Some(false) {
            assert!(Instant::now() < deadline, "storage worker did not stop");
            std::thread::yield_now();
        }

        secondary = Storage::open(paths.clone()).unwrap();
        assert_eq!(finished(&previous), None);
        assert_eq!(finished(&primary.history().metrics), Some(false));
        assert_eq!(finished(&secondary.history().metrics), Some(false));
    }
}

#[test]
fn passport_recovery_failure_blocks_startup_and_queued_writes() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let path = &paths.passport_file;
    fs::write(path, b"broken").unwrap();
    fs::create_dir(path.with_file_name("passport.unreadable.json")).unwrap();

    let storage = Storage::open(paths.clone()).unwrap();
    let loaded = storage.take_passport().unwrap();
    assert!(!loaded.writable);
    assert!(!loaded.created);
    assert_eq!(fs::read(path).unwrap(), b"broken");
    storage.save_passport(loaded.passport.encode()).unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(fs::read(path).unwrap(), b"broken");
}

#[test]
fn passport_recovery_preserves_earlier_copies() {
    let temp = TempDir::new();
    let path = temp.0.join("passport.json");
    let first = temp.0.join("passport.unreadable.json");
    fs::write(&first, b"earlier").unwrap();
    fs::write(&path, b"broken").unwrap();

    let loaded = store::load_passport(&path);
    assert!(loaded.writable && loaded.created);
    assert_eq!(fs::read(first).unwrap(), b"earlier");
    assert_eq!(
        fs::read(temp.0.join("passport.unreadable.1.json")).unwrap(),
        b"broken"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), loaded.passport.encode());
}

#[test]
fn release_notes_only_fire_once_per_newer_launch() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let launch = |version| {
        let storage = Storage::open(paths.clone()).unwrap();
        let (send, receive) = mpsc::channel();
        storage.record_launch(version, move || send.send(()).unwrap());
        storage.flush_on_close().unwrap();
        receive.try_recv().is_ok()
    };
    assert!(!launch("0.1.0"));
    assert!(!launch("0.1.0"));
    assert!(launch("0.1.1"));
    assert!(!launch("0.1.1+rebuild"));
    assert!(!launch("0.1.0"));
    assert!(!launch("0.1.1"));
    assert!(launch("0.2.0-beta.2"));
    assert!(launch("0.2.0-beta.10"));
    assert!(launch("0.2.0"));
}

#[test]
fn release_notes_recognize_upgrades_from_before_launch_tracking() {
    use elaris_core::passport::{Passport, PassportId};

    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let passport = Passport::new(PassportId::generate(), 1, "0.1.0");
    fs::write(&paths.passport_file, passport.encode()).unwrap();
    let storage = Storage::open(paths).unwrap();
    let (send, receive) = mpsc::channel();
    storage.record_launch("0.1.1", move || send.send(()).unwrap());
    storage.flush_on_close().unwrap();
    receive.try_recv().unwrap();
}

#[test]
fn quit_cleanup_clears_selected_records_after_writes_without_removing_files() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let storage = Storage::open(paths.clone()).unwrap();
    let database = History::open(&paths.history_file).unwrap();
    database
        .record_visit("https://example.test/", "Example")
        .unwrap();
    let downloaded_file = temp.0.join("download.pdf");
    fs::write(&downloaded_file, "download content").unwrap();
    fs::write(&paths.bookmarks_file, "bookmarks content").unwrap();
    storage.save_download_history(saved_downloads()).unwrap();
    storage.mark_quit_cleanup_pending().unwrap();

    storage.clear_on_quit(false, true).unwrap();
    assert_eq!(database.search("Example", 10).unwrap().len(), 1);
    assert!(
        elaris_core::download_history::load(&paths.download_history_file)
            .unwrap()
            .is_empty()
    );

    storage.clear_on_quit(true, false).unwrap();
    assert!(database.search("Example", 10).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(downloaded_file).unwrap(),
        "download content"
    );
    assert_eq!(
        fs::read_to_string(&paths.bookmarks_file).unwrap(),
        "bookmarks content"
    );
    let reopened = Storage::open(paths).unwrap();
    assert!(reopened.previous_quit_cleanup_incomplete());
    reopened.mark_quit_cleanup_complete().unwrap();
}

#[test]
fn launch_data_worker_notification_handles_a_late_listener() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let storage = Storage::open(paths).expect("open isolated storage");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !storage.startup_data_ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "storage worker finishes launch data loading"
        );
        std::thread::yield_now();
    }

    let (wake, notifications) = mpsc::channel();
    storage.set_notify(Arc::new(move || {
        let _ = wake.send(());
    }));

    notifications
        .recv_timeout(std::time::Duration::from_secs(1))
        .expect("installing a late listener wakes the UI for loaded launch data");
}

#[test]
fn queued_close_barrier_keeps_prior_writes_ordered_for_shutdown_flush() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let storage = Storage::open(paths.clone()).expect("open isolated storage");
    storage
        .save_download_history(Vec::new())
        .expect("queue download history");
    storage
        .queue_close_flush()
        .expect("queue close barrier without waiting");
    storage
        .flush_on_close()
        .expect("wait for queued writes before shutdown");

    assert_eq!(
        fs::read_to_string(paths.download_history_file).expect("read saved download history"),
        "[]"
    );
}

const DOWNLOAD_HISTORY: &str = r#"[{"filename":"file.zip","source_url":"https://example.com/file.zip","destination":"/tmp/file.zip","status":"completed","bytes_downloaded":10,"total_bytes":10,"error":null,"started_at":1700000000}]"#;

/// The downloads `DOWNLOAD_HISTORY` describes, with fresh ids.
fn saved_downloads() -> Vec<Download> {
    let temp = TempDir::new();
    let path = temp.0.join("downloads.json");
    fs::write(&path, DOWNLOAD_HISTORY).unwrap();
    elaris_core::download_history::load(&path).unwrap()
}

fn saved_names(paths: &Paths) -> Vec<String> {
    elaris_core::download_history::load(&paths.download_history_file)
        .unwrap()
        .into_iter()
        .map(|download| download.filename)
        .collect()
}

#[test]
fn missing_and_valid_download_history_accept_ordinary_saves() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let storage = Storage::open(paths.clone()).unwrap();
    assert!(
        storage
            .wait_startup_data()
            .unwrap()
            .download_history
            .is_empty()
    );
    storage.save_download_history(saved_downloads()).unwrap();
    storage.flush_on_close().unwrap();

    let reopened = Storage::open(paths.clone()).unwrap();
    assert_eq!(
        reopened.wait_startup_data().unwrap().download_history.len(),
        1
    );
    reopened.save_download_history(Vec::new()).unwrap();
    reopened.flush_on_close().unwrap();
    assert_eq!(fs::read(paths.download_history_file).unwrap(), b"[]");
}

#[test]
fn unreadable_download_history_survives_saves_until_an_explicit_reset() {
    for original in ["[{", r#"{"version":2,"downloads":[]}"#] {
        let temp = TempDir::new();
        let paths = Paths::for_profile_root(&temp.0);
        let path = &paths.download_history_file;
        fs::write(path, original).unwrap();
        let storage = Storage::open(paths.clone()).unwrap();
        storage.save_download_history(saved_downloads()).unwrap();
        let bounded = DownloadClear {
            downloads: Vec::new(),
            since: Some(std::time::UNIX_EPOCH),
        };
        let refused = storage.clear_download_history(bounded);
        storage.save_download_history(Vec::new()).unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(fs::read(path).unwrap(), original.as_bytes());
        assert!(refused.recv().unwrap().is_err());

        let reset = storage.clear_download_history(DownloadClear::default());
        reset.recv().unwrap().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"[]");
        storage.save_download_history(saved_downloads()).unwrap();
        storage.flush_on_close().unwrap();
        assert_eq!(saved_names(&paths), ["file.zip"]);
    }
}

#[test]
fn transient_download_history_read_error_protects_the_restored_file() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let path = &paths.download_history_file;
    // A directory fails reads even when the test runs as root.
    fs::create_dir(path).unwrap();
    let storage = Storage::open(paths.clone()).unwrap();
    assert!(
        storage
            .wait_startup_data()
            .unwrap()
            .download_history
            .is_empty()
    );
    assert!(storage.clear_on_quit(false, true).is_err());
    fs::remove_dir(path).unwrap();
    fs::write(path, DOWNLOAD_HISTORY).unwrap();
    storage.save_download_history(Vec::new()).unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(fs::read(path).unwrap(), DOWNLOAD_HISTORY.as_bytes());

    storage.clear_on_quit(false, true).unwrap();
    assert_eq!(fs::read(path).unwrap(), b"[]");
}

#[test]
fn clearing_download_history_before_launch_data_is_applied_stays_cleared() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    fs::write(&paths.download_history_file, DOWNLOAD_HISTORY)
        .expect("write existing download history");
    let storage = Storage::open(paths.clone()).expect("open isolated storage");
    let answer = storage.clear_download_history(DownloadClear::default());
    storage.flush_on_close().unwrap();
    answer.recv().unwrap().unwrap();
    assert_eq!(fs::read(&paths.download_history_file).unwrap(), b"[]");

    let data = storage
        .wait_startup_data()
        .expect("storage worker loads launch data");
    assert_eq!(data.download_history.len(), 1);
    assert!(
        storage
            .history()
            .cleared_downloads()
            .contains(&data.download_history[0].id)
    );
    storage
        .save_download_history(data.download_history.to_vec())
        .unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(fs::read(&paths.download_history_file).unwrap(), b"[]");
}

#[test]
fn a_range_clear_reaches_the_saved_downloads_before_launch_data_is_applied() {
    use std::time::{Duration, SystemTime};
    let started = |filename: &str, seconds| Download {
        filename: filename.into(),
        started_at: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
        ..saved_downloads().remove(0)
    };
    let both = [
        started("old.zip", 1_700_000_000),
        started("new.zip", 1_700_001_000),
    ];
    for listed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_profile_root(root.path());
        paths.create_directories().unwrap();
        let on_disk = if listed { &[][..] } else { &both[..] };
        let encoded = elaris_core::download_history::encode(on_disk).unwrap();
        fs::write(&paths.download_history_file, encoded).unwrap();
        let storage = Storage::open(paths.clone()).unwrap();
        let answer = storage.clear_download_history(DownloadClear {
            downloads: if listed { both.to_vec() } else { Vec::new() },
            since: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_500)),
        });
        // Closed without the launch data ever being taken.
        storage.flush_on_close().unwrap();
        drop(storage);

        answer.recv().unwrap().unwrap();
        assert_eq!(
            saved_names(&paths),
            ["old.zip"],
            "listed this session: {listed}"
        );
    }
}

#[test]
fn a_clear_after_a_reload_spares_the_transfer_resumed_from_a_saved_record() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let failed = Download {
        status: Status::Failed,
        ..saved_downloads().remove(0)
    };
    let other = saved_downloads().remove(0);
    let first = Storage::open(paths.clone()).unwrap();
    first
        .save_download_history(vec![failed.clone(), other.clone()])
        .unwrap();
    first.flush_on_close().unwrap();
    drop(first);

    let storage = Storage::open(paths.clone()).unwrap();
    let mut resumed = Download {
        status: Status::Downloading,
        ..failed
    };
    let answer = storage.clear_download_history(DownloadClear {
        downloads: vec![resumed.clone()],
        since: None,
    });
    answer.recv().unwrap().unwrap();
    assert_eq!(
        *storage.history().cleared_downloads(),
        [other.id].into(),
        "the profile kept its identifiers, and the running one is not cleared"
    );

    storage.wait_startup_data().unwrap();
    storage.mark_startup_data_applied();
    resumed.status = Status::Completed;
    resumed.filename = "resumed.zip".into();
    storage.save_download_history(vec![other, resumed]).unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(saved_names(&paths), ["resumed.zip"]);
}

#[test]
fn only_clearing_every_download_replaces_an_unreadable_download_history() {
    let unreadable = "not a download history";
    for since in [None, Some(std::time::UNIX_EPOCH)] {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_profile_root(root.path());
        paths.create_directories().unwrap();
        fs::write(&paths.download_history_file, unreadable).unwrap();
        let storage = Storage::open(paths.clone()).unwrap();
        let answer = storage.clear_download_history(DownloadClear {
            downloads: Vec::new(),
            since,
        });
        storage.wait_startup_data().unwrap();
        assert_eq!(answer.recv().unwrap().is_ok(), since.is_none());
        storage.mark_startup_data_applied();
        storage.save_download_history(saved_downloads()).unwrap();
        storage.flush_on_close().unwrap();
        if since.is_none() {
            assert_eq!(saved_names(&paths), ["file.zip"]);
        } else {
            let file = fs::read_to_string(&paths.download_history_file).unwrap();
            assert_eq!(file, unreadable);
        }
    }
}

#[test]
fn clearing_downloads_on_quit_replaces_an_unreadable_download_history() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    fs::write(&paths.download_history_file, "not a download history").unwrap();
    let storage = Storage::open(paths.clone()).unwrap();
    let file = || fs::read_to_string(&paths.download_history_file).unwrap();

    storage.clear_on_quit(true, false).unwrap();
    assert_eq!(file(), "not a download history");
    storage.clear_on_quit(false, true).unwrap();
    assert_eq!(file(), "[]");
}

#[test]
fn work_queued_behind_a_clear_keeps_newer_downloads_without_restoring_cleared_ones() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let storage = Storage::open(paths.clone()).unwrap();
    storage.wait_startup_data().unwrap();
    storage.mark_startup_data_applied();
    let named = |filename: &str| Download {
        filename: filename.into(),
        ..saved_downloads().remove(0)
    };
    let cleared = named("cleared.zip");
    let mut finishing = named("finishing.zip");
    finishing.status = Status::Downloading;
    let clear = |downloads: &[Download], since| {
        storage.clear_download_history(DownloadClear {
            downloads: downloads.to_vec(),
            since,
        })
    };
    let kept = || {
        storage.flush_on_close().unwrap();
        saved_names(&paths)
    };

    let answer = clear(&[cleared.clone(), finishing.clone()], None);
    // The live list still holds the cleared record until the window polls.
    finishing.status = Status::Completed;
    let listed = [cleared, finishing, named("newer.zip")];
    storage.save_download_history(listed.to_vec()).unwrap();
    assert_eq!(kept(), ["finishing.zip", "newer.zip"]);
    answer.recv().unwrap().unwrap();

    // Too recent a cutoff to clear anything itself.
    let answer = clear(&listed, Some(std::time::SystemTime::now()));
    assert_eq!(kept(), ["finishing.zip", "newer.zip"]);
    answer.recv().unwrap().unwrap();
}

#[test]
fn history_worker_reports_failed_writes_and_refreshes_omnibox_after_success() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    let database = rusqlite::Connection::open(&paths.history_file).unwrap();
    History::open(&paths.history_file)
        .unwrap()
        .record_visit("https://github.com/", "GitHub")
        .unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER block_delete BEFORE DELETE ON history BEGIN
                SELECT RAISE(ABORT, 'test failure');
             END;",
        )
        .unwrap();
    let storage = Storage::open(paths.clone()).unwrap();
    let history = storage.history();
    history.request_search("github").unwrap();
    history.request_page(7, 1, "", None).unwrap();
    storage.flush_on_close().unwrap();
    assert!(
        matches!(history.take_events(7).as_slice(), [HistoryEvent::Page(7, 1, Ok(page))]
            if page.entries.len() == 1)
    );
    assert_eq!(history.search("github", 10).len(), 1);

    let failed = history.clear(None);
    let downloads = storage.clear_download_history(DownloadClear::default());
    assert!(failed.recv().unwrap().is_err());
    downloads.recv().unwrap().unwrap();
    assert_eq!(fs::read(&paths.download_history_file).unwrap(), b"[]");

    for operation in [
        HistoryMutation::Remove(vec!["https://github.com/".into()]),
        HistoryMutation::Clear,
    ] {
        history.mutate(7, operation).unwrap();
        storage.flush_on_close().unwrap();
        assert!(matches!(
            history.take_events(7).as_slice(),
            [HistoryEvent::Mutation(7, Err(_))]
        ));
        assert_eq!(history.recent(10).len(), 1);
        assert_eq!(history.search("github", 10).len(), 1);
    }

    database.execute_batch("DROP TRIGGER block_delete").unwrap();
    history
        .mutate(
            7,
            HistoryMutation::Remove(vec!["https://github.com/".into()]),
        )
        .unwrap();
    storage.flush_on_close().unwrap();
    assert!(matches!(
        history.take_events(7).as_slice(),
        [HistoryEvent::Mutation(7, Ok(HistoryMutation::Remove(_)))]
    ));
    assert!(history.search("github", 10).is_empty());
    assert!(history.frequent(10).is_empty());

    history
        .record_visit("https://github.com/", "GitHub")
        .unwrap();
    history
        .record_visit("https://example.org/", "Example")
        .unwrap();
    history.mutate(7, HistoryMutation::Clear).unwrap();
    history.request_page(7, 2, "github", None).unwrap();
    storage.flush_on_close().unwrap();
    assert!(matches!(history.take_events(7).as_slice(), [
            HistoryEvent::Mutation(7, Ok(HistoryMutation::Clear)), HistoryEvent::Page(7, 2, Ok(page))
        ] if page.entries.is_empty()));
    assert!(history.search("github", 10).is_empty());
    assert!(
        History::open(&paths.history_file)
            .unwrap()
            .recent(10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn shared_history_page_results_stay_with_the_requesting_window() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let storage = Storage::open(paths).unwrap();
    let history = storage.history();
    history.record_visit("https://one.example/", "One").unwrap();
    history.record_visit("https://two.example/", "Two").unwrap();
    history.request_page(101, 1, "one", None).unwrap();
    history.request_page(202, 1, "two", None).unwrap();
    storage.flush_on_close().unwrap();

    let first = history.take_events(101);
    let second = history.take_events(202);
    assert!(
        matches!(first.as_slice(), [HistoryEvent::Page(101, 1, Ok(page))] if page.entries.len() == 1)
    );
    assert!(
        matches!(second.as_slice(), [HistoryEvent::Page(202, 1, Ok(page))] if page.entries.len() == 1)
    );
}

#[test]
fn session_round_trips_a_changed_favicon_without_changing_the_queued_save() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let mut tab = crate::tab::Tab::new(
        crate::tab::TabId::from_raw(1),
        "https://icon.example/".into(),
    );
    let snapshot = |tab: &crate::tab::Tab| {
        Session::new(
            vec![SessionTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                favicon: tab.favicon_data.clone(),
                custom_title: None,
                pinned_page: None,
            }],
            0,
        )
    };
    let favicon = |rgba| {
        crate::engine::TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
            width: 1,
            height: 1,
            rgba,
        }))
    };
    tab.update(favicon(vec![1, 2, 3, 4]));
    let queued = snapshot(&tab);
    write_session_atomic(&path, &queued).unwrap();
    assert_eq!(load_session(&path).unwrap().unwrap(), queued);

    tab.update(favicon(vec![255, 128, 16, 0]));
    let changed = snapshot(&tab);
    write_session_atomic(&path, &changed).unwrap();
    let encoded: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        encoded["windows"][0]["tabs"][0]["favicon"]["rgba"],
        "ff801000"
    );
    let restored = load_session(&path).unwrap().unwrap();
    assert_eq!(restored, changed);
    assert_eq!(
        restored.tabs[0].favicon.as_ref().unwrap().rgba(),
        [255, 128, 16, 0]
    );
    assert_eq!(
        serde_json::to_value(&queued).unwrap()["tabs"][0]["favicon"]["rgba"],
        "01020304"
    );
}

#[test]
fn configuration_reload_runs_on_storage_worker_and_returns_typed_values() {
    let temp = TempDir::new();
    let data_dir = temp.0.join("data");
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&data_dir),
        Some(Path::new("/home/tester")),
        None,
        None,
        None,
        false,
    )
    .expect("resolve isolated storage paths");
    let config_file = paths.config_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");
    let (wake, notifications) = mpsc::channel();
    storage.set_notify(Arc::new(move || {
        let _ = wake.send(());
    }));
    fs::write(
            &config_file,
            "[appearance]\ntheme = \"dark\"\n[search]\nengine = \"brave\"\n[downloads]\ndirectory = \"default\"\n[startup]\nmode = \"blank\"\n",
        )
        .expect("edit config file");
    storage
        .reload_configuration()
        .expect("queue asynchronous configuration reload");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let loaded = loop {
        notifications
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("storage worker wakes the UI");
        if let Some((result, _)) = storage.take_config_updates().reloads.into_iter().next() {
            break result.expect("configuration reload succeeds");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "storage worker reloads config"
        );
    };
    assert!(loaded.issues.is_empty());
    assert_eq!(
        loaded.settings.search_engine,
        elaris_core::address::SearchEngine::Brave
    );
    assert_eq!(
        loaded.settings.startup,
        elaris_core::settings::StartupMode::BlankWindow
    );
}

#[test]
fn malformed_and_unsupported_sessions_fail_to_load() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    fs::write(&path, "not json").unwrap();
    assert_eq!(
        load_session(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    fs::write(&path, r#"{"version":9,"tabs":[],"active_tab":0}"#).unwrap();
    assert_eq!(
        load_session(&path).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn closing_waits_for_the_latest_session_snapshot() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .expect("resolve isolated storage paths");
    let session_file = paths.session_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");
    let before = Session::new(
        vec![SessionTab {
            url: "about:blank".into(),
            title: "Closing tab".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    let after = Session::new(Vec::new(), 0);
    storage.save_session(before).expect("queue open tab");
    storage
        .save_session(after.clone())
        .expect("queue closed tab");
    storage.flush_on_close().expect("wait for queued writes");
    assert_eq!(
        load_session(&session_file).expect("read saved session"),
        Some(after)
    );
}

#[test]
fn immediate_shutdown_drains_snapshot_burst_and_restores_latest_state() {
    const SNAPSHOT_COUNT: usize = 192;

    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .expect("resolve isolated storage paths");
    let storage = Storage::open(paths.clone()).expect("open isolated storage");
    let expected = Session::new(
        vec![SessionTab {
            url: "https://last-before-quit.example/".into(),
            title: "Last intended session".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );

    for index in 0..SNAPSHOT_COUNT {
        storage
            .save_session(Session::new(
                vec![SessionTab {
                    url: format!("https://snapshot-{index}.example/"),
                    title: format!("Snapshot {index}"),
                    custom_title: None,
                    pinned_page: None,
                    favicon: None,
                }],
                0,
            ))
            .expect("queue session before immediate quit");
    }
    storage
        .save_session(expected.clone())
        .expect("queue final intended session");
    storage
        .flush_on_close()
        .expect("quit waits for the last session replacement");
    assert_eq!(storage.queue_metrics().queued, 0);
    drop(storage);

    let restored = Storage::open(paths)
        .expect("reopen storage after shutdown")
        .take_sessions();
    assert_eq!(restored, Some(vec![expected]));
}

#[test]
fn acknowledged_session_commit_is_a_snapshot_coalescing_barrier() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .expect("resolve isolated storage paths");
    let session_file = paths.session_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");
    let queued = Session::new(
        vec![SessionTab {
            url: "https://queued.example/".into(),
            title: "Queued snapshot".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    let committed = Session::new(
        vec![SessionTab {
            url: "https://committed.example/".into(),
            title: "Acknowledged snapshot".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    let after_commit = Session::new(
        vec![SessionTab {
            url: "https://after.example/".into(),
            title: "Later snapshot".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );

    storage
        .save_session(queued)
        .expect("queue ordinary snapshot");
    storage
        .commit_merged_session(&std::iter::once(committed.clone()).collect())
        .expect("wait for acknowledged snapshot");
    assert_eq!(
        load_sessions(&session_file)
            .expect("read acknowledged snapshot")
            .unwrap()
            .windows,
        vec![committed]
    );

    storage
        .save_session(after_commit.clone())
        .expect("queue later snapshot");
    storage.flush_on_close().expect("drain later snapshot");
    assert_eq!(
        load_session(&session_file).expect("read final snapshot"),
        Some(after_commit)
    );
}

#[test]
fn mixed_storage_burst_preserves_latest_state_and_reports_queue_cost() {
    const BURST_SIZE: usize = 128;

    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::Linux,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .expect("resolve isolated storage paths");
    let session_file = paths.session_file.clone();
    let history_file = paths.history_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");

    storage
        .history()
        .request_search("burst.example")
        .expect("queue history search");
    let history_started = std::time::Instant::now();
    for index in 0..BURST_SIZE {
        storage
            .history()
            .record_visit(
                &format!("https://{index}.burst.example/"),
                &format!("Burst page {index}"),
            )
            .expect("queue history visit");
    }
    storage.flush_on_close().expect("drain history queue");
    let history_elapsed = history_started.elapsed();

    let sessions_started = std::time::Instant::now();
    for index in 0..BURST_SIZE {
        storage
            .save_session(Session::new(
                vec![SessionTab {
                    url: format!("https://{index}.burst.example/"),
                    title: format!("Snapshot {index}"),
                    custom_title: None,
                    pinned_page: None,
                    favicon: None,
                }],
                0,
            ))
            .expect("queue session snapshot");
    }
    storage.flush_on_close().expect("drain session queue");
    let sessions_elapsed = sessions_started.elapsed();

    assert_eq!(
        load_session(&session_file).expect("read final session"),
        Some(Session::new(
            vec![SessionTab {
                url: format!("https://{}.burst.example/", BURST_SIZE - 1),
                title: format!("Snapshot {}", BURST_SIZE - 1),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            }],
            0,
        ))
    );
    assert_eq!(
        History::open(&history_file)
            .expect("open final history database")
            .recent(BURST_SIZE)
            .expect("read recorded history")
            .len(),
        BURST_SIZE
    );
    println!(
        "headless storage burst: {BURST_SIZE} visits {:?}, {BURST_SIZE} session snapshots {:?}",
        history_elapsed, sessions_elapsed
    );
}

#[test]
fn session_write_replaces_atomically_and_leaves_no_temporary_file() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let session = Session::new(
        vec![SessionTab {
            url: "https://example.com/".into(),
            title: "Example".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    fs::write(&path, "old session").unwrap();
    write_session_atomic(&path, &session).unwrap();
    assert_eq!(load_session(&path).unwrap(), Some(session));
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[test]
fn multi_window_sessions_round_trip_and_legacy_single_sessions_still_load() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let first = Session::new(
        vec![SessionTab {
            url: "https://first.example/".into(),
            title: "First".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    let second = Session::new(
        vec![SessionTab {
            url: "https://second.example/".into(),
            title: "Second".into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    write_sessions_atomic(
        &path,
        &[first.clone(), second.clone()].into_iter().collect(),
    )
    .unwrap();
    assert_eq!(
        load_sessions(&path).unwrap().unwrap().windows,
        vec![first.clone(), second]
    );

    // A saved collection explicitly marked not to restore still stays closed.
    let closed = elaris_session::encode(std::slice::from_ref(&first), false).unwrap();
    fs::write(&path, closed).unwrap();
    let closed = load_sessions(&path).unwrap().unwrap();
    assert!(!closed.restore_on_launch);
    assert_eq!(closed.windows, [first]);

    fs::write(&path, r#"{"version":4,"tabs":[],"active_tab":0}"#).unwrap();
    assert_eq!(load_sessions(&path).unwrap().unwrap().windows.len(), 1);
}

#[test]
fn empty_session_has_no_active_tab() {
    let session = Session::new(Vec::new(), 0);
    assert!(session.tabs.is_empty());
    assert_eq!(session.active_tab, 0);
    assert!(session.is_supported());
}

#[test]
fn version_4_pins_restore_as_pinned_tabs_and_save_their_pinned_page() {
    use crate::tab::TabSection;

    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    fs::write(
        &path,
        r#"{"version":4,"tabs":[{"url":"https://example.com","title":"Former pin"},
        {"url":"https://example.org","title":"Favourite"}],"active_tab":0,
        "favourites":[1],"pinned":[0]}"#,
    )
    .unwrap();

    let mut session = load_session(&path).unwrap().unwrap();
    assert_eq!(session.tabs[0].url, "https://example.com");
    assert_eq!(session.section_at(0), TabSection::Pinned);
    assert_eq!(session.section_at(1), TabSection::Favourite);
    Arc::make_mut(&mut Arc::make_mut(&mut session.tabs)[0]).pinned_page = Some(PinnedPage {
        url: "https://example.com/start".into(),
        title: "Start".into(),
        favicon: None,
        landing: Some("https://example.com/landed".into()),
    });
    write_session_atomic(&path, &session).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["windows"][0]["pinned"], serde_json::json!([0]));
    let reloaded = load_session(&path).unwrap().unwrap();
    assert_eq!(reloaded.tabs, session.tabs);
    assert_eq!(reloaded.section_at(0), TabSection::Pinned);

    fs::write(
        &path,
        r#"{"version":7,"tabs":[{"url":"https://example.com","title":""}],"active_tab":0,
        "favourites":[0],"pinned":[0]}"#,
    )
    .unwrap();
    assert!(load_session(&path).is_err());
}

#[test]
fn a_longer_query_narrows_the_last_search_until_its_own_returns() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    let storage = Storage::open(paths).unwrap();
    let history = storage.history();
    history
        .record_visit("https://github.com/", "GitHub")
        .unwrap();
    history
        .record_visit("https://gitlab.com/", "GitLab")
        .unwrap();
    history.request_search("git").unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(history.search("git", 10).len(), 2);

    let narrowed = history.search("GitH", 10);
    assert_eq!(narrowed.len(), 1);
    assert_eq!(narrowed[0].url, "https://github.com/");
    assert!(history.search("gitea", 10).is_empty());
    assert!(history.search("hub", 10).is_empty());

    for n in 1..HISTORY_SEARCH_CACHE_LIMIT {
        history.request_search(&format!("other {n}")).unwrap();
    }
    storage.flush_on_close().unwrap();
    history.request_search("gith").unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(
        history.search("git", 10).len(),
        2,
        "a full cache kept the prefix"
    );
}

#[test]
fn history_search_cache_stays_bounded_when_typing_one_long_query() {
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    let storage = Storage::open(paths).unwrap();
    let history = storage.history();
    let title = "a".repeat(HISTORY_SEARCH_CACHE_LIMIT + 2);
    history
        .record_visit("https://example.com/", &title)
        .unwrap();

    // Queue a burst of progressively longer prefixes without waiting on the worker.
    for len in 1..=HISTORY_SEARCH_CACHE_LIMIT {
        history.request_search(&title[..len]).unwrap();
    }
    storage.flush_on_close().unwrap();

    let query = &title[..HISTORY_SEARCH_CACHE_LIMIT + 1];
    assert_eq!(history.search(query, 10)[0].title, title);
    history.request_search(query).unwrap();
    storage.flush_on_close().unwrap();

    let snapshot = history.shared.snapshot.read().unwrap();
    assert_eq!(snapshot.searches.len(), HISTORY_SEARCH_CACHE_LIMIT);
    assert!(!snapshot.searches.contains_key("a"));
    assert!(
        snapshot
            .searches
            .contains_key(&title[..HISTORY_SEARCH_CACHE_LIMIT])
    );
    assert!(snapshot.searches.contains_key(query));
}

#[test]
fn unreadable_or_future_sessions_survive_background_and_acknowledged_saves() {
    for contents in [
        "{ malformed",
        r#"{"format":3,"windows":[]}"#,
        r#"{"format":1,"restore_on_launch":false,"windows":[{"version":8,"tabs":[],"active_tab":0}]}"#,
    ] {
        let temp = TempDir::new();
        let paths = Paths::resolve_with(
            Platform::MacOs,
            Some(&temp.0),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        paths.create_directories().unwrap();
        fs::write(&paths.session_file, contents).unwrap();
        let storage = Storage::open(paths.clone()).unwrap();
        assert!(
            storage
                .save_sessions_for_launch(&WindowSessions::default())
                .is_err()
        );
        assert!(
            storage
                .commit_merged_session(&WindowSessions::default())
                .is_err()
        );
        storage.flush_on_close().unwrap();
        assert_eq!(fs::read_to_string(&paths.session_file).unwrap(), contents);
    }
}

#[cfg(unix)]
#[test]
fn an_unmerged_session_is_kept_beside_unrelated_files_with_its_name() {
    use std::os::unix::fs::MetadataExt;

    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    let contents = br#"{"format":1,"restore_on_launch":true,"windows":[]}"#;
    fs::write(&paths.session_file, contents).unwrap();
    let source = fs::metadata(&paths.session_file).unwrap();
    let written = source
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let named = |suffix: &str| {
        paths
            .session_file
            .with_file_name(format!("session-unmerged-{written}{suffix}.json"))
    };
    let missing = temp.0.join("missing");
    fs::write(named(""), "sentinel").unwrap();
    fs::create_dir(named("-1")).unwrap();
    std::os::unix::fs::symlink(&missing, named("-2")).unwrap();

    for _launch in 0..2 {
        let storage = Storage::open(paths.clone()).unwrap();
        storage.keep_unmerged_session().unwrap();
    }

    assert_eq!(fs::read_to_string(named("")).unwrap(), "sentinel");
    assert!(named("-1").is_dir());
    assert_eq!(fs::read_link(named("-2")).unwrap(), missing);
    let kept = fs::metadata(named("-3")).unwrap();
    assert_eq!((kept.dev(), kept.ino()), (source.dev(), source.ino()));
    assert!(fs::symlink_metadata(named("-4")).is_err());

    // Saves replace the session file without touching the kept one.
    write_sessions_atomic(&paths.session_file, &WindowSessions::default()).unwrap();
    assert_eq!(fs::read(named("-3")).unwrap(), contents);
}

#[test]
fn old_multi_window_snapshot_keeps_tabs_selection_and_favicons_on_upgrade() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let legacy = r#"{
        "format":1,"restore_on_launch":true,"windows":[
            {"version":4,"active_tab":1,"favourites":[0],"tabs":[
                {"url":"https://first.test","title":"First","favicon":{"width":1,"height":1,"rgba":[17,34,51,255]}},
                {"url":"https://second.test","title":"Second"}]},
            {"version":4,"active_tab":0,"tabs":[{"url":"https://other.test","title":"Other"}]}
        ]
    }"#;
    fs::write(&path, legacy).unwrap();

    let windows = load_sessions(&path).unwrap().unwrap().windows;
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].active_tab, 1);
    assert_eq!(windows[0].favourites, vec![0]);
    assert_eq!(windows[0].tabs[1].url, "https://second.test");
    assert_eq!(
        windows[0].tabs[0].favicon.as_ref().unwrap().rgba(),
        [17, 34, 51, 255]
    );
    assert_eq!(windows[1].tabs[0].url, "https://other.test");
    write_sessions_atomic(&path, &windows.iter().cloned().collect()).unwrap();
    assert_eq!(load_sessions(&path).unwrap().unwrap().windows, windows);
}

#[test]
fn layout_adoption_retries_without_rewriting_legacy_files() {
    use elaris_core::context::adopt_storage;
    let temp = TempDir::new();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(&temp.0),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    paths.create_directories().unwrap();
    let legacy = br#"{"version":4,"tabs":[{"url":"https://example.test/","title":"Example"}],"active_tab":0}"#;
    fs::write(&paths.session_file, legacy).unwrap();
    let database = History::open(&paths.history_file).unwrap();
    database
        .record_visit("https://example.test/", "Example")
        .unwrap();
    drop(database);
    let original = fs::read(&paths.history_file).unwrap();
    assert!(adopt_storage(&paths, |_, _| Err(io::Error::other("interrupted"))).is_err());
    adopt_storage(&paths, |path, bytes| {
        super::session::create_private_atomic(path, bytes, "layout")
    })
    .unwrap();
    adopt_storage(&paths, |_, _| unreachable!()).unwrap();
    assert_eq!(fs::read(&paths.history_file).unwrap(), original);
    assert_eq!(fs::read(&paths.session_file).unwrap(), legacy);
    assert_eq!(
        load_session(&paths.session_file).unwrap().unwrap().tabs[0].url,
        "https://example.test/"
    );
    let marker = paths.application_dir.join("browsing-layout.toml");
    #[cfg(unix)]
    {
        let alias = marker.with_extension("alias");
        fs::hard_link(&marker, &alias).unwrap();
        assert!(adopt_storage(&paths, |_, _| unreachable!()).is_err());
        fs::remove_file(&marker).unwrap();
        std::os::unix::fs::symlink(&alias, &marker).unwrap();
        assert!(adopt_storage(&paths, |_, _| unreachable!()).is_err());
        fs::remove_file(&marker).unwrap();
        fs::rename(alias, &marker).unwrap();
        adopt_storage(&paths, |_, _| unreachable!()).unwrap();
    }
    fs::write(&marker, "version = 99").unwrap();
    assert!(Storage::open(paths).is_err());
    assert_eq!(fs::read_to_string(marker).unwrap(), "version = 99");
}

fn wait_for_reload(storage: &Storage) -> elaris_core::config::ConfigLoad {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some((result, _)) = storage.take_config_updates().reloads.into_iter().next() {
            return result.expect("configuration reload succeeds");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "storage reloads config"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Changes the file could not take are saved in order with the next one, and a newer one to the
/// same value wins. One that can never be saved is reported and holds nothing back.
#[test]
fn failed_configuration_changes_are_saved_before_the_file_is_loaded_again() {
    use elaris_core::settings::SettingsChange;

    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    paths.create_directories().expect("create profile");
    let config = paths.config_file.clone();
    let storage = Storage::open(paths).expect("open profile storage");
    let updates = || {
        storage.flush_on_close().unwrap();
        storage.take_config_updates()
    };

    let original = fs::read(&config).unwrap();
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    for change in [
        SettingsChange::PageZoom(150),
        SettingsChange::ForceDark(true),
        SettingsChange::PageZoom(90),
    ] {
        storage.save_setting(change).unwrap();
    }
    storage.reload_configuration().unwrap();
    storage.reset_settings(ResetScope::All).unwrap();
    let refused = updates();
    assert!(refused.save_issue.is_some());
    assert_eq!(refused.reloads.len(), 2);
    assert!(
        refused.reloads.iter().all(|(load, _)| load.is_err()),
        "nothing is loaded over unsaved changes"
    );

    fs::remove_dir(&config).unwrap();
    fs::write(&config, original).unwrap();
    // An unrelated change saves the earlier ones first.
    storage
        .save_setting(SettingsChange::ReduceMotion(true))
        .unwrap();
    assert!(updates().save_issue.is_none());
    storage.reload_configuration().unwrap();
    let loaded = wait_for_reload(&storage);
    assert_eq!(loaded.settings.page_zoom, 90);
    assert!(loaded.settings.force_dark && loaded.settings.reduce_motion);

    let gone = SettingsChange::SearchKeyword("gone".to_owned(), Some("g".to_owned()));
    storage.save_setting(gone).unwrap();
    assert!(updates().save_issue.is_some());
    storage.save_setting(SettingsChange::PageZoom(110)).unwrap();
    assert!(updates().save_issue.is_none());
    storage.reload_configuration().unwrap();
    let loaded = wait_for_reload(&storage);
    assert_eq!(loaded.settings.page_zoom, 110);
    assert_eq!(
        loaded.issues.len(),
        1,
        "the refused change is still reported"
    );

    storage.reset_settings(ResetScope::All).unwrap();
    let loaded = wait_for_reload(&storage);
    assert_eq!(loaded.settings.page_zoom, 100);
    assert!(loaded.issues.is_empty());
}

/// A site decision the file has no place for is kept until the file is mended, and holds no other
/// change back.
#[test]
fn a_blocked_site_decision_outlasts_the_broken_permissions_of_the_file() {
    use elaris_core::permissions::{PermissionKind, PermissionState};
    use elaris_core::settings::SettingsChange;

    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    paths.create_directories().expect("create profile");
    let config = paths.config_file.clone();
    let origin = "https://example.com";
    let allowed = "[permissions.\"https://example.com\"]\ncamera = \"allow\"\n";
    fs::write(&config, allowed).unwrap();
    let storage = Storage::open(paths).expect("open profile storage");

    fs::write(&config, "permissions = false\n").unwrap();
    storage
        .save_permission(origin.into(), PermissionKind::Camera, PermissionState::Ask)
        .unwrap();
    storage.save_setting(SettingsChange::PageZoom(90)).unwrap();
    storage.reload_configuration().unwrap();
    storage.flush_on_close().unwrap();
    let updates = storage.take_config_updates();
    assert!(updates.save_issue.is_some());
    assert!(matches!(updates.reloads[..], [(Err(_), _)]));
    let written = elaris_core::config::load_or_create(&config).unwrap();
    assert_eq!(written.settings.page_zoom, 90);

    fs::write(&config, allowed).unwrap();
    storage.reload_configuration().unwrap();
    let loaded = wait_for_reload(&storage);
    assert_eq!(
        loaded.permissions.state(origin, PermissionKind::Camera),
        PermissionState::Ask
    );
    assert!(!fs::read_to_string(&config).unwrap().contains("camera"));
}

#[test]
fn a_configuration_reload_belongs_to_one_profile_and_survives_another_closing() {
    let temp = TempDir::new();
    let open = |name: &str| {
        let paths = Paths::for_profile_root(&temp.0.join(name));
        paths.create_directories().expect("create profile");
        (
            paths.config_file.clone(),
            Storage::open(paths).expect("open profile storage"),
        )
    };
    let (first_config, first) = open("first");
    let (second_config, second) = open("second");
    fs::write(&first_config, "[search]\nengine = \"brave\"\n").unwrap();
    fs::write(&second_config, "[search]\nengine = \"bing\"\n").unwrap();

    first.reload_configuration().unwrap();
    let loaded = wait_for_reload(&first);
    assert_eq!(
        loaded.settings.search_engine,
        elaris_core::address::SearchEngine::Brave
    );
    assert!(
        second.take_config_updates().reloads.is_empty(),
        "another profile's reload never reaches this one"
    );

    drop(first);
    second.reload_configuration().unwrap();
    let loaded = wait_for_reload(&second);
    assert_eq!(
        loaded.settings.search_engine,
        elaris_core::address::SearchEngine::Bing
    );
}

fn titled_session(title: &str) -> Session {
    session_on(&format!("https://example.com/{title}"), title)
}

fn session_on(url: &str, title: &str) -> Session {
    Session::new(
        vec![SessionTab {
            url: url.into(),
            title: title.into(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    )
}

/// Makes session writes fail until the directory is removed: a file cannot replace it.
fn block_session_writes(session_file: &Path) {
    let _ = fs::remove_file(session_file);
    fs::create_dir(session_file).expect("block session writes");
}

#[test]
fn a_failed_session_write_is_reported_by_flush_and_retried_without_another_change() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let session_file = paths.session_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");
    storage.save_session(titled_session("A")).expect("queue A");
    storage.flush_on_close().expect("save A");

    block_session_writes(&session_file);
    storage.save_session(titled_session("B")).expect("queue B");
    storage
        .flush_on_close()
        .expect_err("flush reports the unsaved session");
    storage
        .flush_on_close()
        .expect_err("the failure stays reported until it is resolved");

    fs::remove_dir(&session_file).expect("restore session writes");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !session_file.exists() {
        assert!(std::time::Instant::now() < deadline, "no retry");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    storage.flush_on_close().expect("the retry resolved it");
    assert_eq!(
        load_session(&session_file).unwrap(),
        Some(titled_session("B"))
    );
}

#[test]
fn unsaved_sessions_yield_only_to_newer_saved_state() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let writable = Arc::new(AtomicBool::new(true));
    let mut saves = SessionSaves::new(path.clone(), Arc::clone(&writable), Arc::default());
    let snapshot = |title| Snapshot {
        sessions: std::iter::once(titled_session(title)).collect(),
        queued_at: std::time::Instant::now(),
    };

    // The newest failed snapshot is the one retried.
    block_session_writes(&path);
    saves.save(snapshot("failed")).unwrap_err();
    saves.save(snapshot("newer")).unwrap_err();
    // A failed commit is undone by its caller, so it must not become the retried snapshot.
    saves.commit(&snapshot("undone")).unwrap_err();
    fs::remove_dir(&path).unwrap();
    saves.retry().unwrap();
    assert_eq!(load_session(&path).unwrap(), Some(titled_session("newer")));
    assert!(saves.retry_in().is_none());

    // Saved newer state, ordinary or acknowledged, drops the failed snapshot.
    for commit in [false, true] {
        block_session_writes(&path);
        saves.save(snapshot("failed")).unwrap_err();
        fs::remove_dir(&path).unwrap();
        if commit {
            saves.commit(&snapshot("latest")).unwrap();
        } else {
            saves.save(snapshot("latest")).unwrap();
        }
        saves.retry().unwrap();
        assert_eq!(load_session(&path).unwrap(), Some(titled_session("latest")));
    }

    // A file held after the failure is left alone, and the snapshot still counts as unsaved.
    block_session_writes(&path);
    saves.save(snapshot("failed")).unwrap_err();
    fs::remove_dir(&path).unwrap();
    writable.store(false, Ordering::Release);
    saves.retry().unwrap_err();
    saves.commit(&snapshot("queued commit")).unwrap_err();
    saves.save(snapshot("queued save")).unwrap_err();
    assert!(!path.exists());
}

fn ticking_snapshot(title: &str) -> Snapshot {
    Snapshot {
        sessions: std::iter::once(session_on("https://timer.example/", title)).collect(),
        queued_at: std::time::Instant::now(),
    }
}

#[test]
fn title_changes_wait_and_only_the_latest_is_written() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let metrics = Arc::new(super::queue::QueueMetrics::default());
    let writable = Arc::new(AtomicBool::new(true));
    let mut saves = SessionSaves::new(path.clone(), writable, Arc::clone(&metrics));
    let on_disk = || load_session(&path).unwrap();

    saves.save(ticking_snapshot("0")).unwrap();
    for tick in 1..=20 {
        saves.save(ticking_snapshot(&tick.to_string())).unwrap();
    }
    assert_eq!(metrics.snapshot().session_writes, 1);
    assert_eq!(on_disk(), Some(session_on("https://timer.example/", "0")));

    // Its turn comes without another change.
    std::thread::sleep(saves.retry_in().expect("the latest title waits"));
    saves.retry_if_due().unwrap();
    assert_eq!(metrics.snapshot().session_writes, 2);
    assert_eq!(on_disk(), Some(session_on("https://timer.example/", "20")));
    assert!(saves.retry_in().is_none());

    // Any other change is written at once, and takes the waiting title with it.
    saves.save(ticking_snapshot("21")).unwrap();
    saves
        .save(Snapshot {
            sessions: std::iter::once(titled_session("elsewhere")).collect(),
            ..ticking_snapshot("")
        })
        .unwrap();
    assert_eq!(on_disk(), Some(titled_session("elsewhere")));
    assert!(saves.retry_in().is_none());
}

#[test]
fn a_change_to_skipped_windows_writes_the_waiting_title_immediately() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let writable = Arc::new(AtomicBool::new(true));
    let mut saves = SessionSaves::new(path.clone(), writable, Arc::default());
    saves.save(ticking_snapshot("0")).unwrap();
    saves.save(ticking_snapshot("1")).unwrap();
    let mut next = ticking_snapshot("2");
    next.sessions.guard_skipped([titled_session("closed")]);
    saves.save(next).unwrap();

    assert!(saves.retry_in().is_none());
    let saved = load_sessions(&path).unwrap().unwrap();
    assert_eq!(saved.skipped, [titled_session("closed")]);
    assert_eq!(saved.windows, [session_on("https://timer.example/", "2")]);
}

#[test]
fn a_waiting_title_that_cannot_be_written_is_reported_once_and_kept() {
    let temp = TempDir::new();
    let path = temp.0.join("session.json");
    let writable = Arc::new(AtomicBool::new(true));
    let mut saves = SessionSaves::new(path.clone(), writable, Arc::default());
    saves.save(ticking_snapshot("saved")).unwrap();
    saves.save(ticking_snapshot("waiting")).unwrap();

    block_session_writes(&path);
    let mut attempt = || {
        std::thread::sleep(saves.retry_in().expect("an unsaved title is tried again"));
        saves.retry_if_due()
    };
    attempt().expect_err("nothing else reported this failure");
    attempt().expect("a retry fails quietly");
    fs::remove_dir(&path).unwrap();
    attempt().unwrap();
    assert_eq!(
        load_session(&path).unwrap(),
        Some(session_on("https://timer.example/", "waiting"))
    );
}

#[test]
fn a_waiting_title_is_written_by_the_worker_and_on_close() {
    let temp = TempDir::new();
    let paths = Paths::for_profile_root(&temp.0);
    let session_file = paths.session_file.clone();
    let storage = Storage::open(paths).expect("open isolated storage");
    let on_disk = || load_session(&session_file).unwrap();
    let ticking = |title| session_on("https://timer.example/", title);

    storage.save_session(ticking("0")).expect("queue 0");
    storage.flush_on_close().expect("save 0");
    storage.save_session(ticking("1")).expect("queue 1");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while on_disk() != Some(ticking("1")) {
        assert!(std::time::Instant::now() < deadline, "never written");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    storage.save_session(ticking("2")).expect("queue 2");
    storage.flush_on_close().expect("save 2");
    assert_eq!(on_disk(), Some(ticking("2")));
}
