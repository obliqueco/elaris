// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::{AddressBarPosition, LayoutPresetId, NewTabPosition, SidebarSide};
use elaris_core::shared_settings::SettingsGroup;
use elaris_ui::{Env, Runtime};

use super::search::search;
use super::{CATEGORIES, KEYBOARD_CATEGORY, SCROLL};
use crate::app::AppState;
use crate::ui::components::menu::open_submenu;

fn runtime(state: AppState) -> Runtime<AppState> {
    runtime_sized(state, (1280.0, 860.0))
}

fn runtime_sized(state: AppState, size: (f32, f32)) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, size, Env::new(false, 1.0));
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    runtime
}

fn settings_state(category: &'static str) -> AppState {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category(category);
    state
}

#[test]
fn spacing_between_layout_previews_stays_even_when_selection_changes() {
    for width in [640.0, 1001.0, 1280.0] {
        let mut ui = runtime_sized(settings_state("settings-layout"), (width, 1200.0));
        let keys = NewTabPosition::ALL.map(|p| format!("new-tab-button-{}", p.config_key()));
        for key in &keys {
            click(&mut ui, key);
            let tiles = keys.each_ref().map(|key| rect(&ui, key).unwrap());
            for pair in tiles.windows(2) {
                let [x, y, w, h] = pair[0];
                let [nx, ny, nw, nh] = pair[1];
                assert!(
                    w > 0.0 && (w - nw).abs() <= 1.0 && y == ny && h == nh,
                    "{pair:?}"
                );
                assert!(
                    (nx - x - w - crate::ui::theme::SETTINGS_OPTION_GAP).abs() <= 1.0,
                    "{pair:?}"
                );
            }
        }
    }
}

#[test]
fn webpage_themes_switch_is_searchable_and_reversible() {
    let mut state = settings_state("settings-experimental");
    state.set_space_theme(Some(Default::default()));
    let mut ui = runtime(state);
    let hits = search("webpage themes", &ui.state, CATEGORIES);
    assert_eq!(hits[0].category, "settings-experimental");
    let key = "page-switch-0-webpage-themes";
    let initial = ui.presented(key).unwrap();
    for enabled in [true, false] {
        click(&mut ui, key);
        assert_eq!(ui.state.settings.webpage_themes, enabled);
        for _ in 0..60 {
            ui.frame(0.016);
            assert_eq!(ui.presented(key), Some(initial));
        }
        assert_eq!(ui.presented("pane-grain-0").is_some(), !enabled);
    }
}

#[test]
fn settings_switch_fallback_tracks_live_state_and_keeps_the_native_frame() {
    let mut ui = runtime(settings_state("settings-general"));
    let key = "page-switch-0-confirm-quit";
    let frame = rect(&ui, key).unwrap();
    assert_eq!([frame[2], frame[3]], [44.0, 20.0]);
    let before = ui.state.settings.confirm_quit;
    click(&mut ui, key);
    assert_eq!(ui.state.settings.confirm_quit, !before);
    assert_eq!(rect(&ui, key), Some(frame));
    click(&mut ui, key);
    assert_eq!(ui.state.settings.confirm_quit, before);
}

#[test]
fn spacing_aligns_switches_and_dialog_actions() {
    use crate::ui::theme::ACTION_HEIGHT;
    use elaris_ui::tok::space;

    for width in [640.0, 1280.0] {
        let mut ui = runtime_sized(settings_state("settings-general"), (width, 1200.0));
        let mut trailing = None;
        for key in [
            "setting-confirm-quit",
            "setting-feedback-button",
            "setting-ask-download-location",
            "setting-hide-idle-downloads",
        ] {
            let [x, y, w, h] = rect(&ui, key).unwrap();
            let [sx, sy, sw, sh] = ui
                .elements()
                .into_iter()
                .find(|e| {
                    e.key.as_deref() == Some("control")
                        && !e.exiting
                        && (y..y + h).contains(&e.rect[1])
                })
                .unwrap_or_else(|| panic!("no switch in {key}"))
                .rect;
            assert!((sx + sw - x - w).abs() <= 1.0, "{key}");
            assert!((sy + sh / 2.0 - y - h / 2.0).abs() <= 1.0, "{key}");
            assert!((sx - *trailing.get_or_insert(sx)).abs() <= 1.0, "{key}");
        }
        ui.update(|state, _| state.edit_profile(None));
        for _ in 0..30 {
            ui.frame(0.016);
        }
        let [x, y, w, h] = rect(&ui, "profile-cancel").unwrap();
        let [sx, sy, sw, sh] = rect(&ui, "profile-save").unwrap();
        let [left, _, width, _] = rect(&ui, "profile-editor").unwrap();
        assert!(x >= left && sx + sw <= left + width + 1.0);
        assert_eq!((y, h, sh), (sy, ACTION_HEIGHT, ACTION_HEIGHT));
        assert!((sx - x - w - space::S2).abs() <= 1.0);
    }
}

fn keys(runtime: &Runtime<AppState>) -> Vec<String> {
    runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.key)
        .collect()
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .map(|element| element.rect)
}

fn click(runtime: &mut Runtime<AppState>, key: &str) {
    let [x, y, width, height] = rect(runtime, key).unwrap_or_else(|| panic!("no {key}"));
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    for _ in 0..10 {
        runtime.frame(0.016);
    }
}

/// The key of the row labelled `label` among the menu rows whose keys start with `rows`.
fn menu_row(runtime: &Runtime<AppState>, rows: &str, label: &str) -> String {
    runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting && element.label.as_deref() == Some(label))
        .find_map(|element| element.key.filter(|key| key.starts_with(rows)))
        .unwrap_or_else(|| panic!("no {label} in {rows}"))
}

/// The page and the registry that search reads must agree: every entry the page should show is
/// there, and every row the page builds from an entry is registered. Each variant flips settings,
/// or makes the window private, to show or hide rows.
#[test]
fn every_visible_entry_has_its_row_and_every_row_its_entry() {
    let state = settings_state("settings-general");
    let defaults = state.settings.clone();
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        Env::new(false, 1.0),
    );
    for category in CATEGORIES {
        let mut check = |name: &str, vary: fn(&mut AppState)| {
            runtime.update(|state, tx| {
                state.settings.clone_from(&defaults);
                state.browser.private = false;
                vary(state);
                state.select_settings_category(category.nav.key, tx);
            });
            runtime.frame(0.016);
            assert_eq!(runtime.state.settings_category(), category.nav.key);
            let shown = keys(&runtime);
            for entry in category.entries {
                let present = shown.contains(&entry.key());
                assert_eq!(
                    present,
                    (entry.visible)(&runtime.state),
                    "{name}: {} in {}",
                    entry.id,
                    category.nav.title,
                );
            }
            for key in shown.iter().filter(|key| key.starts_with("setting-")) {
                if matches!(key.as_str(), "setting-copy" | "setting-highlight") {
                    continue;
                }
                assert!(
                    category.entries.iter().any(|entry| entry.key() == *key),
                    "{name}: {key} on {} has no entry",
                    category.nav.title,
                );
            }
        };
        check("default", |_| {});
        check("private window", |state| state.browser.private = true);
        match category.nav.key {
            "settings-appearance" => check("grain on, glass off", |state| {
                state.settings.grain_enabled = true;
                state.settings.glass_enabled = false;
            }),
            "settings-performance" => check("memory saver off", |state| {
                state.settings.memory_saver = elaris_memory_saver::MemorySaver::Off;
            }),
            _ => {}
        }
    }
}

