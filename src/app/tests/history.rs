// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::storage::HistoryMutation;
use elaris_core::history::ArchivedTab;
use elaris_ui::Mods;
use std::sync::Arc;

const DOWNLOADS_NOT_CLEARED: &str =
    "Could not clear the download history. Only All time clears a damaged one.";

#[test]
fn archive_persists_searches_reopens_in_space_and_clears_with_history() {
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
    let mut state = AppState::new(Some("elaris://history"));
    state.storage = Some(store.clone());
    let mut tx = Tx::default();
    let home = state.browser.active_space();
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(work, &mut tx);
    let id = state.browser.open_tab("docs.example").unwrap();
    state.browser.tab_mut(id).unwrap().title = "Überblick".into();
    state.close_now(id);
    state.switch_space(home, &mut tx);
    store.flush_on_close().unwrap();
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    let page = db.list_page("ÜBER", None, true).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(
        db.list_page(&page.entries[0].date, None, true)
            .unwrap()
            .entries
            .len(),
        1
    );
    state.toggle_archive(&mut tx);
    state.history_page.input.replace_text("work");
    state.history_search_changed(&mut tx);
    store.flush_on_close().unwrap();
    state.poll_history_page(&mut tx);
    store.flush_on_close().unwrap();
    state.poll_history_page(&mut tx);
    let url = state.history_page.page.as_ref().unwrap().entries[0]
        .entry
        .url
        .clone();
    state.open_history_entry(&url, false, &mut tx);
    assert_eq!(state.browser.active_space(), work);
    assert_eq!(state.browser.active_tab().unwrap().url, url);
    db.clear().unwrap();
    assert!(db.list_page("", None, true).unwrap().entries.is_empty());
}

#[test]
fn auto_archive_waits_for_storage_and_rechecks_visible_and_busy_tabs() {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let mut state = AppState::new(Some("active.example"));
    let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
    state.storage = Some(store.clone());
    let mut tx = Tx::default();
    let active = state.browser.active_tab().unwrap().id();
    let idle = state.browser.open_tab("idle.example").unwrap();
    let music = state.browser.open_tab("music.example").unwrap();
    let resumed = state.browser.open_tab("resumed.example").unwrap();
    let pin = state.browser.open_tab("pin.example").unwrap();
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    state.activate(active);
    for id in [active, idle, music, resumed, pin] {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.loading = false;
        tab.last_seen = Instant::now() - Duration::from_secs(90000);
    }
    state.browser.tab_mut(music).unwrap().playing_audio = true;
    state.poll_archive(&mut tx);
    assert_eq!(state.browser.tabs().len(), 5);
    state.set_archive_hours(24);
    state.poll_archive(&mut tx);
    assert_eq!(state.browser.tabs().len(), 5);
    state.activate(resumed);
    store.flush_on_close().unwrap();
    state.poll_archive(&mut tx);
    assert!(state.browser.tab(idle).is_none());
    for id in [active, music, resumed, pin] {
        assert!(state.browser.tab(id).is_some());
    }
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    assert_eq!(
        db.list_page("idle.example", None, true)
            .unwrap()
            .entries
            .len(),
        1
    );
    let mut state = AppState::new_private_window();
    state.storage = Some(store.clone());
    let private = state.browser.open_tab("secret.example").unwrap();
    state.close_now(private);
    store.flush_on_close().unwrap();
    assert!(
        db.list_page("secret", None, true)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn download_history_reset_waits_for_storage_and_reports_failure_with_or_without_visits() {
    for history in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = storage::Paths::for_profile_root(root.path());
        // An atomic file replacement cannot overwrite a directory.
        std::fs::create_dir(&paths.download_history_file).unwrap();
        let db = elaris_core::history::History::open(&paths.history_file).unwrap();
        db.record_visit("https://saved.example/", "Saved").unwrap();
        let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        state.storage = Some(store.clone());
        let mut tx = Tx::default();
        let clear = |state: &mut AppState, tx: &mut Tx| {
            state.open_clear_data();
            state.update_clear_data(|dialog| {
                dialog.history = history;
                dialog.engine.cache = false;
                dialog.engine.site_data = false;
                dialog.engine.download_history = true;
            });
            state.confirm_clear_data(tx);
            assert!(state.toasts.shown.is_empty());
            store.flush_on_close().unwrap();
            state.poll_history_page(tx);
            assert!(state.poll_clear_data(tx));
        };
        clear(&mut state, &mut tx);
        assert_eq!(state.clear_data_failure(), Some(DOWNLOADS_NOT_CLEARED));
        assert!(state.toasts.shown.is_empty());
        assert_eq!(
            db.list_page("", None, false).unwrap().entries.is_empty(),
            history
        );

        std::fs::remove_dir(&paths.download_history_file).unwrap();
        clear(&mut state, &mut tx);
        assert_eq!(std::fs::read(&paths.download_history_file).unwrap(), b"[]");
        assert!(state.clear_data_failure().is_none());
        assert_eq!(state.toasts.shown.len(), 1);
        assert_eq!(state.toasts.shown[0].toast.message, "Browsing data cleared");
    }
}

fn clear_downloads(state: &mut AppState, range: ClearRange, history: bool) {
    state.open_clear_data();
    state.update_clear_data(|dialog| {
        dialog.range = range;
        dialog.history = history;
        dialog.engine = elaris::engine_api::BrowsingData {
            download_history: true,
            ..Default::default()
        };
    });
    let mut tx = Tx::default();
    state.confirm_clear_data(&mut tx);
    assert!(state.toasts.shown.is_empty());
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    state.poll_history_page(&mut tx);
    assert!(state.poll_clear_data(&mut tx));
}

#[test]
fn bounded_download_history_clear_preserves_older_records_before_and_after_startup() {
    use elaris_core::downloads::{Download, DownloadId};
    use std::time::UNIX_EPOCH;

    for applied in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = storage::Paths::for_profile_root(root.path());
        let saved = |path: &str| {
            Download::saved(
                DownloadId::next().unwrap(),
                String::new(),
                Ok(path.into()),
                false,
            )
        };
        let mut old = saved("old.bin");
        old.started_at = UNIX_EPOCH;
        std::fs::write(
            &paths.download_history_file,
            elaris_core::download_history::encode(&[old, saved("recent.bin")]).unwrap(),
        )
        .unwrap();
        let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        state.storage = Some(store.clone());
        if applied {
            let data = store.wait_startup_data().unwrap();
            for download in data.download_history.iter() {
                state.browser.seed_download(download.clone());
            }
            store.mark_startup_data_applied();
        }
        let mut retained = saved("retained.bin");
        retained.started_at = UNIX_EPOCH;
        state.browser.seed_download(retained);
        state.browser.seed_download(saved("new.bin"));
        clear_downloads(&mut state, ClearRange::LastHour, false);
        assert!(state.clear_data_failure().is_none());
        assert_eq!(state.toasts.shown.len(), 1);
        let kept = elaris_core::download_history::load(&paths.download_history_file).unwrap();
        assert_eq!(
            kept.iter()
                .map(|item| item.filename.as_str())
                .collect::<Vec<_>>(),
            ["old.bin", "retained.bin"]
        );
        if !applied {
            let data = store.wait_startup_data().unwrap();
            for download in data.download_history.iter() {
                state.browser.seed_download(download.clone());
            }
            store.mark_startup_data_applied();
            assert!(state.poll_history_page(&mut Tx::default()));
        }
        let mut listed: Vec<_> = state
            .browser
            .downloads()
            .into_iter()
            .map(|item| item.filename)
            .collect();
        listed.sort();
        assert_eq!(listed, ["old.bin", "retained.bin"]);
    }
}

