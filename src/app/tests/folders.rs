// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::folders::Node;
use crate::tab::FolderId;
use crate::tab::TabSection;

fn four_tabs() -> (AppState, [TabId; 4]) {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let rest = ["two.example", "three.example", "four.example"]
        .map(|url| state.browser.open_tab(url).unwrap());
    (state, [first, rest[0], rest[1], rest[2]])
}

fn root(state: &AppState, section: TabSection) -> Vec<Node> {
    state.browser.section_root(section).to_vec()
}

#[test]
fn folders_refuse_cycles_other_sections_and_a_sixth_level() {
    let (mut state, tabs) = four_tabs();
    let mut chain = vec![state.browser.create_folder(&tabs[1..2], "1").unwrap()];
    for depth in 2..=5 {
        let parent = *chain.last().unwrap();
        chain.push(
            state
                .browser
                .create_empty_folder(TabSection::Regular, Some(parent), &depth.to_string())
                .unwrap(),
        );
    }
    assert!(!state.browser.can_add_subfolder(chain[4]));
    assert_eq!(
        state
            .browser
            .create_empty_folder(TabSection::Regular, Some(chain[4]), "6"),
        None
    );
    assert!(!state.browser.move_folder(chain[0], Some(chain[2]), 0));
    assert!(!state.browser.move_folder(chain[1], Some(chain[1]), 0));
    let pinned = state
        .browser
        .create_empty_folder(TabSection::Pinned, None, "Pins")
        .unwrap();
    assert!(!state.browser.move_folder(pinned, Some(chain[0]), 0));
    let other = state.browser.create_folder(&tabs[3..], "Other").unwrap();
    // Moving 2..5 (four levels) under Other (level 1) fits; under the chain's own leaf it would not.
    assert!(state.browser.move_folder(chain[1], Some(other), 0));
    assert_eq!(state.browser.folder_depth(chain[4]), 5);
    assert!(state.browser.move_folder(chain[1], None, 0));
    assert_eq!(state.browser.folder_depth(chain[1]), 1);
    assert_eq!(state.browser.tabs().len(), 4);
}

#[test]
fn nested_and_empty_folders_in_both_sections_survive_a_session_round_trip() {
    let (mut state, tabs) = four_tabs();
    state
        .browser
        .move_tab_to(tabs[0], TabSection::Pinned, 0)
        .unwrap();
    state
        .browser
        .create_empty_folder(TabSection::Pinned, None, "Pins")
        .unwrap();
    let outer = state.browser.create_folder(&tabs[2..3], "Outer").unwrap();
    let inner = state
        .browser
        .create_empty_folder(TabSection::Regular, Some(outer), "Inner")
        .unwrap();
    assert!(state.browser.move_folder(inner, Some(outer), 0));
    state.browser.set_folder_collapsed(outer, true);
    let shape = |state: &AppState| {
        let names = |nodes: Vec<Node>| -> Vec<String> {
            nodes
                .into_iter()
                .map(|node| match node {
                    Node::Tab(tab) => state.browser.tab(tab).unwrap().url.clone(),
                    Node::Folder(folder) => {
                        let found = state.browser.folder(folder).unwrap();
                        format!("{}{}", found.name, if found.collapsed { "-" } else { "+" })
                    }
                })
                .collect()
        };
        let folder = |name: &str| {
            state
                .browser
                .folders()
                .iter()
                .find(|folder| folder.name == name)
                .map(|folder| names(folder.children.clone()))
        };
        (
            names(root(state, TabSection::Pinned)),
            names(root(state, TabSection::Regular)),
            folder("Outer"),
            folder("Pins"),
        )
    };
    let session = state.session_snapshot();
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(shape(&restored), shape(&state));

    // Only pinned tabs come back on a fresh start; the empty pinned folder does too.
    let mut pinned_only = AppState::new(None);
    pinned_only.restore_persistent_tabs(&session);
    assert_eq!(shape(&pinned_only).0, shape(&state).0);
    assert!(
        pinned_only
            .browser
            .section_root(TabSection::Regular)
            .is_empty()
    );
}

#[test]
fn cyclic_or_dangling_folder_parents_restore_at_the_root_without_losing_tabs() {
    let (state, tabs) = four_tabs();
    let mut session = state.session_snapshot();
    let folder = |parent, tabs: Vec<usize>| elaris_session::SessionFolder {
        name: "F".into(),
        collapsed: false,
        tabs,
        parent,
        pinned: Some(false),
        slot: None,
        space: None,
        icon: None,
        color: None,
    };
    session.folders = vec![
        folder(Some(0), vec![0]),
        folder(Some(2), vec![1]),
        folder(Some(1), vec![2]),
        folder(Some(99), vec![]),
    ];
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.tabs().len(), tabs.len());
    assert_eq!(restored.browser.folders().len(), 4);
    for folder in restored.browser.folders() {
        assert!(restored.browser.folder_depth(folder.id) <= 2);
    }
}

