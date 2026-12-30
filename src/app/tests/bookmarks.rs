// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::profiles::ProfileShared;
use crate::tab::TabSection;
use elaris_core::bookmarks::BookmarkId;
use elaris_core::settings::{BookmarksBar, TabLayout};
use elaris_session::internal::{InternalPage, InternalRoute};
use elaris_ui::Tx;
use std::sync::Arc;

fn bookmark_on(state: &AppState) -> Option<BookmarkId> {
    let url = state.browser.active_tab()?.url.clone();
    state.bookmarks().find_url(&url).map(|bookmark| bookmark.id)
}

#[test]
fn the_star_bookmarks_the_page_in_the_bar_once_and_opens_its_editor() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.bookmark_active_tab();
    let id = bookmark_on(&state).expect("bookmarked");
    assert_eq!(state.bookmarks().bar()[0].id, id);
    let editor = state.bookmarks.editor.as_ref().unwrap();
    assert_eq!(
        (editor.id, editor.folder, editor.origin),
        (id, BookmarkId::BAR, BookmarkEditorOrigin::Address)
    );

    // Again, it edits the same bookmark rather than adding another.
    state.close_bookmark_editor();
    state.bookmark_active_tab();
    assert_eq!(state.bookmarks().bar().len(), 1);
    assert_eq!(state.bookmarks.editor.as_ref().unwrap().id, id);
}

#[test]
fn the_editor_renames_readdresses_and_moves_its_bookmark() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.bookmark_active_tab();
    let id = bookmark_on(&state).unwrap();
    {
        let editor = state.bookmarks.editor.as_mut().unwrap();
        editor.title.replace_text("Example".to_owned());
        editor.url.replace_text("https://example.org/".to_owned());
        editor.folder = BookmarkId::OTHER;
    }
    state.save_bookmark_editor();
    assert!(state.bookmarks.editor.is_none());
    let bookmarks = state.bookmarks();
    let bookmark = bookmarks.get(id).unwrap();
    assert_eq!(bookmark.title, "Example");
    assert_eq!(bookmark.url(), Some("https://example.org/"));
    assert_eq!(bookmarks.parent(id), Some((BookmarkId::OTHER, 0)));
}

#[test]
fn removing_a_bookmark_closes_its_editor() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.bookmark_active_tab();
    let id = bookmark_on(&state).unwrap();
    state.remove_bookmark(id);
    assert!(state.bookmarks.editor.is_none());
    assert!(state.bookmarks().bar().is_empty());
}

#[test]
fn a_tab_is_bookmarked_from_its_menu_without_the_editor() {
    let mut state = AppState::new(Some("https://example.com/"));
    let other = state.browser.open_tab("https://example.org/").unwrap();
    state.bookmark_tab(other, false);
    assert!(state.bookmarks.editor.is_none());
    assert!(state.bookmarks().find_url("https://example.org/").is_some());
    // Internal pages have nothing to bookmark.
    state
        .browser
        .navigate_internal(other, InternalRoute::Page(InternalPage::History))
        .unwrap();
    state.bookmark_tab(other, false);
    assert_eq!(state.bookmarks().bar().len(), 1);
}

#[test]
fn bookmarks_open_in_place_or_in_a_new_tab_and_join_the_favourites() {
    let mut state = AppState::new(Some("https://example.com/"));
    let id = {
        let mut bookmarks = state.bookmarks();
        bookmarks
            .add_link(BookmarkId::BAR, "Docs", "https://docs.rs/", 0)
            .unwrap()
    };
    let mut tx = Tx::default();
    state.open_bookmark(id, false, &mut tx);
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(state.browser.active_tab().unwrap().url, "https://docs.rs/");

    state.open_bookmark(id, true, &mut tx);
    assert_eq!(state.browser.tabs().len(), 2);

    state.add_bookmark_to_favourites(id);
    let favourites: Vec<_> = state
        .browser
        .section_tabs(TabSection::Favourite)
        .map(|tab| tab.url.clone())
        .collect();
    assert_eq!(favourites, ["https://docs.rs/"]);
}

#[test]
fn a_bookmark_that_cannot_join_the_favourites_leaves_no_tab_behind() {
    let mut state = AppState::new(Some("https://example.com/"));
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Docs", "https://docs.rs/", 0)
        .unwrap();
    let tab = state.browser.active_tab().unwrap().id();
    // Private windows keep no favourites.
    state.browser.private = true;
    state.add_bookmark_to_favourites(id);
    let tabs: Vec<_> = state.browser.tabs().iter().map(|tab| tab.id()).collect();
    assert_eq!(tabs, [tab]);
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert!(state.bookmarks.error.is_some());
}

#[test]
fn a_new_folder_opens_its_editor_to_be_named() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.add_bookmark_folder(BookmarkId::OTHER, &mut Tx::default());
    let editor = state.bookmarks.editor.as_ref().unwrap();
    assert_eq!(editor.origin, BookmarkEditorOrigin::Page);
    assert_eq!(editor.folder, BookmarkId::OTHER);
    assert!(state.bookmarks().get(editor.id).unwrap().is_folder());
}

#[test]
fn a_change_in_one_window_is_seen_by_the_others() {
    let profile = ProfileShared::detached();
    let mut state = AppState::new_in(&profile, Some("https://example.com/"));
    let mut other = AppState::new_in(&profile, Some("https://example.org/"));
    other.poll_bookmarks();
    state.bookmark_active_tab();
    assert!(other.poll_bookmarks());
}

#[test]
fn a_change_in_one_profile_is_not_seen_by_another() {
    let mut state = AppState::new_in(&ProfileShared::detached(), Some("https://example.com/"));
    let mut other = AppState::new_in(&ProfileShared::detached(), Some("https://example.org/"));
    other.poll_bookmarks();
    let before = other
        .bookmarks()
        .get(BookmarkId::BAR)
        .unwrap()
        .children()
        .len();
    state.bookmark_active_tab();
    assert!(!other.poll_bookmarks());
    assert_eq!(
        other
            .bookmarks()
            .get(BookmarkId::BAR)
            .unwrap()
            .children()
            .len(),
        before
    );
}

#[test]
fn every_web_page_is_saved_to_a_new_folder_named_on_the_bookmarks_page() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.browser.open_tab("https://example.org/").unwrap();
    state.browser.open_tab("elaris://history").unwrap();
    state.bookmark_all_tabs(&mut Tx::default());
    let editor = state.bookmarks.editor.as_ref().expect("naming the folder");
    assert_eq!(editor.origin, BookmarkEditorOrigin::Page);
    let bookmarks = state.bookmarks();
    let folder = bookmarks.get(editor.id).unwrap();
    assert_eq!(folder.title, "Saved Tabs");
    let urls: Vec<_> = folder
        .children()
        .iter()
        .filter_map(|link| link.url())
        .collect();
    assert_eq!(urls, ["https://example.com/", "https://example.org/"]);
    assert_eq!(bookmarks.parent(folder.id).unwrap().0, BookmarkId::OTHER);
    drop(bookmarks);
    assert_eq!(
        state.browser.active_tab().unwrap().internal,
        Some(InternalRoute::Page(InternalPage::Bookmarks))
    );
}

