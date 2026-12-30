// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_later_window_with_tabs_replaces_the_last_closed_window() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("replace");
    let mut a = window_with_tabs(&storage, "replace-a");
    crate::app::window_closed(&mut a, &mut Tx::default());
    assert!(registry_has(a.window_id));
    let mut b = AppState::new_window();
    b.storage = Some(Arc::clone(&storage));
    b.persist_session();
    assert!(
        registry_has(a.window_id),
        "B's placeholder keeps the closed A"
    );
    let tab = b.browser.active_tab().unwrap().id();
    b.browser.navigate(tab, "replace-b.example").unwrap();
    b.persist_session();
    assert!(
        !registry_has(a.window_id),
        "B's real page evicts the closed A"
    );

    crate::app::shut_down(&mut b, &mut Tx::default());
    drop(storage);
    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert!(urls.iter().any(|url| url.contains("replace-b")), "{urls:?}");
    assert!(
        !urls.iter().any(|url| url.contains("replace-a")),
        "{urls:?}"
    );

    forget_registered(b.window_id);
    drop((a, b));
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn a_later_window_without_tabs_does_not_evict_the_last_closed_window() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("keep");
    let mut a = window_with_tabs(&storage, "keep-a");
    crate::app::window_closed(&mut a, &mut Tx::default());
    storage.flush_on_close().expect("flush after close");
    assert!(restored_urls(&paths).0, "closing A leaves restore on");
    let mut b = AppState::new(None);
    b.storage = Some(Arc::clone(&storage));
    assert!(b.browser.tabs().is_empty());
    b.persist_session();
    assert!(registry_has(a.window_id), "a tabless window keeps A");
    crate::app::shut_down(&mut b, &mut Tx::default());
    drop(storage);

    let raw = std::fs::read_to_string(&paths.session_file).expect("read session file");
    let file: serde_json::Value = serde_json::from_str(&raw).expect("parse session file");
    assert_eq!(file["restore_on_launch"], true, "{raw}");
    assert_no_zero_tab_window(&file, &raw);
    assert!(raw.contains("keep-a-a.example"), "{raw}");

    forget_registered(a.window_id);
    forget_registered(b.window_id);
    drop((a, b));
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn a_transfer_save_with_tabs_evicts_the_last_closed_window() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("transfer");
    let mut a = window_with_tabs(&storage, "transfer-a");
    crate::app::window_closed(&mut a, &mut Tx::default());
    assert!(registry_has(a.window_id));

    // B's first save with tabs arrives through a transfer, not store_window_session.
    let mut b = AppState::new(Some("https://transfer-b.example/"));
    b.storage = Some(Arc::clone(&storage));
    b.persist_transfer(
        u64::MAX,
        &Session::new(Vec::new(), 0),
        std::time::Instant::now(),
    )
    .expect("persist transfer");
    assert!(
        !registry_has(a.window_id),
        "the transfer evicts the closed A"
    );
    storage.flush_on_close().expect("flush");
    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert!(
        !urls.iter().any(|url| url.contains("transfer-a")),
        "{urls:?}"
    );
    assert!(
        urls.iter().any(|url| url.contains("transfer-b")),
        "{urls:?}"
    );

    forget_registered(b.window_id);
    drop((a, b, storage));
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn a_blank_final_window_leaves_the_closed_window_tracked() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("blank-final");
    let mut a = window_with_tabs(&storage, "blank-a");
    crate::app::window_closed(&mut a, &mut Tx::default());
    // The Dock opens a tabless B, which stores a blank snapshot and is closed as the final window.
    let mut b = AppState::new(None);
    b.storage = Some(Arc::clone(&storage));
    assert!(b.browser.tabs().is_empty());
    b.persist_session();
    crate::app::window_closed(&mut b, &mut Tx::default());
    assert!(registry_has(a.window_id), "closing a blank B keeps A");
    assert!(!registry_has(b.window_id), "the blank B is not kept");
    storage.flush_on_close().expect("flush session writes");
    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert_eq!(
        urls,
        ["https://blank-a-a.example/", "https://blank-a-b.example/"],
        "after the blank B closes, the file holds only A"
    );

    let mut c = window_with_tabs(&storage, "blank-c");
    crate::app::shut_down(&mut c, &mut Tx::default());
    drop(storage);
    let raw = std::fs::read_to_string(&paths.session_file).expect("read session file");
    let file: serde_json::Value = serde_json::from_str(&raw).expect("parse session file");
    assert_eq!(file["restore_on_launch"], true, "{raw}");
    assert_no_zero_tab_window(&file, &raw);
    assert!(raw.contains("blank-c-a.example"), "{raw}");
    assert!(!raw.contains("blank-a"), "A was replaced by C: {raw}");

    forget_registered(c.window_id);
    drop((a, b, c));
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn an_automatic_blank_tab_does_not_evict_the_last_closed_window() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("auto-blank");
    let mut a = window_with_tabs(&storage, "auto-blank-a");
    crate::app::window_closed(&mut a, &mut Tx::default());
    let mut b = AppState::new_window();
    b.storage = Some(Arc::clone(&storage));
    let blank = b.session_snapshot();
    assert_eq!(
        blank.tabs[0].url,
        elaris_session::internal::InternalPage::NewTab.address()
    );
    assert!(!blank.has_restorable_tabs());
    let mut pinned_blank = blank.clone();
    pinned_blank.pinned.push(0);
    assert!(pinned_blank.has_restorable_tabs());
    let mut favourite_blank = blank.clone();
    favourite_blank.favourites.push(0);
    assert!(favourite_blank.has_restorable_tabs());
    let empty = Session::new(
        vec![SessionTab {
            url: String::new(),
            title: String::new(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    assert!(!empty.has_restorable_tabs());
    b.persist_session();
    assert!(registry_has(a.window_id), "a blank tab keeps A");
    b.persist_transfer(u64::MAX, &blank, std::time::Instant::now())
        .expect("persist transfer");
    assert!(registry_has(a.window_id), "a blank transfer keeps A");
    assert!(
        !registry_has(b.window_id),
        "a blank destination is not restored beside A"
    );
    assert!(
        !registry_has(u64::MAX),
        "a blank source is not restored beside A"
    );
    crate::app::shut_down(&mut b, &mut Tx::default());
    drop(storage);

    let (restore, urls) = restored_urls(&paths);
    assert!(restore);
    assert!(
        urls.iter().any(|url| url.contains("auto-blank-a-a")),
        "{urls:?}"
    );
    assert!(
        urls.iter().any(|url| url.contains("auto-blank-a-b")),
        "{urls:?}"
    );

    forget_registered(a.window_id);
    forget_registered(b.window_id);
    drop((a, b));
    std::fs::remove_dir_all(root).expect("remove profile");
}

#[test]
fn a_final_window_holding_only_a_blank_tab_is_not_kept() {
    let _registry = super::session_registry_guard();
    let (root, paths, storage) = closed_window_storage("blank-tab-final");
    let b = AppState::new(None);
    let blank = Session::new(
        vec![SessionTab {
            url: "about:blank".to_owned(),
            title: String::new(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        }],
        0,
    );
    crate::app::store_window_session(&b.shared, b.window_id, blank, &storage);
    assert!(
        registry_has(b.window_id),
        "with no closed window, a blank window is saved"
    );
    crate::app::save_closed_final_session(&b.shared, b.window_id, &storage);
    assert!(
        !registry_has(b.window_id),
        "a final window holding only a blank tab is not kept as the last closed window"
    );
    storage.flush_on_close().expect("flush session writes");
    drop(storage);

    let (_, urls) = restored_urls(&paths);
    assert!(urls.is_empty(), "{urls:?}");

    forget_registered(b.window_id);
    std::fs::remove_dir_all(root).expect("remove profile");
}
