// SPDX-License-Identifier: GPL-3.0-only

//! What the search engine suggests for the text in the address bar, when the user turned that on.
//!
//! The engine makes the request and this module decides when: never from a private window, for
//! something that reads as an address or for a custom search engine, and only once typing pauses.
//! The address bar's profile decides whether to ask and which engine, and its session makes the
//! request. The omnibox reads the last answer and nothing else, so typing never waits for the
//! network.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use elaris_ui::{TextEdit, Tx};

use super::AppState;
use super::omnibox_actions::Place;
use crate::engine::{Command, SuggestionReply, SuggestionRequest};
use crate::omnibox::{self, Scope, Section};
use elaris_core::address::{self, Destination, SearchEngine, SearchEngineRef};
use elaris_core::context::ProfileId;

/// How long typing pauses before a request, so a word costs one and not one for each letter.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// Longer text was pasted, and is not what anybody else searches for.
const MAX_QUERY_CHARS: usize = 100;
const MAX_SUGGESTION_CHARS: usize = 200;
const MAX_SUGGESTIONS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    profile: ProfileId,
    engine: SearchEngine,
    query: String,
}

impl Wanted {
    /// Whom the text goes to, and from which profile.
    fn target(&self) -> (ProfileId, SearchEngine) {
        (self.profile, self.engine)
    }
}

/// Everything the engine of another profile's address bar depends on. Reading that profile's
/// settings copies them, so it waits until one of these changes or the address bar moves.
#[derive(PartialEq)]
struct EngineBasis {
    space_engine: Option<String>,
    typed: Option<SearchEngineRef>,
    settings_revision: u64,
}

#[derive(Default)]
enum Phase {
    /// Nothing is wanted, or what is wanted was answered.
    #[default]
    Settled,
    /// Typing may go on: asks at this time.
    Due(Instant),
    /// The engine has this request.
    Asked(u64),
}

#[derive(Default)]
pub(crate) struct SearchSuggestions {
    /// Where the user edited the text since the last poll. Only that asks, and only there.
    edited: Option<Place>,
    /// Where the open address bar was at the last poll.
    place: Option<Place>,
    /// Text typed for another scope, profile or space, until the next edit.
    withheld: Vec<String>,
    /// Undo and redo can bring back other versions of such text, so neither asks. Holds what the
    /// next redo brings back, since the last one leaves the same history as typing does.
    history_withheld: Option<String>,
    /// Where an input method began composing a word. One it commits elsewhere was not typed for
    /// the engine there.
    composing_in: Option<Place>,
    /// The engine another profile's address bar searches with, and what that was read from.
    engine: Option<(EngineBasis, Option<SearchEngine>)>,
    wanted: Option<Wanted>,
    phase: Phase,
    /// The profile whose session stays open for this window's requests.
    session: Option<ProfileId>,
    reply: SuggestionReply,
    answer: Option<(Wanted, Vec<String>)>,
    revision: u64,
}

impl SearchSuggestions {
    /// Rises whenever the answer changes.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// The last answer, as far as it still fits `query`: until the next one arrives, what it
    /// suggested for an earlier query stays only where it continues this one.
    pub(super) fn rows(&self, query: &str) -> Vec<&str> {
        let Some((asked, rows)) = &self.answer else {
            return Vec::new();
        };
        let same = asked.query == query;
        let folded = query.to_lowercase();
        rows.iter()
            .map(String::as_str)
            .filter(|row| same || row.to_lowercase().starts_with(&folded))
            .collect()
    }

    /// The name of the engine that answered. Only built-in ones are asked.
    pub(super) fn answered_by(&self) -> &'static str {
        self.answer
            .as_ref()
            .map_or("", |(asked, _)| asked.engine.label(&[]))
    }

    /// The address bar opened with text of its own and an empty history.
    pub(super) fn begin(&mut self) {
        self.edited = None;
        self.place = None;
        self.withheld.clear();
        self.history_withheld = None;
        self.composing_in = None;
    }

    fn set_answer(&mut self, answer: Option<(Wanted, Vec<String>)>) -> bool {
        if self.answer == answer {
            return false;
        }
        self.answer = answer;
        self.revision += 1;
        true
    }
}

/// The text one redo would bring back, or nothing.
fn next_redo(input: &TextEdit) -> String {
    if input.history_len().1 == 0 {
        return String::new();
    }
    let mut input = input.clone();
    input.redo();
    input.text.trim().to_owned()
}

