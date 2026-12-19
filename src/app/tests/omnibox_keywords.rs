// SPDX-License-Identifier: GPL-3.0-only

//! Searching one engine by typing its keyword and a space.

use super::*;
use crate::omnibox::{self, Action, Scope};
use elaris_core::address::SearchEngine;
use elaris_core::settings::AddressBarPosition;
use elaris_ui::{Mods, Runtime};

/// A window with the omnibox open and empty, and a GitHub engine whose keyword is `gh`.
fn window(address_bar: AddressBarPosition) -> Runtime<AppState> {
    let mut state = AppState::new(Some("example.org"));
    state
        .settings
        .add_custom_search_engine("GitHub", "https://github.com/search?q=%s", "gh")
        .unwrap();
    state.set_address_bar(address_bar);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.frame(0.0);
    open(&mut runtime);
    runtime
}

fn open(runtime: &mut Runtime<AppState>) {
    runtime.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::New);
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.0);
}

fn press(runtime: &mut Runtime<AppState>, key: Key) {
    runtime.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
}

fn type_text(runtime: &mut Runtime<AppState>, text: &str) {
    for c in text.chars() {
        press(runtime, Key::Text(c.to_string()));
    }
}

fn command(runtime: &mut Runtime<AppState>, key: char, shift: bool) {
    runtime.key(KeyEvent {
        key: Key::Command(key),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            shift,
            ..Mods::default()
        },
    });
    runtime.frame(0.0);
}

fn undo(runtime: &mut Runtime<AppState>) {
    command(runtime, 'z', false);
}

fn redo(runtime: &mut Runtime<AppState>) {
    command(runtime, 'z', true);
}

fn chip(runtime: &Runtime<AppState>) -> Option<String> {
    runtime
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("omnibox-scope-chip") && !el.exiting)
        .map(|el| el.label.unwrap_or_default().to_string())
}

#[test]
fn a_keyword_and_a_space_search_that_engine() {
    for address_bar in [AddressBarPosition::Sidebar, AddressBarPosition::Toolbar] {
        let mut runtime = window(address_bar);
        type_text(&mut runtime, "GH");
        assert_eq!(chip(&runtime), None);
        type_text(&mut runtime, " ");
        assert_eq!(
            chip(&runtime).as_deref(),
            Some("Searching GitHub. Click to search everything.")
        );
        assert_eq!(runtime.state.omnibox.input.text, "");

        // With nothing to search for, Enter waits.
        type_text(&mut runtime, " ");
        press(&mut runtime, Key::Enter);
        assert!(runtime.state.omnibox.open);

        type_text(&mut runtime, "example.com c++ & more");
        let suggestions = runtime.state.suggestions();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(
            suggestions[0].action,
            Action::Search("example.com c++ & more".into())
        );
        assert_eq!(suggestions[0].detail, "GitHub");
        press(&mut runtime, Key::Enter);
        assert!(!runtime.state.omnibox.open);
        assert_eq!(
            active_url(&runtime.state),
            "https://github.com/search?q=example.com%20c%2B%2B%20%26%20more"
        );
    }
}

#[test]
fn built_in_engines_have_keywords_in_private_windows_too() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.state.browser.private = true;
    type_text(&mut runtime, "@ddg what's the capital of france?");
    press(&mut runtime, Key::Enter);
    let url = active_url(&runtime.state);
    assert!(url.starts_with("https://duckduckgo.com/"), "{url}");
    assert!(url.contains("capital%20of%20france%3F"), "{url}");
}

#[test]
fn ordinary_text_is_left_alone() {
    for text in [
        "g rust",
        "ghost town",
        "rust gh now",
        "@goo rust",
        "example.org ",
    ] {
        let mut runtime = window(AddressBarPosition::Sidebar);
        type_text(&mut runtime, text);
        assert_eq!(runtime.state.omnibox.scope, Scope::All, "{text}");
    }
}

#[test]
fn a_pasted_keyword_and_space_search_that_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.paste("gh rust");
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "rust");
    assert_eq!(runtime.state.omnibox.input.range(), (4, 4));

    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh");
    runtime.paste(" ");
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "");
}

