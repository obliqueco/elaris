// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

fn saved_after_navigation(navigate: impl FnOnce(&mut AppState, TabId)) -> Vec<String> {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("navigation");
    let mut state = window_with_tabs(&storage, "navigation");
    let tab = state.browser.active_tab().unwrap().id();
    navigate(&mut state, tab);
    state.persist_session_if_changed();
    storage.flush_on_close().unwrap();
    let saved = restored_urls(&paths).1;
    forget_registered(state.window_id);
    drop(state);
    drop(storage);
    std::fs::remove_dir_all(root).unwrap();
    saved
}

#[test]
fn navigating_to_an_internal_page_saves_it_without_another_tab_change() {
    let address = "elaris://settings/privacy";
    let route = elaris_session::internal::InternalRoute::parse(address).unwrap();
    let saved = saved_after_navigation(|state, tab| {
        state.browser.navigate_internal(tab, route).unwrap();
    });
    assert_eq!(saved, [address, "https://navigation-b.example/"]);
}

#[test]
fn navigating_without_an_engine_saves_the_address_without_waiting_for_a_load() {
    let address = "https://next.example/";
    let saved = saved_after_navigation(|state, tab| state.browser.navigate(tab, address).unwrap());
    assert_eq!(saved, [address, "https://navigation-b.example/"]);
}

#[test]
fn selection_reuses_saved_tabs_only_while_the_snapshot_is_current() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("selection");
    let mut state = window_with_tabs(&storage, "selection");
    let first = state.browser.tabs()[0].id();
    let second = state.browser.tabs()[1].id();
    let initial = state.last_saved_session.clone().unwrap();
    state.activate(second);
    state.persist_session_if_changed();
    let selected = state.last_saved_session.as_ref().unwrap();
    assert_eq!(selected.active_tab, 1);
    assert!(Arc::ptr_eq(&initial.tabs, &selected.tabs));
    assert_eq!(initial.active_tab, 0);

    // A requested navigation has changed the URL even before the engine reports a load.
    state
        .browser
        .navigate(second, "https://next.example/")
        .unwrap();
    state.activate(first);
    state.persist_session_if_changed();
    let saved = state.last_saved_session.as_ref().unwrap();
    assert_eq!(saved.tabs[1].url, "https://next.example/");
    assert_eq!(saved.active_tab, 0);

    state.browser.place_split(second, 0);
    state.activate(first);
    state.persist_session_if_changed();
    assert!(state.last_saved_session.as_ref().unwrap().split.is_some());
    state.browser.show_no_tab();
    state.persist_session_if_changed();
    assert!(state.last_saved_session.as_ref().unwrap().blank);
    state.activate(second);
    state.persist_session_if_changed();
    assert_eq!(state.last_saved_session, Some(state.session_snapshot()));

    let profile = elaris_core::context::ProfileId::DEFAULT;
    let work = state
        .browser
        .create_space("Work", None, None, profile)
        .unwrap();
    state.browser.focus_space(work);
    state.browser.open_tab("https://work.example/").unwrap();
    state.persist_session_if_changed();
    state.activate(first);
    state.persist_session_if_changed();
    assert_eq!(state.last_saved_session, Some(state.session_snapshot()));

    // Clearing history updates the shared registry before the window's local snapshot.
    state.clear_saved_history(profile).unwrap();
    state.activate(second);
    state.persist_session_if_changed();
    storage.flush_on_close().unwrap();
    assert!(restored_urls(&paths).1.is_empty());
    drop(state);
    drop(storage);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