impl AppState {
    /// The user edited the text in the address bar, so what it says now may be asked for.
    pub(super) fn note_omnibox_edit(&mut self) {
        let here = self.omnibox_place();
        let text = self.omnibox.input.text.trim();
        let (_, undone) = self.omnibox.input.history_len();
        let state = &mut self.search_suggestions;
        if state.composing_in.is_some_and(|began| began != here) {
            state.withheld = vec![text.to_owned()];
            state.history_withheld.get_or_insert_default();
        }
        let from_history = state.history_withheld.as_mut().is_some_and(|redo| {
            let before = std::mem::replace(redo, next_redo(&self.omnibox.input));
            undone > 0 || before == text
        });
        let withheld = from_history || state.withheld.iter().any(|typed| typed == text);
        state.edited = (!withheld).then_some(here);
        if !withheld {
            state.withheld.clear();
        }
    }

    /// The text in the address bar came from another scope, profile or space, not from an edit.
    /// `typed` is what the user wrote for a search engine whose keyword is back in the text.
    pub(super) fn withhold_from_suggestions(&mut self, typed: Option<String>) {
        let text = self.omnibox.input.text.trim().to_owned();
        let state = &mut self.search_suggestions;
        state.edited = None;
        state.withheld = typed.into_iter().chain([text]).collect();
        state.history_withheld = Some(next_redo(&self.omnibox.input));
    }

    /// Whether the text was edited where the address bar is now, since the last poll. Text that
    /// was in it when it moved is withheld.
    fn take_suggestion_edit(&mut self) -> bool {
        let here = self.omnibox_place();
        let open = self.omnibox.open;
        let state = &mut self.search_suggestions;
        let edited = state.edited.take();
        let before = std::mem::replace(&mut state.place, open.then_some(here));
        if before != Some(here) {
            state.engine = None;
        }
        if open && [before, edited].into_iter().flatten().any(|at| at != here) {
            // The move may have ended a search engine's scope and withheld what was typed for it.
            let withheld = std::mem::take(&mut state.withheld);
            self.withhold_from_suggestions(None);
            let state = &mut self.search_suggestions;
            state.withheld.extend(withheld);
            if edited == Some(here) {
                state.withheld.clear();
            }
        }
        edited == Some(here)
    }

    pub(crate) fn set_search_suggestions(&mut self, enabled: bool) {
        if self.settings.search_suggestions == enabled {
            return;
        }
        self.settings.search_suggestions = enabled;
        self.save_setting(elaris_core::settings::SettingsChange::SearchSuggestions(
            enabled,
        ));
    }

    /// What may be asked for the text in the address bar, if anything. Runs each frame, so what
    /// needs no other profile's settings is ruled out first.
    fn wanted_search_suggestions(&mut self) -> Option<Wanted> {
        let query = self.omnibox.query().trim();
        let profile = self.omnibox_profile();
        if !self.omnibox.open
            || self.browser.private
            || !matches!(self.omnibox.scope, Scope::All | Scope::Engine)
            || !self.search_suggestions_of(profile)
            || !sendable(query)
        {
            return None;
        }
        let query = query.to_owned();
        let engine = self.suggestion_engine(profile)?;
        address::suggestions_url(engine, &query)?;
        Some(Wanted {
            profile,
            engine,
            query,
        })
    }

    /// The engine the address bar searches with.
    fn suggestion_engine(&mut self, profile: ProfileId) -> Option<SearchEngine> {
        let engine = |state: &Self| state.omnibox_engine().map(|(_, engine)| engine);
        let Some(settings_revision) = self.other_settings_revision(profile) else {
            return engine(self);
        };
        let spaces = self.browser.spaces();
        let space = spaces.get(self.browser.active_space());
        let basis = EngineBasis {
            space_engine: space.and_then(|space| space.search_engine.clone()),
            typed: self.omnibox.engine().cloned(),
            settings_revision,
        };
        if let Some((known, engine)) = &self.search_suggestions.engine
            && *known == basis
        {
            return *engine;
        }
        let engine = engine(self);
        self.search_suggestions.engine = Some((basis, engine));
        engine
    }

