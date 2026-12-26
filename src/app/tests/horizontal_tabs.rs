// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Mods, Runtime};

use super::*;
use crate::ui::{horizontal_tabs, theme};
use elaris_core::settings::{PageStyle, TabLayout};

fn runtime(state: AppState, width: f32) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, (width, 640.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.frame(1.0);
    runtime
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> [f32; 4] {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

#[test]
fn horizontal_page_origin_matches_edge_to_edge_viewport_inset() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.page_style = PageStyle::EdgeToEdge;
    state.set_tab_layout(TabLayout::Horizontal);
    let window = runtime(state, 960.0);
    let page = rect(&window, "page-layout");

    assert_eq!(window.state.page_inset(), 0.0);
    assert_eq!(page[0], 0.0);
    assert_eq!(crate::ui::viewport::page_origin(&window.state)[0], page[0]);
}

fn center([x, y, width, height]: [f32; 4]) -> [f32; 2] {
    [x + width / 2.0, y + height / 2.0]
}

#[test]
fn overflow_reveals_the_full_active_tab_including_connected_corners() {
    for compact in [false, true] {
        let mut state = AppState::new(Some("first.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_horizontal_connected_tabs(true);
        state.set_compact_tabs(compact);
        for index in 0..32 {
            state
                .browser
                .open_tab(&format!("tab-{index}.example"))
                .unwrap();
        }
        let last = state.browser.active_tab().unwrap().id();
        let mut window = runtime(state, 720.0);
        window.update(|state, tx| {
            crate::ui::reveal_active_tab(state, tx);
        });
        settle(&mut window);
        let [left, _, width, _] = rect(&window, horizontal_tabs::SCROLL);
        let [x, _, w, _] = rect(&window, &horizontal_tabs::key(last));
        let edge = if compact {
            0.0
        } else {
            theme::ICON_BUTTON_RADIUS
        };
        assert!(
            x - edge >= left - 0.5 && x + w + edge <= left + width + 0.5,
            "compact={compact}: {x} + {w} in {left} + {width}"
        );
    }
}

#[test]
fn keyboard_selection_reveals_the_clipped_tab() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let mut last = first;
    for index in 0..24 {
        last = state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    let scroll = rect(&window, horizontal_tabs::SCROLL);
    let new_tab = rect(&window, "new-tab");
    assert!(new_tab[0] >= scroll[0] + scroll[2]);
    assert!(rect(&window, &horizontal_tabs::key(last))[0] > new_tab[0]);
    assert_eq!(
        rect(&window, &horizontal_tabs::key(first))[2],
        theme::HORIZONTAL_COMPACT_TAB
    );
    assert!(window.state.tab_drag.scroll_live().get()[1] > 0.0);

    window.update(|state, tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::SelectLastTab, tx);
    });
    settle(&mut window);
    let selected = rect(&window, &horizontal_tabs::key(last));
    assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(last));
    assert!(
        selected[0] >= scroll[0] - 0.5 && selected[0] + selected[2] <= scroll[0] + scroll[2] + 0.5,
        "{selected:?} {scroll:?}"
    );
    window.update(|state, tx| {
        assert!(crate::shortcuts::on_key(
            state,
            &elaris_ui::KeyEvent {
                key: elaris_ui::Key::Command('l'),
                mods: Mods {
                    cmd: true,
                    ..Mods::default()
                },
            },
            tx,
        ));
    });
    window.frame(0.0);
    assert!(window.state.omnibox.open);
    assert_eq!(window.state.omnibox.input.text, active_url(&window.state));
}

#[test]
fn overflow_menu_lists_clipped_tabs_and_reveals_the_selection() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    assert!(window.presented("tab-overflow").is_none());

    window.update(|state, _| {
        for index in 0..24 {
            state
                .browser
                .open_tab(&format!("overflow-{index}.example"))
                .unwrap();
        }
    });
    settle(&mut window);
    let strip = rect(&window, horizontal_tabs::SCROLL);
    let first_clipped = window
        .state
        .browser
        .tabs()
        .iter()
        .find(|tab| {
            let bounds = rect(&window, &horizontal_tabs::key(tab.id()));
            bounds[0] + bounds[2] > strip[0] + strip[2] + 0.5
        })
        .unwrap()
        .id();

    let [x, y] = center(rect(&window, "tab-overflow"));
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    let [x, y] = center(rect(&window, "tab-overflow-item0"));
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);

    assert_eq!(
        window.state.browser.active_tab().map(Tab::id),
        Some(first_clipped)
    );
    assert!(window.presented("tab-overflow-menu").is_none());
    let selected = rect(&window, &horizontal_tabs::key(first_clipped));
    assert!(
        selected[0] >= strip[0] - 0.5 && selected[0] + selected[2] <= strip[0] + strip[2] + 0.5,
        "{selected:?} {strip:?}"
    );

    window.set_viewport((1800.0, 640.0), 1.0);
    settle(&mut window);
    assert!(window.presented("tab-overflow").is_none());
}

