// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::ExtensionFilter;
use crate::ui::{DISCOVER_SEARCH, EXTENSIONS_SEARCH};
use elaris_ui::{Key, KeyEvent, Mods};

impl Page {
    pub(super) fn press(&mut self, key: &str) {
        self.runtime.settle_all();
        self.runtime.frame(0.0);
        let (x, y) = self
            .runtime
            .find(key)
            .unwrap_or_else(|| panic!("missing {key}"));
        self.runtime.pointer_move(x, y);
        self.runtime.pointer_down(x, y);
        self.runtime.pointer_up(x, y);
        self.frame();
    }

    pub(super) fn key(&mut self, key: Key) {
        self.runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        self.frame();
    }

    pub(super) fn focused(&self, key: &str) -> bool {
        self.runtime
            .elements()
            .iter()
            .any(|el| !el.exiting && el.focused && el.key.as_deref() == Some(key))
    }
}

#[test]
fn installed_search_is_local_combines_with_filters_and_clears_without_losing_details() {
    let mut page = Page::open();
    let mut reader = extension("read@example.org", true);
    reader.name = "Lécteur".into();
    page.answer(list(vec![reader, extension("notes", false)]));
    page.press("extension-permissions-read@example.org");
    page.runtime.update(AppState::open_find);
    page.frame();
    assert!(page.focused(EXTENSIONS_SEARCH));
    assert!(!page.runtime.state.find_open);
    page.key(Key::Text("  LÉC".into()));
    assert!(page.runtime.find("extension-read@example.org").is_some());
    assert!(page.runtime.find("extension-notes").is_none());
    page.runtime.update(AppState::open_find);
    page.frame();
    page.key(Key::Text("@EXAMPLE".into()));
    assert_eq!(page.runtime.state.extensions_page.search.text, "@EXAMPLE");
    assert!(page.runtime.find("extension-read@example.org").is_some());
    page.press("extensions-filter-field");
    page.press("extensions-filter-item2");
    assert_eq!(
        page.runtime.state.extensions_page.filter,
        ExtensionFilter::Disabled
    );
    assert!(page.runtime.find("extension-read@example.org").is_none());
    page.press("extensions-reset");
    assert!(page.runtime.find("extension-notes").is_some());
    assert!(
        page.runtime
            .find("extension-permissions-list-read@example.org")
            .is_some()
    );
    page.press(EXTENSIONS_SEARCH);
    page.key(Key::Text("notes".into()));
    page.key(Key::Escape);
    assert!(page.runtime.state.extensions_page.search.text.is_empty());
    assert!(
        page.runtime
            .state
            .extensions_page
            .catalog
            .input
            .text
            .is_empty()
    );
    assert!(!page.runtime.state.extensions_page.catalog.busy());
    assert_eq!(page.sent(), [ExtensionManagement::List]);
}

#[test]
fn status_filters_distinguish_pin_access_and_recovery_actions() {
    let mut page = Page::open();
    let mut private = extension("reader", true);
    private.private_browsing_allowed = true;
    let mut failed = extension("broken", true);
    failed.loaded = false;
    failed.load_error = Some("Invalid signature.".into());
    let mut review = extension("review", true);
    review.loaded = false;
    review.can_review = true;
    let mut pending = extension("deleted", false);
    pending.removal_pending = true;
    page.answer(list(vec![
        extension("notes", false),
        private,
        failed,
        review,
        pending,
    ]));
    page.press("extension-pin-reader");
    for (i, expected) in [
        (3, vec!["reader"]),
        (4, vec!["reader"]),
        (2, vec!["notes"]),
        (1, vec!["reader", "broken", "review"]),
        (5, vec!["broken", "review", "deleted"]),
    ] {
        page.press("extensions-filter-field");
        page.press(&format!("extensions-filter-item{i}"));
        for id in ["reader", "notes", "broken", "review", "deleted"] {
            assert_eq!(
                page.runtime.find(&format!("extension-{id}")).is_some(),
                expected.contains(&id),
                "filter {i}, {id}"
            );
        }
    }
    assert!(page.runtime.find("extension-review-review").is_some());
    assert!(page.runtime.find("extension-review-broken").is_none());
    assert!(
        page.runtime
            .find("page-switch-0-extension-enabled-deleted")
            .is_none()
    );
    assert!(
        page.runtime
            .accessibility_json()
            .to_string()
            .contains("Invalid signature.")
    );
}

#[test]
fn discover_uses_its_own_query_and_manage_reveals_an_installed_result() {
    let mut page = Page::open();
    page.answer(list(vec![extension("reader", true)]));
    page.runtime.update(|state, _| {
        let p = &mut state.extensions_page;
        p.search.replace_text("different");
        p.filter = ExtensionFilter::Disabled;
        p.catalog.open = true;
        p.catalog.input.replace_text("reading");
        p.catalog.results.push(
            serde_json::from_value(serde_json::json!({
                "guid":"reader", "name":{"en-US":"Reader"}, "authors":[{"name":"Example"}],
                "summary":{"en-US":"Read without distractions."},
                "current_version":{"version":"1.0","file":{"status":"public","url":"","hash":""}}
            }))
            .unwrap(),
        );
    });
    page.frame();
    page.runtime.update(AppState::open_find);
    page.frame();
    assert!(page.focused(DISCOVER_SEARCH));
    page.key(Key::Text("new query".into()));
    assert_eq!(
        page.runtime.state.extensions_page.catalog.input.text,
        "new query"
    );
    assert_eq!(page.runtime.state.extensions_page.search.text, "different");
    assert!(!page.runtime.state.extensions_page.catalog.busy());
    page.press("discover-add-reader");
    assert!(!page.runtime.state.extensions_page.catalog.open);
    assert!(page.runtime.state.extensions_page.search.text.is_empty());
    assert!(page.runtime.state.extensions_page.filter == ExtensionFilter::All);
    assert!(
        page.runtime
            .find("extension-permissions-list-reader")
            .is_some()
    );
    assert!(page.focused("extension-permissions-reader"));
    assert_eq!(page.sent(), [ExtensionManagement::List]);
}

