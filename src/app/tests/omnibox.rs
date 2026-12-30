// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use crate::omnibox::Action;
use crate::omnibox::Suggestion;
use elaris_core::address::SearchEngine;
use elaris_core::bookmarks::BookmarkId;
use elaris_session::internal::InternalPage;
use elaris_ui::Mods;
use std::sync::Arc;

#[test]
fn two_suggestions_fit_a_compact_panel() {
    let mut state = AppState::new(None);
    for address in ["example.org", "example.com"] {
        state.browser.open_tab(address).unwrap();
    }
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.replace_text("new");
    assert_eq!(state.suggestions().len(), 2);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let elements = runtime.elements();
    let panel = elements
        .iter()
        .find(|el| el.key.as_deref() == Some("omnibox-panel"))
        .unwrap();
    assert!(
        (120.0..=200.0).contains(&panel.target[3]),
        "{}",
        panel.target[3]
    );
}
#[test]
fn the_omnibox_opens_empty_on_a_page_that_hides_its_address() {
    let mut state = AppState::new(Some(InternalPage::NewTab.address()));
    state.open_omnibox(omnibox::Mode::Current);
    assert_eq!(state.omnibox.input.text, "");

    let mut state = AppState::new(Some(InternalPage::Settings.address()));
    state.open_omnibox(omnibox::Mode::Current);
    assert_eq!(state.omnibox.input.text, InternalPage::Settings.address());
}

