// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Runtime};

use super::*;
use elaris_core::settings::{Toolbar, ToolbarArea, ToolbarItem};

fn runtime(state: AppState) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.frame(1.0);
    runtime
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .map(|element| element.rect)
}

fn center(runtime: &Runtime<AppState>, key: &str) -> [f32; 2] {
    let [x, y, w, h] = rect(runtime, key).unwrap_or_else(|| panic!("{key} is drawn"));
    [x + w / 2.0, y + h / 2.0]
}

fn click(window: &mut Runtime<AppState>, key: &str) {
    let [x, y] = center(window, key);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(window);
}

fn click_menu_row(window: &mut Runtime<AppState>, title: &str) {
    let key = window
        .elements()
        .into_iter()
        .find(|el| !el.exiting && el.role == "menuitem" && el.label.as_deref() == Some(title))
        .and_then(|el| el.key)
        .expect(title);
    click(window, &key);
}

#[test]
fn browser_menu_opens_into_the_window_and_keeps_zoom_controls_live() {
    use elaris_core::settings::TabLayout::{Horizontal, Vertical};
    for layout in [Horizontal, Vertical] {
        let mut state = AppState::new(Some("https://example.com"));
        state.set_tab_layout(layout);
        let mut window = runtime(state);
        let [_, y, _, h] = rect(&window, "toolbar-menu").unwrap();
        click(&mut window, "toolbar-menu");
        let [left, top, width, height] = rect(&window, "toolbar-menu-menu").unwrap();
        assert!(left >= 0.0 && left + width <= 960.0);
        if layout == Horizontal {
            assert!(top >= y + h);
        } else {
            assert!(top + height <= y);
        }
        for (key, expected) in [
            ("browser-zoom-in", 110),
            ("browser-zoom-in", 120),
            ("browser-zoom-out", 110),
            ("browser-zoom-reset", 100),
        ] {
            click(&mut window, key);
            let browser = &window.state.browser;
            assert_eq!(browser.page_zoom(browser.active_tab().unwrap()), expected);
            assert_eq!(window.state.open_dropdown, Some("toolbar-menu"));
        }
        click(&mut window, "browser-menu-space-item0");
        click_menu_row(&mut window, "New space");
        assert!(window.state.making_space());
        assert!(window.state.open_dropdown.is_none());
        assert!(window.state.open_menu_submenu.is_none());
    }
}

#[test]
fn browser_menu_disables_page_zoom_only_while_reading() {
    use crate::browser::reader::{Article, Reader};
    use crate::shortcuts::{Shortcut, dispatch};

    let mut window = runtime(AppState::new(Some("https://example.com")));
    let id = window.state.browser.active_tab().unwrap().id();
    click(&mut window, "toolbar-menu");
    click(&mut window, "browser-zoom-in");
    let page_zoom = |ui: &Runtime<AppState>| {
        ui.state
            .browser
            .page_zoom(ui.state.browser.tab(id).unwrap())
    };
    assert_eq!(page_zoom(&window), 110);
    window.update(|state, tx| {
        state.browser.tab_mut(id).unwrap().reader = Reader::Open(Box::new(Article {
            request: 7,
            blocks: vec![],
            size: 19,
            dark: None,
        }));
        dispatch(state, Shortcut::ZoomIn, tx);
    });
    settle(&mut window);
    for key in ["browser-zoom-out", "browser-zoom-reset", "browser-zoom-in"] {
        let control = window
            .elements()
            .into_iter()
            .find(|el| !el.exiting && el.key.as_deref() == Some(key))
            .unwrap();
        assert_eq!(control.role, "button");
        assert!(!control.focusable, "{key} must be disabled in Reader");
        click(&mut window, key);
        let Reader::Open(article) = &window.state.browser.tab(id).unwrap().reader else {
            panic!("Reader closed");
        };
        assert_eq!(article.size, 21, "{key} changed the article");
        assert_eq!(page_zoom(&window), 110);
    }
    window.update(|state, _| assert!(state.browser.exit_reader(id)));
    settle(&mut window);
    assert_eq!(page_zoom(&window), 110);
    click(&mut window, "browser-zoom-reset");
    assert_eq!(page_zoom(&window), 100);
}

#[test]
fn browser_menu_keeps_the_settings_cog_available_in_customize_toolbar() {
    let mut window = runtime(AppState::new(Some("one.example")));
    click(&mut window, "toolbar-menu");
    click_menu_row(&mut window, "More tools");
    click_menu_row(&mut window, "Customize Toolbar…");
    assert!(window.state.toolbar_customize.is_some());
    let cog = center(&window, "toolbar-tile-settings");
    let [x, y] = center(&window, "toolbar-menu");
    drag(&mut window, cog, [x - 8.0, y]);
    assert!(window.state.toolbar().contains(ToolbarItem::Settings));
    assert!(window.state.toolbar().contains(ToolbarItem::Menu));
}

fn begin_drag(runtime: &mut Runtime<AppState>, from: [f32; 2], to: [f32; 2]) {
    runtime.pointer_move(from[0], from[1]);
    runtime.pointer_down(from[0], from[1]);
    runtime.pointer_move(from[0] + 20.0, from[1] + 20.0);
    runtime.frame(1.1);
    runtime.pointer_move(to[0], to[1]);
}

fn hover_drag(runtime: &mut Runtime<AppState>, from: [f32; 2], to: [f32; 2]) {
    begin_drag(runtime, from, to);
    runtime.frame(1.2);
}

fn drag(runtime: &mut Runtime<AppState>, from: [f32; 2], to: [f32; 2]) {
    hover_drag(runtime, from, to);
    runtime.pointer_up(to[0], to[1]);
    runtime.frame(1.3);
    runtime.frame(2.0);
}

#[test]
fn toolbar_drop_box_matches_the_landing_slot_without_moving_the_target() {
    use ToolbarItem::*;
    use elaris_core::settings::TabLayout::{Horizontal, Vertical};
    let sidebar = (Vertical, false);
    let strip = (Horizontal, false);
    let compact = (Horizontal, true);
    for ((layout, compact), source, target, after, landed) in [
        (sidebar, "tile-spacer", "back", false, "spacer-start-1"),
        (sidebar, "spacer-end-1", "reload", true, "spacer-start-4"),
        (strip, "tile-bookmarks", "extensions", false, "bookmarks"),
        (compact, "back", "reload", true, "back"),
        (compact, "tile-spacer", "menu", true, "spacer-end-3"),
    ] {
        let mut state = AppState::new(Some("one.example"));
        state.set_tab_layout(layout);
        state.set_compact_tabs(compact);
        state.sidebar.width = 340.0;
        state.reset_toolbar();
        state.settings.toolbar.start = vec![SidebarToggle, Back, Forward, Reload];
        let mut window = runtime(state);
        window.update(|state, tx| state.open_toolbar_customize(tx));
        window.frame(1.0);
        let before = window.state.toolbar().clone();
        let from = center(&window, &format!("toolbar-{source}"));
        let [x, y, w, h] = rect(&window, &format!("toolbar-{target}")).unwrap();
        let to = [x + if after { w - 2.0 } else { 2.0 }, y + h / 2.0];
        hover_drag(&mut window, from, to);
        settle(&mut window);
        let slot = rect(&window, "toolbar-drop-box").expect(source);
        assert_eq!(window.state.toolbar(), &before);
        window.pointer_move(to[0], to[1] + 1.0);
        settle(&mut window);
        assert_eq!(rect(&window, "toolbar-drop-box"), Some(slot), "{source}");
        window.pointer_up(to[0], to[1] + 1.0);
        settle(&mut window);
        assert_eq!(
            rect(&window, &format!("toolbar-{landed}")),
            Some(slot),
            "{source}"
        );
        assert!(rect(&window, "toolbar-drop-box").is_none());
    }
}

/// Customizes a vertical sidebar's toolbar, with `room` for the buttons in `area`'s row.
fn customizing_with_room(toolbar: Toolbar, area: ToolbarArea, room: f32) -> Runtime<AppState> {
    let mut state = AppState::new(Some("one.example"));
    state.settings.toolbar = toolbar;
    let mut window = runtime(state);
    window.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut window);
    let row = format!("toolbar-{}", area.config_key());
    let measured = rect(&window, &row).unwrap()[2];
    window.update(|state, _| state.sidebar.width += room - measured);
    settle(&mut window);
    assert_eq!(rect(&window, &row).unwrap()[2], room);
    window
}

#[test]
fn a_button_dropped_between_two_spacers_stays_centred_without_widening_the_sidebar() {
    use ToolbarItem::*;
    let mut window = customizing_with_room(
        Toolbar {
            start: vec![
                SidebarToggle,
                Bookmarks,
                Spacer,
                Menu,
                NewTab,
                Spacer,
                Back,
                Forward,
                Reload,
            ],
            end: vec![Settings],
        },
        ToolbarArea::Start,
        340.0,
    );
    let width = |window: &Runtime<AppState>, key: &str| rect(window, key).expect(key)[2];
    assert_eq!(width(&window, "toolbar-spacer-start-2"), 72.0);
    assert_eq!(width(&window, "toolbar-spacer-start-5"), 40.0);
    let sidebar = window.state.sidebar.width;

    let tile = center(&window, "toolbar-tile-history");
    let target = rect(&window, "toolbar-new_tab").unwrap();
    let to = [target[0] + 2.0, target[1] + target[3] / 2.0];
    hover_drag(&mut window, tile, to);
    settle(&mut window);
    let slot = rect(&window, "toolbar-drop-box").expect("the row has room for History");
    assert_eq!(slot[2], crate::ui::theme::ICON_BUTTON);
    assert_eq!(rect(&window, "toolbar-new_tab"), Some(target));
    let others = [
        "sidebar",
        "bookmarks",
        "spacer-start-2",
        "menu",
        "new_tab",
        "spacer-start-6",
        "back",
        "forward",
        "reload",
    ];
    let previewed = others.map(|key| rect(&window, &format!("preview-toolbar-{key}")).expect(key));

    window.pointer_up(to[0], to[1]);
    settle(&mut window);
    assert_eq!(
        window.state.toolbar().start,
        [
            SidebarToggle,
            Bookmarks,
            Spacer,
            Menu,
            History,
            NewTab,
            Spacer,
            Back,
            Forward,
            Reload
        ]
    );
    assert_eq!(rect(&window, "toolbar-history"), Some(slot));
    let landed = others.map(|key| rect(&window, &format!("toolbar-{key}")).expect(key));
    assert_eq!(landed, previewed);
    assert_eq!(width(&window, "toolbar-spacer-start-2"), 56.0);
    assert_eq!(width(&window, "toolbar-spacer-start-6"), 24.0);
    // History sits between Menu and New Tab, so it marks the middle of the row.
    assert_eq!(
        center(&window, "toolbar-history")[0],
        center(&window, "toolbar-start")[0]
    );

    assert!(!window.update_if(crate::ui::widen_sidebar));
    window.update(|state, tx| state.close_toolbar_customize(tx));
    settle(&mut window);
    assert!(!window.update_if(crate::ui::widen_sidebar));
    assert_eq!(window.state.sidebar.width, sidebar);
}