#[test]
fn settings_search_entries_follow_reading_order() {
    let mut state = settings_state("settings-general");
    state.settings.profile_switch_mode = elaris_core::settings::ProfileSwitchMode::NewWindow;
    state.settings.grain_enabled = true;
    state
        .settings
        .content_blocking
        .disabled_sites
        .insert("example.org".into());
    state.set_space_theme(Some(Default::default()));
    let mut ui = runtime(state);
    for category in CATEGORIES {
        ui.update(|state, tx| state.select_settings_category(category.nav.key, tx));
        ui.frame(0.016);
        let expected: Vec<_> = category
            .entries
            .iter()
            .filter(|entry| (entry.visible)(&ui.state))
            .map(|entry| entry.key())
            .collect();
        let rows: Vec<_> = keys(&ui)
            .into_iter()
            .filter(|key| expected.contains(key))
            .collect();
        assert_eq!(rows, expected, "{}", category.nav.title);
    }
}

#[test]
fn navigation_lists_every_category() {
    for width in [640.0, 1280.0] {
        let shown = keys(&runtime_sized(
            settings_state("settings-general"),
            (width, 860.0),
        ));
        for category in super::settings_categories() {
            assert!(shown.contains(&format!("{category}-nav")), "{category}");
        }
    }
}

#[test]
fn compact_categories_have_readable_labels_and_reachable_targets() {
    for width in [640.0, 720.0, 980.0] {
        let ui = runtime_sized(settings_state("settings-general"), (width, 860.0));
        let [x, _, w, _] = rect(&ui, "settings-strip").unwrap();
        let elements = ui.elements();
        for category in CATEGORIES {
            let key = format!("{}-nav", category.nav.key);
            let [left, _, width, _] = rect(&ui, &key).unwrap();
            let title = format!("{key}-title");
            let label = elements
                .iter()
                .find(|e| e.key.as_deref() == Some(&title))
                .unwrap();
            assert_eq!(label.text.as_deref(), Some(category.nav.short));
            assert!(left >= x && left + width <= x + w + 1.0, "{key}");
            assert!(
                !label.text_cut && label.text_size.unwrap()[0] <= width,
                "{key}"
            );
        }
    }
}

#[test]
fn search_groups_reveal_all_matches_and_reset_for_a_new_query() {
    let mut state = settings_state("settings-general");
    state.settings_search.replace_text("tab");
    let hits = search("tab", &state, CATEGORIES);
    let mut ui = runtime_sized(state, (1280.0, 1600.0));
    let visible = |ui: &Runtime<AppState>| {
        keys(ui)
            .into_iter()
            .filter(|key| key.starts_with("result-"))
            .collect::<Vec<_>>()
    };
    assert_eq!(visible(&ui)[0], format!("result-{}", hits[0].target));
    assert!(visible(&ui).len() < hits.len());
    for key in keys(&ui)
        .into_iter()
        .filter(|key| key.starts_with("more-settings-"))
    {
        ui.update(|_, tx| tx.scroll_center_in_instant(SCROLL, &key));
        ui.frame(0.0);
        click(&mut ui, &key);
    }
    let all = visible(&ui);
    assert_eq!(all.len(), hits.len());
    for hit in hits {
        assert!(all.contains(&format!("result-{}", hit.target)));
    }
    ui.update(|_, tx| tx.focus(super::shell::SEARCH_FIELD, false));
    ui.frame(0.0);
    ui.ime(elaris_ui::Ime::Commit("s".into()));
    ui.frame(0.016);
    assert!(ui.state.expanded_search_groups.is_empty());
}

#[test]
fn global_privacy_control_is_searchable_independent_of_shields_and_read_only_in_private() {
    let mut state = settings_state("settings-privacy");
    state.settings.content_blocking.enabled = false;
    let ui = runtime(state);
    let key = "page-switch-0-global-privacy-control";
    let hit = search("gpc", &ui.state, CATEGORIES).remove(0);
    assert_eq!(hit.target, "setting-global-privacy-control");
    assert!(ui.state.global_privacy_control());
    assert!(rect(&ui, key).is_some());
    let private = runtime(AppState::new_private_window_with_url(
        "elaris://settings/privacy",
    ));
    assert!(rect(&private, &hit.target).is_some());
    assert!(rect(&private, key).is_none());
    assert!(private.state.global_privacy_control());
}

#[test]
fn privacy_exposes_filter_matches_and_only_clears_on_quit_by_choice() {
    let mut ui = runtime(settings_state("settings-privacy"));
    let saved = ui.state.settings.clear_on_quit.clone();
    let hit = search("cookie banners", &ui.state, CATEGORIES).remove(0);
    assert_eq!(hit.target, "setting-easyListCookie");
    assert!(rect(&ui, &hit.target).is_some());
    let history = "page-switch-0-history";
    assert!(rect(&ui, history).is_none());
    click(&mut ui, "settings-clear-on-quit-options");
    assert!(rect(&ui, history).is_some());
    click(&mut ui, "settings-clear-on-quit-options");
    assert!(rect(&ui, history).is_none());
    assert_eq!(ui.state.settings.clear_on_quit, saved);
}

#[test]
fn switches_explain_themselves_on_the_page() {
    for width in [640.0, 1280.0] {
        let ui = runtime_sized(settings_state("settings-general"), (width, 1800.0));
        let explanation = "Prevents closing Elaris and all your tabs by accident.";
        assert!(
            ui.elements()
                .iter()
                .any(|element| element.text.as_deref() == Some(explanation)),
            "{width}"
        );
    }
}

#[test]
fn filter_choices_leave_while_blocking_is_off() {
    let mut state = settings_state("settings-privacy");
    let shown = |ui: &Runtime<AppState>, text: &str| {
        ui.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some(text))
    };
    let on = runtime_sized(settings_state("settings-privacy"), (1280.0, 2400.0));
    assert!(shown(&on, "Cookie banners"));
    assert!(rect(&on, "setting-custom-filter-rules").is_some());
    state.settings.content_blocking.enabled = false;
    let off = runtime_sized(state, (1280.0, 2400.0));
    assert!(rect(&off, "setting-content-blocking").is_some());
    assert!(!shown(&off, "Cookie banners"));
    assert!(rect(&off, "setting-custom-filter-rules").is_none());
}

#[test]
fn entry_ids_are_unique_across_pages() {
    let mut seen = std::collections::BTreeSet::new();
    for category in CATEGORIES {
        for entry in category.entries {
            assert!(seen.insert(entry.id), "duplicate entry id {}", entry.id);
        }
    }
}

#[test]
fn search_finds_titles_keywords_and_shortcuts_and_skips_hidden_rows() {
    let state = AppState::new(None);
    let first = |query: &str| search(query, &state, CATEGORIES).into_iter().next();

    let cookies = first("cookies").expect("cookies");
    assert_eq!(cookies.category, "settings-privacy");
    let zoom = first("zoom").expect("zoom");
    assert_eq!(zoom.target, "setting-page-zoom");
    let shortcut = first("reopen closed tab").expect("a shortcut");
    assert_eq!(shortcut.category, KEYBOARD_CATEGORY);
    assert!(shortcut.target.starts_with("shortcut-"));
    assert!(first("zzzz-no-such-setting").is_none());

    // Grain's strength has no row while grain is off, so it can't be a result.
    let hits = search("grain intensity", &state, CATEGORIES);
    assert!(
        hits.iter()
            .all(|hit| hit.target != "setting-grain-intensity")
    );
    let mut grainy = AppState::new(None);
    grainy.settings.grain_enabled = true;
    let hits = search("grain intensity", &grainy, CATEGORIES);
    assert_eq!(hits[0].target, "setting-grain-intensity");
}

