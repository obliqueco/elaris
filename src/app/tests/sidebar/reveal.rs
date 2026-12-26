// SPDX-License-Identifier: GPL-3.0-only

//! The list scrolls to the active tab's row when that row changes or loses its place on screen.

use super::AppState;
use crate::shortcuts::Shortcut;
use crate::tab::{Tab, TabId};
use elaris_core::downloads::{Download, DownloadId, Request};
use elaris_core::settings::NewTabPosition;
use elaris_ui::{Env, GesturePhase, Runtime, WheelEvent};

/// Far more rows than the list mounts.
const TABS: usize = 120;

/// `state` with its space filled up with tabs, the first active, and their ids in order.
fn many_tabs(mut state: AppState) -> (AppState, Vec<TabId>) {
    for index in 1..TABS {
        state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    let tabs: Vec<_> = state.browser.space_tabs().map(Tab::id).collect();
    state.activate(tabs[0]);
    (state, tabs)
}

/// A second of frames, long enough for rows and the list to come to rest.
fn run(window: &mut Runtime<AppState>) {
    for _ in 0..60 {
        window.frame(1.0 / 60.0);
    }
}

/// A window that polls each frame, as the browser's does.
fn window(state: AppState) -> Runtime<AppState> {
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    window.poll = Some(crate::app::poll);
    run(&mut window);
    window
}

fn row(id: TabId) -> String {
    format!("tab-{}", id.raw())
}

fn row_top(window: &Runtime<AppState>, id: TabId) -> f32 {
    window.presented(&row(id)).unwrap().0[1]
}

/// Whether the whole of tab `id`'s row shows in the list.
fn in_view(window: &Runtime<AppState>, id: TabId) -> bool {
    let [_, top, _, height] = window.presented("tabs-scroll").unwrap().0;
    window
        .presented(&row(id))
        .is_some_and(|([_, y, _, h], ..)| y >= top - 0.5 && y + h <= top + height + 0.5)
}

fn select_last(window: &mut Runtime<AppState>) {
    window.update(|state, tx| crate::shortcuts::dispatch(state, Shortcut::SelectLastTab, tx));
}

/// Wheels the list all the way up.
fn wheel_to_top(window: &mut Runtime<AppState>) {
    let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.wheel(x, y, 50_000.0);
    run(window);
}

#[test]
fn the_list_goes_to_a_newly_active_tab_and_then_stays_where_it_is_put() {
    let (state, tabs) = many_tabs(AppState::new(Some("tab-0.example")));
    let mut window = window(state);
    let last = tabs[TABS - 1];

    select_last(&mut window);
    window.frame(0.0);
    assert!(in_view(&window, last));
    run(&mut window);

    wheel_to_top(&mut window);
    assert!(in_view(&window, tabs[0]));
    assert!(!in_view(&window, last));
}

/// Only a reveal builds a frame while no one sees the window, and it needs the new row in it.
#[test]
fn a_new_tab_at_the_end_of_the_list_is_scrolled_to() {
    for hidden in [false, true] {
        let mut state = AppState::new(Some("tab-0.example"));
        state.settings.new_tab_position = NewTabPosition::Bottom;
        let (state, _) = many_tabs(state);
        let mut window = window(state);
        if hidden {
            window.set_live_visible(false);
            run(&mut window);
        }

        // Not through `update`, which would build the frame itself.
        let new = window.state.open_tab_in_front("new.example").unwrap();
        run(&mut window);
        assert!(in_view(&window, new), "hidden: {hidden}");
    }
}

#[test]
fn a_restored_session_opens_at_its_active_tab() {
    let (mut state, tabs) = many_tabs(AppState::new(Some("tab-0.example")));
    state.activate(tabs[TABS - 1]);
    let mut restored = AppState::new(None);
    restored.restore_session(&state.session_snapshot());
    let active = restored.browser.active_tab().unwrap().id();

    let window = window(restored);
    assert!(in_view(&window, active));
}

#[test]
fn a_tab_chosen_while_the_sidebar_is_collapsed_shows_when_it_opens() {
    let (state, tabs) = many_tabs(AppState::new(Some("tab-0.example")));
    let mut window = window(state);
    let last = tabs[TABS - 1];

    window.update(crate::ui::toggle_sidebar);
    run(&mut window);
    assert!(window.presented("tabs-scroll").is_none());
    select_last(&mut window);
    run(&mut window);
    window.update(crate::ui::toggle_sidebar);
    run(&mut window);
    assert!(in_view(&window, last));
}

#[test]
fn another_space_does_not_take_the_offset_of_the_list_left() {
    let mut state = AppState::new(Some("tab-0.example"));
    let home = state.browser.spaces().first();
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(work);
    let (mut state, work_tabs) = many_tabs(state);
    state.browser.focus_space(home);
    let (state, tabs) = many_tabs(state);
    let mut window = window(state);
    let top = row_top(&window, tabs[0]);
    select_last(&mut window);
    run(&mut window);

    window.update(|state, tx| state.switch_space(work, tx));
    run(&mut window);
    assert!((row_top(&window, work_tabs[0]) - top).abs() < 0.5);
}

#[test]
fn the_active_row_stays_in_view_as_the_list_gets_shorter() {
    let (state, tabs) = many_tabs(AppState::new(Some("tab-0.example")));
    let mut window = window(state);
    let last = tabs[TABS - 1];
    select_last(&mut window);
    run(&mut window);
    let height = |window: &Runtime<AppState>| window.presented("tabs-scroll").unwrap().0[3];

    let before = height(&window);
    window.update(|state, _| {
        let url = "https://files.example/archive.zip";
        let id = DownloadId::next().unwrap();
        let download = Download::pending(id, &Request::new(url), url.to_owned());
        state.browser.seed_download(download);
    });
    run(&mut window);
    assert!(height(&window) < before - 10.0, "a download takes height");
    assert!(in_view(&window, last));

    // Nothing else may wake a window that has been made shorter.
    let before = height(&window);
    window.set_viewport((960.0, 500.0), 1.0);
    for _ in 0..2 {
        window.frame(1.0 / 60.0);
    }
    assert!(height(&window) < before - 10.0);
    assert!(in_view(&window, last));
}

/// A window on a list that keeps every row, then on a virtual one, at the end with the last tab
/// active, and that tab.
fn at_the_end() -> [(Runtime<AppState>, TabId); 2] {
    [40, TABS].map(|count| {
        let mut state = AppState::new(Some("tab-0.example"));
        for index in 1..count {
            let url = format!("tab-{index}.example");
            state.browser.open_tab(&url).unwrap();
        }
        let last = state.browser.space_tabs().last().unwrap().id();
        state.activate(last);
        let window = window(state);
        assert!(in_view(&window, last));
        (window, last)
    })
}

#[test]
fn the_active_row_stays_in_view_while_the_window_is_dragged_shorter() {
    for steps in [1, 2, 5, 6] {
        for (mut window, last) in at_the_end() {
            for step in 1..=steps {
                window.set_viewport((960.0, 640.0 - 20.0 * step as f32), 1.0);
                window.frame(1.0 / 60.0);
            }
            run(&mut window);
            assert!(in_view(&window, last), "{steps} steps");
        }
    }
}

#[test]
fn a_list_scrolled_in_the_frame_that_makes_it_shorter_stays_where_it_was_put() {
    for (mut window, _) in at_the_end() {
        let offset = |window: &Runtime<AppState>| window.state.tab_drag.scroll_live().get()[0];
        let before = offset(&window);
        let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        window.pointer_move(x, y);
        run(&mut window);

        window.wheel(x, y, 40.0);
        window.set_viewport((960.0, 600.0), 1.0);
        run(&mut window);
        assert!(window.presented("tabs-scroll").unwrap().0[3] < h - 10.0);
        assert!((offset(&window) - (before - 40.0)).abs() < 1.0);
    }
}

/// The row of a tab in a collapsed folder is gone, so its header stands for it.
#[test]
fn a_list_scrolled_away_from_a_collapsed_folder_stays_as_it_gets_shorter() {
    let mut state = AppState::new(Some("tab-0.example"));
    // Too few for the list to be a virtual one.
    for index in 1..40 {
        state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    let tabs: Vec<_> = state.browser.space_tabs().map(Tab::id).collect();
    let folder = state.browser.create_folder(&[tabs[20]], "Work").unwrap();
    state.activate(tabs[20]);
    let mut window = window(state);
    assert!(in_view(&window, tabs[20]));
    window.update(move |state, _| state.toggle_folder(folder));
    run(&mut window);
    assert!(window.presented(&row(tabs[20])).is_none());

    wheel_to_top(&mut window);
    let top = row_top(&window, tabs[0]);
    window.set_viewport((960.0, 500.0), 1.0);
    run(&mut window);
    assert!((row_top(&window, tabs[0]) - top).abs() < 0.5);
}

#[test]
fn a_list_scrolled_by_a_drag_stays_as_it_gets_shorter() {
    let (state, tabs) = many_tabs(AppState::new(Some("tab-0.example")));
    let mut window = window(state);
    let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
    let [_, start, _, row_height] = window.presented(&row(tabs[1])).unwrap().0;
    let (x, start) = (x + w / 2.0, start + row_height / 2.0);
    window.pointer_move(x, start);
    window.pointer_down(x, start);
    window.frame(0.0);
    window.pointer_move(x, y + h - 1.0);
    run(&mut window);
    assert!(window.state.tab_drag.is_dragging());
    assert!(!in_view(&window, tabs[0]));

    // Over the page, where the drag scrolls nothing.
    window.pointer_move(700.0, y + h / 2.0);
    window.set_viewport((960.0, 500.0), 1.0);
    run(&mut window);
    let offset = window.state.tab_drag.scroll_live().get()[0];
    window.cancel_pointer();
    run(&mut window);
    assert!(!window.state.tab_drag.drag_over());
    assert!((window.state.tab_drag.scroll_live().get()[0] - offset).abs() < 0.5);
}

fn pad(dx: f32, phase: GesturePhase) -> WheelEvent {
    WheelEvent::new(dx, 0.0)
        .phase(phase)
        .precise(true)
        .at(100.0, 300.0)
}

/// The pages drawn beside the list show the rows the list itself did or will, so neither jumps
/// when one takes the other's place part-way through the slide.
#[test]
fn swiping_between_spaces_keeps_each_list_where_it_is() {
    let mut state = AppState::new(Some("tab-0.example"));
    let home = state.browser.spaces().first();
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    let (state, tabs) = many_tabs(state);
    let mut window = window(state);
    let last = tabs[TABS - 1];
    select_last(&mut window);
    run(&mut window);
    let ghost_top = |window: &Runtime<AppState>| {
        let ghost = format!("ghost-{}", last.raw());
        window.presented(&ghost).unwrap().0[1]
    };

    let left = row_top(&window, last);
    window.update(|state, tx| state.switch_space(work, tx));
    window.frame(0.0);
    // The page's spacing differs by a few points from the list's.
    assert!((ghost_top(&window) - left).abs() < crate::ui::theme::ROW_HEIGHT / 2.0);
    run(&mut window);

    // One event has no flick velocity. At half-speed tracking, this moves the page 60%.
    let travel = window.state.sidebar.width * 1.2;
    window.wheel_event(pad(travel, GesturePhase::Began));
    window.frame(1.0 / 60.0);
    let held = ghost_top(&window);
    window.wheel_event(pad(0.0, GesturePhase::Ended));
    window.frame(0.0);
    assert_eq!(window.state.browser.active_space(), home);
    assert!(in_view(&window, last));
    assert!((row_top(&window, last) - held).abs() < 1.0);
}

/// An abandoned swipe leaves its side behind, and a jump can put another space on that side.
#[test]
fn a_second_swipe_to_the_same_side_scrolls_the_space_it_pulls_in() {
    let mut state = AppState::new(Some("tab-0.example"));
    let home = state.browser.spaces().first();
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    let far = state
        .browser
        .create_space("Far", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(work);
    let jump = state.browser.open_tab("work.example").unwrap();
    state.browser.focus_space(far);
    let (mut state, tabs) = many_tabs(state);
    let last = *tabs.last().unwrap();
    state.activate(last);
    state.browser.focus_space(home);
    let mut window = window(state);
    let pull = -window.state.sidebar.width * 0.2;

    window.wheel_event(pad(pull, GesturePhase::Began));
    window.frame(1.0 / 60.0);
    window.wheel_event(pad(0.0, GesturePhase::Ended));
    run(&mut window);
    assert_eq!(window.state.browser.active_space(), home);

    window.update(|state, _| state.activate(jump));
    run(&mut window);
    assert_eq!(window.state.browser.active_space(), work);

    window.wheel_event(pad(pull, GesturePhase::Began));
    window.frame(1.0 / 60.0);
    let [_, top, _, height] = window.presented("space-ghost").unwrap().0;
    let ghost = format!("ghost-{}", last.raw());
    let [_, y, _, h] = window.presented(&ghost).unwrap().0;
    assert!(y >= top - 0.5 && y + h <= top + height + 0.5);
}
