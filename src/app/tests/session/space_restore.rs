// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn spaces_their_tabs_and_folders_survive_a_restart() {
    let mut state = AppState::new(Some("home.example"));
    let work = state
        .browser
        .create_space(
            "Work",
            Some("blue".into()),
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state.browser.focus_space(work);
    let a = state.browser.open_tab("a.example").unwrap();
    let b = state.browser.open_tab("b.example").unwrap();
    state.browser.create_folder(&[a, b], "Pair").unwrap();
    let session = state.session_snapshot();
    let bytes = elaris_session::encode(&[session], true).unwrap();
    let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);

    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    let browser = &restored.browser;
    assert_eq!(browser.spaces().len(), 2);
    assert_eq!(browser.active_space(), work);
    assert_eq!(browser.shown_tabs().len(), 2);
    assert_eq!(browser.folders().len(), 1);
    assert_eq!(browser.tabs().len(), 3);
    let mut restored = restored;
    restored
        .browser
        .focus_space(restored.browser.spaces().first());
    assert_eq!(restored.browser.shown_tabs().len(), 1);
    assert!(
        restored.browser.shown_tabs()[0]
            .url
            .contains("home.example")
    );
}

#[test]
fn a_session_without_spaces_restores_into_the_first() {
    let legacy =
        br#"{"version":5,"tabs":[{"url":"https://home.example/","title":""}],"active_tab":0}"#;
    let session = elaris_session::decode(legacy).unwrap().unwrap().remove(0);
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.spaces().len(), 1);
    let shown = restored.browser.shown_tabs();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].url, "https://home.example/");
}

#[test]
fn a_spaces_search_engine_survives_a_restart() {
    let mut state = AppState::new(Some("home.example"));
    let id = state
        .browser
        .create_space(
            "Reading",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state
        .browser
        .set_space_search_engine(id, Some("brave".into()));
    let session = state.session_snapshot();

    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    let space = restored.browser.spaces().get(id).unwrap();
    assert_eq!(space.search_engine.as_deref(), Some("brave"));
}

#[test]
fn launching_the_same_link_twice_keeps_one_window_of_it() {
    use crate::app::window_sessions::kept_beside;
    // Each launch opens the link and keeps the saved windows; quitting saves them all. The page
    // redirects, so the saved tab no longer shows the link.
    let launch = |saved: Vec<Session>| {
        let window = AppState::new(Some("https://example.com/link"));
        let mut opened = window.session_snapshot();
        let mut next = kept_beside(saved, &opened);
        std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut opened.tabs)[0]).url =
            "https://example.com/landing".into();
        next.push(opened);
        next
    };
    let mut manual = AppState::new(None);
    let tab = manual.browser.open_tab("https://example.com/link").unwrap();
    manual.browser.rename_tab(tab, "Mine");
    let earlier = manual.session_snapshot();
    assert_eq!(earlier.launched, None);
    let first = launch(vec![earlier]);
    let second = launch(first.clone());
    assert_eq!(first.len(), 2);
    assert_eq!(
        second.len(),
        2,
        "the second launch replaces the first one's window"
    );
    assert_eq!(second[0].launched, None, "the manual window stays");

    let mut touched = AppState::new(Some("https://example.com/link"));
    touched
        .browser
        .open_tab("https://example.com/other")
        .unwrap();
    assert_eq!(touched.session_snapshot().launched, None);
}

#[test]
fn a_launch_window_the_user_changed_is_never_replaced() {
    let link = "https://example.com/link";
    let launched = |window: &AppState| window.session_snapshot().launched;
    let fresh = AppState::new(Some(link));
    assert_eq!(launched(&fresh).as_deref(), Some(link));

    let mut renamed = AppState::new(Some(link));
    let tab = renamed.browser.active_tab().unwrap().id();
    renamed.browser.rename_tab(tab, "Mine");
    assert_eq!(launched(&renamed), None);

    let mut pinned = AppState::new(Some(link));
    let tab = pinned.browser.active_tab().unwrap().id();
    pinned
        .browser
        .place_tab(tab, TabSection::Pinned, 0, None)
        .unwrap();
    assert_eq!(launched(&pinned), None);

    // A link followed inside the page changes the address as a redirect does, but leaves a page
    // to go back to.
    let mut followed = AppState::new(Some(link));
    let tab = followed.browser.active_tab().unwrap().id();
    followed.browser.tab_mut(tab).unwrap().can_go_back = true;
    assert_eq!(launched(&followed), None);

    // A second tab, even one closed again, makes the window the user's for good.
    let mut grown = AppState::new(Some(link));
    let extra = grown.browser.open_tab("https://example.com/other").unwrap();
    grown.persist_session();
    grown.browser.close_tab(extra);
    assert_eq!(launched(&grown), None);
}

/// Saves `window` as quitting would, launches `link` again and returns the saved windows that
/// launch keeps.
fn relaunch_keeps(window: &AppState, link: &str) -> Vec<Session> {
    let saved = window.session_snapshot();
    let again = AppState::new(Some(link));
    crate::app::window_sessions::kept_beside(vec![saved], &again.session_snapshot())
}

