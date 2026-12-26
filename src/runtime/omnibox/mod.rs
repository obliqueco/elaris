// SPDX-License-Identifier: GPL-3.0-only

//! Omnibox state, typed actions, and deterministic suggestions from local browser data, followed by
//! what the search engine last suggested when the user turned that on.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

mod addresses;
mod editor;
pub(crate) use addresses::{Navigation, compact_address, destination_for_input, editing_address};
pub(crate) use editor::{Completion, Mode, Scope, State};

use crate::shortcuts::{self, Shortcut};
use crate::tab::{Tab, TabId};
use elaris_core::address::{self, Destination};
use elaris_core::history::Entry as HistoryEntry;

const MAX_HISTORY_SUGGESTIONS: usize = 3;
const MAX_BOOKMARK_SUGGESTIONS: usize = 3;
/// How many rows the omnibox lists, unless search suggestions need [`MIN_SEARCH_SUGGESTIONS`].
const MAX_SUGGESTIONS: usize = 8;
const MIN_SEARCH_SUGGESTIONS: usize = 3;
const MAX_SEARCH_SUGGESTIONS: usize = 5;
/// How many bookmarks the bookmarks scope lists at once.
const MAX_BOOKMARK_SCOPE_RESULTS: usize = 50;
/// How much must be typed before a bookmarked site becomes the top hit, so one letter never
/// takes over Enter.
const MIN_TOP_HIT_LENGTH: usize = 2;

/// Links in a folder share its path and the text used to search it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BookmarkPath {
    label: String,
    folded: String,
}

impl BookmarkPath {
    pub(crate) fn new(label: String) -> Rc<Self> {
        Rc::new(Self {
            folded: label.to_lowercase(),
            label,
        })
    }
}

/// Fold once per bookmark revision, keeping the original spelling for display and navigation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BookmarkHint {
    title: String,
    url: String,
    folders: Rc<BookmarkPath>,
    folded_title: Box<str>,
    // Most addresses are already lowercase.
    folded_url: Option<Box<str>>,
}

impl BookmarkHint {
    pub(crate) fn new(title: &str, url: &str, folders: Rc<BookmarkPath>) -> Self {
        Self {
            title: title.to_owned(),
            url: url.to_owned(),
            folders,
            folded_title: title.to_lowercase().into_boxed_str(),
            folded_url: url
                .bytes()
                .any(|byte| byte.is_ascii_uppercase())
                .then(|| url.to_ascii_lowercase().into_boxed_str()),
        }
    }
}

/// How well a bookmark matches, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BookmarkMatch {
    /// Its site starts with the whole query: the top hit.
    Site,
    /// Its title starts with the query.
    Title,
    /// Every word starts a word of its title, site, address or folders.
    Words,
    /// The query appears somewhere in its address.
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Navigate,
    Bookmarks,
    Recent,
    QuickActions,
    /// What the search engine suggests. Always last, so rows that arrive late move no other.
    SearchSuggestions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    Search,
    Page,
    History,
    Bookmark,
    NewTab,
    Reload,
    Close,
    Sidebar,
    Settings,
    Command,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Navigate(String),
    Search(String),
    SwitchTab(TabId),
    VisitRecent(String),
    NewTab,
    ReloadPage,
    CloseTab,
    ToggleSidebar,
    OpenSettings,
    OpenHistory,
    OpenBookmarks,
    /// A command palette entry: runs the browser shortcut as its key would.
    RunCommand(Shortcut),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Suggestion {
    pub(crate) section: Section,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) glyph: Glyph,
    pub(crate) action: Action,
}

