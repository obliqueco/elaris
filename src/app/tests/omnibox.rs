// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use crate::omnibox::Action;
use elaris_core::address::SearchEngine;
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::Mods;
use std::sync::Arc;

#[test]
fn a_start_argument_searches_with_the_profile_that_will_open_the_tab() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = super::bookmarks::with_a_work_tab(&dir);
    let mut settings = elaris_core::settings::Settings::default();
    settings.set_search_engine(SearchEngine::Brave);
    work.shared().publish_settings(&settings);

    state.open_start_page(Some("home search"), None);
    assert_eq!(
        active_url(&state),
        "https://www.google.com/search?q=home%20search"
    );

    let space = state.browser.active_space();
    state.browser.set_space_profile(space, work.id());
    state.open_start_page(Some("work search"), None);
    assert_eq!(state.browser.active_tab().unwrap().profile(), work.id());
    assert_eq!(
        active_url(&state),
        "https://search.brave.com/search?q=work%20search"
    );
}

#[test]
fn undo_and_redo_edit_the_omnibox_text() {
    use elaris_ui::{Env, Runtime};

    let mut runtime = Runtime::new(
        AppState::new(Some("example.com")),
        crate::ui::view,
        (960.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::New);
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.0);
    let press = |runtime: &mut Runtime<AppState>, key: Key, shift: bool| {
        runtime.key(KeyEvent {
            key,
            mods: Mods {
                cmd: true,
                shift,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
    };
    for ch in ["a", "b", "c"] {
        runtime.key(KeyEvent {
            key: Key::Text(ch.into()),
            mods: Mods::default(),
        });
    }
    runtime.frame(0.0);
    let text = |runtime: &Runtime<AppState>| runtime.state.omnibox.input.text.clone();
    assert_eq!(text(&runtime), "abc");
    press(&mut runtime, Key::Command('z'), false);
    assert_eq!(text(&runtime), "");
    press(&mut runtime, Key::Command('z'), true);
    assert_eq!(text(&runtime), "abc");
    press(&mut runtime, Key::Command('z'), false);
    // Command-Y redoes on macOS; elsewhere Control-Y does, in Rune's own text field.
    press(&mut runtime, Key::Command('y'), false);
    assert_eq!(text(&runtime), "abc");
    assert!(runtime.state.omnibox.open);
}

#[test]
fn tabs_of_another_profile_are_never_suggested() {
    let mut state = AppState::new(None);
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let work = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(work);
    let secret = state
        .browser
        .open_tab("https://dashboard.example/")
        .unwrap();
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Board", "https://dashboard.example/", 0)
        .unwrap();
    let home = state.browser.spaces().first();
    state.browser.focus_space(home);
    // A page of the other profile that sits in this space stays out too.
    let beside = state
        .browser
        .restore_tab_into(
            "https://board.example/",
            "",
            false,
            crate::tab::TabSection::Regular,
            home,
            other,
        )
        .unwrap();
    let own = state.browser.open_tab("https://own.example/").unwrap();
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Own board", "https://own.example/", 1)
        .unwrap();
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.replace_text("board");
    for scope in [omnibox::Scope::All, omnibox::Scope::Bookmarks] {
        state.omnibox.set_scope(scope);
        assert!(
            state.suggestions().iter().all(|suggestion| !matches!(
                suggestion.action,
                Action::SwitchTab(tab) if tab == secret || tab == beside
            )),
            "{:?}",
            state.suggestions()
        );
    }
    assert!(
        state
            .suggestions()
            .iter()
            .any(|suggestion| suggestion.action == Action::SwitchTab(own))
    );
}

/// Whether the omnibox offers `url`, once its history search has finished.
fn offers(state: &mut AppState, storage: &Storage, typed: &str, url: &str) -> bool {
    state.omnibox.input.replace_text(typed);
    state.request_history_search();
    storage.flush_on_close().unwrap();
    state.suggestions().iter().any(
        |suggestion| matches!(&suggestion.action, Action::VisitRecent(offered) if offered == url),
    )
}

#[test]
fn editing_a_page_of_another_profile_uses_that_profiles_history_and_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = super::bookmarks::with_a_work_tab(&dir);
    let home = Arc::clone(state._profile.as_ref().unwrap().storage());
    state.storage = Some(Arc::clone(&home));
    for (storage, url) in [
        (&home, "https://home-report.example/"),
        (work.storage(), "https://work-report.example/"),
    ] {
        storage.history().record_visit(url, "Report").unwrap();
        storage.flush_on_close().unwrap();
    }
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Plan", "https://home-plan.example/", 0)
        .unwrap();
    work.shared()
        .bookmarks(true)
        .lock()
        .add_link(BookmarkId::BAR, "Plan", "https://work-plan.example/", 0)
        .unwrap();

    // The same text in either mode, so only the profile tells the cached suggestions apart.
    for (mode, storage, own, other) in [
        (omnibox::Mode::Current, work.storage(), "work", "home"),
        (omnibox::Mode::New, &home, "home", "work"),
        (omnibox::Mode::Current, work.storage(), "work", "home"),
    ] {
        state.open_omnibox(mode);
        for page in ["report", "plan"] {
            let url = |profile| format!("https://{profile}-{page}.example/");
            assert!(offers(&mut state, storage, page, &url(own)), "{own} {page}");
            assert!(
                !offers(&mut state, storage, page, &url(other)),
                "{other} {page}"
            );
        }
    }
}

#[test]
fn editing_a_page_of_another_profile_searches_with_that_profiles_engines() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = super::bookmarks::with_a_work_tab(&dir);
    // Both profiles' own engine is the first in its list, so an index alone would mix them up.
    let mut settings = elaris_core::settings::Settings::default();
    settings
        .add_custom_search_engine("Work Wiki", "https://wiki.work.example/?q=%s", "ww")
        .unwrap();
    settings.search_engine = SearchEngine::Custom(0);
    work.shared().publish_settings(&settings);
    state
        .settings
        .add_custom_search_engine("Home Wiki", "https://wiki.home.example/?q=%s", "hw")
        .unwrap();
    state.settings.search_engine = SearchEngine::Custom(0);
    let space = state.browser.active_space();

    state.open_omnibox(omnibox::Mode::New);
    assert_eq!(state.omnibox_engine_name(), "Home Wiki");

    // The window's keyword is only text here, and the owner's enters its engine.
    state.open_omnibox(omnibox::Mode::Current);
    assert_eq!(state.omnibox_engine_name(), "Work Wiki");
    for (typed, scope) in [
        ("hw ", omnibox::Scope::All),
        ("ww ", omnibox::Scope::Engine),
    ] {
        state.open_omnibox(omnibox::Mode::Current);
        state.omnibox.input.insert("");
        state.omnibox_edited();
        state.omnibox.input.insert(typed);
        state.omnibox_edited();
        assert_eq!(state.omnibox.scope, scope, "{typed}");
    }

    state.open_omnibox(omnibox::Mode::Current);
    state.omnibox.input.replace_text("two words");
    state.submit_omnibox();
    assert_eq!(state.address_error, None);
    assert!(active_url(&state).starts_with("https://wiki.work.example/"));
    let active = state.browser.active_tab().unwrap();
    assert_eq!((active.id(), active.profile()), (tab, work.id()));

    // A new tab is the space's, whichever page is on screen.
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.replace_text("two words");
    state.submit_omnibox();
    assert!(active_url(&state).starts_with("https://wiki.home.example/"));
    let active = state.browser.active_tab().unwrap();
    assert_eq!(active.profile(), state.browser.space_profile(space));
}

#[test]
fn a_page_beside_another_profiles_pinned_tab_stays_in_that_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = super::bookmarks::with_a_work_tab(&dir);
    state
        .browser
        .move_tab_to(tab, crate::tab::TabSection::Pinned, 0)
        .unwrap();
    state.settings.pinned_other_sites_in_new_tab = true;
    state.open_omnibox(omnibox::Mode::Current);
    state
        .omnibox
        .input
        .replace_text("https://elsewhere.example/");
    state.submit_omnibox();
    assert_eq!(active_url(&state), "https://elsewhere.example/");
    let active = state.browser.active_tab().unwrap();
    assert_ne!(active.id(), tab);
    assert_eq!(active.profile(), work.id());
}

