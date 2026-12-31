// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::folders::IncomingTab;
use elaris_ui::{Env, Key, KeyEvent, Runtime};

fn window(state: AppState) -> Runtime<AppState> {
    Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default())
}

fn regular_tabs(count: usize) -> Runtime<AppState> {
    let mut state = AppState::new(Some("https://one.example/"));
    state.browser.append_deferred_tabs(
        (1..count)
            .map(|i| {
                let title = if i + 2 == count {
                    "Zephyr".to_owned()
                } else {
                    format!("Tab {i}")
                };
                IncomingTab::fixture(
                    TabSection::Regular,
                    &format!("https://one.example/{i}"),
                    &title,
                    "",
                )
            })
            .collect(),
    );
    let mut window = window(state);
    window.set_full_keyboard_access(true);
    settle(&mut window);
    window
}

fn focused(window: &Runtime<AppState>) -> Option<String> {
    window.elements().into_iter().find(|el| el.focused)?.key
}

fn press(window: &mut Runtime<AppState>, key: Key) {
    window.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(window);
}

fn begin_drag(window: &mut Runtime<AppState>, key: &str, to: [f32; 2]) {
    let [x, y, w, h] = window.presented(key).unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move(to[0], to[1]);
    window.frame(0.016);
    assert!(window.state.tab_drag.is_dragging());
}

#[test]
fn edge_scrolling_starts_at_the_displays_pace_each_time_the_drag_reaches_the_edge() {
    for hz in [60.0, 120.0, 144.0, 165.0, 240.0] {
        let mut window = regular_tabs(90);
        window.state.browser.set_display(hz.into());
        window.poll = Some(crate::app::poll);
        let key = format!("tab-{}", window.state.browser.tabs()[1].id().raw());
        let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
        let middle = [x + w / 2.0, y + h / 2.0];
        begin_drag(&mut window, &key, middle);
        let step = crate::ui::theme::TAB_DRAG_SCROLL_MAX / hz as f32;
        for _ in 0..2 {
            window.pointer_move(middle[0], y + h);
            let mut previous = window.state.tab_drag.scroll_live().get()[0];
            for (frame, pressure) in [1.0, 1.0, 0.5, 1.0].into_iter().enumerate() {
                if frame >= 2 {
                    let inset = (1.0 - pressure) * crate::ui::theme::TAB_DRAG_SCROLL_EDGE;
                    window.pointer_move(middle[0], y + h - inset);
                }
                window.frame(1.0 / hz);
                let current = window.state.tab_drag.scroll_live().get()[0];
                let expected = step * pressure * pressure;
                assert!(
                    (current - previous - expected).abs() < 0.05,
                    "{hz} Hz frame {frame}: {previous} to {current}, expected {expected}"
                );
                previous = current;
            }
            window.pointer_move(middle[0], middle[1]);
            window.frame(1.0 / hz);
            assert!((window.state.tab_drag.scroll_live().get()[0] - previous).abs() < 0.05);
            window.frame(0.2);
            assert!((window.state.tab_drag.scroll_live().get()[0] - previous).abs() < 0.05);
        }
        window.cancel_pointer();
        settle(&mut window);
    }
}

#[test]
fn dragging_at_the_edge_scrolls_past_the_original_window_and_cancel_preserves_order() {
    let mut window = regular_tabs(180);
    window.poll = Some(crate::app::poll);
    let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    let key = |i: usize| format!("tab-{}", ids[i].raw());
    let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
    begin_drag(&mut window, &key(1), [x + w / 2.0, y + h - 1.0]);
    for _ in 0..80 {
        window.frame(0.05);
    }
    let offset = window.state.tab_drag.scroll_live().get()[0];
    assert!(
        offset > 3.0 * h,
        "edge scroll reached {offset} for a {h} viewport"
    );
    assert!(window.state.tab_drag.is_dragging());
    assert!(window.presented(&key(0)).is_none());
    assert!(window.presented(&key(140)).is_none());
    // Over the page, level with the list's other edge.
    window.pointer_move(700.0, y + 1.0);
    for _ in 0..10 {
        window.frame(0.05);
    }
    let parked = window.state.tab_drag.scroll_live().get()[0];
    for _ in 0..10 {
        window.frame(0.05);
    }
    assert!((window.state.tab_drag.scroll_live().get()[0] - parked).abs() < 0.5);
    window.cancel_pointer();
    settle(&mut window);
    assert!(!window.state.tab_drag.is_dragging());
    assert_eq!(
        window
            .state
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        ids
    );
}

