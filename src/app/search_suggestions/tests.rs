// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Engine, FakeEngine};
use crate::omnibox::{Action, Mode, Section};
use elaris_core::address::{CustomSearchEngine, SearchEngineRef};

const ANSWER: &str = r#"["rust",["rust","rust language","rust game"],[],{"other":1}]"#;

/// A window with the setting on and its address bar open, and a clock the test moves.
struct Window {
    state: AppState,
    fake: FakeEngine,
    now: Instant,
}

impl Window {
    fn new() -> Self {
        let mut state = AppState::new(None);
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.set_search_suggestions(true);
        state.open_omnibox(Mode::New);
        fake.commands.try_iter().for_each(drop);
        Self {
            state,
            fake,
            now: Instant::now(),
        }
    }

    fn enter(&mut self, text: &str) {
        self.state.omnibox.input.replace_text(text.to_owned());
        self.state.omnibox.selected = 0;
        self.state.omnibox.selection_moved = false;
        self.state.omnibox_edited();
        self.poll();
    }

    fn poll(&mut self) -> bool {
        self.state
            .poll_search_suggestions(self.now, &mut Tx::default())
    }

    fn pass(&mut self, time: Duration) -> bool {
        self.now += time;
        self.poll()
    }

    /// The requests sent since the last call.
    fn requests(&self) -> Vec<SuggestionRequest> {
        self.fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::SearchSuggestions(request) => Some(request),
                _ => None,
            })
            .collect()
    }

    /// Types `text`, waits and returns the one request that makes.
    fn ask(&mut self, text: &str) -> SuggestionRequest {
        self.enter(text);
        self.pass(DEBOUNCE);
        let mut requests = self.requests();
        requests.retain(|request| request.url.is_some());
        assert_eq!(requests.len(), 1, "{text}");
        requests.remove(0)
    }

    fn suggested(&self) -> Vec<String> {
        self.state
            .suggestions()
            .iter()
            .filter(|row| row.section == Section::SearchSuggestions)
            .map(|row| row.title.clone())
            .collect()
    }

    /// The addresses asked for however long the text stays, without the requests that only end one.
    fn asked(&mut self) -> Vec<String> {
        self.poll();
        self.pass(DEBOUNCE);
        self.pass(DEBOUNCE * 10);
        let requests = self.requests().into_iter();
        requests.filter_map(|request| request.url).collect()
    }

    /// Whether typing `text` sends anything.
    fn sends(&mut self, text: &str) -> bool {
        self.enter(text);
        !self.asked().is_empty()
    }
}

impl AppState {
    /// As if the search engine had just answered for the typed text, for the screenshots.
    pub(in crate::app) fn show_search_suggestions(&mut self, rows: &[&str]) {
        let wanted = self.wanted_search_suggestions().expect("something to ask");
        let rows = rows.iter().map(|&row| row.to_owned()).collect();
        self.search_suggestions.set_answer(Some((wanted, rows)));
    }
}

#[test]
fn nothing_is_sent_until_the_setting_is_on() {
    let mut window = Window::new();
    window.state.set_search_suggestions(false);
    assert!(!AppState::new(None).settings.search_suggestions);
    assert!(!window.sends("rust"));
    window.state.set_search_suggestions(true);
    assert!(window.sends("rust"));
}

#[test]
fn a_private_window_sends_nothing() {
    let mut window = Window::new();
    window.state.browser.private = true;
    assert!(!window.sends("rust language"));
}

#[test]
fn addresses_paths_and_long_text_are_not_sent() {
    let mut window = Window::new();
    let long = "word ".repeat(40);
    for text in [
        "",
        "  ",
        "example.com",
        "https://example.com/a b",
        "ftp://example",
        "localhost:3000",
        "192.168.1.1",
        "/Users/me/notes",
        "intranet/wiki",
        "host:8080",
        "me@host",
        "see https://example.com/token",
        "~/Documents/tax return.pdf",
        "C:\\Users\\me\\my file",
        "me@example.com password",
        "example.com/reset?token=abc def",
        "log in at host:8080",
        "c++ and/or c",
        long.as_str(),
    ] {
        assert!(!window.sends(text), "{text}");
    }
    for text in ["rust", "node.js tutorial", "note: buy milk", "東京"] {
        assert!(window.sends(text), "{text}");
    }
}