/// A short list built only from the input, currently open tabs, bookmarks, and locally recorded
/// visits.
pub(crate) fn suggestions(
    query: &str,
    tabs: &[&Tab],
    bookmarks: &[BookmarkHint],
    history: &[HistoryEntry],
    completion: Option<&Completion>,
    sidebar_collapsed: bool,
    search_engine: &str,
) -> Vec<Suggestion> {
    let query = query.trim();
    let mut suggestions = Vec::new();
    let open_urls: HashSet<&str> = tabs.iter().map(|tab| tab.url.as_str()).collect();
    let history_visits = if query.is_empty() {
        HashMap::new()
    } else {
        visit_counts(history)
    };

    if !query.is_empty()
        && let Ok(destination) = destination_for_input(query)
    {
        match destination {
            Destination::Url(url) => {
                let shown = editing_address(&url);
                let label = if shown == url { query } else { shown.as_ref() };
                suggestions.push(Suggestion {
                    section: Section::Navigate,
                    title: format!("Open {label}"),
                    detail: display_host(&shown).to_owned(),
                    glyph: Glyph::Page,
                    action: Action::Navigate(url),
                });
            }
            Destination::Search(query) => suggestions.push(Suggestion {
                section: Section::Navigate,
                title: query.clone(),
                detail: search_engine.to_owned(),
                glyph: Glyph::Search,
                action: Action::Search(query),
            }),
        }
    }

    let folded = query.to_lowercase();

    // Bookmarks come only for something typed, ahead of plain visits. A bookmark whose site
    // starts with what was typed is the top hit, so Enter opens it.
    let parts: Vec<_> = folded.split_whitespace().collect();
    let mut matching_bookmarks = Vec::with_capacity(MAX_BOOKMARK_SUGGESTIONS);
    for bookmark in bookmarks
        .iter()
        .take(if query.is_empty() { 0 } else { bookmarks.len() })
        .filter(|bookmark| !open_urls.contains(bookmark.url.as_str()))
    {
        let Some(score) = bookmark_score(&folded, &parts, bookmark) else {
            continue;
        };
        let visits = history_visits
            .get(bookmark.url.as_str())
            .copied()
            .unwrap_or_default();
        let at = matching_bookmarks.partition_point(|&(other, count, _)| {
            other < score || (other == score && count >= visits)
        });
        if at < MAX_BOOKMARK_SUGGESTIONS {
            if matching_bookmarks.len() == MAX_BOOKMARK_SUGGESTIONS {
                matching_bookmarks.pop();
            }
            matching_bookmarks.insert(at, (score, visits, bookmark));
            // With no visit counts, later sites can only tie these in tree order.
            if history_visits.is_empty()
                && matching_bookmarks.len() == MAX_BOOKMARK_SUGGESTIONS
                && matching_bookmarks
                    .last()
                    .is_some_and(|entry| entry.0 == BookmarkMatch::Site)
            {
                break;
            }
        }
    }
    let shown_bookmarks: HashSet<&str> = matching_bookmarks
        .iter()
        .map(|(_, _, bookmark)| bookmark.url.as_str())
        .collect();
    let suggestion = |bookmark: &BookmarkHint, section| Suggestion {
        section,
        title: if bookmark.title.is_empty() {
            bookmark.url.clone()
        } else {
            bookmark.title.clone()
        },
        detail: site_detail(&bookmark.title, &bookmark.url),
        glyph: Glyph::Bookmark,
        action: Action::VisitRecent(bookmark.url.clone()),
    };
    let mut rest = matching_bookmarks.iter();
    if let Some((score, _, bookmark)) = matching_bookmarks.first()
        && *score == BookmarkMatch::Site
        && folded.chars().count() >= MIN_TOP_HIT_LENGTH
    {
        rest.next();
        let top = suggestion(bookmark, Section::Navigate);
        // A typed address that leads to the same page needs no second row.
        suggestions.retain(|existing| {
            !matches!(&existing.action, Action::Navigate(url) if same_page(url, &bookmark.url))
        });
        suggestions.insert(0, top);
    }
    suggestions.extend(rest.map(|(_, _, bookmark)| suggestion(bookmark, Section::Bookmarks)));

    let mut matching_history: Vec<_> = history
        .iter()
        .filter(|entry| !open_urls.contains(entry.url.as_str()))
        .filter(|entry| !shown_bookmarks.contains(entry.url.as_str()))
        .filter_map(|entry| {
            match_score(&folded, &entry.title, &entry.url).map(|score| (score, entry))
        })
        .collect();
    matching_history.sort_by(|(left_score, left), (right_score, right)| {
        left_score
            .cmp(right_score)
            .then_with(|| right.visit_count.cmp(&left.visit_count))
            .then_with(|| right.last_visited.cmp(&left.last_visited))
    });
    // Pages that read the same on the same site, like repeated searches, show once.
    let mut shown_pages = HashSet::new();
    suggestions.extend(
        matching_history
            .into_iter()
            .filter(|(_, entry)| {
                shown_pages.insert((
                    entry.title.to_lowercase(),
                    address::host_for_address(&entry.url),
                ))
            })
            .take(MAX_HISTORY_SUGGESTIONS)
            .map(|(_, entry)| Suggestion {
                section: Section::Recent,
                title: entry.title.clone(),
                detail: site_detail(&entry.title, &entry.url),
                glyph: Glyph::History,
                action: Action::VisitRecent(entry.url.clone()),
            }),
    );

    let actions = [
        (
            "New Tab",
            "Search or type a URL",
            Glyph::NewTab,
            Action::NewTab,
        ),
        (
            "Reload Page",
            "Reload the active page",
            Glyph::Reload,
            Action::ReloadPage,
        ),
        (
            "Close Tab",
            "Close the active tab",
            Glyph::Close,
            Action::CloseTab,
        ),
        (
            if sidebar_collapsed {
                "Show Sidebar"
            } else {
                "Hide Sidebar"
            },
            "Toggle the sidebar",
            Glyph::Sidebar,
            Action::ToggleSidebar,
        ),
        (
            "Settings",
            "Open the settings page",
            Glyph::Settings,
            Action::OpenSettings,
        ),
        (
            "History",
            "Open the history page",
            Glyph::History,
            Action::OpenHistory,
        ),
        (
            "Bookmarks",
            "Open the bookmarks page",
            Glyph::Bookmark,
            Action::OpenBookmarks,
        ),
    ];
    suggestions.extend(
        actions
            .into_iter()
            .filter(|(title, _, _, action)| {
                !query.is_empty()
                    && action_matches(&folded, &[title])
                    && (!tabs.is_empty()
                        || !matches!(action, Action::CloseTab | Action::ReloadPage))
            })
            .map(|(title, detail, glyph, action)| Suggestion {
                section: Section::QuickActions,
                title: title.to_owned(),
                detail: detail.to_owned(),
                glyph,
                action,
            }),
    );
    // The site completing what was typed leads, so Enter opens it; the search for what was
    // typed follows.
    if let Some(completion) = completion {
        suggestions.retain(|existing| {
            !matches!(&existing.action, Action::Navigate(url) | Action::VisitRecent(url)
                if same_page(url, &completion.url))
        });
        suggestions.insert(
            0,
            Suggestion {
                section: Section::Navigate,
                title: completion.title.clone(),
                detail: site_detail(&completion.title, &completion.url),
                glyph: Glyph::Page,
                action: Action::Navigate(completion.url.clone()),
            },
        );
    }
    suggestions.truncate(MAX_SUGGESTIONS);
    suggestions
}