#[test]
fn moving_over_another_window_then_back_keeps_the_drag_until_release() {
    for n in [8, 180] {
        let mut window = regular_tabs(n);
        let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
        let key = |i: usize| format!("tab-{}", ids[i].raw());
        begin_drag(&mut window, &key(1), [520.0, 320.0]);
        window.update(|state, _| {
            state.tab_drag.set_outside(true);
        });
        settle(&mut window);
        assert!(window.state.tab_drag.is_dragging(), "{n} tabs");
        let first = window.presented(&key(0)).unwrap().0;
        let next = window.presented(&key(2)).unwrap().0;
        assert!((next[1] - first[1] - first[3] - crate::ui::theme::TAB_GAP).abs() < 0.5);
        window.pointer_move(520.0, 300.0);
        settle(&mut window);
        assert!(window.state.tab_drag.is_dragging());
        let [x, y, w, ..] = window.presented(&key(4)).unwrap().0;
        window.pointer_move(x + w / 2.0, y + 4.0);
        window.frame(0.016);
        window.pointer_up(x + w / 2.0, y + 4.0);
        settle(&mut window);
        assert_eq!(window.state.browser.tabs()[3].id(), ids[1]);
        assert!(!window.state.tab_drag.is_dragging());
    }
}

#[test]
fn a_favourite_can_return_from_another_window_even_when_its_grid_is_empty() {
    for count in [1, 8] {
        let mut window = regular_tabs(12);
        let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
        window.update(|state, _| {
            for (i, tab) in ids.iter().take(count).enumerate() {
                state
                    .browser
                    .move_tab_to(*tab, TabSection::Favourite, i)
                    .unwrap();
            }
        });
        settle(&mut window);
        let tile = format!("favourite-{}", ids[count - 1].raw());
        let [_, top, ..] = window.presented("tabs-scroll").unwrap().0;
        begin_drag(&mut window, &tile, [520.0, 320.0]);
        window.update(|state, _| {
            state.tab_drag.set_outside(true);
        });
        settle(&mut window);
        assert!(window.state.tab_drag.is_dragging());
        if count == 1 {
            assert!(window.presented("tabs-scroll").unwrap().0[1] < top);
        }
        window.pointer_move(515.0, 310.0);
        settle(&mut window);
        assert!(window.state.tab_drag.is_dragging());
        window.cancel_pointer();
        settle(&mut window);
        assert!(!window.state.tab_drag.is_dragging());
        assert!(window.presented(&tile).unwrap().0[2] > 0.0);
        assert_eq!(
            window
                .state
                .browser
                .tabs()
                .iter()
                .map(Tab::id)
                .collect::<Vec<_>>(),
            ids
        );
    }
}

#[test]
fn scrolling_past_a_dragged_folder_or_split_keeps_the_held_group() {
    for folder in [true, false] {
        let mut window = regular_tabs(220);
        let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
        let key = |i: usize| format!("tab-{}", ids[i].raw());
        let mut source = key(1);
        window.update(|state, _| {
            if folder {
                let id = state.browser.create_folder(&ids[..2], "Work").unwrap();
                source = format!("folder-{}", id.raw());
            } else {
                state.place_split_tab(ids[1], 1);
            }
        });
        settle(&mut window);
        begin_drag(&mut window, &source, [520.0, 320.0]);
        window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
        settle(&mut window);
        assert!(window.state.tab_drag.is_dragging(), "{source}");
        assert!(window.presented(&key(110)).is_none());
        let [x, y, w, ..] = window.presented(&key(217)).unwrap().0;
        window.pointer_move(x + w / 2.0, y + 4.0);
        window.frame(0.016);
        window.pointer_up(x + w / 2.0, y + 4.0);
        settle(&mut window);
        assert_eq!(window.state.browser.tabs()[215].id(), ids[0], "{source}");
        assert_eq!(window.state.browser.tabs()[216].id(), ids[1], "{source}");
        assert_eq!(window.state.browser.tabs()[217].id(), ids[217], "{source}");
        assert!(!window.state.tab_drag.is_dragging());
    }
}

#[test]
fn moving_a_favourite_across_grid_rows_preserves_its_drag() {
    let mut window = regular_tabs(12);
    let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    window.update(|state, _| {
        for (i, id) in ids.iter().take(10).enumerate() {
            state
                .browser
                .move_tab_to(*id, TabSection::Favourite, i)
                .unwrap();
        }
    });
    settle(&mut window);
    let tile = |i: usize| format!("favourite-{}", ids[i].raw());
    let [x, y, w, h] = window.presented(&tile(9)).unwrap().0;
    let end = [x + w - 5.0, y + h / 2.0];
    begin_drag(&mut window, &tile(0), end);
    settle(&mut window);
    assert!(window.state.tab_drag.is_dragging());
    window.pointer_up(end[0], end[1]);
    settle(&mut window);
    assert_eq!(window.state.browser.tabs()[9].id(), ids[0]);
    assert!(!window.state.tab_drag.is_dragging());
}