#[test]
fn tabs_share_the_strip_down_to_square_icons_before_overflow() {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    // Native window controls leave different amounts of room on each platform.
    // Measure the strip's available room before adding tabs, rather than assuming
    // a titlebar without Linux window controls.
    let [_, _, scroll_width, _] = rect(&window, horizontal_tabs::SCROLL);
    let [_, _, drag_width, _] = rect(&window, "horizontal-window-drag");
    let [_, _, regular_width, _] = rect(&window, "horizontal-regular");
    let available = scroll_width + drag_width - theme::ROW_PADDING;
    let section_chrome = scroll_width - regular_width;
    let last_fitting = (2..=20)
        .rev()
        .find(|&count| {
            section_chrome
                + count as f32 * theme::HORIZONTAL_COMPACT_TAB
                + (count - 1) as f32 * theme::TAB_GAP
                <= available + 0.5
        })
        .expect("several square tabs fit");
    assert!(last_fitting < 20, "the test also needs to reach overflow");
    for count in 2..=20 {
        window.update(|state, _| {
            state
                .browser
                .open_tab(&format!("tab-{count}.example"))
                .unwrap();
        });
        settle(&mut window);
        let [left, _, width, _] = rect(&window, horizontal_tabs::SCROLL);
        let overflow = window.presented("tab-overflow").is_some();
        assert_eq!(overflow, count > last_fitting, "{count} tabs at 640px");
        for tab in window.state.browser.tabs() {
            let [x, _, w, h] = rect(&window, &horizontal_tabs::key(tab.id()));
            assert!(w >= h - 0.5, "{count}: {w} x {h}");
            if !overflow {
                assert!(
                    x >= left - 0.5 && x + w <= left + width + 0.5,
                    "{count}: {x} + {w} in {left} + {width}"
                );
            } else {
                assert_eq!(w, h);
            }
        }
        if count == last_fitting {
            let id = window.state.browser.tabs()[0].id();
            let tile = rect(&window, &horizontal_tabs::key(id));
            let [x, y] = center(tile);
            window.pointer_move(x, y);
            settle(&mut window);
            assert_eq!(rect(&window, &horizontal_tabs::key(id)), tile);
            assert!(window.presented("tab-overflow").is_none());
            window.update(|state, tx| state.start_tab_rename(id, tx));
            settle(&mut window);
            assert!(window.presented("tab-name-card").is_some());
            window.update(|state, _| state.cancel_tab_rename());
        }
    }
}

#[test]
fn tabs_compress_before_overflow_and_the_strip_does_not_scroll() {
    let mut state = AppState::new(Some("one.example"));
    for index in 0..5 {
        state
            .browser
            .open_tab(&format!(
                "a-long-title-for-tab-{index}-that-needs-room.example"
            ))
            .unwrap();
    }
    state.set_tab_layout(TabLayout::Horizontal);
    let window = runtime(state, 960.0);
    let widths: Vec<_> = window
        .state
        .browser
        .tabs()
        .iter()
        .map(|tab| rect(&window, &horizontal_tabs::key(tab.id()))[2])
        .collect();
    assert!(
        widths
            .iter()
            .all(|width| *width > theme::HORIZONTAL_TAB_MIN)
    );
    assert!(
        widths
            .iter()
            .any(|width| *width < theme::HORIZONTAL_TAB_MAX)
    );
    assert!(window.presented("tab-overflow").is_none());
    assert_eq!(window.state.tab_drag.scroll_live().get(), [0.0, 0.0]);
}

#[test]
fn url_bar_edits_in_place_and_anchors_results_below_the_toolbar() {
    let mut state = AppState::new(Some("one.example"));
    let id = state.browser.active_tab().unwrap().id();
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    let bar = rect(&window, "toolbar-address-bar");
    let launcher = rect(&window, "omnibox-launcher");
    let site = rect(&window, "site-controls");
    assert!(site[0] + site[2] <= launcher[0]);
    let [x, y] = center(launcher);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.05);
    let pressed_launcher = rect(&window, "omnibox-launcher");
    assert_eq!(
        pressed_launcher, launcher,
        "the toolbar field must not sink"
    );
    assert_eq!(rect(&window, "toolbar-address-bar"), bar);
    window.pointer_up(x, y);
    window.frame(1.0 / 60.0);
    assert!(window.state.omnibox.open);
    assert_eq!(window.state.omnibox.input.text, "https://one.example");
    window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));

    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("example.org".into()),
        mods: Mods::default(),
    });
    window.frame(1.0 / 60.0);
    settle(&mut window);
    assert_eq!(window.state.omnibox.input.text, "example.org");
    let results = rect(&window, "address-suggestions");
    assert_eq!([results[0], results[2]], [bar[0], bar[2]]);
    // The suggestions hang flush from the borderless field.
    assert_eq!(results[1], bar[1] + bar[3]);
    let first_result = rect(&window, "omnibox-result-0");
    assert_eq!(first_result[0] - results[0], first_result[1] - results[1]);
    assert!(window.presented("omnibox-panel").is_none());

    assert!(window.presented("site-controls").is_none());
    assert!(window.presented("search-engine-button").is_none());
    let editor = rect(&window, "omnibox-input");
    let icon = rect(&window, "address-leading-icon");
    assert_eq!(icon[0], bar[0] + theme::TOOLBAR_EDIT_PADDING);
    assert_eq!(editor[0], icon[0] + theme::ICON + theme::ROW_GAP);
    assert_eq!(window.state.omnibox.input.text, "example.org");
    window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));

    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: Mods::default(),
    });
    window.frame(1.0 / 60.0);
    assert!(!window.state.omnibox.open);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), id);
    assert_eq!(active_url(&window.state), "https://example.org");
    assert!(window.presented("site-controls").is_some());
}