#[test]
fn only_built_in_engines_are_asked() {
    let mut window = Window::new();
    window.state.settings.custom_search_engines =
        vec![CustomSearchEngine::new("docs", "", "https://docs.example/?q=%s").unwrap()];
    window.state.settings.search_engine = SearchEngine::Custom(0);
    assert!(!window.sends("rust"));

    // A built-in engine's keyword asks that engine, and a custom one's asks none.
    let custom = window.state.settings.custom_search_engines.clone();
    let mut with_keyword = |engine| {
        window.enter("");
        window.state.omnibox.scope = Scope::All;
        window.state.omnibox.input.replace_text("@x rust");
        window
            .state
            .omnibox
            .enter_engine((2, 3), SearchEngineRef::new(engine, &custom));
        window.state.omnibox_edited();
        window.asked().pop()
    };
    assert_eq!(
        with_keyword(SearchEngine::Brave).as_deref(),
        Some("https://search.brave.com/api/suggest?q=rust")
    );
    assert_eq!(with_keyword(SearchEngine::Custom(0)), None);
}

#[test]
fn text_typed_for_a_custom_engine_is_not_sent_to_another() {
    let mut window = Window::new();
    let docs = CustomSearchEngine::new("docs", "", "https://docs.example/?q=%s").unwrap();
    window.state.settings.custom_search_engines = vec![docs];
    let docs = SearchEngineRef::new(
        SearchEngine::Custom(0),
        &window.state.settings.custom_search_engines,
    );
    window
        .state
        .omnibox
        .input
        .replace_text("d secret".to_owned());
    window.state.omnibox.enter_engine((1, 2), docs);
    window.state.omnibox_edited();
    assert!(window.asked().is_empty());

    // Escape gives the text back to the bar, which searches with Google.
    window.state.omnibox_edited();
    window.state.leave_omnibox_scope(&mut Tx::default());
    assert_eq!(window.state.omnibox.input.text, "d secret");
    assert!(window.asked().is_empty());
    // Undo takes the keyword out again, and what is left was still typed for the other engine.
    window.state.omnibox.input.undo();
    window.state.omnibox_edited();
    assert_eq!(window.state.omnibox.input.text, "secret");
    assert!(window.asked().is_empty());
    // Neither do older versions of it, nor the whole text once they are redone.
    for step in [TextEdit::undo, TextEdit::undo, TextEdit::redo] {
        step(&mut window.state.omnibox.input);
        window.state.omnibox_edited();
        assert!(window.asked().is_empty());
    }
    assert!(window.sends("d secrets"), "typing on asks again");
}

#[test]
fn undo_after_leaving_a_custom_engine_sends_nothing_it_was_typed_for() {
    let mut window = Window::new();
    let docs = CustomSearchEngine::new("docs", "", "https://docs.example/?q=%s").unwrap();
    let docs = SearchEngineRef::new(SearchEngine::Custom(0), &[docs]);
    let edit = |window: &mut Window, edit: fn(&mut TextEdit)| {
        edit(&mut window.state.omnibox.input);
        window.state.omnibox_edited();
        let text = window.state.omnibox.input.text.to_string();
        (text, window.asked().len())
    };
    window.state.omnibox.input.replace_text("d ".to_owned());
    window.state.omnibox.enter_engine((1, 2), docs);
    edit(&mut window, |input| input.insert("my salry"));
    edit(&mut window, |input| {
        let end = input.text.len();
        input.set_selection(end - 1, end);
        input.insert("");
    });
    window.state.leave_omnibox_scope(&mut Tx::default());
    assert_eq!(window.state.omnibox.input.text, "d my salr");

    for text in ["my salr", "my salry", ""] {
        assert_eq!(edit(&mut window, TextEdit::undo), (text.to_owned(), 0));
    }
    for text in ["my salry", "my salr", "d my salr"] {
        assert_eq!(edit(&mut window, TextEdit::redo), (text.to_owned(), 0));
    }
    // What is typed now asks, and undoing it does not bring the rest back into a request.
    assert_eq!(edit(&mut window, |input| input.insert("y")).1, 1);
    assert_eq!(edit(&mut window, TextEdit::undo).1, 0);
}