#[test]
fn dragging_across_a_long_section_keeps_only_the_pressed_slot_and_nearby_rows() {
    let mut window = regular_tabs(320);
    window.poll = Some(crate::app::poll);
    let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    let key = |i: usize| format!("tab-{}", ids[i].raw());
    let [x, y, _, h] = window.presented(&key(0)).unwrap().0;
    let (x, y) = (x + 24.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move(520.0, 320.0);
    window.frame(0.016);
    assert!(window.state.tab_drag.is_dragging());
    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
    settle(&mut window);
    assert!(window.state.tab_drag.is_dragging());
    assert!(window.presented(&key(160)).is_none());
    let [_, end, ..] = window.presented(&key(317)).unwrap().0;
    window.pointer_move(x, end + 4.0);
    window.frame(0.016);
    assert!(window.state.tab_drag.is_dragging());
    window.pointer_up(x, end + 4.0);
    settle(&mut window);
    assert!(!window.state.tab_drag.is_dragging());
    assert_eq!(window.state.browser.tabs()[316].id(), ids[0]);
    assert_eq!(window.state.browser.tabs()[317].id(), ids[317]);
}

#[test]
fn keyboard_navigation_and_typeahead_reach_unmounted_tabs() {
    for n in [180, 12] {
        let mut window = regular_tabs(n);
        let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
        let key = |i: usize| format!("tab-{}", ids[i].raw());
        window.update(|_, tx| tx.focus(key(0), true));
        settle(&mut window);
        for (action, index) in [
            (Key::End, n - 1),
            (Key::Down, 0),
            (Key::Up, n - 1),
            (Key::Home, 0),
            (Key::Text("z".into()), n - 2),
            (Key::Right, n - 1),
        ] {
            press(&mut window, action.clone());
            assert_eq!(
                window.state.browser.active_tab().unwrap().id(),
                ids[index],
                "{action:?}, {n} tabs"
            );
            assert_eq!(focused(&window), Some(key(index)), "{action:?}, {n} tabs");
            assert!(
                window.state.tab_drag.row_in_view(ids[index]),
                "{action:?}, {n} tabs"
            );
        }
    }
}

#[test]
fn offscreen_tab_rename_keeps_the_editor_but_not_the_entire_list() {
    let mut window = regular_tabs(220);
    let id = |i: usize| window.state.browser.tabs()[i].id();
    let (first, last) = (id(0), id(219));
    let middle = format!("tab-{}", id(110).raw());
    window.update(|state, tx| state.start_tab_rename(last, tx));
    settle(&mut window);
    let field = crate::app::tab_rename::rename_key(last);
    assert_eq!(focused(&window).as_deref(), Some(field.as_str()));
    assert!(window.state.tab_drag.row_in_view(last));
    assert!(window.presented(&middle).is_none());
    press(&mut window, Key::Text("Edited".into()));
    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 0.0));
    settle(&mut window);
    assert!(window.state.tab_drag.row_in_view(first));
    assert!(window.presented(&field).is_none());
    press(&mut window, Key::Text(" again".into()));
    press(&mut window, Key::Enter);
    assert_eq!(
        window.state.browser.tab(last).unwrap().label(),
        "Edited again"
    );
    assert_eq!(focused(&window), Some(format!("tab-{}", last.raw())));
    assert!(window.state.tab_drag.row_in_view(last));
    window.update(|state, tx| state.start_tab_rename(first, tx));
    settle(&mut window);
    let original = window.state.browser.tab(first).unwrap().label().to_owned();
    press(&mut window, Key::Text("Discard".into()));
    press(&mut window, Key::Escape);
    assert_eq!(window.state.browser.tab(first).unwrap().label(), original);
    assert_eq!(focused(&window), Some(format!("tab-{}", first.raw())));
}