#[test]
fn deleting_up_to_a_keyword_and_space_searches_nothing() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    let ordinary = |runtime: &Runtime<AppState>, text: &str| {
        assert_eq!(runtime.state.omnibox.input.text, text);
        assert_eq!(runtime.state.omnibox.scope, Scope::All, "{text}");
    };
    type_text(&mut runtime, "ghx rust");
    runtime.state.omnibox.input.set_caret(3);
    press(&mut runtime, Key::Backspace);
    ordinary(&runtime, "gh rust");
    undo(&mut runtime);
    ordinary(&runtime, "ghx rust");
    redo(&mut runtime);
    ordinary(&runtime, "gh rust");

    // Typing again after the keyword's space changes nothing either.
    runtime.state.omnibox.input.set_caret(3);
    type_text(&mut runtime, "s");
    ordinary(&runtime, "gh srust");
}

#[test]
fn escape_backspace_and_tab_give_the_text_back() {
    for key in [Key::Escape, Key::Backspace, Key::Tab] {
        let mut runtime = window(AddressBarPosition::Sidebar);
        type_text(&mut runtime, "gh rust");
        if key == Key::Backspace {
            runtime.state.omnibox.input.set_caret(0);
        }
        press(&mut runtime, key.clone());
        assert!(runtime.state.omnibox.open, "{key:?}");
        assert_eq!(runtime.state.omnibox.scope, Scope::All, "{key:?}");
        assert_eq!(runtime.state.omnibox.input.text, "gh rust", "{key:?}");
        let caret = if key == Key::Backspace { 3 } else { 7 };
        assert_eq!(runtime.state.omnibox.input.range(), (caret, caret));

        // Typing on stays an ordinary search.
        type_text(&mut runtime, " ");
        assert_eq!(runtime.state.omnibox.scope, Scope::All, "{key:?}");
        press(&mut runtime, Key::Escape);
        assert!(!runtime.state.omnibox.open, "{key:?}");
    }
}

#[test]
fn a_space_after_the_keyword_of_existing_text_searches_the_rest() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "ghrust");
    runtime.state.omnibox.input.set_caret(2);
    type_text(&mut runtime, " ");
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "rust");
    assert_eq!(runtime.state.omnibox.input.range(), (0, 0));
}