#[test]
fn a_drop_in_the_gap_between_buttons_lands_between_them() {
    use ToolbarItem::*;
    use elaris_core::settings::TabLayout;
    let row = vec![
        SidebarToggle,
        Bookmarks,
        Spacer,
        Menu,
        NewTab,
        Spacer,
        Back,
        Forward,
        Reload,
    ];
    let vertical = |area| {
        let mut toolbar = Toolbar {
            start: vec![Settings],
            end: vec![Settings],
        };
        match area {
            ToolbarArea::Start => toolbar.start = row.clone(),
            ToolbarArea::End => toolbar.end = row.clone(),
        }
        customizing_with_room(toolbar, area, 340.0)
    };
    let horizontal = || {
        let mut state = AppState::new(Some("one.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.reset_toolbar();
        let mut window = runtime(state);
        window.update(|state, tx| state.open_toolbar_customize(tx));
        settle(&mut window);
        window
    };
    // The gap before `target`, in a row's start group, its middle and its end group, and at the
    // edges of the spacers. This test's windows share saved settings, so each closes before the
    // next opens.
    for (area, target, index) in [
        (ToolbarArea::Start, "bookmarks", 1),
        (ToolbarArea::Start, "spacer-start-2", 2),
        (ToolbarArea::Start, "menu", 3),
        (ToolbarArea::Start, "new_tab", 4),
        (ToolbarArea::Start, "spacer-start-5", 5),
        (ToolbarArea::Start, "back", 6),
        (ToolbarArea::Start, "forward", 7),
        (ToolbarArea::Start, "reload", 8),
        (ToolbarArea::End, "new_tab", 4),
        (ToolbarArea::End, "forward", 7),
    ] {
        assert_history_lands_before(&mut vertical(area), area, target, index);
    }
    for (area, target, index) in [
        (ToolbarArea::Start, "forward", 1),
        (ToolbarArea::End, "menu", 2),
    ] {
        assert_history_lands_before(&mut horizontal(), area, target, index);
    }
}

/// Drags History from the tiles into the gap before `target`, the button at `index` in `area`.
fn assert_history_lands_before(
    window: &mut Runtime<AppState>,
    area: ToolbarArea,
    target: &str,
    index: usize,
) {
    let mut expected = window.state.toolbar().area(area).to_vec();
    expected.insert(index, ToolbarItem::History);
    let tile = center(window, "toolbar-tile-history");
    let [x, y, _, h] = rect(window, &format!("toolbar-{target}")).unwrap();
    let to = [x - 2.0, y + h / 2.0];
    hover_drag(window, tile, to);
    settle(window);
    let slot = rect(window, "toolbar-drop-box").expect(target);
    // The preview moves the buttons, but not the targets.
    window.pointer_move(to[0], to[1] + 1.0);
    settle(window);
    assert_eq!(rect(window, "toolbar-drop-box"), Some(slot), "{target}");
    window.pointer_up(to[0], to[1] + 1.0);
    settle(window);
    assert_eq!(window.state.toolbar().area(area), expected, "{target}");
    assert_eq!(rect(window, "toolbar-history"), Some(slot), "{target}");
}

#[test]
fn a_row_too_full_to_centre_takes_buttons_until_it_runs_out_of_room() {
    use ToolbarItem::*;
    let mut window = customizing_with_room(
        Toolbar {
            start: vec![Settings],
            end: vec![
                SidebarToggle,
                Spacer,
                Menu,
                Spacer,
                Back,
                Forward,
                Reload,
                NewTab,
            ],
        },
        ToolbarArea::End,
        300.0,
    );
    // The spacer at the emptier end gives up its room first, then both narrow together.
    for (item, spacers) in [
        (History, Some([44.0, 28.0])),
        (Bookmarks, Some([20.0, 20.0])),
        (Downloads, None),
    ] {
        let before = window.state.toolbar().clone();
        let tile = center(&window, &format!("toolbar-tile-{}", item.config_key()));
        let [x, y, _, h] = rect(&window, "toolbar-menu").unwrap();
        let to = [x + 2.0, y + h / 2.0];
        hover_drag(&mut window, tile, to);
        settle(&mut window);
        let slot = rect(&window, "toolbar-drop-box");
        assert_eq!(slot.is_some(), spacers.is_some(), "{item:?}");
        window.pointer_up(to[0], to[1]);
        settle(&mut window);
        let Some(spacers) = spacers else {
            assert_eq!(window.state.toolbar(), &before);
            continue;
        };
        assert_eq!(
            rect(&window, &format!("toolbar-{}", item.config_key())),
            slot
        );
        let end = &window.state.toolbar().end;
        let last = end.iter().rposition(|&item| item == Spacer).unwrap();
        let widths = [1, last]
            .map(|index| rect(&window, &format!("toolbar-spacer-end-{index}")).unwrap()[2]);
        assert_eq!(widths, spacers, "{item:?}");
        assert!(!window.update_if(crate::ui::widen_sidebar));
    }

    // Done keeps the sidebar's width, as every button fits it off-centre.
    let sidebar = window.state.sidebar.width;
    window.update(|state, tx| state.close_toolbar_customize(tx));
    settle(&mut window);
    assert!(!window.update_if(crate::ui::widen_sidebar));
    assert_eq!(window.state.sidebar.width, sidebar);
    assert_in_end_row(
        &window,
        &[
            "toggle-sidebar",
            "toolbar-history",
            "bookmarks-button",
            "toolbar-menu",
            "back",
            "forward",
            "reload",
            "toolbar-new-tab",
        ],
    );
    let off_centre = |window: &Runtime<AppState>| {
        center(window, "bookmarks-button")[0] - center(window, "toolbar-end")[0]
    };
    assert!(off_centre(&window).abs() > 1.0);

    // A sidebar the user widens centres them again.
    window.update(|state, _| state.sidebar.width += 80.0);
    settle(&mut window);
    assert!(off_centre(&window).abs() < 0.5);
}

/// Checks that `keys` follow one another in the sidebar's bottom row, none past its end.
fn assert_in_end_row(window: &Runtime<AppState>, keys: &[&str]) {
    let [row, _, width, _] = rect(window, "toolbar-end").unwrap();
    let mut edge = row;
    for key in keys {
        let [x, _, w, _] = rect(window, key).unwrap_or_else(|| panic!("{key} is drawn"));
        assert!(x >= edge - 0.5, "{key} at {x} overlaps what ends at {edge}");
        edge = x + w;
    }
    assert!(edge <= row + width + 0.5, "{edge} > {row} + {width}");
}

/// Without its first spacer the row is too lopsided to centre in even the widest sidebar.
#[test]
fn a_row_that_loses_a_spacer_to_the_other_row_keeps_its_buttons_in_view() {
    use ToolbarItem::*;
    for collapsed in [false, true] {
        let mut window = customizing_with_room(
            Toolbar {
                start: vec![Settings],
                end: vec![
                    SidebarToggle,
                    Spacer,
                    Back,
                    Forward,
                    Reload,
                    NewTab,
                    Bookmarks,
                    Spacer,
                    History,
                    Spacer,
                    Menu,
                ],
            },
            ToolbarArea::End,
            300.0,
        );
        if collapsed {
            window.update(|state, tx| {
                state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
                crate::ui::toggle_sidebar(state, tx);
            });
            settle(&mut window);
            assert!(window.state.collapsed_bar());
        }
        let sidebar = window.state.sidebar.width;
        let spacer = center(&window, "toolbar-spacer-end-1");
        let [x, y, _, h] = rect(&window, "toolbar-settings").unwrap();
        drag(&mut window, spacer, [x + 2.0, y + h / 2.0]);
        let toolbar = window.state.toolbar();
        assert_eq!(toolbar.start, [Spacer, Settings], "collapsed: {collapsed}");
        assert_eq!(
            toolbar.end,
            [
                SidebarToggle,
                Back,
                Forward,
                Reload,
                NewTab,
                Bookmarks,
                Spacer,
                History,
                Spacer,
                Menu
            ],
            "collapsed: {collapsed}"
        );

        window.update(|state, tx| state.close_toolbar_customize(tx));
        settle(&mut window);
        if collapsed {
            window.update(crate::ui::toggle_sidebar);
            settle(&mut window);
        }
        assert!(!window.state.sidebar.collapsed);
        assert!(!window.update_if(crate::ui::widen_sidebar));
        assert_eq!(window.state.sidebar.width, sidebar);
        assert_in_end_row(
            &window,
            &[
                "toggle-sidebar",
                "back",
                "forward",
                "reload",
                "toolbar-new-tab",
                "bookmarks-button",
                "toolbar-history",
                "toolbar-menu",
            ],
        );
    }
}

#[test]
fn the_horizontal_end_takes_a_drop_during_the_first_preview_frame() {
    use ToolbarItem::*;
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
    state.set_compact_tabs(false);
    let mut window = runtime(state);
    window.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut window);
    let tile = center(&window, "toolbar-tile-bookmarks");
    let [left, top, _, h] = rect(&window, "toolbar-extensions").unwrap();
    let (x, y) = (left + 2.0, top + h / 2.0);
    begin_drag(&mut window, tile, [x, y]);
    window.frame(0.016);
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(
        window.state.toolbar().end,
        [Downloads, Bookmarks, Extensions, Menu]
    );
}

#[test]
fn the_first_preview_moves_buttons_from_where_they_were() {
    use ToolbarItem::*;
    let mut window = customizing_with_room(
        Toolbar {
            start: vec![Back, Spacer, Menu, NewTab, Spacer, Reload],
            end: vec![Settings],
        },
        ToolbarArea::Start,
        300.0,
    );
    let tile = center(&window, "toolbar-tile-history");
    let target = rect(&window, "toolbar-new_tab").unwrap();
    let to = [target[0] + 2.0, target[1] + target[3] / 2.0];
    let drawn = |window: &Runtime<AppState>| {
        window
            .presented("preview-toolbar-new_tab")
            .expect("the preview draws New Tab")
            .0[0]
    };
    begin_drag(&mut window, tile, to);
    window.frame(0.016);
    assert!(rect(&window, "toolbar-drop-box").is_some());
    let first = drawn(&window);
    settle(&mut window);
    let landed = drawn(&window);
    assert_eq!(landed, target[0] + 16.0);
    assert!(
        (target[0]..target[0] + 8.0).contains(&first),
        "New Tab starts from {}, not {first}",
        target[0]
    );
}

#[test]
fn releasing_a_reordered_button_keeps_the_preview_positions() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
    let mut window = runtime(state);
    window.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut window);
    let from = center(&window, "toolbar-back");
    let [x, y] = center(&window, "toolbar-reload");
    hover_drag(&mut window, from, [x + 8.0, y]);
    settle(&mut window);
    let slot = window.presented("toolbar-drop-box").unwrap().0;
    window.pointer_up(x + 8.0, y);
    window.frame(0.016);
    assert_eq!(window.presented("toolbar-back").unwrap().0, slot);
    assert_eq!(center(&window, "toolbar-forward"), from);
}