#[test]
#[ignore = "UI-only timing probe, run with --nocapture"]
fn bookmark_details_timings() {
    let mut state = AppState::new(Some("elaris://bookmarks"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state
        .change_bookmarks(|bookmarks| {
            for i in 0..5_000 {
                bookmarks.add_link(
                    BookmarkId::BAR,
                    "Reading list",
                    &format!("https://example.com/{i}"),
                    0,
                )?;
            }
            Ok(())
        })
        .unwrap();
    state.bookmarks.page.search.text = "reading example".into();
    state
        .bookmarks
        .page
        .rows(&state.bookmarks(), state.bookmarks_revision());
    state.bookmarks.page.visible = 0..10;
    let mut tx = Tx::default();
    let polled = crate::browser::Polled::default();
    state.poll_bookmark_details(&polled, &mut tx);
    assert!(state.browser.fetching());
    let mut samples = Vec::new();
    for _ in 0..101 {
        let start = std::time::Instant::now();
        std::hint::black_box(state.poll_bookmark_details(&polled, &mut tx));
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    eprintln!(
        "busy bookmark fetches median {:?} p95 {:?}",
        samples[50], samples[95]
    );
}

#[test]
fn fetched_pages_and_open_tabs_fill_in_what_bookmarks_lack() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.bookmarks.sidebar_menu = true;
    let id = {
        let mut bookmarks = state.bookmarks();
        bookmarks
            .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
            .unwrap()
    };
    // On show in the bar and lacking a title, its page is fetched, once.
    let mut tx = Tx::default();
    state.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    let loads = |fake: &crate::engine::FakeEngine| {
        fake.commands
            .try_iter()
            .filter(|command| {
                matches!(command, crate::engine::Command::View(_, crate::engine::ViewCommand::Load(url)) if url == "https://docs.rs/")
            })
            .count()
    };
    assert_eq!(loads(&fake), 1);
    state.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(loads(&fake), 0);

    let polled = crate::browser::Polled {
        fetched: vec![crate::browser::Fetched {
            profile: state.window_profile(),
            url: "https://docs.rs/".into(),
            title: Some("Docs.rs".into()),
            favicon: None,
        }],
        ..Default::default()
    };
    assert!(state.poll_bookmark_details(&polled, &mut tx));
    assert_eq!(state.bookmarks().get(id).unwrap().title, "Docs.rs");

    // An open tab at the page gives it its icon.
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.navigate(tab, "https://docs.rs/").unwrap();
    state.browser.restore_favicon(tab, 1, 1, vec![9, 9, 9, 9]);
    let changed = crate::browser::Polled {
        changed: true,
        ..Default::default()
    };
    state.poll_bookmark_details(&changed, &mut tx);
    assert!(state.bookmarks().get(id).unwrap().favicon.is_some());
}

#[test]
fn a_tab_of_another_profile_never_fills_in_this_profiles_bookmarks() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let work = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(work);
    let tab = state.browser.open_tab("https://docs.rs/").unwrap();
    state.browser.restore_favicon(tab, 1, 1, vec![9, 9, 9, 9]);
    state.browser.focus_space(state.browser.spaces().first());
    let changed = crate::browser::Polled {
        changed: true,
        ..Default::default()
    };
    state.poll_bookmark_details(&changed, &mut Tx::default());
    assert!(state.bookmarks().get(id).unwrap().favicon.is_none());
}

#[test]
fn a_bookmark_readdressed_to_a_page_fetched_before_fetches_it_again() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.bookmarks.sidebar_menu = true;
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let mut tx = Tx::default();
    for url in ["https://docs.rs/", "https://crates.io/", "https://docs.rs/"] {
        if state.bookmarks().get(id).unwrap().url() != Some(url) {
            state.edit_bookmark(id, BookmarkEditorOrigin::Page);
            let editor = state.bookmarks.editor.as_mut().unwrap();
            editor.url.replace_text(url.to_owned());
            state.save_bookmark_editor();
        }
        state.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
        let fetches: Vec<_> =
            fake.commands
                .try_iter()
                .filter_map(|command| match command {
                    crate::engine::Command::View(
                        fetch,
                        crate::engine::ViewCommand::Load(loaded),
                    ) if loaded == url => Some(fetch),
                    _ => None,
                })
                .collect();
        assert_eq!(fetches.len(), 1, "{url} is fetched");
        for update in [
            crate::engine::TabUpdate::Title("Page".into()),
            crate::engine::TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
                width: 1,
                height: 1,
                rgba: vec![1, 2, 3, 4],
            })),
        ] {
            fake.updates
                .send(crate::engine::Update::Tab(fetches[0], update))
                .unwrap();
        }
        let polled = state.browser.poll();
        state.poll_bookmark_details(&polled, &mut tx);
        assert!(!state.bookmarks().get(id).unwrap().missing_details());
    }
}

#[test]
fn a_bookmark_readdressed_in_another_window_fetches_its_page_again() {
    let mut shown = AppState::new(Some("https://example.com/"));
    let (engine, fake) = crate::engine::Engine::fake();
    shown.browser.connect(engine);
    shown.bookmarks.sidebar_menu = true;
    let mut editing = AppState::new(Some("https://example.com/"));
    editing.bookmarks =
        crate::app::bookmarks::BookmarksState::with_list(shown.bookmarks.shared_list());
    let id = shown
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let mut tx = Tx::default();
    let loads = |fake: &crate::engine::FakeEngine| -> Vec<TabId> {
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                crate::engine::Command::View(fetch, crate::engine::ViewCommand::Load(url))
                    if url == "https://docs.rs/" =>
                {
                    Some(fetch)
                }
                _ => None,
            })
            .collect()
    };
    shown.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    let fetch = loads(&fake);
    assert_eq!(fetch.len(), 1);
    for update in [
        crate::engine::TabUpdate::Title("Docs".into()),
        crate::engine::TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
        })),
    ] {
        fake.updates
            .send(crate::engine::Update::Tab(fetch[0], update))
            .unwrap();
    }
    let polled = shown.browser.poll();
    shown.poll_bookmark_details(&polled, &mut tx);
    assert!(!shown.bookmarks().get(id).unwrap().missing_details());

    // The other window moves it away and back, which clears what the first fetch found.
    for url in ["https://crates.io/", "https://docs.rs/"] {
        editing.edit_bookmark(id, BookmarkEditorOrigin::Page);
        let editor = editing.bookmarks.editor.as_mut().unwrap();
        editor.url.replace_text(url.to_owned());
        editing.save_bookmark_editor();
    }
    shown.poll_bookmarks();
    shown.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(loads(&fake).len(), 1);
}

fn docs_loads(fake: &crate::engine::FakeEngine) -> usize {
    fake.commands
        .try_iter()
        .filter(|command| {
            matches!(
                command,
                crate::engine::Command::View(_, crate::engine::ViewCommand::Load(url))
                    if url == "https://docs.rs/"
            )
        })
        .count()
}

fn window_sharing(list: Option<&AppState>) -> (AppState, crate::engine::FakeEngine) {
    let mut state = AppState::new(Some("https://example.com/"));
    if let Some(other) = list {
        state.bookmarks =
            crate::app::bookmarks::BookmarksState::with_list(other.bookmarks.shared_list());
    }
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.bookmarks.sidebar_menu = true;
    (state, fake)
}