#[test]
fn unfinished_input_method_text_waits_until_it_is_committed() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh");
    runtime.ime(elaris_ui::Ime::Preedit("\u{3000}".into(), None, Vec::new()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::All);
    runtime.ime(elaris_ui::Ime::Commit("\u{3000}".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
}

#[test]
fn a_keyword_committed_with_its_space_in_one_go_searches_that_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.ime(elaris_ui::Ime::Commit("gh\u{3000}".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "");
}

#[test]
fn a_paste_that_changes_nothing_does_not_stop_the_next_space_from_searching() {
    // The address field drops line breaks, so pasting only one inserts nothing, as does pasting
    // the selected text over itself.
    for pasted in ["", "\n", "gh"] {
        let mut runtime = window(AddressBarPosition::Sidebar);
        runtime.ime(elaris_ui::Ime::Commit("gh".into()));
        runtime.frame(0.0);
        if pasted == "gh" {
            runtime.state.omnibox.input.set_selection(0, 2);
        }
        runtime.paste(pasted);
        runtime.frame(0.0);
        runtime.ime(elaris_ui::Ime::Commit("\u{3000}".into()));
        runtime.frame(0.0);
        assert_eq!(runtime.state.omnibox.scope, Scope::Engine, "{pasted:?}");
    }

    // The field pastes nothing from a clipboard without plain text.
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.ime(elaris_ui::Ime::Commit("ghx".into()));
    runtime.frame(0.0);
    runtime.state.omnibox.input.set_selection(2, 3);
    runtime.paste_content(elaris_ui::ClipboardContent::new("").with_html("<img>"));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.input.text, "ghx");
    runtime.ime(elaris_ui::Ime::Commit("\u{3000}".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
}

#[test]
fn a_keyword_and_query_committed_in_one_go_search_that_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.ime(elaris_ui::Ime::Commit("gh\u{3000}rust".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "rust");
}

#[test]
fn a_space_committed_inside_a_moved_completion_searches_the_rest() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.state.browser.open_tab("https://ghost.org").unwrap();
    open(&mut runtime);
    type_text(&mut runtime, "gh");
    assert_eq!(runtime.state.omnibox.input.text, "ghost.org/");
    // A click moves the caret without a key, so the completion is never settled.
    runtime.state.omnibox.input.set_caret(2);
    runtime.ime(elaris_ui::Ime::Commit("\u{3000}".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "ost.org/");
    assert_eq!(runtime.state.omnibox.input.range(), (0, 0));
}

#[test]
fn a_space_typed_over_a_selection_after_a_keyword_searches_that_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "ghcats");
    runtime.state.omnibox.input.set_selection(2, 6);
    type_text(&mut runtime, " ");
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "");

    // Text given back with its keyword stays ordinary while its query is replaced.
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh cats");
    press(&mut runtime, Key::Escape);
    runtime.state.omnibox.input.set_selection(2, 7);
    runtime.ime(elaris_ui::Ime::Commit(" ".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::All);
    assert_eq!(runtime.state.omnibox.input.text, "gh ");
}

#[test]
fn a_keyword_committed_over_the_selected_address_searches_that_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.update(|state, tx| {
        state.browser.open_tab("https://example.com").unwrap();
        state.open_omnibox(omnibox::Mode::Current);
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.0);
    let len = runtime.state.omnibox.input.text.len();
    assert!(len > 0);
    assert_eq!(runtime.state.omnibox.input.range(), (0, len));
    runtime.ime(elaris_ui::Ime::Commit("gh\u{3000}".into()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "");
}

#[test]
fn shortcuts_that_change_nothing_do_not_stop_the_next_space_from_searching() {
    for key in ['c', 'x', 'z'] {
        let mut runtime = window(AddressBarPosition::Sidebar);
        runtime.ime(elaris_ui::Ime::Commit("gh".into()));
        runtime.frame(0.0);
        if key == 'z' {
            redo(&mut runtime);
        } else {
            command(&mut runtime, key, false);
        }
        assert_eq!(runtime.state.omnibox.input.text, "gh", "{key}");
        runtime.ime(elaris_ui::Ime::Commit("\u{3000}".into()));
        runtime.frame(0.0);
        assert_eq!(runtime.state.omnibox.scope, Scope::Engine, "{key}");
    }
}

#[test]
fn an_inline_completion_does_not_get_in_the_way() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    runtime.state.browser.open_tab("https://ghost.org").unwrap();
    open(&mut runtime);
    type_text(&mut runtime, "gh");
    assert_eq!(runtime.state.omnibox.input.text, "ghost.org/");
    type_text(&mut runtime, " gh");
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    assert_eq!(runtime.state.omnibox.input.text, "gh");
}

#[test]
fn switching_tabs_or_reopening_starts_over() {
    let mut runtime = window(AddressBarPosition::Toolbar);
    let first = runtime.state.browser.active_tab().unwrap().id();
    runtime.state.browser.open_tab("example.com").unwrap();
    open(&mut runtime);
    type_text(&mut runtime, "gh rust");
    assert_eq!(runtime.state.omnibox.scope, Scope::Engine);
    runtime.state.activate(first);
    runtime.frame(0.0);
    assert!(!runtime.state.omnibox.open);
    open(&mut runtime);
    assert_eq!(runtime.state.omnibox.scope, Scope::All);
    assert_eq!(runtime.state.omnibox.input.text, "");
}

#[test]
fn an_open_search_keeps_its_engine_when_the_keyword_moves() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    let settings = &mut runtime.state.settings;
    settings
        .add_custom_search_engine("Docs", "https://docs.rs/?q=%s", "d")
        .unwrap();
    type_text(&mut runtime, "d cats");
    runtime.update(|state, _| {
        let docs = state.settings.engine_for_keyword("d").unwrap();
        state.settings.set_search_keyword(docs, "").unwrap();
        state
            .settings
            .set_search_keyword(SearchEngine::Bing, "d")
            .unwrap();
        // Removing an engine listed before it must not change it either.
        state.settings.remove_custom_search_engine(0);
    });
    runtime.frame(0.0);
    assert!(chip(&runtime).unwrap().starts_with("Searching Docs."));
    press(&mut runtime, Key::Enter);
    assert_eq!(active_url(&runtime.state), "https://docs.rs/?q=cats");
}