#[test]
fn collapsing_the_sidebar_while_customizing_keeps_the_row_being_edited() {
    let mut state = AppState::new(Some("one.example"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
    let mut window = runtime(state);
    window.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut window);
    window.update(crate::ui::toggle_sidebar);
    settle(&mut window);
    assert!(window.state.collapsed_bar());
    let from = center(&window, "toolbar-tile-history");
    let [x, y] = center(&window, "toolbar-menu");
    drag(&mut window, from, [x + 8.0, y]);
    assert_eq!(
        window.state.toolbar().end.last(),
        Some(&ToolbarItem::History)
    );
    assert!(rect(&window, "toolbar-history").is_some());
}

#[test]
fn a_collapsed_toolbar_rejects_a_spacer_that_would_overflow_the_sidebar() {
    use ToolbarItem::*;
    let mut state = AppState::new(Some("one.example"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
    state.sidebar.width = crate::ui::theme::SIDEBAR_MAX_WIDTH;
    state.settings.toolbar = Toolbar {
        start: vec![SidebarToggle],
        end: vec![
            Spacer, History, Settings, Back, Forward, Reload, NewTab, Bookmarks, Menu,
        ],
    };
    let mut window = runtime(state);
    window.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut window);
    window.update(crate::ui::toggle_sidebar);
    settle(&mut window);
    let before = window.state.toolbar().clone();
    let from = center(&window, "toolbar-tile-spacer");
    let [x, y] = center(&window, "toolbar-history");
    hover_drag(&mut window, from, [x + 8.0, y]);
    assert!(rect(&window, "toolbar-drop-box").is_none());
    window.pointer_up(x + 8.0, y);
    settle(&mut window);
    assert_eq!(window.state.toolbar(), &before);
}

#[test]
fn a_rejected_drop_clears_the_preview_without_changing_the_toolbar() {
    let mut window = runtime(AppState::new(Some("one.example")));
    window.update(|state, tx| {
        state.settings.toolbar = crowded();
        state.settings.toolbar.start.clear();
        state.open_toolbar_customize(tx);
    });
    window.frame(1.0);
    let tile = center(&window, "toolbar-tile-spacer");
    let empty = center(&window, "toolbar-start-slot");
    let [x, y] = center(&window, "toolbar-settings");
    hover_drag(&mut window, tile, empty);
    assert!(rect(&window, "toolbar-drop-box").is_some());
    window.pointer_move(x, y);
    window.frame(1.0);
    assert!(rect(&window, "toolbar-drop-box").is_none());
    window.pointer_up(x, y);
    window.frame(1.0);
    assert!(window.state.toolbar().start.is_empty());
    assert_eq!(window.state.toolbar().end, crowded().end);
}

#[test]
fn cancelling_a_center_drop_leaves_the_spacer_intact() {
    use ToolbarItem::*;
    let mut window = runtime(AppState::new(Some("one.example")));
    window.update(|state, tx| {
        state.settings.toolbar.end = vec![Downloads, Spacer, Settings];
        state.open_toolbar_customize(tx);
    });
    window.frame(1.0);
    let before = window.state.toolbar().clone();
    let tile = center(&window, "toolbar-tile-history");
    let gap = center(&window, "toolbar-spacer-end-1");
    hover_drag(&mut window, tile, gap);
    let row = center(&window, "toolbar-end");
    assert_eq!(center(&window, "toolbar-drop-box"), row);
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Default::default(),
    });
    window.frame(1.0);
    assert!(rect(&window, "toolbar-drop-box").is_none());
    assert_eq!(window.state.toolbar(), &before);
}

#[cfg(elaris_ui = "macos")]
#[test]
fn toolbar_glass_scales_with_the_pressed_address() {
    let mut state = AppState::new(Some("one.example"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
    state.settings.glass_enabled = false;
    let mut window = runtime(state);
    window.set_system_reduced_transparency(false);
    window.frame(1.0);
    let key = "toolbar-address-bar";
    let width = window.capture_subtree_pixels(key).unwrap().size().0;
    let [x, y] = center(&window, "omnibox-launcher");
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    for _ in 0..30 {
        window.frame(1.0 / 120.0);
    }
    let pressed = window.capture_subtree_pixels(key).unwrap().size().0;
    assert!((pressed as f32 - width as f32 * crate::ui::theme::PRESS_SCALE).abs() < 2.0);
}

#[cfg(elaris_ui = "macos")]
#[test]
fn idle_toolbar_address_respects_glass_and_reduced_transparency() {
    for (glass, reduced) in [(true, false), (false, false), (true, true)] {
        let mut state = AppState::new(Some("one.example"));
        state.set_address_bar(elaris_core::settings::AddressBarPosition::Toolbar);
        state.settings.glass_enabled = glass;
        let mut window = runtime(state);
        window.set_system_reduced_transparency(reduced);
        window.frame(2.0);
        let field = rect(&window, "toolbar-address-bar").unwrap();
        let has_glass = window.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == field
        });
        assert_eq!(has_glass, glass && !reduced);
    }
}

#[test]
fn the_sidebar_shows_each_area_in_the_order_the_settings_keep() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    let x = |runtime: &Runtime<AppState>, key| rect(runtime, key).map(|r| r[0]);
    assert!(x(&runtime, "back").unwrap() < x(&runtime, "reload").unwrap());
    // The end area is the sidebar's bottom row.
    let back = rect(&runtime, "back").unwrap();
    let menu = rect(&runtime, "toolbar-menu").unwrap();
    assert!(menu[1] > back[1] + 100.0);
    assert!(rect(&runtime, "sidebar-settings").is_none());

    runtime.update(|state, _| {
        state.settings.toolbar = Toolbar {
            start: vec![ToolbarItem::Reload, ToolbarItem::Back],
            end: vec![ToolbarItem::Settings, ToolbarItem::History],
        }
    });
    runtime.frame(2.0);
    assert!(x(&runtime, "forward").is_none());
    assert!(x(&runtime, "downloads-button").is_none());
    assert!(x(&runtime, "reload").unwrap() < x(&runtime, "back").unwrap());
    assert!(x(&runtime, "sidebar-settings").unwrap() < x(&runtime, "toolbar-history").unwrap());
}

#[test]
fn each_sidebar_row_spaces_its_buttons_and_takes_the_sidebar_toggle() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    let rect = |runtime: &Runtime<AppState>, key| {
        rect(runtime, key).unwrap_or_else(|| panic!("{key} is drawn"))
    };
    // By default the toggle leads the top row and a spacer pushes navigation to the far end.
    let toggle = rect(&runtime, "toggle-sidebar");
    let back = rect(&runtime, "back");
    assert_eq!(toggle[1], back[1]);
    assert!(back[0] - toggle[0] > 100.0);

    runtime.update(|state, _| {
        state.settings.toolbar = Toolbar {
            start: vec![ToolbarItem::Back, ToolbarItem::Forward],
            end: vec![
                ToolbarItem::Settings,
                ToolbarItem::Spacer,
                ToolbarItem::History,
                ToolbarItem::SidebarToggle,
            ],
        }
    });
    runtime.frame(2.0);
    // The toggle moved to the bottom row's far end, past the spacer.
    let settings = rect(&runtime, "sidebar-settings");
    let toggle = rect(&runtime, "toggle-sidebar");
    assert_eq!(toggle[1], settings[1]);
    assert!(rect(&runtime, "toolbar-history")[0] - settings[0] > 100.0);
    assert!(toggle[0] > rect(&runtime, "toolbar-history")[0]);

    // Hidden, the sidebar still leaves its toggle atop the window, beside Back.
    runtime.update(crate::ui::toggle_sidebar);
    runtime.frame(3.0);
    runtime.frame(4.0);
    assert!(runtime.state.sidebar.collapsed);
    let top = rect(&runtime, "back")[1];
    assert!(runtime.elements().into_iter().any(|element| {
        element.key.as_deref() == Some("toggle-sidebar") && element.rect[1] == top
    }));
}

