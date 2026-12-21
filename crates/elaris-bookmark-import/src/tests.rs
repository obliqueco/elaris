// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::bookmarks::{BookmarkId, Bookmarks};

use crate::{Import, Node, chromium, export_html, merge, netscape};

fn sample() -> Import {
    Import {
        bar: vec![Node::link("Rust", "https://rust-lang.org", 5)],
        other: vec![Node::folder(
            "Reading",
            0,
            vec![Node::link("A & B", "https://example.com/?a=1&b=2", 0)],
        )],
    }
}

#[test]
fn chromium_roots_map_to_bar_and_other() {
    let json = r#"{"roots":{
        "bookmark_bar":{"children":[{"type":"url","name":"Rust","url":"https://rust-lang.org","date_added":"13400000000000000"}]},
        "other":{"children":[{"type":"folder","name":"F","children":[{"type":"url","name":"x","url":"https://x.test"}]}]},
        "synced":{"children":[]}}}"#;
    let import = chromium::parse(json).unwrap();
    assert_eq!(import.bar[0].url.as_deref(), Some("https://rust-lang.org"));
    assert_eq!(import.bar[0].added, 13_400_000_000 - 11_644_473_600);
    assert_eq!(import.other[0].children[0].title, "x");
    assert!(chromium::parse("{}").is_err());
}

#[test]
fn export_then_import_round_trips() {
    let mut bookmarks = Bookmarks::default();
    merge(&mut bookmarks, sample(), "Test", 100).unwrap();
    let html = export_html(&bookmarks);
    assert!(html.starts_with("<!DOCTYPE NETSCAPE-Bookmark-file-1>"));
    assert!(html.contains("A &amp; B"));

    let import = netscape::parse(&html);
    assert_eq!(import.link_count(), 2);
    let mut again = Bookmarks::default();
    merge(&mut again, import, "File", 100).unwrap();
    assert_eq!(again.links().count(), 2);
    assert!(again.find_url("https://example.com/?a=1&b=2").is_some());
}

#[test]
fn netscape_marks_the_toolbar_folder_as_the_bar() {
    let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>
        <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3><DL><p>
            <DT><A HREF="https://a.test" ADD_DATE="7">Alpha</A>
        </DL><p>
        <DT><H3>Other bookmarks</H3><DL><p>
            <DT><a href='https://b.test'>Beta &#38; co</a>
        </DL><p></DL><p>"#;
    let import = netscape::parse(html);
    assert_eq!(import.bar, vec![Node::link("Alpha", "https://a.test", 7)]);
    assert_eq!(import.other[0].title, "Other bookmarks");
    assert_eq!(import.other[0].children[0].title, "Beta & co");
}

#[test]
fn merging_twice_adds_nothing_new() {
    let mut bookmarks = Bookmarks::default();
    let first = merge(&mut bookmarks, sample(), "Chrome", 100).unwrap();
    let second = merge(&mut bookmarks, sample(), "Chrome", 200).unwrap();
    assert_eq!((first.added, first.skipped), (2, 0));
    assert_eq!((second.added, second.skipped), (0, 2));
    let other = bookmarks.get(BookmarkId::OTHER).unwrap();
    assert_eq!(other.children().len(), 1);
    assert_eq!(other.children()[0].title, "Imported from Chrome");
}

#[test]
fn arc_reads_pinned_tabs_and_folders() {
    let json = r#"{"sidebar":{"containers":[{"global":{}},{
        "topAppsContainerIDs":["top"],
        "spaces":[{"id":"s","title":"Work","containerIDs":["pinned","pin","unpinned","unpin"]}],
        "items":["pin",{"id":"pin","childrenIds":["f","t1"],"data":{"itemContainer":{}}},
                 "f",{"id":"f","title":"Docs","childrenIds":["t2"],"data":{"list":{}}},
                 "t1",{"id":"t1","title":"One","createdAt":0,"childrenIds":[],"data":{"tab":{"savedURL":"https://one.test","savedTitle":"First"}}},
                 "t2",{"id":"t2","title":"Two","childrenIds":[],"data":{"tab":{"savedURL":"https://two.test"}}},
                 "top",{"id":"top","childrenIds":[],"data":{"itemContainer":{}}}]}]}}"#;
    let import = crate::arc::parse(json.as_bytes()).unwrap();
    assert_eq!(import.link_count(), 2);
    assert_eq!(import.other[0].title, "Docs");
    assert_eq!(import.other[1].title, "First");
    assert_eq!(import.other[1].added, 978_307_200);
}

#[test]
fn safari_plist_skips_reading_list() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
      <key>Children</key><array>
        <dict><key>Title</key><string>BookmarksBar</string><key>WebBookmarkType</key><string>WebBookmarkTypeList</string>
          <key>Children</key><array><dict><key>WebBookmarkType</key><string>WebBookmarkTypeLeaf</string>
            <key>URLString</key><string>https://a.test</string>
            <key>URIDictionary</key><dict><key>title</key><string>Alpha</string></dict></dict></array></dict>
        <dict><key>Title</key><string>com.apple.ReadingList</string><key>WebBookmarkType</key><string>WebBookmarkTypeList</string>
          <key>Children</key><array><dict><key>WebBookmarkType</key><string>WebBookmarkTypeLeaf</string>
            <key>URLString</key><string>https://later.test</string></dict></array></dict>
      </array></dict></plist>"#;
    let import = crate::safari::parse(xml.as_bytes()).unwrap();
    assert_eq!(import.link_count(), 1);
    assert_eq!(import.bar[0].title, "Alpha");
}