#[test]
fn compact_tabs_fold_the_toolbar_into_the_tab_strip() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    let runtime = runtime(state, 1000.0);
    assert!(runtime.presented("horizontal-navigation").is_none());
    let strip = rect(&runtime, "horizontal-tab-strip");
    let address = rect(&runtime, "toolbar-address-bar");
    assert!(address[1] >= strip[1] && address[1] + address[3] <= strip[1] + strip[3]);
    // The address bar leads at its full width, and the tabs follow it.
    assert_eq!(address[2], theme::COMPACT_ADDRESS_WIDTH);
    assert!(address[0] + address[2] <= rect(&runtime, "horizontal-tab-sections")[0]);
    assert_eq!(
        crate::ui::viewport::page_origin(&runtime.state)[1],
        theme::HORIZONTAL_STRIP_HEIGHT
    );
    let page = rect(&runtime, "page-layout");
    assert_eq!(page[1], strip[1] + strip[3]);
    assert_eq!(page[0], theme::HORIZONTAL_VIEWPORT_INSET);
    assert_eq!(page[1] + page[3], 640.0 - theme::HORIZONTAL_VIEWPORT_INSET);
}

fn click(runtime: &mut Runtime<AppState>, key: &str) {
    let [x, y] = center(rect(runtime, key));
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    settle(runtime);
}

#[test]
fn horizontal_bookmarks_bar_toggles_from_chrome_and_keyboard() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    let before = rect(&window, "page-layout")[1];
    assert!(window.presented("bookmarks-bar").is_none());
    let toggle = |window: &mut Runtime<AppState>| {
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Command('b'),
            mods: Mods {
                cmd: true,
                alt: true,
                shift: true,
                ..Mods::default()
            },
        });
        settle(window);
    };
    for (key, label) in [
        ("horizontal-tab-strip", "Show Bookmarks Bar"),
        ("bookmarks-bar", "Hide Bookmarks Bar"),
    ] {
        let [x, y] = center(rect(&window, key));
        window.secondary_down(x, y);
        window.secondary_up(x, y);
        settle(&mut window);
        let item = window
            .elements()
            .into_iter()
            .find(|item| item.role == "menuitem" && item.label.as_deref() == Some(label))
            .expect(label);
        click(&mut window, &item.key.unwrap());
        if key == "horizontal-tab-strip" {
            let bar = rect(&window, "bookmarks-bar");
            assert_eq!(bar[3], theme::BOOKMARKS_BAR_HEIGHT);
            assert_eq!(rect(&window, "page-layout")[1], bar[1] + bar[3]);
            assert_eq!(
                crate::ui::viewport::page_origin(&window.state)[1],
                rect(&window, "page-layout")[1]
            );
        }
    }
    assert!(window.presented("bookmarks-bar").is_none());
    assert_eq!(rect(&window, "page-layout")[1], before);
    window.update(|state, _| {
        state.set_compact_tabs(true);
        state.bookmark_active_tab();
        state.close_bookmark_editor();
    });
    toggle(&mut window);
    let id = window.state.bookmarks().bar()[0].id;
    assert!(
        window
            .presented(&format!("bookmark-{}", id.get()))
            .is_some()
    );
    toggle(&mut window);
    assert!(window.presented("bookmarks-bar").is_none());
    window.update(|state, _| state.set_tab_layout(TabLayout::Vertical));
    toggle(&mut window);
    assert!(!window.state.settings.bookmarks_bar);
}