/// A window with an engine and four loaded pages, the last three in a folder.
fn unload_window() -> (AppState, crate::engine::FakeEngine, [TabId; 4], FolderId) {
    let (mut state, tabs) = four_tabs();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    for tab in tabs {
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    }
    let folder = state.browser.create_folder(&tabs[1..], "Work").unwrap();
    fake.commands.try_iter().count();
    (state, fake, tabs, folder)
}

fn decide(state: &mut AppState, fake: &crate::engine::FakeEngine, tab: TabId, approved: bool) {
    fake.updates
        .send(crate::engine::Update::CloseDecision(tab, approved))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
}

fn unloaded(state: &AppState, tab: TabId) -> bool {
    let tab = state.browser.tab(tab).unwrap();
    tab.asleep || tab.engine.sleep_requested
}

#[test]
fn unload_all_asks_every_page_then_sleeps_the_folder_once_and_closes_it() {
    let (mut state, fake, tabs, folder) = unload_window();
    let inner = state
        .browser
        .create_empty_folder(TabSection::Regular, Some(folder), "Inner")
        .unwrap();
    state.move_tab_into_folder(tabs[3], inner);
    state.browser.tab_mut(tabs[2]).unwrap().asleep = true;
    state.browser.activate_tab(tabs[1]);
    fake.commands.try_iter().count();
    state.unload_folder(folder);
    assert!(
        !unloaded(&state, tabs[1]),
        "nothing sleeps before every page agrees"
    );
    decide(&mut state, &fake, tabs[1], true);
    assert!(!unloaded(&state, tabs[1]));
    decide(&mut state, &fake, tabs[3], true);
    assert!(unloaded(&state, tabs[1]) && unloaded(&state, tabs[3]));
    assert!(!unloaded(&state, tabs[0]));
    assert_eq!(
        state.browser.active_tab().map(|tab| tab.id()),
        Some(tabs[0])
    );
    assert!(state.browser.folder(folder).unwrap().collapsed);
    assert_eq!(state.browser.tabs().len(), 4);
    state.toggle_folder(folder);
    assert!(
        unloaded(&state, tabs[1]),
        "opening the folder wakes nothing"
    );
}

#[test]
fn a_page_that_stays_or_a_changed_folder_cancels_the_whole_unload() {
    let (mut state, fake, tabs, folder) = unload_window();
    state.unload_folder(folder);
    decide(&mut state, &fake, tabs[1], false);
    assert!(tabs[1..].iter().all(|tab| !unloaded(&state, *tab)));
    assert!(!state.browser.folder(folder).unwrap().collapsed);

    state.unload_folder(folder);
    state.move_tab_out_of_folder(tabs[3]);
    decide(&mut state, &fake, tabs[1], true);
    assert!(tabs[1..].iter().all(|tab| !unloaded(&state, *tab)));
}

#[test]
fn unloading_a_folder_that_holds_every_tab_shows_the_blank_page() {
    let (mut state, fake, tabs, folder) = unload_window();
    state.move_tab_into_folder(tabs[0], folder);
    state.browser.activate_tab(tabs[2]);
    state.browser.place_split(tabs[2], 0);
    state.browser.place_split(tabs[3], 1);
    state.unload_folder(folder);
    for tab in [tabs[1], tabs[2], tabs[3], tabs[0]] {
        decide(&mut state, &fake, tab, true);
    }
    assert!(tabs.iter().all(|tab| unloaded(&state, *tab)));
    assert!(state.browser.active_tab().is_none());
    assert_eq!(state.browser.tabs().len(), 4);
    assert!(
        state.browser.splits().any(|split| split.contains(tabs[2])),
        "the split waits parked with its layout"
    );
}

#[test]
fn unloading_moves_off_a_split_that_mixes_folder_and_outside_tabs() {
    let (mut state, fake, tabs, folder) = unload_window();
    let extra = state.browser.open_tab("five.example").unwrap();
    state.browser.tab_mut(extra).unwrap().engine.pending_load = None;
    state.browser.activate_tab(tabs[0]);
    state.browser.place_split(tabs[0], 0);
    state.browser.place_split(tabs[1], 1);
    state.unload_folder(folder);
    for tab in &tabs[1..] {
        decide(&mut state, &fake, *tab, true);
    }
    assert!(!unloaded(&state, tabs[0]), "the outside pane stays awake");
    assert_eq!(
        state.browser.active_tab().map(|tab| tab.id()),
        Some(extra),
        "showing the outside pane would bring back its sleeping neighbour"
    );
}

#[test]
fn duplicating_a_folder_keeps_the_active_tab_and_leaves_copies_unloaded() {
    let (mut state, tabs) = four_tabs();
    let folder = state.browser.create_folder(&tabs[1..3], "Work").unwrap();
    state.browser.activate_tab(tabs[1]);
    state.duplicate_folder(folder, &mut Tx::default());
    let copy = state.browser.folders().last().unwrap().id;
    assert_ne!(copy, folder);
    assert_eq!(
        state.browser.active_tab().map(|tab| tab.id()),
        Some(tabs[1])
    );
    assert!(
        state
            .browser
            .folder_tabs(copy)
            .all(|tab| tab.engine.deferred_load && !tab.engine.opened)
    );
}

