// SPDX-License-Identifier: GPL-3.0-only

use super::*;

fn folder_state() -> (AppState, Vec<crate::tab::TabId>) {
    let mut state = AppState::new(Some("zero.example"));
    let mut tabs = vec![state.browser.active_tab().unwrap().id()];
    for index in 1..5 {
        tabs.push(state.browser.open_tab(&format!("{index}.example")).unwrap());
    }
    state
        .browser
        .move_tab_to(tabs[0], TabSection::Pinned, 0)
        .unwrap();
    state
        .browser
        .move_tab_to(tabs[1], TabSection::Pinned, 1)
        .unwrap();
    let pinned = state.browser.create_folder(&tabs[..2], "Pins").unwrap();
    state.browser.set_folder_collapsed(pinned, true);
    state.browser.create_folder(&tabs[3..5], "Work").unwrap();
    (state, tabs)
}

#[test]
fn a_restored_tab_on_screen_peeks_out_of_its_closed_folder() {
    let (mut state, tabs) = folder_state();
    state.browser.activate_tab(tabs[0]);
    let mut restored = AppState::new(None);
    restored.restore_session(&state.session_snapshot());
    let active = restored.browser.active_tab().unwrap().id();
    let hidden: Vec<bool> = restored
        .folder_outline(TabSection::Pinned)
        .into_iter()
        .filter(|line| matches!(line.kind, crate::browser::folders::LineKind::Tab(_)))
        .map(|line| line.hidden)
        .collect();
    assert_eq!(restored.browser.tabs()[0].id(), active);
    assert_eq!(hidden, [false, true]);
}

fn folder_names(state: &AppState) -> Vec<(String, bool, Vec<usize>)> {
    state
        .browser
        .folders()
        .iter()
        .map(|folder| {
            let members = state
                .browser
                .tabs()
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.folder() == Some(folder.id))
                .map(|(index, _)| index)
                .collect();
            (folder.name.clone(), folder.collapsed, members)
        })
        .collect()
}

#[test]
fn tab_folders_survive_a_restart() {
    let (state, _) = folder_state();
    let session = state.session_snapshot();
    let json = serde_json::to_string(&session).unwrap();
    let loaded: Session = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, session);

    let mut restored = AppState::new(None);
    restored.restore_session(&loaded);
    assert_eq!(
        folder_names(&restored),
        [
            ("Pins".to_owned(), true, vec![0, 1]),
            ("Work".to_owned(), false, vec![3, 4]),
        ]
    );
    assert_eq!(restored.session_snapshot().folders, session.folders);

    let mut persistent = AppState::new(None);
    persistent.restore_persistent_tabs(&loaded);
    assert_eq!(
        folder_names(&persistent),
        [("Pins".to_owned(), true, vec![0, 1])],
        "a folder whose tabs were all skipped is not restored"
    );
}

#[test]
fn sessions_without_folders_write_and_read_none() {
    let state = AppState::new(Some("one.example"));
    let json = serde_json::to_string(&state.session_snapshot()).unwrap();
    assert!(!json.contains("folders"));
    let loaded: Session = serde_json::from_str(&json).unwrap();
    assert!(loaded.folders.is_empty());
}

#[test]
fn corrupt_folder_metadata_is_dropped_and_the_tabs_restore() {
    let (state, _) = folder_state();
    let mut json: serde_json::Value = serde_json::to_value(state.session_snapshot()).unwrap();
    json["folders"] = serde_json::json!([{ "name": 4, "tabs": "none" }]);
    let loaded: Session = serde_json::from_value(json).unwrap();
    assert!(loaded.folders.is_empty());

    let mut restored = AppState::new(None);
    restored.restore_session(&loaded);
    assert_eq!(restored.browser.tabs().len(), 5);
    assert!(restored.browser.folders().is_empty());
}

#[test]
fn restoring_folders_skips_positions_it_cannot_use() {
    let (state, _) = folder_state();
    let mut session = state.session_snapshot();
    session.folders = vec![
        elaris_session::SessionFolder {
            name: "Mixed".into(),
            collapsed: false,
            // A pin, an index past the end, and a regular tab.
            tabs: vec![1, 99, 2],
            parent: None,
            pinned: None,
            slot: None,
            space: None,
            icon: None,
            color: None,
        },
        elaris_session::SessionFolder {
            name: "Late".into(),
            collapsed: false,
            tabs: vec![2, 3],
            parent: None,
            pinned: None,
            slot: None,
            space: None,
            icon: None,
            color: None,
        },
        elaris_session::SessionFolder {
            name: "  ".into(),
            collapsed: false,
            tabs: vec![99],
            parent: None,
            pinned: None,
            slot: None,
            space: None,
            icon: None,
            color: None,
        },
    ];
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.tabs().len(), 5);
    assert_eq!(
        folder_names(&restored),
        [
            ("Mixed".to_owned(), false, vec![1]),
            ("Late".to_owned(), false, vec![3]),
        ],
        "a folder keeps its first run in one section, and a tab stays in the first folder naming it"
    );
}

#[test]
fn a_final_window_holding_only_empty_folders_survives_a_restart() {
    for section in [TabSection::Regular, TabSection::Pinned] {
        let _registry = super::session_registry_guard();
        let (root, paths, storage) = closed_window_storage("empty-folders");
        let mut a = AppState::new_window();
        a.storage = Some(Arc::clone(&storage));
        a.browser
            .create_empty_folder(section, None, "Later")
            .expect("empty folder");
        let session = a.session_snapshot();
        assert!(session.has_restorable_tabs(), "{section:?}");
        a.persist_session_if_changed();
        crate::app::window_closed(&mut a, &mut Tx::default());
        assert!(registry_has(a.window_id), "{section:?}");
        crate::app::shut_down(&mut a, &mut Tx::default());
        storage.flush_on_close().expect("flush session writes");
        drop(storage);

        let reopened = Storage::open(paths.clone()).expect("reopen storage");
        let sessions = reopened.take_sessions().expect("restore_on_launch is true");
        assert_eq!(sessions, std::slice::from_ref(&session), "{section:?}");
        let mut restored = AppState::new(None);
        restored.restore_session(&sessions[0]);
        assert_eq!(restored.session_snapshot().folders, session.folders);
        let mut persistent = AppState::new(None);
        persistent.restore_persistent_tabs(&sessions[0]);
        assert_eq!(
            persistent.browser.folders().len(),
            usize::from(section == TabSection::Pinned),
            "only a pinned folder comes back with the persistent tabs"
        );
        drop(reopened);

        forget_registered(a.window_id);
        drop(a);
        std::fs::remove_dir_all(root).expect("remove profile");
    }
}