#[test]
fn sidebar_content_fills_an_empty_top_row_on_linux_unless_a_spacer_keeps_it() {
    use crate::ui::theme::{HEADER_HEIGHT, SIDEBAR_PAGE_PADDING};
    use elaris_core::settings::{AddressBarPosition, SidebarSide};

    let empty_top = if cfg!(elaris_ui = "linux") {
        SIDEBAR_PAGE_PADDING
    } else {
        HEADER_HEIGHT
    };
    for position in [
        AddressBarPosition::Sidebar,
        AddressBarPosition::CompactToolbar,
    ] {
        for side in [SidebarSide::Left, SidebarSide::Right] {
            let mut state = AppState::new(Some("one.example"));
            state.settings.address_bar = position;
            state.settings.sidebar_side = side;
            state.settings.toolbar.start = vec![ToolbarItem::SidebarToggle];
            let mut window = runtime(state);
            let top = |window: &Runtime<AppState>| rect(window, "sidebar-body").unwrap()[1];
            assert_eq!(top(&window), HEADER_HEIGHT, "{position:?} {side:?}");

            window.update(|state, _| state.settings.toolbar.start.clear());
            window.frame(2.0);
            window.frame(3.0);
            // An empty right sidebar still needs to clear the Win32 caption buttons.
            let top_without_buttons = if cfg!(target_os = "windows") && side == SidebarSide::Right {
                HEADER_HEIGHT
            } else {
                empty_top
            };
            assert_eq!(top(&window), top_without_buttons, "{position:?} {side:?}");

            // Customizing brings the row back to drop buttons into.
            window.update(|state, tx| state.open_toolbar_customize(tx));
            window.frame(4.0);
            window.frame(5.0);
            assert_eq!(top(&window), HEADER_HEIGHT, "{position:?} {side:?}");

            // A spacer alone keeps the row, so leaving Customize Toolbar moves nothing.
            window.update(|state, tx| {
                state.settings.toolbar.start = vec![ToolbarItem::Spacer];
                state.close_toolbar_customize(tx);
            });
            for _ in 0..30 {
                window.frame(1.0 / 60.0);
                assert_eq!(top(&window), HEADER_HEIGHT, "{position:?} {side:?}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_address_bar_follows_the_windows_corner_only_when_it_sits_in_it() {
    use crate::platform::linux::appearance::{Backdrop, Compositor, WindowLook};
    use elaris_core::settings::{AddressBarPosition, SidebarSide};
    type Setup<'a> = &'a dyn Fn(&mut Runtime<AppState>);

    // How much of each corner is cut away: top left, top right, bottom right, bottom left.
    let measure = |window: &mut Runtime<AppState>| {
        let bar = window.capture_subtree_pixels("omnibox-launcher").unwrap();
        let (width, height) = bar.size();
        let alpha = |x: u32, y: u32| f32::from(bar.rgba()[((y * width + x) * 4 + 3) as usize]);
        let solid = alpha(width / 2, 2);
        let cut = |right: bool, bottom: bool| {
            (0..18)
                .flat_map(|x| (0..18).map(move |y| (x, y)))
                .map(|(x, y)| {
                    let x = if right { width - 1 - x } else { x };
                    let y = if bottom { height - 1 - y } else { y };
                    (1.0 - alpha(x, y) / solid).max(0.0)
                })
                .sum::<f32>()
        };
        [
            cut(false, false),
            cut(true, false),
            cut(true, true),
            cut(false, true),
        ]
    };
    let look = |corner_radius| WindowLook {
        backdrop: Backdrop::Unasked,
        corner_radius,
    };
    let cuts = |radius: Option<f32>, setup: Setup| {
        let mut state = AppState::new(Some("one.example"));
        state.settings.address_bar = AddressBarPosition::Sidebar;
        state.settings.toolbar.start.clear();
        state.compositor = Compositor::subscribe(tokio::sync::watch::channel(look(radius)).1);
        let mut window = runtime(state);
        setup(&mut window);
        window.frame(2.0);
        window.frame(3.0);
        measure(&mut window)
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1.0;
    let docked = |_: &mut Runtime<AppState>| {};
    let on_right = |window: &mut Runtime<AppState>| {
        window.update(|state, _| state.settings.sidebar_side = SidebarSide::Right);
    };

    let plain = cuts(None, &docked);
    assert!(plain.iter().all(|&cut| near(cut, plain[0])), "{plain:?}");

    let left = cuts(Some(20.0), &docked);
    assert!(left[0] > 2.0 * plain[0], "{left:?}");
    assert!((1..4).all(|at| near(left[at], plain[at])), "{left:?}");
    let right = cuts(Some(20.0), &on_right);
    assert!(near(right[1], left[0]), "{right:?}");
    assert!([0, 2, 3].iter().all(|&at| near(right[at], plain[at])));

    // The compositor's own radius decides how round it is, and never makes it sharper.
    assert!(cuts(Some(17.0), &docked)[0] < left[0] - 5.0);
    for square in [0.0, 10.0] {
        assert!(near(cuts(Some(square), &docked)[0], plain[0]), "{square}");
    }

    // An open window follows the setting as it changes, with the backdrop left as it was.
    let mut state = AppState::new(Some("one.example"));
    state.settings.address_bar = AddressBarPosition::Sidebar;
    state.settings.toolbar.start.clear();
    let (desktop, changes) = tokio::sync::watch::channel(look(Some(20.0)));
    state.compositor = Compositor::subscribe(changes);
    let mut window = runtime(state);
    window.poll = Some(crate::app::poll);
    for (at, radius) in [17.0, 20.0, 0.0].into_iter().enumerate() {
        desktop.send(look(Some(radius))).unwrap();
        window.frame(2.0 + 2.0 * at as f64);
        window.frame(3.0 + 2.0 * at as f64);
        let expected = cuts(Some(radius), &docked)[0];
        let cut = measure(&mut window)[0];
        assert!(near(cut, expected), "live {radius}: {cut} for {expected}");
    }

    let loading = cuts(Some(20.0), &|window| {
        window.update(|state, _| {
            let tab = state.browser.active_tab().unwrap().id();
            let tab = state.browser.tab_mut(tab).unwrap();
            tab.load_progress.value = 0.9;
        });
    });
    assert!(near(loading[0], left[0]), "loading: {loading:?}");

    let elsewhere: [(&str, Setup); 4] = [
        ("maximized", &|window| window.set_maximized(true)),
        ("full screen", &|window| window.set_full_screen(true)),
        ("a button above", &|window| {
            window.update(|state, _| state.settings.toolbar.start = vec![ToolbarItem::Back]);
        }),
        ("a spacer above", &|window| {
            window.update(|state, _| state.settings.toolbar.start = vec![ToolbarItem::Spacer]);
        }),
    ];
    for (name, setup) in elsewhere {
        let cuts = cuts(Some(20.0), setup);
        assert!(near(cuts[0], plain[0]), "{name}: {cuts:?}");
    }
}

#[cfg(elaris_ui = "linux")]
#[test]
fn window_controls_stay_clear_of_sidebar_content_in_the_top_row() {
    use elaris_core::settings::SidebarSide;

    for (side, start) in [
        (SidebarSide::Left, vec![]),
        (SidebarSide::Right, vec![]),
        (SidebarSide::Left, vec![ToolbarItem::Spacer]),
        (SidebarSide::Right, vec![ToolbarItem::Spacer]),
    ] {
        let mut state = AppState::new(Some("one.example"));
        state.titlebar = crate::app::LinuxTitlebar::hover_for_tests();
        state.settings.address_bar = elaris_core::settings::AddressBarPosition::Sidebar;
        state.settings.sidebar_side = side;
        state.settings.toolbar.start = start;
        let mut window = runtime(state);
        let control = if cfg!(target_os = "windows") {
            "windows-caption-space"
        } else {
            "close-window"
        };
        assert!(rect(&window, control).is_none());
        window.update(|state, tx| {
            state.titlebar.set_top_hovered(true);
            tx.instant();
        });
        window.frame(2.0);
        window.frame(3.0);
        let sidebar = rect(&window, "sidebar").unwrap();
        let close = rect(&window, control).expect("the revealed controls");
        if cfg!(target_os = "windows") {
            assert_eq!(close[2], 138.0);
            let field = rect(&window, "omnibox-launcher").unwrap();
            assert!(
                field[1] >= close[1] + close[3] || field[0] + field[2] <= close[0],
                "{field:?} {close:?}"
            );
        } else {
            assert!(
                close[0] >= sidebar[0] + sidebar[2] || close[0] + close[2] <= sidebar[0],
                "{side:?}: {close:?} over {sidebar:?}"
            );
        }

        let [x, y] = center(&window, "omnibox-launcher");
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        window.frame(4.0);
        assert!(window.state.omnibox.open, "{side:?}");
    }
}

#[test]
fn two_spacers_center_the_buttons_between_them() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    runtime.update(|state, _| {
        state.settings.toolbar.end = vec![
            ToolbarItem::Settings,
            ToolbarItem::Spacer,
            ToolbarItem::History,
            ToolbarItem::Spacer,
            ToolbarItem::Downloads,
        ];
    });
    runtime.frame(2.0);
    let [row, _] = center(&runtime, "toolbar-end");
    let [history, _] = center(&runtime, "toolbar-history");
    assert!((history - row).abs() < 0.5, "{history} centers in {row}");
}

#[test]
fn dropping_on_the_middle_of_a_spacer_centers_a_button() {
    use ToolbarItem::*;
    let mut window = runtime(AppState::new(Some("one.example")));
    window.update(|state, tx| {
        state.settings.toolbar.end = vec![Downloads, Bookmarks, Spacer, Settings];
        state.open_toolbar_customize(tx);
    });
    window.frame(1.0);
    let tile = center(&window, "toolbar-tile-history");
    let gap = center(&window, "toolbar-spacer-end-2");
    drag(&mut window, tile, gap);
    assert_eq!(
        window.state.settings.toolbar.end,
        [Downloads, Bookmarks, Spacer, History, Spacer, Settings]
    );
    window.update(|state, tx| state.close_toolbar_customize(tx));
    window.frame(1.0);
    let row = center(&window, "toolbar-end")[0];
    let button = center(&window, "toolbar-history")[0];
    assert!((row - button).abs() < 0.5, "{row} != {button}");
}

#[test]
fn a_fast_drag_to_the_middle_of_a_spacer_previews_the_centre_it_lands_in() {
    use ToolbarItem::*;
    let mut window = runtime(AppState::new(Some("one.example")));
    window.update(|state, tx| {
        state.settings.toolbar.end = vec![Downloads, Bookmarks, Spacer, Settings];
        state.open_toolbar_customize(tx);
    });
    settle(&mut window);
    let tile = center(&window, "toolbar-tile-history");
    let [x, y] = center(&window, "toolbar-spacer-end-2");
    let row = center(&window, "toolbar-end")[0];
    // One move starts the drag and reaches the spacer, with no frame between.
    window.pointer_move(tile[0], tile[1]);
    window.pointer_down(tile[0], tile[1]);
    window.pointer_move(x, y);
    settle(&mut window);
    let slot = rect(&window, "toolbar-drop-box").expect("the spacer takes History");
    let middle = slot[0] + slot[2] / 2.0;
    assert!((middle - row).abs() < 0.5, "{middle} centers in {row}");
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(
        window.state.toolbar().end,
        [Downloads, Bookmarks, Spacer, History, Spacer, Settings]
    );
    assert_eq!(rect(&window, "toolbar-history"), Some(slot));
}

#[test]
fn a_customized_spacer_fills_the_gap_it_makes() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    runtime.update(|state, tx| {
        state.settings.toolbar.end = vec![
            ToolbarItem::Downloads,
            ToolbarItem::Spacer,
            ToolbarItem::Settings,
        ];
        state.open_toolbar_customize(tx);
    });
    runtime.frame(1.0);
    let [downloads, _, size, _] = rect(&runtime, "toolbar-downloads").unwrap();
    let [spacer, _, width, _] = rect(&runtime, "toolbar-spacer-end-1").unwrap();
    let [settings, ..] = rect(&runtime, "toolbar-settings").unwrap();
    assert!((spacer - (downloads + size + crate::ui::theme::NAV_GAP)).abs() < 0.5);
    assert!((spacer + width + crate::ui::theme::NAV_GAP - settings).abs() < 0.5);
}

#[test]
fn a_sidebar_row_takes_spacers_while_it_has_room() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    let buttons = [
        ToolbarItem::Settings,
        ToolbarItem::History,
        ToolbarItem::Downloads,
        ToolbarItem::Bookmarks,
        ToolbarItem::NewTab,
        ToolbarItem::Reload,
    ];
    runtime.update(|state, tx| {
        state.settings.toolbar = Toolbar {
            start: Vec::new(),
            end: buttons.to_vec(),
        };
        state.open_toolbar_customize(tx);
    });
    runtime.frame(1.0);
    let fits = |runtime: &Runtime<AppState>| {
        let [x, _, w, _] = rect(runtime, "toolbar-end").unwrap();
        let [last, _, size, _] = rect(runtime, "toolbar-reload").unwrap();
        last + size <= x + w + 0.5
    };

    // A spacer onto the left half of each button after the first.
    for item in &buttons[1..] {
        let tile = center(&runtime, "toolbar-tile-spacer");
        let [x, y, _, h] = rect(&runtime, &format!("toolbar-{}", item.config_key())).unwrap();
        drag(&mut runtime, tile, [x + 2.0, y + h / 2.0]);
    }
    let spacers = runtime
        .state
        .settings
        .toolbar
        .area(ToolbarArea::End)
        .iter()
        .filter(|&&item| item == ToolbarItem::Spacer)
        .count();
    assert!(
        (1..buttons.len() - 1).contains(&spacers),
        "{spacers} spacers"
    );
    assert!(fits(&runtime));

    // Nor can the sidebar narrow past the room its row needs.
    let [edge, _] = center(&runtime, "sidebar-resize");
    runtime.pointer_move(edge, 300.0);
    runtime.pointer_down(edge, 300.0);
    runtime.pointer_move(edge - 20.0, 300.0);
    runtime.frame(3.0);
    runtime.pointer_move(edge - 150.0, 300.0);
    runtime.frame(3.1);
    runtime.pointer_up(edge - 150.0, 300.0);
    for frame in 0..60 {
        runtime.frame(3.2 + f64::from(frame) * 0.05);
        runtime.update_if(crate::ui::settle_sidebar);
    }
    assert!(runtime.state.sidebar.width < crate::ui::theme::SIDEBAR_WIDTH);
    assert!(fits(&runtime));
}

#[test]
fn customize_toolbar_drags_buttons_on_and_off_the_toolbar() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.frame(1.0);
    assert!(rect(&runtime, "toolbar-workbench").is_some());

    // Onto the left half of Back: History goes in before it.
    let tile = center(&runtime, "toolbar-tile-history");
    let [x, y, _, h] = rect(&runtime, "toolbar-back").unwrap();
    drag(&mut runtime, tile, [x + 2.0, y + h / 2.0]);
    assert_eq!(
        runtime.state.settings.toolbar.area(ToolbarArea::Start),
        [
            ToolbarItem::SidebarToggle,
            ToolbarItem::Spacer,
            ToolbarItem::History,
            ToolbarItem::Back,
            ToolbarItem::Forward,
            ToolbarItem::Reload
        ]
    );

    // Back onto the workbench takes it off.
    let button = center(&runtime, "toolbar-history");
    let tile = center(&runtime, "toolbar-tile-new_tab");
    drag(&mut runtime, button, tile);
    assert!(
        !runtime
            .state
            .settings
            .toolbar
            .contains(ToolbarItem::History)
    );

    runtime.update(|state, tx| state.close_toolbar_customize(tx));
    runtime.frame(3.0);
    assert!(rect(&runtime, "toolbar-workbench").is_none());
    assert!(rect(&runtime, "toolbar-history").is_none());
}

#[test]
fn the_drag_ghost_sticks_to_the_pointer() {
    let mut runtime = runtime(AppState::new(Some("one.example")));
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.frame(1.0);

    let [x, y] = center(&runtime, "toolbar-tile-history");
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_move(x + 20.0, y + 20.0);
    runtime.frame(1.1);
    // One frame after a long jump, the ghost is already under the pointer.
    runtime.pointer_move(x - 300.0, y - 200.0);
    runtime.frame(1.116);
    let [gx, gy] = center(&runtime, "toolbar-drag-ghost");
    assert!((gx - (x - 300.0)).abs() < 1.0 && (gy - (y - 200.0)).abs() < 1.0);
    runtime.pointer_up(x - 300.0, y - 200.0);
}

/// Every button but the sidebar toggle in the bottom row, too many for the narrowest sidebar.
fn crowded() -> Toolbar {
    Toolbar {
        start: vec![ToolbarItem::SidebarToggle],
        end: vec![
            ToolbarItem::Back,
            ToolbarItem::Forward,
            ToolbarItem::Reload,
            ToolbarItem::NewTab,
            ToolbarItem::Downloads,
            ToolbarItem::Bookmarks,
            ToolbarItem::History,
            ToolbarItem::Settings,
        ],
    }
}

#[test]
fn customizing_shows_a_hidden_sidebar_without_remembering_it() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    state.settings.sidebar_collapsed = true;
    let mut runtime = runtime(state);
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    assert!(!runtime.state.sidebar.collapsed);
    assert!(runtime.state.settings.sidebar_collapsed);
    // Opening it again keeps what it has to put back.
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.update(|state, tx| state.close_toolbar_customize(tx));
    assert!(runtime.state.sidebar.collapsed);
    assert!(runtime.state.settings.sidebar_collapsed);

    // The user's own toggle while customizing is remembered and stays.
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.update(crate::ui::toggle_sidebar);
    runtime.update(crate::ui::toggle_sidebar);
    runtime.update(|state, tx| state.close_toolbar_customize(tx));
    assert!(!runtime.state.sidebar.collapsed);
    assert!(!runtime.state.settings.sidebar_collapsed);
}

