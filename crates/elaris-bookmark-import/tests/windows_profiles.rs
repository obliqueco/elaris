// SPDX-License-Identifier: GPL-3.0-only

#![cfg(windows)]

mod common;

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::process::Command;

use elaris_bookmark_import::{Categories, Source};

const ALL: Categories = Categories {
    bookmarks: true,
    tabs: true,
    history: true,
};

const CHILD: &str = "ELARIS_TEST_WINDOWS_IMPORT";

fn check_import(local: &std::path::Path, roaming: &std::path::Path) {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            std::thread::current().name().unwrap(),
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env_remove("HOME")
        .env("LOCALAPPDATA", local)
        .env("APPDATA", roaming)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn packaged_browsers() {
    if std::env::var_os(CHILD).is_some() {
        for source in [Source::Arc, Source::Firefox] {
            assert!(source.is_available(), "{source:?}");
            assert_eq!(source.load().unwrap().link_count(), 1);
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let packages = dir.path().join("Packages");
    let store = packages.join("Mozilla.Firefox_n80bbvh6b1yt2/LocalCache/Roaming/Mozilla/Firefox");
    common::write_profile(&store.join("Profiles/store.default"));
    let arc = packages.join("TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc");
    fs::create_dir_all(&arc).unwrap();
    fs::write(
        arc.join("StorableSidebar.json"),
        r#"{"sidebar":{"containers":[{
        "topAppsContainerIDs":["top"],
        "items":[{"id":"top","childrenIds":["fav"]},
                 {"id":"fav","data":{"tab":{"savedURL":"https://fav.test/"}}}]
    }]}}"#,
    )
    .unwrap();
    check_import(dir.path(), &dir.path().join("roaming"));
}

#[test]
fn windows_profiles() {
    if std::env::var_os(CHILD).is_some() {
        for source in [
            Source::Chrome,
            Source::Edge,
            Source::Opera,
            Source::Vivaldi,
            Source::Zen,
            Source::LibreWolf,
            Source::Waterfox,
            Source::Floorp,
        ] {
            assert!(source.is_available(), "{source:?}");
            assert_eq!(source.load().unwrap().link_count(), 1);
        }
        let locked = Source::Chromium.migrate(ALL);
        assert_eq!(locked.profiles[0].bookmarks.link_count(), 1);
        let issue = locked.bookmark_error.unwrap();
        assert!(matches!(
            issue,
            elaris_bookmark_import::Error::Denied("Chromium")
        ));
        assert!(issue.to_string().contains("Close Chromium"));
        let damaged = Source::Brave.migrate(ALL);
        assert_eq!(damaged.profiles[0].bookmarks.link_count(), 1);
        assert!(damaged.bookmark_error.is_some());
        let chrome = Source::Chrome.migrate(ALL);
        assert_eq!(chrome.profiles.len(), 2);
        assert_eq!(chrome.profiles[0].name, "Work");
        assert_eq!(chrome.profiles[0].history[0].url, "https://visited.test/");
        assert_eq!(chrome.profiles[1].name, "Home");
        assert!(chrome.profiles[1].history.is_empty());
        assert_eq!(chrome.profiles[1].bookmarks.link_count(), 2);
        assert!(chrome.bookmark_error.is_none());
        let only = Source::Chrome.migrate(Categories {
            history: false,
            ..ALL
        });
        assert!(only.profiles.iter().all(|p| p.history.is_empty()));
        assert!(Source::Firefox.is_available());
        let firefox = Source::Firefox.migrate(ALL);
        assert_eq!(firefox.profiles.len(), 1);
        assert_eq!(firefox.profiles[0].name, "Études");
        assert_eq!(firefox.profiles[0].bookmarks.link_count(), 1);
        assert_eq!(firefox.profiles[0].history.len(), 1);
        assert_eq!(firefox.spaces[0].tabs.len(), 1);
        assert_eq!(firefox.spaces[0].tabs[0].url, "https://tab.test/");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("Local Data");
    let roaming = dir.path().join("Roaming Δ");
    let chrome = local.join("Google/Chrome/User Data");
    let chromium = local.join("Chromium/User Data/Default");
    let brave = local.join("BraveSoftware/Brave-Browser/User Data/Default");
    let opera = roaming.join("Opera Software/Opera Stable");
    let bookmarks = |url: &str| {
        serde_json::json!({
            "roots": {"bookmark_bar": {"children": [{"type": "url", "url": url}]}}
        })
        .to_string()
    };
    for profile in [
        chrome.join("Default"),
        chrome.join("Profile 2"),
        chrome.join("Guest Profile"),
        chrome.join("Profile 3"),
        local.join("Microsoft/Edge/User Data/Default"),
        brave.clone(),
        chromium.clone(),
        local.join("Vivaldi/User Data/Default"),
    ] {
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("Bookmarks"), bookmarks("https://saved.test/")).unwrap();
    }
    fs::create_dir_all(&opera).unwrap();
    for profile in [chrome.join("Default"), opera, chromium.clone()] {
        fs::write(
            profile.join("AccountBookmarks"),
            bookmarks("https://account.test/"),
        )
        .unwrap();
    }
    fs::write(brave.join("AccountBookmarks"), b"{").unwrap();
    let _locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(chromium.join("Bookmarks"))
        .unwrap();
    let state = serde_json::json!({"profile": {
        "last_used":"Profile 2", "profiles_order":["Profile 2","Default"],
        "info_cache":{
            "Default":{"name":"Home"}, "Profile 2":{"name":"Work"}, "Profile 3":{"is_ephemeral":true}
        }
    }});
    fs::write(chrome.join("Local State"), state.to_string()).unwrap();
    let history = rusqlite::Connection::open(chrome.join("Profile 2/History")).unwrap();
    history.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE urls(url TEXT,title TEXT,last_visit_time INTEGER,visit_count INTEGER,hidden INTEGER);
        INSERT INTO urls VALUES ('https://visited.test/', 'Page', 11644473600000123, 2, 0);").unwrap();
    let firefox = roaming.join("Mozilla/Firefox");
    for product in ["zen", "librewolf", "Waterfox", "Floorp"] {
        common::write_profile(&roaming.join(product).join("Profiles/abc.default"));
    }
    let _places = common::write_profile(&firefox.join("Profiles/abc.default-release"));
    fs::write(
        firefox.join("profiles.ini"),
        "[Profile0]\r\nName=Études\r\nPath=Profiles/abc.default-release\r\n",
    )
    .unwrap();

    // Keep both source databases open during import.
    check_import(&local, &roaming);
}
