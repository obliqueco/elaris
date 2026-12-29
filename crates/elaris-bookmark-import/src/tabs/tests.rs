// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use super::{ardia::parse as ardia, firefox::parse as firefox, safari::parse as safari};
use crate::source::chromium_profile;
use elaris_session::folder_style::FolderColor;
use std::fs;

#[test]
fn ardia_follows_main_window_order_and_excludes_private_or_orphaned_tabs() {
    let tabs = ardia(
        br#"{"windows":[{"id":"w","kind":"main","tabIds":["2","1"]},
        {"id":"p","kind":"private","tabIds":["3"]}],"tabs":[
        {"id":"1","windowId":"w","url":"https://one.test"},
        {"id":"2","windowId":"w","url":"https://two.test","customTitle":"Notes"},
        {"id":"3","windowId":"p","url":"https://private.test"},
        {"id":"4","windowId":"w","url":"https://closed.test"}]}"#,
    )
    .unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].custom_title.as_deref(), Some("Notes"));
    assert_eq!(tabs[1].url, "https://one.test/");
}

#[test]
fn ardia_keeps_tiles_rows_folders_and_where_each_was_pinned() {
    let tabs = ardia(
        br#"{"windows":[{"id":"w","kind":"main","tabIds":["app","tile","app2","top","deep","row","loose","open"]}],
        "tabs":[
        {"id":"app","windowId":"w","url":"https://a.test/","pin":{"as":"tile","folder":{"id":"f","name":"Apps"}}},
        {"id":"app2","windowId":"w","url":"https://b.test/","pin":{"as":"tile","folder":{"id":"f","name":"Apps"}}},
        {"id":"tile","windowId":"w","url":"https://mail.test/inbox/7","title":"Inbox",
         "pin":{"as":"tile"},"pinnedUrl":"https://mail.test/"},
        {"id":"top","windowId":"w","url":"https://top.test/","pin":null},
        {"id":"deep","windowId":"w","url":"ardia://newtab","pinnedUrl":"https://deep.test/"},
        {"id":"row","windowId":"w","url":"https://row.test/","pin":{"as":"row"},"pinnedUrl":"https://row.test/"},
        {"id":"loose","windowId":"w","url":"https://loose.test/"},
        {"id":"open","windowId":"w","url":"https://open.test/","pinnedUrl":"https://old.test/"}],
        "groups":[
        {"id":"inner","name":"Docs","icon":"\ud83e\udd16","parentId":"outer","pinned":true,"collapsed":false,"tabIds":["deep"]},
        {"id":"outer","name":"Work","color":"cyan","pinned":true,"collapsed":true,"tabIds":["top","deep"]},
        {"id":"group","name":"","color":"none","pinned":false,"tabIds":["loose"]}]}"#,
    )
    .unwrap();
    let kinds: Vec<_> = tabs.iter().map(|tab| tab.kind).collect();
    use TabKind::{Favourite, Pinned, Regular};
    assert_eq!(kinds[..3], [Pinned, Pinned, Favourite]);
    assert_eq!(kinds[3..], [Pinned, Pinned, Pinned, Regular, Regular]);
    let folders: Vec<Vec<_>> = tabs
        .iter()
        .map(|tab| tab.folders.iter().map(|f| f.name.as_str()).collect())
        .collect();
    assert_eq!(
        folders,
        [
            // A folder of tiles becomes a pinned one, its tiles together.
            vec!["Apps"],
            vec!["Apps"],
            vec![],
            vec!["Work"],
            vec!["Work", "\u{1F916} Docs"],
            vec![],
            vec![""],
            vec![]
        ]
    );
    let work = &tabs[3].folders[0];
    assert!(work.collapsed);
    assert_eq!(work.color, Some(FolderColor::Teal));
    assert_eq!(tabs[4].folders[0], *work);
    assert_eq!(tabs[2].pinned_url.as_deref(), Some("https://mail.test/"));
    // A pin on a page Elaris can't open comes over as the page it was pinned on.
    assert_eq!(tabs[4].url, "https://deep.test/");
    assert!(tabs[4..].iter().all(|tab| tab.pinned_url.is_none()));
}

