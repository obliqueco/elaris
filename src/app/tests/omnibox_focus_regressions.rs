// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use elaris_core::settings::{BookmarksBar, TabLayout};
use elaris_ui::{Key, KeyEvent, Mods, Runtime};

fn focused(runtime: &mut Runtime<AppState>) -> Option<String> {
    let mut key = None;
    runtime.update(|_, tx| key = tx.focused().map(str::to_owned));
    key
}

fn settle_frames(runtime: &mut Runtime<AppState>) {
    for _ in 0..30 {
        runtime.frame(0.016);
    }
}

fn horizontal_state(url: &str) -> AppState {
    let mut state = AppState::new(Some(url));
    state.set_tab_layout(TabLayout::Horizontal);
    state.settings.bookmarks_bar = BookmarksBar::Hidden;
    state.set_compact_tabs(false);
    state
}

#[test]
fn horizontal_omnibox_click_inside_address_bar_stays_open() {
    let mut runtime = Runtime::new(
        horizontal_state("https://example.com/article"),
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state.open_omnibox(omnibox::Mode::Current);
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.0);
    assert!(runtime.state.omnibox.open);
    let ([x, y, w, h], _) = runtime.presented("toolbar-address-bar").unwrap();
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    runtime.pointer_move(cx, cy);
    runtime.pointer_down(cx, cy);
    runtime.pointer_up(cx, cy);
    runtime.frame(0.016);
    assert!(
        runtime.state.omnibox.open,
        "clicking inside the row-2 horizontal address bar dismissed the omnibox (bar y={y}..{})",
        y + h
    );
}

#[test]
fn switching_to_new_tab_in_horizontal_mode_focuses_omnibox_input() {
    let mut runtime = Runtime::new(
        horizontal_state("https://one.example"),
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    let page = runtime.state.browser.active_tab().unwrap().id();
    runtime.update(crate::app::new_tab);
    let blank = runtime.state.browser.active_tab().unwrap().id();
    settle_frames(&mut runtime);
    let ([px, py, pw, ph], _) = runtime
        .presented(&crate::ui::horizontal_tabs::key(page))
        .unwrap();
    runtime.pointer_move(px + pw / 2.0, py + ph / 2.0);
    runtime.pointer_down(px + pw / 2.0, py + ph / 2.0);
    runtime.pointer_up(px + pw / 2.0, py + ph / 2.0);
    settle_frames(&mut runtime);
    assert!(!runtime.state.omnibox.open);
    assert_eq!(focused(&mut runtime).as_deref(), Some(crate::ui::VIEWPORT));

    let ([bx, by, bw, bh], _) = runtime
        .presented(&crate::ui::horizontal_tabs::key(blank))
        .unwrap();
    runtime.pointer_move(bx + bw / 2.0, by + bh / 2.0);
    runtime.pointer_down(bx + bw / 2.0, by + bh / 2.0);
    runtime.pointer_up(bx + bw / 2.0, by + bh / 2.0);
    settle_frames(&mut runtime);
    assert!(runtime.state.omnibox.open);
    for (idx, ch) in ["e", "l", "a", "r", "i", "s"].into_iter().enumerate() {
        runtime.key(KeyEvent {
            key: Key::Text(ch.into()),
            mods: Mods::default(),
        });
        runtime.frame(0.016 * (idx as f64 + 2.0));
    }
    assert_eq!(
        focused(&mut runtime).as_deref(),
        Some("omnibox-input"),
        "switching to a New Tab should focus omnibox-input"
    );
    assert_eq!(runtime.state.omnibox.input.text, "elaris");
}

#[test]
fn tab_switcher_commit_closes_shortcuts_modal() {
    let mut state = AppState::new(Some("https://one.example"));
    state.browser.open_tab("https://two.example").unwrap();
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        crate::ui::tab_switcher::cycle(state, false, true, tx);
        state.shortcut_cheatsheet_open = true;
    });
    runtime.frame(0.016);
    runtime.update(crate::ui::tab_switcher::commit);
    runtime.frame(0.032);
    assert!(
        !runtime.state.shortcut_cheatsheet_open,
        "committing Ctrl+Tab should close the Shortcuts modal"
    );
}