#[test]
fn all_bookmarks_keeps_imports_off_the_row_and_moves_items_without_copying() {
    use elaris_bookmark_import::{Import, Node, merge};
    use elaris_core::bookmarks::BookmarkId;

    fn choose(window: &mut Runtime<AppState>, label: &str) {
        let key = window
            .elements()
            .into_iter()
            .find(|item| {
                !item.exiting && item.role == "menuitem" && item.label.as_deref() == Some(label)
            })
            .and_then(|item| item.key)
            .expect(label);
        click(window, &key);
    }

    let mut state = AppState::new(Some("https://example.com/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.toggle_bookmarks_bar();
    let data = Import {
        bar: vec![Node {
            title: "Imported link".into(),
            url: Some("https://import.example/".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    state
        .change_bookmarks(|tree| merge(tree, data, "Chrome", 1))
        .unwrap();
    let imported = state.bookmarks().roots()[1].children()[0].id;
    let mut window = runtime(state, 960.0);
    let all = rect(&window, "bookmarks-bar-all");
    assert!(all[0] + all[2] >= 950.0);
    assert!(window.state.bookmarks().bar().is_empty());
    assert!(
        window
            .presented(&format!("bookmark-{}", imported.get()))
            .is_none()
    );
    click(&mut window, "bookmarks-bar-all");
    let panel = rect(
        &window,
        &format!("bookmark-folder-{}-menu", BookmarkId::OTHER.get()),
    );
    assert_eq!(panel[2], theme::BOOKMARKS_BAR_MENU_WIDTH);
    assert_eq!(panel[0] + panel[2], all[0] + all[2]);
    choose(&mut window, "Imported from Chrome");
    choose(&mut window, "Imported link");
    assert!(window.state.bookmarks.open_folders.is_empty());
    assert_eq!(active_url(&window.state), "https://import.example/");

    click(&mut window, "bookmarks-bar-all");
    choose(&mut window, "Imported from Chrome");
    choose(&mut window, "Manage This Folder");
    assert_eq!(window.state.bookmarks.page.folder, imported);
    click(
        &mut window,
        &format!("bookmarks-folder-{}", BookmarkId::OTHER.get()),
    );
    click(&mut window, &format!("bookmarks-more-{}", imported.get()));
    choose(&mut window, "Move to Bookmarks Bar");
    assert_eq!(window.state.bookmarks().bar()[0].id, imported);
    let key = format!("bookmark-{}", imported.get());
    let [x, y] = center(rect(&window, &key));
    window.secondary_down(x, y);
    window.secondary_up(x, y);
    settle(&mut window);
    choose(&mut window, "Move to Other Bookmarks");
    assert!(window.presented(&key).is_none());
    let tree = window.state.bookmarks();
    assert_eq!(tree.parent(imported), Some((BookmarkId::OTHER, 0)));
    assert_eq!(
        tree.get(imported).unwrap().children()[0].label(),
        "Imported link"
    );
}

#[test]
fn horizontal_address_controls_have_even_insets_and_stay_aligned_on_focus() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    let [x, y, w, h] = rect(&window, "toolbar-address-bar");
    let site = rect(&window, "site-controls");
    let star = rect(&window, "bookmark-star");
    let inset = (h - theme::CLOSE_BUTTON) / 2.0;
    assert_eq!(
        site,
        [
            x + inset,
            y + inset,
            theme::CLOSE_BUTTON,
            theme::CLOSE_BUTTON
        ]
    );
    assert_eq!(star, [x + w - inset - site[2], site[1], site[2], site[3]]);
    let text = rect(&window, "omnibox-launcher")[0];
    assert_eq!(text, site[0] + site[2] + 6.0);
    click(&mut window, "toolbar-address-bar");
    assert_eq!(
        rect(&window, "address-leading-icon")[1] + theme::ICON / 2.0,
        y + h / 2.0
    );
    assert_eq!(rect(&window, "omnibox-input")[0], text);
}

#[test]
fn empty_window_and_new_tab_share_the_blank_internal_page() {
    let mut state = AppState::new(None);
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    assert!(window.state.browser.tabs().is_empty());
    for count in 0..=1 {
        if count == 1 {
            window.update(crate::app::new_tab);
            settle(&mut window);
            window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
        }
        assert_eq!(window.state.browser.tabs().len(), count);
        assert_eq!(rect(&window, "new-tab-page"), rect(&window, "viewport"));
        for key in ["ui-only-mode", "page-pixels-surface", "page-native-surface"] {
            assert!(window.presented(key).is_none(), "{key} with {count} tabs");
        }
    }
}

#[test]
fn horizontal_new_tab_takes_input_without_a_second_click() {
    let profile = crate::profiles::ProfileShared::detached();
    profile.publish_settings(&elaris_core::settings::Settings {
        tab_layout: TabLayout::Horizontal,
        ..Default::default()
    });
    let mut window = runtime(AppState::new_in(&profile, None), 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    for action in ["startup", "new-tab", "toolbar-address-bar"] {
        if action != "startup" {
            click(&mut window, action);
        }
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input"), "{action}"));
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Text("hello".into()),
            mods: Mods::default(),
        });
        window.frame(0.016);
        assert_eq!(window.state.omnibox.input.text, "hello", "{action}");
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: Mods::default(),
        });
        settle(&mut window);
    }
}

#[test]
fn horizontal_address_accepts_typing_before_pointer_release() {
    for compact in [false, true] {
        let mut state = AppState::new(Some("https://example.org"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        let mut window = runtime(state, 960.0);
        let [x, y] = center(rect(&window, "toolbar-address-bar"));
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.frame(0.0);
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Text("a".into()),
            mods: Mods::default(),
        });
        window.frame(0.0);
        assert_eq!(window.state.omnibox.input.text, "a");
        window.pointer_up(x, y);
        settle(&mut window);
        assert_eq!(window.state.omnibox.input.text, "a");
    }
}

#[test]
fn horizontal_shortcuts_edit_the_field_without_a_second_panel() {
    use crate::shortcuts::{Shortcut, dispatch};
    for compact in [false, true] {
        for shortcut in [Shortcut::NewTab, Shortcut::FocusOmnibox] {
            let expected_tabs = if shortcut == Shortcut::NewTab { 2 } else { 1 };
            let mut state = AppState::new(Some("one.example"));
            state.set_tab_layout(TabLayout::Horizontal);
            state.set_compact_tabs(compact);
            let mut window = runtime(state, 960.0);
            window.update(|state, tx| dispatch(state, shortcut, tx));
            settle(&mut window);
            assert!(window.presented("address-leading-icon").is_some());
            assert!(window.presented("address-suggestions").is_none());
            window.key(elaris_ui::KeyEvent {
                key: elaris_ui::Key::Text("hi".into()),
                mods: Mods::default(),
            });
            for width in [960.0, 640.0, 1280.0] {
                window.set_viewport((width, 480.0), 1.0);
                settle(&mut window);
                let [x, y, w, h] = rect(&window, "toolbar-address-bar");
                let result = rect(&window, "address-suggestions");
                assert_eq!(
                    [result[0], result[1], result[2]].map(f32::round),
                    [x, y + h, w].map(f32::round)
                );
                assert!(w > 0.0 && x >= 0.0 && x + w <= width);
                assert!(window.presented("omnibox-panel").is_none());
                assert!(window.presented("omnibox-input-row").is_none());
                assert_eq!(window.state.browser.tabs().len(), expected_tabs);
                assert!(
                    !window
                        .state
                        .suggestions()
                        .iter()
                        .any(|s| matches!(s.action, crate::omnibox::Action::ToggleSidebar))
                );
            }
            window.key(elaris_ui::KeyEvent {
                key: elaris_ui::Key::Escape,
                mods: Mods::default(),
            });
            settle(&mut window);
            assert!(window.presented("address-suggestions").is_none());
            assert_eq!(window.state.browser.tabs().len(), expected_tabs);
        }
    }
}

#[test]
fn horizontal_startup_and_rapid_shortcuts_keep_real_new_tabs_at_the_end() {
    use elaris_core::settings::{NewTabPosition, Settings};
    let profile = crate::profiles::ProfileShared::detached();
    profile.publish_settings(&Settings {
        tab_layout: TabLayout::Horizontal,
        new_tab_position: NewTabPosition::Top,
        close_window_with_last_tab: false,
        ..Settings::default()
    });
    let state = AppState::new_in(&profile, None);
    let start = state.browser.active_tab().expect("startup New Tab");
    assert_eq!(start.label(), "New Tab");
    let first = start.id();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    assert!(window.state.omnibox.open);
    assert!(window.presented("omnibox-input").is_some());
    let key = |letter| elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command(letter),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    for count in 2..=12 {
        window.key(key('t'));
        window.frame(0.016);
        let tabs = window.state.browser.tabs();
        assert_eq!(tabs.len(), count);
        assert_eq!(tabs[0].id(), first);
        assert_eq!(
            tabs.last().unwrap().id(),
            window.state.browser.active_tab().unwrap().id()
        );
        assert_eq!(tabs.last().unwrap().label(), "New Tab");
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }
    for count in (1..12).rev() {
        window.key(key('w'));
        window.frame(0.016);
        assert_eq!(window.state.browser.tabs().len(), count);
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }
    assert_eq!(window.state.browser.active_tab().unwrap().id(), first);
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("example.org".into()),
        mods: Mods::default(),
    });
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: Mods::default(),
    });
    window.frame(0.016);
    assert_eq!(window.state.browser.tabs().len(), 1);
    assert_eq!(
        window.state.browser.active_tab().unwrap().url,
        "https://example.org"
    );
    window.key(key('w'));
    window.frame(0.016);
    assert_eq!(
        window.state.browser.active_tab().unwrap().label(),
        "New Tab"
    );
    assert_eq!(window.state.settings.new_tab_position, NewTabPosition::Top);
    let supplied = AppState::new_in(&profile, Some("https://example.org/"));
    assert_eq!(supplied.browser.tabs().len(), 1);
    assert_eq!(
        supplied.browser.active_tab().unwrap().url,
        "https://example.org/"
    );
}