#[test]
fn enter_gives_the_text_back_when_the_engine_is_gone() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh cats");
    let before = active_url(&runtime.state).to_owned();
    runtime.update(|state, _| {
        state.settings.remove_custom_search_engine(0);
        state
            .settings
            .set_search_keyword(SearchEngine::Bing, "gh")
            .unwrap();
    });
    runtime.frame(0.0);
    assert!(chip(&runtime).unwrap().starts_with("Searching gh."));

    press(&mut runtime, Key::Enter);
    assert!(runtime.state.omnibox.open);
    assert_eq!(active_url(&runtime.state), before);
    assert_eq!(chip(&runtime), None);
    assert_eq!(runtime.state.omnibox.input.text, "gh cats");
}

#[test]
fn enter_gives_the_text_back_when_another_engine_takes_the_name() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh cats");
    let before = active_url(&runtime.state).to_owned();
    // Another window removes GitHub and adds an engine with its name but another address.
    runtime.update(|state, _| {
        state.settings.remove_custom_search_engine(0);
        state
            .settings
            .add_custom_search_engine("GitHub", "https://example.com/?q=%s", "")
            .unwrap();
    });
    runtime.frame(0.0);
    assert!(chip(&runtime).unwrap().starts_with("Searching gh."));

    press(&mut runtime, Key::Enter);
    assert_eq!(active_url(&runtime.state), before);
    assert_eq!(runtime.state.omnibox.input.text, "gh cats");
}

#[test]
fn undo_survives_leaving_an_engine() {
    let mut runtime = window(AddressBarPosition::Sidebar);
    let check = |runtime: &Runtime<AppState>, scope, text: &str, range| {
        assert_eq!(runtime.state.omnibox.input.text, text);
        assert_eq!(runtime.state.omnibox.scope, scope, "{text}");
        assert_eq!(runtime.state.omnibox.input.range(), range, "{text}");
        assert_eq!(chip(runtime).is_some(), scope == Scope::Engine, "{text}");
    };
    type_text(&mut runtime, "gh cats");
    runtime.state.omnibox.input.set_selection(0, 4);
    type_text(&mut runtime, "dogs");
    // Undo stops at the query the engine started with, and never brings its keyword in.
    undo(&mut runtime);
    check(&runtime, Scope::Engine, "cats", (0, 4));
    for _ in 0..3 {
        undo(&mut runtime);
        check(&runtime, Scope::Engine, "", (0, 0));
    }
    for _ in 0..3 {
        redo(&mut runtime);
    }
    check(&runtime, Scope::Engine, "dogs", (4, 4));

    press(&mut runtime, Key::Escape);
    check(&runtime, Scope::All, "gh dogs", (7, 7));
    undo(&mut runtime);
    check(&runtime, Scope::All, "dogs", (4, 4));
    undo(&mut runtime);
    check(&runtime, Scope::All, "cats", (0, 4));
    redo(&mut runtime);
    check(&runtime, Scope::All, "dogs", (4, 4));
    // Redoing the keyword puts its space back, so its engine is searched again.
    redo(&mut runtime);
    check(&runtime, Scope::Engine, "dogs", (4, 4));

    // Undo that brings the space back keeps what it selects.
    let mut runtime = window(AddressBarPosition::Sidebar);
    type_text(&mut runtime, "gh cats");
    press(&mut runtime, Key::Escape);
    runtime.state.omnibox.input.set_selection(2, 4);
    press(&mut runtime, Key::Delete);
    check(&runtime, Scope::All, "ghats", (2, 2));
    undo(&mut runtime);
    check(&runtime, Scope::Engine, "cats", (0, 1));
    type_text(&mut runtime, "x");
    check(&runtime, Scope::Engine, "xats", (1, 1));
}