    /// Asks once typing pauses and takes in the answer. Runs each frame, so closing the address
    /// bar, turning the setting off or changing engine ends a request whatever caused it. Only an
    /// edit starts one, and not for text whose answer is still here. Returns whether the answer
    /// changed.
    pub(super) fn poll_search_suggestions(&mut self, now: Instant, tx: &mut Tx) -> bool {
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

        self.search_suggestions.composing_in = self.omnibox.input.is_composing().then(|| {
            let began = self.search_suggestions.composing_in;
            began.unwrap_or_else(|| self.omnibox_place())
        });
        let edited = self.take_suggestion_edit();
        let wanted = self.wanted_search_suggestions();
        let mut changed = false;
        let session = self.search_suggestions.session;
        let done = session.is_some_and(|profile| {
            !self.omnibox.open
                || self.omnibox.query().trim().is_empty()
                || self.omnibox_profile() != profile
        });
        let stopped = self.search_suggestions.wanted != wanted
            && matches!(self.search_suggestions.phase, Phase::Asked(_));
        if done || stopped {
            self.end_suggestion_request(!done);
        }
        if done {
            self.search_suggestions.session = None;
        }
        if self.search_suggestions.wanted != wanted {
            let state = &mut self.search_suggestions;
            // Another engine's or profile's answer, or one to text that is gone, is not kept.
            let target = wanted.as_ref().map(Wanted::target);
            if state.answer.as_ref().map(|(asked, _)| asked.target()) != target {
                changed = state.set_answer(None);
            }
            let answered = state.answer.as_ref().map(|(asked, _)| asked) == wanted.as_ref();
            state.phase = if edited && wanted.is_some() && !answered {
                Phase::Due(now + DEBOUNCE)
            } else {
                Phase::Settled
            };
            state.wanted = wanted;
        }
        match self.search_suggestions.phase {
            Phase::Settled => {}
            Phase::Due(at) if now < at => tx.wake_after(at - now),
            Phase::Due(_) => {
                let id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
                self.ask_for_suggestions(id);
                self.search_suggestions.phase = Phase::Asked(id);
            }
            Phase::Asked(id) => {
                let state = &mut self.search_suggestions;
                if let Some(body) = state.reply.take(id) {
                    state.phase = Phase::Settled;
                    let answer = state.wanted.clone().map(|wanted| (wanted, parse(&body)));
                    // A suggestion being chosen with the arrows or pointer stays what it was.
                    let selected = self.omnibox.selected;
                    if self
                        .suggestions()
                        .get(selected)
                        .is_none_or(|row| row.section != Section::SearchSuggestions)
                    {
                        changed |= self.search_suggestions.set_answer(answer);
                    }
                }
            }
        }
        changed
    }

    /// Asks from the session of the profile the text was typed in.
    fn ask_for_suggestions(&mut self, id: u64) {
        let Some(wanted) = &self.search_suggestions.wanted else {
            return;
        };
        if let Some(engine) = self.browser.profile_engine(wanted.profile) {
            engine.send(Command::SearchSuggestions(SuggestionRequest {
                id,
                url: address::suggestions_url(wanted.engine, &wanted.query),
                more: true,
                reply: self.search_suggestions.reply.clone(),
            }));
        }
        self.search_suggestions.session = Some(wanted.profile);
    }

    /// Ends what is asked or due when the window closes, since macOS keeps the state of a closed
    /// window, and lets go of the session.
    pub(super) fn close_search_suggestions(&mut self) {
        if self.search_suggestions.session.is_some() {
            self.end_suggestion_request(false);
        }
        self.search_suggestions = SearchSuggestions::default();
    }

    /// Ends the running request, whichever session it is in, and lets go of the session unless
    /// `more` may follow. The profile that asked may have left this window since, so the space's
    /// own handle carries this.
    fn end_suggestion_request(&self, more: bool) {
        self.browser
            .send_engine(Command::SearchSuggestions(SuggestionRequest {
                id: 0,
                url: None,
                more,
                reply: self.search_suggestions.reply.clone(),
            }));
    }
}

/// Whether text may leave the browser before Enter: a search, without the signs that addresses, file
/// paths and account names are written with, wherever they are in it. A colon may only end a word.
fn sendable(query: &str) -> bool {
    matches!(
        omnibox::destination_for_input(query),
        Ok(Destination::Search(_))
    ) && query.chars().count() <= MAX_QUERY_CHARS
        && !query.contains(['/', '\\', '@'])
        && query
            .split_whitespace()
            .all(|word| !word.trim_end_matches(':').contains(':'))
}

/// The suggestions in an OpenSearch answer, `["typed", ["first", "second"], …]`. Anything else is
/// none, since the answer comes from outside.
fn parse(body: &str) -> Vec<String> {
    let Ok(answer) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut rows: Vec<String> = Vec::new();
    let found = answer.get(1).and_then(serde_json::Value::as_array);
    for text in found
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
    {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        // Google also suggests addresses, which a search row would look up instead of open.
        if text.is_empty()
            || text.chars().count() > MAX_SUGGESTION_CHARS
            || text.contains("://")
            || text.chars().any(hidden)
            || rows.iter().any(|row| row.eq_ignore_ascii_case(&text))
        {
            continue;
        }
        rows.push(text);
        // One more than fits, since the typed text is often among them and is not shown twice.
        if rows.len() > MAX_SUGGESTIONS {
            break;
        }
    }
    rows
}

/// Characters that could make a row read as something other than what it searches for.
fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests;
