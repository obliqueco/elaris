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
fn each_settings_tab_keeps_its_own_category() {
    let mut state = AppState::new(Some("elaris://settings/appearance"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("elaris://settings/about").unwrap();
    assert_eq!(second, first);
    assert_eq!(state.browser.tabs().len(), 1);
    state.browser.activate_tab(second);
    assert_eq!(state.settings_category(), "settings-about");
    state.browser.go_back(second);
    state.browser.activate_tab(first);
    assert_eq!(state.settings_category(), "settings-appearance");

    state.show_settings_category("settings-sites");
    assert_eq!(address(&state), "elaris://settings/sites");
    state.browser.go_back(first);
    assert_eq!(address(&state), "elaris://settings/appearance");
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

#[test]
fn the_downloads_filter_follows_the_route_both_ways() {
    let state = AppState::new(Some("elaris://downloads"));
    let tab = state.browser.active_tab().unwrap().id();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (900.0, 600.0),
        elaris_ui::Env::default(),
    );
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state
            .downloads_page
            .input
            .replace_text("annual report".to_owned());
        state.downloads_filter_changed(tx);
    });
    assert_eq!(
        address(&runtime.state),
        "elaris://downloads?q=annual%20report"
    );

    // Typing edits the page in place: Back leaves it rather than undoing keystrokes.
    assert!(!runtime.state.browser.active_tab().unwrap().can_go_back);

    // A route change from elsewhere, such as a deep link, reaches the field.
    let route =
        elaris_session::internal::InternalRoute::parse("elaris://downloads?q=photo").unwrap();
    runtime.state.browser.navigate_internal(tab, route).unwrap();
    runtime.state.sync_downloads_filter();
    assert_eq!(runtime.state.downloads_page.input.text, "photo");
    runtime.state.browser.go_back(tab);
    runtime.state.sync_downloads_filter();
    assert_eq!(runtime.state.downloads_page.input.text, "annual report");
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

fn mounted_download_rows(runtime: &elaris_ui::Runtime<AppState>) -> Vec<String> {
    runtime
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .filter(|key| {
            key.strip_prefix("download-")
                .is_some_and(|id| id.chars().all(|c| c.is_ascii_digit()))
        })
        .collect()
}

#[test]
fn the_downloads_panel_mounts_a_window_and_tracks_the_selected_transfer_across_insertions() {
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut state = AppState::new(Some("files.example"));
    let tab = state.browser.active_tab().unwrap().id();
    for index in 0..300 {
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Ok(format!("/tmp/file-{index}.bin").into()),
        );
    }
    let oldest = state.browser.downloads()[0].id;
    let oldest_key = format!("download-row-{}", oldest.get());
    let page = state
        .browser
        .open_tab("elaris://downloads?q=report")
        .unwrap();
    state.activate(page);
    let mut runtime = Runtime::new(state, crate::ui::view, (900.0, 600.0), Env::default());
    runtime.frame(0.0);
    runtime.update(crate::ui::toggle_downloads);
    for frame in 1..40 {
        runtime.frame(f64::from(frame) * 0.016);
    }
    let mounted = runtime
        .elements()
        .into_iter()
        .filter(|node| {
            node.key
                .as_deref()
                .is_some_and(|key| key.starts_with("download-row-"))
        })
        .count();
    assert!((1..60).contains(&mounted), "{mounted} mounted rows");
    assert!(runtime.presented(&oldest_key).is_none());
    assert!(mounted_download_rows(&runtime).is_empty());
    runtime.key(KeyEvent {
        key: Key::Up,
        mods: Default::default(),
    });
    for frame in 40..100 {
        runtime.frame(f64::from(frame) * 0.016);
    }
    let [_, top, _, height] = runtime.presented("downloads-list").unwrap().0;
    let [_, y, _, h] = runtime.presented(&oldest_key).unwrap().0;
    assert!(
        y >= top - 0.5 && y + h <= top + height + 0.5,
        "{top} {height} {y} {h}"
    );
    runtime.update(|state, tx| {
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Ok("/tmp/report.bin".into()),
        );
        tx.instant();
    });
    runtime.frame(2.0);
    assert_eq!(mounted_download_rows(&runtime).len(), 1);
    runtime.key(KeyEvent {
        key: Key::Delete,
        mods: Default::default(),
    });
    runtime.frame(3.0);
    let files = runtime.state.browser.downloads();
    assert_eq!(files.len(), 300);
    assert!(!files.iter().any(|download| download.id == oldest));
}

