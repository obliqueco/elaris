// SPDX-License-Identifier: GPL-3.0-only

//! The address bar's offer to open a copied link.

use super::*;
use crate::omnibox::{Action, Glyph, Mode};
use crate::ui::theme::WINDOW_MIN_SIZE;
use elaris_core::bookmarks::BookmarkId;
use elaris_core::settings::TabLayout;
use elaris_ui::{ClipboardOffer, Runtime, clipboard::MemoryClipboard};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const PAGE: &str = "https://example.com/article";
const COPIED: &str = "https://copied.example/post";

/// A window with the setting on and `text` on its clipboard.
fn window(
    mut state: AppState,
    text: &str,
    size: (f32, f32),
) -> (Runtime<AppState>, MemoryClipboard) {
    state.set_suggest_copied_links(true);
    let mut runtime = Runtime::new(state, crate::ui::view, size, elaris_ui::Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    let clipboard = elaris_ui::clipboard::memory();
    clipboard.set_text(text);
    runtime.use_clipboard(&clipboard);
    runtime.frame(0.0);
    (runtime, clipboard)
}

fn settle_frames(runtime: &mut Runtime<AppState>) {
    for _ in 0..30 {
        runtime.frame(0.016);
    }
}

fn open(runtime: &mut Runtime<AppState>, mode: Mode) {
    runtime.update(|state, tx| {
        state.open_omnibox(mode);
        tx.focus("omnibox-input", false);
    });
    settle_frames(runtime);
}

/// Where the copied link is in the list, and what it opens.
fn offered(runtime: &Runtime<AppState>) -> Option<(usize, String)> {
    runtime
        .state
        .suggestions()
        .iter()
        .enumerate()
        .find(|(_, row)| row.glyph == Glyph::Link)
        .map(|(index, row)| match &row.action {
            Action::Navigate(url) => (index, url.clone()),
            _ => panic!("a copied link only opens"),
        })
}

#[test]
fn a_copied_link_is_first_in_an_empty_field_and_second_on_a_page() {
    let (mut runtime, _) = window(AppState::new(Some(PAGE)), COPIED, (960.0, 540.0));
    open(&mut runtime, Mode::New);
    assert_eq!(offered(&runtime), Some((0, COPIED.to_owned())));
    open(&mut runtime, Mode::Current);
    assert_eq!(offered(&runtime), Some((1, COPIED.to_owned())));
    assert_eq!(active_url(&runtime.state), PAGE);

    runtime.update(|state, _| {
        state.omnibox.input.replace_text("rust".to_owned());
        state.omnibox_edited();
    });
    settle_frames(&mut runtime);
    assert_eq!(offered(&runtime), None);
}

#[test]
fn the_clipboard_is_only_used_where_it_may_be_and_has_something_to_offer() {
    type Change = fn(&mut AppState);
    let bare = "http://example.com";
    let cases: [(&str, &str, Change, bool); 5] = [
        (
            PAGE,
            COPIED,
            |state| state.set_suggest_copied_links(false),
            false,
        ),
        (PAGE, COPIED, |state| state.browser.private = true, false),
        (PAGE, PAGE, |_| {}, true),
        (bare, bare, |_| {}, true),
        (PAGE, "hunter2", |_| {}, true),
    ];
    for (index, (page, text, change, may_read)) in cases.into_iter().enumerate() {
        let (mut runtime, clipboard) = window(AppState::new(Some(page)), "", (960.0, 540.0));
        change(&mut runtime.state);
        let read = Arc::new(AtomicBool::new(false));
        let reading = Arc::clone(&read);
        clipboard.set_offer(ClipboardOffer::new().mime_lazy(
            "text/plain;charset=utf-8",
            move || {
                reading.store(true, Ordering::Relaxed);
                Some(text.into())
            },
        ));
        // Putting the text there reads it too.
        read.store(false, Ordering::Relaxed);
        open(&mut runtime, Mode::Current);
        assert_eq!(offered(&runtime), None, "case {index}");
        assert_eq!(read.load(Ordering::Relaxed), may_read, "case {index}");
    }
}

#[test]
fn coming_back_to_the_window_offers_what_was_copied_meanwhile() {
    let (mut runtime, clipboard) = window(AppState::new(Some(PAGE)), "notes", (960.0, 540.0));
    open(&mut runtime, Mode::New);
    assert_eq!(offered(&runtime), None);
    runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
    clipboard.set_text(COPIED);
    runtime.update(|state, tx| crate::app::on_window_focus(state, true, tx));
    settle_frames(&mut runtime);
    assert_eq!(offered(&runtime), Some((0, COPIED.to_owned())));
}

#[test]
fn a_picked_result_stays_picked_unless_it_was_the_link_replaced() {
    let saved = format!("{PAGE}/next");
    // The row picked, what is copied next, and the row picked after that.
    for (picked, text, kept) in [
        (2, "https://other.example/", Some(2)),
        (2, "notes", Some(1)),
        (1, "https://other.example/", None),
    ] {
        let state = AppState::new(Some(PAGE));
        state
            .bookmarks()
            .add_link(BookmarkId::BAR, "Next", &saved, 0)
            .unwrap();
        let (mut runtime, clipboard) = window(state, COPIED, (960.0, 540.0));
        open(&mut runtime, Mode::Current);
        let rows = runtime.state.suggestions();
        assert_eq!(rows[1].glyph, Glyph::Link);
        assert_eq!(rows[2].action, Action::VisitRecent(saved.clone()));
        runtime.state.omnibox.move_selection(rows.len(), picked);

        runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
        clipboard.set_text(text);
        runtime.update(|state, tx| crate::app::on_window_focus(state, true, tx));
        settle_frames(&mut runtime);

        let omnibox = &runtime.state.omnibox;
        assert_eq!(omnibox.selection_moved, kept.is_some(), "{picked} {text}");
        assert_eq!(omnibox.selected, kept.unwrap_or(0), "{picked} {text}");
        if let Some(row) = kept {
            assert_eq!(runtime.state.suggestions()[row].action, rows[2].action);
        }
    }
}

#[test]
fn a_long_copied_link_keeps_its_row_in_the_window_and_its_title_whole() {
    let long = format!("{COPIED}/{}", "a".repeat(1500));
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        for compact in [false, true] {
            for width in [WINDOW_MIN_SIZE.0, 2560.0] {
                for (mode, index) in [(Mode::New, 0), (Mode::Current, 1)] {
                    let [short, long] = [COPIED, long.as_str()].map(|url| {
                        let mut state = AppState::new(Some(PAGE));
                        state.set_tab_layout(layout);
                        state.set_compact_tabs(compact);
                        let (mut runtime, _) = window(state, url, (width, 540.0));
                        open(&mut runtime, mode);
                        let row = runtime
                            .presented(&format!("omnibox-result-{index}"))
                            .unwrap()
                            .0;
                        let title = runtime
                            .elements()
                            .into_iter()
                            .find(|item| item.text.as_deref() == Some("Open copied link"))
                            .unwrap()
                            .rect;
                        (row, title)
                    });
                    let case = format!("{layout:?} compact={compact} {width} row {index}");
                    assert_eq!(short, long, "{case}");
                    let ([x, _, w, _], _) = long;
                    assert!(x >= 0.0 && x + w <= width, "{case}: {x} + {w}");
                }
            }
        }
    }
}