#[test]
fn text_typed_in_one_space_is_not_sent_from_the_next() {
    let mut window = Window::new();
    let profile = window.state.browser.active_profile();
    let docs = CustomSearchEngine::new("docs", "", "https://docs.example/?q=%s").unwrap();
    window.state.settings.custom_search_engines = vec![docs];
    window.state.settings.search_engine = SearchEngine::Custom(0);
    let google = SearchEngine::Google.config_key(&[]).to_owned();
    let browser = &mut window.state.browser;
    let other = browser.create_space("Other", None, None, profile).unwrap();
    browser.set_space_search_engine(other, Some(google));
    window.poll();

    // Typed right before the switch, and not looked at until after it.
    window.state.omnibox.input.insert("secret");
    window.state.omnibox_edited();
    window.state.browser.focus_space(other);
    assert!(window.asked().is_empty());
    window.state.omnibox.input.undo();
    window.state.omnibox_edited();
    assert!(window.asked().is_empty());
    assert!(
        window.sends("rust"),
        "this space asks for what is typed in it"
    );
}

#[test]
fn redo_after_leaving_a_scope_or_space_sends_nothing_typed_there() {
    for scope in [Scope::Bookmarks, Scope::All] {
        let mut window = Window::new();
        window.state.set_omnibox_scope(scope, &mut Tx::default());
        window.state.omnibox.input.insert("my salary");
        window.state.omnibox_edited();
        window.state.omnibox.input.undo();
        window.state.omnibox_edited();
        if scope == Scope::Bookmarks {
            window.state.leave_omnibox_scope(&mut Tx::default());
        } else {
            let browser = &mut window.state.browser;
            let profile = browser.active_profile();
            let other = browser.create_space("Other", None, None, profile).unwrap();
            browser.focus_space(other);
            window.poll();
        }
        window.state.omnibox.input.redo();
        window.state.omnibox_edited();
        assert_eq!(window.state.omnibox.input.text, "my salary");
        assert!(window.asked().is_empty());
        assert!(window.sends("rust"));
    }
}

#[test]
fn moving_on_keeps_what_was_typed_for_an_engine_withheld() {
    let mut window = Window::new();
    window
        .state
        .omnibox
        .input
        .replace_text("d secret".to_owned());
    window.poll();
    let browser = &mut window.state.browser;
    let profile = browser.active_profile();
    let other = browser.create_space("Other", None, None, profile).unwrap();
    browser.focus_space(other);
    // As when the other space has a profile without that engine.
    let typed = Some("secret".to_owned());
    window.state.withhold_from_suggestions(typed);
    window.poll();
    assert!(!window.sends("secret"), "only its keyword was removed");
    assert!(window.sends("secrets"));
}

#[test]
fn closing_the_window_lets_go_of_the_session() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, ANSWER.into());
    window.poll();
    crate::app::window_closed(&mut window.state, &mut Tx::default());
    assert!(matches!(&window.requests()[..], [end] if end.url.is_none() && !end.more));
}

#[test]
fn a_word_composed_in_another_space_is_not_sent_from_this_one() {
    use elaris_ui::Ime;
    let compose = |window: &mut Window, text: &str| {
        let preedit = Ime::Preedit(text.to_owned(), None, Vec::new());
        window.state.omnibox.input.ime(&preedit);
        assert!(!window.poll());
    };
    let commit = |window: &mut Window, text: &str| {
        window
            .state
            .omnibox
            .input
            .ime(&Ime::Commit(text.to_owned()));
        window.state.omnibox_edited();
        window.asked().len()
    };
    let mut window = Window::new();
    let profile = window.state.browser.active_profile();
    let browser = &mut window.state.browser;
    let other = browser.create_space("Other", None, None, profile).unwrap();

    compose(&mut window, "かな");
    window.state.browser.focus_space(other);
    window.poll();
    assert_eq!(commit(&mut window, "仮名"), 0);
    // The next word was composed here, so it asks for the text as it is now.
    compose(&mut window, "もじ");
    assert_eq!(commit(&mut window, "文字"), 1);
}