#[test]
fn a_page_entered_before_the_launch_page_loads_keeps_its_window() {
    let link = "https://example.com/link";
    let mut window = AppState::new(Some(link));
    let tab = window.browser.active_tab().unwrap().id();
    assert!(
        window
            .browser
            .tab(tab)
            .unwrap()
            .engine
            .pending_load
            .is_some()
    );
    window
        .browser
        .navigate(tab, "https://example.com/mine")
        .unwrap();
    assert!(!window.browser.tab(tab).unwrap().can_go_back);
    assert_eq!(window.session_snapshot().launched, None);
    let kept = relaunch_keeps(&window, link);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].tabs[0].url, "https://example.com/mine");
}

#[test]
fn a_launch_window_whose_space_got_another_profile_is_kept() {
    let link = "https://example.com/link";
    let mut state = AppState::new(Some(link));
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let space = state.browser.active_space();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1080.0, 720.0),
        elaris_ui::Env::default(),
    );
    window.update(|state, tx| state.open_space_editor(Some(space), tx));
    window.update(|state, _| state.pick_space_profile(Some(other)));
    window.update(|state, tx| state.save_space_editor(tx));
    window.update(|state, tx| state.answer_space_reload(true, tx));
    assert_eq!(window.state.browser.space_profile(space), other);
    assert_eq!(window.state.session_snapshot().launched, None);
    let kept = relaunch_keeps(&window.state, link);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].spaces[0].profile, Some(other.raw()));
    assert_eq!(kept[0].tab_owners(), [other.raw()]);
}

#[test]
fn a_launch_page_that_redirects_is_still_replaced() {
    let link = "https://example.com/link";
    let mut window = AppState::new(Some(link));
    let tab = window.browser.active_tab().unwrap().id();
    let page = window.browser.tab_mut(tab).unwrap();
    page.update(crate::engine::TabUpdate::Navigation(
        "https://example.com/landing".into(),
    ));
    page.update(crate::engine::TabUpdate::Title("Landing".into()));
    page.update(crate::engine::TabUpdate::Loading(false));
    assert_eq!(window.session_snapshot().launched.as_deref(), Some(link));
    assert!(relaunch_keeps(&window, link).is_empty());
}

#[test]
fn a_replacement_after_the_launch_load_keeps_the_destination() {
    use crate::engine::TabUpdate;
    let link = "https://example.com/link";
    let mut window = AppState::new(Some(link));
    let id = window.browser.active_tab().unwrap().id();
    let page = window.browser.tab_mut(id).unwrap();
    page.update(TabUpdate::NavigationCommitted(link.into()));
    page.update(TabUpdate::Loading(false));
    page.update(TabUpdate::Loading(true));
    page.update(TabUpdate::NavigationCommitted(
        "https://example.com/document".into(),
    ));
    assert!(!page.can_go_back);
    assert_eq!(relaunch_keeps(&window, link).len(), 1);
    window
        .browser
        .tab_mut(id)
        .unwrap()
        .update(TabUpdate::Navigation(link.into()));
    assert_eq!(window.session_snapshot().launched, None);
}

#[test]
fn clearing_history_drops_the_link_a_window_was_launched_with() {
    let window = AppState::new(Some("https://example.com/link?secret=1"));
    let mut session = window.session_snapshot();
    assert!(session.launched.is_some());
    session.retain_tabs(|_, _| false);
    assert_eq!(session.launched, None);

    // A page reached after the clear keeps the window but not the cleared link.
    let mut window = window;
    window
        .session_shared()
        .history_cleared
        .write()
        .unwrap()
        .insert(
            elaris_core::context::ProfileId::DEFAULT.raw(),
            std::time::Instant::now(),
        );
    let tab = window.browser.active_tab().unwrap().id();
    window.browser.tab_mut(tab).unwrap().navigated_at = std::time::Instant::now();
    let session = window.session_snapshot();
    assert_eq!(session.tabs.len(), 1);
    assert_eq!(session.launched, None);
}

#[test]
fn favourites_come_back_in_their_spaces_whether_or_not_they_are_separate() {
    let mut state = AppState::new(Some("home.example"));
    let home = state.browser.active_space();
    let default = elaris_core::context::ProfileId::DEFAULT;
    let work = state
        .browser
        .create_space("Work", None, None, default)
        .unwrap();
    state.browser.set_separate_favourites(true);
    for (space, url) in [(home, "a.example"), (work, "b.example")] {
        state.browser.focus_space(space);
        let tab = state.browser.open_tab(url).unwrap();
        state
            .browser
            .move_tab_to(tab, TabSection::Favourite, 0)
            .unwrap();
    }
    for separate in [true, false] {
        state.browser.set_separate_favourites(separate);
        let json = serde_json::to_string(&state.session_snapshot()).unwrap();
        let mut restored = AppState::new(None);
        restored.browser.set_separate_favourites(separate);
        restored.restore_session(&serde_json::from_str(&json).unwrap());
        let shown = restored.browser.section_tabs(TabSection::Favourite);
        assert_eq!(shown.count(), if separate { 1 } else { 2 });

        restored.browser.set_separate_favourites(true);
        for (space, url) in [(home, "https://a.example"), (work, "https://b.example")] {
            restored.browser.focus_space(space);
            let shown: Vec<_> = restored
                .browser
                .section_tabs(TabSection::Favourite)
                .map(|tab| tab.url.as_str())
                .collect();
            assert_eq!(shown, [url]);
        }
    }
}