#[test]
fn settings_search_distinguishes_actions_from_related_preferences() {
    let mut state = settings_state("settings-general");
    for (query, id) in [
        ("feedback", "send-feedback"),
        ("send feedback", "send-feedback"),
        ("show the send feedback button", "feedback-button"),
        ("updates", "software-updates"),
        ("filter updates", "filter-updates"),
        ("default web browser", "default-browser"),
        ("startup", "startup"),
        ("restore session", "startup"),
        ("restore tabs", "startup"),
        ("downloads", "download-location"),
        ("content blocking", "content-blocking"),
        ("import from a file", "import-bookmarks-file"),
        ("tab", "browser-layout"),
        ("tabs", "browser-layout"),
        ("new tab button", "new-tab-button"),
        (
            "ask which profile to use for each new tab",
            "ask-new-tab-profile",
        ),
        ("address bar", "address-bar"),
        ("write your own rules", "custom-filter-rules"),
        ("privacy notice", "privacy-notice"),
        ("saved sites", "site-exceptions"),
        ("import a browser export", "import-bookmarks-file"),
        ("open pinned pages on launch", "pinned-restore-home"),
        ("clear on quit", "clear-on-quit"),
        ("reset all settings", "reset-settings"),
        ("reset settings", "reset-settings"),
        (
            "open tabs of another profile in that profile's space",
            "profile-tabs-in-own-space",
        ),
    ] {
        let hit = search(query, &state, CATEGORIES)
            .into_iter()
            .next()
            .expect(query);
        assert_eq!(hit.target, format!("setting-{id}"), "{query}");
    }
    state
        .settings
        .content_blocking
        .disabled_sites
        .insert("example.org".into());
    for (private, blocking) in [(false, false), (true, true)] {
        state.browser.private = private;
        state.settings.content_blocking.enabled = blocking;
        let found = |query, id| {
            search(query, &state, CATEGORIES)
                .iter()
                .any(|hit| hit.target == id)
        };
        assert!(!found("filter updates", "setting-filter-updates"));
        assert_eq!(
            found("shields exceptions", "setting-shields-exceptions"),
            !private
        );
        assert_eq!(found("send feedback", "setting-send-feedback"), !private);
    }
}

#[test]
fn choosing_a_result_opens_its_page_highlights_the_row_and_the_highlight_ends() {
    let mut runtime = runtime(settings_state("settings-general"));
    runtime.update(|state: &mut AppState, _| {
        state.settings_search.text = "autoplay".to_owned();
    });
    for _ in 0..5 {
        runtime.frame(0.016);
    }
    assert!(rect(&runtime, "settings-search-results").is_some());
    click(&mut runtime, "result-setting-autoplay");

    assert_eq!(runtime.state.settings_category(), "settings-sites");
    assert!(runtime.state.settings_search.text.is_empty());
    assert!(rect(&runtime, "setting-autoplay").is_some());
    assert!(keys(&runtime).contains(&"setting-highlight".to_owned()));

    // The app's poll ends the highlight once its time is up; this runtime has no poll.
    runtime.update(|state: &mut AppState, tx| {
        assert!(
            !state.settle_settings_highlight(0.0, tx),
            "not before its time"
        );
        assert!(state.settle_settings_highlight(tx.clock() + 60.0, tx));
    });
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    assert!(runtime.state.settings_highlight.is_none());
    assert!(!keys(&runtime).contains(&"setting-highlight".to_owned()));
}

#[test]
fn search_reveals_the_whole_highlight_without_moving_the_control_when_it_fades() {
    for width in [640.0, 1280.0] {
        for (category, target, control) in [
            ("settings-sites", "setting-autoplay", "setting-autoplay"),
            (KEYBOARD_CATEGORY, "shortcut-find", "shortcut-keys-find"),
        ] {
            let mut ui = runtime_sized(settings_state("settings-general"), (width, 480.0));
            ui.update(|state, tx| state.open_setting(category, target.to_owned(), tx));
            for _ in 0..30 {
                ui.frame(1.0 / 120.0);
            }
            let [_, top, _, h] = rect(&ui, SCROLL).unwrap();
            let [x, y, w, height] = rect(&ui, "setting-highlight").unwrap();
            assert!(
                y >= top - 0.5 && y + height <= top + h + 0.5,
                "{target}: highlight {y}+{height} in {top}+{h} at {width}"
            );
            let field @ [left, field_top, field_width, field_height] = rect(&ui, control).unwrap();
            assert!(left >= x && left + field_width <= x + w);
            assert!((field_top + field_height / 2.0 - y - height / 2.0).abs() < 1.0);
            ui.update(|state, tx| assert!(state.settle_settings_highlight(tx.clock() + 60.0, tx)));
            for _ in 0..60 {
                ui.frame(1.0 / 120.0);
            }
            assert!(rect(&ui, "setting-highlight").is_none());
            assert_eq!(rect(&ui, control), Some(field));
        }
    }
}

#[test]
fn clearing_an_empty_result_returns_to_the_page_and_refocuses_search() {
    for width in [640.0, 1280.0] {
        let mut state = settings_state("settings-privacy");
        state.settings_search.text = "qqqqzz".into();
        state.shortcut_filter.text = "tab".into();
        let mut ui = runtime_sized(state, (width, 860.0));
        assert!(rect(&ui, "settings-search-empty").is_some());
        click(&mut ui, "settings-empty-clear");
        assert!(ui.state.settings_search.text.is_empty());
        assert_eq!(ui.state.shortcut_filter.text, "tab");
        assert!(rect(&ui, "settings-privacy").is_some());
        assert!(ui.elements().iter().any(|element| {
            element.key.as_deref() == Some(super::shell::SEARCH_FIELD) && element.focused
        }));
    }
}

#[test]
fn results_and_the_page_they_cover_each_start_at_their_top() {
    const RESULTS: &str = "settings-search-results";
    /// Draws frames until nothing moves, for two thirds of a second at most.
    fn settle(ui: &mut Runtime<AppState>) {
        let mut still = 0;
        for _ in 0..20 {
            let moving = ui.frame(1.0 / 30.0);
            still = if moving { 0 } else { still + 1 };
            if still == 3 {
                return;
            }
        }
    }
    fn scroll_to_the_end(ui: &mut Runtime<AppState>, shown: &str) {
        ui.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, 1.0e6));
        settle(ui);
        assert!(
            below_top(ui, shown) < 0.0,
            "{shown} is longer than the view"
        );
    }
    fn below_top(ui: &Runtime<AppState>, shown: &str) -> f32 {
        rect(ui, shown).unwrap_or_else(|| panic!("no {shown}"))[1] - rect(ui, SCROLL).unwrap()[1]
    }
    fn type_text(ui: &mut Runtime<AppState>, text: &str) {
        ui.ime(elaris_ui::Ime::Commit(text.into()));
        settle(ui);
    }
    // The search field sits above the page in the narrow window and beside it in the wide one.
    for size in [(700.0, 640.0), (1280.0, 800.0)] {
        let mut ui = runtime_sized(settings_state(KEYBOARD_CATEGORY), size);
        let clears: [fn(&mut Runtime<AppState>); 2] = [
            |ui| click(ui, "settings-clear-search"),
            |ui| {
                ui.key(elaris_ui::KeyEvent {
                    key: elaris_ui::Key::Escape,
                    mods: Default::default(),
                })
            },
        ];
        for clear in clears {
            scroll_to_the_end(&mut ui, KEYBOARD_CATEGORY);
            ui.update(|_, tx| tx.focus(super::shell::SEARCH_FIELD, false));
            settle(&mut ui);
            type_text(&mut ui, "ta");
            assert!(below_top(&ui, RESULTS) >= 0.0, "{size:?}: first results");

            scroll_to_the_end(&mut ui, RESULTS);
            type_text(&mut ui, "b");
            assert!(below_top(&ui, RESULTS) >= 0.0, "{size:?}: other results");

            scroll_to_the_end(&mut ui, RESULTS);
            clear(&mut ui);
            settle(&mut ui);
            assert!(ui.state.settings_search.text.is_empty());
            assert!(below_top(&ui, KEYBOARD_CATEGORY) >= 0.0, "{size:?}: page");
        }
    }
}