#[test]
fn a_failed_download_history_clear_leaves_every_record_for_the_next_save() {
    use elaris_core::downloads::{Download, DownloadId};

    for (range, applied) in [
        (ClearRange::LastHour, false),
        (ClearRange::LastHour, true),
        (ClearRange::AllTime, false),
        (ClearRange::AllTime, true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let paths = storage::Paths::for_profile_root(root.path());
        let path = &paths.download_history_file;
        let saved = |path: &str| {
            Download::saved(
                DownloadId::next().unwrap(),
                String::new(),
                Ok(path.into()),
                false,
            )
        };
        std::fs::write(
            path,
            elaris_core::download_history::encode(&[saved("restored.bin")]).unwrap(),
        )
        .unwrap();
        let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
        let restored = store.wait_startup_data().unwrap().download_history;
        // An atomic file replacement cannot overwrite a directory.
        std::fs::remove_file(path).unwrap();
        std::fs::create_dir(path).unwrap();
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        state.storage = Some(store.clone());
        let apply = |state: &AppState| {
            state.browser.seed_download(restored[0].clone());
            store.mark_startup_data_applied();
        };
        if applied {
            apply(&state);
        }
        state.browser.seed_download(saved("new.bin"));
        clear_downloads(&mut state, range, false);
        assert_eq!(state.clear_data_failure(), Some(DOWNLOADS_NOT_CLEARED));
        if !applied {
            apply(&state);
            state.poll_history_page(&mut Tx::default());
        }
        assert_eq!(state.browser.downloads().len(), 2);

        std::fs::remove_dir(path).unwrap();
        store
            .save_download_history(state.browser.downloads())
            .unwrap();
        store.flush_on_close().unwrap();
        assert_eq!(elaris_core::download_history::load(path).unwrap().len(), 2);

        clear_downloads(&mut state, range, false);
        assert!(state.clear_data_failure().is_none());
        assert!(state.browser.downloads().is_empty());
        assert_eq!(std::fs::read(path).unwrap(), b"[]");
    }
}

#[test]
fn bounded_download_history_clear_reports_protection_and_write_errors() {
    for protected in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let paths = storage::Paths::for_profile_root(root.path());
        let path = &paths.download_history_file;
        if protected {
            std::fs::write(path, b"[{").unwrap();
        }
        let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
        store.wait_startup_data().unwrap();
        store.mark_startup_data_applied();
        if !protected {
            std::fs::create_dir(path).unwrap();
        }
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        state.storage = Some(store.clone());
        clear_downloads(&mut state, ClearRange::LastHour, true);
        assert!(state.toasts.shown.is_empty());
        assert_eq!(state.clear_data_failure(), Some(DOWNLOADS_NOT_CLEARED));
        if protected {
            store.save_download_history(Vec::new()).unwrap();
            store.flush_on_close().unwrap();
            assert_eq!(std::fs::read(path).unwrap(), b"[{");
        }
    }
}

#[cfg(unix)]
#[test]
fn bounded_download_history_clear_reports_encoding_errors() {
    use elaris_core::downloads::{Download, DownloadId};
    use std::os::unix::ffi::OsStrExt;
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    std::fs::write(&paths.download_history_file, b"[ ]").unwrap();
    let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
    let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
    state.storage = Some(store);
    let mut invalid = Download::saved(
        DownloadId::next().unwrap(),
        String::new(),
        Ok(std::ffi::OsStr::from_bytes(b"\xff").into()),
        false,
    );
    invalid.started_at = std::time::UNIX_EPOCH;
    state.browser.seed_download(invalid);
    clear_downloads(&mut state, ClearRange::LastHour, false);
    assert_eq!(state.clear_data_failure(), Some(DOWNLOADS_NOT_CLEARED));
    assert!(state.toasts.shown.is_empty());
    assert_eq!(std::fs::read(paths.download_history_file).unwrap(), b"[ ]");
}

#[test]
fn background_history_only_rebuilds_windows_showing_results() {
    let root = tempfile::tempdir().unwrap();
    let store = Arc::new(Storage::open(storage::Paths::for_profile_root(root.path())).unwrap());
    let mut state = AppState::new(Some("https://current.example/"));
    state.storage = Some(store.clone());
    let mut window =
        elaris_ui::Runtime::new(state, crate::ui::view, (960.0, 640.0), Default::default());
    window.poll = Some(crate::app::poll);
    store.flush_on_close().unwrap();
    super::settle(&mut window);
    let before = window.stats.commits;
    for i in 0..8 {
        store
            .history()
            .record_visit(&format!("https://saved-{i}.example/"), "Saved")
            .unwrap();
        store.flush_on_close().unwrap();
        window.frame(0.01);
    }
    assert_eq!(window.stats.commits - before, 0);

    window.update(|state, _| {
        state.open_omnibox(crate::omnibox::Mode::New);
        state.omnibox.input.insert("saved");
        state.omnibox_edited();
    });
    super::settle(&mut window);
    assert!(window.state.omnibox.completion_pending());
    let before = window.stats.commits;
    store.history().request_search("saved").unwrap();
    store.flush_on_close().unwrap();
    window.frame(0.01);
    assert!(window.stats.commits > before);
    assert!(!window.state.omnibox.completion_pending());
}