/// Two profiles, each with a favourite of its own.
#[test]
fn hidden_favourites_survive_a_restart_and_come_back_with_their_profile() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let default = elaris_core::context::ProfileId::DEFAULT;
    let shown = |state: &AppState| -> Vec<String> {
        state
            .browser
            .section_tabs(TabSection::Favourite)
            .map(|tab| tab.url.clone())
            .collect()
    };
    for separate in [true, false] {
        let mut state = AppState::new(None);
        let mut tx = Tx::default();
        let home = state.browser.active_space();
        state.browser.set_separate_favourites(separate);
        state.represent_profile(work.raw()).unwrap();
        let office = state
            .browser
            .create_space("Office", None, None, work)
            .unwrap();
        for (space, url) in [(home, "ours.example"), (office, "theirs.example")] {
            state.switch_space(space, &mut tx);
            state.follow_space_profile();
            let tab = state.browser.open_tab(url).unwrap();
            state
                .browser
                .move_tab_to(tab, TabSection::Favourite, 0)
                .unwrap();
        }
        assert_eq!(shown(&state), ["https://theirs.example"]);

        let bytes = elaris_session::encode(&[state.session_snapshot()], true).unwrap();
        let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);
        let mut restored = AppState::new(None);
        restored.browser.set_separate_favourites(separate);
        restored.restore_session(&session);
        restored.follow_space_profile();
        assert_eq!(restored.browser.space_profile(home), default);
        assert_eq!(restored.browser.active_profile(), work);
        assert_eq!(shown(&restored), ["https://theirs.example"]);
        assert!(
            restored
                .browser
                .active_tab()
                .is_none_or(|tab| tab.profile() == work)
        );

        for (space, url) in [
            (home, "https://ours.example"),
            (office, "https://theirs.example"),
        ] {
            restored.switch_space(space, &mut tx);
            restored.follow_space_profile();
            assert_eq!(shown(&restored), [url]);
        }
        crate::app::unregister_window(restored.window_id);
        crate::app::unregister_window(state.window_id);
    }
}

#[test]
fn a_restored_split_waits_parked_while_it_holds_a_hidden_favourite() {
    let mut state = AppState::new(Some("home.example"));
    let default = elaris_core::context::ProfileId::DEFAULT;
    let work = state
        .browser
        .create_space("Work", None, None, default)
        .unwrap();
    let favourite = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    // It is kept in the first space, then shared with the second.
    state.browser.set_separate_favourites(true);
    state.browser.set_separate_favourites(false);
    state.browser.focus_space(work);
    let own = state.browser.open_tab("work.example").unwrap();
    state.browser.split = crate::browser::split::Split::of(&[own, favourite], 0.5);
    state.activate(own);

    let session = state.session_snapshot();
    let mut restored = AppState::new(None);
    restored.browser.set_separate_favourites(true);
    restored.restore_session(&session);
    assert!(restored.browser.split.is_none());
    assert_eq!(restored.browser.parked_splits.len(), 1);
    assert_eq!(
        restored.browser.active_tab().unwrap().url,
        "https://work.example"
    );
}

#[test]
fn settings_kept_as_a_favourite_in_each_space_all_come_back() {
    const SETTINGS: &str = "elaris://settings";
    let session = |state: &AppState| {
        let json = serde_json::to_string(&state.session_snapshot()).unwrap();
        serde_json::from_str::<Session>(&json).unwrap()
    };
    let mut state = AppState::new(None);
    let home = state.browser.active_space();
    let default = elaris_core::context::ProfileId::DEFAULT;
    let second = state
        .browser
        .create_space("Second", None, None, default)
        .unwrap();
    state.browser.set_separate_favourites(true);
    // The later of these comes first in the list.
    for space in [second, home] {
        state.browser.focus_space(space);
        let tab = state.browser.open_tab(SETTINGS).unwrap();
        state
            .browser
            .move_tab_to(tab, TabSection::Favourite, 0)
            .unwrap();
    }
    let saved = session(&state);
    assert_eq!(saved.tabs.len(), 2);
    let restore = |saved: &Session, separate: bool| {
        let mut restored = AppState::new(None);
        restored.browser.set_separate_favourites(separate);
        restored.restore_session(saved);
        restored
    };
    let mut restored = restore(&saved, true);
    for space in [home, second] {
        restored.browser.focus_space(space);
        let shown = restored.browser.section_tabs(TabSection::Favourite);
        assert_eq!(shown.count(), 1, "{space:?}");
    }
    assert_eq!(session(&restored).tabs.len(), 2);

    // Two that would show together are still one page.
    assert_eq!(restore(&saved, false).browser.tabs().len(), 1);
    let mut same_space = saved;
    same_space.set_favourite_spaces(|_| Some(home));
    assert_eq!(restore(&same_space, true).browser.tabs().len(), 1);
}