#[test]
fn shortcut_filter_keeps_whole_matching_groups_and_only_matching_titles() {
    let mut state = settings_state(KEYBOARD_CATEGORY);
    state.shortcut_filter.text = "  nAVigation  ".into();
    let mut ui = runtime(state);
    assert!(rect(&ui, "settings-section-Navigation").is_some());
    assert!(rect(&ui, "shortcut-keys-reload").is_some());
    assert!(rect(&ui, "shortcut-keys-reload_bypassing_cache").is_some());
    assert!(rect(&ui, "settings-section-Page").is_none());

    ui.update(|state, _| state.shortcut_filter.text = "without cache".into());
    ui.frame(0.016);
    assert!(rect(&ui, "settings-section-Navigation").is_some());
    assert!(rect(&ui, "shortcut-keys-reload").is_none());
    assert!(rect(&ui, "shortcut-keys-reload_bypassing_cache").is_some());

    ui.update(|state, _| state.shortcut_filter.text = "zzzz-no-match".into());
    ui.frame(0.016);
    assert!(rect(&ui, "settings-section-Navigation").is_none());
    assert!(rect(&ui, "settings-section-Results").is_some());
}

#[test]
fn clearing_a_category_filter_leaves_the_other_filters_alone() {
    let mut state = settings_state(KEYBOARD_CATEGORY);
    state
        .settings
        .site_zoom
        .insert("https://example.com".into(), 125);
    state.site_filter.text = "example.com".into();
    state.shortcut_filter.text = "zzzz-no-match".into();
    let mut ui = runtime(state);
    click(&mut ui, "shortcut-filter-clear");
    assert!(ui.state.shortcut_filter.text.is_empty());
    assert_eq!(ui.state.site_filter.text, "example.com");
    click(&mut ui, "settings-sites-nav");
    click(&mut ui, "site-filter-clear");
    assert!(ui.state.site_filter.text.is_empty());
    assert!(ui.state.settings_search.text.is_empty());
}

#[test]
fn custom_engine_fields_reflow_without_losing_the_address_column() {
    for (width, stacked) in [(640.0, true), (1280.0, false)] {
        let ui = runtime_sized(settings_state("settings-search"), (width, 1800.0));
        let [x, y, w, _] = rect(&ui, "search-engine-name").unwrap();
        let [kx, ky, kw, _] = rect(&ui, "search-engine-keyword").unwrap();
        let [ax, ay, aw, _] = rect(&ui, "search-engine-url").unwrap();
        assert!(ay > ky && (ax - x).abs() < 1.0);
        if stacked {
            assert!(ky > y && (kx - x).abs() < 1.0 && (kw - aw).abs() < 1.0);
        } else {
            assert!((ky - y).abs() < 1.0 && kx > x + w && (kw - w).abs() < 1.0);
            assert!((kx + kw - ax - aw).abs() < 1.0);
        }
    }
}

#[test]
fn the_engine_picker_and_keyword_rows_list_the_same_engines_in_order() {
    use elaris_core::address::SearchEngine;

    let mut state = settings_state("settings-search");
    state
        .settings
        .add_custom_search_engine("Example", "https://example.org/?q=%s", "@ex")
        .unwrap();
    let mut ui = runtime(state);
    click(&mut ui, "settings-search-engine-field");
    let menu: Vec<_> = ui
        .elements()
        .into_iter()
        .filter(|row| !row.exiting && row.role == "menuitem")
        .filter_map(|row| row.label)
        .collect();
    let custom = &ui.state.settings.custom_search_engines;
    let mut keywords = Vec::new();
    for engine in SearchEngine::all(custom) {
        let key = format!("search-keyword-{}", engine.config_key(custom));
        keywords.push((rect(&ui, &key).unwrap()[1], engine.label(custom)));
    }
    keywords.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(
        menu.iter()
            .map(String::as_str)
            .eq(keywords.iter().map(|(_, name)| *name))
    );
    let example = menu_row(&ui, "settings-search-engine", "Example");
    click(&mut ui, &example);
    assert_eq!(ui.state.settings.search_engine, SearchEngine::Custom(0));
}

#[test]
fn each_layout_keeps_pinned_tab_appearance_with_its_behaviour() {
    for preset in elaris_core::settings::LAYOUT_PRESETS {
        let mut state = settings_state("settings-layout");
        state.set_layout_preset(preset.id);
        let layout = if state.horizontal_tabs() {
            "setting-horizontal-pinned-tabs"
        } else {
            "setting-sidebar-pinned-tabs"
        };
        let mut ui = runtime(state);
        click(&mut ui, "jump-settings-section-Pinned tabs");
        let [_, top, _, height] = rect(&ui, "settings-section-Pinned tabs").unwrap();
        let [_, y, _, h] = rect(&ui, layout).unwrap();
        let [_, close, _, _] = rect(&ui, "setting-pinned-close").unwrap();
        assert!(
            top < y && y + h <= close && close < top + height,
            "{}",
            preset.label
        );
        assert_eq!(
            search("pinned tabs", &ui.state, CATEGORIES)[0].target,
            layout
        );
    }
}

#[test]
fn the_layout_selector_applies_a_preset_and_marks_a_custom_arrangement() {
    // Tall enough that the address bar row is on screen.
    let mut runtime = runtime_sized(settings_state("settings-layout"), (1280.0, 2400.0));
    assert_eq!(
        runtime.state.layout_preset(),
        Some(LayoutPresetId::Vertical)
    );
    click(&mut runtime, "browser-layout-compact-toolbar");
    assert_eq!(
        runtime.state.layout_preset(),
        Some(LayoutPresetId::CompactToolbar)
    );
    assert!(runtime.state.compact_toolbar());

    // A hand-made combination matches no preset, so none is marked.
    click(&mut runtime, "address-bar-toolbar");
    assert_eq!(runtime.state.layout_preset(), None);
    assert!(rect(&runtime, "setting-browser-layout").is_some());
}

#[test]
fn horizontal_tab_style_previews_switch_the_active_tab_connection() {
    let mut state = settings_state("settings-layout");
    state.set_layout_preset(LayoutPresetId::Horizontal);
    let mut runtime = runtime_sized(state, (1280.0, 860.0));
    click(&mut runtime, "horizontal-connected-tabs-connected");
    assert!(runtime.state.connected_tabs());
    click(&mut runtime, "horizontal-connected-tabs-separate");
    assert!(!runtime.state.connected_tabs());
}

#[test]
fn appearance_keeps_the_page_style_and_leaves_the_layout_to_tabs_and_sidebar() {
    let runtime = runtime(settings_state("settings-appearance"));
    let shown = keys(&runtime);
    assert!(shown.contains(&"setting-page-style".to_owned()));
    assert!(!shown.contains(&"setting-browser-layout".to_owned()));
    let hit = search("compact", &runtime.state, CATEGORIES)
        .into_iter()
        .next()
        .expect("the layout presets");
    assert_eq!(
        (hit.category, hit.target.as_str()),
        ("settings-layout", "setting-browser-layout")
    );
}

/// Presses a picture's drawing rather than its label: the whole picture picks the option.
fn press_sketch(runtime: &mut Runtime<AppState>, option: &str) {
    runtime.update(|_, tx| tx.scroll_center_in_instant(SCROLL, option));
    runtime.frame(0.0);
    let [ox, oy, ow, oh] = rect(runtime, option).unwrap_or_else(|| panic!("no {option}"));
    let [x, y, width, height] = runtime
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some("sketch") && !element.exiting)
        .map(|element| element.rect)
        .find(|[x, y, _, _]| *x >= ox && *x < ox + ow && *y >= oy && *y < oy + oh)
        .unwrap_or_else(|| panic!("no drawing in {option}"));
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    for _ in 0..10 {
        runtime.frame(0.016);
    }
}

#[test]
fn pressing_a_tabs_and_sidebar_drawing_picks_its_option() {
    let mut state = settings_state("settings-layout");
    state.settings.split_all_titles = true;
    let mut runtime = runtime(state);

    press_sketch(&mut runtime, "new-tab-button-bottom");
    assert_eq!(
        runtime.state.settings.new_tab_position,
        NewTabPosition::Bottom
    );
    press_sketch(&mut runtime, "sidebar-position-right");
    assert_eq!(runtime.state.settings.sidebar_side, SidebarSide::Right);
    press_sketch(&mut runtime, "split-all-titles-focused-title-only");
    assert!(!runtime.state.settings.split_all_titles);
}