#[test]
fn connected_tabs_join_only_the_active_tab_to_the_toolbar() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let mut window = runtime(state, 960.0);
    let page = rect(&window, "page-layout");
    assert!(window.presented("connected-tab-base").is_none());
    window.update(|state, _| state.set_horizontal_connected_tabs(true));
    for id in [first, second] {
        window.update(|state, _| {
            state.browser.activate_tab(id);
        });
        settle(&mut window);
        let tab = rect(&window, &horizontal_tabs::key(id));
        let base = rect(&window, "connected-tab-base");
        assert_eq!([base[0], base[2]], [tab[0], tab[2]]);
        assert_eq!(base[1] + base[3], rect(&window, "horizontal-navigation")[1]);
        let nav = rect(&window, "horizontal-navigation");
        let field = rect(&window, "toolbar-address-bar");
        assert_eq!(field[1] - nav[1], theme::NAV_GAP);
        assert_eq!(nav[1] + nav[3] - field[1] - field[3], theme::NAV_GAP);
        let top = nav[1] + nav[3];
        assert_eq!(rect(&window, "page-layout"), [0.0, top, 960.0, 640.0 - top]);
        assert_eq!(crate::ui::viewport::page_origin(&window.state), [0.0, top]);
        assert_eq!(window.state.page_radius(), 0.0);
        assert_eq!(window.state.settings.page_style, PageStyle::Card);
    }
    window.update(|state, _| state.set_compact_tabs(true));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_none());
    window.update(|state, _| state.set_compact_tabs(false));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_some());
    window.update(|state, _| state.set_horizontal_connected_tabs(false));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_none());
    assert_eq!(rect(&window, "page-layout"), page);
}

#[test]
fn empty_horizontal_header_does_not_double_the_bottom_padding() {
    let mut state = AppState::new(Some("one.example"));
    state.set_layout_preset(elaris_core::settings::LayoutPresetId::Dynamic);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.close_tab(id);
    let mut window = runtime(state, 960.0);
    settle(&mut window);
    let field = rect(&window, "toolbar-address-bar");
    let page = rect(&window, "page-layout");
    assert_eq!(page[1] - field[1] - field[3], field[1]);
    assert_eq!(page[1], theme::HORIZONTAL_STRIP_HEIGHT);
    assert_eq!(page[..2], crate::ui::viewport::page_origin(&window.state));
    assert_eq!(page[0], theme::HORIZONTAL_VIEWPORT_INSET);
}

