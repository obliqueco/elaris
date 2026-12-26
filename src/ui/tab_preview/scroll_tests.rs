// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::tab::TabId;
use elaris_core::settings::{SidebarSide, TabLayout};
use elaris_ui::{Env, Runtime};

const TICK: f64 = 1.0 / 144.0;

fn window(layout: TabLayout, side: SidebarSide, reduced: bool) -> Runtime<AppState> {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(layout);
    state.settings.sidebar_side = side;
    for i in 1..180 {
        state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
    }
    state.activate(state.browser.tabs()[0].id());
    let mut window = Runtime::new(state, crate::ui::view, (1100.0, 820.0), Env::default());
    window.poll = Some(crate::app::poll);
    window.check_live_only(false);
    window.set_system_reduced_motion(reduced);
    window.set_wheel_glide(false);
    settle(&mut window);
    window
}

fn settle(window: &mut Runtime<AppState>) {
    for _ in 0..20 {
        window.frame(0.05);
    }
}

fn rect(window: &Runtime<AppState>, key: &str) -> [f32; 4] {
    window
        .presented(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .0
}

fn hover_row(window: &mut Runtime<AppState>, index: usize) -> (String, [f32; 2]) {
    let tab = &window.state.browser.tabs()[index];
    let key = crate::ui::sidebar::tabs::tab_key(&window.state, tab.id(), tab.section());
    let [x, y, w, h] = rect(window, &key);
    let point = [x + w / 2.0, y + h / 2.0];
    window.pointer_move(point[0], point[1]);
    window.frame(TICK);
    (key, point)
}

#[test]
fn preview_scrolls_in_the_same_frame_without_rebuilding_the_window() {
    for (layout, side, axis, reduced) in [
        (TabLayout::Vertical, SidebarSide::Left, 1, false),
        (TabLayout::Vertical, SidebarSide::Right, 1, true),
        (TabLayout::Horizontal, SidebarSide::Left, 0, false),
    ] {
        let mut window = window(layout, side, reduced);
        if axis == 0 {
            let [x, y, w, h] = rect(&window, crate::ui::horizontal_tabs::SCROLL);
            window.wheel_xy(x + w / 2.0, y + h / 2.0, -16.0, 0.0);
            settle(&mut window);
        }
        let (key, [x, y]) = hover_row(&mut window, 7);
        settle(&mut window);
        let start = rect(&window, &key)[axis];
        let before = window.stats.commits;
        let mut largest_lag = 0.0_f32;
        for _ in 0..12 {
            if axis == 1 {
                window.wheel(x, y, -1.0);
            } else {
                window.wheel_xy(x, y, -1.0, 0.0);
            }
            window.frame(TICK);
            let row = rect(&window, &key);
            let preview = rect(&window, "tab-preview");
            let center = |r: [f32; 4]| r[axis] + r[axis + 2] / 2.0;
            largest_lag = largest_lag.max((center(row) - center(preview)).abs());
        }
        let moved = start - rect(&window, &key)[axis];
        let commits = window.stats.commits - before;
        assert!(moved >= 10.0, "{layout:?}: moved {moved}");
        assert!(
            commits == 0 && largest_lag <= 0.5,
            "{layout:?} {side:?}: {commits} commits, lag {largest_lag}"
        );
    }
}

#[test]
fn a_fast_flick_across_icons_moves_the_close_badge_without_rebuilding() {
    use crate::ui::horizontal_tabs::key;
    use elaris_ui::WheelEvent;

    let mut window = window(TabLayout::Horizontal, SidebarSide::Left, false);
    window.set_wheel_glide(true);
    let badge = |window: &Runtime<AppState>, id: TabId| {
        let key = format!("close-{}", id.raw());
        let element = window
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key.as_str()))
            .unwrap();
        (element.scale, element.opacity)
    };
    let first = window.state.browser.tabs()[7].id();
    let before = window.stats.commits;
    let (_, [x, y]) = hover_row(&mut window, 7);
    for _ in 0..24 {
        window.frame(TICK);
    }
    assert!(badge(&window, first).0 > 0.99);
    for _ in 0..32 {
        window.wheel_event(WheelEvent::new(-16.0, 0.0).at(x, y).precise(true));
        window.frame(TICK);
    }
    for _ in 0..30 {
        window.frame(TICK);
    }
    let last = window
        .state
        .browser
        .tabs()
        .iter()
        .skip(17)
        .find(|tab| {
            let [left, _, width, _] = rect(&window, &key(tab.id()));
            (left..left + width).contains(&x)
        })
        .unwrap()
        .id();
    let (scale, opacity) = badge(&window, first);
    assert!(scale < 0.7 && opacity < 0.01);
    let (scale, opacity) = badge(&window, last);
    assert!(scale > 0.99 && opacity > 0.99);
    assert!(window.presented("tab-preview").is_none());
    assert_eq!(window.stats.commits, before);

    settle(&mut window);
    assert_eq!(hover::displayed(&window.state), Some(last));
    let [x, y, w, h] = rect(&window, &format!("close-{}", last.raw()));
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    settle(&mut window);
    assert!(window.state.browser.tab(last).is_none());
    assert!(window.state.browser.tab(first).is_some());
}