#[test]
fn clearing_all_data_resets_automatic_suggestions_but_keeps_explicit_bookmarks() {
    use crate::omnibox::{Action, Mode, Scope, Section};
    use elaris_core::bookmarks::BookmarkId;

    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let store = Arc::new(Storage::open(paths.clone()).unwrap());
    let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
    state.storage = Some(store.clone());
    let saved = "https://www.highfield.example/videos";
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Videos", saved, 1)
        .unwrap();
    store
        .history()
        .record_visit("https://hidden.example/", "Hidden")
        .unwrap();
    let type_hi = |state: &mut AppState| {
        state.open_omnibox(Mode::New);
        state.omnibox.input.insert("hi");
        state.omnibox_edited();
        state.request_history_search();
        state.storage.as_ref().unwrap().flush_on_close().unwrap();
        state.poll_omnibox_history();
    };
    type_hi(&mut state);
    assert_eq!(state.omnibox.input.text, "hidden.example/");
    assert!(state.suggestions().iter().any(|row| row.title == "Videos"));

    let mut other = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
    other.storage = Some(store.clone());
    let (engine, fake) = crate::engine::Engine::fake();
    other.browser.connect(engine);
    other.open_clear_data();
    other.update_clear_data(|dialog| dialog.engine.download_history = true);
    let mut tx = Tx::default();
    other.confirm_clear_data(&mut tx);
    for command in fake.commands.try_iter() {
        if let crate::engine::Command::ClearBrowsingData(None, _, reply) = command {
            reply.answer(Ok(()));
        }
    }
    store.flush_on_close().unwrap();
    other.poll_clear_data(&mut tx);
    assert!(!other.clearing_data());
    assert!(other.clear_data_failure().is_none());
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    assert!(db.search("hi", 10).unwrap().is_empty());
    assert!(store.history().frequent(10).is_empty());
    assert!(store.history().search("hi", 10).is_empty());

    let check = |state: &AppState| {
        assert_eq!(state.omnibox.input.text, "hi");
        assert!(state.omnibox.site().is_none());
        assert!(
            state
                .suggestions()
                .iter()
                .all(|row| matches!(row.action, Action::Search(_))
                    || row.section == Section::QuickActions)
        );
    };
    state.poll_omnibox_history();
    check(&state);
    type_hi(&mut state);
    check(&state);
    state.set_omnibox_scope(Scope::Bookmarks, &mut tx);
    assert_eq!(
        state.suggestions()[0].action,
        Action::VisitRecent(saved.into())
    );
    drop(other);
    state.storage = None;
    drop(store);
    state.storage = Some(Arc::new(Storage::open(paths).unwrap()));
    type_hi(&mut state);
    check(&state);
}

#[test]
fn a_clear_in_another_window_cannot_reveal_a_queued_history_page() {
    for received in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let store = Arc::new(Storage::open(storage::Paths::for_profile_root(root.path())).unwrap());
        let mut state = AppState::new(Some("elaris://history"));
        state.storage = Some(store.clone());
        settle(&mut state);
        let url = "https://cleared.example/";
        store.history().record_visit(url, "Cleared").unwrap();
        store.flush_on_close().unwrap();
        let poll = |state: &mut AppState| crate::app::poll(state, 0.0, &mut Tx::default());
        state.request_history_page();
        store.flush_on_close().unwrap();
        assert!(state.history_page.loading);
        assert!(listed(&state).is_empty());
        if received {
            poll(&mut state);
            assert_eq!(listed(&state), [url]);
        }

        store
            .history()
            .mutate(state.window_id + 1, HistoryMutation::Clear)
            .unwrap();
        store.flush_on_close().unwrap();
        poll(&mut state);
        assert!(listed(&state).is_empty(), "already received: {received}");
        settle(&mut state);
        assert!(listed(&state).is_empty());
        assert!(!state.history_page.loading);
    }
}

#[test]
fn an_open_history_page_follows_changes_from_another_window() {
    let root = tempfile::tempdir().unwrap();
    let store =
        std::sync::Arc::new(Storage::open(storage::Paths::for_profile_root(root.path())).unwrap());
    let settle = |state: &mut AppState| {
        for _ in 0..3 {
            crate::app::poll(state, 0.0, &mut Tx::default());
            store.flush_on_close().unwrap();
        }
    };
    let shown = |state: &AppState| state.history_page.page.as_ref().unwrap().entries.len();
    let url = "https://saved.example/";
    let mut state = AppState::new(Some("elaris://history"));
    state.storage = Some(store.clone());
    settle(&mut state);
    assert_eq!(shown(&state), 0);

    store.history().record_visit(url, "Saved").unwrap();
    store.flush_on_close().unwrap();
    settle(&mut state);
    assert_eq!(shown(&state), 1);

    store.history().request_search("saved").unwrap();
    store.flush_on_close().unwrap();
    crate::app::poll(&mut state, 0.0, &mut Tx::default());
    assert!(!state.history_page.loading);

    state.toggle_history_selection(url);
    state.history_page.confirming = Some(crate::app::HistoryConfirm::Delete);
    let other = state.window_id + 1;
    store
        .history()
        .mutate(other, HistoryMutation::Clear)
        .unwrap();
    store.flush_on_close().unwrap();
    settle(&mut state);
    assert_eq!(shown(&state), 0);
    assert!(state.history_page.selected.is_empty());
    assert_eq!(
        state.history_page.confirming, None,
        "nothing left to delete"
    );
}

#[test]
fn clearing_browsing_data_in_a_private_window_keeps_saved_data() {
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    db.record_visit("https://saved.example/", "Saved").unwrap();
    // Clears history and downloads for all time, then says what is left of each.
    let clear = |private: bool| {
        let mut state = AppState::new_in(&crate::profiles::ProfileShared::detached(), None);
        state.storage = Some(store.clone());
        state.browser.add_saved_file(
            TabId::next(),
            elaris_core::context::ProfileId::DEFAULT,
            Ok("saved.bin".into()),
        );
        if private {
            state.discard_startup_tab();
            state.make_private();
        }
        state.open_clear_data();
        state.update_clear_data(|dialog| {
            dialog.range = ClearRange::AllTime;
            dialog.history = true;
            dialog.engine = elaris::engine_api::BrowsingData {
                download_history: true,
                ..Default::default()
            };
        });
        state.confirm_clear_data(&mut Tx::default());
        assert!(state.clear_data.is_none());
        store.flush_on_close().unwrap();
        state.poll_history_page(&mut Tx::default());
        let visits = db.list_page("", None, false).unwrap().entries.len();
        let downloads = state
            .browser
            .ordinary_downloads_of(elaris_core::context::ProfileId::DEFAULT);
        (
            visits,
            downloads.iter().any(|item| item.filename == "saved.bin"),
            state.clear_data_failure().is_some(),
        )
    };
    assert_eq!(clear(true), (1, true, true));
    assert_eq!(clear(false), (0, false, false));
}

/// The engine's part of a clear is reported as it went: only its own answer makes it a success, and
/// a request a restart discards is a failure.
#[test]
fn clearing_browsing_data_waits_for_the_engines_answer() {
    use crate::engine::Command;

    let (engine, fake) = crate::engine::Engine::fake();
    let mut state = AppState::new(None);
    state.browser.connect(engine);
    let mut tx = Tx::default();
    let mut clear = |state: &mut AppState| {
        state.open_clear_data();
        state.update_clear_data(|dialog| dialog.history = false);
        state.confirm_clear_data(&mut tx);
        assert!(!state.poll_clear_data(&mut tx), "nothing was cleared yet");
        assert!(state.toasts.shown.is_empty());
        fake.commands
            .try_iter()
            .find_map(|command| match command {
                Command::ClearBrowsingData(_, _, reply) => Some(reply),
                _ => None,
            })
            .unwrap()
    };
    drop(clear(&mut state));
    assert!(state.poll_clear_data(&mut Tx::default()));
    assert!(state.clear_data_failure().is_some());
    assert!(state.toasts.shown.is_empty());

    let reply = clear(&mut state);
    reply.answer(Ok(()));
    assert!(state.poll_clear_data(&mut Tx::default()));
    assert!(state.clear_data_failure().is_none());
    assert_eq!(state.toasts.shown[0].toast.message, "Browsing data cleared");
}