#[test]
fn an_engine_that_changes_under_the_text_is_not_asked() {
    let mut window = Window::new();
    window.ask("rust");
    window.state.settings.search_engine = SearchEngine::Brave;
    assert!(window.asked().is_empty());
}

#[test]
fn correcting_a_typo_does_not_ask_again() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, ANSWER.into());
    window.poll();
    window.enter("rusts");
    window.enter("rust");
    assert!(window.asked().is_empty());
    assert_eq!(window.suggested(), ["rust language", "rust game"]);
}

#[test]
fn bookmark_and_command_scopes_are_not_sent() {
    let mut window = Window::new();
    for scope in [Scope::Bookmarks, Scope::Commands] {
        window.state.omnibox.set_scope(scope);
        assert!(!window.sends("rust"), "{scope:?}");
    }
}

#[test]
fn one_request_goes_out_when_typing_pauses() {
    let mut window = Window::new();
    for text in ["r", "ru", "rus", "rust"] {
        window.enter(text);
        window.pass(DEBOUNCE / 2);
    }
    assert!(window.requests().is_empty());
    window.pass(DEBOUNCE / 2);
    let requests = window.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url.as_deref(),
        address::suggestions_url(SearchEngine::Google, "rust").as_deref()
    );
    // Neither waiting nor a trailing space asks again.
    window.pass(DEBOUNCE * 10);
    window.enter("rust ");
    window.pass(DEBOUNCE);
    assert!(window.requests().is_empty());
}

#[test]
fn typing_on_ends_the_running_request_and_its_late_answer_is_ignored() {
    let mut window = Window::new();
    let first = window.ask("rust");
    window.enter("rust g");
    let cancelled = window.requests();
    assert!(matches!(&cancelled[..], [request] if request.url.is_none() && request.more));
    assert_eq!(cancelled[0].reply, first.reply);
    window.pass(DEBOUNCE);
    let second = window.requests().remove(0);
    first.reply.put(first.id, ANSWER.into());
    assert!(!window.poll());
    assert!(window.suggested().is_empty());
    second
        .reply
        .put(second.id, r#"["rust g",["rust game"]]"#.into());
    assert!(window.poll());
    assert_eq!(window.suggested(), ["rust game"]);
}

#[test]
fn suggestions_follow_the_local_rows_and_leave_enter_alone() {
    let mut window = Window::new();
    let request = window.ask("rust");
    let before = window.state.suggestions();
    request.reply.put(request.id, ANSWER.into());
    assert!(window.poll());
    let after = window.state.suggestions();
    assert_eq!(after[..before.len()], before[..], "local rows stay put");
    assert_eq!(after[0].action, Action::Search("rust".into()));
    assert_eq!(window.state.omnibox.selected, 0);
    assert_eq!(window.state.omnibox.input.text, "rust");
    // The typed text is not suggested back.
    assert_eq!(window.suggested(), ["rust language", "rust game"]);
}

#[test]
fn choosing_a_suggestion_searches_for_it() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, ANSWER.into());
    window.poll();
    let row = window.state.suggestions().last().unwrap().clone();
    window.state.choose_suggestion(row, &mut Tx::default());
    assert_eq!(
        window.state.browser.active_tab().unwrap().url,
        "https://www.google.com/search?q=rust%20game"
    );
    assert!(!window.state.omnibox.open);
}

#[test]
fn earlier_suggestions_stay_only_while_they_continue_the_text() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, ANSWER.into());
    window.poll();
    window.enter("Rust l");
    assert_eq!(window.suggested(), ["rust language"]);
    window.enter("rusty");
    assert!(window.suggested().is_empty());
}

#[test]
fn a_late_answer_joins_the_list_under_a_chosen_local_row() {
    let mut window = Window::new();
    let request = window.ask("rust");
    window.state.omnibox.move_selection(1, 1);
    let selected = window.state.omnibox.selected;
    request.reply.put(request.id, ANSWER.into());
    assert!(window.poll());
    assert_eq!(window.suggested(), ["rust language", "rust game"]);
    assert_eq!(window.state.omnibox.selected, selected);
}