#[test]
fn a_window_closed_mid_fetch_wakes_another_window_to_fetch_the_page() {
    let (mut closing, closing_fake) = window_sharing(None);
    let (mut other, other_fake) = window_sharing(Some(&closing));
    let woken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&woken);
    crate::engine::register_window_waker(
        other.window_id,
        Arc::new(move || flag.store(true, std::sync::atomic::Ordering::SeqCst)),
    );
    closing
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let mut tx = Tx::default();
    closing.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&closing_fake), 1);
    other.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&other_fake), 0);
    woken.store(false, std::sync::atomic::Ordering::SeqCst);

    closing.release_bookmark_fetches();
    closing.browser.close_window_views();
    crate::engine::unregister_window_waker(other.window_id);
    assert!(woken.load(std::sync::atomic::Ordering::SeqCst));
    other.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&other_fake), 1);
}

#[test]
fn a_window_closed_mid_fetch_keeps_a_newer_claim_from_another_window() {
    let (mut closing, closing_fake) = window_sharing(None);
    let (mut newer, newer_fake) = window_sharing(Some(&closing));
    let (mut third, third_fake) = window_sharing(Some(&closing));
    let id = closing
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let mut tx = Tx::default();
    closing.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&closing_fake), 1);
    // Moving the bookmark away and back clears the claim, so the newer window fetches too.
    for url in ["https://crates.io/", "https://docs.rs/"] {
        newer.edit_bookmark(id, BookmarkEditorOrigin::Page);
        let editor = newer.bookmarks.editor.as_mut().unwrap();
        editor.url.replace_text(url.to_owned());
        newer.save_bookmark_editor();
    }
    newer.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&newer_fake), 1);

    closing.release_bookmark_fetches();
    closing.browser.close_window_views();
    third.poll_bookmark_details(&crate::browser::Polled::default(), &mut tx);
    assert_eq!(docs_loads(&third_fake), 0);
}

#[test]
fn private_windows_do_not_enrich_shared_bookmarks() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.browser.private = true;
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://example.com/", 0)
        .unwrap();
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    let polled = crate::browser::Polled {
        changed: true,
        ..Default::default()
    };

    assert!(!state.poll_bookmark_details(&polled, &mut Tx::default()));
    assert!(state.bookmarks().get(id).unwrap().favicon.is_none());
}

#[test]
fn reload_bookmarks_replaces_the_shared_list_and_invalidates_open_editors() {
    use crate::storage::{Paths, Storage};
    use elaris_core::paths::Platform;
    use std::sync::Arc;

    let data = tempfile::tempdir().unwrap();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(data.path()),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let mut state = AppState::new(Some("https://example.com/"));
    let mut other = AppState::new(Some("elaris://bookmarks"));
    state.storage = Some(Arc::new(Storage::open(paths.clone()).unwrap()));
    other.bookmarks =
        crate::app::bookmarks::BookmarksState::with_list(state.bookmarks.shared_list());
    state.bookmark_active_tab();
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    let id = bookmark_on(&state).unwrap();
    other.edit_bookmark(id, BookmarkEditorOrigin::Page);

    std::fs::write(&paths.bookmarks_file, "[[bar]]\ntitle = [").unwrap();
    state.reload_bookmark_file(&mut Tx::default());
    assert!(state.bookmarks.error.is_some());
    assert_eq!(bookmark_on(&state), Some(id));

    let tab = state.browser.open_tab("https://unsaved.example/").unwrap();
    state.bookmark_tab(tab, false);
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert_eq!(state.bookmarks().bar().len(), 1);

    std::fs::write(
        &paths.bookmarks_file,
        "[[bar]]\ntitle = 'From my editor'\nurl = 'https://example.org/'\n",
    )
    .unwrap();
    state.reload_bookmark_file(&mut Tx::default());

    assert!(other.poll_bookmarks());
    assert!(other.bookmarks.editor.is_none());
    assert!(other.bookmarks().get(id).is_none());
    assert_eq!(other.bookmarks().bar()[0].label(), "From my editor");
}