/// A profile's clear settles before it takes another, so opening the dialog again, or how one part
/// went, never hides that another part failed.
#[test]
fn a_clear_with_a_failed_part_never_reports_success() {
    use crate::engine::Command;

    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(storage::Paths::for_profile_root(root.path())).unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    let mut state = AppState::new(None);
    let store = state.storage.clone().unwrap();
    state.browser.connect(engine);
    let mut tx = Tx::default();
    let replies = || {
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                Command::ClearBrowsingData(_, _, reply) => Some(reply),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    state.open_clear_data();
    state.confirm_clear_data(&mut tx);
    let mut asked = replies();
    let first = asked.pop().unwrap();

    // Another request waits in its dialog until this one has settled.
    state.open_clear_data();
    state.confirm_clear_data(&mut tx);
    assert!(state.clear_data.is_some());
    assert!(replies().is_empty());

    // The engine fails while the history store may still be at it, and the user cancels.
    first.answer(Err("the site data is locked".into()));
    state.poll_clear_data(&mut tx);
    state.open_clear_data();
    state.clear_data = None;
    store.flush_on_close().unwrap();
    state.poll_clear_data(&mut tx);
    assert!(!state.clearing_data());
    assert!(state.toasts.shown.is_empty());

    state.open_clear_data();
    state.confirm_clear_data(&mut tx);
    replies().pop().unwrap().answer(Ok(()));
    store.flush_on_close().unwrap();
    state.poll_clear_data(&mut tx);
    assert!(state.clear_data_failure().is_none());
    assert_eq!(state.toasts.shown[0].toast.message, "Browsing data cleared");
}

/// Later downloads leave a history file that could not be read as it was, until the user clears all
/// of it.
#[test]
fn an_unreadable_download_history_survives_later_downloads_until_cleared() {
    let default = elaris_core::context::ProfileId::DEFAULT;
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    let unreadable = "not a download history";
    std::fs::write(&paths.download_history_file, unreadable).unwrap();
    let _host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    let store = state.storage.clone().unwrap();
    let download = |state: &AppState, name: &str| {
        state
            .browser
            .add_saved_file(TabId::next(), default, Ok(name.into()));
        state.persist_download_history(default);
    };
    let clear = |state: &mut AppState, range: ClearRange| {
        state.open_clear_data();
        state.update_clear_data(|dialog| {
            dialog.range = range;
            dialog.engine = elaris::engine_api::BrowsingData {
                download_history: true,
                ..Default::default()
            };
        });
        state.confirm_clear_data(&mut Tx::default());
        state.persist_download_history(default);
        store.flush_on_close().unwrap();
        state.poll_clear_data(&mut Tx::default());
        (
            state.clear_data_failure().is_some(),
            state.toasts.shown.len(),
        )
    };
    let file = || {
        store.flush_on_close().unwrap();
        std::fs::read_to_string(&paths.download_history_file).unwrap()
    };

    // One finishes before the launch data is applied, one after.
    download(&state, "early.bin");
    assert_eq!(file(), unreadable);
    assert!(state.apply_startup_data());
    assert_eq!(file(), unreadable);
    download(&state, "late.bin");
    assert_eq!(file(), unreadable);

    assert_eq!(clear(&mut state, ClearRange::LastHour), (true, 0));
    assert_eq!(file(), unreadable);
    assert_eq!(clear(&mut state, ClearRange::AllTime), (false, 1));
    assert_eq!(file(), "[]");
    download(&state, "kept.bin");
    assert!(file().contains("kept.bin"));
}

#[test]
fn a_private_history_page_neither_shows_nor_clears_saved_visits() {
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let store = std::sync::Arc::new(Storage::open(paths.clone()).unwrap());
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    db.record_visit("https://saved.example/", "Saved").unwrap();
    // Whether the page loaded the visit and offers to clear it, and what is left once cleared.
    let clear = |private: bool| {
        let mut state = if private {
            AppState::new_private_window()
        } else {
            AppState::new(None)
        };
        state.storage = Some(store.clone());
        state.omnibox.close();
        state.open_tab_in_front("elaris://history").unwrap();
        for _ in 0..2 {
            crate::app::poll(&mut state, 0.0, &mut Tx::default());
            store.flush_on_close().unwrap();
        }
        crate::app::poll(&mut state, 0.0, &mut Tx::default());
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (880.0, 600.0),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.0);
        let offered = runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("history-clear"));
        let loaded = runtime.state.history_page.page.is_some();
        runtime.update(|state, _| {
            state.history_page.confirming = Some(crate::app::HistoryConfirm::Clear);
            state.mutate_history(HistoryMutation::Clear);
        });
        store.flush_on_close().unwrap();
        let left = db.list_page("", None, false).unwrap().entries.len();
        (loaded, offered, left)
    };
    assert_eq!(clear(true), (false, false, 1));
    assert_eq!(clear(false), (true, true, 0));
}

#[test]
fn the_clear_data_shortcut_answers_in_a_private_window() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new_private_window(),
        crate::ui::view,
        (880.0, 600.0),
        elaris_ui::Env::default(),
    );
    let shows = |runtime: &elaris_ui::Runtime<AppState>, wanted: &str| {
        runtime.elements().iter().any(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.starts_with(wanted))
        })
    };
    runtime.update(|state, tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::OpenClearData, tx);
    });
    runtime.frame(0.0);
    assert!(shows(&runtime, "Clear Data"), "the dialog opens");
    runtime.update(|state, tx| state.confirm_clear_data(tx));
    runtime.frame(1.0);
    assert!(shows(&runtime, "Nothing was cleared"), "the page says why");
}