/// Adds what the search engine suggested after the local rows, leaving out what they already search
/// for. With no local row there is nothing for Enter to do yet, and a suggestion must not become it.
pub(crate) fn add_search_suggestions(rows: &mut Vec<Suggestion>, query: &str, found: &[&str]) {
    if rows.is_empty() {
        return;
    }
    let room = MAX_SUGGESTIONS
        .saturating_sub(rows.len())
        .clamp(MIN_SEARCH_SUGGESTIONS, MAX_SEARCH_SUGGESTIONS);
    let typed = query.to_lowercase();
    rows.extend(
        found
            .iter()
            .filter(|text| text.to_lowercase() != typed)
            .take(room)
            .map(|&text| Suggestion {
                section: Section::SearchSuggestions,
                title: text.to_owned(),
                detail: String::new(),
                glyph: Glyph::Search,
                action: Action::Search(text.to_owned()),
            }),
    );
}

/// The engine scope's only row: the search itself, once there is something to search for.
pub(crate) fn engine_suggestions(query: &str, search_engine: &str) -> Vec<Suggestion> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    vec![Suggestion {
        section: Section::Navigate,
        title: query.to_owned(),
        detail: search_engine.to_owned(),
        glyph: Glyph::Search,
        action: Action::Search(query.to_owned()),
    }]
}

/// Bookmarks alone, for the bookmarks scope: every one when nothing is typed, most visited
/// first, otherwise the best matches. An open bookmark switches to its tab.
pub(crate) fn bookmark_suggestions(
    query: &str,
    tabs: &[&Tab],
    bookmarks: &[BookmarkHint],
    history: &[HistoryEntry],
) -> Vec<Suggestion> {
    let folded = query.trim().to_lowercase();
    let parts: Vec<_> = folded.split_whitespace().collect();
    let history_visits = visit_counts(history);
    let mut open_tabs: HashMap<&str, &Tab> = HashMap::with_capacity(tabs.len());
    for tab in tabs {
        open_tabs.entry(tab.url.as_str()).or_insert(*tab);
    }
    let mut matching: Vec<_> = bookmarks
        .iter()
        .enumerate()
        .filter_map(|(index, bookmark)| {
            let score = if folded.is_empty() {
                BookmarkMatch::Site
            } else {
                bookmark_score(&folded, &parts, bookmark)?
            };
            let visits = history_visits
                .get(bookmark.url.as_str())
                .copied()
                .unwrap_or_default();
            // The index preserves tree order for ties, including at the cutoff.
            Some((
                score,
                std::cmp::Reverse(visits),
                &bookmark.folded_title,
                index,
            ))
        })
        .collect();
    if matching.len() > MAX_BOOKMARK_SCOPE_RESULTS {
        matching.select_nth_unstable(MAX_BOOKMARK_SCOPE_RESULTS);
        matching.truncate(MAX_BOOKMARK_SCOPE_RESULTS);
    }
    matching.sort_unstable();
    matching
        .into_iter()
        .map(|(_, _, _, index)| {
            let bookmark = &bookmarks[index];
            let shown = editing_address(&bookmark.url);
            let host = display_host(&shown);
            let detail = match bookmark.folders.label.as_str() {
                "" => host.to_owned(),
                folders => format!("{folders} · {host}"),
            };
            let action = open_tabs.get(bookmark.url.as_str()).map_or_else(
                || Action::VisitRecent(bookmark.url.clone()),
                |tab| Action::SwitchTab(tab.id()),
            );
            Suggestion {
                section: Section::Bookmarks,
                title: if bookmark.title.is_empty() {
                    bookmark.url.clone()
                } else {
                    bookmark.title.clone()
                },
                detail,
                glyph: Glyph::Bookmark,
                action,
            }
        })
        .collect()
}

/// The command palette's rows: every shortcut the browser has, in Settings order when nothing is
/// typed, otherwise those whose title or group starts each typed word. Each shows its group and
/// its current key, so the palette also teaches the shortcuts.
pub(crate) fn command_suggestions(query: &str) -> Vec<Suggestion> {
    let folded = query.trim().to_ascii_lowercase();
    shortcuts::settings_list()
        .iter()
        .filter(|(group, _, title)| folded.is_empty() || action_matches(&folded, &[title, group]))
        .map(|&(group, shortcut, ref title)| Suggestion {
            section: Section::QuickActions,
            title: title.clone(),
            detail: group.to_owned(),
            glyph: Glyph::Command,
            action: Action::RunCommand(shortcut),
        })
        .collect()
}

fn visit_counts(history: &[HistoryEntry]) -> HashMap<&str, u64> {
    let mut visits = HashMap::with_capacity(history.len());
    for entry in history {
        visits
            .entry(entry.url.as_str())
            .or_insert(entry.visit_count);
    }
    visits
}

fn display_host(url: &str) -> &str {
    let host = address::host_for_address(url);
    host.rsplit_once('@').map_or(host, |(_, name)| name)
}

fn site_detail(title: &str, url: &str) -> String {
    let shown = editing_address(url);
    let host = display_host(&shown);
    if title.eq_ignore_ascii_case(host) {
        String::new()
    } else {
        host.to_owned()
    }
}

fn match_score(query: &str, title: &str, url: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let title = title.to_lowercase();
    let url_lower = editing_address(url).to_ascii_lowercase();
    let domain = address::host_for_address(&url_lower);
    if title == query || domain == query {
        Some(0)
    } else if title.starts_with(query) || domain.starts_with(query) {
        Some(1)
    } else if title.contains(query) || domain.contains(query) {
        Some(2)
    } else if url_lower.contains(query) || (url.contains("xn--") && url.contains(query)) {
        Some(3)
    } else {
        None
    }
}

/// Whether `typed` could be the start of a site's address, long enough to complete.
pub(crate) fn completes(typed: &str) -> bool {
    typed.chars().nth(MIN_TOP_HIT_LENGTH - 1).is_some()
        && typed
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
}