#[test]
fn a_narrow_sidebar_widens_for_its_buttons() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.sidebar_width = Some(crate::ui::theme::SIDEBAR_MIN_WIDTH as u16);
    state.sidebar = crate::ui::SidebarState::remembered(&state.settings);
    let narrow = state.sidebar.width;
    let mut runtime = runtime(state);
    // The default buttons fit, so the width stays.
    assert!(!runtime.update_if(crate::ui::widen_sidebar));
    assert_eq!(runtime.state.sidebar.width, narrow);

    runtime.update(|state, _| state.settings.toolbar = crowded());
    runtime.frame(2.0);
    assert!(runtime.update_if(crate::ui::widen_sidebar));
    runtime.frame(3.0);
    let [x, _, w, _] = rect(&runtime, "toolbar-end").unwrap();
    let [last, _, size, _] = rect(&runtime, "sidebar-settings").unwrap();
    assert!(last + size <= x + w + 0.5);
    assert!(!runtime.update_if(crate::ui::widen_sidebar));
    assert_eq!(
        runtime.state.settings.sidebar_width,
        Some(narrow as u16),
        "the chosen width is kept for a toolbar it fits"
    );
}

fn pin_extensions(state: &mut AppState, count: usize) {
    for index in 0..count {
        let id = format!("extension-{index}");
        state.settings.pinned_extensions.set_pinned(&id, &id, true);
    }
}

#[test]
fn the_sidebar_widens_for_every_pinned_extension_it_shows() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.toolbar = Toolbar {
        start: vec![ToolbarItem::SidebarToggle],
        end: vec![
            ToolbarItem::NewTab,
            ToolbarItem::Extensions,
            ToolbarItem::Settings,
        ],
    };
    pin_extensions(&mut state, 8);
    state.settings.sidebar_width = Some(crate::ui::theme::SIDEBAR_MIN_WIDTH as u16);
    state.sidebar = crate::ui::SidebarState::remembered(&state.settings);
    let home = state.browser.active_tab().unwrap().id();
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    let other = state
        .browser
        .open_tab_as("https://work.example/", work)
        .unwrap();
    state.browser.activate_tab(other);
    let mut runtime = runtime(state);
    // A page of another profile shows no pins, so they hold no width.
    assert!(!runtime.update_if(crate::ui::widen_sidebar));

    runtime.update(|state, _| state.browser.activate_tab(home));
    runtime.frame(2.0);
    assert!(runtime.update_if(crate::ui::widen_sidebar));
    runtime.frame(3.0);
    runtime.frame(4.0);
    let [x, _, w, _] = rect(&runtime, "toolbar-end").unwrap();
    for index in 0..8 {
        let key = format!("toolbar-pinned-extension-extension-{index}");
        assert!(rect(&runtime, &key).is_some(), "{key} is drawn");
    }
    let [last, _, size, _] = rect(&runtime, "sidebar-settings").unwrap();
    assert!(last + size <= x + w + 0.5, "{last} + {size} > {x} + {w}");
}

/// While customizing, the pinned extensions share one button, so the row looks emptier than it is.
#[test]
fn a_button_is_refused_where_the_pinned_extensions_leave_no_room() {
    for (pins, taken) in [(0, true), (14, false)] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.toolbar = Toolbar {
            start: vec![ToolbarItem::SidebarToggle],
            end: vec![ToolbarItem::Extensions, ToolbarItem::Settings],
        };
        pin_extensions(&mut state, pins);
        let mut runtime = runtime(state);
        runtime.update(|state, tx| state.open_toolbar_customize(tx));
        runtime.frame(1.0);
        let tile = center(&runtime, "toolbar-tile-history");
        let [x, y, _, h] = rect(&runtime, "toolbar-settings").unwrap();
        drag(&mut runtime, tile, [x + 2.0, y + h / 2.0]);
        let toolbar = &runtime.state.settings.toolbar;
        assert_eq!(toolbar.contains(ToolbarItem::History), taken);
    }
}

/// Two spacers centre what is between them, so the shorter end holds as much room as the pins.
#[test]
fn the_sidebar_widens_for_a_button_centred_beside_pinned_extensions() {
    use ToolbarItem::*;
    let mut state = AppState::new(Some("one.example"));
    state.settings.toolbar = Toolbar {
        start: vec![SidebarToggle],
        end: vec![Extensions, Spacer, History, Spacer, Settings],
    };
    pin_extensions(&mut state, 4);
    state.settings.sidebar_width = Some(crate::ui::theme::SIDEBAR_MIN_WIDTH as u16);
    state.sidebar = crate::ui::SidebarState::remembered(&state.settings);
    let mut runtime = runtime(state);
    assert!(runtime.update_if(crate::ui::widen_sidebar));
    runtime.frame(3.0);
    runtime.frame(4.0);

    let [row, _, width, _] = rect(&runtime, "toolbar-end").unwrap();
    let mut edge = row;
    let pins = (0..4).map(|index| format!("toolbar-pinned-extension-extension-{index}"));
    for key in pins.chain(["toolbar-history", "sidebar-settings"].map(String::from)) {
        let [x, _, w, _] = rect(&runtime, &key).unwrap_or_else(|| panic!("{key} is drawn"));
        assert!(x >= edge - 0.5, "{key} at {x} overlaps what ends at {edge}");
        edge = x + w;
    }
    assert!(edge <= row + width + 0.5, "{edge} > {row} + {width}");
    let [history, _] = center(&runtime, "toolbar-history");
    assert!((history - (row + width / 2.0)).abs() < 0.5);
}

/// A second spacer balances the row's ends, which can take more room than the spacer itself.
#[test]
fn a_spacer_is_refused_where_balancing_pinned_extensions_leaves_no_room() {
    use ToolbarItem::*;
    for (pins, taken) in [(4, true), (6, false)] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.toolbar = Toolbar {
            start: vec![SidebarToggle],
            end: vec![Extensions, Spacer, History, Settings],
        };
        pin_extensions(&mut state, pins);
        let mut runtime = runtime(state);
        runtime.update(|state, tx| state.open_toolbar_customize(tx));
        runtime.frame(1.0);
        let tile = center(&runtime, "toolbar-tile-spacer");
        let [x, y, _, h] = rect(&runtime, "toolbar-settings").unwrap();
        drag(&mut runtime, tile, [x + 2.0, y + h / 2.0]);
        let end = &runtime.state.settings.toolbar.end;
        let spacers = end.iter().filter(|&&item| item == Spacer).count();
        assert_eq!(spacers == 2, taken, "{pins} pins: {end:?}");
    }
}

/// The pins even out the row's ends, so its centred width hides how much they add.
#[test]
fn extensions_are_refused_where_a_lopsided_row_has_no_room_for_their_pins() {
    use ToolbarItem::*;
    for (pins, taken) in [(2, true), (5, false)] {
        let row = [
            SidebarToggle,
            Back,
            Forward,
            Reload,
            NewTab,
            Bookmarks,
            Spacer,
            History,
            Spacer,
            Menu,
        ];
        let mut window = customizing_with_room(
            Toolbar {
                start: vec![Settings],
                end: row.to_vec(),
            },
            ToolbarArea::End,
            340.0,
        );
        window.update(|state, _| pin_extensions(state, pins));
        settle(&mut window);
        let tile = center(&window, "toolbar-tile-extensions");
        let [x, y, _, h] = rect(&window, "toolbar-menu").unwrap();
        let to = [x + 2.0, y + h / 2.0];
        hover_drag(&mut window, tile, to);
        settle(&mut window);
        let previewed = rect(&window, "toolbar-drop-box").is_some();
        assert_eq!(previewed, taken, "{pins} pins");
        window.pointer_up(to[0], to[1]);
        settle(&mut window);
        let mut expected = row.to_vec();
        if taken {
            expected.insert(9, Extensions);
        }
        assert_eq!(window.state.toolbar().end, expected, "{pins} pins");

        window.update(|state, tx| state.close_toolbar_customize(tx));
        settle(&mut window);
        window.update_if(crate::ui::widen_sidebar);
        settle(&mut window);
        let pinned = (0..if taken { pins } else { 0 })
            .map(|index| format!("toolbar-pinned-extension-extension-{index}"));
        let keys: Vec<_> = [
            "toggle-sidebar",
            "back",
            "forward",
            "reload",
            "toolbar-new-tab",
            "bookmarks-button",
            "toolbar-history",
        ]
        .map(String::from)
        .into_iter()
        .chain(pinned)
        .chain(["toolbar-menu".into()])
        .collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        assert_in_end_row(&window, &keys);
    }
}

