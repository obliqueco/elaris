// SPDX-License-Identifier: GPL-3.0-only

//! Internal pages as tabs: deep links, session restore, and the filter a page keeps in its route.

use super::*;

mod controls;

fn address(state: &AppState) -> String {
    state.browser.active_tab().unwrap().url.clone()
}

#[test]
fn a_deep_link_survives_session_restore_with_its_section_and_filter() {
    let mut state = AppState::new(Some("elaris://settings/privacy"));
    state
        .browser
        .open_tab("elaris://downloads?q=report")
        .unwrap();
    assert_eq!(state.settings_category(), "settings-privacy");
    let saved = state.session_snapshot();

    let mut restored = AppState::new(None);
    restored.restore_session(&saved);
    let addresses: Vec<_> = restored
        .browser
        .tabs()
        .iter()
        .map(|tab| tab.url.as_str())
        .collect();
    assert!(addresses.contains(&"elaris://settings/privacy"));
    assert!(addresses.contains(&"elaris://downloads?q=report"));
    let settings = restored
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "elaris://settings/privacy")
        .map(crate::tab::Tab::id)
        .unwrap();
    restored.browser.activate_tab(settings);
    assert_eq!(restored.settings_category(), "settings-privacy");
}

#[test]
fn a_downloads_deep_link_shows_the_filter_on_the_first_frame_and_after_restore() {
    let state = AppState::new(Some("elaris://downloads?q=annual%20report"));
    let session = state.session_snapshot();
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    for state in [state, restored] {
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (900.0, 600.0),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.0);
        assert_eq!(runtime.state.downloads_page.input.text, "annual report");
        assert!(runtime.presented("downloads-search-clear").is_some());
    }
}

/// Opens each internal page and times its first frame, a steady frame and a scrolling-free
/// re-render, with large downloads and bookmarks collections. Run with:
///
/// ```sh
/// cargo test --locked --release internal_page_timing -- --ignored --nocapture
/// ```
#[test]
#[ignore = "manual internal page timing; see docs/benchmarks/internal-pages.md"]
fn internal_page_timing() {
    use std::time::Instant;
    const LARGE: usize = 5_000;
    let median = |mut samples: Vec<std::time::Duration>| {
        samples.sort();
        samples[samples.len() / 2]
    };
    eprintln!(
        "{:<22}{:>12}{:>12}{:>12}",
        "page", "first", "steady", "after +1"
    );
    for (page, large) in [
        ("elaris://newtab", false),
        ("elaris://settings", false),
        ("elaris://history", false),
        ("elaris://about", false),
        ("elaris://processes", false),
        ("elaris://downloads", false),
        ("elaris://downloads", true),
        ("elaris://bookmarks", false),
        ("elaris://bookmarks", true),
    ] {
        let mut state = AppState::new(Some(page));
        if large {
            let tab = state.browser.active_tab().unwrap().id();
            if page.ends_with("downloads") {
                for index in 0..LARGE {
                    state.browser.add_saved_file(
                        tab,
                        elaris_core::context::ProfileId::DEFAULT,
                        Ok(format!("/tmp/file-{index}.bin").into()),
                    );
                }
            } else {
                state
                    .change_bookmarks(|bookmarks| {
                        for index in 0..LARGE {
                            bookmarks.add_link(
                                elaris_core::bookmarks::BookmarkId::BAR,
                                &format!("Link {index}"),
                                &format!("https://example.com/{index}"),
                                index as u64,
                            )?;
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 860.0),
            elaris_ui::Env::default(),
        );
        let start = Instant::now();
        runtime.frame(0.0);
        let first = start.elapsed();
        let mut clock = 0.0;
        for _ in 0..30 {
            clock += 0.016;
            runtime.frame(clock);
        }
        let steady = median(
            (0..40)
                .map(|_| {
                    clock += 0.016;
                    let start = Instant::now();
                    runtime.frame(clock);
                    start.elapsed()
                })
                .collect(),
        );
        // A change that rebuilds the view: a new background tab.
        let changed = median(
            (0..10)
                .map(|_| {
                    runtime.update(|state, _| {
                        state.browser.open_tab("elaris://about").unwrap();
                    });
                    clock += 0.016;
                    let start = Instant::now();
                    runtime.frame(clock);
                    start.elapsed()
                })
                .collect(),
        );
        let name = format!(
            "{}{}",
            page.trim_start_matches("elaris://"),
            if large { " (5k)" } else { "" }
        );
        eprintln!("{name:<22}{first:>12.2?}{steady:>12.2?}{changed:>12.2?}");
    }
}

/// The Bookmarks page with 40 links in the Bookmarks Bar, settled at the top of its list.
fn forty_bookmarks() -> (
    elaris_ui::Runtime<AppState>,
    Vec<elaris_core::bookmarks::BookmarkId>,
) {
    // The windows of one test share a profile, and so the bookmarks an earlier one added.
    crate::profiles::ProfileShared::reset_test_windows();
    let bar = elaris_core::bookmarks::BookmarkId::BAR;
    let mut state = AppState::new(Some("elaris://bookmarks"));
    let ids = state
        .change_bookmarks(|bookmarks| {
            (0..40u64)
                .map(|index| {
                    let url = format!("https://example.com/{index}");
                    bookmarks.add_link(bar, &format!("Link {index}"), &url, index)
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (900.0, 600.0),
        elaris_ui::Env::default(),
    );
    page_settles(&mut runtime);
    (runtime, ids)
}

/// Waits out every slide on the page: a row that moves up the whole list takes longest.
fn page_settles(runtime: &mut elaris_ui::Runtime<AppState>) {
    for _ in 0..90 {
        runtime.frame(0.016);
    }
}

#[test]
fn bookmarks_can_be_dragged_after_the_open_folder_is_deleted() {
    let bar = elaris_core::bookmarks::BookmarkId::BAR;
    let (mut runtime, ids) = forty_bookmarks();
    runtime.set_system_reduced_motion(true);
    runtime.update(|state, _| {
        let folder = state
            .change_bookmarks(|bookmarks| bookmarks.add_folder(bar, "Deleted", 40))
            .unwrap();
        state.bookmarks.page.open_folder(folder);
        state
            .change_bookmarks(|bookmarks| bookmarks.remove(folder))
            .unwrap();
    });
    page_settles(&mut runtime);
    let row = |id: elaris_core::bookmarks::BookmarkId| {
        let key = format!("bookmarks-row-{}", id.get());
        runtime.presented(&key).expect("the row is on screen").0
    };
    let ([x, y, w, h], [_, below, _, height]) = (row(ids[0]), row(ids[1]));
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    let end = below + height - 4.0;
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.016);
    runtime.pointer_move(x, end);
    settle(&mut runtime);
    assert!(
        runtime.state.bookmarks.page.drop_mark.is_some(),
        "the drop line shows between bookmarks"
    );
    runtime.pointer_up(x, end);
    settle(&mut runtime);
    let bookmarks = runtime.state.bookmarks();
    let order: Vec<_> = bookmarks.bar().iter().take(2).map(|item| item.id).collect();
    assert_eq!(order, [ids[1], ids[0]]);
}

/// Draws frames until nothing moves, for two thirds of a second at most.
fn settle(runtime: &mut elaris_ui::Runtime<AppState>) {
    let mut still = 0;
    for _ in 0..20 {
        let moving = runtime.frame(1.0 / 30.0);
        still = if moving { 0 } else { still + 1 };
        if still == 3 {
            return;
        }
    }
}

fn focused_key(runtime: &elaris_ui::Runtime<AppState>) -> Option<String> {
    let mut elements = runtime.elements().into_iter();
    elements.find(|element| element.focused)?.key
}

fn tab_to(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    runtime.set_full_keyboard_access(true);
    for _ in 0..80 {
        runtime.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Tab,
            mods: Default::default(),
        });
        settle(runtime);
        if focused_key(runtime).as_deref() == Some(key) {
            return;
        }
    }
    panic!("Tab never reached {key}");
}

fn press_by_keyboard(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    tab_to(runtime, key);
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: Default::default(),
    });
    settle(runtime);
}

fn shown(state: AppState) -> elaris_ui::Runtime<AppState> {
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        crate::ui::WINDOW_MIN_SIZE,
        elaris_ui::Env::default(),
    );
    settle(&mut runtime);
    runtime
}