#[test]
fn open_find_closes_shortcuts_modal_and_focuses_find() {
    let mut runtime = Runtime::new(
        AppState::new(Some("elaris://about")),
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.update(crate::ui::toggle_shortcut_cheatsheet);
    settle_frames(&mut runtime);
    assert!(runtime.state.shortcut_cheatsheet_open);
    runtime.update(|state, tx| state.open_find(tx));
    settle_frames(&mut runtime);
    assert!(
        !runtime.state.shortcut_cheatsheet_open,
        "opening Find should close the Shortcuts modal"
    );
    assert!(runtime.state.find_open);

    let mut web = Runtime::new(
        AppState::new(Some("https://example.com")),
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    web.poll = Some(crate::app::poll);
    web.frame(0.0);
    web.update(crate::ui::toggle_shortcut_cheatsheet);
    settle_frames(&mut web);
    web.update(|state, tx| state.open_find(tx));
    settle_frames(&mut web);
    assert!(!web.state.shortcut_cheatsheet_open);
    assert!(web.state.find_open);
    #[cfg(feature = "ladybird-bridge")]
    assert_eq!(focused(&mut web).as_deref(), Some(crate::ui::FIND_INPUT));
}

#[test]
fn find_dismisses_overlays_before_focusing_a_pages_own_search() {
    for (url, search) in [
        ("elaris://history", crate::ui::HISTORY_SEARCH),
        ("elaris://extensions", crate::ui::DISCOVER_SEARCH),
    ] {
        let mut state = AppState::new(Some(url));
        if state.active_extensions_tab().is_some() {
            state.extensions_page.list = Some(Vec::new());
            state.extensions_page.catalog.open = true;
        }
        let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 540.0), Default::default());
        runtime.frame(0.0);
        for toggle in [
            crate::ui::toggle_shortcut_cheatsheet,
            crate::ui::toggle_downloads,
        ] {
            runtime.update(toggle);
            settle(&mut runtime);
            assert!(runtime.state.shortcut_cheatsheet_open || runtime.state.downloads_open);
            runtime.update(AppState::open_find);
            settle(&mut runtime);
            assert!(!runtime.state.shortcut_cheatsheet_open);
            assert!(!runtime.state.downloads_open);
            assert!(!runtime.state.find_open);
            assert_eq!(focused(&mut runtime).as_deref(), Some(search));
        }
    }
}

#[test]
fn empty_bookmarks_scope_enter_does_not_web_search() {
    let state = AppState::new(Some("https://example.com"));
    let initial = state.browser.tabs().len();
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (960.0, 540.0),
        elaris_ui::Env::new(true, 2.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state.open_bookmark_search();
        state.omnibox.input.replace_text("zzzz-no-bookmark-match");
        tx.focus("omnibox-input", false);
    });
    runtime.frame(0.016);
    assert!(runtime.state.suggestions().is_empty());
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(0.032);
    assert_eq!(runtime.state.browser.tabs().len(), initial);
    assert_eq!(active_url(&runtime.state), "https://example.com");
}

fn compact_window(reduced: bool, size: (f32, f32)) -> Runtime<AppState> {
    let mut state = AppState::new(Some("https://example.com/article"));
    state.settings.tab_layout = TabLayout::Vertical;
    state.settings.address_bar = elaris_core::settings::AddressBarPosition::CompactToolbar;
    let mut ui = Runtime::new(
        state,
        crate::ui::view,
        size,
        elaris_ui::Env::new(false, 1.5),
    );
    ui.poll = Some(crate::app::poll);
    ui.set_system_reduced_motion(reduced);
    settle_frames(&mut ui);
    ui
}

fn click_address(ui: &mut Runtime<AppState>) -> [f32; 4] {
    let (rect, _) = ui.presented("toolbar-address-bar").unwrap();
    let [x, y, w, h] = rect;
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.pointer_up(x + w / 2.0, y + h / 2.0);
    ui.frame(0.016);
    rect
}