#[test]
fn ardia_reads_keyed_rows_and_brings_pins_shown_in_every_window_once() {
    let tabs = ardia(
        br#"{"windows":{"a":{"id":"a","kind":"main","tabIds":["1","2"]},"b":{"id":"b","kind":"main","tabIds":["3","4"]}},
        "tabs":{"1":{"id":"1","windowId":"a","profileId":"p","url":"https://pin.test/","pin":{"as":"row"}},
        "2":{"id":"2","windowId":"a","profileId":"p","url":"https://open.test/"},
        "3":{"id":"3","windowId":"b","profileId":"p","url":"https://pin.test/","pin":{"as":"row"},"pinKey":"1"},
        "4":{"id":"4","windowId":"b","profileId":"p","url":"https://open.test/"}},
        "groups":{"x":{"id":"x","parentId":"y","tabIds":["2"]},"y":{"id":"y","parentId":"x","tabIds":[]}}}"#,
    )
    .unwrap();
    let urls: Vec<_> = tabs.iter().map(|tab| tab.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://pin.test/",
            "https://open.test/",
            "https://open.test/"
        ]
    );
    assert_eq!(tabs[1].folders.len(), 2);
}

#[test]
fn ardia_shares_tabs_and_tiles_without_bringing_them_twice() {
    let tabs = ardia(
        br#"{"lastProfileId":"me","windowOrder":["b","a"],
        "windows":{"a":{"id":"a","tabIds":["1","2"]},"b":{"id":"b","tabIds":["3","4","5"]}},
        "tabs":[
        {"id":"1","windowId":"a","profileId":"me","url":"https://open.test/","pinKey":"3"},
        {"id":"2","windowId":"a","profileId":"me","url":"https://last.test/"},
        {"id":"3","windowId":"b","profileId":"me","url":"https://open.test/"},
        {"id":"4","windowId":"b","profileId":"me","url":"https://tile.test/","pin":{"as":"tile"}},
        {"id":"5","windowId":"b","profileId":"me","url":"https://open.test/"}]}"#,
    )
    .unwrap();
    let urls: Vec<_> = tabs.iter().map(|tab| tab.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://tile.test/",
            "https://open.test/",
            "https://open.test/",
            "https://last.test/"
        ]
    );
}

#[test]
fn ardia_reads_pins_as_older_versions_wrote_them() {
    let tabs = ardia(
        br#"{"version":2,"lastProfileId":"me","windows":[{"id":"w","tabIds":["1","2","3","4","5"]}],"tabs":[
        {"id":"1","windowId":"w","profileId":"me","url":"https://row.test/","pinned":true,"pinnedAsRow":true},
        {"id":"2","windowId":"w","profileId":"me","url":"https://in.test/","pinned":true,"tileFolder":{"id":"f","name":"Work"}},
        {"id":"3","windowId":"w","profileId":"me","url":"https://tile.test/","pinned":true},
        {"id":"4","windowId":"w","profileId":"me","url":"https://open.test/","pinned":false},
        {"id":"5","windowId":"w","profileId":"me","url":"https://symbol.test/"}],
        "groups":[{"id":"g","name":"Star","icon":"symbol:star","pinned":true,"tabIds":["5"]}]}"#,
    )
    .unwrap();
    let found: Vec<_> = tabs
        .iter()
        .map(|tab| {
            let folder = tab.folders.first().map(|folder| folder.name.as_str());
            (tab.url.as_str(), tab.kind, folder)
        })
        .collect();
    use TabKind::{Favourite, Pinned, Regular};
    assert_eq!(
        found,
        [
            ("https://in.test/", Pinned, Some("Work")),
            ("https://tile.test/", Favourite, None),
            ("https://row.test/", Pinned, None),
            ("https://open.test/", Regular, None),
            ("https://symbol.test/", Pinned, Some("Star")),
        ]
    );
}