#[test]
fn a_chosen_suggestion_does_not_change_under_the_choice() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, ANSWER.into());
    window.poll();
    let request = window.ask("rust l");
    window.state.omnibox.selected = window.state.suggestions().len() - 1;
    window.state.omnibox.selection_moved = true;
    request
        .reply
        .put(request.id, r#"["rust l",["rust lifetimes"]]"#.into());
    assert!(!window.poll());
    assert_eq!(window.suggested(), ["rust language"]);
}

#[test]
fn closing_turning_off_and_changing_engine_forget_the_answer() {
    let change: [fn(&mut AppState); 4] = [
        |state| state.omnibox.close(),
        |state| state.set_search_suggestions(false),
        |state| state.settings.search_engine = SearchEngine::Brave,
        |state| state.browser.private = true,
    ];
    for (index, change) in change.into_iter().enumerate() {
        let mut window = Window::new();
        let request = window.ask("rust");
        request.reply.put(request.id, ANSWER.into());
        window.poll();
        assert_eq!(window.suggested().len(), 2);
        change(&mut window.state);
        assert!(window.poll(), "{index}");
        assert!(window.state.search_suggestions.answer.is_none(), "{index}");
        assert!(window.suggested().is_empty(), "{index}");
    }
}

#[test]
fn closing_ends_a_running_request() {
    let mut window = Window::new();
    let request = window.ask("rust");
    window.state.omnibox.close();
    window.poll();
    assert!(matches!(&window.requests()[..], [end] if end.url.is_none() && !end.more));
    request.reply.put(request.id, ANSWER.into());
    assert!(!window.poll());
}

#[test]
fn the_session_is_let_go_once_when_the_typing_is_over() {
    let over: [fn(&mut Window); 2] = [
        |window| window.state.omnibox.close(),
        |window| window.enter(""),
    ];
    for over in over {
        let mut window = Window::new();
        let request = window.ask("rust");
        assert!(request.more);
        request.reply.put(request.id, ANSWER.into());
        window.pass(DEBOUNCE * 10);
        assert!(window.requests().is_empty(), "it stays while the text does");
        over(&mut window);
        window.poll();
        window.poll();
        assert!(matches!(&window.requests()[..], [end] if end.url.is_none() && !end.more));
    }
}

#[test]
fn a_failed_request_shows_nothing_and_is_not_repeated() {
    let mut window = Window::new();
    let request = window.ask("rust");
    request.reply.put(request.id, String::new());
    window.poll();
    window.pass(DEBOUNCE * 10);
    assert!(window.suggested().is_empty());
    assert!(window.requests().is_empty());
}

#[test]
fn without_an_engine_the_address_bar_works_as_before() {
    let mut state = AppState::new(None);
    state.set_search_suggestions(true);
    state.open_omnibox(Mode::New);
    state.omnibox.input.replace_text("rust");
    let before = state.suggestions();
    let now = Instant::now();
    for step in 0..5 {
        assert!(!state.poll_search_suggestions(now + DEBOUNCE * step, &mut Tx::default()));
    }
    assert_eq!(state.suggestions(), before);
}

#[test]
fn only_a_well_formed_answer_has_suggestions() {
    for body in [
        "",
        "<html>",
        "{}",
        "[]",
        r#"["rust"]"#,
        r#"["rust","x"]"#,
        "null",
    ] {
        assert!(parse(body).is_empty(), "{body}");
    }
    let long = "a".repeat(MAX_SUGGESTION_CHARS + 1);
    let body = format!(
        r#"["x",[1,null,"","  spaced \n out ","Spaced out","https://example.com","bad\u202eorder","{long}","ok"]]"#
    );
    assert_eq!(parse(&body), ["spaced out", "ok"]);
    let many: Vec<String> = (0..50).map(|index| format!("row {index}")).collect();
    let body = serde_json::to_string(&("x", many)).unwrap();
    assert_eq!(parse(&body).len(), MAX_SUGGESTIONS + 1);
}