/// The site to complete `typed` to, inline: the most visited site in local history, bookmarks or
/// open tabs whose address starts with it, as "youtube.com/" completes "yout". Only the start of a site's
/// address completes, once [`MIN_TOP_HIT_LENGTH`] characters are typed, so one letter never takes
/// over Enter. A leading "www." is skipped unless typed.
pub(crate) fn site_completion<'a>(
    typed: &str,
    tabs: &[&Tab],
    bookmarks: &[BookmarkHint],
    history: impl IntoIterator<Item = &'a HistoryEntry>,
) -> Option<Completion> {
    if !completes(typed) {
        return None;
    }
    let www = typed.len() >= 4 && typed.as_bytes()[..4].eq_ignore_ascii_case(b"www.");
    // Each site's origin, its visits across its pages, whether it is bookmarked or open in a
    // tab, and its home page's title.
    struct Site<'a> {
        origin: &'a str,
        visits: u64,
        saved: bool,
        home: bool,
        title: Option<&'a str>,
    }
    let mut sites: HashMap<String, Site> = HashMap::new();
    let mut seen = HashSet::new();
    let pages = history
        .into_iter()
        .map(|entry| {
            (
                entry.url.as_str(),
                entry.title.as_str(),
                entry.visit_count,
                false,
            )
        })
        .chain(
            bookmarks
                .iter()
                .map(|bookmark| (bookmark.url.as_str(), bookmark.title.as_str(), 0, true)),
        )
        .chain(
            tabs.iter()
                .map(|tab| (tab.url.as_str(), tab.title.as_str(), 0, true)),
        );
    for (url, title, visits, saved) in pages {
        let Some((scheme, rest)) = url.split_once("://") else {
            continue;
        };
        if !matches!(scheme, "http" | "https") || (!saved && !seen.insert(url)) {
            continue;
        }
        let path_at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..path_at];
        if authority.contains(['@', '\\', '%'])
            || authority
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            continue;
        }
        let origin = &url[..scheme.len() + 3 + path_at];
        let shown = if typed.contains("xn--") {
            Cow::Borrowed(origin)
        } else {
            editing_address(origin)
        };
        let Some((_, host)) = shown.split_once("://") else {
            continue;
        };
        let host = host.trim_end_matches('/');
        let host = if www {
            host
        } else {
            host.strip_prefix("www.").unwrap_or(host)
        };
        if !host
            .get(..typed.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(typed))
        {
            continue;
        }
        let site = sites.entry(host.to_owned()).or_insert(Site {
            origin,
            visits: 0,
            saved: false,
            home: false,
            title: None,
        });
        site.visits = site.visits.saturating_add(visits);
        site.saved |= saved;
        if matches!(&rest[path_at..], "" | "/") {
            site.home = true;
            if site.title.is_none() && !title.is_empty() {
                site.title = Some(title);
            }
        }
    }
    let exact = |host: &str| {
        host.split(':')
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case(typed))
    };
    let (shown, site) = sites
        .into_iter()
        .filter(|(host, site)| site.home || site.saved || site.visits >= 2 || exact(host))
        .max_by(|(left, a), (right, b)| {
            (exact(left), a.visits, a.saved)
                .cmp(&(exact(right), b.visits, b.saved))
                .then_with(|| right.len().cmp(&left.len()))
                .then_with(|| right.cmp(left))
        })?;
    Some(Completion {
        rest: format!("{}/", &shown[typed.len()..]),
        url: format!("{}/", site.origin),
        title: site.title.unwrap_or(&shown).to_owned(),
    })
}

/// Whether two addresses differ only by scheme, a leading "www." or a trailing slash.
fn same_page(left: &str, right: &str) -> bool {
    let page = |url: &str| {
        let url = url.to_ascii_lowercase();
        let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
        let rest = rest.strip_prefix("www.").unwrap_or(rest);
        rest.trim_end_matches('/').to_owned()
    };
    page(left) == page(right)
}

/// How a bookmark matches the lower-cased query, if it does.
fn bookmark_score(query: &str, parts: &[&str], bookmark: &BookmarkHint) -> Option<BookmarkMatch> {
    let shown = (!query.contains("xn--")).then(|| editing_address(&bookmark.url));
    let folded_shown = shown
        .as_deref()
        .filter(|shown| *shown != bookmark.url.as_str())
        .map(str::to_ascii_lowercase);
    let url = folded_shown
        .as_deref()
        .or(bookmark.folded_url.as_deref())
        .unwrap_or(&bookmark.url);
    let address_match = url.contains(query);
    let host = address::host_for_address(url);
    let site = host.strip_prefix("www.").unwrap_or(host);
    if !query.contains(' ') && (site.starts_with(query) || host.starts_with(query)) {
        return Some(BookmarkMatch::Site);
    }
    let title = bookmark.folded_title.as_ref();
    if title.starts_with(query) {
        return Some(BookmarkMatch::Title);
    }
    let fields = [title, bookmark.folders.folded.as_str(), url];
    if parts.iter().all(|&part| {
        fields.iter().any(|field| {
            field.contains(part)
                && field
                    .split(|ch: char| !ch.is_alphanumeric())
                    .any(|word| word.starts_with(part))
        })
    }) {
        return Some(BookmarkMatch::Words);
    }
    address_match.then_some(BookmarkMatch::Address)
}