#[test]
fn show_details_reaches_an_offscreen_extension_after_the_list_arrives() {
    let mut page = Page::open();
    page.runtime
        .update(|state, tx| state.show_extension_details("extension-25", tx));
    page.frame();
    page.answer(list(
        (1..=32)
            .map(|id| extension(&format!("extension-{id}"), true))
            .collect(),
    ));
    for _ in 0..30 {
        page.runtime.frame(0.016);
    }
    let key = "extension-permissions-extension-25";
    assert!(page.focused(key));
    let [_, y, _, h] = page.runtime.presented(key).unwrap().0;
    let [_, top, _, height] = page
        .runtime
        .presented(crate::ui::EXTENSIONS_SCROLL)
        .unwrap()
        .0;
    assert!(
        y >= top && y + h <= top + height,
        "details at {y} outside {top}+{height}"
    );
    assert!(
        page.runtime
            .find("extension-permissions-list-extension-25")
            .is_some()
    );
}

#[test]
fn switching_tabs_keeps_the_extensions_view_and_its_scroll_position() {
    use crate::ui::EXTENSIONS_SCROLL;
    let mut page = Page::open();
    let ids: Vec<_> = (0..32).map(|id| format!("extension-{id}")).collect();
    page.answer(list(ids.iter().map(|id| extension(id, true)).collect()));
    let extensions = page.tab;
    let other = page
        .runtime
        .state
        .browser
        .open_tab("elaris://downloads")
        .unwrap();
    let show = |page: &mut Page, tab| {
        page.runtime.update(move |state, _| state.activate(tab));
        settle(&mut page.runtime);
    };
    let top = |page: &Page, key: &str| page.runtime.presented(key).unwrap().0[1];
    show(&mut page, extensions);
    for (region, first) in [
        (EXTENSIONS_SCROLL, "extension-extension-0"),
        ("discover-scroll", "discover-extension-0"),
    ] {
        if region != EXTENSIONS_SCROLL {
            page.runtime.update({
                let ids = ids.clone();
                move |state, _| {
                    let catalog = &mut state.extensions_page.catalog;
                    catalog.open = true;
                    catalog.results = ids
                        .iter()
                        .map(|id| {
                            serde_json::from_value(serde_json::json!({
                                "guid":id, "name":{"en-US":id}, "authors":[{"name":"Example"}],
                                "summary":{"en-US":"Read without distractions."},
                                "current_version":{"version":"1.0","file":{"status":"public","url":"","hash":""}}
                            }))
                            .unwrap()
                        })
                        .collect();
                }
            });
            settle(&mut page.runtime);
        }
        let start = top(&page, first);
        page.runtime
            .update(move |_, tx| tx.scroll_to_instant(region, 0.0, 60.0));
        settle(&mut page.runtime);
        let scrolled = top(&page, first);
        assert!(scrolled < start);
        show(&mut page, other);
        assert!(page.runtime.presented(region).is_none());
        show(&mut page, extensions);
        assert_eq!(top(&page, first), scrolled, "{region}");
    }

    show(&mut page, other);
    page.runtime.update(crate::app::open_extensions);
    settle(&mut page.runtime);
    let region = top(&page, EXTENSIONS_SCROLL);
    assert!(
        top(&page, "extension-extension-0") >= region,
        "opening the page from a menu starts at the top"
    );
}

#[test]
fn removal_waits_for_explicit_confirmation_and_is_cancelled_by_a_registry_change() {
    let mut page = Page::open();
    page.answer(list(vec![extension("a", true), extension("b", false)]));
    page.press("extension-permissions-a");
    page.press("extension-remove-a");
    assert_eq!(
        page.runtime.state.extensions_page.removing.as_deref(),
        Some("a")
    );
    assert!(page.focused("extensions-cancel-removal"));
    page.key(Key::Escape);
    assert!(page.runtime.state.extensions_page.removing.is_none());
    page.press("extension-remove-a");
    page.press("extensions-cancel-removal");
    assert!(page.runtime.find("extensions-confirm-removal").is_none());
    page.press("extension-remove-a");
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    page.runtime.state.retry_extensions();
    page.answer(list(vec![extension("b", false)]));
    assert!(page.runtime.find("extensions-confirm-removal").is_none());
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    page.press("extension-permissions-b");
    page.press("extension-remove-b");
    page.press("extensions-confirm-removal");
    assert_eq!(page.sent(), [ExtensionManagement::Remove("b".into())]);
    assert!(page.runtime.find("extensions-confirm-removal").is_none());
}

#[test]
fn listing_error_can_retry_without_exposing_install_until_it_recovers() {
    let mut page = Page::open();
    page.answer(Err("Unavailable".into()));
    assert!(page.runtime.find("extensions-install").is_none());
    page.press("extensions-retry");
    assert_eq!(
        page.sent(),
        [ExtensionManagement::List, ExtensionManagement::List]
    );
    page.answer(list(vec![]));
    assert!(page.runtime.find("extensions-install").is_some());
    assert!(page.runtime.find("extensions-browse").is_some());
    assert!(page.runtime.find("extensions-retry").is_none());
}