#[test]
fn icons_come_from_the_page_or_else_its_site_and_a_bad_one_is_left_out() {
    let png = |side: u32, red: u8| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(side, side, image::Rgba([red, 0, 0, 255]))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    };
    let data = tempfile::tempdir().unwrap();
    for profile in ["Default", "Other"] {
        fs::create_dir(data.path().join(profile)).unwrap();
    }
    fs::write(data.path().join("Other/Favicons"), b"not a database").unwrap();
    let database = rusqlite::Connection::open(data.path().join("Default/Favicons")).unwrap();
    database
        .execute_batch(
            "CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY, page_url TEXT, icon_id INTEGER);
             CREATE TABLE favicon_bitmaps(id INTEGER PRIMARY KEY, icon_id INTEGER,
                                          image_data BLOB, width INTEGER);
             INSERT INTO icon_mapping(page_url, icon_id) VALUES
             ('https://a.test/page', 1), ('https://a.test/', 2),
             ('https://bad.test/', 3), ('https://a.test.evil/', 4);",
        )
        .unwrap();
    for (icon, width, bytes) in [
        (1, 16, png(16, 1)),
        (1, 32, png(32, 1)),
        (2, 32, png(32, 2)),
        (3, 32, b"broken".to_vec()),
        (3, 16, png(400, 3)),
        (4, 32, png(32, 4)),
    ] {
        database
            .execute(
                "INSERT INTO favicon_bitmaps(icon_id, width, image_data) VALUES (?1, ?2, ?3)",
                rusqlite::params![icon, width, bytes],
            )
            .unwrap();
    }
    // Another profile's icon for the page itself comes before this one's for the site.
    fs::create_dir(data.path().join("Second")).unwrap();
    fs::copy(
        data.path().join("Default/Favicons"),
        data.path().join("Second/Favicons"),
    )
    .unwrap();
    rusqlite::Connection::open(data.path().join("Second/Favicons"))
        .unwrap()
        .execute_batch(
            "INSERT INTO icon_mapping(page_url, icon_id) VALUES ('https://a.test/sheet', 4)",
        )
        .unwrap();
    let tab = |url| OpenTab::new(url, "", TabKind::Pinned, "").unwrap();
    let mut tabs = [
        tab("https://a.test/page"),
        tab("https://a.test/unseen"),
        tab("https://bad.test/"),
        tab("https://unknown.test/"),
        tab("https://a.test/sheet"),
    ];
    tabs[3].pinned_url = Some("https://a.test/page".into());
    icons::add(&mut tabs, data.path());
    let look =
        |icon: &Option<Arc<SessionFavicon>>| icon.as_ref().map(|icon| (icon.width, icon.rgba()[0]));
    assert_eq!(
        tabs.each_ref().map(|tab| look(&tab.favicon)),
        [Some((32, 1)), Some((32, 2)), None, None, Some((32, 4))]
    );
    assert_eq!(look(&tabs[3].pinned_favicon), Some((32, 1)));
    icons::add(&mut tabs, &data.path().join("missing"));
}

#[test]
fn dia_tabs_without_bookmarks_keep_favourites_and_split_pages_but_not_stale_sessions() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("User Data");
    fs::create_dir_all(data.join("Profile 7")).unwrap();
    let path = home.path().join("StorableProfileContainers.json");
    let json = r#"{"containers":[
        {"id":{"container":{"favorites":{}}},"tabs":[{"contents":[
            {"variant":{"webContent":{"_0":{"url":"https://fav.test/","title":"Favorite"}}}}]}]},
        {"id":{"container":{"window":{}},"profileID":"Profile 7"},"tabs":[{"contents":[
            {"variant":{"webContent":{"_0":{"url":"https://left.test/","title":"Left"}}}},
            {"variant":{"webContent":{"_0":{"url":"https://right.test/","title":"Right"}}}},
            {"variant":{"newTabPage":{}}}]}]},
        {"id":{"container":{"archive":{}}},"tabs":[{"contents":[
            {"variant":{"webContent":{"_0":{"url":"https://old.test/"}}}}]}]}
    ]}"#;
    fs::write(&path, json).unwrap();
    assert_eq!(dia::session(&data).unwrap(), path);
    let tabs = read_dia_export(&path).unwrap();
    assert_eq!(tabs.len(), 3);
    assert_eq!(tabs[0].kind, TabKind::Favourite);
    assert_eq!(tabs[1].title, "Left");
    assert_eq!(tabs[2].folders[0].name, "Profile 7");
    fs::write(data.join("Profile 7/tabs.db"), b"").unwrap();
    assert_eq!(dia::session(&data), None);
    assert_eq!(fs::read_to_string(path).unwrap(), json);
}