#[ignore = "manual session write measurement, run alone with --nocapture"]
fn tab_selection_write_cost() {
    use std::os::unix::fs::MetadataExt;
    use std::time::{Duration, Instant};

    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("switch");
    let mut state = AppState::new(None);
    state.storage = Some(Arc::clone(&storage));
    let tabs = (0..500)
        .map(|i| SessionTab {
            url: format!("https://example.com/{i}"),
            title: format!("Tab {i}"),
            custom_title: None,
            pinned_page: None,
            favicon: Some(Arc::new(elaris_session::SessionFavicon::new(
                32,
                32,
                vec![i as u8; 32 * 32 * 4],
            ))),
        })
        .collect();
    state.restore_session(&Session::new(tabs, 0));
    state.persist_session();
    storage.flush_on_close().unwrap();
    let initial = storage.queue_metrics().session_writes;
    let mut inode = std::fs::metadata(&paths.session_file).unwrap().ino();
    let mut replacements = 0;
    let mut bytes = 0;
    let start = Instant::now();
    let mut last = Duration::ZERO;
    for index in 1..=20 {
        state.activate(state.browser.tabs()[index].id());
        state.persist_session_if_changed();
        // Include the final deadline without asking the worker to flush.
        let until = Duration::from_millis(170 * index as u64 + if index == 20 { 1500 } else { 0 });
        while start.elapsed() < until {
            std::thread::sleep(Duration::from_millis(5));
            let file = std::fs::metadata(&paths.session_file).unwrap();
            if file.ino() != inode {
                inode = file.ino();
                replacements += 1;
                bytes += file.len();
                last = start.elapsed();
            }
        }
    }
    let expected = state.session_snapshot();
    assert_eq!(expected.active_tab, 20);
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert_eq!(saved.windows, std::slice::from_ref(&expected));
    storage.flush_on_close().unwrap();
    assert_eq!(
        storage.queue_metrics().session_writes - initial,
        replacements
    );
    forget_registered(state.window_id);
    drop(state);
    drop(storage);
    let reopened = Storage::open(paths).unwrap().take_sessions().unwrap();
    assert_eq!(reopened, [expected]);
    println!(
        "500 tabs, 20 switches: replacements={replacements} bytes={bytes} last_ms={} reopened={}",
        last.as_millis(),
        reopened[0].active_tab
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn concurrent_window_churn_keeps_the_final_session_snapshot_complete() {
    const WINDOWS: usize = 6;
    const UPDATES_PER_WINDOW: usize = 64;

    let id = NEXT_STORAGE_STRESS.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "elaris-window-session-stress-{}-{id}",
        std::process::id()
    ));
    let paths = Paths {
        application_dir: root.clone(),
        profile_dir: root.join("profile"),
        history_file: root.join("history.sqlite"),
        session_file: root.join("session.json"),
        download_history_file: root.join("downloads.json"),
        bookmarks_file: root.join("bookmarks.toml"),
        passport_file: root.join("passport.json"),
        config_file: root.join("config.toml"),
    };
    let storage = Arc::new(Storage::open(paths.clone()).expect("open isolated storage"));
    let registry = Arc::new(Mutex::new(BTreeMap::new()));

    let workers: Vec<_> = (0..WINDOWS)
        .map(|window| {
            let storage = Arc::clone(&storage);
            let registry = Arc::clone(&registry);
            std::thread::spawn(move || {
                let window_id = 20_000 + window as u64;
                let destination_id = 20_000 + ((window + 1) % WINDOWS) as u64;
                for update in 0..UPDATES_PER_WINDOW {
                    let mut sessions = registry.lock().expect("session registry poisoned");
                    let mut source = sessions
                        .remove(&window_id)
                        .unwrap_or_else(|| Session::new(Vec::new(), 0));
                    Arc::make_mut(&mut source.tabs).push(Arc::new(SessionTab {
                        url: format!("https://window-{window}-update-{update}.example/"),
                        title: format!("Window {window} update {update}"),
                        custom_title: None,
                        pinned_page: None,
                        favicon: None,
                    }));
                    let destination = sessions
                        .entry(destination_id)
                        .or_insert_with(|| Session::new(Vec::new(), 0));
                    Arc::make_mut(&mut destination.tabs)
                        .push(Arc::make_mut(&mut source.tabs).remove(0));
                    if update % 11 == 0 {
                        Arc::make_mut(&mut destination.tabs)
                            .append(Arc::make_mut(&mut source.tabs));
                    } else {
                        sessions.insert(window_id, source);
                    }
                    storage
                        .save_sessions_for_launch(&sessions.values().cloned().collect())
                        .unwrap();
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("window persistence worker completes");
    }

    let expected: Vec<_> = {
        let current = registry.lock().expect("session registry poisoned");
        storage
            .save_sessions_for_launch(&current.values().cloned().collect())
            .unwrap();
        current.values().cloned().collect()
    };
    storage
        .commit_merged_session(&expected.iter().cloned().collect())
        .expect("acknowledge final multi-window snapshot");
    storage
        .flush_on_close()
        .expect("drain all window snapshots");

    let restore_storage = Storage::open(paths.clone()).expect("reopen window snapshot");
    let restored = restore_storage
        .take_sessions()
        .expect("restore window snapshot");
    assert_eq!(restored, expected);
    let urls: Vec<_> = restored
        .iter()
        .flat_map(|session| session.tabs.iter().map(|tab| tab.url.as_str()))
        .collect();
    assert_eq!(urls.len(), WINDOWS * UPDATES_PER_WINDOW);
    assert_eq!(
        urls.iter().copied().collect::<HashSet<_>>().len(),
        urls.len()
    );

    let metrics = storage.queue_metrics();
    assert_eq!(metrics.queued, 0);
    assert!(metrics.peak_queued > 0);
    assert!(metrics.session_writes > 0);
    assert!(!metrics.worst_session_latency.is_zero());
    println!(
        "headless window churn: peak_queue={} session_writes={} worst_save_ms={:.2}",
        metrics.peak_queued,
        metrics.session_writes,
        metrics.worst_session_latency.as_secs_f64() * 1000.0,
    );

    drop(storage);
    drop(restore_storage);
    std::fs::remove_dir_all(root).expect("remove isolated stress profile");
}

#[test]
fn quitting_with_a_window_open_restores_its_tabs() {
    let _registry = super::session_registry_guard();
    fn storage_paths(label: &str) -> (std::path::PathBuf, Paths) {
        let id = NEXT_STORAGE_STRESS.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "elaris-session-lifecycle-{label}-{}-{id}",
            std::process::id()
        ));
        let paths = Paths {
            application_dir: root.clone(),
            profile_dir: root.join("profile"),
            history_file: root.join("history.sqlite"),
            session_file: root.join("session.json"),
            download_history_file: root.join("downloads.json"),
            bookmarks_file: root.join("bookmarks.toml"),
            passport_file: root.join("passport.json"),
            config_file: root.join("config.toml"),
        };
        (root, paths)
    }

    fn state_with_tabs(storage: &Arc<Storage>) -> (AppState, Session) {
        let mut state = AppState::new(Some("https://first.example/"));
        state.storage = Some(Arc::clone(storage));
        let first = state.browser.active_tab().expect("first tab exists").id();
        let second = state
            .browser
            .open_tab("https://second.example/")
            .expect("open second tab");
        state
            .browser
            .open_tab("https://third.example/")
            .expect("open third tab");
        state.activate(second);
        state.persist_session();
        storage
            .flush_on_close()
            .expect("save the earlier selection");
        state.activate(first);
        state.persist_session_if_changed();
        let expected = state.session_snapshot();
        (state, expected)
    }

    let (normal_root, normal_paths) = storage_paths("quit");
    let normal_storage = Arc::new(Storage::open(normal_paths.clone()).expect("open storage"));
    let (mut normal_state, expected) = state_with_tabs(&normal_storage);
    crate::app::shut_down(&mut normal_state, &mut Tx::default());
    forget_registered(normal_state.window_id);
    drop(normal_state);
    drop(normal_storage);

    let restored_storage = Storage::open(normal_paths).expect("reopen storage after quit");
    assert_eq!(restored_storage.take_sessions(), Some(vec![expected]));
    drop(restored_storage);
    std::fs::remove_dir_all(normal_root).expect("remove normal quit profile");
}

#[test]
fn polling_a_closed_final_window_does_not_overwrite_the_closed_session() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("final");
    let mut state = window_with_tabs(&storage, "final-poll");
    crate::app::window_closed(&mut state, &mut Tx::default());
    // A hidden macOS host keeps polling after close, so the poll path runs on a closed window.
    state.persist_session_if_changed();
    storage.flush_on_close().expect("flush session writes");

    assert_ne!(registered_session_is_empty(state.window_id), Some(true));
    let raw = std::fs::read_to_string(&paths.session_file).expect("read session file");
    let file: serde_json::Value = serde_json::from_str(&raw).expect("parse session file");
    // The closed window's real tabs restore; it is never saved as an empty window.
    assert_eq!(file["restore_on_launch"], true, "{raw}");
    assert_no_zero_tab_window(&file, &raw);
    assert!(raw.contains("final-poll-a.example"), "{raw}");
    assert!(raw.contains("final-poll-b.example"), "{raw}");

    forget_registered(state.window_id);
    drop(state);
    drop(storage);
    std::fs::remove_dir_all(root).expect("remove closed poll profile");
}

#[test]
fn closing_the_final_window_then_quitting_restores_it() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("restore-a");
    let mut a = window_with_tabs(&storage, "restore-a");
    // Linux runs on_close before quitting() is true, then the app shuts down.
    crate::app::window_closed(&mut a, &mut Tx::default());
    storage.flush_on_close().expect("flush after close");
    assert!(restored_urls(&paths).0, "the close write already restores");
    crate::app::shut_down(&mut a, &mut Tx::default());
    storage.flush_on_close().expect("flush session writes");
    drop(storage);

    let reopened = Storage::open(paths.clone()).expect("reopen storage");
    let sessions = reopened.take_sessions().expect("restore_on_launch is true");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].tabs.len(), 2);
    let mut restored = AppState::new(None);
    restored.settings.set_startup(StartupMode::BlankWindow);
    restored.open_start_page(None, sessions.first());
    assert!(restored.browser.tabs().is_empty());
    restored.settings.set_startup(StartupMode::RestoreSession);
    restored.open_start_page(None, sessions.first());
    assert_eq!(restored.session_snapshot(), sessions[0]);
    drop(reopened);
    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert!(urls.contains(&"https://restore-a-a.example/".to_owned()));
    assert!(urls.contains(&"https://restore-a-b.example/".to_owned()));

    forget_registered(a.window_id);
    drop(a);
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn pinned_sites_survive_quit_and_relaunch_with_or_without_a_url() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("pinned-launch");
    let mut state = window_with_tabs(&storage, "launch");
    let tab = state.browser.active_tab().unwrap().id();
    let mut tx = Tx::default();
    state.move_tab_to_section_animated(tab, TabSection::Pinned, &mut tx);
    crate::app::shut_down(&mut state, &mut tx);
    forget_registered(state.window_id);
    drop(state);
    drop(storage);

    let sessions = Storage::open(paths).unwrap().take_sessions().unwrap();
    let link = "https://link.example/";
    for start in [None, Some(link), Some("unsupported://invalid")] {
        let mut restored = AppState::new(None);
        restored.open_start_page(start, sessions.first());
        let pin = restored
            .browser
            .section_tabs(TabSection::Pinned)
            .next()
            .expect("saved pin");
        assert_eq!(pin.url, "https://launch-a.example/");
        assert_eq!(pin.pinned_page().unwrap().url, pin.url);
        assert_eq!(restored.browser.tabs().len(), 2);
        if start == Some(link) {
            assert_eq!(active_url(&restored), link);
        } else {
            assert_eq!(restored.session_snapshot(), sessions[0]);
            assert_eq!(restored.address_error.is_some(), start.is_some());
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reopening_the_final_window_keeps_pins_beside_the_new_tab() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("pinned-reopen");
    let mut state = window_with_tabs(&storage, "reopen");
    let tab = state.browser.active_tab().unwrap().id();
    let mut tx = Tx::default();
    state.move_tab_to_section_animated(tab, TabSection::Pinned, &mut tx);
    crate::app::window_closed(&mut state, &mut tx);

    let mut reopened = AppState::new_window();
    reopened.storage = Some(Arc::clone(&storage));
    assert_eq!(
        active_url(&reopened),
        elaris_session::internal::InternalPage::NewTab.address()
    );
    assert_eq!(reopened.browser.tabs().len(), 2);
    let pin = reopened
        .browser
        .section_tabs(TabSection::Pinned)
        .next()
        .unwrap();
    assert_eq!(pin.url, "https://reopen-a.example/");
    assert_eq!(AppState::new_window().browser.tabs().len(), 1);
    reopened
        .browser
        .navigate(reopened.browser.active_tab().unwrap().id(), "next.example")
        .unwrap();
    crate::app::shut_down(&mut reopened, &mut tx);

    let sessions = Storage::open(paths).unwrap().take_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].pinned, [0]);
    assert_eq!(sessions[0].tabs[0].url, "https://reopen-a.example/");
    drop((state, reopened, storage));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn polling_a_closed_window_keeps_it_out_of_a_multi_window_session() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("multi");
    let mut kept = window_with_tabs(&storage, "kept-poll");
    let mut closed = window_with_tabs(&storage, "closed-poll");
    register_test_window(kept.window_id);
    register_test_window(closed.window_id);
    crate::app::window_closed(&mut closed, &mut Tx::default());
    assert_eq!(
        registered_session_is_empty(closed.window_id),
        None,
        "closing one of several windows removes its session"
    );
    closed.persist_session_if_changed();
    kept.persist_session();
    storage.flush_on_close().expect("flush session writes");

    assert_eq!(registered_session_is_empty(closed.window_id), None);
    let raw = std::fs::read_to_string(&paths.session_file).expect("read session file");
    let file: serde_json::Value = serde_json::from_str(&raw).expect("parse session file");
    let urls: Vec<&str> = file["windows"]
        .as_array()
        .expect("windows array")
        .iter()
        .flat_map(|window| window["tabs"].as_array().expect("tabs array"))
        .map(|tab| tab["url"].as_str().expect("tab url"))
        .collect();
    assert!(urls.contains(&"https://kept-poll-a.example/"), "{raw}");
    assert!(urls.contains(&"https://kept-poll-b.example/"), "{raw}");
    assert!(!urls.iter().any(|url| url.contains("closed-poll")), "{raw}");
    assert_eq!(file["restore_on_launch"], true, "{raw}");
    assert_no_zero_tab_window(&file, &raw);

    crate::app::unregister_window(kept.window_id);
    crate::app::remove_window_session(&kept.shared, kept.window_id, &storage);
    drop(kept);
    drop(closed);
    drop(storage);
    std::fs::remove_dir_all(root).expect("remove closed poll profile");
}