#[test]
fn an_unopened_profiles_page_is_offered_nothing_of_the_windows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = super::bookmarks::with_a_work_tab(&dir);
    let home = Arc::clone(state._profile.as_ref().unwrap().storage());
    state.storage = Some(Arc::clone(&home));
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Plan", "https://home-plan.example/", 0)
        .unwrap();
    home.history()
        .record_visit("https://home-report.example/", "Report")
        .unwrap();
    home.flush_on_close().unwrap();
    state.represented.remove(&work.id());
    state.open_omnibox(omnibox::Mode::Current);
    for page in ["report", "plan"] {
        let url = format!("https://home-{page}.example/");
        assert!(!offers(&mut state, &home, page, &url), "{page}");
    }
}

#[test]
fn switching_profiles_from_a_new_tab_keeps_its_query_in_its_own_history_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = super::bookmarks::with_a_work_tab(&dir);
    let home = Arc::clone(state._profile.as_ref().unwrap().storage());
    state.storage = Some(Arc::clone(&home));
    let home_tab = state
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.profile() == state.window_profile())
        .unwrap()
        .id();
    state.activate(home_tab);
    let mut tx = Tx::default();
    crate::app::lifecycle::new_tab_as(&mut state, Some(work.id().into()), &mut tx);
    assert!(state.omnibox.open);
    let query = "work-only query";
    state.omnibox.input.replace_text(query);
    crate::app::omnibox_input_change(&mut state, &mut tx);

    crate::ui::tab_switcher::cycle(&mut state, false, true, &mut tx);
    crate::ui::tab_switcher::commit(&mut state, &mut tx);
    assert_eq!(state.browser.active_tab().unwrap().id(), home_tab);
    work.storage().flush_on_close().unwrap();
    home.flush_on_close().unwrap();
    assert!(work.storage().history().has_search(query));
    assert!(!home.history().has_search(query));
}