/// A window showing `url` in its active tab, with the active tab changes polled as in the app.
fn window_on(url: &str) -> elaris_ui::Runtime<AppState> {
    let mut window = elaris_ui::Runtime::new(
        AppState::new(Some(url)),
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    window.poll = Some(crate::app::poll);
    window.frame(0.0);
    window
}

#[test]
fn a_new_tab_shows_the_omnibox_the_moment_it_opens() {
    let mut window = window_on("https://one.example");
    window.update(crate::app::new_tab);
    // No frame has run: the omnibox came with the tab.
    assert!(window.state.omnibox.open);
    assert_eq!(window.state.omnibox.mode, omnibox::Mode::New);
    assert!(window.state.browser.active_tab().unwrap().omnibox_open);
}

#[test]
fn each_tab_remembers_whether_it_had_the_omnibox() {
    let mut window = window_on("https://one.example");
    let page = window.state.browser.active_tab().unwrap().id();
    window.update(crate::app::new_tab);
    let blank = window.state.browser.active_tab().unwrap().id();

    // Leaving the page hides nothing it had, and returning to the New Tab brings its omnibox back.
    window.update(|state, _| state.activate(page));
    assert!(!window.state.omnibox.open);
    window.update(|state, _| state.activate(blank));
    assert!(window.state.omnibox.open);

    // Dismissed, it stays dismissed on that tab.
    window.update(|state, _| state.omnibox.close());
    window.frame(1.0 / 60.0);
    window.update(|state, _| state.activate(page));
    window.update(|state, _| state.activate(blank));
    assert!(!window.state.omnibox.open);

    // A page with an address does not keep a half-edited omnibox.
    window.update(|state, _| state.activate(page));
    window.update(|state, _| state.open_omnibox(omnibox::Mode::Current));
    window.frame(1.0 / 60.0);
    assert!(!window.state.browser.tab(page).unwrap().omnibox_open);
    window.update(|state, _| state.activate(blank));
    window.update(|state, _| state.activate(page));
    assert!(!window.state.omnibox.open);
}

#[test]
fn startup_omnibox_accepts_typing_and_opens_the_first_tab_on_enter() {
    let mut state = AppState::new(None);
    state.open_omnibox(omnibox::Mode::New);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.key(KeyEvent {
        key: Key::Text("example.com".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert!(runtime.state.browser.tabs().is_empty());
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.browser.tabs().len(), 1);
    assert_eq!(active_url(&runtime.state), "https://example.com");
    assert!(!runtime.state.omnibox.open);
}
#[test]
fn opens_a_domain_it_was_given() {
    let state = AppState::new(Some("example.com"));
    assert_eq!(active_url(&state), "https://example.com");
    assert_eq!(state.address_error, None);
}
#[test]
fn treats_an_ordinary_start_argument_as_a_search() {
    let state = AppState::new(Some("not an address"));
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(
        active_url(&state),
        "https://www.google.com/search?q=not%20an%20address"
    );
    assert_eq!(state.address_error, None);
}
#[test]
fn a_start_argument_searches_with_the_engine_the_address_bar_uses() {
    let brave = "https://search.brave.com/search?q=cats%20and%20dogs";
    let mut state = AppState::new(None);
    state.settings.set_search_engine(SearchEngine::Brave);
    state.open_start_page(Some("cats and dogs"), None);
    assert_eq!(active_url(&state), brave);
    assert_eq!(state.address_error, None);

    // The space on screen at the last exit has its own engine.
    let mut saved = AppState::new(Some("home.example"));
    let space = saved
        .browser
        .create_space("Reading", None, None, saved.browser.active_profile())
        .unwrap();
    saved
        .browser
        .set_space_search_engine(space, Some("brave".into()));
    saved.browser.focus_space(space);
    let mut state = AppState::new(None);
    state.open_start_page(Some("cats and dogs"), Some(&saved.session_snapshot()));
    assert_eq!(state.settings.search_engine, SearchEngine::Google);
    assert_eq!(active_url(&state), brave);
}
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
fn a_start_argument_opens_a_device_name_as_the_address_bar_does() {
    let state = AppState::new(Some("nas:8080"));
    assert_eq!(active_url(&state), "http://nas:8080");
    assert_eq!(state.address_error, None);
}
#[test]
fn submitting_navigates_the_current_tab_for_urls_and_searches() {
    let mut state = AppState::new(Some("example.org"));
    state.omnibox.input.replace_text("example.com/a".to_owned());
    state.submit_omnibox();
    assert_eq!(active_url(&state), "https://example.com/a");
    assert_eq!(state.address_error, None);

    state
        .omnibox
        .input
        .replace_text("best Rust GUI framework".to_owned());
    state.submit_omnibox();
    assert_eq!(
        active_url(&state),
        "https://www.google.com/search?q=best%20Rust%20GUI%20framework"
    );
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(state.address_error, None);
}
#[test]
fn cmd_l_opens_with_the_current_url_selected_even_when_sidebar_is_collapsed() {
    let mut state = AppState::new(Some("example.com"));
    state.sidebar.collapsed = true;
    let mut tx = Tx::default();
    let event = KeyEvent {
        key: Key::Command('l'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    assert!(crate::shortcuts::on_key(&mut state, &event, &mut tx));
    assert!(state.omnibox.open);
    assert_eq!(state.omnibox.input.text, "https://example.com");
    assert_eq!(
        (state.omnibox.input.anchor, state.omnibox.input.focus),
        (0, state.omnibox.input.text.len())
    );
    assert_eq!(active_url(&state), "https://example.com");
}
#[test]
fn escape_closes_without_changing_the_page() {
    let mut state = AppState::new(Some("example.com"));
    state.open_omnibox(omnibox::Mode::Current);
    let mut tx = Tx::default();
    assert!(omnibox_input_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        },
        &mut tx,
    ));
    assert!(!state.omnibox.open);
    assert_eq!(active_url(&state), "https://example.com");
}
#[test]
fn choosing_a_navigation_result_reuses_the_active_tab() {
    let mut state = AppState::new(Some("example.com"));
    let active = state.browser.active_tab().unwrap().id();
    state.open_omnibox(omnibox::Mode::Current);
    state.omnibox.input.replace_text("example.org".to_owned());
    let suggestion = state.suggestions()[0].clone();
    state.choose_suggestion(suggestion, &mut Tx::default());
    assert_eq!(active_url(&state), "https://example.org");
    assert_eq!(state.browser.active_tab().unwrap().id(), active);
    assert_eq!(state.browser.tabs().len(), 1);
    assert!(!state.omnibox.open);
}
#[test]
fn choosing_a_history_result_uses_the_omnibox_tab_mode() {
    let mut state = AppState::new(Some("example.org"));
    let current = state.browser.active_tab().unwrap().id();
    let recent = Suggestion {
        section: omnibox::Section::Recent,
        title: "Example Domain".to_owned(),
        detail: "example.com".to_owned(),
        glyph: omnibox::Glyph::History,
        action: Action::VisitRecent("https://example.com/".to_owned()),
    };

    state.open_omnibox(omnibox::Mode::Current);
    state.choose_suggestion(recent.clone(), &mut Tx::default());
    assert_eq!(state.browser.active_tab().unwrap().id(), current);
    assert_eq!(active_url(&state), "https://example.com/");
    assert_eq!(state.browser.tabs().len(), 1);

    state.open_omnibox(omnibox::Mode::New);
    state.choose_suggestion(recent, &mut Tx::default());
    assert_eq!(state.browser.tabs().len(), 2);
    assert_eq!(active_url(&state), "https://example.com/");
    assert_ne!(state.browser.active_tab().unwrap().id(), current);
}
#[test]
fn new_tab_opens_one_placeholder_and_uses_it_for_navigation() {
    let mut state = AppState::new(Some("example.com"));
    let mut tx = Tx::default();
    new_tab(&mut state, &mut tx);
    assert!(state.omnibox.open);
    let placeholder = state.browser.active_tab().unwrap().id();
    submit_omnibox(&mut state, &mut tx);
    assert_eq!(state.browser.tabs().len(), 2);
    assert!(omnibox_input_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        },
        &mut tx,
    ));
    assert!(!state.omnibox.open);
    assert_eq!(state.browser.tabs().len(), 2);
    assert_eq!(state.browser.active_tab().unwrap().id(), placeholder);
    assert_eq!(
        active_url(&state),
        elaris_session::internal::InternalPage::NewTab.address()
    );

    for (query, expected, count) in [
        ("example.org", "https://example.org", 3),
        (
            "two words",
            "https://www.google.com/search?q=two%20words",
            4,
        ),
    ] {
        new_tab(&mut state, &mut tx);
        let placeholder = state.browser.active_tab().unwrap().id();
        state.omnibox.input.replace_text(query);
        submit_omnibox(&mut state, &mut tx);
        assert_eq!(state.browser.tabs().len(), count);
        assert_eq!(state.browser.active_tab().unwrap().id(), placeholder);
        assert_eq!(active_url(&state), expected);
    }
}
#[test]
fn the_status_reports_unsupported_schemes_and_new_tabs_clear_them() {
    let mut state = AppState::new(None);
    assert_eq!(state.status(), None);
    state
        .omnibox
        .input
        .replace_text("ftp://example.com".to_owned());
    state.submit_omnibox();
    assert!(state.status().is_some());
    new_tab(&mut state, &mut Tx::default());
    assert_eq!(state.status(), None);
}
#[test]
fn launcher_selects_the_current_address() {
    let mut state = AppState::new(Some("example.com"));
    open_from_launcher(&mut state, &mut Tx::default());
    assert!(state.omnibox.open);
    assert_eq!(state.omnibox.input.text, "https://example.com");
}
#[test]
fn omnibox_keys_stay_in_the_input_and_escape_restores_page_focus() {
    use elaris_ui::{Env, Runtime};

    let mut runtime = Runtime::new(
        AppState::new(Some("example.com")),
        crate::ui::view,
        (960.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::New);
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.0);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.focused && element.key.as_deref() == Some("omnibox-input"))
    );

    runtime.key(KeyEvent {
        key: Key::Text("x".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.input.text, "x");
    assert_eq!(active_url(&runtime.state), "https://example.com");

    runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert!(!runtime.state.omnibox.open);
    assert!(
        runtime
            .elements()
            .iter()
            .any(|element| element.focused && element.key.as_deref() == Some(VIEWPORT))
    );
}

#[test]
fn typing_a_site_start_completes_it_inline_and_enter_opens_the_site() {
    let mut state = AppState::new(None);
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "YouTube", "https://www.youtube.com/", 0)
        .unwrap();
    state.open_omnibox(omnibox::Mode::New);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let press = |runtime: &mut elaris_ui::Runtime<AppState>, key| {
        runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        runtime.frame(0.0);
    };
    for letter in ["y", "o", "u"] {
        press(&mut runtime, Key::Text(letter.into()));
    }
    assert_eq!(runtime.state.omnibox.input.text, "youtube.com/");
    assert_eq!(runtime.state.omnibox.query(), "you");
    assert_eq!(
        runtime.state.suggestions()[0].action,
        Action::Navigate("https://www.youtube.com/".into())
    );

    // Backspace removes the completion without filling it back in.
    press(&mut runtime, Key::Backspace);
    assert_eq!(runtime.state.omnibox.input.text, "you");

    press(&mut runtime, Key::Text("t".into()));
    assert_eq!(runtime.state.omnibox.input.text, "youtube.com/");
    press(&mut runtime, Key::Enter);
    assert_eq!(active_url(&runtime.state), "https://www.youtube.com/");
    assert!(!runtime.state.omnibox.open);
}

