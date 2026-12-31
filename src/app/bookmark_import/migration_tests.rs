// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_bookmark_import::{BrowserData, BrowserProfile, BrowserSpace, Node, Visit};
use std::sync::Arc;
use std::time::Duration;

fn fixture() -> Loaded {
    let mut migration = BrowserData::default();
    for key in ["first", "second"] {
        let mut profile = BrowserProfile {
            key: key.into(),
            name: "Work".into(),
            ..Default::default()
        };
        let url = format!("https://{key}.test/");
        profile.bookmarks.bar.push(Node {
            title: "Reading".into(),
            children: vec![Node {
                url: Some(url.clone()),
                ..Default::default()
            }],
            ..Default::default()
        });
        profile.history.push(Visit {
            url,
            title: key.into(),
            last_visited: 1234,
            visit_count: 1,
        });
        migration.profiles.push(profile);
    }
    for (key, profile) in [("a", "first"), ("b", "second"), ("c", "first")] {
        let mut pin = OpenTab::new("https://same.test/", key, TabKind::Pinned, "Outer").unwrap();
        pin.folders
            .push(elaris_bookmark_import::TabFolder::named("Inner"));
        let mut page =
            OpenTab::new("https://same.test/", "Selected", TabKind::Regular, "").unwrap();
        page.selected = true;
        migration.spaces.push(BrowserSpace {
            profile: profile.into(),
            name: "Projects".into(),
            key: key.into(),
            tabs: vec![pin, page],
        });
    }
    Loaded {
        name: "Arc".into(),
        report: Report {
            source: Some((Source::Arc, ImportOptions::ALL)),
            ..Default::default()
        },
        migration: Some(migration),
        ..Default::default()
    }
}

fn import(state: &mut AppState) {
    let (send, wake) = mpsc::channel();
    state.bookmark_import.set_waker(Arc::new(move || {
        let _ = send.send(());
    }));
    state
        .bookmark_import
        .start("Arc", false, state.import_destination(), || Ok(fixture()));
    while state.bookmark_import.running.is_some() {
        wake.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(state.poll_bookmark_import(&mut Tx::default()));
    }
    let status = state.bookmark_import.status.as_ref().unwrap();
    assert!(!status.failed && !status.partial, "{}", status.message);
}

fn outcomes(status: &Status) -> Vec<String> {
    let rows = status.rows.iter();
    rows.map(|row| format!("{}: {}", row.name, row.outcome))
        .collect()
}

#[cfg(windows)]
#[test]
fn windows_setup_and_settings_import_the_same_edge_profile() {
    const CHILD: &str = "ELARIS_TEST_EDGE_IMPORT";
    if std::env::var_os(CHILD).is_none() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("Microsoft/Edge/User Data/Default");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(
            profile.join("Bookmarks"),
            r#"{"roots":{"bookmark_bar":{"children":[{"type":"url","name":"Docs","url":"https://docs.test/"}]}}}"#,
        ).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_remove("HOME")
            .env("LOCALAPPDATA", root.path())
            .env("APPDATA", root.path())
            .env("ProgramFiles", root.path())
            .env("ProgramFiles(x86)", root.path())
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let logos = crate::ui::components::browser_logo::preload_installed();
    assert_eq!(
        logos.iter().map(|logo| logo.source).collect::<Vec<_>>(),
        [Source::Edge]
    );
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some("https://existing.test/"));
    assert!(state.bookmark_import.is_available(Source::Edge));
    state.bookmark_import.skip_tabs = true;
    let (send, wake) = mpsc::channel();
    state.bookmark_import.set_waker(Arc::new(move || {
        let _ = send.send(());
    }));
    for _ in 0..2 {
        state.import_bookmarks_from(Source::Edge);
        while state.bookmark_import.running.is_some() {
            wake.recv_timeout(Duration::from_secs(5)).unwrap();
            state.poll_bookmark_import(&mut Tx::default());
        }
        let status = state.bookmark_import.status.as_ref().unwrap();
        assert!(!status.failed && !status.partial, "{}", status.message);
    }
    let profiles = host.list().unwrap();
    assert_eq!(profiles.len(), 2);
    let imported = profiles
        .iter()
        .find(|p| p.id != ProfileId::DEFAULT)
        .unwrap();
    let services = host.services(imported.id).unwrap();
    let list = services.shared().bookmarks(true);
    assert_eq!(list.lock().links().count(), 1);
    assert_eq!(list.lock().bar()[0].url(), Some("https://docs.test/"));
    assert!(state.bookmarks().bar().is_empty());
}