#[test]
fn history_shortcut_restores_native_tab_and_keyboard_opens_a_result() {
    use crate::engine::Command;

    let url = "https://example.org/guide";
    let db = elaris_core::history::History::open(std::path::Path::new(":memory:")).unwrap();
    db.record_visit(url, "Example guide").unwrap();
    let mut state = AppState::new(Some("elaris://history"));
    let restored = state.session_snapshot();
    state = AppState::new(None);
    state.restore_session(&restored);
    let tab = state.active_history_tab().unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::Open(..)))
    );

    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (880.0, 600.0),
        elaris_ui::Env::default(),
    );
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.frame(0.0);
    let key = if cfg!(target_os = "macos") { 'y' } else { 'h' };
    for key in [key, key, 'f'] {
        runtime.key(KeyEvent {
            key: Key::Command(key),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
        assert_eq!(runtime.state.browser.tabs().len(), 1);
        assert_eq!(runtime.state.active_history_tab(), Some(tab));
        assert!(!runtime.state.find_open);
        assert!(runtime.elements().iter().any(|element| {
            element.focused && element.key.as_deref() == Some(crate::ui::HISTORY_SEARCH)
        }));
    }
    runtime.update(move |state, _| {
        state.history_page.page = Some(db.page("guide", None).unwrap());
    });
    runtime.frame(0.0);
    runtime.key(KeyEvent {
        key: Key::Down,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert!(runtime.elements().iter().any(|element| {
        element.focused
            && element
                .label
                .as_deref()
                .is_some_and(|label| label.contains("Example guide"))
    }));
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), tab);
    assert_eq!(active_url(&runtime.state), url);
    assert!(runtime.state.active_history_tab().is_none());
    assert_eq!(
        fake.commands
            .try_iter()
            .filter(|command| matches!(command, Command::Open(id, _, _, _, _) if *id == tab))
            .count(),
        1
    );
}
#[test]
fn removing_a_history_row_collapses_with_motion_and_snaps_with_reduced_motion() {
    for reduced_motion in [false, true] {
        let db = elaris_core::history::History::open(std::path::Path::new(":memory:")).unwrap();
        db.record_visit("https://older.example/", "Older").unwrap();
        db.record_visit("https://recent.example/", "Recent")
            .unwrap();
        let mut state = AppState::new(Some("elaris://history"));
        state.history_page.page = Some(db.page("", None).unwrap());
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (880.0, 600.0),
            elaris_ui::Env::default(),
        );
        runtime.set_system_reduced_motion(reduced_motion);
        runtime.frame(0.0);
        let y = |runtime: &elaris_ui::Runtime<AppState>| {
            runtime
                .elements()
                .into_iter()
                .find(|node| node.key.as_deref() == Some("history-entry:https://older.example/"))
                .unwrap()
                .rect[1]
        };
        let before = y(&runtime);
        runtime.update(|state, tx| {
            state.history_page.page.as_mut().unwrap().entries.remove(0);
            tx.animated();
        });
        runtime.frame(1.0 / 60.0);
        let mid = y(&runtime);
        let exiting = runtime.elements().iter().any(|node| {
            node.key.as_deref() == Some("history-entry:https://recent.example/") && node.exiting
        });
        runtime.frame(1.0);
        let after = y(&runtime);
        assert!(before > after);
        assert_eq!(exiting, !reduced_motion);
        if reduced_motion {
            assert_eq!(mid, after);
        } else {
            assert!(mid <= before && mid > after, "{before}, {mid}, {after}");
        }
    }
}
#[test]
fn history_mutation_preserves_tabs_and_query_on_success_or_failure() {
    let data = std::env::temp_dir().join(format!("elaris-app-history-{}", std::process::id()));
    let paths = storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: data.join("session.json"),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    };
    let mut state = AppState::new(Some("elaris://history"));
    state.storage = Some(std::sync::Arc::new(Storage::open(paths.clone()).unwrap()));
    for (url, section) in [
        ("https://favourite.example/", TabSection::Favourite),
        ("https://regular.example/", TabSection::Regular),
    ] {
        state
            .browser
            .restore_tab_in_section(url, "", true, section)
            .unwrap();
    }
    assert!(!state.session_snapshot().tabs.is_empty());

    let record = |state: &AppState, url: &str| {
        state
            .storage
            .as_ref()
            .unwrap()
            .history()
            .record_visit(url, "Example")
            .unwrap();
    };
    let pump = |state: &mut AppState| {
        state.storage.as_ref().unwrap().flush_on_close().unwrap();
        state.poll_history_page(&mut Tx::default());
    };

    let url = "https://example.com/";
    record(&state, url);
    record(&state, "https://example.org/");
    state.history_page.input.replace_text("example");
    state.poll_history_page(&mut Tx::default());
    pump(&mut state);
    assert_eq!(state.history_page.page.as_ref().unwrap().entries.len(), 2);

    let db = rusqlite::Connection::open(&paths.history_file).unwrap();
    db.execute_batch("CREATE TRIGGER prevent_delete BEFORE DELETE ON history BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    state.mutate_history(HistoryMutation::Remove(vec![url.into()]));
    pump(&mut state);
    assert!(state.history_page.action_error.is_some());
    assert_eq!(state.history_page.page.as_ref().unwrap().entries.len(), 2);
    db.execute_batch("DROP TRIGGER prevent_delete").unwrap();

    state.mutate_history(HistoryMutation::Remove(vec![url.into()]));
    pump(&mut state);
    pump(&mut state);
    assert_eq!(state.history_page.page.as_ref().unwrap().entries.len(), 1);
    assert!(state.history_page.action_error.is_none());

    state.history_page.confirming = Some(HistoryConfirm::Delete);
    state.mutate_history(HistoryMutation::Clear);
    pump(&mut state);
    assert_eq!(state.history_page.page.as_ref().unwrap().entries.len(), 1);
    assert_eq!(state.history_page.confirming, Some(HistoryConfirm::Delete));

    state.toggle_history_selection("https://example.org/");
    state.history_page.confirming = Some(HistoryConfirm::Clear);
    state.mutate_history(HistoryMutation::Clear);
    pump(&mut state);
    pump(&mut state);
    assert!(state.history_page.page.as_ref().unwrap().entries.is_empty());
    assert!(state.history_page.selected.is_empty());
    assert_eq!(state.history_page.input.text, "example");
    let saved = state.session_snapshot();
    let kept: Vec<_> = saved.tabs.iter().map(|tab| tab.url.as_str()).collect();
    assert_eq!(kept, ["https://favourite.example/"]);
    drop((db, state));
    std::fs::remove_dir_all(data).unwrap();
}

/// A default profile window showing a history tab of Work, each profile with a visit of its own.
fn with_a_work_history_tab(
    dir: &tempfile::TempDir,
) -> (AppState, TabId, Arc<crate::profiles::ProfileServices>) {
    let (mut state, _, work) = super::bookmarks::with_a_work_tab(dir);
    let home = Arc::clone(state._profile.as_ref().unwrap().storage());
    for (storage, url) in [
        (&home, "https://home-visit.example/"),
        (work.storage(), "https://work-visit.example/"),
    ] {
        storage.history().record_visit(url, "Visited").unwrap();
        storage.flush_on_close().unwrap();
    }
    state.storage = Some(home);
    let space = state.browser.active_space();
    let tab = state
        .browser
        .restore_tab_into(
            "elaris://history",
            "",
            true,
            TabSection::Regular,
            space,
            work.id(),
        )
        .unwrap();
    state.activate(tab);
    (state, tab, work)
}

/// Runs what the history page asked for, including the reload that follows a change.
fn settle(state: &mut AppState) {
    for _ in 0..3 {
        state.poll_history_page(&mut Tx::default());
        for (_, storage) in state.history_storages() {
            storage.flush_on_close().unwrap();
        }
    }
    state.poll_history_page(&mut Tx::default());
}