#[test]
fn thousands_of_downloads_mount_only_a_window_of_rows_and_scroll_to_the_rest() {
    let state = AppState::new(Some("elaris://downloads"));
    let tab = state.browser.active_tab().unwrap().id();
    for index in 0..3_000 {
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Ok(format!("/tmp/file-{index}.bin").into()),
        );
    }
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (900.0, 600.0),
        elaris_ui::Env::default(),
    );
    for frame in 0..40 {
        runtime.frame(f64::from(frame) * 0.016);
    }
    let first = mounted_download_rows(&runtime);
    assert!(
        !first.is_empty() && first.len() < 100,
        "{} rows",
        first.len()
    );

    // The newest file is first; scroll to an older one far down the list.
    assert!(runtime.state.downloads_page.len() > 3_000);
    runtime.update(|_, tx| tx.scroll_to_instant(crate::ui::DOWNLOADS_SCROLL, 0.0, 1.0e6));
    for frame in 40..80 {
        runtime.frame(f64::from(frame) * 0.016);
    }
    let last = mounted_download_rows(&runtime);
    assert!(last.len() < 100);
    assert_ne!(first, last, "scrolling mounts different rows");
}

/// The Downloads page with one download per status, oldest first, settled at its top.
fn downloads_with(
    statuses: &[elaris_core::downloads::Status],
) -> (
    elaris_ui::Runtime<AppState>,
    Vec<elaris_core::downloads::DownloadId>,
    crate::engine::FakeEngine,
) {
    use elaris_core::downloads::{Download, DownloadId, Request};
    let mut state = AppState::new(Some("elaris://downloads"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let ids = statuses
        .iter()
        .map(|status| {
            let url = "https://example.com/big.iso";
            let request = Request::new(url);
            let id = DownloadId::next().unwrap();
            let mut download = Download::pending(id, &request, url.to_owned());
            download.status = *status;
            state.browser.seed_download(download);
            id
        })
        .collect();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (900.0, 860.0),
        elaris_ui::Env::default(),
    );
    for _ in 0..40 {
        runtime.frame(0.016);
    }
    (runtime, ids, fake)
}

/// Presses the Retry of the only `failed` download, which a new one in progress replaces.
fn retry(runtime: &mut elaris_ui::Runtime<AppState>, failed: elaris_core::downloads::DownloadId) {
    let retry = runtime
        .elements()
        .into_iter()
        .find(|element| element.label.as_deref() == Some("Retry download"))
        .expect("the failed row offers Retry");
    let [x, y, w, h] = retry.rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.016);
    let downloads = runtime.state.browser.downloads();
    assert!(downloads.iter().all(|download| download.id != failed));
}

/// Where each heading of the Downloads list starts in the window, top to bottom.
fn download_headings(runtime: &elaris_ui::Runtime<AppState>) -> Vec<(String, f32)> {
    let mut headings: Vec<(String, f32)> = runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| Some((element.text?, element.rect[1])))
        .filter(|(text, _)| text == "In progress" || text == "Earlier")
        .collect();
    headings.sort_by(|a, b| a.1.total_cmp(&b.1));
    headings
}

#[test]
fn a_download_retried_at_the_top_of_the_page_shows_its_progress_there() {
    use elaris_core::downloads::Status;
    // The newest comes first, so the failed one is the first row under Earlier.
    let mut statuses = vec![Status::Completed; 30];
    statuses.push(Status::Failed);
    let (mut runtime, ids, _fake) = downloads_with(&statuses);
    let before = download_headings(&runtime);
    assert_eq!(before.len(), 1, "{before:?}");
    retry(&mut runtime, ids[30]);
    page_settles(&mut runtime);
    let after = download_headings(&runtime);
    let titles: Vec<&str> = after.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(titles, ["In progress", "Earlier"]);
    assert_eq!(after[0].1, before[0].1, "the new group starts at the top");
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

/// Where a bookmark's row starts in the window.
fn bookmark_top(
    runtime: &elaris_ui::Runtime<AppState>,
    id: elaris_core::bookmarks::BookmarkId,
) -> f32 {
    let key = format!("bookmarks-row-{}", id.get());
    let row = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key.as_str()) && !element.exiting);
    row.unwrap_or_else(|| panic!("{key} is built")).rect[1]
}

