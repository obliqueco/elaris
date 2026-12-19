// SPDX-License-Identifier: GPL-3.0-only

//! Settings search: local matching over the entries and the keyboard shortcuts.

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
pub(super) struct Fields<'a> {
    pub(super) title: &'a str,
    pub(super) keywords: &'a [&'a str],
    pub(super) description: &'a str,
    pub(super) category: &'a str,
}

const TITLE_WORD: u32 = 8;
const TITLE: u32 = 5;
const KEYWORD: u32 = 3;
const CATEGORY: u32 = 2;
const DESCRIPTION: u32 = 1;

/// The words of a query, lower-cased.
pub(super) fn tokens(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// How well `fields` match: every word of the query must match somewhere, and a word that starts a
/// word of the title counts most. `None` when any word matches nothing.
pub(super) fn score(tokens: &[String], fields: &Fields) -> Option<u32> {
    if tokens.is_empty() {
        return None;
    }
    let title = fields.title.to_lowercase();
    let description = fields.description.to_lowercase();
    let category = fields.category.to_lowercase();
    let mut total = 0;
    for token in tokens {
        let best = if title
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(token.as_str()))
        {
            TITLE_WORD
        } else if title.contains(token.as_str()) {
            TITLE
        } else if fields
            .keywords
            .iter()
            .any(|keyword| keyword.to_lowercase().contains(token.as_str()))
        {
            KEYWORD
        } else if category.contains(token.as_str()) {
            CATEGORY
        } else if description.contains(token.as_str()) {
            DESCRIPTION
        } else {
            return None;
        };
        total += best;
    }
    // Prefer exact titles to longer titles sharing all of the same word prefixes.
    total += u32::from(
        title
            .split_whitespace()
            .eq(tokens.iter().map(String::as_str)),
    );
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
        for entry in category.entries.iter().filter(|e| (e.visible)(state)) {
            let fields = Fields {
                title: entry.title,
                keywords: entry.keywords,
                description: entry.description,
                category: category.nav.title,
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
fn append_shortcuts(tokens: &[String], categories: &[Category], hits: &mut Vec<(u32, Hit)>) {
    let Some(keyboard) = categories
        .iter()
        .find(|category| category.nav.key == super::KEYBOARD_CATEGORY)
    else {
        return;
    };
    hits.extend(
        crate::shortcuts::settings_list()
            .iter()
            .filter_map(|(group, shortcut, title)| {
                let name = shortcut.name()?;
                let fields = Fields {
                    title,
                    keywords: &["shortcut", "key", "binding", "hotkey"],
                    description: group,
                    category: keyboard.nav.title,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fields<'a>(title: &'a str, keywords: &'a [&'a str], description: &'a str) -> Fields<'a> {
        Fields {
            title,
            keywords,
            description,
            category: "Privacy & security",
        }
    }

    #[test]
    fn exact_titles_win_over_longer_prefix_matches() {
        let query = tokens("  Dark   mode ");
        let exact = score(&query, &fields("Dark mode", &[], "")).unwrap();
        let prefix = score(&query, &fields("Dark mode exceptions", &[], "")).unwrap();
        assert!(exact > prefix);
    }

    #[test]
    fn every_word_must_match() {
        let tokens = tokens("clear data");
        assert!(score(&tokens, &fields("Clear browsing data", &[], "")).is_some());
        assert!(score(&tokens, &fields("Clear history", &[], "")).is_none());
    }

    #[test]
    fn a_title_word_outranks_a_description_mention() {
        let tokens = tokens("zoom");
        let title = score(&tokens, &fields("Default page zoom", &[], "")).unwrap();
        let description = score(&tokens, &fields("Pages", &[], "Sets the zoom")).unwrap();
        assert!(title > description);
    }

    #[test]
    fn keywords_and_category_names_match() {
        assert!(score(&tokens("cookies"), &fields("Site data", &["cookies"], "")).is_some());
        assert!(score(&tokens("privacy"), &fields("Site data", &[], "")).is_some());
    }

    #[test]
    fn matching_ignores_case_and_an_empty_query_matches_nothing() {
        assert!(score(&tokens("DARK"), &fields("Force dark mode", &[], "")).is_some());
        assert!(score(&tokens("   "), &fields("Force dark mode", &[], "")).is_none());
    }
}