#[test]
fn tab_and_right_accept_a_completion_and_backspace_then_edits_it() {
    let mut state = AppState::new(None);
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "YouTube", "https://www.youtube.com/", 0)
        .unwrap();
    state.open_omnibox(omnibox::Mode::New);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let press = |runtime: &mut elaris_ui::Runtime<AppState>, key| {
        runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        runtime.frame(0.0);
    };
    for accept in [Key::Tab, Key::Right] {
        runtime.update(|state, _| {
            state.omnibox.input.replace_text(String::new());
            state.omnibox_edited();
        });
        press(&mut runtime, Key::Text("you".into()));
        assert_eq!(runtime.state.omnibox.input.text, "youtube.com/");
        press(&mut runtime, accept.clone());
        let omnibox = &runtime.state.omnibox;
        assert_eq!(
            omnibox.scope,
            omnibox::Scope::All,
            "{accept:?} stays in All"
        );
        assert_eq!(omnibox.input.text, "youtube.com/");
        assert_eq!(omnibox.input.range(), (12, 12));
        assert_eq!(omnibox.completion(), None);
    }

    press(&mut runtime, Key::Backspace);
    assert_eq!(runtime.state.omnibox.input.text, "youtube.com");
    // The bookmarked site is still the top hit for what is left.
    press(&mut runtime, Key::Enter);
    assert_eq!(active_url(&runtime.state), "https://www.youtube.com/");
}

