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

use elaris_ui::Tx;

use super::AppState;
use crate::engine::{Command, SuggestionReply, SuggestionRequest};
use crate::omnibox::{self, Scope, Section};
use elaris_core::address::{self, Destination, SearchEngine};
use elaris_core::context::ProfileId;
use elaris_session::spaces::SpaceId;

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
    /// The user edited the text since the last poll. Only that asks.
    edited: bool,
    /// What was typed for a search engine whose keyword is back in the text, until the next edit.
    /// Undoing the keyword leaves this, and it was not typed for the default engine.
    withheld: Option<String>,
    /// The profile and space an input method began composing a word in. One it commits in another
    /// was not typed for the engine there.
    composing_in: Option<(ProfileId, SpaceId)>,
    wanted: Option<Wanted>,
    phase: Phase,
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

    fn set_answer(&mut self, answer: Option<(Wanted, Vec<String>)>) -> bool {
        if self.answer == answer {
            return false;
        }
        self.answer = answer;
        self.revision += 1;
        true
    }
}

impl AppState {
    /// The user edited the text in the address bar, so what it says now may be asked for.
    pub(super) fn note_omnibox_edit(&mut self) {
        let here = self.composition_place();
        let text = self.omnibox.input.text.trim();
        let state = &mut self.search_suggestions;
        if state.composing_in.is_some_and(|began| began != here) {
            state.withheld = Some(text.to_owned());
        }
        state.edited = state.withheld.as_deref() != Some(text);
        if state.edited {
            state.withheld = None;
        }
    }

    fn composition_place(&self) -> (ProfileId, SpaceId) {
        (self.omnibox_profile(), self.browser.active_space())
    }

    /// The text in the address bar came from another scope or profile, not from an edit. `typed` is
    /// what the user wrote for the search engine being left, which may be one that is never sent any.
    pub(super) fn withhold_from_suggestions(&mut self, typed: Option<String>) {
        self.search_suggestions.edited = false;
        if typed.is_some() {
            self.search_suggestions.withheld = typed;
        }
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

    /// What may be asked for the text in the address bar, if anything. Runs each frame, and another
    /// profile's settings are a copy, so what needs none is ruled out first.
    fn wanted_search_suggestions(&self) -> Option<Wanted> {
        let query = self.omnibox.query().trim();
        if !self.omnibox.open
            || self.browser.private
            || query.is_empty()
            || !matches!(self.omnibox.scope, Scope::All | Scope::Engine)
        {
            return None;
        }
        let (settings, engine) = self.omnibox_engine()?;
        if !settings.search_suggestions {
            return None;
        }
        address::suggestions_url(engine, query)?;
        sendable(query).then(|| Wanted {
            profile: self.omnibox_profile(),
            engine,
            query: query.to_owned(),
        })
    }

    /// Asks once typing pauses and takes in the answer. Runs each frame, so closing the address
    /// bar, turning the setting off or changing engine ends a request whatever caused it. Only an
    /// edit starts one, and not for text whose answer is still here. Returns whether the answer
    /// changed.
    pub(super) fn poll_search_suggestions(&mut self, now: Instant, tx: &mut Tx) -> bool {
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

        self.search_suggestions.composing_in = self.omnibox.input.is_composing().then(|| {
            let began = self.search_suggestions.composing_in;
            began.unwrap_or_else(|| self.composition_place())
        });
        let wanted = self.wanted_search_suggestions();
        let edited = std::mem::take(&mut self.search_suggestions.edited);
        let mut changed = false;
        if self.search_suggestions.wanted != wanted {
            if matches!(self.search_suggestions.phase, Phase::Asked(_)) {
                self.end_suggestion_request();
            }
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
    fn ask_for_suggestions(&self, id: u64) {
        let Some(wanted) = &self.search_suggestions.wanted else {
            return;
        };
        if let Some(engine) = self.browser.profile_engine(wanted.profile) {
            engine.send(Command::SearchSuggestions(SuggestionRequest {
                id,
                url: address::suggestions_url(wanted.engine, &wanted.query),
                reply: self.search_suggestions.reply.clone(),
            }));
        }
    }

    /// Ends the running request, whichever session it is in. The profile that asked may have left
    /// this window since, so the space's own handle carries this.
    fn end_suggestion_request(&self) {
        self.browser
            .send_engine(Command::SearchSuggestions(SuggestionRequest {
                id: 0,
                url: None,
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
