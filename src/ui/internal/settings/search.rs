// SPDX-License-Identifier: GPL-3.0-only

//! Settings search: local matching over the entries and the keyboard shortcuts.

use std::borrow::Cow;
use std::cell::LazyCell;

use crate::app::AppState;

use super::entry::Category;

/// Where a result leads.
pub(super) struct Hit {
    pub(super) category: &'static str,
    pub(super) category_title: &'static str,
    pub(super) title: &'static str,
    pub(super) detail: &'static str,
    /// The key of the row to scroll to and highlight.
    pub(super) target: String,
}

/// What a query is matched against.
struct Fields<'a> {
    title: &'a str,
    keywords: &'a [&'a str],
    description: &'a str,
    lowercase_category: &'a str,
}

const TITLE_WORD: u32 = 8;
const TITLE: u32 = 5;
const KEYWORD: u32 = 3;
const CATEGORY: u32 = 2;
const DESCRIPTION: u32 = 1;

fn lowercase(text: &str) -> Cow<'_, str> {
    if text
        .bytes()
        .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
    {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase())
    }
}

/// The words of a query, lower-cased.
fn tokens(query: &str) -> Vec<Cow<'_, str>> {
    query.split_whitespace().map(lowercase).collect()
}

/// How well `fields` match: every word of the query must match somewhere, and a word that starts a
/// word of the title counts most. `None` when any word matches nothing.
fn score(tokens: &[Cow<'_, str>], fields: &Fields) -> Option<u32> {
    if tokens.is_empty() {
        return None;
    }
    let title = lowercase(fields.title);
    let description = LazyCell::new(|| lowercase(fields.description));
    let mut total = 0;
    for token in tokens {
        let token: &str = token.as_ref();
        let best = if title
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(token))
        {
            TITLE_WORD
        } else if title.contains(token) {
            TITLE
        } else if fields
            .keywords
            .iter()
            .any(|keyword| lowercase(keyword).contains(token))
        {
            KEYWORD
        } else if fields.lowercase_category.contains(token) {
            CATEGORY
        } else if description.contains(token) {
            DESCRIPTION
        } else {
            return None;
        };
        total += best;
    }
    // Prefer exact titles to longer titles sharing all of the same word prefixes.
    total += u32::from(title.split_whitespace().eq(tokens));
    Some(total)
}

/// Settings and shortcuts matching `query`, best first. Entries a setting currently hides don't
/// appear, since their rows aren't on the page to open.
pub(super) fn search(query: &str, state: &AppState, categories: &[Category]) -> Vec<Hit> {
    let tokens = tokens(query);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u32, Hit)> = Vec::new();
    for category in categories {
        let lowercase_category = LazyCell::new(|| lowercase(category.nav.title));
        for entry in category.entries.iter().filter(|e| (e.visible)(state)) {
            let fields = Fields {
                title: entry.title,
                keywords: entry.keywords,
                description: entry.description,
                lowercase_category: &lowercase_category,
            };
            if let Some(score) = score(&tokens, &fields) {
                hits.push((
                    score,
                    Hit {
                        category: category.nav.key,
                        category_title: category.nav.title,
                        title: entry.title,
                        detail: entry.description,
                        target: entry.key(),
                    },
                ));
            }
        }
    }
    append_shortcuts(&tokens, categories, &mut hits);
    // Stable, so equal scores keep page order.
    hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    hits.into_iter().map(|(_, hit)| hit).collect()
}

/// Shortcuts come from the keymap's own list at query time, so a new action is searchable without
/// another definition here.
fn append_shortcuts(tokens: &[Cow<'_, str>], categories: &[Category], hits: &mut Vec<(u32, Hit)>) {
    let Some(keyboard) = categories
        .iter()
        .find(|category| category.nav.key == super::KEYBOARD_CATEGORY)
    else {
        return;
    };
    let lowercase_category = lowercase(keyboard.nav.title);
    hits.extend(
        crate::shortcuts::settings_list()
            .iter()
            .filter_map(|(group, shortcut, title)| {
                let name = shortcut.name()?;
                let fields = Fields {
                    title,
                    keywords: &["shortcut", "key", "binding", "hotkey"],
                    description: group,
                    lowercase_category: &lowercase_category,
                };
                let score = score(tokens, &fields)?;
                Some((
                    score,
                    Hit {
                        category: keyboard.nav.key,
                        category_title: keyboard.nav.title,
                        title,
                        detail: group,
                        target: format!("shortcut-{name}"),
                    },
                ))
            }),
    );
}