#[test]
fn a_bookmark_moved_up_to_the_first_row_shows_there() {
    let bar = elaris_core::bookmarks::BookmarkId::BAR;
    let (mut runtime, ids) = forty_bookmarks();
    // With Reduce Motion it lands there at once.
    runtime.set_system_reduced_motion(true);
    page_settles(&mut runtime);
    let first = bookmark_top(&runtime, ids[0]);
    let second = bookmark_top(&runtime, ids[1]);
    runtime.update(|state, _| state.move_bookmark(ids[30], bar, 0));
    page_settles(&mut runtime);
    assert_eq!(bookmark_top(&runtime, ids[30]), first);
    assert_eq!(bookmark_top(&runtime, ids[0]), second);
}

#[test]
fn bookmarks_being_read_stay_in_place_as_another_becomes_the_first() {
    let bar = elaris_core::bookmarks::BookmarkId::BAR;
    let (mut runtime, ids) = forty_bookmarks();
    runtime.set_system_reduced_motion(true);
    runtime.update(|_, tx| tx.scroll_to_instant(crate::ui::BOOKMARKS_SCROLL, 0.0, 400.0));
    page_settles(&mut runtime);
    let read = bookmark_top(&runtime, ids[14]);
    runtime.update(|state, _| state.move_bookmark(ids[31], bar, 0));
    page_settles(&mut runtime);
    assert_eq!(bookmark_top(&runtime, ids[14]), read);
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

#[test]
fn thousands_of_bookmarks_mount_a_window_of_rows_and_the_open_menu_stays_anchored() {
    let mut state = AppState::new(Some("elaris://bookmarks"));
    state
        .change_bookmarks(|bookmarks| {
            for index in 0..3_000u64 {
                bookmarks.add_link(
                    elaris_core::bookmarks::BookmarkId::BAR,
                    &format!("Link {index}"),
                    &format!("https://example.com/{index}"),
                    index,
                )?;
            }
            Ok(())
        })
        .unwrap();
    let first = state.bookmarks().roots()[0].children()[0].id;
    state.bookmarks.row_menu = Some(first);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (900.0, 600.0),
        elaris_ui::Env::default(),
    );
    for frame in 0..40 {
        runtime.frame(f64::from(frame) * 0.016);
    }
    let rows = |runtime: &elaris_ui::Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .filter_map(|element| element.key)
            .filter(|key| key.starts_with("bookmarks-row-"))
            .count()
    };
    assert!(
        rows(&runtime) > 0 && rows(&runtime) < 100,
        "{}",
        rows(&runtime)
    );
    assert!(
        runtime
            .presented(&format!("bookmarks-menu-{}", first.get()))
            .is_some()
            || runtime
                .presented(&format!("bookmarks-more-{}", first.get()))
                .is_some(),
        "the open row's menu or its button is on screen"
    );
}

fn add_links(
    bookmarks: &mut elaris_core::bookmarks::Bookmarks,
    folder: elaris_core::bookmarks::BookmarkId,
) -> Result<(), elaris_core::bookmarks::Error> {
    for index in 0..500u64 {
        let url = format!("https://example.com/{index}");
        bookmarks.add_link(folder, &format!("Link {index}"), &url, index)?;
    }
    Ok(())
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

fn scroll_bookmarks_to_the_end(runtime: &mut elaris_ui::Runtime<AppState>) {
    runtime.update(|_, tx| tx.scroll_to_instant(crate::ui::BOOKMARKS_SCROLL, 0.0, 1.0e6));
    settle(runtime);
}

fn bookmark_on_screen(
    runtime: &elaris_ui::Runtime<AppState>,
    id: elaris_core::bookmarks::BookmarkId,
) -> bool {
    runtime
        .presented(&format!("bookmarks-row-{}", id.get()))
        .is_some_and(|([_, y, _, height], _)| y >= 0.0 && y + height <= 860.0)
}

fn focused_key(runtime: &elaris_ui::Runtime<AppState>) -> Option<String> {
    let mut elements = runtime.elements().into_iter();
    elements.find(|element| element.focused)?.key
}

#[test]
fn the_keyboard_goes_on_inside_a_bookmark_folder_it_opens() {
    use elaris_core::bookmarks::BookmarkId;
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut state = AppState::new(Some("elaris://bookmarks"));
    let (full, empty) = state
        .change_bookmarks(|bookmarks| {
            add_links(bookmarks, BookmarkId::BAR)?;
            let full = bookmarks.add_folder(BookmarkId::BAR, "Reading", 0)?;
            add_links(bookmarks, full)?;
            Ok((full, bookmarks.add_folder(BookmarkId::BAR, "Later", 0)?))
        })
        .unwrap();
    let first = state.bookmarks().get(full).unwrap().children()[0].id;
    let row = |id: BookmarkId| format!("bookmarks-row-{}", id.get());
    let mut runtime = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::default());
    for (folder, next) in [
        (full, row(first)),
        (empty, format!("bookmarks-folder-{}", empty.get())),
    ] {
        runtime.update(|state, _| state.bookmarks.page.open_folder(BookmarkId::BAR));
        settle(&mut runtime);
        // The folders' own rows are the last ones in the bar.
        scroll_bookmarks_to_the_end(&mut runtime);
        runtime.update(|_, tx| tx.focus(row(folder), true));
        settle(&mut runtime);
        assert_eq!(focused_key(&runtime), Some(row(folder)));
        runtime.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        settle(&mut runtime);
        assert_eq!(runtime.state.bookmarks.page.folder, folder);
        assert_eq!(focused_key(&runtime), Some(next));
    }
}