#[test]
fn dia_markdown_preserves_group_names_pins_and_titles_and_only_brings_web_pages() {
    let tabs = dia::markdown(
        "# Work\n## Pinned Tabs\n- [**Rust** docs](https://docs.test/a_(b))\n## Open Tabs\n### Design\n- [Design](https://design.test)\n- [local](file:///tmp/data)\n- [internal](elaris://settings)\n- [login](https://person:password@example.test)\n- [run](javascript:alert(1))\n![Preview](https://images.test/)",
    );
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].kind, TabKind::Pinned);
    assert_eq!(tabs[0].title, "Rust docs");
    assert_eq!(tabs[0].url, "https://docs.test/a_(b)");
    assert_eq!(tabs[1].kind, TabKind::Regular);
    assert_eq!(tabs[1].folders[0].name, "Design");
}

#[test]
fn firefox_uses_the_current_navigation_not_closed_private_or_forward_entries() {
    let json = br#"{"windows":[{"tabs":[{"pinned":true,"index":2,"entries":[
        {"url":"https://back.test"}, {"url":"https://now.test","title":"Now"}, {"url":"https://forward.test"}]},
        {"index":0,"entries":[{"url":"https://bad.test"}]}]},
        {"isPrivate":true,"tabs":[{"entries":[{"url":"https://private.test"}]}]}],
        "_closedWindows":[{"tabs":[{"entries":[{"url":"https://closed.test"}]}]}]}"#;
    let mut bytes = b"mozLz40\0".to_vec();
    bytes.extend(lz4_flex::block::compress_prepend_size(json));
    let tabs = firefox(&bytes).unwrap();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].title, "Now");
    assert_eq!(tabs[0].kind, TabKind::Pinned);
    bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(firefox(&bytes).is_err());
}

#[test]
fn chromium_uses_one_profile_and_only_the_newest_open_session_log() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path();
    let profile = data.join("Profile 2");
    fs::create_dir_all(profile.join("Sessions")).unwrap();
    fs::create_dir(data.join("Default")).unwrap();
    fs::write(
        data.join("Local State"),
        r#"{"profile":{"last_used":"Profile 2"}}"#,
    )
    .unwrap();
    for file in ["Session_12", "Session_9", "Tabs_13"] {
        fs::write(profile.join("Sessions").join(file), b"").unwrap();
    }
    fs::write(data.join("Default/Bookmarks"), b"").unwrap();
    assert_eq!(chromium_profile(data), Some(profile.clone()));
    assert_eq!(crate::source::chromium_file(data, "Bookmarks"), None);
    assert_eq!(
        chromium::session(&profile),
        Some(profile.join("Sessions/Session_12"))
    );
}

#[test]
fn chromium_replays_navigation_order_pins_and_closures() {
    let mut log = b"SNSS\x03\0\0\0".to_vec();
    let mut command = |id: u8, bytes: &[u8]| {
        log.extend(((bytes.len() + 1) as u16).to_le_bytes());
        log.push(id);
        log.extend(bytes);
    };
    let pair = |a: i32, b: i32| [a.to_le_bytes(), b.to_le_bytes()].concat();
    for tab in 1..=5 {
        command(0, &pair(if tab == 4 { 2 } else { 1 }, tab));
        command(2, &pair(tab, 5 - tab));
        for index in 0..2 {
            let url = format!("https://page.test/{tab}/{index}");
            let mut page = pair(0, tab);
            page.extend(pair(index, url.len() as i32));
            page.extend(url.as_bytes());
            page.resize(page.len().next_multiple_of(4), 0);
            page.extend(1i32.to_le_bytes());
            page.extend(0x2603u16.to_le_bytes());
            let len = (page.len() - 4) as i32;
            page[..4].copy_from_slice(&len.to_le_bytes());
            command(6, &page);
        }
        command(7, &pair(tab, 0));
    }
    command(12, &pair(5, 1));
    command(16, &pair(3, 0));
    command(17, &pair(2, 0));
    command(7, &pair(2, 1));
    command(5, &pair(2, 1));
    command(7, &pair(1, 1));
    command(24, &[pair(1, 0), 1i32.to_le_bytes().to_vec()].concat());
    let tabs = chromium::parse(&log).unwrap();
    assert_eq!(
        tabs.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(),
        [
            "https://page.test/5/0",
            "https://page.test/2/0",
            "https://page.test/1/1"
        ]
    );
    assert_eq!(tabs[0].kind, TabKind::Pinned);
    assert_eq!(tabs[0].title, "☃");
    log.pop();
    assert!(chromium::parse(&log).is_err());
}

