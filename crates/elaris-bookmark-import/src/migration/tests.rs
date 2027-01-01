// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::TabKind;
use std::fs;

const ALL: Categories = Categories {
    bookmarks: true,
    tabs: true,
    history: true,
};

#[test]
fn arc_imports_skip_only_the_container_after_an_incognito_marker() {
    use serde_json::json;

    let container = |name: &str| {
        let tab = |id: &str| {
            let url = format!("https://{name}.test/{id}");
            json!({"id": id, "data": {"tab": {"savedURL": url}}})
        };
        json!({
            "topAppsContainerIDs": ["top"],
            "spaces": [{"title": name, "containerIDs": ["pinned", "p", "unpinned", "u"]}],
            "items": [
                {"id": "top", "childrenIds": ["fav"]},
                {"id": "p", "childrenIds": ["pin"]},
                {"id": "u", "childrenIds": ["tab"]},
                tab("fav"), tab("pin"), tab("tab")
            ]
        })
    };
    let sidebar = json!({"sidebar": {"containers": [
        container("first"), {"incognito": {}}, container("private"),
        container("next"), {"global": {}}, container("last")
    ]}})
    .to_string();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("StorableSidebar.json");
    fs::write(&path, &sidebar).unwrap();
    let bookmarks = crate::read_file(&path).unwrap();
    let recovered = crate::recover_arc_tabs(&path).unwrap();
    let tabs = Source::Arc.read_tabs(&path).unwrap();
    let data = arc::migrate(sidebar.as_bytes(), ALL).unwrap();
    assert_eq!(data.spaces.len(), 3);
    assert_eq!(data.profiles[0].bookmarks.link_count(), 6);
    assert_eq!(
        (bookmarks.link_count(), recovered.link_count(), tabs.len()),
        (6, 3, 9)
    );
    for (i, (name, key)) in [("first", "0:0"), ("next", "3:0"), ("last", "5:0")]
        .into_iter()
        .enumerate()
    {
        let url = |item| format!("https://{name}.test/{item}");
        assert_eq!(bookmarks.other[2 * i].children[0].url, Some(url("fav")));
        assert_eq!(bookmarks.other[2 * i + 1].url, Some(url("pin")));
        assert_eq!(recovered.other[i].children[0].url, Some(url("tab")));
        assert_eq!(data.spaces[i].key, key);
        for (j, item) in ["fav", "pin", "tab"].into_iter().enumerate() {
            assert_eq!(tabs[3 * i + j].url, url(item));
            assert_eq!(data.spaces[i].tabs[j].url, url(item));
        }
    }
}