#[test]
fn bookmarking_all_tabs_shows_the_new_folder() {
    use elaris_core::bookmarks::BookmarkId;

    let mut state = AppState::new(Some("https://example.com/"));
    state
        .change_bookmarks(|bookmarks| {
            add_links(bookmarks, BookmarkId::BAR)?;
            add_links(bookmarks, BookmarkId::OTHER)
        })
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        elaris_ui::Env::default(),
    );
    settle(&mut runtime);
    let save = |runtime: &mut elaris_ui::Runtime<AppState>, when: &str| {
        runtime.update(|state, tx| state.bookmark_all_tabs(tx));
        settle(runtime);
        let folder = runtime.state.bookmarks.editor.take().expect("naming it").id;
        assert!(bookmark_on_screen(runtime, folder), "{when}");
    };
    // The folder goes after the 500 links already there.
    save(&mut runtime, "on a page just opened");

    runtime.update(|state, tx| {
        state.bookmarks.page.folder = BookmarkId::BAR;
        state.bookmarks.page.search.replace_text("Link");
        tx.scroll_to_instant(crate::ui::BOOKMARKS_SCROLL, 0.0, 0.0);
    });
    settle(&mut runtime);
    save(&mut runtime, "during a search");
    assert!(runtime.state.bookmarks.page.search.text.is_empty());
}

#[test]
fn the_new_folder_button_shows_the_folder_it_made() {
    let bar = elaris_core::bookmarks::BookmarkId::BAR;
    let mut state = AppState::new(Some("elaris://bookmarks"));
    state
        .change_bookmarks(|bookmarks| add_links(bookmarks, bar))
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        elaris_ui::Env::default(),
    );
    settle(&mut runtime);
    let press_new_folder = |runtime: &mut elaris_ui::Runtime<AppState>, when: &str| {
        let [x, y, width, height] = runtime
            .elements()
            .into_iter()
            .find(|element| {
                element.role == "button" && element.label.as_deref() == Some("New Folder")
            })
            .expect("the New Folder button")
            .rect;
        runtime.pointer_down(x + width / 2.0, y + height / 2.0);
        runtime.pointer_up(x + width / 2.0, y + height / 2.0);
        settle(runtime);
        let folder = runtime
            .state
            .bookmarks
            .editor
            .as_ref()
            .expect("naming it")
            .id;
        assert!(bookmark_on_screen(runtime, folder), "{when}");
        runtime.update(|state, _| state.close_bookmark_editor());
        settle(runtime);
    };
    // The folder goes after the 500 links already there.
    press_new_folder(&mut runtime, "in a long folder");

    runtime.update(|state, tx| {
        state.bookmarks.page.search.replace_text("Link");
        tx.scroll_to_instant(crate::ui::BOOKMARKS_SCROLL, 0.0, 0.0);
    });
    settle(&mut runtime);
    press_new_folder(&mut runtime, "during a search");
    assert!(runtime.state.bookmarks.page.search.text.is_empty());
}