#[test]
fn arc_keeps_favourites_pins_and_unpinned_tabs_separate() {
    let tabs = arc::tabs(br#"{"sidebar":{"containers":[{
        "topAppsContainerIDs":["top"],
        "spaces":[{"title":"Work","containerIDs":["pinned","p","unpinned","u"]}],
        "items":[{"id":"top","childrenIds":["a"]},{"id":"p","childrenIds":["b"]},{"id":"u","childrenIds":["c"]},
          {"id":"a","data":{"tab":{"savedURL":"https://a.test"}}},
          {"id":"b","data":{"tab":{"savedURL":"https://b.test"}}},
          {"id":"c","data":{"tab":{"savedURL":"https://c.test"}}}]}]}}"#).unwrap();
    assert_eq!(
        tabs.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [TabKind::Favourite, TabKind::Pinned, TabKind::Regular]
    );
    assert_eq!(tabs[2].folders[0].name, "Work");

    let modern = br#"{"sidebar":{"containers":[
        {"incognito":{}},
        {"spaces":["inc",{"title":"Private","newContainerIDs":[{"unpinned":{}},"inc_u"]}],
         "items":[{"id":"inc_u","childrenIds":["inc_t"]},{"id":"inc_t","data":{"tab":{"savedURL":"https://secret.test"}}}]},
        {"spaces":["s1",{"newContainerIDs":[{"pinned":{}},"p",{"unpinned":{}},"u"]}],
         "items":[{"id":"p","childrenIds":["t1"]},{"id":"u","childrenIds":["t2"]},
           {"id":"t1","data":{"tab":{"savedURL":"https://pin.test"}}},
           {"id":"t2","data":{"tab":{"savedURL":"https://open.test"}}}]}]}}"#;
    let tabs = arc::tabs(modern).unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].url, "https://pin.test/");
    assert_eq!(tabs[0].folders[0].name, "Space 1");
    assert_eq!(tabs[1].url, "https://open.test/");
    assert_eq!(tabs[1].folders[0].name, "Space 1");
}

#[test]
fn safari_uses_web_tabs_from_session_windows() {
    let tabs = safari(br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
        <key>SessionWindows</key><array><dict><key>TabStates</key><array>
        <dict><key>TabURL</key><string>https://example.test/</string><key>TabTitle</key><string>Example</string></dict>
        <dict><key>TabURL</key><string>about:blank</string></dict></array></dict></array>
        </dict></plist>"#).unwrap();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].title, "Example");
}

#[test]
fn an_ardia_copy_on_a_page_that_cannot_open_does_not_hide_the_others() {
    let session = br#"{"lastProfileId":"me","windows":[{"id":"a","tabIds":["1","3"]},{"id":"b","tabIds":["2"]}],"tabs":[
        {"id":"1","windowId":"a","profileId":"me","url":"ardia://settings"},
        {"id":"2","windowId":"b","profileId":"me","pinKey":"1","url":"https://open.test/"},
        {"id":"3","windowId":"a","profileId":"me","url":"ardia://newtab","title":"New Tab","pin":{"as":"row"},"pinnedUrl":"https://pin.test/"}
    ]}"#;
    let tabs = ardia::parse(session).unwrap();
    let mut found: Vec<_> = tabs.iter().map(|tab| (&*tab.url, &*tab.title)).collect();
    found.sort_unstable();
    // A pin brought back to its own page doesn't keep the name of the one it was on.
    assert_eq!(
        found,
        [("https://open.test/", ""), ("https://pin.test/", "")]
    );
}
