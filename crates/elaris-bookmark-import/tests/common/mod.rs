// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::path::Path;

pub fn write_profile(profile: &Path) -> rusqlite::Connection {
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