#[test]
fn compact_toolbar_replaces_the_previous_pane_on_the_first_frame() {
    use elaris_core::settings::{AddressBarPosition, CompactToolbarStyle};
    use elaris_ui::{Env, Runtime};

    for style in CompactToolbarStyle::ALL {
        let mut state = AppState::new(Some("https://example.org"));
        state.set_address_bar(AddressBarPosition::CompactToolbar);
        state.set_compact_toolbar_style(style);
        let first = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("https://example.com").unwrap();
        let internal = state.browser.open_tab("elaris://settings").unwrap();
        state.browser.activate_tab(first);
        let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        window.frame(0.0);
        window.frame(1.0);
        for target in [second, internal, first] {
            window.update(|state, tx| {
                state.browser.activate_tab(target);
                tx.animated();
            });
            window.frame(0.016);
            let panes: Vec<_> = window
                .elements()
                .into_iter()
                .filter_map(|element| element.key)
                .filter(|key| key.starts_with("web-pane-"))
                .collect();
            let key = format!("web-pane-{}", target.raw());
            assert_eq!(panes, [key.as_str()], "{style:?}");
            assert_eq!(window.presented(&key).unwrap().1, 1.0, "{style:?}");
        }
    }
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
fn a_search_or_filter_without_matches_clears_from_its_empty_state() {
    type Field = fn(&mut AppState) -> &mut elaris_ui::TextEdit;
    let cases: [(&str, &str, &str, Field); 3] = [
        (
            "elaris://bookmarks",
            "bookmarks-empty-clear",
            crate::ui::BOOKMARKS_SEARCH,
            |state| &mut state.bookmarks.page.search,
        ),
        (
            "elaris://settings/sites",
            "site-filter-empty-clear",
            "site-filter",
            |state| &mut state.site_filter,
        ),
        (
            "elaris://settings/keyboard",
            "shortcut-filter-empty-clear",
            "shortcut-filter",
            |state| &mut state.shortcut_filter,
        ),
    ];
    for (page, button, field, input) in cases {
        let mut state = AppState::new(Some(page));
        // Without a saved site its filter has nothing to show.
        state
            .settings
            .site_zoom
            .insert("https://example.com".into(), 125);
        input(&mut state).replace_text("zzzz");
        let mut runtime = shown(state);
        press_by_keyboard(&mut runtime, button);
        assert!(input(&mut runtime.state).text.is_empty(), "{page}");
        assert_eq!(focused_key(&runtime).as_deref(), Some(field), "{page}");
        assert!(runtime.presented(button).is_none(), "{page}");
    }
}

#[test]
fn clearing_search_in_a_split_returns_focus_to_the_same_pane() {
    for (page, buttons, field) in [
        (
            "elaris://bookmarks",
            ["bookmarks-empty-clear", "bookmarks-search-clear"],
            crate::ui::BOOKMARKS_SEARCH,
        ),
        (
            "elaris://extensions",
            ["discover-empty-clear", "extensions-clear"],
            crate::ui::DISCOVER_SEARCH,
        ),
    ] {
        for button in buttons {
            let mut state = AppState::new(Some(page));
            let left = state.browser.active_tab().unwrap().id();
            let right = state.browser.duplicate_tab(left).unwrap();
            state.place_split_tab(right, 1);
            if field == crate::ui::BOOKMARKS_SEARCH {
                state.bookmarks.page.search.replace_text("zzzz");
            } else {
                state.extensions_page.list = Some(Vec::new());
                let catalog = &mut state.extensions_page.catalog;
                catalog.open = true;
                catalog.query = "zzzz".into();
                catalog.input.replace_text("zzzz");
            }
            let mut ui = elaris_ui::Runtime::new(
                state,
                crate::ui::view,
                (1600.0, 900.0),
                elaris_ui::Env::default(),
            );
            settle(&mut ui);
            let edge = ui.presented("right-page-viewport").unwrap().0[0];
            assert!(ui.presented(field).unwrap().0[0] < edge);
            let [x, y, w, h] = ui
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(button) && e.rect[0] >= edge)
                .unwrap()
                .rect;
            ui.pointer_down(x + w / 2.0, y + h / 2.0);
            ui.pointer_up(x + w / 2.0, y + h / 2.0);
            settle(&mut ui);
            let focused = ui.elements().into_iter().find(|e| e.focused).unwrap();
            assert_eq!(focused.key.as_deref(), Some(field), "{button}");
            assert!(focused.rect[0] >= edge, "{button}");
        }
    }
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

#[test]
fn an_extension_search_without_results_clears_from_its_empty_state() {
    let searched = |query: &str| {
        let mut state = AppState::new(Some("elaris://extensions"));
        state.extensions_page.list = Some(Vec::new());
        let catalog = &mut state.extensions_page.catalog;
        catalog.open = true;
        catalog.input.replace_text(query);
        catalog.query = query.to_owned();
        shown(state)
    };
    // An empty popular list has no search to clear.
    assert!(searched("").presented("discover-empty-clear").is_none());

    let mut runtime = searched("zzzz");
    press_by_keyboard(&mut runtime, "discover-empty-clear");
    let catalog = &runtime.state.extensions_page.catalog;
    assert!(catalog.input.text.is_empty());
    assert_eq!(
        focused_key(&runtime).as_deref(),
        Some(crate::ui::DISCOVER_SEARCH)
    );
}