#[test]
fn overflow_updates_on_the_scrolling_frame_without_rebuilding() {
    use crate::ui::horizontal_tabs;
    let mut window = window(TabLayout::Horizontal, SidebarSide::Left, true);
    let grouped = [2, 3, 4].map(|i| window.state.browser.tabs()[i].id());
    window.update(|state, _| {
        state.activate(state.browser.tabs()[10].id());
        let folder = state.browser.create_folder(&grouped, "Work").unwrap();
        state.browser.set_folder_collapsed(folder, true);
    });
    settle(&mut window);
    let [x, y, w, h] = rect(&window, horizontal_tabs::SCROLL);
    let visible = |window: &Runtime<AppState>| {
        window
            .state
            .browser
            .tabs()
            .iter()
            .filter(|tab| {
                let key = tab
                    .folder()
                    .map(crate::ui::sidebar::tabs::folder_key)
                    .unwrap_or_else(|| horizontal_tabs::key(tab.id()));
                let [left, _, width, _] = rect(window, &key);
                left >= x - 0.5 && left + width <= x + w + 0.5
            })
            .map(Tab::id)
            .collect::<Vec<_>>()
    };
    let mut showing = visible(&window);
    assert!(grouped.iter().all(|id| showing.contains(id)));
    let before = window.stats.commits;
    let mut changes = 0;
    for delta in [-1.0, -16.0, 6.0] {
        for _ in 0..16 {
            window.wheel_xy(x + w / 2.0, y + h / 2.0, delta, 0.0);
            window.frame(TICK);
            let next = visible(&window);
            changes += usize::from(next.len() != showing.len());
            showing = next;
            let badge = format!("+{}", window.state.browser.tabs().len() - showing.len());
            let actual = window
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some("tab-overflow-count"))
                .and_then(|el| el.text);
            assert_eq!(actual.as_deref(), Some(badge.as_str()));
        }
    }
    window.frame(TICK);
    assert!(changes > 1);
    assert_eq!(window.stats.commits, before);

    let first = window.state.browser.tabs()[0].id();
    assert!(!showing.contains(&first));
    assert!(grouped.iter().all(|id| !showing.contains(id)));
    for key in ["tab-overflow", "tab-overflow-item0"] {
        let [x, y, w, h] = rect(&window, key);
        window.pointer_down(x + w / 2.0, y + h / 2.0);
        window.pointer_up(x + w / 2.0, y + h / 2.0);
        settle(&mut window);
    }
    assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(first));
    assert!(visible(&window).contains(&first));
}

#[test]
fn moving_to_another_tab_glides_but_reduced_motion_lands_immediately() {
    for reduced in [false, true] {
        let mut window = window(TabLayout::Vertical, SidebarSide::Left, reduced);
        hover_row(&mut window, 5);
        settle(&mut window);
        let from = rect(&window, "tab-preview")[1];
        hover_row(&mut window, 10);
        window.frame(hover::SWITCH_DELAY + TICK);
        window.frame(TICK);
        let during = rect(&window, "tab-preview")[1];
        settle(&mut window);
        let to = rect(&window, "tab-preview")[1];
        assert!(to > from + 100.0);
        if reduced {
            assert_eq!(during, to);
        } else {
            assert!(from < during && during < to, "{from} → {during} → {to}");
        }
    }
}