#[test]
fn open_tab_details_fill_all_duplicate_bookmarks_without_overwriting_names() {
    let mut state = AppState::new(Some("https://example.com/"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    state.browser.tab_mut(tab).unwrap().title = "From tab".into();
    let (first, second, unrelated) = {
        let mut bookmarks = state.bookmarks();
        (
            bookmarks
                .add_link(BookmarkId::BAR, "", "https://example.com/", 0)
                .unwrap(),
            bookmarks
                .add_link(BookmarkId::OTHER, "Custom", "https://example.com/", 0)
                .unwrap(),
            bookmarks
                .add_link(BookmarkId::OTHER, "", "https://unrelated.example/", 0)
                .unwrap(),
        )
    };
    assert!(state.poll_bookmark_details(
        &crate::browser::Polled {
            changed: true,
            ..Default::default()
        },
        &mut Tx::default()
    ));
    let bookmarks = state.bookmarks();
    assert_eq!(bookmarks.get(first).unwrap().title, "From tab");
    assert_eq!(bookmarks.get(second).unwrap().title, "Custom");
    assert!(bookmarks.get(first).unwrap().favicon.is_some());
    assert!(bookmarks.get(second).unwrap().favicon.is_some());
    assert!(bookmarks.get(unrelated).unwrap().favicon.is_none());
}

/// An import goes into the bookmarks of the profile on screen when it was asked for; once the
/// space on screen browses with another profile, it is dropped rather than merged there.
#[test]
fn an_import_never_lands_in_a_profile_switched_to_while_it_read() {
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let home = profiles
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let work = profiles.services(other).unwrap();
    for services in [&home, &work] {
        services
            .shared()
            .bookmarks(true)
            .apply_startup(Default::default());
    }
    let mut state = AppState::new_in(home.shared(), None);
    state._profile = Some(home.clone());
    state.adopt_window_profile();
    state.browser.add_profile(other, None);
    state.represented.insert(other, work.clone());
    let file = dir.path().join("bookmarks.html");
    std::fs::write(
        &file,
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n<DT><A HREF=\"https://docs.rs/\">Docs</A>\n</DL>\n",
    )
    .unwrap();
    let mut tx = Tx::default();
    let mut finish = |state: &mut AppState| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.bookmark_import.running.is_some() {
            state.poll_bookmark_import(&mut tx);
            assert!(
                std::time::Instant::now() < deadline,
                "the read never finished"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // Negative control: with the profile unchanged, the import lands.
    state.import_bookmark_file(file.clone(), state.window_profile());
    finish(&mut state);
    assert_eq!(state.bookmarks().links().count(), 1);

    state.import_bookmark_file(file, state.window_profile());
    let space = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), other);
    finish(&mut state);
    assert!(state.bookmark_import.status.as_ref().unwrap().failed);
    assert_eq!(state.bookmarks().links().count(), 0);
}

/// A window of the default profile whose space also holds a tab of Work, which is on screen.
pub(in crate::app) fn with_a_work_tab(
    dir: &tempfile::TempDir,
) -> (
    AppState,
    crate::tab::TabId,
    Arc<crate::profiles::ProfileServices>,
) {
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let home = profiles
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let work = profiles.services(other).unwrap();
    for services in [&home, &work] {
        services
            .shared()
            .bookmarks(true)
            .apply_startup(Default::default());
    }
    let mut state = AppState::new_in(home.shared(), Some("https://home.example/"));
    state.profile_directory = profiles.list().unwrap();
    state._profile = Some(home);
    state.adopt_window_profile();
    state.browser.add_profile(other, None);
    state.represented.insert(other, Arc::clone(&work));
    let space = state.browser.active_space();
    let tab = state
        .browser
        .restore_tab_into(
            "https://work.example/",
            "",
            true,
            TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    state.activate(tab);
    (state, tab, work)
}

fn urls(bookmarks: &elaris_core::bookmarks::Bookmarks) -> Vec<String> {
    bookmarks
        .links()
        .filter_map(|link| link.url().map(str::to_owned))
        .collect()
}

#[test]
fn bookmarking_a_page_of_another_profile_saves_it_there_without_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let list = work.shared().bookmarks(true);
    let mut tx = Tx::default();
    state.bookmark_active_tab_with_toast(&mut tx);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(urls(&list.lock()), ["https://work.example/"]);
    assert!(urls(&state.bookmarks()).is_empty());
    assert!(state.bookmarks.editor.is_none());
    assert!(state.is_bookmarked(state.browser.tab(tab).unwrap()));

    // Asking again neither adds a second one nor opens an editor on the wrong list.
    state.bookmark_active_tab_with_toast(&mut tx);
    assert_eq!(list.lock().links().count(), 1);
    assert!(state.bookmarks.editor.is_none());

    // The window's own bookmark of the same page stays when the tab's is removed.
    state
        .change_bookmarks(|bookmarks| {
            bookmarks.add_link(BookmarkId::BAR, "Mine", "https://work.example/", 0)
        })
        .unwrap();
    state.remove_tab_bookmark(tab, "https://work.example/", &mut tx);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(urls(&list.lock()).is_empty());
    assert_eq!(urls(&state.bookmarks()), ["https://work.example/"]);
    assert!(!state.is_bookmarked(state.browser.tab(tab).unwrap()));
}

#[test]
fn a_page_whose_profile_is_not_open_is_never_bookmarked_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    state.represented.remove(&work.id());
    let mut tx = Tx::default();
    state.bookmark_active_tab_with_toast(&mut tx);
    state.remove_tab_bookmark(tab, "https://work.example/", &mut tx);
    assert!(urls(&state.bookmarks()).is_empty());
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
    assert!(state.bookmarks.editor.is_none());
    assert!(!state.is_bookmarked(state.browser.tab(tab).unwrap()));
}

#[test]
fn an_editor_open_on_the_windows_bookmark_does_not_show_over_a_page_of_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, foreign, _work) = with_a_work_tab(&dir);
    let mine = state
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "https://home.example/")
        .unwrap()
        .id();
    state.activate(mine);
    state.bookmark_active_tab();
    assert!(state.address_bookmark_editor_open());
    state.activate(foreign);
    assert!(!state.address_bookmark_editor_open());
}

#[test]
fn bookmarking_all_tabs_leaves_out_those_of_other_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.bookmark_all_tabs(&mut Tx::default());
    assert_eq!(urls(&state.bookmarks()), ["https://home.example/"]);
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
}

#[test]
fn bookmarking_all_tabs_right_after_a_space_switch_saves_that_spaces_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    let home = state.shared.bookmarks(true);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.bookmark_all_tabs(&mut Tx::default());
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert_eq!(
        urls(&work.shared().bookmarks(true).lock()),
        ["https://work.example/"]
    );
    assert!(urls(&home.lock()).is_empty());
}

/// A folder in the bar holding one link, and that link.
fn add_a_folder(state: &AppState) -> (BookmarkId, BookmarkId) {
    let mut bookmarks = state.bookmarks();
    let folder = bookmarks.add_folder(BookmarkId::BAR, "Docs", 0).unwrap();
    let link = bookmarks
        .add_link(folder, "Docs", "https://docs.example/", 0)
        .unwrap();
    (folder, link)
}

/// The profile of every tab showing the link of [`add_a_folder`].
fn docs_profiles(state: &AppState) -> Vec<elaris_core::context::ProfileId> {
    state
        .browser
        .tabs()
        .iter()
        .filter(|tab| tab.url == "https://docs.example/")
        .map(crate::tab::Tab::profile)
        .collect()
}

#[test]
fn a_bookmark_never_shows_the_icon_of_a_page_of_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, foreign, _work) = with_a_work_tab(&dir);
    state
        .browser
        .restore_favicon(foreign, 1, 1, vec![9, 9, 9, 9]);
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://work.example/", 0)
        .unwrap();
    let bookmark = state.bookmarks().get(id).unwrap().clone();
    assert!(state.bookmark_tab_icon(&bookmark).is_none());

    let own = state.browser.open_tab("https://work.example/").unwrap();
    state.browser.restore_favicon(own, 1, 1, vec![1, 2, 3, 255]);
    let shown = state
        .bookmark_tab_icon(&bookmark)
        .and_then(|pixels| pixels.with_rgba(|_, _, bytes| bytes.to_vec()));
    assert_eq!(shown, Some(vec![1, 2, 3, 255]));
}

#[test]
fn the_bookmarks_bar_follows_the_profile_of_the_space() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.stop_sharing();
    let home_space = state.browser.active_space();
    let work_space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    add_a_folder(&state);
    state.set_tab_layout(TabLayout::Horizontal);
    state.toggle_bookmarks_bar();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);

    state.browser.focus_space(work_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);
    assert!(state.bookmarks().bar().is_empty());

    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);
    assert_eq!(state.bookmarks().bar().len(), 1);
}

#[test]
fn toggling_the_bookmarks_bar_right_after_a_switch_changes_the_new_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.stop_sharing();
    let home_space = state.browser.active_space();
    state.set_tab_layout(TabLayout::Horizontal);
    let work_space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(work_space);
    state.follow_space_profile();
    state.set_tab_layout(TabLayout::Horizontal);
    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);

    state.browser.focus_space(work_space);
    state.toggle_bookmarks_bar();
    assert_eq!(state.window_profile(), work.id());
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);

    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);
}

#[test]
fn a_bookmark_never_opens_in_a_page_of_another_profile() {
    use elaris_core::context::ProfileId;
    for new_tab in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, foreign, _work) = with_a_work_tab(&dir);
        let (_, link) = add_a_folder(&state);
        state.open_bookmark(link, new_tab, &mut Tx::default());
        assert_eq!(
            state.browser.tab(foreign).unwrap().url,
            "https://work.example/"
        );
        let active = state.browser.active_tab().unwrap();
        assert_eq!(active.url, "https://docs.example/");
        assert_eq!(active.profile(), ProfileId::DEFAULT);
        assert_eq!(state.browser.tabs().len(), 3);

        // The page it opened is the list's own, so the next one opens in place.
        state.open_bookmark(link, false, &mut Tx::default());
        assert_eq!(state.browser.tabs().len(), 3);
    }
}