#[test]
fn arc_keeps_profile_favorites_space_order_and_nested_pins() {
    let json = br#"{"sidebar":{"containers":[{"global":{}},{
        "topAppsContainerIDs":[{"default":true},"one",{"custom":{"_0":{"directoryBasename":"Profile 1"}}},"two"],
        "spaces":["a",{"id":"a","title":"Work","profile":{"custom":{"_0":{"directoryBasename":"Profile 1"}}},
            "newContainerIDs":[{"unpinned":{}},"u",{"pinned":{}},"p"]},
            "b",{"id":"b","title":"Work","profile":{"default":{}},"containerIDs":["pinned","q"]},
            "c",{"id":"c","title":"Empty","profile":{"default":{}}}],
        "items":[{"id":"one","childrenIds":["x"]},{"id":"two","childrenIds":["y"]},
            {"id":"x","data":{"tab":{"savedURL":"https://one.test"}}},
            {"id":"y","data":{"tab":{"savedURL":"https://two.test"}}},
            {"id":"p","childrenIds":["outer"]},{"id":"outer","title":"Outer","childrenIds":["inner"],"data":{"list":{}}},
            {"id":"inner","title":"Inner","childrenIds":["z","inner"],"data":{"list":{}}},
            {"id":"z","data":{"tab":{"savedURL":"https://same.test"}}},
            {"id":"q","childrenIds":["v"]},{"id":"v","data":{"tab":{"savedURL":"https://same.test"}}},
            {"id":"u","childrenIds":["w"]},{"id":"w","data":{"tab":{"savedURL":"https://same.test"}}}]
    }]}}"#;
    let data = arc::migrate(json, ALL).unwrap();
    assert_eq!(data.profiles.len(), 2);
    assert_eq!(data.spaces.len(), 3);
    let work = &data.spaces[0];
    assert_eq!(work.profile, "Profile 1");
    assert_eq!(work.tabs[0].url, "https://two.test/");
    assert_eq!(work.tabs[0].kind, TabKind::Favourite);
    assert_eq!(work.tabs[1].kind, TabKind::Pinned);
    assert_eq!(
        work.tabs[1]
            .folders
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["Outer", "Inner"]
    );
    assert_eq!(work.tabs[2].kind, TabKind::Regular);
    assert!(work.tabs[2].folders.is_empty());
    assert_eq!(data.spaces[1].profile, "Default");
    assert_eq!(data.spaces[1].tabs[0].url, "https://one.test/");
    assert_eq!(data.spaces[2].name, "Empty");
    assert!(data.spaces[2].tabs.is_empty());
    assert_eq!(data.profiles[1].bookmarks.other[0].title, "Work");
    assert_eq!(data.profiles[1].bookmarks.link_count(), 2);
    assert!(
        arc::migrate(json, Categories { tabs: false, ..ALL })
            .unwrap()
            .spaces
            .is_empty()
    );
    assert!(
        arc::migrate(
            json,
            Categories {
                bookmarks: false,
                ..ALL
            }
        )
        .unwrap()
        .profiles
        .iter()
        .all(|p| p.bookmarks.link_count() == 0)
    );
}

#[test]
fn chromium_every_profile_uses_its_own_bookmarks_and_history_not_last_used() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Local State"), r#"{"profile":{"last_used":"Default","profiles_order":["Profile 2","Default"],"info_cache":{"Default":{"name":"Home"},"Profile 2":{"name":"Work"}}}}"#).unwrap();
    for (key, site) in [
        ("Default", "home"),
        ("Profile 2", "work"),
        ("Guest Profile", "guest"),
    ] {
        let path = root.join(key);
        fs::create_dir(&path).unwrap();
        let url = format!("https://{site}.test/");
        let tree =
            serde_json::json!({"roots":{"bookmark_bar":{"children":[{"type":"url","url":url}]}}});
        fs::write(path.join("Bookmarks"), tree.to_string()).unwrap();
        let db = rusqlite::Connection::open(path.join("History")).unwrap();
        db.execute_batch("CREATE TABLE urls(url TEXT,title TEXT,last_visit_time INTEGER,visit_count INTEGER,hidden INTEGER)").unwrap();
        db.execute(
            "INSERT INTO urls VALUES (?1,'Title',11644473600000123,2,0)",
            [&url],
        )
        .unwrap();
    }
    let mut data = BrowserData::default();
    data.read_profiles(Source::Chrome, root, ALL);
    assert_eq!(data.profiles.len(), 2);
    for (i, name) in ["Work", "Home"].into_iter().enumerate() {
        let profile = &data.profiles[i];
        assert_eq!(profile.name, name);
        let url = format!("https://{}.test/", name.to_lowercase());
        assert_eq!(profile.bookmarks.bar[0].url.as_ref(), Some(&url));
        assert_eq!(profile.history[0].url, url);
    }
    fs::write(root.join("Default/Bookmarks"), "broken").unwrap();
    let mut partial = BrowserData::default();
    partial.read_profiles(
        Source::Chrome,
        root,
        Categories {
            history: false,
            ..ALL
        },
    );
    assert!(partial.bookmark_error.is_some());
    assert_eq!(partial.profiles[0].bookmarks.link_count(), 1);
    assert!(partial.profiles.iter().all(|p| p.history.is_empty()));
}

fn session(path: &Path, json: &[u8]) {
    let mut data = b"mozLz40\0".to_vec();
    data.extend(lz4_flex::block::compress_prepend_size(json));
    fs::write(path, data).unwrap();
}