#[test]
fn horizontal_layout_switch_preserves_pinned_folders_favourites_and_toolbar() {
    use elaris_core::settings::{LayoutPresetId, ToolbarItem};
    let mut state = AppState::new(Some("one.example"));
    let active = state.browser.active_tab().unwrap().id();
    let fav = state.browser.open_tab("mail.example").unwrap();
    let pin = state.browser.open_tab("work.example").unwrap();
    state
        .browser
        .move_tab_to(fav, TabSection::Favourite, 0)
        .unwrap();
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let folder = state.browser.create_folder(&[pin], "Work").unwrap();
    state.browser.activate_tab(active);
    let vertical = state.settings.toolbar.clone();
    state.set_layout_preset(LayoutPresetId::Horizontal);
    state.edit_toolbar(|bar| bar.start.push(ToolbarItem::History));
    state
        .settings
        .pinned_extensions
        .set_pinned("sample", "Sample", true);
    state.shared.publish_settings(&state.settings);
    let mut window = runtime(state, 1022.0);
    settle(&mut window);
    assert_eq!(rect(&window, "page-layout"), [4.0, 66.0, 1014.0, 570.0]);
    let group = rect(&window, "horizontal-extensions");
    assert!(window.state.settings.pinned_extensions.is_pinned("sample"));
    let extension = rect(&window, "toolbar-pinned-extension-sample");
    let manage = rect(&window, "manage-extensions");
    assert_eq!(group[0], extension[0]);
    assert_eq!(extension[0] + extension[2], manage[0]);
    assert_eq!(manage[0] + manage[2], group[0] + group[2]);
    let chip = format!("folder-{}", folder.raw());
    assert!(rect(&window, &chip)[0] < rect(&window, &horizontal_tabs::key(pin))[0]);
    click(&mut window, &chip);
    assert!(window.state.browser.folder(folder).unwrap().collapsed);
    assert!(window.presented(&horizontal_tabs::key(pin)).is_none());
    assert_eq!(
        rect(&window, &horizontal_tabs::key(fav))[2],
        theme::HORIZONTAL_COMPACT_TAB
    );
    window.update(|state, _| state.set_layout_preset(LayoutPresetId::Vertical));
    settle(&mut window);
    assert_eq!(window.state.toolbar(), &vertical);
    assert!(window.presented("horizontal-tab-strip").is_none());
    window.update(|state, _| state.set_layout_preset(LayoutPresetId::Horizontal));
    settle(&mut window);
    assert!(window.state.toolbar().contains(ToolbarItem::History));
    assert_eq!(window.state.browser.active_tab().unwrap().id(), active);
    assert_eq!(
        window.state.browser.tab(pin).unwrap().folder(),
        Some(folder)
    );
    assert!(window.state.browser.folder(folder).unwrap().collapsed);
}

#[test]
fn horizontal_extensions_group_address_pins_and_anchor_popups_to_the_launcher() {
    use crate::engine::{Engine, Update};
    for from_pin in [true, false] {
        let mut state = AppState::new(Some("https://example.org/"));
        let source = state.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(source).unwrap().extensions =
            Some(vec![std::sync::Arc::new(crate::tab::TabExtensionButton {
                serial: 7,
                id: "sample".into(),
                name: "Sample".into(),
                enabled: true,
                icon: None,
            })]);
        state.set_address_pin("sample", "Sample", true);
        state.set_tab_layout(TabLayout::Horizontal);
        let mut window = runtime(state, 1080.0);
        settle(&mut window);
        let pin = "toolbar-pinned-extension-sample";
        let puzzle = "manage-extensions";
        let field = rect(&window, "toolbar-address-bar");
        assert!(rect(&window, pin)[0] >= field[0] + field[2]);
        assert_eq!(
            rect(&window, pin)[0] + theme::ICON_BUTTON,
            rect(&window, puzzle)[0]
        );
        assert!(
            window
                .state
                .settings
                .pinned_extensions
                .in_address_bar("sample")
        );
        if from_pin {
            click(&mut window, pin);
        } else {
            click(&mut window, puzzle);
            assert!(window.presented("toolbar-extensions-menu").is_some());
            click(&mut window, "extensions-pin-sample");
            assert!(!window.state.is_extension_pinned("sample"));
            click(&mut window, "extensions-pin-sample");
            assert!(window.state.is_extension_pinned("sample"));
            click(&mut window, "extensions-run-sample");
            assert!(window.state.open_dropdown.is_none());
        }
        assert!(fake.commands.try_iter().any(|cmd| matches!(cmd,
            crate::engine::Command::View(id, crate::engine::ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(7))) if id == source)));
        fake.updates
            .send(Update::ExtensionPopup(source, 73, "Sample".into()))
            .unwrap();
        settle(&mut window);
        let page = window.state.browser.input_page().unwrap();
        fake.updates
            .send(Update::ExtensionSize(page, [260, 240]))
            .unwrap();
        settle(&mut window);
        let popup = rect(&window, "extension-popover");
        let anchor = rect(&window, if from_pin { pin } else { puzzle });
        assert_eq!(popup[0] + popup[2], anchor[0] + anchor[2]);
        assert!(popup[1] >= anchor[1] + anchor[3]);
    }
}