#[test]
fn a_bookmark_opened_behind_a_page_of_another_profile_keeps_its_own() {
    use elaris_core::context::ProfileId;
    use elaris_ui::{Mods, PhysicalInput};
    for shift in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (state, foreign, _work) = with_a_work_tab(&dir);
        let (_, link) = add_a_folder(&state);
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1040.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.physical_input(PhysicalInput::Modifiers(Mods {
            cmd: true,
            shift,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            ..Mods::default()
        }));
        runtime.update(|state, tx| state.open_bookmark(link, false, tx));
        let state = &runtime.state;
        assert_eq!(docs_profiles(state), [ProfileId::DEFAULT]);
        assert_eq!(
            state.browser.tab(foreign).unwrap().url,
            "https://work.example/"
        );
        let active = state.browser.active_tab().unwrap().id();
        assert_eq!(active == foreign, !shift);
    }
}

#[test]
fn bookmarks_opened_right_after_a_space_switch_keep_the_profile_of_their_list() {
    use elaris_core::context::ProfileId;
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _foreign, work) = with_a_work_tab(&dir);
    let (folder, link) = add_a_folder(&state);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    assert_eq!(state.browser.active_profile(), work.id());

    state.open_bookmark_folder(folder);
    state.bookmarks.page.editing_multiple = true;
    state
        .bookmarks
        .page
        .select_row(link, elaris_ui::Mods::default());
    state.open_selected_bookmarks();
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 2]);
    state.open_bookmark(link, true, &mut Tx::default());
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 3]);
    state.add_bookmark_to_favourites(link);
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 4]);
}

#[test]
fn a_private_window_opens_a_bookmark_in_place() {
    let mut state = AppState::new_private_window_with_url("https://secret.example/");
    let (_, link) = add_a_folder(&state);
    state.open_bookmark(link, false, &mut Tx::default());
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(
        state.browser.active_tab().unwrap().url,
        "https://docs.example/"
    );
}

#[test]
fn return_opens_the_focused_bookmark_after_the_list_scrolls_away() {
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut state = AppState::new(Some("elaris://bookmarks"));
    state
        .change_bookmarks(|bookmarks| {
            for index in 0..500 {
                let url = format!("https://example.com/{index}");
                bookmarks.add_link(BookmarkId::BAR, &format!("Link {index}"), &url, index)?;
            }
            Ok(())
        })
        .unwrap();
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let row = runtime
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .filter(|key| key.starts_with("bookmarks-row-"))
        .nth(2)
        .expect("a bookmark row");
    runtime.update(|_, tx| tx.focus(row.clone(), true));
    runtime.frame(0.0);
    for _ in 0..80 {
        runtime.wheel(800.0, 600.0, -60.0);
        runtime.frame(1.0 / 60.0);
    }
    assert!(
        runtime.elements().iter().any(|element| {
            element.key.as_deref() == Some(row.as_str()) && element.visible[3] <= 0.0
        }),
        "the focused row is built outside the viewport"
    );
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    });
    runtime.frame(0.0);
    assert_eq!(
        runtime.state.browser.active_tab().unwrap().url,
        "https://example.com/2"
    );
}

/// Switching a space's profile reopens its pages signed out of the old account, so nothing the
/// old account's pages were called may reach the new profile, now or after a restart.
#[test]
fn a_page_reopened_in_another_profile_brings_no_title_or_icon_to_its_bookmarks() {
    const PAGE: &str = "https://docs.example/";
    const PIN: &str = "https://pin.example/";
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let services = host.services(work).unwrap();
    services
        .shared()
        .bookmarks(true)
        .apply_startup(Default::default());
    let mut state = AppState::new(Some("https://front.example/"));
    state.represent_profile(work.raw()).unwrap();
    let mut tx = Tx::default();
    let front = state.browser.active_tab().unwrap().id();
    for (url, section) in [(PAGE, TabSection::Regular), (PIN, TabSection::Pinned)] {
        let tab = state.browser.open_tab(url).unwrap();
        state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
        let page = state.browser.tab_mut(tab).unwrap();
        page.title = "Personal inbox".into();
        page.loading = false;
        page.engine.pending_load = None;
        state.browser.move_tab_to(tab, section, 0).unwrap();
        if section == TabSection::Pinned {
            state.browser.rename_tab(tab, "Mine");
        }
    }
    state.browser.activate_tab(front);
    state.browser.tab_mut(front).unwrap().engine.pending_load = None;
    let space = state.browser.active_space();
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    let bookmarked = [PAGE, PIN].map(|url| {
        let mut bookmarks = state.bookmarks();
        bookmarks.add_link(BookmarkId::BAR, "", url, 0).unwrap()
    });

    let check = |state: &mut AppState, when: &str| {
        for (url, section, custom) in [
            (PAGE, TabSection::Regular, None),
            (PIN, TabSection::Pinned, Some("Mine")),
        ] {
            let tab = state.browser.tabs().iter().find(|tab| tab.url == url);
            let tab = tab.unwrap();
            assert_eq!((tab.profile(), tab.section()), (work, section), "{when}");
            assert_eq!(tab.custom_title(), custom, "{when}");
            assert_eq!(tab.title, "", "{when}");
            assert!(tab.favicon_data.is_none(), "{when}");
            let pinned = tab.pinned_page().map(|page| page.url.as_str());
            assert_eq!(pinned, custom.map(|_| PIN), "{when}");
        }
        let changed = crate::browser::Polled {
            changed: true,
            ..Default::default()
        };
        state.poll_bookmark_details(&changed, &mut Tx::default());
        for id in bookmarked {
            let bookmarks = state.bookmarks();
            let link = bookmarks.get(id).unwrap();
            assert_eq!(link.title, "", "{when}");
            assert!(link.favicon.is_none(), "{when}");
        }
    };
    check(&mut state, "after the switch");
    let saved = serde_json::to_string(&state.session_snapshot()).unwrap();
    assert!(!saved.contains("Personal inbox"));

    let mut restored = AppState::build_inner(None, false, work);
    restored.restore_session(&serde_json::from_str(&saved).unwrap());
    check(&mut restored, "after a restart");
    // A tab put back on its pinned page shows what that page was called.
    let pin = restored.browser.tabs().iter().find(|tab| tab.url == PIN);
    let pin = pin.unwrap().id();
    restored.browser.reset_to_pinned_page(pin, true).unwrap();
    check(&mut restored, "after a reset");
    crate::app::unregister_window(restored.window_id);
    crate::app::unregister_window(state.window_id);
}