#[test]
fn a_hidden_downloads_button_does_not_hold_the_sidebar_width() {
    let min_width = |hide| {
        let mut state = AppState::new(Some("one.example"));
        state.settings.toolbar = crowded();
        state.settings.hide_idle_downloads_button = hide;
        let mut runtime = runtime(state);
        runtime.update_if(crate::ui::widen_sidebar);
        runtime.frame(2.0);
        crate::ui::toolbar::sidebar_min_width(&runtime.state)
    };
    assert!(min_width(true) < min_width(false));
}

#[test]
fn customizing_keeps_a_row_of_spacers_in_the_widest_sidebar() {
    use ToolbarItem::*;
    let mut state = AppState::new(Some("one.example"));
    state.settings.toolbar = Toolbar {
        start: vec![SidebarToggle],
        end: vec![
            Back, Spacer, Forward, Spacer, Reload, Spacer, NewTab, Spacer, Downloads, Spacer,
            History, Spacer, Settings,
        ],
    };
    let mut runtime = runtime(state);
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.frame(2.0);
    runtime.update_if(crate::ui::widen_sidebar);
    runtime.frame(3.0);
    runtime.frame(4.0);
    let [x, _, w, _] = rect(&runtime, "toolbar-end").unwrap();
    let [last, _, size, _] = rect(&runtime, "toolbar-settings").unwrap();
    assert!(last + size <= x + w + 0.5, "{last} + {size} > {x} + {w}");
}

#[test]
fn a_top_row_outside_the_sidebar_does_not_hold_its_width() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.address_bar = elaris_core::settings::AddressBarPosition::Toolbar;
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    let toolbar = crowded();
    state.settings.toolbar = Toolbar {
        start: toolbar.end,
        end: toolbar.start,
    };
    let mut runtime = runtime(state);
    runtime.update_if(crate::ui::widen_sidebar);
    let min = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    assert!(crate::ui::toolbar::sidebar_min_width(&runtime.state) > min);
    runtime.update(|state, _| state.set_sidebar_side(elaris_core::settings::SidebarSide::Right));
    runtime.frame(2.0);
    runtime.frame(3.0);
    assert_eq!(crate::ui::toolbar::sidebar_min_width(&runtime.state), min);

    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    settle(&mut runtime);
    runtime.update(crate::ui::toggle_sidebar);
    settle(&mut runtime);
    let tile = center(&runtime, "toolbar-tile-spacer");
    let [x, y] = center(&runtime, "toolbar-back");
    hover_drag(&mut runtime, tile, [x + 8.0, y]);
    assert!(rect(&runtime, "toolbar-drop-box").is_some());
    runtime.pointer_up(x + 8.0, y);
    settle(&mut runtime);
    assert_eq!(runtime.state.toolbar().start[1], ToolbarItem::Spacer);
}

#[test]
fn the_floating_sidebar_keeps_a_toggle_the_toolbar_lacks() {
    for end in [ToolbarItem::Settings, ToolbarItem::SidebarToggle] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.collapsed_toolbar = false;
        state.sidebar.collapsed = true;
        state.settings.toolbar = Toolbar {
            start: vec![ToolbarItem::Back],
            end: vec![end],
        };
        let mut runtime = runtime(state);
        runtime.pointer_move(2.0, 320.0);
        runtime.frame(1.0);
        runtime.frame(1.0);
        let [x, y, w, h] = rect(&runtime, "sidebar-peek").expect("the sidebar floats in");
        let shown = runtime
            .elements()
            .into_iter()
            .filter(|element| element.key.as_deref() == Some("toggle-sidebar"))
            .filter(|element| {
                let [left, top, ..] = element.rect;
                (x..x + w).contains(&left) && (y..y + h).contains(&top)
            })
            .count();
        assert_eq!(shown, 1, "with {end:?} in the bottom row");
    }
}

#[test]
fn a_short_window_scrolls_to_every_workbench_button() {
    let mut runtime = Runtime::new(
        AppState::new(Some("one.example")),
        crate::ui::view,
        crate::ui::theme::WINDOW_MIN_SIZE,
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(|state, tx| state.open_toolbar_customize(tx));
    runtime.frame(1.0);
    let height = crate::ui::theme::WINDOW_MIN_SIZE.1;
    let bottom = |runtime: &Runtime<AppState>| {
        let [_, y, _, h] = rect(runtime, "toolbar-tile-spacer").unwrap();
        y + h
    };
    assert!(bottom(&runtime) > height);
    let [x, y] = center(&runtime, "toolbar-tile-back");
    runtime.pointer_move(x, y);
    runtime.wheel(x, y, -2000.0);
    runtime.frame(1.0);
    runtime.frame(1.0);
    assert!(bottom(&runtime) <= height);

    let tile = center(&runtime, "toolbar-tile-spacer");
    let [x, y, _, h] = rect(&runtime, "toolbar-forward").unwrap();
    drag(&mut runtime, tile, [x + 2.0, y + h / 2.0]);
    assert_eq!(
        runtime.state.settings.toolbar.start[2..5],
        [ToolbarItem::Back, ToolbarItem::Spacer, ToolbarItem::Forward]
    );
}

#[test]
fn a_row_with_more_spacers_than_room_keeps_every_button_in_view() {
    use ToolbarItem::*;
    let mut state = AppState::new(Some("one.example"));
    state.settings.toolbar = Toolbar {
        start: Vec::new(),
        end: vec![
            Spacer,
            SidebarToggle,
            Spacer,
            Back,
            Spacer,
            Forward,
            Spacer,
            Reload,
            Spacer,
            NewTab,
            Spacer,
            Downloads,
            Spacer,
            Bookmarks,
            Spacer,
            History,
            Spacer,
            Settings,
            Spacer,
        ],
    };
    let mut runtime = runtime(state);
    for customize in [false, true] {
        if customize {
            runtime.update(|state, tx| state.open_toolbar_customize(tx));
        }
        runtime.frame(2.0);
        runtime.update_if(crate::ui::widen_sidebar);
        runtime.frame(3.0);
        runtime.frame(4.0);
        let settings = if customize {
            "toolbar-settings"
        } else {
            "sidebar-settings"
        };
        let [x, _, w, _] = rect(&runtime, "toolbar-end").unwrap();
        let [last, _, size, _] = rect(&runtime, settings).unwrap();
        assert!(last + size <= x + w + 0.5, "{last} + {size} > {x} + {w}");
        let min = crate::ui::toolbar::sidebar_min_width(&runtime.state);
        assert!(min < crate::ui::theme::SIDEBAR_MAX_WIDTH, "{min}");
    }
}

#[test]
fn a_button_dragged_from_another_window_is_not_placed() {
    use ToolbarItem::*;
    let customizing = || {
        let mut state = AppState::new(Some("one.example"));
        state.settings.toolbar = Toolbar {
            start: vec![SidebarToggle],
            end: vec![Back, Forward, Settings],
        };
        let mut runtime = runtime(state);
        runtime.update(|state, tx| state.open_toolbar_customize(tx));
        runtime.frame(2.0);
        runtime.frame(3.0);
        runtime
    };
    let mut a = customizing();
    let mut b = customizing();
    let [x, y] = center(&a, "toolbar-back");
    a.pointer_move(x, y);
    a.pointer_down(x, y);
    a.pointer_move(x + 20.0, y + 20.0);
    a.frame(3.1);
    a.pointer_leave();
    a.frame(3.2);
    let [x, y] = center(&b, "toolbar-settings");
    b.pointer_move(x + 4.0, y);
    b.frame(3.3);
    b.pointer_up(x + 4.0, y);
    b.frame(3.4);
    a.frame(3.5);
    assert_eq!(b.state.settings.toolbar.end, [Back, Forward, Settings]);
    assert_eq!(a.state.settings.toolbar.end, [Back, Forward, Settings]);
}

#[test]
fn compact_toolbar_shares_the_page_width_and_keeps_navigation_inside_the_field() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    let mut window = runtime(state);
    let [x, y, width, height] = rect(&window, "compact-toolbar-background").unwrap();
    let page = rect(&window, "page-layout").unwrap();
    let field = rect(&window, "toolbar-address-bar").unwrap();
    assert_eq!(page[0], x);
    assert_eq!(page[1], y + height);
    assert_eq!(page[2], width);
    assert!(page[3] > 0.0);
    assert_eq!(
        crate::ui::viewport::page_origin(&window.state),
        [x, page[1]]
    );
    assert!(field[1] >= y && field[1] + field[3] <= page[1]);
    #[cfg(not(elaris_ui = "linux"))]
    assert!(
        (field[0] + field[2] / 2.0 - x - width / 2.0).abs() <= 1.0,
        "{field:?} {page:?}"
    );
    for key in ["back", "forward", "reload"] {
        let [cx, cy] = center(&window, key);
        assert!(cx > field[0] && cx < field[0] + field[2]);
        assert!(cy > field[1] && cy < field[1] + field[3]);
    }
    let [cx, cy] = center(&window, "omnibox-launcher");
    window.pointer_down(cx, cy);
    window.pointer_up(cx, cy);
    window.frame(0.016);
    assert!(window.state.omnibox.open);
    assert!(rect(&window, "omnibox-panel").is_some());
    assert!(rect(&window, "address-suggestions").is_none());
    let input = rect(&window, "omnibox-input").unwrap();
    assert!(input[1] > field[1] + field[3]);
    assert_eq!(rect(&window, "toolbar-address-bar").unwrap(), field);
    // Typing during the reveal must replace the selected URL immediately.
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("x".into()),
        mods: Default::default(),
    });
    window.frame(0.016);
    assert_eq!(window.state.omnibox.input.text, "x");
    window.pointer_down(5.0, 300.0);
    window.pointer_up(5.0, 300.0);
    window.frame(0.5);
    assert!(!window.state.omnibox.open);
    assert_eq!(rect(&window, "toolbar-address-bar").unwrap(), field);
}

#[test]
fn internal_pages_always_float_the_compact_toolbar_over_a_band_above_the_page() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    let window = runtime(state);
    assert_eq!(
        window.state.settings.compact_toolbar_style,
        elaris_core::settings::CompactToolbarStyle::Docked
    );
    assert!(rect(&window, "compact-toolbar-fill").is_none());
    assert!(rect(&window, "compact-toolbar-panel").is_some());
    let band = rect(&window, "compact-toolbar-band").unwrap();
    let page = rect(&window, "page-layout").unwrap();
    assert_eq!(band[1] + band[3], page[1]);
}