#[test]
fn arrow_keys_pick_the_next_picture() {
    let mut runtime = runtime_sized(settings_state("settings-layout"), (1280.0, 2400.0));
    click(&mut runtime, "new-tab-button-top");
    let focused = runtime
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .and_then(|element| element.key);
    assert_eq!(focused.as_deref(), Some("new-tab-button-top"));
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Right,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(0.016);
    assert_eq!(
        runtime.state.settings.new_tab_position,
        NewTabPosition::Bottom
    );
}

#[test]
fn split_limit_switch_and_address_choices_stay_separate() {
    let mut runtime = runtime_sized(settings_state("settings-layout"), (1280.0, 2400.0));

    // The limit is a 2, 3, 4 switch, not a picture.
    let [rx, ry, rw, rh] = rect(&runtime, "setting-split-view-limit").expect("limit row");
    let [x, y, width, height] = runtime
        .elements()
        .into_iter()
        .filter(|element| element.key.as_deref() == Some("segment1") && !element.exiting)
        .map(|element| element.rect)
        .find(|[x, y, _, _]| *x >= rx && *x < rx + rw && *y >= ry && *y < ry + rh)
        .expect("the 3 segment");
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.016);
    assert_eq!(runtime.state.settings.split_view_limit, 3);

    // Where the address bar sits and what a hidden sidebar leaves are two choices.
    let kept = runtime.state.settings.collapsed_toolbar;
    click(&mut runtime, "address-bar-toolbar");
    assert_eq!(
        runtime.state.settings.address_bar,
        AddressBarPosition::Toolbar
    );
    assert_eq!(runtime.state.settings.collapsed_toolbar, kept);
    click(&mut runtime, "address-bar-sidebar");
    click(&mut runtime, "hidden-sidebar-fill-window");
    assert!(!runtime.state.settings.collapsed_toolbar);
    assert_eq!(
        runtime.state.settings.address_bar,
        AddressBarPosition::Sidebar
    );
}

#[test]
fn resetting_the_last_matching_site_only_drops_the_filter_when_no_sites_remain() {
    for other_site in [false, true] {
        let mut state = settings_state("settings-sites");
        state
            .settings
            .site_zoom
            .insert("https://example.com".into(), 125);
        if other_site {
            state
                .settings
                .site_zoom
                .insert("https://other.test".into(), 125);
        }
        state.site_filter.replace_text("example");
        let mut ui = runtime(state);
        ui.update(|_, tx| tx.focus("site-example.com", true));
        ui.frame(0.016);
        press_key(&mut ui, elaris_ui::Key::Enter);

        assert!(rect(&ui, "site-example.com").is_none());
        assert_eq!(rect(&ui, "site-filter").is_some(), other_site);
        assert_eq!(rect(&ui, "site-filter-empty-clear").is_some(), other_site);
        if other_site {
            assert_eq!(ui.state.site_filter.text, "example");
            assert_eq!(ui.presented_focus_key(), Some("site-filter"));
        } else {
            assert!(ui.state.site_filter.text.is_empty());
            assert_eq!(ui.presented_focus_key(), Some(super::shell::SEARCH_FIELD));
        }
    }
}

#[test]
fn resetting_a_site_clears_its_permissions_zoom_and_dark_mode_only() {
    let mut state = AppState::new(None);
    state.save_permission_choice(
        "https://example.com".into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    state.save_permission_choice(
        "https://other.test".into(),
        PermissionKind::Camera,
        PermissionState::Block,
    );
    state
        .settings
        .site_zoom
        .insert("https://example.com".into(), 125);
    state.settings.site_force_dark.insert(
        "example.com".into(),
        elaris_core::settings::SiteForceDark::ForceOn,
    );

    state.reset_site_exceptions("example.com");

    let remaining: Vec<_> = state
        .site_exceptions()
        .into_iter()
        .map(|site| site.host)
        .collect();
    assert_eq!(remaining, ["other.test"]);
}

#[test]
fn resetting_settings_closes_the_confirmation() {
    let mut state = AppState::new(None);
    state.settings_reset_confirm = true;
    state.reset_settings();
    assert!(!state.settings_reset_confirm);
}

#[test]
#[ignore = "manual settings search timing"]
fn settings_search_timing() {
    let state = settings_state("settings-general");
    let queries = [
        "z",
        "zoom",
        "clear data",
        "shortcut",
        "reopen closed tab",
        "zzzz",
    ];
    let start = std::time::Instant::now();
    for query in queries.into_iter().cycle().take(6000) {
        std::hint::black_box(search(query, &state, CATEGORIES));
    }
    eprintln!("Mean settings query time {:?}", start.elapsed() / 6000);
}

#[test]
fn sidebar_section_links_stay_still_and_reveal_only_offscreen_groups() {
    let mut ui = runtime(settings_state("settings-bookmarks"));
    let [_, y, _, h] = rect(&ui, "settings-bookmarks-nav").unwrap();
    let [_, index, _, height] = rect(&ui, "settings-section-index").unwrap();
    assert!(index >= y + h && index + height <= rect(&ui, "settings-keyboard-nav").unwrap()[1]);
    let target = "settings-section-Import options";
    let link = format!("jump-{target}");
    let before = rect(&ui, target).unwrap();
    let children = |ui: &Runtime<AppState>| {
        let elements = ui.elements();
        let parent = elements
            .iter()
            .position(|e| e.key.as_deref() == Some(&link))
            .unwrap();
        elements
            .iter()
            .filter(|e| e.parent == Some(parent))
            .map(|e| (e.path.clone(), e.rect, e.text_color, e.opacity, e.moving))
            .collect::<Vec<_>>()
    };
    let initial = children(&ui);
    assert_eq!(initial.len(), 2);
    let [x, y, w, h] = rect(&ui, &link).unwrap();
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.pointer_up(x + w / 2.0, y + h / 2.0);
    for _ in 0..20 {
        ui.frame(0.016);
        assert_eq!(rect(&ui, target), Some(before));
        assert_eq!(children(&ui), initial);
        assert!(
            ui.elements()
                .iter()
                .find(|e| e.key.as_deref() == Some(target))
                .unwrap()
                .border_color
                .is_none()
        );
    }
}

#[test]
fn current_sidebar_section_follows_clicks_and_scrolling() {
    let mut ui = runtime(settings_state("settings-general"));
    let selected = |ui: &Runtime<AppState>| {
        ui.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.fill.a > 0.0)
            .filter_map(|e| Some(e.key?.strip_prefix("jump-settings-section-")?.to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(selected(&ui), ["Browser"]);
    let before = rect(&ui, "settings-section-Startup & quitting");
    click(&mut ui, "jump-settings-section-Startup & quitting");
    ui.update(|state, tx| {
        state.settle_settings_highlight(tx.clock() + 60.0, tx);
    });
    ui.frame(0.016);
    assert_eq!(rect(&ui, "settings-section-Startup & quitting"), before);
    assert_eq!(selected(&ui), ["Startup & quitting"]);
    assert!(rect(&ui, "setting-highlight").is_none());
    let [x, y, w, h] = rect(&ui, SCROLL).unwrap();
    for (delta, title) in [
        (-200.0, "Downloads"),
        (-2000.0, "Help & feedback"),
        (2000.0, "Browser"),
    ] {
        ui.wheel(x + w / 2.0, y + h / 2.0, delta);
        for _ in 0..40 {
            ui.frame(0.016);
        }
        assert_eq!(selected(&ui), [title]);
    }
    click(&mut ui, "jump-settings-section-Profiles");
    assert_eq!(selected(&ui), ["Profiles"]);
    click(&mut ui, "settings-bookmarks-nav");
    assert_eq!(selected(&ui), ["Import options"]);
}

#[test]
fn jumping_to_a_section_taller_than_the_pane_reveals_its_heading() {
    let mut ui = runtime_sized(settings_state("settings-layout"), (1280.0, 540.0));
    let [_, top, _, height] = rect(&ui, SCROLL).unwrap();
    let target = "settings-section-Sidebar";
    let [_, start, _, h] = rect(&ui, target).unwrap();
    assert!(h > height && start > top + height);
    click(&mut ui, "jump-settings-section-Sidebar");
    let y = rect(&ui, target).unwrap()[1];
    assert!((top..top + height).contains(&y), "{y}");
}

#[test]
fn bookmark_import_returns_an_adjacent_settings_pane_to_the_top() {
    let mut state = settings_state("settings-bookmarks");
    let settings = state.browser.active_tab().unwrap().id();
    let bookmarks = state.browser.open_tab("elaris://bookmarks").unwrap();
    state.place_split_tab(bookmarks, 1);
    let mut ui = runtime_sized(state, (1440.0, 600.0));
    let top = rect(&ui, SCROLL).unwrap()[1];
    ui.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, 1.0e6));
    ui.frame(0.016);
    assert!(rect(&ui, "settings-bookmarks").unwrap()[1] < top);

    click(&mut ui, "bookmarks-import");
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), settings);
    assert!(rect(&ui, "settings-bookmarks").unwrap()[1] >= top);
}