#[test]
#[ignore = "Synthetic bookmark edit and changed-poll timings, run with --nocapture"]
fn bookmark_collection_cost() {
    use crate::storage::{Paths, Storage};
    use elaris_core::bookmarks::Favicon;
    use std::time::Instant;

    for count in [20, 10_000] {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
        let mut state = AppState::new(Some("https://unrelated.test/"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_bookmarks_bar(BookmarksBar::Always);
        let mut tree = storage.take_bookmarks().unwrap();
        for i in 0..count {
            tree.add_link(
                BookmarkId::BAR,
                "Saved page",
                &format!("https://example.test/{i}"),
                0,
            )
            .unwrap();
        }
        let icon = Favicon::new(16, 16, &[7; 1024]).unwrap();
        tree.fill_details_from(|_| Some((None, Some(&icon))));
        let id = tree.bar()[0].id;
        for i in 0..2 {
            tree.add_link(
                BookmarkId::BAR,
                "",
                &format!("https://offscreen.test/{i}"),
                0,
            )
            .unwrap();
        }
        storage.save_bookmarks(tree.encode_toml()).unwrap();
        state.bookmarks.shared_list().apply_startup(tree);
        state.storage = Some(storage.clone());
        let mut edits = Vec::new();
        for i in 0..5 {
            let start = Instant::now();
            state
                .change_bookmarks(|tree| tree.edit(id, &format!("Edited {i}"), None))
                .unwrap();
            edits.push(start.elapsed());
            storage.flush_on_close().unwrap();
            crate::app::poll(&mut state, i as f64, &mut Tx::default());
        }
        edits.sort_unstable();
        assert_eq!(
            std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
            state.bookmarks().encode_toml()
        );
        let changed = crate::browser::Polled {
            changed: true,
            ..Default::default()
        };
        let mut tx = Tx::default();
        state.poll_bookmark_details(&changed, &mut tx);
        let start = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(state.poll_bookmark_details(&changed, &mut tx));
        }
        let polls = start.elapsed();
        let (engine, _fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        state.poll_bookmark_details(&changed, &mut tx);
        eprintln!(
            "{count} links: median edit return {:?}, 100 changed polls {polls:?}, hidden tail loads {}",
            edits[2],
            state.browser.fetch_urls().count()
        );
    }
}

#[test]
fn switching_profiles_while_a_bookmark_is_saving_keeps_the_edit_with_its_owner() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let personal = state.bookmarks.shared_list();
    let resume = work.storage().stall();
    let mut tx = Tx::default();
    state.bookmark_tab_with_toast(tab, true, &mut tx);
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    drop(resume);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(state.bookmarks.editor.is_none());
    assert_eq!(urls(&state.bookmarks()), ["https://work.example/"]);
    assert!(urls(&personal.lock()).is_empty());
}

#[test]
fn changing_a_link_in_another_window_refreshes_which_tab_details_can_help() {
    let shared = ProfileShared::detached();
    let mut reading = AppState::new_in(&shared, Some("https://reading.test/"));
    let mut editing = AppState::new_in(&shared, None);
    let tab = reading.browser.active_tab().unwrap().id();
    let page = reading.browser.tab_mut(tab).unwrap();
    page.loading = false;
    page.title = "From tab".into();
    let changed = crate::browser::Polled {
        changed: true,
        ..Default::default()
    };
    let mut tx = Tx::default();
    let id = editing
        .change_bookmarks(|tree| tree.add_link(BookmarkId::BAR, "", "https://elsewhere.test/", 1))
        .unwrap();
    reading.poll_bookmarks();
    assert!(!reading.poll_bookmark_details(&changed, &mut tx));
    editing
        .change_bookmarks(|tree| tree.edit(id, "", Some("https://reading.test/")))
        .unwrap();
    reading.poll_bookmarks();
    assert!(reading.poll_bookmark_details(&changed, &mut tx));
    assert_eq!(reading.bookmarks().get(id).unwrap().title, "From tab");
    assert!(!reading.poll_bookmark_details(&changed, &mut tx));
    reading.browser.restore_favicon(tab, 1, 1, vec![3; 4]);
    assert!(reading.poll_bookmark_details(&changed, &mut tx));
    assert!(!reading.bookmarks().get(id).unwrap().missing_details());
}

#[test]
fn bookmark_fetches_follow_the_visible_search_results_only_after_layout() {
    let mut state = AppState::new(Some("elaris://bookmarks"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    for title in ["First", "Second", "Third"] {
        let url = format!("https://example.test/{title}");
        state
            .bookmarks()
            .add_link(BookmarkId::BAR, title, &url, 1)
            .unwrap();
    }
    let mut tx = Tx::default();
    let polled = crate::browser::Polled::default();
    state
        .bookmarks
        .page
        .rows(&state.bookmarks(), state.bookmarks_revision());
    state.bookmarks.page.visible = 1..2;
    state.poll_bookmark_details(&polled, &mut tx);
    assert_eq!(
        state.browser.fetch_urls().collect::<Vec<_>>(),
        ["https://example.test/Second"]
    );
    state.browser.cancel_fetches();
    state.bookmarks.page.search.text = "third".into();
    state.bookmarks.page.visible = 0..1;
    state.poll_bookmark_details(&polled, &mut tx);
    assert!(!state.browser.fetching());
    state
        .bookmarks
        .page
        .rows(&state.bookmarks(), state.bookmarks_revision());
    state.poll_bookmark_details(&polled, &mut tx);
    assert_eq!(
        state.browser.fetch_urls().collect::<Vec<_>>(),
        ["https://example.test/Third"]
    );
}

#[test]
fn a_stalled_bookmark_save_does_not_block_another_profile_or_hide_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let home = state.browser.active_space();
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    // Let the worker read the original file before simulating an external edit.
    work.storage().flush_on_close().unwrap();
    let resume = work.storage().stall();
    let mut tx = Tx::default();
    state.bookmark_tab_with_toast(tab, true, &mut tx);
    std::fs::write(work.storage().bookmarks_path(), "# changed on disk\n").unwrap();
    state.browser.focus_space(home);
    state.follow_space_profile();
    state.add_bookmark_folder(BookmarkId::BAR, &mut tx);
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(state.bookmarks().bar()[0].title, "New Folder");
    drop(resume);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(
        state
            .toasts
            .shown
            .last()
            .unwrap()
            .toast
            .message
            .contains("changed on disk")
    );
    assert!(state.bookmarks.error.is_none());
    assert!(work.shared().bookmarks(true).lock().bar().is_empty());
}

fn stored_bookmarks(state: &mut AppState, dir: &tempfile::TempDir) -> Arc<crate::storage::Storage> {
    use crate::storage::{Paths, Storage};
    let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
    state
        .bookmarks
        .shared_list()
        .apply_startup(storage.take_bookmarks().unwrap());
    state.storage = Some(storage.clone());
    storage
}

#[test]
fn delayed_bookmark_editor_yields_to_a_key_queued_before_the_save_poll() {
    let dir = tempfile::tempdir().unwrap();
    let (mut runtime, _fake) = super::page_undo::window();
    runtime.set_on_key_capture(Some(crate::shortcuts::capture));
    runtime.poll = Some(|state, _, tx| state.poll_bookmark_edit(tx));
    let storage = stored_bookmarks(&mut runtime.state, &dir);
    let resume = storage.stall();
    runtime.update(|state, tx| state.bookmark_active_tab_with_toast(tx));
    drop(resume);
    storage.flush_on_close().unwrap();
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Right,
        mods: Default::default(),
    });
    settle(&mut runtime);
    assert!(runtime.state.bookmarks.editor.is_none());
    assert!(bookmark_on(&runtime.state).is_some());
    assert_eq!(
        runtime.state.toasts.shown.last().unwrap().toast.message,
        "Bookmark added"
    );
}