#[test]
fn a_folder_moves_to_the_other_section_in_tab_order_but_never_pins_in_a_private_window() {
    let (mut state, tabs) = four_tabs();
    let folder = state.browser.create_folder(&tabs[1..3], "Work").unwrap();
    assert!(
        state
            .browser
            .move_folder_to(folder, TabSection::Pinned, None, 0)
    );
    let order: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(order, [tabs[1], tabs[2], tabs[0], tabs[3]]);
    assert_eq!(
        state.browser.section_tabs(TabSection::Pinned).count(),
        2,
        "the pinned tabs stay together at the front"
    );

    state.browser.private = true;
    let regular = state
        .browser
        .create_empty_folder(TabSection::Regular, None, "Private")
        .unwrap();
    assert!(
        !state
            .browser
            .move_folder_to(regular, TabSection::Pinned, None, 0)
    );
    assert_eq!(
        state.browser.folder(regular).unwrap().section,
        TabSection::Regular
    );
}

#[test]
fn folder_icons_and_colours_survive_moves_copies_and_a_session_round_trip() {
    use elaris_session::folder_style::{FolderColor, FolderIcon};
    let (mut state, tabs) = four_tabs();
    state
        .browser
        .move_tab_to(tabs[0], TabSection::Pinned, 0)
        .unwrap();
    let pins = state
        .browser
        .create_empty_folder(TabSection::Pinned, None, "Pins")
        .unwrap();
    let outer = state.browser.create_folder(&tabs[2..3], "Outer").unwrap();
    let inner = state
        .browser
        .create_empty_folder(TabSection::Regular, Some(outer), "Inner")
        .unwrap();
    let plain = state
        .browser
        .create_empty_folder(TabSection::Regular, None, "Plain")
        .unwrap();
    assert_eq!(state.browser.folder(plain).unwrap().icon, None);
    assert_eq!(state.browser.folder(plain).unwrap().color, None);

    let revision = state.browser.session_revision();
    state.browser.set_folder_icon(pins, Some(FolderIcon::Star));
    state
        .browser
        .set_folder_color(pins, Some(FolderColor::Yellow));
    state.browser.set_folder_icon(outer, Some(FolderIcon::Work));
    state
        .browser
        .set_folder_color(inner, Some(FolderColor::Teal));
    assert_ne!(state.browser.session_revision(), revision);
    let revision = state.browser.session_revision();
    state.browser.set_folder_icon(outer, Some(FolderIcon::Work));
    assert_eq!(
        state.browser.session_revision(),
        revision,
        "setting the same icon saves nothing"
    );

    // A folder keeps its style when it moves, nests, crosses sections or is copied.
    assert!(
        state
            .browser
            .move_folder_to(inner, TabSection::Pinned, Some(pins), 0)
    );
    assert!(
        state
            .browser
            .move_folder_to(inner, TabSection::Regular, None, 0)
    );
    assert!(state.browser.move_folder(inner, Some(outer), 0));
    let (copy, _) = state.browser.duplicate_folder(outer).unwrap();
    let style = |state: &AppState, name: &str| {
        let folders: Vec<_> = state
            .browser
            .folders()
            .iter()
            .filter(|folder| folder.name == name)
            .map(|folder| (folder.section, folder.icon, folder.color))
            .collect();
        folders
    };
    let copied = state.browser.folder(copy).unwrap();
    assert_eq!((copied.icon, copied.color), (Some(FolderIcon::Work), None));
    let expected = |state: &AppState| {
        (
            style(state, "Pins"),
            style(state, "Outer"),
            style(state, "Inner"),
            style(state, "Plain"),
        )
    };
    assert_eq!(
        expected(&state),
        (
            vec![(
                TabSection::Pinned,
                Some(FolderIcon::Star),
                Some(FolderColor::Yellow)
            )],
            vec![(TabSection::Regular, Some(FolderIcon::Work), None); 2],
            vec![(TabSection::Regular, None, Some(FolderColor::Teal)); 2],
            vec![(TabSection::Regular, None, None)],
        )
    );

    // Through the bytes the session file holds, as a restart reads them.
    let restart = |state: &AppState| {
        let bytes = elaris_session::encode(&[state.session_snapshot()], true).unwrap();
        let mut restored = AppState::new(None);
        restored.restore_session(&elaris_session::decode(&bytes).unwrap().unwrap()[0]);
        restored
    };
    assert_eq!(expected(&restart(&state)), expected(&state));

    // Unset is the reset: the defaults come back and stay after a restart.
    state.browser.set_folder_icon(pins, None);
    state.browser.set_folder_color(pins, None);
    assert_eq!(
        style(&restart(&state), "Pins"),
        [(TabSection::Pinned, None, None)]
    );
}