#[test]
fn migration_preserves_profiles_spaces_and_folder_paths_after_restart_and_retry() {
    let _guard = crate::app::tests::session_registry_guard();
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::storage::Paths::for_profile_root(dir.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let unrelated = host.create("Work").unwrap();
    let mut state = AppState::new(Some("https://existing.test/"));
    let active = state.browser.active_tab().unwrap().id();
    import(&mut state);
    let status = state.bookmark_import.status.as_ref().unwrap();
    assert_eq!(status.origin, "Arc · 2 profiles · 3 spaces");
    assert_eq!(
        outcomes(status),
        [
            "Bookmarks: 2 added",
            "Open tabs: 6 added",
            "Recent history: 2 added"
        ]
    );
    assert_eq!(state.browser.active_tab().unwrap().id(), active);
    assert_eq!(host.list().unwrap().len(), 4);
    let spaces = state.browser.spaces().all();
    assert_eq!(spaces.len(), 4);
    let first = state.browser.space_profile(spaces[1].id);
    let second = state.browser.space_profile(spaces[2].id);
    assert_eq!(first, state.browser.space_profile(spaces[3].id));
    assert_ne!(first, second);
    for (id, key) in [(first, "first"), (second, "second")] {
        assert_ne!(id, unrelated);
        assert_ne!(id, ProfileId::DEFAULT);
        let services = host.services(id).unwrap();
        let url = format!("https://{key}.test/");
        assert_eq!(services.storage().history().frequent(10)[0].url, url);
        let list = services.shared().bookmarks(true);
        assert_eq!(list.lock().bar()[0].children()[0].url(), Some(url.as_str()));
        assert_eq!(list.lock().links().count(), 1);
    }
    assert!(state.bookmarks().bar().is_empty());
    let bytes = elaris_session::encode(&[state.session_snapshot()], true).unwrap();
    let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);
    crate::app::unregister_window(state.window_id);
    drop(state);
    drop(host);
    let host = crate::profiles::host(paths).unwrap();
    let mut state = AppState::new(None);
    state.restore_session(&session);
    assert_eq!(state.browser.folders().len(), 6);
    assert_eq!(state.browser.spaces().len(), 4);
    import(&mut state);
    assert_eq!(host.list().unwrap().len(), 4);
    assert_eq!(state.browser.spaces().len(), 4);
    assert_eq!(state.browser.folders().len(), 6);
    assert_eq!(state.browser.tabs().len(), 7);
    assert!(
        state
            .bookmark_import
            .status
            .as_ref()
            .unwrap()
            .message
            .contains("10 already")
    );
    let status = state.bookmark_import.status.as_ref().unwrap();
    assert!(status.nothing_new);
    assert_eq!(
        outcomes(status),
        [
            "Bookmarks: Nothing new · 2 already in Elaris",
            "Open tabs: Nothing new · 6 already in Elaris",
            "Recent history: Nothing new · 2 already in Elaris",
        ]
    );
    for (index, key) in ["a", "b", "c"].iter().enumerate() {
        let space = state.browser.spaces().all()[index + 1].id;
        let tabs: Vec<_> = state
            .browser
            .tabs()
            .iter()
            .filter(|t| t.space() == space)
            .collect();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].title, *key);
        assert_eq!(tabs[0].profile(), state.browser.space_profile(space));
        assert_eq!(state.browser.folder_depth(tabs[0].folder().unwrap()), 2);
        assert_eq!(tabs[1].section(), TabSection::Regular);
        assert_eq!(state.browser.remembered_tab(space), Some(tabs[1].id()));
    }
    crate::app::unregister_window(state.window_id);
}
