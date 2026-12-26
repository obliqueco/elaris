// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;

#[test]
#[ignore = "ui_only timing probe, run with --nocapture"]
fn session_restore_timings() {
    for count in [100, 1_000, 5_000] {
        let mut session = Session::new(
            (0..count)
                .map(|i| SessionTab {
                    url: format!("https://example.com/{i}"),
                    title: format!("Tab {i}"),
                    custom_title: None,
                    pinned_page: None,
                    favicon: None,
                })
                .collect(),
            0,
        );
        let mut spaces = elaris_session::spaces::Spaces::default();
        for split in [false, true] {
            if split {
                let second = spaces.create("Work", None, None, 1).unwrap();
                session.set_spaces(
                    &spaces,
                    spaces.first(),
                    |i| {
                        Some(if i < count / 2 {
                            spaces.first()
                        } else {
                            second
                        })
                    },
                    |_| 1,
                );
            }
            let mut samples = Vec::new();
            for _ in 0..11 {
                let mut state = AppState::new(None);
                let start = std::time::Instant::now();
                state.restore_session(&session);
                samples.push(start.elapsed());
                assert_eq!(state.browser.tabs().len(), count);
                assert_eq!(state.session_snapshot().spaces, session.spaces);
            }
            samples.sort_unstable();
            eprintln!(
                "{count} tabs, {} spaces median {:?}",
                spaces.len(),
                samples[5]
            );
        }
    }
}

#[test]
fn restore_keeps_saved_indices_across_skipped_tabs_and_space_reordering() {
    let mut session = Session::new(
        [
            "https://first.example/",
            "elaris://settings",
            "elaris://settings",
            "https://work.example/",
            "https://favourite.example/",
            "https://active.example/",
            "https://last.example/",
        ]
        .map(|url| SessionTab {
            url: url.into(),
            title: String::new(),
            custom_title: None,
            pinned_page: None,
            favicon: None,
        })
        .into(),
        5,
    );
    session.pinned = vec![0, 3];
    session.favourites = vec![4];
    let mut spaces = elaris_session::spaces::Spaces::default();
    let work = spaces.create("Work", None, None, 1).unwrap();
    session.set_spaces(
        &spaces,
        work,
        |index| match index {
            0..=2 => Some(spaces.first()),
            4 => None,
            _ => Some(work),
        },
        |_| 1,
    );
    // A duplicate assignment keeps the first space. A stale index is ignored.
    session.spaces[1].tabs.extend([0, 99]);

    let mut state = AppState::new(None);
    state.restore_session(&session);
    let saved = state.session_snapshot();
    let urls = saved
        .tabs
        .iter()
        .map(|tab| tab.url.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        urls,
        [
            "https://favourite.example/",
            "https://work.example/",
            "https://active.example/",
            "https://last.example/",
            "https://first.example/",
            "elaris://settings",
        ]
    );
    assert_eq!(saved.active_tab, 2);
    assert_eq!(saved.spaces[0].tabs, [4, 5]);
    assert_eq!(saved.spaces[1].tabs, [1, 2, 3]);

    let mut blank = AppState::new(None);
    blank.restore_persistent_tabs(&session);
    let saved = blank.session_snapshot();
    assert!(saved.blank);
    assert_eq!(saved.favourites, [0]);
    assert_eq!(saved.pinned, [1, 2]);
    assert_eq!(saved.spaces[0].tabs, [2]);
    assert_eq!(saved.spaces[1].tabs, [1]);
    assert_eq!(saved.tabs[1].url, "https://work.example/");
}