#[test]
fn adding_a_folder_past_the_mounted_rows_reveals_and_focuses_its_field() {
    let mut window = regular_tabs(220);
    let first = window.state.browser.tabs()[0].id();
    window.update(|state, tx| state.new_empty_folder(TabSection::Regular, None, tx));
    settle(&mut window);
    let folder = window.state.renaming_folder.unwrap();
    let field = crate::app::folders::rename_key(folder);
    assert_eq!(focused(&window), Some(field.clone()));
    let [_, top, _, h] = window.presented("tabs-scroll").unwrap().0;
    let [_, y, _, height] = window.presented(&field).unwrap().0;
    assert!(
        y >= top && y + height <= top + h + 0.5,
        "{y} {height} in {top} {h}"
    );
    assert!(window.presented(&format!("tab-{}", first.raw())).is_none());
    press(&mut window, Key::Text("Research".into()));
    press(&mut window, Key::Enter);
    assert_eq!(
        window.state.browser.folder(folder).unwrap().name,
        "Research"
    );
}

#[test]
fn collapsed_sidebar_releases_its_rows_after_sliding_and_restores_the_scroll() {
    use elaris_core::settings::ToolbarItem::{Menu, Spaces};

    for (custom, reduced) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut state = AppState::new(Some("https://one.example/"));
        if custom {
            state.settings.toolbar.end = vec![Spaces, Menu];
        }
        state.set_reduce_motion(reduced);
        for i in 1..35 {
            state
                .browser
                .open_tab(&format!("https://one.example/{i}"))
                .unwrap();
        }
        let last = state.browser.tabs().last().unwrap().id();
        let key = format!("tab-{}", last.raw());
        let mut window = window(state);
        settle(&mut window);
        window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
        settle(&mut window);
        let position = window.presented(&key).unwrap().0[1];
        let scroll = window.state.tab_drag.scroll_live();
        let before = scroll.get();
        window.update(crate::ui::toggle_sidebar);
        window.frame(0.025);
        if !reduced {
            assert!(window.presented(&key).is_some());
        }
        settle(&mut window);
        assert!(window.presented("sidebar-body").is_none());
        assert!(window.presented(&key).is_none());
        let closed = scroll.get();
        window.update(crate::ui::toggle_sidebar);
        settle(&mut window);
        let reopened = window.presented(&key).unwrap().0[1];
        assert!(
            (reopened - position).abs() < 0.5,
            "custom={custom}, reduced={reduced}, y {position} -> {reopened}, scroll {before:?} -> {closed:?} -> {:?}",
            scroll.get()
        );
    }
}

#[test]
fn scrolled_sections_keep_drag_rename_and_close_on_the_right_tab() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.browser.append_deferred_tabs(
        (0..256)
            .map(|i| {
                let section = if i < 128 {
                    TabSection::Pinned
                } else {
                    TabSection::Regular
                };
                IncomingTab::fixture(
                    section,
                    &format!("https://one.example/{i}"),
                    &format!("Tab {i}"),
                    "",
                )
            })
            .collect(),
    );
    let ids: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
    let last = ids[256];
    let key = |id: TabId| format!("tab-{}", id.raw());
    let mut window = window(state);
    settle(&mut window);
    assert!(window.presented(&key(ids[0])).is_some());
    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
    settle(&mut window);
    assert!(window.presented(&key(ids[0])).is_none());
    let [x, y, _, h] = window.presented(&key(last)).unwrap().0;
    let [_, target, ..] = window.presented(&key(ids[254])).unwrap().0;
    let (x, start, end) = (x + 24.0, y + h / 2.0, target + 4.0);
    window.pointer_move(x, start);
    window.pointer_down(x, start);
    window.frame(0.0);
    window.pointer_move(x, end);
    window.frame(0.016);
    assert!(window.state.tab_drag.is_dragging());
    assert!(window.presented(&key(ids[0])).is_none());
    window.pointer_up(x, end);
    settle(&mut window);
    assert_eq!(window.state.browser.tabs()[254].id(), last);
    assert_eq!(window.state.browser.tabs()[255].id(), ids[254]);
    assert!(!window.state.tab_drag.is_dragging());
    window.update(|state, tx| state.start_tab_rename(last, tx));
    settle(&mut window);
    assert!(window.presented(&key(ids[0])).is_none());
    assert!(
        window
            .presented(&format!("tab-name-{}", last.raw()))
            .is_some()
    );
    window.update(|state, _| {
        state.tab_name_input.replace_text("Renamed");
        state.commit_tab_rename();
    });
    settle(&mut window);
    assert_eq!(window.state.browser.tab(last).unwrap().label(), "Renamed");
    let [x, y, _, h] = window.presented(&key(last)).unwrap().0;
    let (x, y) = (x + 24.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.button_down(x, y, elaris_ui::PointerButton::Middle);
    window.button_up(x, y, elaris_ui::PointerButton::Middle);
    settle(&mut window);
    assert!(window.state.browser.tab(last).is_none());
    assert_eq!(window.state.browser.tabs()[254].id(), ids[254]);
}

