// SPDX-License-Identifier: GPL-3.0-only

//! The page keys, Space and the arrows with focus in an Elaris page, in its search field or in
//! the browser's own controls: they scroll the page or nothing, and the tab list beside it only
//! while the sidebar has focus or the pointer is on it.

use super::*;
use crate::engine::{Command, ViewCommand};
use crate::ui::{
    BOOKMARKS_SCROLL, BOOKMARKS_SEARCH, DOWNLOADS_SCROLL, DOWNLOADS_SEARCH, HISTORY_SCROLL,
    HISTORY_SEARCH, VIEWPORT,
};
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::{Cx, El, Env, Mods, Runtime};
use std::cell::Cell;

const TABS: &str = "tabs-scroll";
const SIZE: (f32, f32) = (1100.0, 640.0);

/// The address, scroll region and search field of the pages that can outgrow their pane.
const PAGES: [[&str; 3]; 4] = [
    ["elaris://history", HISTORY_SCROLL, HISTORY_SEARCH],
    ["elaris://bookmarks", BOOKMARKS_SCROLL, BOOKMARKS_SEARCH],
    ["elaris://downloads", DOWNLOADS_SCROLL, DOWNLOADS_SEARCH],
    [
        "elaris://settings/keyboard",
        "settings-scroll",
        "settings-search-field",
    ],
];

thread_local! {
    static BUILDS: Cell<usize> = const { Cell::new(0) };
}

fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    BUILDS.set(BUILDS.get() + 1);
    crate::ui::view(state, cx)
}

/// A window on `page` with `rows` visits, bookmarks and downloads, and more tabs than fit.
fn window(page: &str, rows: u64) -> Runtime<AppState> {
    let mut state = AppState::new(Some(page));
    let tab = state.browser.active_tab().unwrap().id();
    for index in 0..30 {
        let url = format!("https://tab{index}.example/");
        state.browser.open_tab(&url).unwrap();
    }
    state.browser.activate_tab(tab);
    let history = elaris_core::history::History::open(std::path::Path::new(":memory:")).unwrap();
    for index in 0..rows {
        let (url, title) = (
            format!("https://example.com/{index}"),
            format!("Page {index}"),
        );
        history.record_visit(&url, &title).unwrap();
        let file = format!("/tmp/file-{index}.bin");
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Ok(file.into()),
        );
    }
    state.history_page.page = Some(history.page("", None).unwrap());
    state
        .change_bookmarks(|bookmarks| {
            for index in 0..rows {
                let (url, title) = (
                    format!("https://example.com/{index}"),
                    format!("Link {index}"),
                );
                bookmarks.add_link(BookmarkId::BAR, &title, &url, index)?;
            }
            Ok(())
        })
        .unwrap();
    let mut window = Runtime::new(state, view, SIZE, Env::new(false, 1.0));
    window.on_key = Some(crate::shortcuts::on_key);
    settle(&mut window);
    window
}

/// Draws frames until nothing moves, for two thirds of a second at most.
fn settle(window: &mut Runtime<AppState>) {
    let mut still = 0;
    for _ in 0..20 {
        let moving = window.frame(1.0 / 30.0);
        still = if moving { 0 } else { still + 1 };
        if still == 3 {
            return;
        }
    }
}

fn focus(window: &mut Runtime<AppState>, key: &str) {
    let to = key.to_owned();
    window.update(move |_, tx| tx.focus(to, false));
    settle(window);
    let focused = window.elements().into_iter().find(|el| el.focused);
    assert_eq!(focused.and_then(|el| el.key).as_deref(), Some(key));
}

fn press(window: &mut Runtime<AppState>, key: Key) {
    press_with(window, key, false);
}

fn press_with(window: &mut Runtime<AppState>, key: Key, shift: bool) {
    let mods = Mods {
        shift,
        ..Mods::default()
    };
    window.key(KeyEvent { key, mods });
    settle(window);
}

fn rect(window: &Runtime<AppState>, key: &str) -> [f32; 4] {
    window
        .presented(key)
        .unwrap_or_else(|| panic!("no {key}"))
        .0
}

fn point_at(window: &mut Runtime<AppState>, key: &str) {
    let [x, y, width, height] = rect(window, key);
    window.pointer_move(x + width / 2.0, y + height / 2.0);
    settle(window);
}

/// How far the scroll region keyed `key` has carried its content.
fn scrolled(window: &Runtime<AppState>, key: &str) -> f32 {
    let all = window.elements();
    let region = all
        .iter()
        .position(|el| el.key.as_deref() == Some(key) && !el.exiting)
        .unwrap_or_else(|| panic!("no {key}"));
    let content = all.iter().find(|el| el.parent == Some(region));
    content.map_or(0.0, |el| el.scrolled[1] - all[region].scrolled[1])
}

