// SPDX-License-Identifier: GPL-3.0-only

#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;

use elaris_bookmark_import::{Error, Source};

const CHILD: &str = "ELARIS_TEST_LINUX_IMPORT";
const FLATPAK: &str = ".var/app/app.zen_browser.zen";

fn write_profile(profile: &Path) -> rusqlite::Connection {
    fs::create_dir_all(profile.join("sessionstore-backups")).unwrap();
    let json = br#"{"windows":[{"tabs":[
        {"entries":[{"url":"https://tab.test/"}]},
        {"entries":[{"url":"about:blank"}]},
        {"isPrivate":true,"entries":[{"url":"https://private.test/"}]}
    ]}]}"#;
    let mut bytes = b"mozLz40\0".to_vec();
    bytes.extend(lz4_flex::block::compress_prepend_size(json));
    fs::write(profile.join("sessionstore-backups/recovery.jsonlz4"), bytes).unwrap();

    let db = rusqlite::Connection::open(profile.join("places.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url TEXT, title TEXT,
             visit_count INTEGER, last_visit_date INTEGER, hidden INTEGER);
         CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER,
             parent INTEGER, position INTEGER, title TEXT, dateAdded INTEGER, guid TEXT);
         INSERT INTO moz_places VALUES (1,'https://visited.test/','Page',1,1000,0);
         INSERT INTO moz_bookmarks VALUES
             (1,2,NULL,0,0,'Toolbar',0,'toolbar_____'),
             (2,1,1,1,0,'Page',0,'bookmark');",
    )
    .unwrap();
    db
}

// Give the public importers a private HOME without changing the parallel test process.
fn check_import(home: &Path, config: Option<&Path>, desktop: &str, test: &str) {
    let apps = home.join(".local/share/applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(apps.join(format!("{desktop}.desktop")), "").unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test])
        .current_dir(home)
        .env(CHILD, desktop)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("XDG_DATA_DIRS", home);
    if let Some(config) = config {
        child.env("XDG_CONFIG_HOME", config);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "{desktop}, XDG: {config:?}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn zen_linux_import() {
    if let Ok(desktop) = std::env::var(CHILD) {
        let zen = Source::Zen;
        assert!(zen.app().unwrap().ends_with(format!("{desktop}.desktop")));
        assert!(zen.is_available());
        let tabs = zen.load_tabs().unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].url, "https://tab.test/");
        assert_eq!(zen.load_history().unwrap()[0].url, "https://visited.test/");
        assert_eq!(
            zen.load().unwrap().bar[0].url.as_deref(),
            Some("https://visited.test/")
        );
        return;
    }

    for (root, desktop) in [
        (".config/zen", "zen"),
        (".zen", "zen"),
        (
            ".var/app/app.zen_browser.zen/config/zen",
            "app.zen_browser.zen",
        ),
        (".var/app/app.zen_browser.zen/.zen", "app.zen_browser.zen"),
        (".var/app/app.zen_browser.zen/zen", "app.zen_browser.zen"),
        (
            ".var/app/io.github.zen_browser.zen/.zen",
            "io.github.zen_browser.zen",
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let _db = write_profile(&home.join(root).join("test.default"));
        check_import(home, None, desktop, "zen_linux_import");
    }
}

#[test]
fn zen_config_home_must_be_absolute() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let db = write_profile(&home.join(".config/zen/test.default"));
    fs::create_dir_all(home.join(".zen/unrelated")).unwrap();
    let check = |dir: &Path| check_import(home, Some(dir), "zen-twilight", "zen_linux_import");
    check(Path::new(""));
    check(Path::new("relative"));
    drop(db);
    fs::rename(home.join(".config"), home.join("custom")).unwrap();
    check(&home.join("custom"));
}

#[test]
fn zen_keeps_one_profile_across_installations() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let flatpak = home.join(FLATPAK);
    let db = write_profile(&flatpak.join("config/zen/current"));
    fs::create_dir_all(flatpak.join(".zen")).unwrap();
    let old = home.join(".zen/old");
    fs::create_dir_all(&old).unwrap();
    fs::File::create(old.join("places.sqlite"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    check_import(home, None, "zen", "zen_linux_import");

    // A native legacy profile takes precedence over XDG, even if XDG was touched later.
    drop(db);
    fs::rename(
        flatpak.join("config/zen/current"),
        home.join(".zen/current"),
    )
    .unwrap();
    fs::create_dir_all(home.join(".config/zen/other")).unwrap();
    fs::write(home.join(".config/zen/other/places.sqlite"), "").unwrap();
    check_import(home, None, "zen", "zen_linux_import");
}

#[test]
fn zen_does_not_fill_missing_categories_from_another_profile() {
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(Source::Zen.load_tabs().unwrap()[0].url, "https://tab.test/");
        assert_eq!(Source::Zen.load_history(), Err(Error::NotFound("Zen")));
        assert_eq!(Source::Zen.load(), Err(Error::NotFound("Zen")));
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let old = home.join(FLATPAK).join(".zen/old");
    drop(write_profile(&old));
    fs::File::open(old.join("places.sqlite"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let current = home.join(".config/zen/current");
    fs::create_dir_all(&current).unwrap();
    fs::rename(
        old.join("sessionstore-backups"),
        current.join("sessionstore-backups"),
    )
    .unwrap();
    check_import(
        home,
        None,
        "zen",
        "zen_does_not_fill_missing_categories_from_another_profile",
    );
}

#[test]
fn firefox_and_librewolf_import_from_the_config_directory() {
    if let Ok(desktop) = std::env::var(CHILD) {
        let source = match desktop.as_str() {
            "firefox" => Source::Firefox,
            _ => Source::LibreWolf,
        };
        assert!(source.is_available());
        assert_eq!(source.load_tabs().unwrap()[0].url, "https://tab.test/");
        assert_eq!(
            source.load_history().unwrap()[0].url,
            "https://visited.test/"
        );
        assert_eq!(
            source.load().unwrap().bar[0].url.as_deref(),
            Some("https://visited.test/")
        );
        return;
    }

    for (desktop, legacy, config) in [
        ("firefox", ".mozilla/firefox", "mozilla/firefox"),
        ("librewolf", ".librewolf", "librewolf/librewolf"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let check = |dir: Option<&Path>| {
            check_import(
                home,
                dir,
                desktop,
                "firefox_and_librewolf_import_from_the_config_directory",
            );
        };
        // A legacy directory without a profile doesn't hide the new one.
        fs::create_dir_all(home.join(legacy).join("unrelated")).unwrap();
        let current = home.join(".config").join(config).join("current");
        drop(write_profile(&current));
        check(None);
        fs::rename(home.join(".config"), home.join("custom")).unwrap();
        check(Some(&home.join("custom")));

        // One with a profile is still in use, even if the new one was touched later.
        let current = home.join("custom").join(config).join("current");
        fs::rename(&current, home.join(legacy).join("current")).unwrap();
        fs::create_dir_all(&current).unwrap();
        fs::write(current.join("places.sqlite"), "").unwrap();
        check(Some(&home.join("custom")));
    }
}