fn listed(state: &AppState) -> Vec<&str> {
    state
        .history_page
        .page
        .iter()
        .flat_map(|page| &page.entries)
        .map(|row| row.entry.url.as_str())
        .collect()
}

#[test]
fn a_history_tab_of_another_profile_shows_and_changes_only_that_profiles_visits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_history_tab(&dir);
    settle(&mut state);
    assert_eq!(listed(&state), ["https://work-visit.example/"]);
    assert!(!state.history_page_is_own());

    // Opening history from here shows the space's own, not the tab that moved in.
    open_history(&mut state, &mut Tx::default());
    assert_ne!(state.active_history_tab(), Some(tab));
    assert!(state.active_history_tab().is_some());
    assert!(listed(&state).is_empty(), "nothing of Work's stays");
    settle(&mut state);
    assert_eq!(listed(&state), ["https://home-visit.example/"]);

    state.activate(tab);
    settle(&mut state);
    state.mutate_history(HistoryMutation::Remove(vec![
        "https://work-visit.example/".into(),
        "https://home-visit.example/".into(),
    ]));
    settle(&mut state);
    assert!(listed(&state).is_empty());
    let left = |paths: &storage::Paths| {
        elaris_core::history::History::open(&paths.history_file)
            .unwrap()
            .list_page("", None, false)
            .unwrap()
            .entries
            .len()
    };
    assert_eq!(left(work.paths()), 0);
    assert_eq!(left(state._profile.as_ref().unwrap().paths()), 1);
}

#[test]
fn a_late_result_never_shows_in_another_profiles_history_tab() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = with_a_work_history_tab(&dir);
    // Work's page is loaded but not yet received when the space's own tab comes on screen.
    state.poll_history_page(&mut Tx::default());
    work.storage().flush_on_close().unwrap();
    open_history(&mut state, &mut Tx::default());
    state.poll_history_page(&mut Tx::default());
    assert!(!listed(&state).contains(&"https://work-visit.example/"));
    settle(&mut state);
    assert_eq!(listed(&state), ["https://home-visit.example/"]);
}

#[test]
fn history_cleared_in_another_window_leaves_the_page_of_its_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = with_a_work_history_tab(&dir);
    crate::app::poll(&mut state, 0.0, &mut Tx::default());
    settle(&mut state);
    assert_eq!(listed(&state), ["https://work-visit.example/"]);

    let elsewhere = state.window_id + 1;
    let storage = work.storage();
    storage
        .history()
        .mutate(elsewhere, HistoryMutation::Clear)
        .unwrap();
    storage.flush_on_close().unwrap();
    crate::app::poll(&mut state, 0.0, &mut Tx::default());
    settle(&mut state);
    assert!(listed(&state).is_empty());
}

#[test]
fn a_history_tab_of_an_unopened_profile_shows_an_error_and_no_visits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = with_a_work_history_tab(&dir);
    state.represented.remove(&work.id());
    settle(&mut state);
    assert!(state.history_page.load_error.is_some());
    assert!(listed(&state).is_empty());
    state.mutate_history(HistoryMutation::Remove(vec![
        "https://home-visit.example/".into(),
    ]));
    assert!(state.history_page.action_error.is_some());
}

#[test]
fn pages_open_in_the_profile_whose_history_lists_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_history_tab(&dir);
    let mut tx = Tx::default();
    let home = state.browser.active_space();
    // The window's profile has a space with the name Work archived its tab from.
    let same_name = state
        .browser
        .create_space(
            "Reading",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    work.storage()
        .history()
        .archive(
            vec![ArchivedTab {
                url: "https://archived.example/".into(),
                title: String::new(),
                space: "Reading".into(),
            }],
            None,
        )
        .unwrap();
    settle(&mut state);

    state.open_history_entry("https://work-visit.example/", true, &mut tx);
    let opened = state
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "https://work-visit.example/")
        .unwrap();
    assert_eq!(opened.profile(), work.id());
    assert_eq!(state.active_history_tab(), Some(tab));

    state.toggle_archive(&mut tx);
    settle(&mut state);
    assert_eq!(listed(&state), ["https://archived.example/"]);
    state.open_history_entry("https://archived.example/", false, &mut tx);
    assert_eq!(active_url(&state), "https://archived.example/");
    assert_eq!(state.browser.active_tab().unwrap().profile(), work.id());
    assert_eq!(state.browser.active_space(), home);
    assert_ne!(home, same_name);
}

/// A window with an idle tab of its own profile and one of Work's, behind an active third. Neither
/// profile archives yet.
fn with_idle_tabs_of_two_profiles(
    dir: &tempfile::TempDir,
) -> (
    AppState,
    TabId,
    TabId,
    Arc<crate::profiles::ProfileServices>,
) {
    let (mut state, work_tab, work) = super::bookmarks::with_a_work_tab(dir);
    state.storage = Some(Arc::clone(state._profile.as_ref().unwrap().storage()));
    let home_tab = state
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "https://home.example/")
        .unwrap()
        .id();
    let active = state.browser.open_tab("https://active.example/").unwrap();
    state.activate(active);
    for id in [home_tab, work_tab] {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.loading = false;
        tab.last_seen = std::time::Instant::now() - std::time::Duration::from_secs(90000);
    }
    (state, home_tab, work_tab, work)
}

fn archive_after(profile: &crate::profiles::ProfileServices, hours: u16) {
    profile
        .shared()
        .publish_settings(&elaris_core::settings::Settings {
            archive_hours: hours,
            ..Default::default()
        });
}

/// Every address in the archive of `profile`, once its pending writes are done.
fn archived(profile: &crate::profiles::ProfileServices) -> Vec<String> {
    profile.storage().flush_on_close().unwrap();
    elaris_core::history::History::open(&profile.paths().history_file)
        .unwrap()
        .list_page("", None, true)
        .unwrap()
        .entries
        .into_iter()
        .map(|row| row.entry.url)
        .collect()
}

/// Queues the idle tabs, waits for every profile's storage to answer, then acts on the answers.
fn archive_idle(state: &mut AppState) {
    state.poll_archive(&mut Tx::default());
    for (_, storage) in state.history_storages() {
        storage.flush_on_close().unwrap();
    }
    state.poll_archive(&mut Tx::default());
}

#[test]
fn tabs_closed_together_are_archived_by_their_own_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, home_tab, work_tab, work) = with_idle_tabs_of_two_profiles(&dir);
    let home = state._profile.clone().unwrap();
    state.begin_close(
        vec![home_tab, work_tab],
        crate::app::tabs::CloseAction::Tabs { keep: None },
    );
    assert!(state.browser.tab(home_tab).is_none());
    assert!(state.browser.tab(work_tab).is_none());
    assert_eq!(archived(&home), ["https://home.example/"]);
    assert_eq!(archived(&work), ["https://work.example/"]);
}