#[test]
fn main_page_links_open_the_destination_and_keep_browser_history() {
    for width in [640.0, 1280.0] {
        let mut ui = runtime_sized(settings_state("settings-general"), (width, 860.0));
        let id = ui.state.browser.active_tab().unwrap().id();
        let link = "related-settings-bookmarks";
        if width == 640.0 {
            ui.update(|_, tx| tx.focus(link, true));
            ui.frame(0.016);
            press_key(&mut ui, elaris_ui::Key::Enter);
            ui.update(|_, tx| assert_eq!(tx.focused(), Some("settings-bookmarks-nav")));
        } else {
            click(&mut ui, link);
        }
        assert_eq!(ui.state.settings_category(), "settings-bookmarks");
        assert_eq!(ui.state.browser.active_tab().unwrap().id(), id);
        assert!(rect(&ui, "setting-import-open-tabs").is_some());
        ui.update(|state, _| state.browser.go_back(id));
        ui.frame(0.016);
        assert_eq!(ui.state.settings_category(), "settings-general");
    }
}

#[test]
fn startup_explanation_follows_the_selected_mode() {
    let mut ui = runtime(settings_state("settings-general"));
    for (mode, detail) in [
        (
            elaris_core::settings::StartupMode::BlankWindow,
            "Only favourites and pinned tabs come back.",
        ),
        (
            elaris_core::settings::StartupMode::RestoreSession,
            "Reopen the tabs you had open when you quit.",
        ),
    ] {
        ui.update(|state, _| state.set_startup(mode));
        ui.frame(0.016);
        assert!(
            ui.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|s| s.contains(detail)))
        );
    }
}

#[test]
fn profile_switch_explanation_follows_the_selected_mode() {
    let mut ui = runtime(settings_state("settings-general"));
    for (mode, detail) in [
        (
            elaris_core::settings::ProfileSwitchMode::SameWindow,
            "Tabs in this space reopen in the new profile, using its sign-ins.",
        ),
        (
            elaris_core::settings::ProfileSwitchMode::NewWindow,
            "Open the new profile in a separate window.",
        ),
    ] {
        ui.update(|state, _| state.set_profile_switch_mode(mode));
        ui.frame(0.016);
        assert!(
            ui.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|s| s.contains(detail)))
        );
    }
}

#[test]
fn section_jumps_reveal_the_group_without_changing_page_or_filters() {
    let mut state = settings_state("settings-layout");
    state.site_filter.replace_text("example");
    let mut ui = runtime(state);
    let target = "settings-section-Pinned tabs";
    let [_, top, _, height] = rect(&ui, SCROLL).unwrap();
    assert!(rect(&ui, target).unwrap()[1] > top + height);
    click(&mut ui, "jump-settings-section-Pinned tabs");
    let y = rect(&ui, target).unwrap()[1];
    assert!((top..top + height).contains(&y), "{y}");
    assert_eq!(ui.state.settings_category(), "settings-layout");
    assert_eq!(ui.state.site_filter.text, "example");
    assert_eq!(ui.state.settings_highlight.as_ref().unwrap().0, target);
    click(&mut ui, "settings-general-nav");
    assert!(ui.state.settings_highlight.is_none());
    assert!(rect(&ui, "jump-settings-section-Pinned tabs").is_none());
    assert!(rect(&ui, "jump-settings-section-Downloads").is_some());
}

#[test]
fn section_links_follow_conditional_rows_and_hide_while_searching() {
    let mut ui = runtime(settings_state("settings-privacy"));
    let key = "jump-settings-section-What to block";
    assert!(rect(&ui, key).is_some());
    ui.update(|state, _| state.settings.content_blocking.enabled = false);
    ui.frame(0.016);
    assert!(rect(&ui, key).is_none());
    ui.update(|state, _| state.settings_search.replace_text("data"));
    ui.frame(0.016);
    assert!(rect(&ui, "settings-section-index").is_none());
    assert!(rect(&ui, "settings-search-results").is_some());
}

#[test]
fn keyboard_section_jump_focuses_the_first_control() {
    let mut ui = runtime(settings_state("settings-general"));
    ui.update(|_, tx| tx.focus("jump-settings-section-Startup & quitting", true));
    ui.frame(0.016);
    press_key(&mut ui, elaris_ui::Key::Enter);
    ui.update(|_, tx| assert_eq!(tx.focused(), Some("settings-startup-field")));
}

#[test]
fn category_navigation_leaves_search_and_preserves_filters() {
    let mut state = settings_state("settings-general");
    state.settings_search.text = "zoom".into();
    state.shortcut_filter.text = "tab".into();
    let mut runtime = runtime(state);
    assert!(rect(&runtime, "page-nav-selection").is_none());
    click(&mut runtime, "settings-appearance-nav");
    assert!(runtime.state.settings_search.text.is_empty());
    assert_eq!(runtime.state.shortcut_filter.text, "tab");
    assert!(rect(&runtime, "setting-page-style").is_some());
}

#[test]
fn clearing_search_returns_to_the_original_page() {
    let mut state = settings_state("settings-layout");
    state.settings_search.text = "zzz".into();
    let mut runtime = runtime(state);
    click(&mut runtime, "settings-clear-search");
    assert!(rect(&runtime, "settings-layout").is_some());
    assert!(rect(&runtime, "settings-clear-search").is_none());
}

#[test]
fn rapid_category_changes_settle_on_the_last_choice() {
    for reduced in [true, false] {
        let mut state = settings_state("settings-general");
        state.settings.reduce_motion = reduced;
        let mut runtime = runtime(state);
        for key in [
            "settings-privacy-nav",
            "settings-about-nav",
            "settings-search-nav",
        ] {
            let [x, y, w, h] = rect(&runtime, key).unwrap();
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 120.0);
        }
        if !reduced {
            for _ in 0..60 {
                runtime.frame(1.0 / 120.0);
            }
        }
        assert_eq!(runtime.state.settings_category(), "settings-search");
        let highlight = rect(&runtime, "page-nav-selection").unwrap();
        let selected = rect(&runtime, "settings-search-nav").unwrap();
        assert!((highlight[1] - selected[1]).abs() < 1.0);
    }
}

#[test]
fn every_category_has_a_route_section_and_back() {
    let sections = elaris_session::internal::InternalPage::Settings.sections();
    let categories: Vec<_> = super::settings_categories().collect();
    assert_eq!(categories.len(), sections.len());
    for key in categories {
        let route = super::route_for(key);
        assert_eq!(route.section(), key.strip_prefix("settings-"), "{key}");
        assert_eq!(super::category_for(route.section()), key);
    }
    assert_eq!(super::category_for(None), "settings-general");
}