#[test]
fn tab_still_switches_to_bookmarks_without_a_completion() {
    let mut state = AppState::new(None);
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert("zq");
    state.omnibox_edited();
    let mut tx = elaris_ui::Tx::default();
    let tab = KeyEvent {
        key: Key::Tab,
        mods: Mods::default(),
    };
    assert!(crate::app::omnibox_input_key(&mut state, &tab, &mut tx));
    assert_eq!(state.omnibox.scope, omnibox::Scope::Bookmarks);
}

#[test]
fn enter_after_accepting_opens_the_completed_site_as_history_has_it() {
    let mut state = AppState::new(None);
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Router", "http://router.example/", 0)
        .unwrap();
    state.open_omnibox(omnibox::Mode::New);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    for key in [Key::Text("rou".into()), Key::Tab, Key::Enter] {
        runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        runtime.frame(0.0);
    }
    // Typed out, "router.example/" would open over https.
    assert_eq!(active_url(&runtime.state), "http://router.example/");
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

fn open_palette(state: &mut AppState) {
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert(">");
    state.omnibox_edited();
}

fn command_titles(state: &AppState) -> Vec<String> {
    state
        .suggestions()
        .iter()
        .map(|suggestion| suggestion.title.clone())
        .collect()
}

#[test]
fn the_palette_lists_every_command_and_narrows_by_typing() {
    let mut state = AppState::new(None);
    open_palette(&mut state);
    assert_eq!(state.omnibox.scope, omnibox::Scope::Commands);
    let all = command_titles(&state);
    assert!(all.contains(&"New tab".to_owned()));

    state.omnibox.input.insert("book");
    let narrowed = command_titles(&state);
    assert!(narrowed.contains(&"Bookmark this page".to_owned()));
    assert!(!narrowed.contains(&"New tab".to_owned()));

    state.omnibox.input.replace_text("zzzz".to_owned());
    assert!(command_titles(&state).is_empty());
}

#[test]
fn submitting_an_unmatched_command_keeps_the_palette_open() {
    let mut state = AppState::new(Some("example.org"));
    let url = active_url(&state).to_owned();
    open_palette(&mut state);
    state
        .omnibox
        .input
        .replace_text("unknown command".to_owned());
    state.omnibox_edited();
    assert!(state.suggestions().is_empty());

    submit_omnibox(&mut state, &mut Tx::default());

    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(active_url(&state), url);
    assert!(state.omnibox.open);
    assert_eq!(state.omnibox.scope, omnibox::Scope::Commands);
}

#[test]
fn a_palette_row_shows_its_group_and_key() {
    let mut state = AppState::new(None);
    open_palette(&mut state);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    runtime.frame(0.1);
    let tree = runtime.accessibility_tree();
    let label = tree
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .find(|label| label.starts_with("New tab, Windows and tabs, "))
        .expect("group and binding should be announced with the command");
    assert!(label.ends_with('T'), "{label}");
}

#[test]
fn choosing_a_palette_command_closes_it_and_runs_the_command() {
    let mut state = AppState::new(None);
    state.browser.open_tab("example.com").unwrap();
    open_palette(&mut state);
    state.omnibox.input.insert("find in");
    let find = state.suggestions()[0].clone();
    assert_eq!(
        find.action,
        Action::RunCommand(crate::shortcuts::Shortcut::Find)
    );
    let mut tx = elaris_ui::Tx::default();
    state.choose_suggestion(find, &mut tx);
    assert!(!state.omnibox.open);
    assert!(state.find_open);
}

#[test]
fn typing_an_angle_bracket_first_enters_the_palette() {
    let mut state = AppState::new(None);
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert(">");
    state.omnibox_edited();
    assert_eq!(state.omnibox.scope, omnibox::Scope::Commands);
    assert_eq!(state.omnibox.input.text, "");

    // Later in a query it is only a character.
    state.open_omnibox(omnibox::Mode::New);
    state.omnibox.input.insert("a>");
    state.omnibox_edited();
    assert_eq!(state.omnibox.scope, omnibox::Scope::All);
}

#[test]
fn backspace_on_an_empty_palette_and_tab_leave_it() {
    let mut state = AppState::new(None);
    let mut tx = elaris_ui::Tx::default();
    for key in [Key::Backspace, Key::Tab] {
        open_palette(&mut state);
        let event = KeyEvent {
            key,
            mods: Mods::default(),
        };
        assert!(crate::app::omnibox_input_key(&mut state, &event, &mut tx));
        assert_eq!(state.omnibox.scope, omnibox::Scope::All);
    }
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
fn history_search_keeps_matches_in_mixed_case_unicode_paths() {
    let root = tempfile::tempdir().unwrap();
    let storage = Arc::new(Storage::open(storage::Paths::for_profile_root(root.path())).unwrap());
    let mut state = AppState::new(None);
    state.storage = Some(storage.clone());
    let url = "https://docs.example/Übersicht";
    storage.history().record_visit(url, "Index").unwrap();
    state.open_omnibox(omnibox::Mode::New);
    for query in ["übersicht", "ÜBERSICHT"] {
        assert!(offers(&mut state, &storage, query, url), "{query}");
    }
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
