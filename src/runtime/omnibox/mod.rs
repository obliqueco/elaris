// SPDX-License-Identifier: GPL-3.0-only

//! Omnibox state, typed actions, and deterministic suggestions from local browser data.

use std::collections::{HashMap, HashSet};

mod addresses;
mod bookmarks;
mod copied_link;
mod editor;
pub(crate) use addresses::{Navigation, compact_address, destination_for_input, editing_address};
pub(crate) use bookmarks::{BookmarkHint, BookmarkPath, bookmark_suggestions};
pub(crate) use copied_link::{CopiedLink, add_copied_link, copied_link};
pub(crate) use editor::{Completion, Mode, Scope, State};

use crate::shortcuts::{self, Shortcut};
use crate::tab::{Tab, TabId};
use elaris_core::address::{self, Destination};
use elaris_core::history::Entry as HistoryEntry;

const MAX_SUGGESTIONS: usize = 8;
const MAX_HISTORY_SUGGESTIONS: usize = 3;
/// How much must be typed before a bookmarked site becomes the top hit, so one letter never
/// takes over Enter.
const MIN_TOP_HIT_LENGTH: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    Navigate,
    Bookmarks,
    Recent,
    QuickActions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    Search,
    Page,
    History,
    Bookmark,
    Link,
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

    let shown_bookmarks =
        bookmarks::append_matches(&mut suggestions, &folded, bookmarks, &open_urls, history);

    let mut matching_history: Vec<_> = history
        .iter()
        .filter(|entry| !open_urls.contains(entry.url.as_str()))
        .filter(|entry| !shown_bookmarks.contains(&entry.url.as_str()))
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

/// The palette lists commands in Settings order, excluding menu-only actions.
/// Each typed word matches the start of a word in the title or group.
pub(crate) fn command_suggestions(query: &str) -> Vec<Suggestion> {
    let folded = query.trim().to_ascii_lowercase();
    shortcuts::command_list()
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
    let shown = editing_address(url);
    let url_lower = shown.to_lowercase();
    let domain = address::host_for_address(&url_lower);
    if title == query || domain == query {
        Some(0)
    } else if title.starts_with(query) || domain.starts_with(query) {
        Some(1)
    } else if title.contains(query) || domain.contains(query) {
        Some(2)
    } else if url_lower.contains(query)
        || (shown != url && url.contains("xn--") && url.to_lowercase().contains(query))
    {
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
    tabs: &[&'a Tab],
    bookmarks: &'a [BookmarkHint],
    history: impl IntoIterator<Item = &'a HistoryEntry>,
) -> Option<Completion> {
    if !completes(typed) {
        return None;
    }
    let www = typed.len() >= 4 && typed.as_bytes()[..4].eq_ignore_ascii_case(b"www.");
    let raw = typed.contains("xn--");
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
    let mut add =
        |url: &'a str, title: &'a str, visits, saved, address: &addresses::CompletionOrigin| {
            let host = address.host(url, raw);
            let host = if www {
                host
            } else {
                host.strip_prefix("www.").unwrap_or(host)
            };
            if !host
                .get(..typed.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(typed))
            {
                return;
            }
            let (origin, home) = address.page(url);
            let title = (home && !title.is_empty()).then_some(title);
            if let Some(site) = sites.get_mut(host) {
                site.visits = site.visits.saturating_add(visits);
                site.saved |= saved;
                site.home |= home;
                site.title = site.title.or(title);
            } else {
                sites.insert(
                    host.to_owned(),
                    Site {
                        origin,
                        visits,
                        saved,
                        home,
                        title,
                    },
                );
            }
        };
    let mut seen = HashSet::new();
    for entry in history {
        if seen.insert(&entry.url)
            && let Some(address) = addresses::CompletionOrigin::parse(&entry.url)
        {
            add(&entry.url, &entry.title, entry.visit_count, false, &address);
        }
    }
    for bookmark in bookmarks {
        if let Some(address) = &bookmark.origin {
            add(&bookmark.url, &bookmark.title, 0, true, address);
        }
    }
    for tab in tabs {
        if let Some(address) = addresses::CompletionOrigin::parse(&tab.url) {
            add(&tab.url, &tab.title, 0, true, &address);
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
mod tests;