#[test]
fn an_omnibox_that_changes_profile_drops_what_it_completed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, _work) = super::bookmarks::with_a_work_tab(&dir);
    state.open_omnibox(omnibox::Mode::Current);
    state.omnibox.input.insert("");
    state.omnibox_edited();
    state.omnibox.input.insert("wor");
    state.omnibox_edited();
    assert_eq!(state.omnibox.input.text, "work.example/");
    let home = state
        .browser
        .tabs()
        .iter()
        .map(crate::tab::Tab::id)
        .find(|id| *id != tab)
        .unwrap();
    state.browser.activate_tab(home);
    // As on a frame that finds the page on screen changed under the open omnibox.
    state.omnibox_tab = Some(home);
    state.sync_omnibox_tab();
    assert_eq!(state.omnibox.input.text, "wor");
    assert!(state.omnibox.site().is_none());
}

#[test]
#[ignore = "manual history suggestion timing, run alone with --nocapture"]
fn history_suggestion_latency_100k() {
    let root = tempfile::tempdir().unwrap();
    let storage = Arc::new(Storage::open(storage::Paths::for_profile_root(root.path())).unwrap());
    let mut state = AppState::new(None);
    state.storage = Some(storage.clone());
    let visits = (0..100_000)
        .map(|i| {
            let chapter = if i % 10 == 0 { "Capítulo" } else { "Chapter" };
            (
                format!("https://docs{}.example/guide/article-{i:05}", i % 137),
                format!("Developer-reference-manual {chapter} {i}"),
                1_700_000_000_000_000 + i * 1_000_000,
                1 + i % 13,
            )
        })
        .collect();
    assert_eq!(storage.history().import(visits).unwrap(), 100_000);
    state.open_omnibox(omnibox::Mode::New);

    let mut times = [Vec::new(), Vec::new(), Vec::new()];
    for i in 0..21 {
        let queries = [
            format!("absent-{i:02}"),
            format!("article-{i:05}"),
            "developer-reference-manual"[..i + 1].to_owned(),
        ];
        for (case, query) in queries.iter().enumerate() {
            state.omnibox.input.replace_text(query.as_str());
            assert!(!storage.history().has_search(query));
            let start = std::time::Instant::now();
            state.request_history_search();
            storage.flush_on_close().unwrap();
            state.poll_omnibox_history();
            let suggestions = state.suggestions();
            times[case].push(start.elapsed());
            assert!(storage.history().has_search(query));
            assert_eq!(
                storage.history().search(query, 100).len(),
                [0, 1, 100][case]
            );
            assert_eq!(
                suggestions
                    .iter()
                    .any(|s| matches!(s.action, Action::VisitRecent(_))),
                case != 0
            );
        }
    }
    for (name, mut samples) in ["miss", "rare", "common"].into_iter().zip(times) {
        samples.sort();
        eprintln!("{name} median={:?}", samples[samples.len() / 2]);
    }
}