#[test]
fn compact_toolbar_buttons_fade_in_place_when_leaving_the_right_edge() {
    for reduced in [false, true] {
        let mut state = AppState::new(Some("https://example.org"));
        state.settings.reduce_motion = reduced;
        state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
        let mut window = runtime(state);
        let [left, top, width, height] = rect(&window, "toolbar-address-bar").unwrap();
        let y = top + height / 2.0;
        for _ in 0..2 {
            window.pointer_move(left + width / 2.0, y);
            window.frame(0.5);
            window.frame(0.5);
            let buttons = ["bookmark-star", "copy-link", "site-controls"];
            let positions = buttons.map(|key| window.presented(key).unwrap().0);
            for key in ["copy-link", "site-controls", "reload"] {
                let [x, y] = center(&window, key);
                window.pointer_move(x, y);
                window.frame(1.0 / 60.0);
            }
            window.pointer_move(left + width + 1.0, y);
            for _ in 0..8 {
                window.frame(1.0 / 60.0);
                for (key, initial) in buttons.into_iter().zip(positions) {
                    if let Some(([x, _, w, _], alpha)) = window.presented(key)
                        && alpha > 0.001
                    {
                        assert!(
                            x + w <= left + width + 0.5,
                            "{key} escaped the field at {x}"
                        );
                        assert!(
                            (x - initial[0]).abs() < 0.5,
                            "{key} moved from {} to {x}",
                            initial[0]
                        );
                    }
                }
            }
        }
        window.frame(1.0);
        assert!(rect(&window, "omnibox-buttons").is_none());
    }
}

#[test]
fn compact_toolbar_reveals_address_actions_and_keeps_the_bookmark_anchor() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    let mut window = runtime(state);
    assert!(rect(&window, "omnibox-buttons").is_none());
    let [x, y] = center(&window, "toolbar-address-bar");
    window.pointer_move(x, y);
    window.frame(0.5);
    for key in ["bookmark-star", "copy-link", "site-controls", "reload"] {
        assert!(rect(&window, key).is_some(), "{key}");
    }
    let [x, y] = center(&window, "bookmark-star");
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.5);
    assert!(window.state.bookmarks.editor.is_some());
    assert!(!window.state.omnibox.open);
    window.pointer_move(x, y + 100.0);
    window.frame(0.5);
    assert!(rect(&window, "bookmark-star").is_some());
}

fn floating_runtime() -> Runtime<AppState> {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    state.set_compact_toolbar_style(elaris_core::settings::CompactToolbarStyle::Floating);
    runtime(state)
}

#[test]
fn floating_toolbar_margins_pass_pointer_moves_and_wheels_to_the_page() {
    use crate::engine::{Command, ViewCommand};
    use elaris::engine_api::MouseKind;
    use elaris_core::settings::{AddressBarPosition, CompactToolbarStyle};

    let (mut window, fake) = super::page_undo::window();
    window.update(|state, tx| {
        state.set_address_bar(AddressBarPosition::CompactToolbar);
        state.set_compact_toolbar_style(CompactToolbarStyle::Floating);
        #[cfg(elaris_ui = "linux")]
        {
            state.titlebar = crate::app::LinuxTitlebar::hover_for_tests();
        }
        tx.instant();
    });
    window.frame(1.0);
    let [left, top, width, height] = rect(&window, "toolbar-address-bar").unwrap();
    let [page, _, page_width, _] = rect(&window, "page-layout").unwrap();
    let middle = top + height / 2.0;
    assert!(left - 10.0 > page && left + width + 10.0 < page + page_width);
    for (x, y, on_page) in [
        (left + width / 2.0, middle, false),
        (left - 10.0, middle + 100.0, true),
        (left - 10.0, middle, true),
        (left + width + 10.0, middle, true),
    ] {
        fake.commands.try_iter().for_each(drop);
        window.pointer_move(x, y);
        window.frame(1.0);
        window.wheel_event(
            elaris_ui::WheelEvent::new(0.0, 2.0)
                .at(x, y)
                .phase(elaris_ui::GesturePhase::Began),
        );
        window.wheel_event(
            elaris_ui::WheelEvent::new(0.0, 0.0)
                .at(x, y)
                .phase(elaris_ui::GesturePhase::Ended),
        );
        window.frame(0.02);
        let events: Vec<_> = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(_, ViewCommand::Mouse(event)) => Some(event.kind),
                _ => None,
            })
            .collect();
        assert_eq!(
            events.contains(&MouseKind::Move),
            on_page,
            "move at {x}, {y}: {events:?}"
        );
        assert_eq!(
            events.contains(&MouseKind::Wheel),
            on_page,
            "wheel at {x}, {y}: {events:?}"
        );
        #[cfg(elaris_ui = "linux")]
        assert_eq!(window.state.titlebar.is_visible(), y == middle);
        window.pointer_leave();
        window.frame(1.0);
        #[cfg(elaris_ui = "linux")]
        assert!(!window.state.titlebar.is_visible());
    }
}

#[test]
fn floating_toolbar_keeps_the_page_still_across_empty_spaces() {
    let mut window = floating_runtime();
    window.frame(1.0);
    let page = window.presented("page-layout").unwrap().0;
    let first = window.state.browser.active_space();
    let empty = window
        .state
        .browser
        .create_space(
            "Empty",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    for space in [empty, first] {
        window.update(|state, tx| state.switch_space(space, tx));
        for _ in 0..40 {
            window.frame(0.016);
            assert_eq!(window.presented("page-layout").unwrap().0, page);
        }
    }
}

#[test]
fn floating_toolbar_reveals_address_actions_without_moving_the_page() {
    for reduced in [false, true] {
        let mut window = floating_runtime();
        window.set_system_reduced_motion(reduced);
        window.frame(1.0);
        let page = rect(&window, "page-layout").unwrap();
        assert!(rect(&window, "omnibox-buttons").is_none());

        let [x, y] = center(&window, "toolbar-address-bar");
        window.pointer_move(x, y);
        window.frame(1.0);
        for key in ["bookmark-star", "copy-link", "site-controls"] {
            assert!(
                rect(&window, key).is_some(),
                "{key}, reduced motion: {reduced}"
            );
        }
        assert_eq!(rect(&window, "page-layout").unwrap(), page);

        window.pointer_move(x, y + 200.0);
        window.frame(1.0);
        assert!(rect(&window, "omnibox-buttons").is_none());
        assert_eq!(rect(&window, "page-layout").unwrap(), page);
    }
}

#[test]
fn switching_between_vertical_and_floating_keeps_the_page_visible_at_full_size() {
    use elaris_core::settings::LayoutPresetId;
    let mut window = floating_runtime();
    let key = format!(
        "web-pane-{}",
        window.state.browser.active_tab().unwrap().id().raw()
    );
    let page = rect(&window, &key).unwrap();
    for preset in [LayoutPresetId::Vertical, LayoutPresetId::CompactToolbar] {
        window.update(|state, tx| {
            state.set_layout_preset(preset);
            tx.instant();
        });
        window.frame(0.016);
        assert_eq!(window.presented(&key), Some((page, 1.0)));
        assert_eq!(window.state.split_rect, page);
    }
}

fn scroll(window: &mut Runtime<AppState>, dy: f32) {
    let page = rect(window, "page-layout").unwrap();
    window.wheel_event(
        elaris_ui::WheelEvent::new(0.0, dy).at(page[0] + 20.0, page[1] + page[3] / 2.0),
    );
    window.frame(2.0);
    window.frame(3.0);
}

#[test]
fn floating_toolbar_keeps_the_bookmark_editor_anchor_when_the_pointer_leaves() {
    let mut window = floating_runtime();
    let width = rect(&window, "toolbar-address-bar").unwrap()[2];
    scroll(
        &mut window,
        -crate::ui::theme::TOOLBAR_SCROLL.shrink_after * 2.0,
    );
    assert!(rect(&window, "toolbar-address-bar").unwrap()[2] < width);
    let [x, y] = center(&window, "toolbar-address-bar");
    window.pointer_move(x, y);
    window.frame(0.5);
    window.frame(0.5);
    let [x, y] = center(&window, "bookmark-star");
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.5);
    assert!(window.state.bookmarks.editor.is_some());
    window.pointer_move(x, y + 100.0);
    window.frame(0.5);
    window.frame(0.5);
    assert_eq!(rect(&window, "toolbar-address-bar").unwrap()[2], width);
    assert!(rect(&window, "bookmark-star").is_some());
}

#[test]
fn floating_toolbar_shrinks_while_scrolling_down_and_returns_on_hover_or_scroll_up() {
    let mut window = floating_runtime();
    let width = |window: &Runtime<AppState>| rect(window, "toolbar-address-bar").unwrap()[2];
    let page = rect(&window, "page-layout").unwrap();
    let wide = width(&window);
    let rules = &crate::ui::theme::TOOLBAR_SCROLL;
    assert!(rect(&window, "compact-toolbar-panel").is_none());
    assert!(rect(&window, "compact-toolbar-fill").is_none());

    // A nudge changes nothing; a real scroll down shrinks the field without resizing the page.
    scroll(&mut window, -rules.shrink_after / 2.0);
    assert_eq!(width(&window), wide);
    scroll(&mut window, -rules.shrink_after);
    let shrunk = rect(&window, "page-layout").unwrap();
    assert_eq!(width(&window), crate::ui::theme::COMPACT_PILL_WIDTH);
    let pill = rect(&window, "toolbar-address-bar").unwrap();
    assert_eq!(pill[3], crate::ui::theme::COMPACT_PILL_HEIGHT);
    assert_eq!(shrunk, page);

    // A wavering scroll right after a change holds the toolbar still.
    scroll(&mut window, rules.return_after * 2.0);
    assert_eq!(width(&window), crate::ui::theme::COMPACT_PILL_WIDTH);
    // Scrolling up brings the field back over the page without moving the page again.
    std::thread::sleep(rules.hold);
    scroll(&mut window, rules.return_after);
    assert_eq!(width(&window), wide);
    assert_eq!(rect(&window, "page-layout").unwrap(), shrunk);

    std::thread::sleep(rules.hold);
    scroll(&mut window, -rules.shrink_after * 2.0);
    assert_eq!(width(&window), crate::ui::theme::COMPACT_PILL_WIDTH);
    let [x, y] = center(&window, "toolbar-address-bar");
    window.pointer_move(x, y);
    window.frame(4.0);
    window.frame(5.0);
    assert_eq!(width(&window), wide);
    window.pointer_move(x, y + 300.0);
    window.frame(6.0);
    window.frame(7.0);
    assert_eq!(width(&window), crate::ui::theme::COMPACT_PILL_WIDTH);
}