#[test]
fn delayed_bookmark_editor_yields_to_page_composition() {
    use elaris_ui::Ime;

    for event in [
        Ime::Preedit("a".into(), None, Vec::new()),
        Ime::Commit("a".into()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut runtime, _fake) = super::page_undo::window();
        let storage = stored_bookmarks(&mut runtime.state, &dir);
        let resume = storage.stall();
        runtime.update(|state, tx| {
            state.bookmark_active_tab_with_toast(tx);
            let id = state.browser.input_page().unwrap();
            state
                .browser
                .tab_mut(id)
                .unwrap()
                .update(crate::engine::TabUpdate::ImeCaret(Some([1, 1, 1, 1])));
            assert!(crate::ui::viewport::ime(state, &event, tx));
        });
        drop(resume);
        storage.flush_on_close().unwrap();
        runtime.update(|state, tx| {
            assert!(state.poll_bookmark_edit(tx));
            assert!(state.bookmarks.editor.is_none());
            assert!(bookmark_on(state).is_some());
        });
    }
}

#[test]
fn delayed_bookmark_editor_opens_after_the_menu_returns_focus() {
    use elaris_core::settings::ToolbarItem;
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    for (label, origin) in [
        ("Add Bookmark", BookmarkEditorOrigin::Address),
        ("Bookmark All Tabs…", BookmarkEditorOrigin::Page),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::new(Some("https://example.test/"));
        let storage = stored_bookmarks(&mut state, &dir);
        state.settings.toolbar.end.insert(1, ToolbarItem::Bookmarks);
        state.bookmarks.sidebar_menu = true;
        let mut window = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::default());
        window.poll = Some(|state, _, tx| state.poll_bookmark_edit(tx));
        settle(&mut window);
        let key = window
            .elements()
            .into_iter()
            .find(|item| item.role == "menuitem" && item.label.as_deref() == Some(label))
            .and_then(|item| item.key)
            .unwrap();
        window.update(|_, tx| tx.focus(key, true));
        settle(&mut window);
        let resume = storage.stall();
        window.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        settle(&mut window);
        assert!(!window.state.bookmarks.sidebar_menu);
        assert!(window.state.bookmarks.editor.is_none());
        drop(resume);
        storage.flush_on_close().unwrap();
        settle(&mut window);
        assert_eq!(
            window.state.bookmarks.editor.as_ref().unwrap().origin,
            origin
        );
    }
}

#[test]
fn delayed_bookmark_details_follow_a_profile_switch_with_identical_row_ids() {
    use elaris_ui::{Env, Runtime};

    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = with_a_work_tab(&dir);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    let home_id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Home", "https://home.test/", 1)
        .unwrap();
    let work_id = work
        .shared()
        .bookmarks(true)
        .lock()
        .add_link(BookmarkId::BAR, "Work", "https://work.test/", 1)
        .unwrap();
    assert_eq!(home_id, work_id);
    crate::app::open_bookmarks(&mut state, &mut Tx::default());
    let mut window = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::default());
    settle(&mut window);
    assert!(window.state.bookmarks.page.visible.contains(&0));

    window.update(|state, tx| {
        state.browser.focus_space(space);
        state.follow_space_profile();
        crate::app::open_bookmarks(state, tx);
    });
    settle(&mut window);
    assert_eq!(window.state.window_profile(), work.id());
    assert!(window.state.bookmarks.page.visible.contains(&0));
}

#[test]
fn showing_bookmark_rows_wakes_an_idle_window_for_details() {
    use elaris_ui::{Env, Runtime};
    use std::sync::atomic::{AtomicBool, Ordering};

    let state = AppState::new(Some("elaris://bookmarks"));
    let url = "https://visible.test/";
    state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Visible", url, 1)
        .unwrap();
    let mut window = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        Env::new(false, 1.0),
    );
    let woken = Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    let thread = std::thread::current().id();
    crate::engine::register_window_waker(
        window.state.window_id,
        Arc::new(move || {
            if std::thread::current().id() == thread {
                flag.store(true, Ordering::Relaxed);
            }
        }),
    );
    window.frame(0.0);
    crate::engine::unregister_window_waker(window.state.window_id);
    assert!(woken.load(Ordering::Relaxed));
    assert!(window.state.bookmarks.page.visible.contains(&0));
    let (engine, _fake) = crate::engine::Engine::fake();
    window.state.browser.connect(engine);
    window
        .state
        .poll_bookmark_details(&Default::default(), &mut Tx::default());
    assert_eq!(window.state.browser.fetch_urls().next(), Some(url));
}

#[test]
fn bookmark_input_keeps_composition_and_focus_in_a_browser_field_during_a_save() {
    use elaris_ui::{Ime, Key, KeyEvent, TextEdit};

    // Find requires the bridge. The omnibox uses the same field input routing.
    fn field(state: &AppState) -> &TextEdit {
        if cfg!(feature = "ladybird-bridge") {
            &state.find_input
        } else {
            &state.omnibox.input
        }
    }

    for event in [
        Ime::Preedit("a".into(), None, Vec::new()),
        Ime::Commit("a".into()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut runtime, _fake) = super::page_undo::window();
        runtime.set_on_key_capture(Some(crate::shortcuts::capture));
        runtime.poll = Some(|state, _, tx| state.poll_bookmark_edit(tx));
        let storage = stored_bookmarks(&mut runtime.state, &dir);
        if cfg!(feature = "ladybird-bridge") {
            runtime.update(AppState::open_find);
        } else {
            runtime.update(|state, tx| {
                state.open_omnibox(crate::omnibox::Mode::New);
                tx.focus("omnibox-input", false);
            });
        }
        settle(&mut runtime);
        assert!(field(&runtime.state).focused);
        let resume = storage.stall();
        runtime.key(KeyEvent {
            key: Key::Command('d'),
            mods: super::page_undo::primary(false),
        });
        runtime.frame(0.0);
        runtime.ime(event);
        runtime.frame(0.0);
        assert!(field(&runtime.state).is_composing() || field(&runtime.state).text == "a");
        drop(resume);
        storage.flush_on_close().unwrap();
        settle(&mut runtime);
        assert!(bookmark_on(&runtime.state).is_some());
        assert!(runtime.state.bookmarks.editor.is_none());
        assert!(field(&runtime.state).focused);
    }
}

#[test]
fn bookmark_input_does_not_delay_a_save_error_or_undo_during_scrolling() {
    for conflict in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut runtime, _fake) = super::page_undo::window();
        runtime.poll = Some(|state, _, tx| state.poll_bookmark_edit(tx));
        let storage = stored_bookmarks(&mut runtime.state, &dir);
        let id = runtime
            .state
            .bookmarks()
            .add_link(BookmarkId::BAR, "Saved", "https://saved.test/", 1)
            .unwrap();
        storage
            .save_bookmarks(runtime.state.bookmarks().encode_toml())
            .unwrap();
        let resume = storage.stall();
        runtime.update(|state, tx| state.remove_bookmark_with_toast(id, tx));
        if conflict {
            std::fs::write(storage.bookmarks_path(), "# external edit\n").unwrap();
        }
        drop(resume);
        storage.flush_on_close().unwrap();
        runtime.wheel_xy(800.0, 400.0, 0.0, -32.0);
        runtime.frame(0.0);
        let toast = &runtime.state.toasts.shown.last().unwrap().toast;
        if conflict {
            assert!(toast.message.contains("changed on disk"));
        } else {
            assert_eq!(toast.action.as_ref().unwrap().label, "Undo");
        }
        assert_eq!(runtime.state.bookmarks().get(id).is_some(), conflict);
    }
}