#[test]
fn a_private_window_does_not_stop_the_last_normal_window_from_restoring() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("private-remains");
    let mut normal = window_with_tabs(&storage, "private-remains");
    let mut private = AppState::new_private_window_with_url("https://secret.example/");
    private.storage = Some(Arc::clone(&storage));
    register_test_window(normal.window_id);
    register_test_window(private.window_id);

    crate::app::window_closed(&mut normal, &mut Tx::default());
    storage.flush_on_close().expect("flush session writes");
    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert!(urls.contains(&"https://private-remains-a.example/".to_owned()));
    assert!(urls.contains(&"https://private-remains-b.example/".to_owned()));
    let after_normal = std::fs::read_to_string(&paths.session_file).expect("read session file");
    let writes = storage.queue_metrics().session_writes;

    crate::app::window_closed(&mut private, &mut Tx::default());
    storage.flush_on_close().expect("flush session writes");
    assert_eq!(
        storage.queue_metrics().session_writes,
        writes,
        "closing a private window writes no session"
    );
    let after_private = std::fs::read_to_string(&paths.session_file).expect("read session file");
    assert_eq!(after_private, after_normal);
    assert!(!after_private.contains("secret.example"));

    forget_registered(normal.window_id);
    drop(storage);
    drop((normal, private));
    std::fs::remove_dir_all(root).expect("remove profile");
}
