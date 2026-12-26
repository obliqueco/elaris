// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::AppState;
use crate::browser::Polled;
use crate::engine::{Command, Engine, TabUpdate, ViewCommand};
use crate::toast::Toasts;

#[test]
fn an_address_that_redirects_can_complete_after_one_use() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::storage::Paths::for_profile_root(root.path());
    let mut state = AppState::new(None);
    state.storage = Some(std::sync::Arc::new(
        crate::storage::Storage::open(paths).unwrap(),
    ));
    state
        .navigate_destination("https://ladybird.org/", None)
        .unwrap();
    let id = state.browser.active_tab().unwrap().id();
    let tab = state.browser.tab_mut(id).unwrap();
    let owner = tab.profile();
    tab.engine.pending_load = None;
    let landed = "https://www.example.org/docs".to_owned();
    tab.update(TabUpdate::NavigationCommitted(landed.clone()));
    let mut polled = Polled::default();
    polled.committed.push((id, owner, landed, String::new()));
    state.poll_omnibox_navigation(&polled, &mut Tx::default());
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert("lady");
    state.omnibox_edited();
    assert_eq!(state.omnibox.input.text, "ladybird.org/");
}

#[test]
fn a_resolved_device_is_offered_after_the_search_and_only_opens_on_request() {
    let mut state = AppState::new(None);
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert("dev-box");
    state.omnibox_edited();
    let mut tx = Tx::default();
    state.choose_suggestion(state.suggestions()[0].clone(), &mut tx);
    let id = state.browser.active_tab().unwrap().id();
    assert!(!fake.commands.try_iter().any(|command| matches!(
        command,
        Command::View(_, ViewCommand::CheckSearchHost { .. })
    )));

    let tab = state.browser.tab_mut(id).unwrap();
    let owner = tab.profile();
    tab.engine.pending_load = None;
    let search = tab.url.clone();
    tab.update(TabUpdate::NavigationCommitted(search.clone()));
    let mut polled = Polled::default();
    polled
        .committed
        .push((id, owner, search.clone(), String::new()));
    state.poll_omnibox_navigation(&polled, &mut tx);
    let request = fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::View(tab, ViewCommand::CheckSearchHost { input, request })
                if id == tab && input == "dev-box" =>
            {
                Some(request)
            }
            _ => None,
        })
        .unwrap();
    let resolved = |request| TabUpdate::SearchHost {
        request,
        url: "http://dev-box/".into(),
    };
    assert!(
        !state
            .browser
            .tab_mut(id)
            .unwrap()
            .update(resolved(request + 1))
    );
    assert!(state.browser.tab_mut(id).unwrap().update(resolved(request)));
    assert!(state.poll_omnibox_navigation(&Polled::default(), &mut tx));
    assert_eq!(state.browser.active_tab().unwrap().url, search);
    let toast = state.toasts.shown.last().unwrap().id;
    Toasts::run_action(&mut state, toast, &mut tx);
    assert_eq!(state.browser.active_tab().unwrap().url, "http://dev-box/");
    assert!(!state.browser.tab_mut(id).unwrap().update(resolved(request)));
}

#[test]
fn a_new_load_cancels_the_previous_lookup() {
    let mut tab = Tab::new(TabId::from_raw(1), "https://search.example/".into());
    tab.omnibox_navigation = Some(Navigation::Checking(1));
    tab.update(TabUpdate::Loading(true));
    assert!(!tab.update(TabUpdate::SearchHost {
        request: 1,
        url: "http://nas/".into()
    }));
    assert!(tab.omnibox_navigation.is_none());
}

#[test]
fn private_and_non_word_searches_do_not_start_a_lookup() {
    for query in [
        "two words",
        "a/b",
        "user@host",
        "foo:80",
        "-bad",
        "127",
        "foo?",
    ] {
        assert!(
            Navigation::search(query, "https://search.example/").is_none(),
            "{query}"
        );
    }
    let mut state = AppState::new(None);
    state.browser.private = true;
    let url = state.settings.search_url_with(SearchEngine::Google, "nas");
    state.navigate_destination(&url, Some("nas")).unwrap();
    assert!(
        state
            .browser
            .active_tab()
            .unwrap()
            .omnibox_navigation
            .is_none()
    );
}