#[test]
fn gecko_uses_named_profiles_and_separates_saved_windows_and_zen_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("profiles.ini"),
        "[Profile0]\nName=Research\nPath=abc.old\n",
    )
    .unwrap();
    fs::create_dir(root.join("abc.old")).unwrap();
    fs::create_dir(root.join("def.new")).unwrap();
    session(
        &root.join("abc.old/sessionstore.jsonlz4"),
        br#"{"windows":[
        {"tabs":[{"entries":[{"url":"https://one.test"}]}]},
        {"isPrivate":true,"tabs":[{"entries":[{"url":"https://private.test"}]}]},
        {"selected":1,"tabs":[{"entries":[{"url":"https://two.test"}]}]}]}"#,
    );
    session(&root.join("def.new/zen-sessions.jsonlz4"), br#"{
        "spaces":[{"uuid":"first","name":"Home"},{"uuid":"second","name":"Work"}],
        "folders":[{"id":"g","name":"Inner","parentId":"f"},{"id":"f","name":"Outer","collapsed":true}],
        "tabs":[{"zenWorkspace":"second","pinned":true,"groupId":"g","entries":[{"url":"https://pin.test"}]}]}"#);
    let mut data = BrowserData::default();
    data.read_profiles(Source::Zen, root, ALL);
    assert_eq!(data.profiles[0].name, "Research");
    assert_eq!(data.spaces.len(), 4);
    assert_eq!(data.spaces[0].tabs[0].url, "https://one.test/");
    assert_eq!(data.spaces[1].tabs[0].url, "https://two.test/");
    assert!(data.spaces[1].tabs[0].selected);
    assert_eq!(data.spaces[2].name, "Home");
    assert!(data.spaces[2].tabs.is_empty());
    assert_eq!(data.spaces[3].name, "Work");
    assert_eq!(data.spaces[3].profile, "def.new");
    let tab = &data.spaces[3].tabs[0];
    assert!(tab.folders[0].collapsed);
    assert_eq!(tab.folders[1].name, "Inner");
}

#[test]
fn repeated_sibling_names_remain_distinct_in_both_bookmark_roots() {
    let folder = |name| {
        crate::Node::folder(
            "Docs",
            0,
            vec![
                crate::Node::link(name, "https://same.test", 0),
                crate::Node::link("Another copy", "https://same.test", 0),
            ],
        )
    };
    let import = Import {
        bar: vec![folder("A"), folder("B")],
        other: vec![folder("C")],
    };
    let mut tree = elaris_core::bookmarks::Bookmarks::default();
    assert_eq!(
        crate::restore_roots(&mut tree, &import, 1).unwrap().added,
        6
    );
    assert_eq!(
        crate::restore_roots(&mut tree, &import, 2).unwrap().skipped,
        6
    );
    assert_eq!(tree.bar().len(), 2);
    assert_eq!(tree.bar()[1].children()[0].title, "B");
    assert_eq!(tree.bar()[1].children()[1].title, "Another copy");
    let other = tree.get(elaris_core::bookmarks::BookmarkId::OTHER).unwrap();
    assert_eq!(other.children()[0].children()[0].title, "C");
}

#[test]
fn dia_shared_pins_join_their_profiles_first_window() {
    let mut data = BrowserData::default();
    let tabs = [
        ("Profile 1", ""),
        ("Profile 2", "1"),
        ("Profile 1", "1"),
        ("Profile 1", "2"),
    ]
    .into_iter()
    .map(|(owner, window)| {
        let kind = if window.is_empty() {
            TabKind::Pinned
        } else {
            TabKind::Regular
        };
        let mut tab = OpenTab::new("https://same.test", "Tab", kind, owner).unwrap();
        tab.profile = owner.into();
        tab.window = window.into();
        tab
    })
    .collect();
    data.add_dia_tabs(tabs);
    assert_eq!(data.profiles.len(), 2);
    assert_eq!(data.spaces.len(), 3);
    assert_eq!(data.spaces[0].profile, "Profile 1");
    assert_eq!(data.spaces[0].tabs.len(), 2);
    assert!(data.spaces[0].tabs[0].folders.is_empty());
    assert_eq!(data.spaces[2].key, "2");
}