#[test]
fn extensions_menu_appears_as_one_surface_and_waits_for_current_actions() {
    use crate::engine::{Engine, TabUpdate, Update};
    let mut state = super::settings_shots::fixture("horizontal-extensions");
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().extensions = None;
    state.open_dropdown = None;
    let mut window = runtime(state, 1080.0);
    click(
        &mut window,
        "toolbar-pinned-extension-bitwarden@example.com",
    );
    assert_eq!(window.state.browser.active_tab().unwrap().id(), tab);
    let [x, y] = center(rect(&window, "manage-extensions"));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.016);
    let panel = "toolbar-extensions-menu";
    let opacity = |window: &Runtime<AppState>, key: &str| {
        window
            .elements()
            .iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap()
            .opacity
    };
    assert!(opacity(&window, panel) < 1.0);
    assert!(
        window
            .find("extensions-run-bitwarden@example.com")
            .is_none()
    );
    for _ in 0..4 {
        window.frame(0.016);
    }
    let middle = opacity(&window, panel);
    assert!(middle > 0.0 && middle < 1.0);
    assert_eq!(middle, opacity(&window, "extensions-manage"));
    for _ in 0..5 {
        window.frame(0.016);
    }
    assert_eq!(opacity(&window, panel), 1.0);
    fake.updates
        .send(Update::Tab(tab, TabUpdate::Extension(None)))
        .unwrap();
    window.frame(0.016);
    assert!(
        window
            .find("extensions-run-bitwarden@example.com")
            .is_some()
    );
    assert_eq!(opacity(&window, panel), 1.0);
}

#[test]
fn many_tabs_and_extensions_leave_room_for_the_page_and_search() {
    for compact in [true, false] {
        let mut state = AppState::new(Some("one.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        for i in 0..48 {
            state
                .browser
                .open_tab(&format!("https://very-long-tab-title.example/{i}"))
                .unwrap();
        }
        for i in 0..32 {
            state.settings.pinned_extensions.set_pinned(
                &format!("extension-{i}"),
                "Extension",
                true,
            );
        }
        state.shared.publish_settings(&state.settings);
        let mut window = runtime(state, 640.0);
        for width in [640.0, 720.0, 1022.0, 1440.0, 640.0] {
            window.set_viewport((width, 480.0), 1.25);
            settle(&mut window);
            assert!(
                window
                    .presented("toolbar-pinned-extension-extension-0")
                    .is_some()
            );
            for key in [
                "toolbar-address-bar",
                "manage-extensions",
                "toolbar-menu",
                "tab-overflow",
                "new-tab",
                horizontal_tabs::SCROLL,
            ] {
                let [x, _, w, _] = rect(&window, key);
                assert!(
                    w > 0.0 && x >= 0.0 && x + w <= width + 0.5,
                    "compact={compact} {width} {key}: {x}+{w}"
                );
            }
            assert!(rect(&window, "toolbar-address-bar")[2] >= theme::TOOLBAR_ADDRESS_MIN);
        }
        let [x, y] = center(rect(&window, "horizontal-extension-pins"));
        window.wheel_xy(x, y, -10_000.0, 0.0);
        settle(&mut window);
        let [left, _, width, _] = rect(&window, "toolbar-pinned-extension-extension-31");
        assert_eq!(left + width, rect(&window, "manage-extensions")[0]);
    }
}

#[test]
fn clicking_a_pane_of_a_split_in_the_strip_activates_that_pane() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    state.browser.activate_tab(first);
    state.place_split_tab(second, 1);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_horizontal_full_pinned_tabs(false);
    let mut window = runtime(state, 960.0);
    let active = |window: &Runtime<AppState>| window.state.browser.active_tab().unwrap().id();
    assert_eq!(active(&window), second);

    click(&mut window, &horizontal_tabs::key(first));
    assert_eq!(active(&window), first);

    window.update(|state, _| {
        for id in [first, second] {
            state
                .browser
                .move_tab_to(id, TabSection::Pinned, 0)
                .unwrap();
        }
    });
    settle(&mut window);
    let capsule = rect(&window, &crate::ui::split_tabs::group_key(first));
    assert!(capsule[2] < 2.0 * theme::HORIZONTAL_TAB_MIN, "{capsule:?}");
    click(&mut window, &horizontal_tabs::key(second));
    assert_eq!(active(&window), second);
}

fn press_close(window: &mut Runtime<AppState>) {
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('w'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    window.frame(0.016);
}

#[test]
fn closing_the_last_horizontal_tab_closes_the_window() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.confirm_quit = false;
    state.set_tab_layout(TabLayout::Horizontal);
    state.browser.open_tab("two.example").unwrap();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);

    press_close(&mut window);
    assert_eq!(window.state.browser.tabs().len(), 1);
    assert!(window.shell_request.is_none(), "another tab is still open");

    press_close(&mut window);
    assert!(window.shell_request.is_some());
}