#[test]
fn dragging_a_split_keeps_the_section_below_the_windowing_threshold() {
    let mut window = regular_tabs(96);
    let tabs: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    window.update(|state, _| state.place_split_tab(tabs[1], 1));
    settle(&mut window);
    let last = format!("tab-{}", tabs[95].raw());
    assert!(window.presented(&last).is_some());
    let source = format!("tab-{}", tabs[1].raw());
    begin_drag(&mut window, &source, [520.0, 320.0]);
    settle(&mut window);
    assert!(window.presented(&last).is_some());
}

#[test]
fn collapsing_a_large_folder_keeps_offscreen_tabs_unmounted() {
    let mut window = regular_tabs(190);
    let tabs: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    let key = |i: usize| format!("tab-{}", tabs[i].raw());
    let mut header = String::new();
    window.update(|state, _| {
        let folder = state.browser.create_folder(&tabs[3..103], "Work").unwrap();
        header = format!("folder-{}", folder.raw());
    });
    settle(&mut window);
    assert!(window.presented(&key(3)).is_some());
    assert!(window.presented(&key(189)).is_none());

    press_center(&mut window, &header);
    settle(&mut window);
    assert!(window.presented(&key(3)).is_none());
    assert!(window.presented(&key(103)).is_some());
    assert!(window.presented(&key(189)).is_none());

    begin_drag(&mut window, &header, [520.0, 320.0]);
    assert!(window.presented(&key(189)).is_none());
    window.cancel_pointer();
    settle(&mut window);

    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
    settle(&mut window);
    assert!(window.presented(&key(189)).is_some());
    assert!(window.presented(&key(0)).is_none());
    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 0.0));
    settle(&mut window);

    window.update(|_, tx| tx.focus(key(0), true));
    settle(&mut window);
    press(&mut window, Key::End);
    assert_eq!(focused(&window), Some(key(189)));
    press(&mut window, Key::Home);
    assert_eq!(focused(&window), Some(key(0)));

    press_center(&mut window, &header);
    settle(&mut window);
    assert!(window.presented(&key(3)).is_some());
    assert!(window.presented(&key(103)).is_none());
}

#[test]
fn long_sidebar_sections_mount_only_nearby_rows_and_keep_the_last_tab_interactive() {
    for folders in [false, true] {
        let mut state = AppState::new(Some("https://one.example/"));
        state.settings.reduce_motion = true;
        state.browser.append_deferred_tabs(
            (1..1_000)
                .map(|i| {
                    let group = if folders {
                        format!("Group {}", i / 25)
                    } else {
                        String::new()
                    };
                    IncomingTab::fixture(
                        TabSection::Regular,
                        &format!("https://example.org/{i}"),
                        &format!("Page {i}"),
                        &group,
                    )
                })
                .collect(),
        );
        let tabs: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
        let first = tabs[0];
        let last = *tabs.last().unwrap();
        let first_key = format!("tab-{}", first.raw());
        let last_key = format!("tab-{}", last.raw());
        let mut window = window(state);
        let mounted = |window: &Runtime<AppState>| {
            window
                .elements()
                .into_iter()
                .filter(|node| {
                    node.key.as_deref().is_some_and(|key| {
                        key.starts_with("tab-line-") && key[9..].parse::<u64>().is_ok()
                    }) && !node.exiting
                })
                .count()
        };
        settle(&mut window);
        let count = mounted(&window);
        assert!((1..100).contains(&count), "mounted {count} tabs");
        assert!(window.presented(&first_key).is_some());
        assert!(window.presented(&last_key).is_none());
        window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
        settle(&mut window);
        assert!(mounted(&window) < 100);
        let [_, top, _, height] = window.presented("tabs-scroll").unwrap().0;
        let [_, y, _, h] = window.presented(&last_key).unwrap().0;
        assert!(
            y >= top - 0.5 && y + h <= top + height + 0.5,
            "{top} {height} {y} {h}"
        );
        assert!(window.presented(&first_key).is_none());
        assert!(!window.state.tab_drag.row_in_view(first));
        press_center(&mut window, &last_key);
        assert_eq!(window.state.browser.active_tab().unwrap().id(), last);
        window.update(|_, tx| {
            tx.scroll_into_view_in("tabs-scroll", format!("tab-line-{}", first.raw()))
        });
        settle(&mut window);
        assert!(window.presented(&first_key).is_some());
    }
}