#[test]
fn compact_address_expands_in_place_and_edits_the_current_url() {
    for size in [(1280.0, 720.0), crate::ui::WINDOW_MIN_SIZE] {
        let mut ui = compact_window(true, size);
        let [x, y, w, _] = click_address(&mut ui);
        let ([left, top, width, height], _) = ui.presented("omnibox-panel").unwrap();
        assert!((top - y).abs() < 1.0, "panel top {top}, field top {y}");
        assert!(left >= 0.0 && left + width <= size.0 && top + height <= size.1);
        if size.0 >= 1280.0 {
            assert!(width > w);
            assert!((left + width / 2.0 - x - w / 2.0).abs() < 1.0);
        }
        assert!(ui.presented("omnibox-dim").is_none());
        assert_eq!(focused(&mut ui).as_deref(), Some("omnibox-input"));
        let input = &ui.state.omnibox.input;
        assert_eq!(input.text, "https://example.com/article");
        assert_eq!(input.range(), (0, input.text.len()));
        ui.key(KeyEvent {
            key: Key::Text("z".into()),
            mods: Mods::default(),
        });
        ui.frame(0.016);
        assert_eq!(ui.state.omnibox.input.text, "z");
        assert!(ui.presented("omnibox-result-0").is_some());
        ui.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        settle_frames(&mut ui);
        assert!(!ui.state.omnibox.open);
        assert!(ui.presented("toolbar-address-bar").is_some());
    }
}

#[test]
fn compact_address_expands_below_the_bookmarks_bar() {
    let mut ui = compact_window(true, crate::ui::WINDOW_MIN_SIZE);
    ui.update(|state, _| state.set_bookmarks_bar(BookmarksBar::Always));
    settle_frames(&mut ui);
    let bookmarks = ui.presented("bookmarks-bar").unwrap().0;
    let field = click_address(&mut ui);
    assert!(field[1] >= bookmarks[1] + bookmarks[3]);
    assert_eq!(ui.presented("omnibox-panel").unwrap().0[1], field[1]);
    assert_eq!(ui.presented("bookmarks-bar").unwrap().0, bookmarks);
}

#[test]
fn compact_address_reverses_when_dismissed_during_expansion() {
    let mut ui = compact_window(false, (1100.0, 640.0));
    let original = click_address(&mut ui);
    ui.frame(0.032);
    let (opening, _) = ui.presented("compact-toolbar-surface").unwrap();
    assert!(
        opening[2] > original[2] && opening[2] < crate::ui::theme::COMPACT_OMNIBOX_WIDTH,
        "{opening:?}"
    );
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    ui.frame(0.016);
    let (closing, _) = ui.presented("compact-toolbar-surface").unwrap();
    assert!(closing[2] > original[2], "{closing:?}");
    settle_frames(&mut ui);
    assert_eq!(ui.presented("toolbar-address-bar").unwrap().0, original);
    assert!(ui.presented("omnibox-panel").is_none());
}

#[test]
fn compact_address_contents_stay_put_while_the_surface_resizes() {
    let mut ui = compact_window(false, (1100.0, 640.0));
    let rect = |ui: &Runtime<AppState>, key| ui.presented(key).unwrap().0;
    let address = rect(&ui, "compact-address");
    let navigation = rect(&ui, "toolbar-navigation");
    click_address(&mut ui);
    let surface = "compact-toolbar-surface";
    let mut frames = Vec::new();
    for _ in 0..20 {
        frames.push(rect(&ui, "omnibox-input-row"));
        ui.frame(0.016);
    }
    let input = rect(&ui, "omnibox-input-row");
    let expanded = rect(&ui, surface);
    let mut previous = expanded;
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    let stationary = |expected: [f32; 4], actual: [f32; 4]| {
        assert!(
            (actual[0] - expected[0]).abs() < 1.0 && (actual[1] - expected[1]).abs() < 1.0,
            "expected {expected:?}, got {actual:?}"
        );
    };
    for frame in 0..20 {
        ui.frame(0.016);
        let current = rect(&ui, surface);
        assert!(current[2] <= previous[2] && current[3] <= previous[3]);
        if frame == 1 {
            assert!(
                current[3] > crate::ui::theme::COMPACT_FIELD_HEIGHT && current[3] < expanded[3]
            );
            for key in ["omnibox-panel", "toolbar-address-bar"] {
                let layer = ui
                    .elements()
                    .into_iter()
                    .find(|el| el.key.as_deref() == Some(key))
                    .unwrap();
                assert!(
                    layer.blur > 0.0 && layer.opacity > 0.0 && layer.opacity < 1.0,
                    "{key}"
                );
            }
        }
        previous = current;
        stationary(address, rect(&ui, "compact-address"));
        stationary(navigation, rect(&ui, "toolbar-navigation"));
    }
    for frame in frames {
        stationary(input, frame);
    }
}