#[test]
fn toolbar_fold_follows_the_scroll_direction_holds_and_resets_at_the_top() {
    use std::time::{Duration, Instant};
    let rules = &crate::ui::theme::TOOLBAR_SCROLL;
    let start = Instant::now();
    let later = start + rules.hold;
    let mut fold = crate::tab::ToolbarFold::default();
    assert!(!fold.shrunk);
    assert!(!fold.scrolled(-rules.shrink_after / 2.0, rules, start));
    assert!(fold.scrolled(-rules.shrink_after, rules, start));
    assert!(fold.shrunk);
    // A bounce straight after the change, or a short way back, leaves it shrunk.
    assert!(!fold.scrolled(
        rules.return_after * 2.0,
        rules,
        start + Duration::from_millis(1)
    ));
    assert!(!fold.scrolled(-rules.shrink_after, rules, later));
    assert!(!fold.scrolled(rules.return_after / 2.0, rules, later));
    // The page keeps its place under the toolbar when it returns.
    assert!(fold.scrolled(rules.return_after, rules, later));
    assert!(!fold.shrunk);
    fold.hovered = true;
    fold.reset();
    assert!(!fold.shrunk && fold.hovered);
}

#[test]
fn docked_toolbar_never_floats_over_the_page() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    let mut window = runtime(state);
    let page = rect(&window, "page-layout").unwrap();
    scroll(
        &mut window,
        -crate::ui::theme::TOOLBAR_SCROLL.shrink_after * 4.0,
    );
    assert_eq!(rect(&window, "page-layout").unwrap(), page);
    assert!(rect(&window, "compact-toolbar-fill").is_some());
    assert!(rect(&window, "compact-toolbar-panel").is_none());
}

#[test]
fn hovering_the_pill_scales_it_up_instead_of_snapping() {
    let mut window = floating_runtime();
    let rules = &crate::ui::theme::TOOLBAR_SCROLL;
    scroll(&mut window, -rules.shrink_after * 2.0);
    let width = |window: &Runtime<AppState>| window.presented("toolbar-address-bar").unwrap().0[2];
    let [x, y] = center(&window, "toolbar-address-bar");
    let address_center = |window: &Runtime<AppState>| {
        let [x, y, w, h] = window.presented("compact-address").unwrap().0;
        [x + w / 2.0, y + h / 2.0]
    };
    let [cx, cy] = address_center(&window);
    let assert_anchored = |window: &Runtime<AppState>| {
        let [x, y] = address_center(window);
        assert!((x - cx).abs() < 0.1 && (y - cy).abs() < 0.1, "{x}, {y}");
    };
    window.pointer_move(x, y);
    window.frame(0.04);
    assert_anchored(&window);
    let midway = width(&window);
    assert!(
        midway > crate::ui::theme::COMPACT_PILL_WIDTH
            && midway < crate::ui::theme::COMPACT_TOOLBAR_WIDTH,
        "{midway}"
    );
    window.frame(2.0);
    assert_anchored(&window);
    assert_eq!(width(&window), crate::ui::theme::COMPACT_TOOLBAR_WIDTH);
}

#[test]
fn find_and_permissions_clear_the_floating_toolbar_with_docked_devtools() {
    use elaris_core::settings::{AddressBarPosition, CompactToolbarStyle};

    let mut state = AppState::new(Some("https://example.org"));
    state.set_address_bar(AddressBarPosition::CompactToolbar);
    state.set_compact_toolbar_style(CompactToolbarStyle::Floating);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    state.browser.devtools_mut(id).unwrap().width = 464.0;
    state.browser.tab_mut(id).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://example.org".into(),
            requesting_origin: "https://example.org".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let mut window = Runtime::new(state, crate::ui::view, (1600.0, 900.0), Env::default());
    window.poll = Some(crate::app::poll);
    window.set_system_reduced_motion(true);
    settle(&mut window);
    let [_, y, _, h] = window.presented("toolbar-address-bar").unwrap().0;
    let [_, prompt_top, ..] = window.presented("website-permission").unwrap().0;
    assert!(prompt_top >= y + h);

    window.update(|state, tx| state.open_find(tx));
    settle(&mut window);
    let [x, top, w, height] = window.presented("find-bar").unwrap().0;
    let [tools, ..] = window.presented("devtools").unwrap().0;
    let [_, prompt_top, ..] = window.presented("website-permission").unwrap().0;
    assert!(top >= y + h && x + w <= tools);
    assert!(prompt_top >= top + height);
}

#[test]
fn docked_devtools_keep_zoom_below_the_compact_address_bar() {
    use elaris_core::settings::CompactToolbarStyle::{Docked, Floating};

    for style in [Docked, Floating] {
        let mut state = AppState::new(Some("https://example.org"));
        state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
        state.set_compact_toolbar_style(style);
        let id = state.browser.active_tab().unwrap().id();
        state.browser.toggle_devtools(id, false);
        state.browser.devtools_mut(id).unwrap().width = 464.0;
        let mut window = Runtime::new(state, crate::ui::view, (1440.0, 900.0), Env::default());
        settle(&mut window);
        window.update(|state, tx| {
            state.change_page_zoom(id, 10);
            crate::app::poll(state, 1.0, tx);
        });
        settle(&mut window);
        let [_, y, _, h] = window.presented("toolbar-address-bar").unwrap().0;
        let [x, top, w, _] = window.presented("zoom-hud").unwrap().0;
        let [tools, ..] = window.presented("devtools").unwrap().0;
        let gap = window.state.page_inset() + crate::ui::theme::FIND_INSET;
        assert!(top >= y + h);
        assert!((tools - (x + w) - gap).abs() <= 1.0);
    }
}

#[test]
fn zoom_hud_survives_a_shrunk_compact_toolbar() {
    let mut window = floating_runtime();
    scroll(
        &mut window,
        -crate::ui::theme::TOOLBAR_SCROLL.shrink_after * 2.0,
    );
    window.update(|state, tx| {
        let id = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(id, 10);
        crate::app::poll(state, 1.0, tx);
    });
    window.frame(1.0);
    assert_eq!(
        rect(&window, "toolbar-address-bar").unwrap()[2],
        crate::ui::theme::COMPACT_PILL_WIDTH
    );
    assert!(rect(&window, "zoom-hud").is_some());
    assert!(rect(&window, "zoom-indicator").is_none());
}

/// The compact toolbar on a page that is zoomed, can be translated, or both.
fn compact_toolbar_with(
    style: elaris_core::settings::CompactToolbarStyle,
    zoomed: bool,
    translatable: bool,
) -> Runtime<AppState> {
    let mut state = AppState::new(Some("https://example.org"));
    state.settings.reduce_motion = false;
    state.set_address_bar(elaris_core::settings::AddressBarPosition::CompactToolbar);
    state.set_compact_toolbar_style(style);
    let tab = state.browser.active_tab().unwrap().id();
    if zoomed {
        state.change_page_zoom(tab, 10);
    }
    state.browser.tab_mut(tab).unwrap().translation.offered = translatable;
    runtime(state)
}

#[test]
fn compact_toolbar_keeps_zoom_and_translate_under_the_pointer() {
    use elaris_core::settings::CompactToolbarStyle::{Docked, Floating};
    for style in [Docked, Floating] {
        for key in ["translate-button", "zoom-indicator"] {
            let mut window = compact_toolbar_with(style, true, true);
            let resting = window.presented(key).unwrap().0;
            let [x, y] = center(&window, key);
            for (hovered, y) in [(true, y), (false, y + 200.0)] {
                window.pointer_move(x, y);
                for _ in 0..30 {
                    window.frame(1.0 / 60.0);
                    let now = window.presented(key).unwrap().0;
                    assert!(
                        (now[0] - resting[0]).abs() < 0.5,
                        "{style:?}: {key} moved from {} to {}, hovered: {hovered}",
                        resting[0],
                        now[0]
                    );
                }
                window.frame(1.0);
                assert_eq!(rect(&window, "omnibox-buttons").is_some(), hovered);
            }
        }

        let mut window = compact_toolbar_with(style, true, true);
        let tab = window.state.browser.active_tab().unwrap().id();
        let [x, y] = center(&window, "zoom-indicator");
        window.pointer_move(x, y);
        window.frame(0.5);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        window.frame(0.5);
        assert_eq!(
            window.state.zoom_menu,
            Some((tab, crate::ui::ZoomAnchor::AddressBar)),
            "{style:?}"
        );
    }
}

#[test]
fn compact_toolbar_zoom_and_translate_fade_where_they_were() {
    use elaris_core::settings::CompactToolbarStyle::{Docked, Floating};
    for style in [Docked, Floating] {
        // One at a time, so nothing else moves the row.
        for (key, zoomed) in [("translate-button", false), ("zoom-indicator", true)] {
            let mut window = compact_toolbar_with(style, zoomed, !zoomed);
            let middle = |[x, _, w, _]: [f32; 4]| x + w / 2.0;
            let resting = middle(window.presented(key).unwrap().0);
            window.update(|state, _| {
                let id = state.browser.active_tab().unwrap().id();
                let tab = state.browser.tab_mut(id).unwrap();
                tab.translation.offered = false;
                tab.zoom_override = None;
            });
            let mut fading = 0;
            for _ in 0..30 {
                window.frame(1.0 / 60.0);
                let Some((now, alpha)) = window.presented(key) else {
                    break;
                };
                if alpha > 0.001 {
                    fading += 1;
                    assert!(
                        (middle(now) - resting).abs() < 0.5,
                        "{style:?}: {key} moved from {resting} to {}",
                        middle(now)
                    );
                }
            }
            assert!(fading > 1, "{style:?}: {key} fades");
            window.frame(1.0);
            assert!(rect(&window, key).is_none());
        }
    }
}

#[cfg(all(elaris_ui = "linux", not(target_os = "windows")))]
#[test]
fn window_controls_keep_their_targets_and_follow_maximized_state() {
    let mut state = AppState::new(Some("one.example"));
    state.titlebar = crate::app::LinuxTitlebar::hover_for_tests();
    state.titlebar.set_top_hovered(true);
    let mut window = runtime(state);
    for (maximized, label) in [
        (false, "Maximize window"),
        (true, "Restore window"),
        (false, "Maximize window"),
    ] {
        window.set_maximized(maximized);
        settle(&mut window);
        let elements = window.elements();
        for (key, expected) in [
            ("minimize-window", "Minimize window"),
            ("maximize-window", label),
            ("close-window", "Close window"),
        ] {
            if key == "minimize-window" && !window.state.titlebar.can_minimize() {
                continue;
            }
            let (index, button) = elements
                .iter()
                .enumerate()
                .find(|(_, el)| el.key.as_deref() == Some(key) && !el.exiting)
                .unwrap();
            assert_eq!(button.label.as_deref(), Some(expected));
            assert!(button.focusable);
            let [x, y, w, h] = button.rect;
            assert_eq!([w, h], [28.0, 28.0]);
            assert!(elements.iter().any(|el| el.parent == Some(index)
                && el.rect == [x + 2.0, y + 2.0, 24.0, 24.0]
                && el.radius == 12.0
                && el.opacity > 0.0));
        }
    }
    let [x, y, _, _] = rect(&window, "maximize-window").unwrap();
    window.pointer_move(x + 1.0, y + 14.0);
    window.pointer_down(x + 1.0, y + 14.0);
    settle(&mut window);
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("maximize-window") && el.press > 0.0)
    );
    window.pointer_up(x + 1.0, y + 14.0);
}
