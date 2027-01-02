// SPDX-License-Identifier: GPL-3.0-only

use super::bookmarks::MAX_BOOKMARK_SCOPE_RESULTS;
use super::copied_link::copied_link;
use super::*;
use elaris_core::context::ProfileId;

fn tab(id: u64, title: &str, url: &str) -> Tab {
    let mut tab = Tab::new(TabId::from_raw(id), url.to_owned());
    tab.title = title.to_owned();
    tab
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
            assert_eq!(result.action, Action::VisitRecent(bookmark.url.to_string()));
        }
    }
    assert_eq!(
        find("exa", &bookmarks, &history)[0].action,
        Action::VisitRecent(last.url.to_string())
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
fn bookmark_search_matches_unicode_paths_without_changing_the_destination() {
    let url = "https://docs.example/НОВОСТИ";
    let bookmarks = [hint("Index", url, "")];
    for query in ["новости", "НОВОСТИ"] {
        let expected = Action::VisitRecent(url.into());
        assert!(
            find(query, &bookmarks, &[])
                .iter()
                .any(|row| row.action == expected)
        );
        assert_eq!(
            bookmark_suggestions(query, &[], &bookmarks, &[])[0].action,
            expected
        );
    }
}

#[test]
fn bookmarks_match_displayed_hosts_but_explicit_punycode_uses_the_stored_url() {
    let bookmarks = [
        hint("Encoded", "https://www.xn--bcher-kva.de/Guide", ""),
        hint("Unicode", "https://www.bücher.de/Guide", ""),
    ];
    let displayed = if cfg!(feature = "ladybird-bridge") {
        "BÜCH"
    } else {
        "BCHER"
    };
    assert_eq!(
        bookmark_suggestions(displayed, &[], &bookmarks, &[]).len(),
        2
    );
    let encoded = bookmark_suggestions("XN--BCHER-KVA.DE/GUI", &[], &bookmarks, &[]);
    assert_eq!(encoded.len(), 1);
    assert_eq!(
        encoded[0].action,
        Action::VisitRecent(bookmarks[0].url.to_string())
    );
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
            && suggestion.action == Action::VisitRecent("https://github.com/rust-lang/rust".into())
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
fn bookmarked_sites_keep_the_first_origin_and_the_first_home_title() {
    let bookmarks = [
        hint("Guide", "https://www.example.org:8080/guide", ""),
        hint("Not home", "https://example.org:8080?account", ""),
        hint("Example", "http://example.org:8080/", ""),
        hint("Another title", "https://www.example.org:8080", ""),
    ];
    let bare = site_completion("Exa", &[], &bookmarks, []).unwrap();
    assert_eq!(bare.url, "https://www.example.org:8080/");
    assert_eq!(bare.title, "Example");
    assert_eq!(bare.rest, "mple.org:8080/");
    let www = site_completion("www.ex", &[], &bookmarks, []).unwrap();
    assert_eq!(www.title, "Another title");
    let history = [visit("Deep", "http://example.org:8080/other", 1)];
    let visited = site_completion("exa", &[], &bookmarks, &history).unwrap();
    assert_eq!(visited.url, "http://example.org:8080/");
    assert_eq!(visited.title, "Example");
}

#[test]
fn bookmark_completion_checks_authorities_and_respects_explicit_punycode() {
    for url in [
        "file://example.com/",
        "https://example.com@other.org/",
        "https://example.com\\other.org/",
        "https://example.com%20/",
        "https://example.com\u{a0}/",
        "https://example.com\n/",
    ] {
        assert_eq!(
            site_completion("exa", &[], &[hint("", url, "")], []),
            None,
            "{url}"
        );
    }
    let bookmarks = [hint("Bücher", "https://www.xn--bcher-kva.de/a", "")];
    let raw = site_completion("xn--b", &[], &bookmarks, []).unwrap();
    assert_eq!(raw.rest, "cher-kva.de/");
    assert_eq!(raw.url, "https://www.xn--bcher-kva.de/");
    #[cfg(feature = "ladybird-bridge")]
    assert_eq!(
        site_completion("bü", &[], &bookmarks, []).unwrap().rest,
        "cher.de/"
    );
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

#[test]
fn only_a_single_plain_web_address_counts_as_a_copied_link() {
    for (text, url) in [
        ("https://example.com/a?b=c#d", "https://example.com/a?b=c#d"),
        ("  http://example.com\n", "http://example.com/"),
        ("http://localhost:3000/", "http://localhost:3000/"),
    ] {
        assert_eq!(copied_link(text).as_deref(), Some(url), "{text:?}");
    }
    let long = format!("https://example.com/{}", "a".repeat(2048));
    for text in [
        "",
        "hunter2",
        "example.com",
        "see https://example.com",
        "https://example.com https://example.org",
        "https://example.com/a\nb",
        "https://user:secret@example.com/",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "elaris://settings",
        long.as_str(),
    ] {
        assert_eq!(copied_link(text), None, "{text:?}");
    }
}

#[test]
fn a_failed_clipboard_read_is_tried_again_except_on_macos() {
    let mut copied = CopiedLink::default();
    assert_eq!(copied.finish_read(Some(1), Some("notes")), Some(None));
    assert_eq!(copied.answer_unchanged(Some(1)), Some(None));
    assert_eq!(copied.finish_read(Some(1), None), Some(None));
    let remembered = cfg!(target_os = "macos").then_some(None);
    assert_eq!(copied.answer_unchanged(Some(1)), remembered);
}

#[test]
fn a_copied_link_follows_the_row_enter_opens_and_replaces_its_duplicate() {
    let row = |url: &str| Suggestion {
        section: Section::Navigate,
        title: format!("Open {url}"),
        detail: String::new(),
        glyph: Glyph::Page,
        action: Action::Navigate(url.to_owned()),
    };
    let mut rows = Vec::new();
    add_copied_link(&mut rows, "https://copied.example/");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Open copied link");
    assert_eq!(
        rows[0].action,
        Action::Navigate("https://copied.example/".into())
    );

    let mut rows: Vec<_> = (0..MAX_SUGGESTIONS)
        .map(|index| row(&format!("https://{index}.example/")))
        .collect();
    add_copied_link(&mut rows, "https://3.example/");
    assert_eq!(rows.len(), MAX_SUGGESTIONS);
    assert_eq!(rows[0].title, "Open https://0.example/");
    assert_eq!(rows[1].glyph, Glyph::Link);
    let opens = Action::Navigate("https://3.example/".into());
    assert_eq!(rows.iter().filter(|row| row.action == opens).count(), 1);
}