#[test]
fn a_container_tab_never_reaches_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, home_tab, ..) = with_idle_tabs_of_two_profiles(&dir);
    let home = state._profile.clone().unwrap();
    let container = home.lease().create_container("Mail", "blue").unwrap();
    let active = state.browser.active_tab().unwrap().id();
    state.open_in_container(
        home.id(),
        container,
        "https://mail.example/",
        &mut Tx::default(),
    );
    let mail = state.browser.active_tab().unwrap().id();
    assert_ne!(mail, active);
    state.activate(active);
    let tab = state.browser.tab_mut(mail).unwrap();
    tab.loading = false;
    tab.last_seen = std::time::Instant::now() - std::time::Duration::from_secs(90000);
    state.settings.archive_hours = 24;

    archive_idle(&mut state);
    assert!(state.browser.tab(home_tab).is_none());
    assert!(state.browser.tab(mail).is_some());

    state.begin_close(
        vec![mail],
        crate::app::tabs::CloseAction::Tabs { keep: None },
    );
    assert!(state.browser.tab(mail).is_none());
    assert_eq!(archived(&home), ["https://home.example/"]);
}

#[test]
fn idle_tabs_are_archived_by_the_hours_and_storage_of_their_own_profile() {
    for (home_hours, work_hours) in [(0, 24), (24, 0), (24, 720), (24, 24)] {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, home_tab, work_tab, work) = with_idle_tabs_of_two_profiles(&dir);
        let home = state._profile.clone().unwrap();
        state.settings.archive_hours = home_hours;
        archive_after(&work, work_hours);

        state.poll_archive(&mut Tx::default());
        assert!(state.browser.tab(home_tab).is_some(), "not saved yet");
        assert!(state.browser.tab(work_tab).is_some(), "not saved yet");
        archive_idle(&mut state);

        let (home_goes, work_goes) = (home_hours == 24, work_hours == 24);
        assert_eq!(state.browser.tab(home_tab).is_none(), home_goes);
        assert_eq!(state.browser.tab(work_tab).is_none(), work_goes);
        let saved = |goes: bool, url: &str| goes.then(|| url.to_owned()).into_iter().collect();
        let (home_saved, work_saved): (Vec<_>, Vec<_>) = (
            saved(home_goes, "https://home.example/"),
            saved(work_goes, "https://work.example/"),
        );
        assert_eq!(archived(&home), home_saved);
        assert_eq!(archived(&work), work_saved);
    }
}

#[test]
fn a_failed_archive_keeps_only_that_profiles_tabs_open() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, home_tab, work_tab, work) = with_idle_tabs_of_two_profiles(&dir);
    // A directory where the database belongs keeps it from opening.
    let broken = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(broken.path());
    std::fs::create_dir_all(&paths.history_file).unwrap();
    state.storage = Some(Arc::new(Storage::open(paths).unwrap()));
    state.settings.archive_hours = 24;
    archive_after(&work, 24);

    archive_idle(&mut state);
    assert!(state.browser.tab(home_tab).is_some());
    assert!(state.browser.tab(work_tab).is_none());
    assert_eq!(archived(&work), ["https://work.example/"]);
}

#[test]
fn an_idle_tab_whose_profile_has_no_storage_here_stays_open() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, home_tab, work_tab, work) = with_idle_tabs_of_two_profiles(&dir);
    let home = state._profile.clone().unwrap();
    state.settings.archive_hours = 24;
    archive_after(&work, 24);
    state.represented.remove(&work.id());

    archive_idle(&mut state);
    assert!(state.browser.tab(home_tab).is_none());
    assert!(state.browser.tab(work_tab).is_some());
    assert_eq!(archived(&home), ["https://home.example/"]);
    assert!(archived(&work).is_empty());
}

#[test]
fn a_private_window_archives_nothing_in_any_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (other, _, _, work) = with_idle_tabs_of_two_profiles(&dir);
    let home = other._profile.clone().unwrap();
    archive_after(&work, 24);
    let mut state = AppState::new_private_window_with_url("https://secret.example/");
    state.storage = Some(Arc::clone(home.storage()));
    state.represented.insert(work.id(), Arc::clone(&work));
    state.settings.archive_hours = 24;
    let secret = state.browser.active_tab().unwrap().id();
    let front = state.browser.open_tab("https://front.example/").unwrap();
    state.activate(front);
    let tab = state.browser.tab_mut(secret).unwrap();
    tab.loading = false;
    tab.last_seen = std::time::Instant::now() - std::time::Duration::from_secs(90000);

    archive_idle(&mut state);
    assert!(state.browser.tab(secret).is_some());
    state.close_now(secret);
    assert!(state.browser.tab(secret).is_none());
    assert!(archived(&home).is_empty());
    assert!(archived(&work).is_empty());
}

#[test]
fn view_archive_shows_the_archive_the_tab_went_to() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, _, work) = with_idle_tabs_of_two_profiles(&dir);
    archive_after(&work, 24);
    archive_idle(&mut state);
    state.view_archive(&[work.id()], &mut Tx::default());
    settle(&mut state);
    assert_eq!(state.browser.active_tab().unwrap().profile(), work.id());
    assert_eq!(listed(&state), ["https://work.example/"]);
}

/// A window whose one space was switched to Work while a container page of the default profile was
/// on screen, which stays there.
fn with_a_container_page_left_behind(
    dir: &tempfile::TempDir,
) -> (AppState, TabId, Arc<crate::profiles::Profiles>) {
    use elaris_core::context::ProfileId;
    let paths = storage::Paths::for_profile_root(dir.path());
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let mail = host
        .services(ProfileId::DEFAULT)
        .unwrap()
        .lease()
        .create_container("Mail", "blue")
        .unwrap();
    let mut state = AppState::new(Some("https://home.example/"));
    state.represent_profile(work.raw()).unwrap();
    let mut tx = Tx::default();
    state.open_in_container(ProfileId::DEFAULT, mail, "https://mail.example/", &mut tx);
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    let space = state.browser.active_space();
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.save_space_editor(&mut tx);
    state.answer_space_reload(false, &mut tx);
    state.follow_space_profile();
    assert_eq!(state.browser.active_profile(), work);
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert!(state.browser.tab(tab).unwrap().container().is_some());
    (state, tab, host)
}