fn control() -> Mods {
    Mods {
        ctrl: true,
        cmd: cfg!(elaris_ui = "linux"),
        ..Mods::default()
    }
}

fn tap(window: &mut Runtime<AppState>, key: Key, mods: Mods) {
    let event = KeyEvent { key, mods };
    window.key(event.clone());
    window.key_up(event);
    settle(window);
}

#[test]
fn control_page_keys_switch_adjacent_tabs_without_reaching_the_page() {
    let (mut window, fake) = super::page_undo::window();
    let first = window.state.browser.active_tab().unwrap().id();
    let second = window.state.browser.open_tab("second.example").unwrap();
    let third = window.state.browser.open_tab("third.example").unwrap();
    for (key, expected) in [
        (Key::PageDown, second),
        (Key::PageUp, first),
        (Key::PageUp, third),
        (Key::PageDown, first),
    ] {
        tap(&mut window, key, control());
        assert_eq!(window.state.browser.active_tab().unwrap().id(), expected);
        assert!(window.state.tab_switcher.is_none());
    }
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::View(_, ViewCommand::Key(_))))
    );

    focus(&mut window, "toggle-sidebar");
    tap(&mut window, Key::PageDown, control());
    assert_eq!(window.state.browser.active_tab().unwrap().id(), second);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn alt_keys_stay_with_the_webpage_until_one_is_a_shortcut() {
    use elaris_core::keybindings::{Chord, KeyBindings};
    let (mut window, fake) = super::page_undo::window();
    let first = window.state.browser.active_tab().unwrap().id();
    let second = window.state.browser.open_tab("second.example").unwrap();
    window.state.browser.activate_tab(first);
    settle(&mut window);
    fake.commands.try_iter().for_each(drop);
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    let keys_sent = |window: &mut Runtime<AppState>, key: Key| {
        tap(window, key, alt);
        fake.commands
            .try_iter()
            .filter(|c| matches!(c, Command::View(_, ViewCommand::Key(_))))
            .count()
    };
    assert_eq!(keys_sent(&mut window, Key::Text("2".into())), 2);

    let alt_2 = Chord::alt('2', false);
    window.state.settings.keybindings =
        KeyBindings::from([("select_tab_2".to_owned(), vec![alt_2])]);
    for key in [Key::Text("3".into()), Key::Left, Key::Right] {
        assert_eq!(keys_sent(&mut window, key.clone()), 2, "{key:?}");
    }
    assert_eq!(window.state.browser.active_tab().unwrap().id(), first);
    keys_sent(&mut window, Key::Text("2".into()));
    assert_eq!(window.state.browser.active_tab().unwrap().id(), second);

    // A focused text field gives the keys up too, and types nothing.
    window.state.activate(first);
    window.state.open_omnibox(crate::omnibox::Mode::New);
    settle(&mut window);
    focus(&mut window, "omnibox-input");
    window.key(KeyEvent {
        key: Key::Text("2".into()),
        mods: alt,
    });
    settle(&mut window);
    assert_eq!(window.state.omnibox.input.text, "");
    assert_eq!(window.state.browser.active_tab().unwrap().id(), second);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn shifted_alt_shortcut_takes_priority_over_the_page_and_extension() {
    use crate::engine::Update;
    use elaris::ladybird::ExtensionBindings;
    use elaris_core::keybindings::Chord;

    let (mut window, fake) = super::page_undo::window();
    fake.updates
        .send(Update::ExtensionBindings(ExtensionBindings {
            normal: vec!["Alt+Shift+1".into()],
            ..Default::default()
        }))
        .unwrap();
    window.state.browser.poll();
    let press = |window: &mut Runtime<AppState>| {
        let event = KeyEvent {
            key: Key::Text("!".into()),
            mods: Mods {
                alt: true,
                shift: true,
                ..Mods::default()
            },
        };
        window.key_with(event, elaris_ui::PhysicalKeyCode::Digit1, Some('1'));
        settle(window);
    };
    press(&mut window);
    assert!(fake.commands.try_iter().any(
        |c| matches!(c, Command::View(_, ViewCommand::ExtensionShortcut(k)) if k == "Alt+Shift+1")
    ));

    window
        .state
        .settings
        .keybindings
        .insert("find".into(), vec![Chord::alt('1', true)]);
    press(&mut window);
    assert!(window.state.find_open);
    assert!(!fake.commands.try_iter().any(|c| matches!(
        c,
        Command::View(_, ViewCommand::Key(_) | ViewCommand::ExtensionShortcut(_))
    )));
}

#[test]
fn plain_page_keys_and_extra_modifiers_stay_with_the_webpage() {
    let (mut window, fake) = super::page_undo::window();
    let ctrl = control();
    for mods in [
        Mods::default(),
        Mods {
            shift: true,
            ..ctrl
        },
        Mods { alt: true, ..ctrl },
        Mods { logo: true, ..ctrl },
    ] {
        for key in [Key::PageUp, Key::PageDown] {
            tap(&mut window, key, mods);
            assert_eq!(
                fake.commands
                    .try_iter()
                    .filter(|c| matches!(c, Command::View(_, ViewCommand::Key(_))))
                    .count(),
                2,
                "{mods:?}"
            );
        }
    }
}

#[test]
fn keys_scroll_the_page_that_has_focus_and_not_the_tabs() {
    let space = || Key::Text(" ".into());
    for [address, region, search] in PAGES {
        let mut window = window(address, 200);
        // Where the pointer is left after choosing the page's tab.
        point_at(&mut window, TABS);
        focus(&mut window, VIEWPORT);
        let (tabs, page) = (scrolled(&window, TABS), rect(&window, region)[3] * 0.9);
        let builds = BUILDS.get();
        for (key, shift, to) in [
            (Key::PageDown, false, page),
            (space(), false, 2.0 * page),
            (space(), true, page),
            (Key::Down, false, page + 40.0),
            (Key::Up, false, page),
            (Key::PageUp, false, 0.0),
        ] {
            press_with(&mut window, key.clone(), shift);
            let at = scrolled(&window, region);
            assert!(
                (at - to).abs() < 8.0,
                "{address}: {key:?} went to {at}, not {to}"
            );
        }
        assert_eq!(BUILDS.get(), builds, "{address}: a key rebuilt the window");
        press(&mut window, Key::End);
        assert!(scrolled(&window, region) > 2.0 * page, "{address}: End");
        press(&mut window, Key::Home);
        assert_eq!(scrolled(&window, region), 0.0, "{address}: Home");

        focus(&mut window, search);
        press(&mut window, Key::PageDown);
        assert!(
            (scrolled(&window, region) - page).abs() < 8.0,
            "{address}: Page Down from the search field"
        );
        press(&mut window, Key::PageUp);
        assert_eq!(scrolled(&window, region), 0.0);
        assert_eq!(scrolled(&window, TABS), tabs, "{address}: the tabs stay");
    }
}

#[test]
fn keys_scroll_the_page_from_the_toolbar_and_with_no_focus() {
    for [address, region, _] in PAGES {
        let mut window = window(address, 200);
        // Over neither list.
        point_at(&mut window, "toggle-sidebar");
        let page = rect(&window, region)[3] * 0.9;
        for toolbar in [true, false] {
            if toolbar {
                focus(&mut window, "toggle-sidebar");
            } else {
                window.update(|_, tx| tx.blur());
                settle(&mut window);
                assert!(window.elements().iter().all(|el| !el.focused));
            }
            press(&mut window, Key::PageDown);
            assert!(
                (scrolled(&window, region) - page).abs() < 8.0,
                "{address}, toolbar: {toolbar}"
            );
            press(&mut window, Key::PageUp);
            assert_eq!(scrolled(&window, region), 0.0);
            assert_eq!(scrolled(&window, TABS), 0.0, "{address}: the tabs stay");
        }
    }
}

#[test]
fn keys_with_nothing_to_scroll_leave_the_tabs_alone() {
    for address in [
        "elaris://newtab",
        "elaris://history",
        "https://example.com/",
    ] {
        let mut window = window(address, 0);
        point_at(&mut window, VIEWPORT);
        for place in [VIEWPORT, "toggle-sidebar"] {
            focus(&mut window, place);
            for key in [Key::PageDown, Key::End, Key::PageDown] {
                press(&mut window, key.clone());
                assert_eq!(scrolled(&window, TABS), 0.0, "{address}: {place}, {key:?}");
            }
        }
        // The pointer still picks them.
        point_at(&mut window, TABS);
        press(&mut window, Key::PageDown);
        assert!(scrolled(&window, TABS) > 0.0, "{address}: pointed at");
    }
}

#[test]
fn keys_page_the_tabs_while_the_sidebar_has_focus() {
    let mut window = window("elaris://downloads", 200);
    point_at(&mut window, VIEWPORT);
    let tab = window.state.browser.active_tab().unwrap().id();
    for place in ["omnibox-launcher".to_owned(), format!("tab-{}", tab.raw())] {
        focus(&mut window, &place);
        press(&mut window, Key::PageDown);
        let page = rect(&window, TABS)[3] * 0.9;
        assert!((scrolled(&window, TABS) - page).abs() < 8.0, "{place}");
        press(&mut window, Key::PageUp);
        assert_eq!(scrolled(&window, TABS), 0.0, "{place}");
        assert_eq!(scrolled(&window, DOWNLOADS_SCROLL), 0.0, "{place}");
    }
}