#[test]
fn session_snapshots_share_unchanged_tabs_without_mutating_queued_saves() {
    let mut state = AppState::new(Some("https://first.example/"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("https://second.example/").unwrap();
    let saved = state.session_snapshot();
    let queued = saved.clone();
    assert!(Arc::ptr_eq(&saved.tabs, &queued.tabs));
    state.last_saved_session = Some(saved.clone());

    state.browser.tab_mut(first).unwrap().title = "Changed".into();
    let updated = state.session_snapshot();
    assert!(!Arc::ptr_eq(&saved.tabs[0], &updated.tabs[0]));
    assert!(Arc::ptr_eq(&saved.tabs[1], &updated.tabs[1]));
    assert_ne!(queued.tabs[0].title, "Changed");
    assert_eq!(updated.tabs[0].title, "Changed");

    state.last_saved_session = Some(updated.clone());
    state.browser.activate_tab(second);
    let selected = state.session_snapshot();
    assert_ne!(selected.active_tab, updated.active_tab);
    for (previous, current) in updated.tabs.iter().zip(selected.tabs.iter()) {
        assert!(Arc::ptr_eq(previous, current));
    }
}

#[test]
fn restored_sessions_keep_internal_pages_in_their_tab_positions() {
    let mut state = AppState::new(None);
    let session = Session::new(
        vec![
            SessionTab {
                url: "https://one.example/".into(),
                title: "One".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
            SessionTab {
                url: "elaris://settings".into(),
                title: "Settings".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
            SessionTab {
                url: "https://three.example/".into(),
                title: "Three".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
        ],
        1,
    );
    state.restore_session(&session);
    assert_eq!(state.browser.tabs().len(), 3);
    assert_eq!(state.browser.active_tab().unwrap().url, "elaris://settings");
    assert!(state.browser.active_tab().unwrap().is_internal());
    assert!(state.browser.tabs()[0].engine.deferred_load);
    assert!(state.browser.tabs()[2].engine.deferred_load);
}

#[test]
fn session_restoration_keeps_tab_order_and_active_tab() {
    let mut state = AppState::new(None);
    let session = Session::new(
        vec![
            SessionTab {
                url: "https://one.example/".into(),
                title: "One".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
            SessionTab {
                url: "https://two.example/".into(),
                title: "Two".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
            SessionTab {
                url: "https://three.example/".into(),
                title: "Three".into(),
                custom_title: None,
                pinned_page: None,
                favicon: None,
            },
        ],
        1,
    );

    state.restore_session(&session);

    let tabs = state.browser.tabs();
    assert_eq!(tabs.len(), 3);
    assert_eq!(tabs[0].url, "https://one.example/");
    assert_eq!(tabs[1].url, "https://two.example/");
    assert_eq!(tabs[2].url, "https://three.example/");
    assert_eq!(
        state.browser.active_tab().unwrap().url,
        "https://two.example/"
    );
    assert_eq!(
        state.browser.recent_tabs(),
        [tabs[1].id(), tabs[0].id(), tabs[2].id()]
    );
    state.browser.activate_tab(tabs[1].id());
    let tabs = state.browser.tabs();
    assert_eq!(
        state.browser.recent_tabs(),
        [tabs[1].id(), tabs[0].id(), tabs[2].id()]
    );
    assert!(tabs[0].engine.deferred_load);
    assert!(!tabs[1].engine.deferred_load);
    assert!(tabs[2].engine.deferred_load);
}

#[test]
fn restoring_an_empty_session_does_not_create_a_blank_tab() {
    let mut state = AppState::new(None);
    state.restore_session(&Session::new(Vec::new(), 0));
    assert!(state.browser.tabs().is_empty());
    assert!(!state.omnibox.open);
}

#[test]
fn a_window_with_no_active_tab_snapshots_and_restores_blank() {
    let mut state = AppState::new(Some("one.example"));
    state.browser.open_tab("two.example").unwrap();
    state.browser.show_no_tab();
    let session = state.session_snapshot();
    assert!(session.blank);
    assert_eq!(session.tabs.len(), 2);
    assert!(
        serde_json::to_string(&session)
            .unwrap()
            .contains("\"blank\":true"),
        "blank is written only when the window shows no tab"
    );

    let shown = AppState::new(Some("one.example")).session_snapshot();
    assert!(!shown.blank);
    assert!(
        !serde_json::to_string(&shown).unwrap().contains("blank"),
        "a shown window writes no blank flag"
    );

    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.tabs().len(), 2);
    assert!(restored.browser.active_tab().is_none());
    assert!(
        restored
            .browser
            .tabs()
            .iter()
            .all(|tab| tab.engine.deferred_load),
        "a blank window restores every tab deferred"
    );
    assert_eq!(restored.session_snapshot(), session);
}

#[test]
fn unsent_omnibox_text_is_not_part_of_the_session() {
    let mut state = AppState::new(None);
    state.open_omnibox(omnibox::Mode::New);
    state
        .omnibox
        .input
        .replace_text("typed but not submitted".to_owned());
    assert!(state.session_snapshot().tabs.is_empty());
}

#[test]
fn session_snapshot_keeps_order_and_active_index() {
    let mut state = AppState::new(Some("one.example"));
    state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    state.activate(third);

    let session = state.session_snapshot();

    assert_eq!(session.tabs[0].url, "https://one.example");
    assert_eq!(session.tabs[1].url, "https://two.example");
    assert_eq!(session.tabs[2].url, "https://three.example");
    assert_eq!(session.active_tab, 2);
}

#[test]
fn a_committed_reorder_is_saved_in_order_without_changing_the_active_tab() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    state.activate(second);

    state
        .commit_tab_move(first, TabSection::Regular, 2)
        .unwrap();

    assert_eq!(
        state.browser.tabs().iter().map(Tab::id).collect::<Vec<_>>(),
        [second, third, first]
    );
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(second));
    let session = state.session_snapshot();
    assert_eq!(
        session
            .tabs
            .iter()
            .map(|tab| tab.url.as_str())
            .collect::<Vec<_>>(),
        [
            "https://two.example",
            "https://three.example",
            "https://one.example"
        ]
    );
    assert_eq!(session.active_tab, 0);
}