#[test]
fn history_opened_from_a_container_page_left_behind_is_the_spaces_own() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mail, _host) = with_a_container_page_left_behind(&dir);
    let work = state.browser.active_profile();
    for _ in 0..2 {
        state.activate(mail);
        open_history(&mut state, &mut Tx::default());
        let page = state.browser.active_tab().unwrap();
        assert!(state.active_history_tab().is_some());
        assert_eq!(page.profile(), work);
        assert!(page.container().is_none());
        assert_eq!(state.history_page.owner, work);
    }
    let pages = state.browser.tabs().iter().filter(|tab| tab.is_internal());
    assert_eq!(pages.count(), 1);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn an_archived_page_opens_as_its_owner_beside_a_container_page_left_behind() {
    use elaris_core::context::ProfileId;
    let dir = tempfile::tempdir().unwrap();
    let (mut state, mail, host) = with_a_container_page_left_behind(&dir);
    let work = state.browser.active_profile();
    let left = state.browser.active_space();
    let reading = state
        .browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    // The space the page was archived from is one of Work's, last left on the container page.
    let name = state.browser.spaces().get(left).unwrap().name.clone();
    let mut tx = Tx::default();
    state.switch_space(reading, &mut tx);
    state.follow_space_profile();
    let services = host.services(work).unwrap();
    services
        .storage()
        .history()
        .archive(
            vec![ArchivedTab {
                url: "https://archived.example/".into(),
                title: String::new(),
                space: name,
            }],
            None,
        )
        .unwrap();
    let history = state
        .browser
        .restore_tab_into(
            "elaris://history",
            "",
            true,
            TabSection::Regular,
            reading,
            work,
        )
        .unwrap();
    state.activate(history);
    settle(&mut state);
    state.toggle_archive(&mut tx);
    settle(&mut state);
    assert_eq!(listed(&state), ["https://archived.example/"]);

    state.open_history_entry("https://archived.example/", false, &mut tx);
    assert_eq!(state.browser.active_space(), left);
    assert!(state.browser.tab(mail).is_some());
    let page = state.browser.active_tab().unwrap();
    assert_eq!(page.url, "https://archived.example/");
    assert_eq!(page.profile(), work);
    assert!(page.container().is_none());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn switching_tabs_keeps_the_history_page_and_its_scroll_position() {
    use crate::ui::HISTORY_SCROLL;
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    for index in 0..60 {
        let url = format!("https://example.com/{index}");
        db.record_visit(&url, &format!("Page {index}")).unwrap();
    }
    let store = Arc::new(Storage::open(paths).unwrap());
    let mut state = AppState::new(Some("elaris://history"));
    state.storage = Some(store.clone());
    let history = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("elaris://downloads").unwrap();
    state.activate(history);
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 480.0),
        elaris_ui::Env::default(),
    );
    let load = |ui: &mut elaris_ui::Runtime<AppState>| {
        ui.update(|state, tx| {
            state.poll_history_page(tx);
        });
        store.flush_on_close().unwrap();
        ui.update(|state, tx| {
            state.poll_history_page(tx);
        });
        super::settle(ui);
    };
    let top = |ui: &elaris_ui::Runtime<AppState>| ui.presented("history-entries").unwrap().0[1];
    load(&mut ui);
    let start = top(&ui);
    for older in [false, true] {
        if older {
            ui.update(|state, tx| state.move_history_page(true, tx));
            load(&mut ui);
            assert_eq!(top(&ui), start, "another page starts at the top");
        }
        ui.update(|_, tx| tx.scroll_to_instant(HISTORY_SCROLL, 0.0, 200.0));
        super::settle(&mut ui);
        let scrolled = top(&ui);
        assert!(scrolled < start);
        ui.update(move |state, _| state.activate(other));
        load(&mut ui);
        assert!(ui.presented(HISTORY_SCROLL).is_none());
        ui.update(move |state, _| state.activate(history));
        super::settle(&mut ui);
        assert_eq!(top(&ui), scrolled);
        load(&mut ui);
        assert_eq!(top(&ui), scrolled, "loading the page again moved it");
        assert_eq!(ui.state.history_page.previous.len(), usize::from(older));
    }

    ui.update(move |state, _| state.activate(other));
    load(&mut ui);
    ui.update(open_history);
    load(&mut ui);
    assert_eq!(ui.state.active_history_tab(), Some(history));
    assert_eq!(
        top(&ui),
        start,
        "opening the page from a menu starts at the top"
    );
}

#[test]
fn a_history_tab_keeps_its_scroll_position_while_another_profiles_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, work_tab, work) = with_a_work_history_tab(&dir);
    for index in 0..60 {
        let url = format!("https://example.com/{index}");
        work.storage()
            .history()
            .record_visit(&url, "Visited")
            .unwrap();
    }
    work.storage().flush_on_close().unwrap();
    open_history(&mut state, &mut Tx::default());
    let home_tab = state.active_history_tab().unwrap();
    assert_ne!(home_tab, work_tab);
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 480.0),
        elaris_ui::Env::default(),
    );
    let show = |ui: &mut elaris_ui::Runtime<AppState>, tab| {
        ui.update(move |state, tx| {
            state.activate(tab);
            state.poll_history_page(tx);
        });
        super::settle(ui);
        assert!(ui.state.history_page.page.is_none(), "still loading");
        ui.update(|state, _| settle(state));
        super::settle(ui);
    };
    let content = crate::ui::internal::content_key(work_tab);
    let top = |ui: &elaris_ui::Runtime<AppState>| ui.presented(&content).unwrap().0[1];
    show(&mut ui, work_tab);
    let start = top(&ui);
    ui.update({
        let content = content.clone();
        move |_, tx| tx.scroll_to_instant(content, 0.0, 200.0)
    });
    super::settle(&mut ui);
    let scrolled = top(&ui);
    assert!(scrolled < start);
    show(&mut ui, home_tab);
    show(&mut ui, work_tab);
    assert_eq!(top(&ui), scrolled);
}

#[test]
fn history_tabs_side_by_side_keep_their_own_scroll_positions() {
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let db = elaris_core::history::History::open(&paths.history_file).unwrap();
    for index in 0..60 {
        let url = format!("https://example.com/{index}");
        db.record_visit(&url, &format!("Page {index}")).unwrap();
    }
    let mut state = AppState::new(Some("elaris://history"));
    state.storage = Some(Arc::new(Storage::open(paths).unwrap()));
    let left = state.browser.active_tab().unwrap().id();
    let right = state.browser.open_tab("elaris://history").unwrap();
    let other = state.browser.open_tab("elaris://downloads").unwrap();
    state.activate(left);
    state.place_split_tab(right, 1);
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1400.0, 480.0),
        elaris_ui::Env::default(),
    );
    let load = |ui: &mut elaris_ui::Runtime<AppState>| {
        ui.update(|state, _| settle(state));
        super::settle(ui);
    };
    let key = crate::ui::internal::content_key;
    let top = |ui: &elaris_ui::Runtime<AppState>, tab| ui.presented(&key(tab)).unwrap().0[1];
    load(&mut ui);
    let start = top(&ui, left);
    assert_eq!(top(&ui, right), start);
    ui.update(move |_, tx| tx.scroll_to_instant(key(right), 0.0, 200.0));
    super::settle(&mut ui);
    let scrolled = top(&ui, right);
    assert!(scrolled < start);
    ui.update(move |state, _| state.activate(other));
    load(&mut ui);
    assert!(ui.presented(&key(right)).is_none());
    ui.update(move |state, _| state.activate(right));
    load(&mut ui);
    assert_eq!(top(&ui, right), scrolled);
    assert_eq!(top(&ui, left), start, "the other pane stays where it was");
}