fn open_stored_bookmark(
    runtime: &mut elaris_ui::Runtime<AppState>,
    dir: &tempfile::TempDir,
) -> Arc<crate::storage::Storage> {
    runtime.set_on_key_capture(Some(crate::shortcuts::capture));
    runtime.poll = Some(|state, _, tx| state.poll_bookmarks() | state.poll_bookmark_edit(tx));
    runtime.state.set_tab_layout(TabLayout::Horizontal);
    let storage = stored_bookmarks(&mut runtime.state, dir);
    let url = active_url(&runtime.state).to_owned();
    let id = runtime
        .state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Saved", &url, 1)
        .unwrap();
    storage
        .save_bookmarks(runtime.state.bookmarks().encode_toml())
        .unwrap();
    runtime.update(|_, tx| tx.focus("bookmark-star", true));
    settle(runtime);
    runtime.update(|state, tx| {
        state.edit_bookmark(id, BookmarkEditorOrigin::Address);
        tx.focus(crate::ui::BOOKMARK_EDITOR_TITLE, true);
    });
    settle(runtime);
    storage
}

#[test]
fn bookmark_dismissal_after_done_survives_a_queued_location_shortcut() {
    use elaris_ui::{Key, KeyEvent};

    let dir = tempfile::tempdir().unwrap();
    let (mut runtime, _fake) = super::page_undo::window();
    let storage = open_stored_bookmark(&mut runtime, &dir);
    let resume = storage.stall();
    runtime.update(AppState::save_bookmark_editor_with_toast);
    drop(resume);
    storage.flush_on_close().unwrap();
    runtime.key(KeyEvent {
        key: Key::Command('l'),
        mods: super::page_undo::primary(false),
    });
    settle(&mut runtime);
    assert!(runtime.state.bookmarks.editor.is_none());
    assert!(runtime.state.omnibox.open);
    assert_eq!(
        runtime.state.toasts.shown.last().unwrap().toast.message,
        "Bookmark saved"
    );
}

fn bookmark_remove_key() -> elaris_ui::KeyEvent {
    elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text(" ".into()),
        mods: Default::default(),
    }
}

fn remove_from_editor(
    runtime: &mut elaris_ui::Runtime<AppState>,
    dir: &tempfile::TempDir,
) -> Arc<crate::storage::Storage> {
    runtime.set_full_keyboard_access(true);
    let storage = open_stored_bookmark(runtime, dir);
    runtime.update(|_, tx| tx.focus("bookmark-editor-remove", true));
    settle(runtime);
    assert_eq!(
        runtime.presented_focus_key(),
        Some("bookmark-editor-remove")
    );
    let resume = storage.stall();
    runtime.key(bookmark_remove_key());
    runtime.frame(0.0);
    drop(resume);
    storage.flush_on_close().unwrap();
    assert!(bookmark_on(&runtime.state).is_none());
    storage
}

#[test]
fn bookmark_dismissal_after_remove_keeps_queued_space_off_the_star() {
    let dir = tempfile::tempdir().unwrap();
    let (mut runtime, _fake) = super::page_undo::window();
    let storage = remove_from_editor(&mut runtime, &dir);
    runtime.settle_all();
    runtime.key(bookmark_remove_key());
    runtime.frame(0.0);
    let toast = &runtime.state.toasts.shown.last().unwrap().toast;
    assert_eq!(toast.action.as_ref().unwrap().label, "Undo");
    storage.flush_on_close().unwrap();
    settle(&mut runtime);
    assert!(bookmark_on(&runtime.state).is_none());
    assert!(runtime.state.bookmarks.editor.is_none());
    assert!(runtime.state.bookmarks.error.is_none());
}

fn bookmark_shortcut(runtime: &mut elaris_ui::Runtime<AppState>) {
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('d'),
        mods: super::page_undo::primary(false),
    });
    runtime.frame(0.0);
}

fn click_bookmark_done(runtime: &mut elaris_ui::Runtime<AppState>) {
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.role == "button" && element.label.as_deref() == Some("Done"))
        .unwrap()
        .rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

#[test]
fn bookmark_shortcut_reopens_the_saved_draft_before_done_dismisses() {
    let dir = tempfile::tempdir().unwrap();
    let (mut runtime, _fake) = super::page_undo::window();
    let storage = open_stored_bookmark(&mut runtime, &dir);
    let id = bookmark_on(&runtime.state).unwrap();
    let resume = storage.stall();
    click_bookmark_done(&mut runtime);
    drop(resume);
    storage.flush_on_close().unwrap();
    bookmark_shortcut(&mut runtime);
    settle(&mut runtime);
    let state = &runtime.state;
    assert_eq!(
        state.toasts.shown.last().unwrap().toast.message,
        "Bookmark saved"
    );
    assert_eq!(state.bookmarks.editor.as_ref().unwrap().id, id);
    assert_eq!(
        runtime.presented_focus_key(),
        Some(crate::ui::BOOKMARK_EDITOR_TITLE)
    );
}

#[derive(Clone, Copy, Debug)]
enum ReopenTiming {
    Scrolling,
    FirstIdleFrame,
    AfterFocusReturns,
}

fn bookmark_again_after_remove(
    runtime: &mut elaris_ui::Runtime<AppState>,
    dir: &tempfile::TempDir,
    timing: ReopenTiming,
) {
    let storage = remove_from_editor(runtime, dir);
    let resume = storage.stall();
    bookmark_shortcut(runtime);
    let toast = &runtime.state.toasts.shown.last().unwrap().toast;
    assert_eq!(toast.action.as_ref().unwrap().label, "Undo");
    if matches!(timing, ReopenTiming::AfterFocusReturns) {
        settle(runtime);
    }
    drop(resume);
    storage.flush_on_close().unwrap();
    if matches!(timing, ReopenTiming::Scrolling) {
        runtime.wheel_xy(300.0, 400.0, 0.0, -32.0);
        runtime.frame(0.0);
    }
    settle(runtime);
}

#[test]
fn bookmark_shortcut_opens_the_new_bookmark_after_removal() {
    for timing in [
        ReopenTiming::Scrolling,
        ReopenTiming::FirstIdleFrame,
        ReopenTiming::AfterFocusReturns,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut runtime, _fake) = super::page_undo::window();
        bookmark_again_after_remove(&mut runtime, &dir, timing);
        let id = bookmark_on(&runtime.state).expect("page bookmarked again");
        let editor = runtime.state.bookmarks.editor.as_ref();
        assert_eq!(editor.map(|draft| draft.id), Some(id), "{timing:?}");
        assert_eq!(
            runtime.presented_focus_key(),
            Some(crate::ui::BOOKMARK_EDITOR_TITLE),
            "{timing:?}"
        );
    }
}