#[test]
fn firefox_reads_toolbar_and_menu() {
    let database = rusqlite::Connection::open_in_memory().unwrap();
    database
        .execute_batch(
            "CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url TEXT);
             CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER,
                 position INTEGER, title TEXT, dateAdded INTEGER, guid TEXT);
             INSERT INTO moz_places VALUES (1,'https://a.test'),(2,'place:type=6');
             INSERT INTO moz_bookmarks VALUES
               (1,2,NULL,0,0,'','0','root________'),
               (2,2,NULL,1,0,'menu','0','menu________'),
               (3,2,NULL,1,1,'Toolbar','0','toolbar_____'),
               (4,1,1,3,0,'Alpha',2000000,'g1'),
               (5,1,2,2,0,'Smart',0,'g2'),
               (6,2,NULL,2,1,'Folder',0,'g3'),
               (7,1,1,6,0,'Inside',0,'g4');",
        )
        .unwrap();
    let import = crate::firefox::query(&database).unwrap();
    assert_eq!(import.bar, vec![Node::link("Alpha", "https://a.test", 2)]);
    assert_eq!(import.other.len(), 1);
    assert_eq!(import.other[0].children[0].title, "Inside");
}

#[test]
fn ardia_reads_links_under_its_bar() {
    let json = r#"{"trees":{"":[{"kind":"folder","id":"bar@default","children":[
        {"kind":"bookmark","title":"A","url":"https://a.test","addedAt":5000}]},
        {"kind":"folder","id":"other@default","children":[]}]},"version":1}"#;
    let import = crate::ardia::parse(json.as_bytes()).unwrap();
    assert_eq!(import.bar, vec![Node::link("A", "https://a.test", 5)]);
}

#[test]
fn excessive_html_nesting_does_not_import_a_partial_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backup.html");
    let html = format!(
        "<a href=\"https://first.test\">First</a>{}",
        "<h3>Folder</h3><dl>".repeat(150)
    );
    std::fs::write(&path, html).unwrap();
    assert!(crate::read_file(&path).is_err());
}

#[test]
fn arc_recovery_is_opt_in_and_keeps_space_names_across_containers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("StorableSidebar.json");
    let sidebar = r#"{"sidebar":{"containers":[{},{
        "spaces":[{"title":"Work","containerIDs":["pinned","p","unpinned","u"]}],
        "items":[{"id":"p","childrenIds":["pin"]},{"id":"u","childrenIds":["t","t"]},
          {"id":"pin","data":{"tab":{"savedURL":"https://pin.test"}}},
          {"id":"t","title":"Notes","data":{"tab":{"savedTitle":"","savedURL":"https://notes.test"}}}]},
        {"spaces":[{"title":"Home","containerIDs":["unpinned","u"]}],
        "items":[{"id":"u","childrenIds":["t"]},{"id":"t","data":{"tab":{"savedURL":"https://home.test"}}}]}]}}"#;
    std::fs::write(&path, sidebar).unwrap();
    assert_eq!(crate::read_file(&path).unwrap().link_count(), 1);
    let tabs = crate::recover_arc_tabs(&path).unwrap();
    assert_eq!(tabs.link_count(), 2);
    assert_eq!(tabs.other[0].title, "Work");
    assert_eq!(tabs.other[0].children[0].title, "Notes");
    assert_eq!(tabs.other[1].title, "Home");
    assert_eq!(
        tabs.other[1].children[0].url.as_deref(),
        Some("https://home.test")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), sidebar);
    std::fs::write(&path, "{}").unwrap();
    assert!(crate::recover_arc_tabs(&path).is_err());
}

#[test]
fn picked_arc_sidebar_keeps_spaces_and_ignores_repeated_references() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("StorableSidebar.json");
    std::fs::write(
        &path,
        r#"{"sidebar":{"containers":[{
        "topAppsContainerIDs":["top"],
        "spaces":[{"title":"Work","containerIDs":["pinned","a","unpinned","unused"]},
                  {"title":"Home","containerIDs":["pinned","b"]}],
        "items":[{"id":"top","childrenIds":["fav"]},
                 {"id":"fav","data":{"tab":{"savedURL":"https://fav.test"}}},
                 {"id":"a","childrenIds":["folder","folder"]},
                 {"id":"folder","title":"Docs","childrenIds":["folder","one"],"data":{"list":{}}},
                 {"id":"one","data":{"tab":{"savedURL":"https://one.test"}}},
                 {"id":"b","childrenIds":["two"]},
                 {"id":"two","data":{"tab":{"savedURL":"https://two.test"}}},
                 {"id":"unused","childrenIds":["temp"]},
                 {"id":"temp","data":{"tab":{"savedURL":"https://temp.test"}}}]}]}}"#,
    )
    .unwrap();
    let import = crate::read_file(&path).unwrap();
    assert_eq!(import.link_count(), 3);
    assert_eq!(
        import
            .other
            .iter()
            .map(|n| n.title.as_str())
            .collect::<Vec<_>>(),
        ["Favorites", "Work", "Home"]
    );
    assert_eq!(import.other[1].children.len(), 1);
    assert_eq!(import.other[1].children[0].children.len(), 1);
    let mut bookmarks = Bookmarks::default();
    assert_eq!(
        merge(&mut bookmarks, import.clone(), "Arc", 1)
            .unwrap()
            .added,
        3
    );
    assert_eq!(merge(&mut bookmarks, import, "Arc", 2).unwrap().skipped, 3);
}