#[test]
fn close_previous_window_is_only_offered_for_new_windows() {
    use elaris_core::settings::ProfileSwitchMode;
    let mut ui = runtime(settings_state("settings-general"));
    let key = "setting-close-previous-window".to_owned();
    assert!(!keys(&ui).contains(&key));
    ui.update(|state, _| state.set_profile_switch_mode(ProfileSwitchMode::NewWindow));
    ui.frame(0.1);
    assert!(keys(&ui).contains(&key));
    assert!(!ui.state.settings.close_previous_window);
}

#[test]
fn profile_controls_and_their_search_hit_are_always_present() {
    let runtime = runtime(settings_state("settings-general"));
    assert!(keys(&runtime).contains(&"setting-profiles".to_owned()));
    let state = settings_state("settings-general");
    assert!(
        search("profiles", &state, CATEGORIES)
            .iter()
            .any(|hit| hit.title == "Profiles")
    );
}

/// The profiles a registry holds, as a window reads them: the default and one more.
fn two_profiles() -> (tempfile::TempDir, Vec<elaris_core::profiles::ProfileInfo>) {
    let dir = tempfile::tempdir().unwrap();
    let registry = elaris_core::profiles::ProfileRegistry::open(
        elaris_core::paths::Paths::for_profile_root(dir.path()),
    )
    .unwrap();
    registry.create("Work").unwrap();
    let listed = registry.list().unwrap();
    (dir, listed)
}

#[test]
fn opening_the_editor_reveals_only_the_selected_profiles_choices() {
    let (_dir, listed) = two_profiles();
    let other = listed[1].id.raw();
    let mut state = settings_state("settings-general");
    state.profile_directory = listed;
    state.edit_profile(Some(state.profile_directory[1].clone()));
    let open = keys(&runtime(state));
    assert!(open.contains(&format!("profile-{other}")));
    assert!(!open.contains(&format!("profile-{other}-colour-green")));
    assert!(open.contains(&format!("profile-{other}-icon-star")));
    assert!(!open.contains(&"profile-1-icon-star".to_owned()));
    assert!(
        !open.contains(&"profile-delete-confirm".to_owned()),
        "nothing is asked until Delete is pressed"
    );
}

#[test]
fn profile_switching_is_in_the_sidebar_context_menu() {
    use elaris_core::settings::ProfileSwitchMode::{NewWindow, SameWindow};
    let (_dir, listed) = two_profiles();
    for (mode, label) in [(SameWindow, "Set Profile"), (NewWindow, "Switch Profile")] {
        let mut state = settings_state("settings-general");
        state.profile_directory.clone_from(&listed);
        state.settings.profile_switch_mode = mode;
        state.open_context_menu(None, elaris_ui::PointerPress { x: 32.0, y: 120.0 });
        let mut ui = runtime(state);
        assert!(!keys(&ui).contains(&"profile-switcher".to_owned()));
        let rows = open_submenu(&mut ui, "sidebar-context-menu", label);
        ui.frame(0.016);
        for title in ["Default", "Work", "New Profile…"] {
            menu_row(&ui, &rows, title);
        }
    }
}

#[test]
#[ignore = "binds the process-wide profile host, run alone"]
fn profile_editor_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    for dark in [false, true] {
        let mut state = settings_state("settings-general");
        state.sync_profile_directory();
        let mut ui = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::new(dark, 1.0));
        for _ in 0..30 {
            ui.frame(0.016);
        }
        if dark {
            ui.update(|state, _| {
                state.open_context_menu(None, elaris_ui::PointerPress { x: 32.0, y: 120.0 });
            });
            ui.frame(0.016);
            let rows = open_submenu(&mut ui, "sidebar-context-menu", "Set Profile");
            for _ in 0..30 {
                ui.frame(0.016);
            }
            let new_profile = menu_row(&ui, &rows, "New Profile…");
            click(&mut ui, &new_profile);
        } else {
            click(&mut ui, "profile-create");
        }
        assert!(
            ui.elements()
                .iter()
                .any(|e| !e.exiting && e.label.as_deref() == Some("Create a new profile")),
            "dark={dark}"
        );
        assert!(ui.state.container_editor.is_none(), "dark={dark}");
        click(&mut ui, "profile-save");
        assert!(
            ui.state.profile_error.is_some(),
            "dark={dark}, anchor={:?}",
            ui.state.profile_editor
        );
        click(&mut ui, "profile-name");
        ui.paste("Work");
        click(&mut ui, "profile-badge-picker");
        click(&mut ui, "profile-1-icon-star");
        click(&mut ui, "profile-save");
        let work = host.list().unwrap().pop().unwrap();
        assert_eq!(work.name, "Work");
        assert_eq!(work.icon.as_deref(), Some("star"));
        assert!(work.color.is_none());
        let id = work.id.raw();
        let actions = format!("profile-actions-{id}");
        click(&mut ui, &actions);
        click(&mut ui, &format!("{actions}-menu-item0"));
        assert_eq!(ui.state.profile_name.text, "Work");
        ui.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Command('a'),
            mods: elaris_ui::Mods {
                cmd: true,
                ctrl: !cfg!(target_os = "macos"),
                ..Default::default()
            },
        });
        ui.frame(0.016);
        ui.paste("Studio");
        ui.frame(0.016);
        assert_eq!(ui.state.profile_name.text, "Studio");
        click(&mut ui, &format!("profile-{id}-icon-camera"));
        click(&mut ui, "profile-save");
        let edited = host.list().unwrap().pop().unwrap();
        assert_eq!(edited.name, "Studio");
        assert_eq!(edited.icon.as_deref(), Some("camera"));
        click(&mut ui, &actions);
        click(&mut ui, &format!("{actions}-menu-item3"));
        assert_eq!(host.list().unwrap().len(), 2);
        click(&mut ui, "profile-delete");
        assert_eq!(host.list().unwrap().len(), 1);
    }
}