/// Match word prefixes across fields without joining or lowercasing the catalogue per keystroke.
fn action_matches(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|part| {
        fields.iter().any(|field| {
            field.split_whitespace().any(|word| {
                word.as_bytes()
                    .get(..part.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(part.as_bytes()))
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use elaris_core::context::ProfileId;

    fn tab(id: u64, title: &str, url: &str) -> Tab {
        let mut tab = Tab::new(TabId::from_raw(id), url.to_owned());
        tab.title = title.to_owned();
        tab
    }

    #[test]
    fn search_suggestions_come_last_and_always_have_room() {
        let found = [
            "Query", "query a", "query b", "query c", "query d", "query e", "query f",
        ];
        let titles = |local: usize| {
            let mut rows = engine_suggestions("query", "Google");
            rows.resize(local, rows[0].clone());
            add_search_suggestions(&mut rows, "query", &found);
            assert!(
                rows[..local]
                    .iter()
                    .all(|row| row.section == Section::Navigate)
            );
            rows.split_off(local)
        };
        assert_eq!(titles(1).len(), MAX_SEARCH_SUGGESTIONS);
        assert_eq!(titles(4).len(), 4);
        assert_eq!(titles(8).len(), MIN_SEARCH_SUGGESTIONS);
        assert_eq!(titles(8)[0].title, "query a", "the typed text is left out");
        let mut none = Vec::new();
        add_search_suggestions(&mut none, "query", &found);
        assert!(
            none.is_empty(),
            "a suggestion never becomes what Enter does"
        );
    }

    #[test]
    fn filters_recent_entries_to_real_recorded_visits() {
        let history = vec![
            HistoryEntry {
                url: "https://doc.rust-lang.org/book/".into(),
                title: "Rust Book".into(),
                last_visited: 2,
                visit_count: 1,
            },
            HistoryEntry {
                url: "https://example.com/".into(),
                title: "Example".into(),
                last_visited: 1,
                visit_count: 1,
            },
        ];
        let suggestions = suggestions("rust", &[], &[], &history, None, false, "DuckDuckGo");
        let recent: Vec<_> = suggestions
            .iter()
            .filter(|suggestion| suggestion.section == Section::Recent)
            .collect();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].title, "Rust Book");
    }

    fn hint(title: &str, url: &str, folders: &str) -> BookmarkHint {
        BookmarkHint::new(title, url, BookmarkPath::new(folders.to_owned()))
    }

    fn visit(title: &str, url: &str, visit_count: u64) -> HistoryEntry {
        HistoryEntry {
            url: url.into(),
            title: title.into(),
            last_visited: 1,
            visit_count,
        }
    }

    fn find(query: &str, bookmarks: &[BookmarkHint], history: &[HistoryEntry]) -> Vec<Suggestion> {
        suggestions(query, &[], bookmarks, history, None, false, "DuckDuckGo")
    }

    #[test]
    fn the_bookmarks_scope_lists_only_bookmarks_and_filters_them() {
        let bookmarks = [
            hint("Rust Book", "https://doc.rust-lang.org/book/", "Reading"),
            hint("Example", "https://example.com/", ""),
        ];
        let history = [visit("Example", "https://example.com/", 5)];
        let all = bookmark_suggestions("", &[], &bookmarks, &history);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].title, "Example");
        assert!(all.iter().all(|item| item.section == Section::Bookmarks));
        let found = bookmark_suggestions("reading", &[], &bookmarks, &history);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].detail, "Reading · doc.rust-lang.org");
        let tabs = [tab(3, "Example", "https://example.com/")];
        let open = bookmark_suggestions("exa", &[&tabs[0]], &bookmarks, &[]);
        assert_eq!(open[0].action, Action::SwitchTab(TabId::from_raw(3)));
    }

    #[test]
    fn bookmark_scope_keeps_tree_order_at_the_limit_and_ranks_late_visits() {
        let bookmarks = (0..MAX_BOOKMARK_SCOPE_RESULTS + 5)
            .map(|i| hint("Résumé", &format!("https://EXAMPLE.com/Path/{i}"), "École"))
            .collect::<Vec<_>>();
        let last = bookmarks.last().unwrap();
        let history = [visit("Résumé", &last.url, 9)];
        for query in ["", "exa", "ÉCOLE rés path"] {
            let results = bookmark_suggestions(query, &[], &bookmarks, &history);
            assert_eq!(results.len(), MAX_BOOKMARK_SCOPE_RESULTS);
            let expected = std::iter::once(last).chain(&bookmarks);
            for (result, bookmark) in results.iter().zip(expected) {
                assert_eq!(result.action, Action::VisitRecent(bookmark.url.clone()));
            }
        }
        assert_eq!(
            find("exa", &bookmarks, &history)[0].action,
            Action::VisitRecent(last.url.clone())
        );
    }

    #[test]
    fn bookmarks_lead_history_for_typed_queries_and_hide_their_visits() {
        let bookmarks = [hint("Rust Book", "https://doc.rust-lang.org/book/", "")];
        let history = [
            visit("Rust Book", "https://doc.rust-lang.org/book/", 9),
            visit("Rust", "https://rust-lang.org/", 1),
        ];
        let found = find("rust", &bookmarks, &history);
        let sections: Vec<_> = found
            .iter()
            .filter(|s| matches!(s.section, Section::Bookmarks | Section::Recent))
            .map(|s| (s.section, s.title.as_str()))
            .collect();
        assert_eq!(
            sections,
            [(Section::Bookmarks, "Rust Book"), (Section::Recent, "Rust")]
        );
        assert!(
            find("", &bookmarks, &[])
                .iter()
                .all(|s| s.glyph != Glyph::Bookmark)
        );
    }

    #[test]
    fn a_bookmarked_site_that_starts_with_the_query_is_the_top_hit() {
        let bookmarks = [
            hint("GitHub", "https://www.github.com/", ""),
            hint("BBC News", "https://bbc.co.uk/news", ""),
        ];
        let top = &find("git", &bookmarks, &[])[0];
        assert_eq!(
            (top.section, top.glyph, &top.action),
            (
                Section::Navigate,
                Glyph::Bookmark,
                &Action::VisitRecent("https://www.github.com/".into())
            )
        );
        // A title word is a suggestion, not the top hit, so the search stays first.
        let news = find("news", &bookmarks, &[]);
        assert!(matches!(news[0].action, Action::Search(_)));
        assert!(
            news.iter()
                .any(|s| s.section == Section::Bookmarks && s.title == "BBC News")
        );
        // One letter never takes over Enter.
        assert!(matches!(
            find("g", &bookmarks, &[])[0].action,
            Action::Search(_)
        ));
        // A typed address that is the bookmark is listed once.
        let typed = find("github.com", &bookmarks, &[]);
        assert_eq!(typed[0].glyph, Glyph::Bookmark);
        assert!(
            !typed
                .iter()
                .any(|s| matches!(&s.action, Action::Navigate(url) if url.contains("github")))
        );
    }

    #[test]
    fn every_word_can_name_the_title_site_address_or_folders() {
        let bookmarks = [
            hint("Front page", "https://bbc.co.uk/", "Bookmarks Bar News"),
            hint("Recipes", "https://cooking.example/", "Other Bookmarks"),
        ];
        let found = find("news bbc", &bookmarks, &[]);
        let titles: Vec<_> = found
            .iter()
            .filter(|s| s.glyph == Glyph::Bookmark)
            .map(|s| s.title.as_str())
            .collect();
        assert_eq!(titles, ["Front page"]);
        assert!(
            find("news cooking", &bookmarks, &[])
                .iter()
                .all(|s| s.glyph != Glyph::Bookmark)
        );
    }

    #[test]
    fn a_late_better_bookmark_displaces_only_the_last_tie() {
        let bookmarks = ["one", "two", "three", "four", "five"].map(|name| {
            hint(
                &format!("Docs {name}"),
                &format!("https://{name}.example/"),
                "",
            )
        });
        let history = [visit("Docs five", "https://five.example/", 7)];
        let titles: Vec<_> = find("docs", &bookmarks, &history)
            .into_iter()
            .filter(|s| s.glyph == Glyph::Bookmark)
            .map(|s| s.title)
            .collect();
        assert_eq!(titles, ["Docs five", "Docs one", "Docs two"]);
    }

    #[test]
    fn equally_good_bookmarks_rank_by_visits() {
        let bookmarks = [
            hint("Docs one", "https://one.example/", "Docs"),
            hint("Docs two", "https://two.example/", "Docs"),
        ];
        let history = [visit("Docs two", "https://two.example/", 7)];
        let titles: Vec<_> = find("docs", &bookmarks, &history)
            .into_iter()
            .filter(|s| s.glyph == Glyph::Bookmark)
            .map(|s| s.title)
            .collect();
        assert_eq!(titles, ["Docs two", "Docs one"]);
    }

    #[test]
    fn titles_match_whatever_case_non_ascii_letters_are_typed_in() {
        let bookmarks = [hint("Über uns", "https://firma.example/about", "")];
        let history = [visit("Новости", "https://news.example/", 1)];
        for query in ["über", "ÜBER"] {
            assert!(
                find(query, &bookmarks, &[])
                    .iter()
                    .any(|s| s.glyph == Glyph::Bookmark && s.title == "Über uns"),
                "{query}"
            );
            assert_eq!(bookmark_suggestions(query, &[], &bookmarks, &[]).len(), 1);
        }
        for query in ["новости", "НОВОСТИ"] {
            assert!(
                find(query, &[], &history)
                    .iter()
                    .any(|s| s.section == Section::Recent && s.title == "Новости"),
                "{query}"
            );
        }
    }

    #[test]
    fn history_search_matches_titles_domains_and_urls_with_title_matches_first() {
        let history = vec![
            HistoryEntry {
                url: "https://docs.example.org/book".into(),
                title: "Rust Book".into(),
                last_visited: 1,
                visit_count: 1,
            },
            HistoryEntry {
                url: "https://github.com/rust-lang/rust".into(),
                title: "Source repository".into(),
                last_visited: 2,
                visit_count: 1,
            },
        ];

        let rust = suggestions("rust", &[], &[], &history, None, false, "DuckDuckGo");
        let recent: Vec<_> = rust
            .iter()
            .filter(|suggestion| suggestion.section == Section::Recent)
            .collect();
        assert_eq!(recent[0].title, "Rust Book");
        assert_eq!(recent[1].title, "Source repository");

        let github = suggestions("github", &[], &[], &history, None, false, "DuckDuckGo");
        assert!(github.iter().any(|suggestion| {
            suggestion.section == Section::Recent
                && suggestion.action
                    == Action::VisitRecent("https://github.com/rust-lang/rust".into())
        }));
    }

    #[test]
    fn keyboard_selection_wraps_and_opening_selects_the_address() {
        let mut state = State::new(ProfileId::DEFAULT);
        state.open("https://example.com", true);
        assert!(state.open);
        assert_eq!(state.input.anchor, 0);
        assert_eq!(state.input.focus, state.input.text.len());
        state.move_selection(3, -1);
        assert_eq!(state.selected, 2);
        state.move_selection(3, 1);
        assert_eq!(state.selected, 0);
        state.close();
        assert!(!state.open);
    }

    fn youtube_history() -> [HistoryEntry; 3] {
        [
            visit("A video", "https://www.youtube.com/watch?v=1", 40),
            visit("YouTube", "https://www.youtube.com/", 9),
            visit("Your bank", "https://yourbank.example/", 3),
        ]
    }

    #[test]
    fn a_typed_site_start_completes_to_its_most_visited_site() {
        let history = youtube_history();
        let completion = site_completion("yout", &[], &[], &history).unwrap();
        assert_eq!(completion.rest, "ube.com/");
        assert_eq!(completion.url, "https://www.youtube.com/");
        assert_eq!(completion.title, "YouTube");

        // Visits add up across a site's pages, so the busier site wins a shared start.
        let completion = site_completion("you", &[], &[], &history).unwrap();
        assert_eq!(completion.rest, "tube.com/");

        // Typing the leading "www." completes the address with it.
        let completion = site_completion("www.y", &[], &[], &history).unwrap();
        assert_eq!(completion.rest, "outube.com/");

        // A whole site still gains the slash that marks it as an address.
        let completion = site_completion("YouTube.com", &[], &[], &history).unwrap();
        assert_eq!(completion.rest, "/");
    }

    #[test]
    fn completion_needs_two_characters_of_a_site_address() {
        let history = youtube_history();
        for typed in [
            "y",
            "you tube",
            "youtube.com/watch",
            "https://you",
            "ü",
            "tube",
        ] {
            assert_eq!(site_completion(typed, &[], &[], &history), None, "{typed}");
        }
        let elsewhere = [visit("Files", "file:///home/youtube", 50)];
        assert_eq!(site_completion("you", &[], &[], &elsewhere), None);
    }

    #[test]
    fn bookmarks_and_local_ports_complete_too() {
        let bookmarks = [hint("Docs", "https://docs.rs/rune", "")];
        let completion = site_completion("doc", &[], &bookmarks, &[]).unwrap();
        assert_eq!(completion.rest, "s.rs/");
        assert_eq!(completion.url, "https://docs.rs/");
        // Only a home page names the site.
        assert_eq!(completion.title, "docs.rs");

        let history = [visit("Dev", "http://localhost:8080/app", 2)];
        let completion = site_completion("local", &[], &[], &history).unwrap();
        assert_eq!(completion.rest, "host:8080/");
        assert_eq!(completion.url, "http://localhost:8080/");
    }

    #[test]
    fn a_completed_site_leads_the_suggestions_before_the_search() {
        let history = youtube_history();
        let completion = site_completion("yout", &[], &[], &history).unwrap();
        let found = suggestions(
            "yout",
            &[],
            &[],
            &history,
            Some(&completion),
            false,
            "DuckDuckGo",
        );
        assert_eq!(
            found[0].action,
            Action::Navigate("https://www.youtube.com/".into())
        );
        assert_eq!(found[1].action, Action::Search("yout".into()));
        // The home page's own history row would only repeat the first.
        assert_eq!(
            found
                .iter()
                .filter(|suggestion| matches!(&suggestion.action,
                    Action::Navigate(url) | Action::VisitRecent(url)
                        if same_page(url, "https://www.youtube.com/")))
                .count(),
            1
        );
    }

    #[test]
    fn open_tabs_complete_like_bookmarks() {
        let tabs = [tab(1, "Discord", "https://discord.com/channels/@me")];
        let tabs = [&tabs[0]];
        let completion = site_completion("dis", &tabs, &[], &[]).unwrap();
        assert_eq!(completion.rest, "cord.com/");
        assert_eq!(completion.url, "https://discord.com/");
        // Visits still outrank a site that is only open.
        let history = [visit("Disco", "https://disco.example/", 2)];
        let completion = site_completion("dis", &tabs, &[], &history).unwrap();
        assert_eq!(completion.url, "https://disco.example/");
    }

    #[test]
    fn an_accepted_completion_is_typed_text_and_deleting_from_it_never_refills() {
        let history = youtube_history();
        let mut state = State::new(ProfileId::DEFAULT);
        state.open("", false);
        state.input.insert("yo");
        assert!(state.note_edit());
        state.complete(site_completion("yo", &[], &[], &history), false);

        assert!(state.accept_completion());
        assert_eq!(state.input.text, "youtube.com/");
        assert_eq!(state.input.range(), (12, 12));
        assert_eq!(state.query(), "youtube.com/");
        assert!(!state.accept_completion());

        // Backspace from the end deletes a character and completes nothing.
        state.input.set_selection(11, 12);
        state.input.insert("");
        assert!(!state.note_edit());
        assert_eq!(state.input.text, "youtube.com");

        // A click into a completion accepts it too, once the next key settles it.
        state.input.replace_text("yo".to_owned());
        state.input.set_caret(2);
        state.note_edit();
        state.input.insert("u");
        assert!(state.note_edit());
        state.complete(site_completion("you", &[], &[], &history), false);
        state.input.set_caret(5);
        state.settle_completion();
        state.input.set_selection(4, 5);
        state.input.insert("");
        assert!(!state.note_edit());
        assert_eq!(state.input.text, "youtbe.com/");
    }

    /// "dis" typed, completed with `first` while the history search may still change it.
    fn completing_dis(first: Option<Completion>, pending: bool) -> State {
        let mut state = State::new(ProfileId::DEFAULT);
        state.open("", false);
        state.input.insert("dis");
        assert!(state.note_edit());
        state.complete(first, pending);
        state
    }

    #[test]
    fn a_more_visited_site_from_a_late_history_search_replaces_the_completion() {
        let bookmarks = [hint("Disco", "https://disco.example/", "")];
        let first = site_completion("dis", &[], &bookmarks, &[]);
        let mut state = completing_dis(first.clone(), true);
        assert_eq!(state.input.text, "disco.example/");
        assert!(state.completion_pending());

        // The same site again changes nothing.
        state.complete(first, true);
        assert_eq!(state.input.text, "disco.example/");

        let history = [visit("Discord", "https://discord.com/app", 30)];
        state.complete(site_completion("dis", &[], &bookmarks, &history), false);
        assert_eq!(state.input.text, "discord.com/");
        assert_eq!(state.input.range(), (3, 12));
        assert_eq!(state.query(), "dis");
        assert!(!state.completion_pending());

        // A search that finds nothing better keeps the completion shown.
        let mut state = completing_dis(site_completion("dis", &[], &bookmarks, &[]), true);
        state.complete(None, false);
        assert_eq!(state.input.text, "disco.example/");
    }

    #[test]
    fn a_late_completion_never_moves_the_rows_under_a_picked_result() {
        let mut state = completing_dis(None, true);
        assert!(state.completion_pending());
        state.move_selection(3, 1);
        assert!(!state.completion_pending());

        let bookmarks = [hint("Disco", "https://disco.example/", "")];
        let mut state = completing_dis(site_completion("dis", &[], &bookmarks, &[]), true);
        state.move_selection(3, 1);
        assert!(!state.completion_pending());
    }

    #[test]
    fn an_accepted_completion_keeps_its_site_until_the_text_changes() {
        let history = [visit("Router", "http://router.example/", 5)];
        let mut state = State::new(ProfileId::DEFAULT);
        state.open("", false);
        state.input.insert("rou");
        assert!(state.note_edit());
        state.complete(site_completion("rou", &[], &[], &history), false);
        assert!(state.accept_completion());
        assert_eq!(state.query(), "router.example/");
        assert_eq!(state.site().unwrap().url, "http://router.example/");

        // The site leads the suggestions in place of retyping its address as https.
        let found = suggestions(
            state.query(),
            &[],
            &[],
            &history,
            state.site(),
            false,
            "DuckDuckGo",
        );
        assert_eq!(
            found[0].action,
            Action::Navigate("http://router.example/".into())
        );
        assert!(!found.iter().any(|suggestion| matches!(&suggestion.action,
            Action::Navigate(url) if url.starts_with("https://router"))));

        state.input.set_selection(14, 15);
        state.input.insert("");
        state.note_edit();
        assert_eq!(state.site(), None);
    }

    #[test]
    fn typing_through_a_completion_keeps_it_and_deleting_removes_it() {
        let history = youtube_history();
        let mut state = State::new(ProfileId::DEFAULT);
        state.open("", false);
        let type_text = |state: &mut State, text: &str| {
            state.input.insert(text);
            if state.note_edit() {
                let completion = site_completion(state.query(), &[], &[], &history);
                state.complete(completion, false);
            }
        };

        type_text(&mut state, "y");
        assert_eq!(state.input.text, "y");
        type_text(&mut state, "o");
        assert_eq!(state.input.text, "youtube.com/");
        assert_eq!(state.input.range(), (2, 12));
        assert_eq!(state.query(), "yo");

        // A matching letter replaces the selection and completes again.
        type_text(&mut state, "u");
        assert_eq!(state.input.text, "youtube.com/");
        assert_eq!(state.query(), "you");

        // Deleting removes the completion and doesn't bring it back.
        state.input.insert("");
        assert!(!state.note_edit());
        assert_eq!(state.input.text, "you");
        assert_eq!(state.completion(), None);

        // Moving the caret accepts a completion as typed.
        type_text(&mut state, "t");
        let end = state.input.text.len();
        state.input.set_caret(end);
        assert_eq!(state.completion(), None);
        assert_eq!(state.query(), "youtube.com/");

        // Searching bookmarks searches what was typed.
        state.input.replace_text("");
        state.open("", false);
        type_text(&mut state, "yo");
        assert!(state.completion().is_some());
        state.set_scope(Scope::Bookmarks);
        assert_eq!(state.input.text, "yo");
        assert_eq!(state.completion(), None);
    }

    #[test]
    fn page_actions_match_by_name() {
        for (query, expected) in [
            ("sett", Action::OpenSettings),
            ("hist", Action::OpenHistory),
            ("bookm", Action::OpenBookmarks),
        ] {
            let found = suggestions(query, &[], &[], &[], None, false, "DuckDuckGo");
            assert!(
                found.iter().any(|item| item.action == expected),
                "{query} should offer {expected:?}"
            );
        }
    }

    #[test]
    #[ignore = "ui_only timing probe, run with --nocapture"]
    fn ui_bookmark_timings() {
        let path = BookmarkPath::new("Bookmarks Bar Reading".into());
        let bookmarks: Vec<_> = (0..5000)
            .map(|i| {
                BookmarkHint::new(
                    &format!("Reading list item {i}"),
                    &format!("https://example.com/articles/{i}"),
                    path.clone(),
                )
            })
            .collect();
        for query in ["rust", "list", "exa"] {
            let mut samples = Vec::new();
            for _ in 0..101 {
                let start = std::time::Instant::now();
                std::hint::black_box(suggestions(
                    query,
                    &[],
                    &bookmarks,
                    &[],
                    None,
                    false,
                    "DuckDuckGo",
                ));
                samples.push(start.elapsed());
            }
            samples.sort_unstable();
            eprintln!(
                "bookmark {query} median {:?} p95 {:?}",
                samples[50], samples[95]
            );
            samples.clear();
            for _ in 0..101 {
                let start = std::time::Instant::now();
                std::hint::black_box(bookmark_suggestions(query, &[], &bookmarks, &[]));
                samples.push(start.elapsed());
            }
            samples.sort_unstable();
            eprintln!(
                "scope {query} median {:?} p95 {:?}",
                samples[50], samples[95]
            );
        }
    }
}