#[test]
fn closing_the_last_horizontal_tab_can_open_a_new_tab_instead() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_close_window_with_last_tab(false);
    let closed = state.browser.active_tab().unwrap().id();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);

    press_close(&mut window);
    assert!(window.shell_request.is_none());
    let [tab] = window.state.browser.tabs() else {
        panic!("one New Tab replaces the closed tab");
    };
    assert_ne!(tab.id(), closed);
    assert!(tab.internal.as_ref().unwrap().is_new_tab());
}

#[test]
fn the_last_horizontal_tab_waits_for_its_page_before_closing_the_window() {
    use crate::engine::{Engine, Update};
    for approved in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.confirm_quit = false;
        state.set_tab_layout(TabLayout::Horizontal);
        let tab = state.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        let mut window = runtime(state, 960.0);

        window.update(|state, _| state.close(tab));
        window.frame(0.016);
        assert!(window.shell_request.is_none(), "the page has not answered");

        fake.updates
            .send(Update::CloseDecision(tab, approved))
            .unwrap();
        window.frame(0.016);
        assert_eq!(window.shell_request.is_some(), approved);
        assert!(window.state.browser.tab(tab).is_some());
    }
}

#[test]
fn tabs_in_another_space_keep_the_window_open() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let here = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("two.example").unwrap();
    let space = state
        .browser
        .create_space(
            "Other",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state.browser.move_tab_to_space(other, space);
    state.browser.activate_tab(here);
    let mut window = runtime(state, 960.0);

    window.update(|state, _| state.close(here));
    window.frame(0.016);
    assert!(window.shell_request.is_none());
    assert!(window.state.browser.tab(other).is_some());
}

#[test]
fn making_a_space_opens_the_creator_in_a_dialog() {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.sidebar.collapsed = true;
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    let new_space = || elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('n'),
        mods: Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    };
    let plain = |key| elaris_ui::KeyEvent {
        key,
        mods: Mods::default(),
    };

    let within = |[x, y, w, h]: [f32; 4], [left, top, width, height]: [f32; 4]| {
        x >= left - 0.5
            && y >= top - 0.5
            && x + w <= left + width + 0.5
            && y + h <= top + height + 0.5
    };
    for size in [theme::WINDOW_MIN_SIZE, theme::WINDOW_SIZE, (2560.0, 1440.0)] {
        window.set_viewport(size, 1.0);
        settle(&mut window);
        window.key(new_space());
        settle(&mut window);
        let panel = rect(&window, "space-creator");
        assert!(
            within(panel, [0.0, 0.0, size.0, size.1]),
            "{size:?} {panel:?}"
        );
        for key in ["space-name", "space-save", "space-cancel"] {
            let bounds = rect(&window, key);
            assert!(within(bounds, panel), "{size:?} {key} {bounds:?} {panel:?}");
        }
        assert!(
            window.state.sidebar.collapsed,
            "the vertical layout's sidebar is left as it was"
        );
        let [x, y] = center(rect(&window, "space-cancel"));
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        assert!(!window.state.making_space(), "{size:?}");
    }

    window.key(new_space());
    settle(&mut window);
    window.key(plain(elaris_ui::Key::Escape));
    settle(&mut window);
    assert!(!window.state.making_space());
    assert!(window.presented("space-creator").is_none());

    window.key(new_space());
    settle(&mut window);
    window.key(plain(elaris_ui::Key::Text("Reading".into())));
    window.key(plain(elaris_ui::Key::Enter));
    settle(&mut window);
    assert!(!window.state.making_space());
    let browser = &window.state.browser;
    let made = browser.spaces().get(browser.active_space()).unwrap();
    assert_eq!(made.name, "Reading");
}

#[test]
fn the_close_badge_of_every_icon_in_the_strip_grows_under_the_pointer() {
    use elaris_core::settings::PinnedClose;
    let mut state = AppState::new(Some("tab-0.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("tab-1.example").unwrap();
    for index in 2..24 {
        let url = format!("tab-{index}.example");
        state.browser.open_tab(&url).unwrap();
    }
    let open = |state: &mut AppState, section| {
        let id = state.browser.open_tab("icon.example").unwrap();
        state.browser.move_tab_to(id, section, 0).unwrap();
        id
    };
    let favourite = open(&mut state, TabSection::Favourite);
    let pinned = open(&mut state, TabSection::Pinned);
    state.browser.activate_tab(first);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_horizontal_full_pinned_tabs(false);
    state.set_pinned_close(PinnedClose::Close);
    let mut window = runtime(state, 760.0);
    settle(&mut window);
    let badge = |window: &Runtime<AppState>, id: TabId| {
        let key = format!("close-{}", id.raw());
        let elements = window.elements();
        let found = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key.as_str()));
        found.unwrap().scale
    };
    // The regular tabs share so little room that they are icons too.
    for (id, name) in [
        (favourite, "favourite"),
        (pinned, "pinned"),
        (second, "regular"),
    ] {
        assert!(badge(&window, id) < 0.7, "{name} at rest");
        let [x, y] = center(rect(&window, &horizontal_tabs::key(id)));
        window.pointer_move(x, y);
        settle(&mut window);
        let scale = badge(&window, id);
        assert!(scale > 0.99, "{name} under the pointer: {scale}");
        window.pointer_move(380.0, 400.0);
        settle(&mut window);
        assert!(badge(&window, id) < 0.7, "{name} once the pointer left");
    }
}