/// Set Profile in the sidebar's own menu, for a profile made in Settings after the space was.
#[test]
fn a_profile_made_in_settings_is_set_on_the_space_on_screen() {
    use elaris_core::context::ProfileId;
    use elaris_session::internal::InternalPage;

    fn settle(ui: &mut Runtime<AppState>) {
        for _ in 0..60 {
            ui.frame(0.016);
        }
    }

    for settings_only in [true, false] {
        let case = format!("settings_only={settings_only}");
        let dir = tempfile::tempdir().unwrap();
        let paths = elaris_core::paths::Paths::for_profile_root(dir.path());
        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut ui = Runtime::new(
            AppState::new(None),
            crate::ui::view,
            (1280.0, 860.0),
            Env::new(false, 1.0),
        );
        ui.poll = Some(crate::app::poll);
        settle(&mut ui);
        let home = ui.state.browser.active_space();

        ui.update(|state, tx| state.open_space_editor(None, tx));
        settle(&mut ui);
        click(&mut ui, "space-separate-profile");
        click(&mut ui, "space-name");
        ui.paste("Reading");
        ui.frame(0.016);
        click(&mut ui, "space-save");
        settle(&mut ui);
        let made = ui.state.browser.active_space();
        assert_ne!(made, home, "{case}");
        assert_eq!(ui.state.browser.space_profile(made), ProfileId::DEFAULT);

        // The other space holds Settings when this one is to stay empty.
        if !settings_only {
            ui.update(|state, tx| state.switch_space(home, tx));
            settle(&mut ui);
        }
        ui.update(|state, tx| {
            crate::app::open_settings(state, tx);
            state.show_settings_category("settings-general");
        });
        settle(&mut ui);
        click(&mut ui, "profile-create");
        click(&mut ui, "profile-name");
        ui.paste("Work");
        ui.frame(0.016);
        click(&mut ui, "profile-save");
        assert_eq!(ui.state.profile_error, None, "{case}");
        let work = host.list().unwrap().pop().unwrap();
        assert_eq!(work.name, "Work", "{case}");
        let work = work.id;

        for space in [home, made] {
            ui.update(|state, tx| state.switch_space(space, tx));
            settle(&mut ui);
        }
        let tabs = usize::from(settings_only);
        assert_eq!(ui.state.browser.space_tab_count(made), tabs, "{case}");

        let [x, y, width, height] = rect(&ui, "tabs-scroll").unwrap();
        let (x, y) = (x + width / 2.0, y + height - 12.0);
        ui.pointer_move(x, y);
        ui.secondary_down(x, y);
        ui.secondary_up(x, y);
        settle(&mut ui);
        let rows = open_submenu(&mut ui, "sidebar-context-menu", "Set Profile");
        settle(&mut ui);
        let row = menu_row(&ui, &rows, "Work");
        click(&mut ui, &row);
        settle(&mut ui);

        assert!(ui.state.spaces_ui.editor.is_none(), "{case}");
        assert!(rect(&ui, "space-creator").is_none(), "{case}");
        assert_eq!(ui.state.profile_error, None, "{case}");

        let check = |state: &AppState, when: &str| {
            let browser = &state.browser;
            assert_eq!(browser.spaces().len(), 2, "{case}, {when}");
            assert_eq!(browser.active_space(), made, "{case}, {when}");
            assert_eq!(browser.space_profile(made), work, "{case}, {when}");
            assert_eq!(
                browser.space_profile(home),
                ProfileId::DEFAULT,
                "{case}, {when}"
            );
            assert_eq!(browser.space_tab_count(made), tabs, "{case}, {when}");
            assert_eq!(
                browser
                    .internal_tab_of(InternalPage::Settings, work)
                    .is_some(),
                settings_only,
                "{case}, {when}"
            );
        };
        check(&ui.state, "after Set Profile");

        ui.state.persist_session_if_changed();
        host.services(ProfileId::DEFAULT)
            .unwrap()
            .storage()
            .flush_on_close()
            .unwrap();
        let window = ui.state.window_id;
        drop((ui, host));
        crate::app::unregister_window(window);

        let _host = crate::profiles::host(paths).unwrap();
        let restored = AppState::new(None);
        check(&restored, "after a relaunch");
        crate::app::unregister_window(restored.window_id);
    }
}

fn sharing_page(size: (f32, f32)) -> Runtime<AppState> {
    crate::profiles::ProfileShared::reset_test_windows();
    let mut ui = runtime_sized(settings_state("settings-general"), size);
    ui.update(|_, tx| tx.scroll_into_view("setting-share-settings"));
    for _ in 0..30 {
        ui.frame(0.016);
    }
    ui
}

fn press_key(ui: &mut Runtime<AppState>, key: elaris_ui::Key) {
    ui.key(elaris_ui::KeyEvent {
        key,
        mods: Default::default(),
    });
    for _ in 0..30 {
        ui.frame(0.016);
    }
}

/// The groups drawn as picked, by the state their rows report.
fn picked(ui: &Runtime<AppState>) -> Vec<SettingsGroup> {
    let groups = ui.state.sharing_editor.clone().unwrap();
    for group in SettingsGroup::ALL {
        assert!(rect(ui, &format!("shared-group-{}", group.key())).is_some());
    }
    groups.into_iter().collect()
}

#[test]
fn the_shared_settings_dialog_changes_nothing_until_it_is_saved() {
    for size in [(1280.0, 860.0), (480.0, 420.0)] {
        let mut ui = sharing_page(size);
        let switch = ui
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some("Share settings across profiles"))
            .expect("the switch");
        let [x, y, width, height] = switch.rect;
        let turn_on = |ui: &mut Runtime<AppState>| {
            let (x, y) = (x + width / 2.0, y + height / 2.0);
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            for _ in 0..30 {
                ui.frame(0.016);
            }
        };
        turn_on(&mut ui);
        assert_eq!(picked(&ui), SettingsGroup::ALL, "{size:?}");
        let panel = rect(&ui, "shared-settings-dialog").unwrap();
        let (cancel, save) = (
            rect(&ui, "shared-settings-cancel").unwrap(),
            rect(&ui, "shared-settings-save").unwrap(),
        );
        assert!(panel[0] >= 0.0 && panel[0] + panel[2] <= size.0, "{size:?}");
        assert!(panel[1] >= 0.0 && panel[1] + panel[3] <= size.1, "{size:?}");
        assert!((cancel[2] - save[2]).abs() < 1.0, "{size:?}");
        assert!(save[1] + save[3] <= panel[1] + panel[3], "{size:?}");

        press_key(&mut ui, elaris_ui::Key::Escape);
        assert!(ui.state.sharing_editor.is_none());
        assert!(ui.state.shared_groups().is_empty());

        turn_on(&mut ui);
        click(&mut ui, "shared-settings-cancel");
        assert!(ui.state.sharing_editor.is_none() && ui.state.shared_groups().is_empty());
        for _ in 0..30 {
            ui.frame(0.016);
        }

        turn_on(&mut ui);
        for group in SettingsGroup::ALL {
            ui.update(|_, tx| tx.scroll_into_view(format!("shared-group-{}", group.key())));
            for _ in 0..30 {
                ui.frame(0.016);
            }
            click(&mut ui, &format!("shared-group-{}", group.key()));
        }
        assert_eq!(picked(&ui), []);
        click(&mut ui, "shared-settings-save");
        assert!(ui.state.sharing_editor.is_some(), "Save is disabled");
        click(&mut ui, "shared-settings-all");
        assert_eq!(picked(&ui), SettingsGroup::ALL);
        click(&mut ui, "shared-group-keyboard");
        click(&mut ui, "shared-settings-save");
        assert_eq!(ui.state.shared_groups().len(), 4);

        for _ in 0..30 {
            ui.frame(0.016);
        }
        ui.update(|_, tx| tx.scroll_into_view("share-settings-edit"));
        for _ in 0..30 {
            ui.frame(0.016);
        }
        click(&mut ui, "share-settings-edit");
        assert_eq!(picked(&ui).len(), 4, "{size:?}");
        press_key(&mut ui, elaris_ui::Key::Escape);
        assert_eq!(ui.state.shared_groups().len(), 4);
    }
}

#[test]
fn settings_entries_use_curly_apostrophes_and_keep_search_aliases() {
    for category in CATEGORIES {
        for entry in category.entries {
            assert!(
                !entry.title.contains('\''),
                "straight apostrophe in title of {}: {}",
                entry.id,
                entry.title
            );
            assert!(
                !entry.description.contains('\''),
                "straight apostrophe in description of {}: {}",
                entry.id,
                entry.description
            );
        }
    }

    let state = AppState::default();
    let assert_target = |query: &str, target: &str| {
        assert!(
            search(query, &state, CATEGORIES)
                .iter()
                .any(|hit| hit.target == target),
            "{query:?} should find {target}"
        );
    };
    assert_target("Write your own rules", "setting-custom-filter-rules");
    assert_target("Open pinned pages on launch", "setting-pinned-restore-home");
    assert_target("Archive tabs you haven't used", "setting-auto-archive");
    assert_target("Archive tabs you haven’t used", "setting-auto-archive");
    assert_target(
        "Ask which profile to use for each new tab",
        "setting-ask-new-tab-profile",
    );
    assert_target(
        "Open tabs of another profile in that profile's space",
        "setting-profile-tabs-in-own-space",
    );
    assert_target(
        "Open tabs of another profile in that profile’s space",
        "setting-profile-tabs-in-own-space",
    );
    assert_target(
        "Hide the Downloads button at startup",
        "setting-hide-idle-downloads",
    );
    assert_target(
        "Ask websites not to sell or share my personal information",
        "setting-global-privacy-control",
    );
}