#[test]
fn an_empty_bookmark_library_leads_to_the_import_settings() {
    let mut runtime = shown(AppState::new(Some("elaris://bookmarks")));
    press_by_keyboard(&mut runtime, "bookmarks-import");
    assert_eq!(address(&runtime.state), "elaris://settings/bookmarks");
    assert!(runtime.presented("bookmark-import-file").is_some());
}

#[test]
fn bookmarks_offer_no_import_while_loading_in_private_or_in_an_empty_folder() {
    // Each case has a profile of its own, so none is left loading or filled by another.
    let offered = |prepare: fn(&mut AppState)| {
        let profile = crate::profiles::ProfileShared::detached();
        let mut state = AppState::new_in(&profile, Some("elaris://bookmarks"));
        prepare(&mut state);
        shown(state).presented("bookmarks-import").is_some()
    };
    assert!(offered(|_| ()));
    assert!(!offered(|state| state.set_bookmarks_ready(false)));
    assert!(!offered(|state| state.browser.private = true));
    assert!(!offered(|state| {
        let bar = elaris_core::bookmarks::BookmarkId::BAR;
        let folder = state
            .change_bookmarks(|bookmarks| bookmarks.add_folder(bar, "Later", 0))
            .unwrap();
        state.bookmarks.page.open_folder(folder);
    }));
}

#[test]
fn a_private_window_opens_saved_history_in_a_regular_window() {
    let mut private = AppState::new(Some("elaris://history"));
    private.browser.private = true;
    let window = private.saved_history_window().unwrap();
    assert!(!window.browser.private);
    assert_eq!(address(&window), "elaris://history");
    assert_eq!(window.window_profile(), private.window_profile());
    assert!(
        private.related_window(None, false).unwrap().browser.private,
        "other windows opened from a private one stay private"
    );
    tab_to(&mut shown(private), "history-open-saved");
}
