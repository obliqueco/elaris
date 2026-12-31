// SPDX-License-Identifier: GPL-3.0-only

//! The tab list comes back where it was left: after another space, a page or a fold.

use super::AppState;
use crate::tab::{Tab, TabId, TabSection};
use elaris_core::settings::SidebarSide;
use elaris_session::spaces::SpaceId;
use elaris_ui::{Env, GesturePhase, Runtime, WheelEvent};

const TABS: usize = 120;

fn run(window: &mut Runtime<AppState>) {
    for _ in 0..60 {
        window.frame(1.0 / 60.0);
    }
}

fn window(state: AppState) -> Runtime<AppState> {
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    window.poll = Some(crate::app::poll);
    run(&mut window);
    window
}

fn fill(state: &mut AppState, name: &str) -> Vec<TabId> {
    for index in 0..TABS {
        let url = format!("{name}-{index}.example");
        state.browser.open_tab(&url).unwrap();
    }
    state.browser.space_tabs().map(Tab::id).collect()
}

/// A window on the first of two spaces with long lists, and both spaces' tabs.
fn two_spaces() -> (Runtime<AppState>, [(SpaceId, Vec<TabId>); 2]) {
    let shared = crate::profiles::ProfileShared::detached();
    let mut state = AppState::new_in(&shared, Some("tab-0.example"));
    let home = state.browser.spaces().first();
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(work);
    let work_tabs = fill(&mut state, "work");
    state.browser.focus_space(home);
    let home_tabs = fill(&mut state, "home");
    (window(state), [(home, home_tabs), (work, work_tabs)])
}

fn offset(window: &Runtime<AppState>) -> f32 {
    window.state.tab_drag.scroll_live().get()[0]
}

fn row_top(window: &Runtime<AppState>, id: TabId) -> Option<f32> {
    Some(window.presented(&format!("tab-{}", id.raw()))?.0[1])
}

fn in_view(window: &Runtime<AppState>, id: TabId) -> bool {
    let [_, top, _, height] = window.presented("tabs-scroll").unwrap().0;
    window
        .presented(&format!("tab-{}", id.raw()))
        .is_some_and(|([_, y, _, h], ..)| y >= top - 0.5 && y + h <= top + height + 0.5)
}

fn scroll_to(window: &mut Runtime<AppState>, y: f32) {
    window.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, y));
    run(window);
    assert!((offset(window) - y).abs() < 0.5);
}

fn switch(window: &mut Runtime<AppState>, space: SpaceId) {
    window.update(|state, tx| state.switch_space(space, tx));
    run(window);
}

/// Activates tab 60 and leaves it in the middle of the list.
fn settle_mid_list(window: &mut Runtime<AppState>, tabs: &[TabId]) -> f32 {
    window.update(|state, _| state.activate(tabs[60]));
    run(window);
    let y = offset(window) + 150.0;
    scroll_to(window, y);
    assert!(in_view(window, tabs[60]));
    y
}

/// Swipes a page and a bit past the threshold and lifts. The top `tab` had in the preview.
fn swipe(window: &mut Runtime<AppState>, side: f32, tab: TabId) -> f32 {
    let at = window.presented("tabs-scroll").unwrap().0;
    let pad = |dx, phase| {
        WheelEvent::new(dx, 0.0)
            .phase(phase)
            .precise(true)
            .at(at[0] + 100.0, 300.0)
    };
    let travel = window.state.sidebar.width * 1.2;
    window.wheel_event(pad(-side * travel, GesturePhase::Began));
    window.frame(1.0 / 60.0);
    let ghost = format!("ghost-{}", tab.raw());
    let top = window
        .presented(&ghost)
        .map_or(f32::NAN, |found| found.0[1]);
    window.wheel_event(pad(0.0, GesturePhase::Ended));
    window.frame(0.0);
    top
}

#[test]
fn a_space_comes_back_where_its_list_was_left() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for reduced in [false, true] {
            let (mut window, [(home, tabs), (work, work_tabs)]) = two_spaces();
            window.set_system_reduced_motion(reduced);
            window.update(|state, _| state.set_sidebar_side(side));
            run(&mut window);
            let y = settle_mid_list(&mut window, &tabs);
            switch(&mut window, work);
            let work_y = settle_mid_list(&mut window, &work_tabs) + 40.0;
            scroll_to(&mut window, work_y);
            // From the first frame, not only once the list settles.
            window.update(|state, tx| state.switch_space(home, tx));
            window.frame(0.0);
            assert!((offset(&window) - y).abs() < 0.5, "{}", offset(&window));
            run(&mut window);
            assert!((offset(&window) - y).abs() < 0.5, "{}", offset(&window));
            switch(&mut window, work);
            assert!((offset(&window) - work_y).abs() < 0.5);
        }
    }
}

#[test]
fn a_swipe_previews_the_list_where_it_opens() {
    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    let y = settle_mid_list(&mut window, &tabs);
    switch(&mut window, work);
    let previewed = swipe(&mut window, -1.0, tabs[60]);
    assert_eq!(window.state.browser.active_space(), home);
    let landed = row_top(&window, tabs[60]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
    run(&mut window);
    assert!((offset(&window) - y).abs() < 0.5);
}

#[test]
fn a_swipe_keeps_the_active_row_still_after_earlier_tabs_close() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    settle_mid_list(&mut window, &tabs);
    let row = row_top(&window, tabs[60]).unwrap();
    switch(&mut window, work);
    window.update(|state, _| {
        for tab in &tabs[10..13] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    let previewed = swipe(&mut window, -1.0, tabs[60]);
    assert!((previewed - row).abs() < 1.0, "{previewed} vs {row}");
    let landed = row_top(&window, tabs[60]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
    run(&mut window);
    assert!((row_top(&window, tabs[60]).unwrap() - row).abs() < 1.0);
}

/// The preview shows folders flat, which is no reason for the active tab to jump as it lands.
#[test]
fn a_swipe_keeps_the_active_tab_still_below_a_collapsed_folder() {
    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    let folder = &tabs[10..20];
    let folder = window.state.browser.create_folder(folder, "Work").unwrap();
    window.update(|state, _| state.toggle_folder(folder));
    run(&mut window);
    let y = settle_mid_list(&mut window, &tabs);
    switch(&mut window, work);
    let previewed = swipe(&mut window, -1.0, tabs[60]);
    assert_eq!(window.state.browser.active_space(), home);
    let landed = row_top(&window, tabs[60]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
    run(&mut window);
    assert!((offset(&window) - y).abs() < 0.5);
}

/// The space then opens at its first tab, where the list was for it, and so does the preview.
#[test]
fn a_swipe_previews_the_tab_that_stands_in_for_a_closed_one() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    settle_mid_list(&mut window, &tabs);
    switch(&mut window, work);
    window.update(|state, _| state.browser.close_tab(tabs[60]));
    run(&mut window);
    let previewed = swipe(&mut window, -1.0, tabs[0]);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), tabs[0]);
    let landed = row_top(&window, tabs[0]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
}

#[test]
fn a_swipe_reveals_a_replacement_tab_below_the_destination_favourites() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| {
        state.set_separate_favourites(true);
        state
            .browser
            .move_tab_to(tabs[0], TabSection::Favourite, 0)
            .unwrap();
    });
    run(&mut window);
    settle_mid_list(&mut window, &tabs);
    assert!(!in_view(&window, tabs[1]));
    let top = window.presented("tabs-scroll").unwrap().0[1];
    switch(&mut window, work);
    assert!(top > window.presented("tabs-scroll").unwrap().0[1]);
    window.update(|state, _| state.browser.close_tab(tabs[60]));
    run(&mut window);
    // The first regular tab has never been active, so it needs a reveal from deep in the list.
    let previewed = swipe(&mut window, -1.0, tabs[1]);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), tabs[1]);
    let landed = row_top(&window, tabs[1]).unwrap();
    assert!((previewed - top).abs() < 1.0, "{previewed} vs {top}");
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
    run(&mut window);
    assert!((row_top(&window, tabs[1]).unwrap() - previewed).abs() < 1.0);
}

#[test]
fn a_swipe_reveals_the_first_pinned_tile_when_a_distant_tile_closed() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| {
        state.set_pinned_tabs_grid(true);
        for (index, tab) in tabs[1..101].iter().enumerate() {
            state
                .browser
                .move_tab_to(*tab, TabSection::Pinned, index)
                .unwrap();
        }
        state.activate(tabs[100]);
    });
    run(&mut window);
    assert!(in_view(&window, tabs[100]));
    assert!(!in_view(&window, tabs[1]));
    switch(&mut window, work);
    window.update(|state, _| state.browser.close_tab(tabs[100]));
    run(&mut window);
    let previewed = swipe(&mut window, -1.0, tabs[1]);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), tabs[1]);
    let landed = row_top(&window, tabs[1]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
}

#[test]
fn a_pinned_split_keeps_its_own_preview_row_and_reveals_either_pane() {
    // A preceding tile adds a gap above the split inside its holder.
    for first in [0, 1] {
        let (mut window, [(home, tabs), (work, _)]) = two_spaces();
        let (leader, pane, following) = (tabs[first], tabs[first + 1], tabs[first + 2]);
        window.update(|state, _| {
            state.sidebar.width = 192.0;
            state.set_pinned_tabs_grid(true);
            for (index, &tab) in tabs[..100].iter().enumerate() {
                state
                    .browser
                    .move_tab_to(tab, TabSection::Pinned, index)
                    .unwrap();
            }
            state.activate(leader);
            state.place_split_tab(pane, 1);
            state.activate(tabs[99]);
        });
        run(&mut window);
        assert!(!in_view(&window, pane));
        switch(&mut window, work);
        window.update(|state, _| state.browser.remember_space_tab(home, pane));
        let previewed = swipe(&mut window, -1.0, pane);
        assert_eq!(window.state.browser.active_tab().unwrap().id(), pane);
        let landed = row_top(&window, pane).unwrap();
        assert!((previewed - landed).abs() < 1.0, "{previewed} vs {landed}");
        run(&mut window);
        let next = row_top(&window, following).unwrap();
        assert!(next > landed);
        switch(&mut window, work);
        let previewed = swipe(&mut window, -1.0, following);
        assert!((previewed - next).abs() < 1.0, "{previewed} vs {next}");
        assert!((row_top(&window, following).unwrap() - previewed).abs() < 1.0);
    }
}

#[test]
fn a_swipe_in_a_window_that_got_smaller_previews_the_active_tab() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let row = row_top(&window, tabs[60]).unwrap();
    assert!(row > 400.0, "{row}");
    switch(&mut window, work);
    window.set_viewport((960.0, 400.0), 1.0);
    run(&mut window);
    let previewed = swipe(&mut window, -1.0, tabs[60]);
    run(&mut window);
    assert!(in_view(&window, tabs[60]));
    let landed = row_top(&window, tabs[60]).unwrap();
    assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
}

/// The list of each space starts below its own favourites, however many the other one has.
#[test]
fn a_swipe_between_spaces_with_more_or_fewer_favourites_previews_the_list_where_it_opens() {
    for (home_favourites, work_favourites) in [(1, 9), (9, 1)] {
        for extra in [0.0, 1000.0] {
            let (mut window, [(home, tabs), (work, work_tabs)]) = two_spaces();
            window.update(|state, _| state.set_separate_favourites(true));
            for (space, tabs, count) in [
                (work, &work_tabs, work_favourites),
                (home, &tabs, home_favourites),
            ] {
                switch(&mut window, space);
                window.update(|state, _| {
                    for (index, tab) in tabs[..count].iter().enumerate() {
                        let favourite = TabSection::Favourite;
                        state.browser.move_tab_to(*tab, favourite, index).unwrap();
                    }
                });
                run(&mut window);
            }
            let y = settle_mid_list(&mut window, &tabs) + extra;
            scroll_to(&mut window, y);
            // The active tab, or one in the middle of the list once that is scrolled away.
            let shown: Vec<_> = tabs.iter().filter(|tab| in_view(&window, **tab)).collect();
            let tab = if extra == 0.0 {
                tabs[60]
            } else {
                assert!(!in_view(&window, tabs[60]));
                *shown[shown.len() / 2]
            };
            let list = window.presented("tabs-scroll").unwrap().0[1];
            switch(&mut window, work);
            let other = window.presented("tabs-scroll").unwrap().0[1];
            assert!((list - other).abs() > 20.0, "{list} vs {other}");
            let previewed = swipe(&mut window, -1.0, tab);
            assert_eq!(window.state.browser.active_space(), home);
            let landed_list = window.presented("tabs-scroll").unwrap().0[1];
            assert!((landed_list - list).abs() < 1.0, "{landed_list} vs {list}");
            let [_, top, _, height] = window.presented("favourites-divider").unwrap().0;
            let gap = landed_list - (top + height);
            assert!((gap - crate::ui::theme::SIDEBAR_GAP).abs() < 1.0, "{gap}");
            run(&mut window);
            let landed = row_top(&window, tab).unwrap();
            assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
            assert!((offset(&window) - y).abs() < 0.5);
        }
    }
}

#[test]
fn a_swipe_uses_the_favourites_left_after_tabs_close_in_another_space() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| {
        state.set_separate_favourites(true);
        for (index, &tab) in tabs[..9].iter().enumerate() {
            state
                .browser
                .move_tab_to(tab, TabSection::Favourite, index)
                .unwrap();
        }
    });
    run(&mut window);
    settle_mid_list(&mut window, &tabs);
    let before = row_top(&window, tabs[60]).unwrap();
    switch(&mut window, work);
    window.update(|state, _| {
        for &tab in &tabs[..8] {
            state.browser.close_tab(tab);
        }
    });
    run(&mut window);
    let previewed = swipe(&mut window, -1.0, tabs[60]);
    let landed = row_top(&window, tabs[60]).unwrap();
    assert!(landed < before - 1.0);
    assert!((previewed - landed).abs() < 1.0, "{previewed} vs {landed}");
}

#[test]
fn a_first_swipe_counts_a_favourite_split_as_one_tile() {
    let mut state = AppState::new(Some("home.example"));
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.set_separate_favourites(true);
    let tabs = fill(&mut state, "home");
    for (index, &tab) in tabs[..5].iter().enumerate() {
        state
            .browser
            .move_tab_to(tab, TabSection::Favourite, index)
            .unwrap();
    }
    state.activate(tabs[0]);
    state.place_split_tab(tabs[1], 1);
    state.activate(tabs[5]);
    state.browser.focus_space(work);
    state.browser.open_tab("work.example").unwrap();
    let mut window = window(state);
    let previewed = swipe(&mut window, -1.0, tabs[5]);
    let landed = row_top(&window, tabs[5]).unwrap();
    assert!((previewed - landed).abs() < 1.0, "{previewed} vs {landed}");
    run(&mut window);
    assert_eq!(
        window.presented("favourites-grid").unwrap().0[3],
        crate::ui::theme::FAVOURITE_TILE_HEIGHT
    );
}

#[test]
fn a_swipe_accounts_for_favourites_shared_only_within_a_profile() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| {
        let other = crate::profiles::other_profile_id();
        state.browser.add_profile(other, None);
        state.browser.set_space_profile(work, other);
        assert!(!state.browser.separate_favourites());
        state
            .browser
            .move_tab_to(tabs[0], TabSection::Favourite, 0)
            .unwrap();
    });
    run(&mut window);
    let middle = settle_mid_list(&mut window, &tabs);
    for (tab, y) in [(tabs[60], middle), (tabs[3], 0.0), (tabs[3], 20.0)] {
        window.update(|state, _| state.activate(tab));
        run(&mut window);
        scroll_to(&mut window, y);
        let row = row_top(&window, tab).unwrap();
        switch(&mut window, work);
        assert!(window.presented("favourites-grid").is_none());
        let previewed = swipe(&mut window, -1.0, tab);
        let landed = row_top(&window, tab).unwrap();
        assert!((previewed - row).abs() < 1.0, "{previewed} vs {row}");
        assert!((landed - previewed).abs() < 1.0, "{landed} vs {previewed}");
        run(&mut window);
        assert!((offset(&window) - y).abs() < 0.5);
    }
}

/// As a list scrolled by hand stays put, it also does across a visit to another space.
#[test]
fn a_list_left_scrolled_away_from_its_active_tab_comes_back_there() {
    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    settle_mid_list(&mut window, &tabs);
    scroll_to(&mut window, 400.0);
    assert!(!in_view(&window, tabs[60]));
    switch(&mut window, work);
    switch(&mut window, home);
    assert!((offset(&window) - 400.0).abs() < 0.5);
}

#[test]
fn a_tab_chosen_from_another_space_scrolls_its_list_only_as_far_as_it_needs() {
    let (mut window, [(_, tabs), (work, _)]) = two_spaces();
    let y = settle_mid_list(&mut window, &tabs);
    let [_, _, _, height] = window.presented("tabs-scroll").unwrap().0;
    for (tab, moves) in [(tabs[61], false), (tabs[100], true)] {
        switch(&mut window, work);
        // Not through `switch_space`, as a link or the tab switcher does.
        window.state.activate(tab);
        run(&mut window);
        assert!(in_view(&window, tab));
        assert_eq!((offset(&window) - y).abs() > 0.5, moves);
    }
    let [_, top, _, row] = window
        .presented(&format!("tab-{}", tabs[100].raw()))
        .unwrap()
        .0;
    let list = window.presented("tabs-scroll").unwrap().0[1];
    assert!((top + row - list - height).abs() < 1.0, "at the near edge");
}

#[test]
fn a_list_that_got_shorter_while_away_opens_at_its_end() {
    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| state.activate(tabs[0]));
    run(&mut window);
    scroll_to(&mut window, 3000.0);
    switch(&mut window, work);
    window.update(|state, _| {
        for tab in &tabs[30..] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    switch(&mut window, home);
    let [at, max] = window.state.tab_drag.scroll_live().get();
    assert!(max > 0.0 && (at - max).abs() < 0.5, "{at} of {max}");
}

#[test]
fn deleting_the_space_on_screen_goes_back_to_where_the_other_was() {
    let (mut window, [(home, tabs), (work, work_tabs)]) = two_spaces();
    window.update(|state, _| {
        state
            .browser
            .create_space("Personal", None, None, state.browser.active_profile())
            .unwrap();
    });
    let y = settle_mid_list(&mut window, &tabs);
    switch(&mut window, work);
    settle_mid_list(&mut window, &work_tabs);
    window.update(|state, _| {
        state.browser.delete_space(work).unwrap();
    });
    run(&mut window);
    assert_eq!(window.state.browser.active_space(), home);
    assert!((offset(&window) - y).abs() < 0.5, "{}", offset(&window));
}

#[test]
fn a_tab_moved_into_a_space_leaves_its_place_alone() {
    let (mut window, [(home, tabs), (work, work_tabs)]) = two_spaces();
    let y = settle_mid_list(&mut window, &tabs);
    switch(&mut window, work);
    window.update(|state, tx| state.move_tab_to_space(work_tabs[3], home, tx));
    run(&mut window);
    switch(&mut window, home);
    assert!((offset(&window) - y).abs() < 0.5, "{}", offset(&window));
}

/// The strip is one list for every space, so its active tab is always asked for.
#[test]
fn horizontal_tabs_still_show_the_active_tab_of_each_space() {
    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    window.update(|state, _| {
        state.settings.tab_layout = elaris_core::settings::TabLayout::Horizontal;
    });
    run(&mut window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    switch(&mut window, work);
    switch(&mut window, home);
    let [left, _, width, _] = window
        .presented(crate::ui::horizontal_tabs::SCROLL)
        .unwrap()
        .0;
    let key = crate::ui::horizontal_tabs::key(tabs[60]);
    let [x, _, w, _] = window.presented(&key).unwrap().0;
    assert!(x >= left - 0.5 && x + w <= left + width + 0.5);
}

/// New tabs open at the top, which takes the list there. The pages stay open above the tab, so
/// its row is what comes back to the same place.
#[test]
fn going_back_from_a_page_goes_back_to_where_the_list_was() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    let y = settle_mid_list(&mut window, &tabs);
    let row = row_top(&window, tabs[60]).unwrap();
    for page in ["elaris://history", "elaris://downloads"] {
        window.state.open_tab_in_front(page).unwrap();
        run(&mut window);
        assert!(offset(&window) < y / 2.0, "{}", offset(&window));
    }
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let back = row_top(&window, tabs[60]).unwrap();
    assert!((back - row).abs() < 1.0, "{back} vs {row}");
}

/// A list short enough to keep all its rows built says where they are a frame after a scroll.
#[test]
fn going_back_from_a_page_in_a_shorter_list_goes_back_to_where_it_was() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    window.update(|state, _| {
        for tab in &tabs[80..] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    settle_mid_list(&mut window, &tabs);
    let row = row_top(&window, tabs[60]).unwrap();
    window.state.open_tab_in_front("elaris://history").unwrap();
    run(&mut window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let back = row_top(&window, tabs[60]).unwrap();
    assert!((back - row).abs() < 1.0, "{back} vs {row}");
}

#[test]
fn returning_to_a_tab_remembers_the_row_being_left_too() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    let (a, b) = (tabs[20], tabs[60]);
    window.update(|state, _| state.activate(a));
    run(&mut window);
    window.update(|state, _| state.activate(b));
    run(&mut window);
    let before = row_top(&window, b).unwrap();
    window.update(|state, _| {
        for tab in &tabs[50..53] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    let moved = row_top(&window, b).unwrap();
    assert!(in_view(&window, b) && moved < before - 1.0);
    window.update(|state, _| state.activate(a));
    run(&mut window);
    assert!(!in_view(&window, b));
    window.update(|state, _| state.activate(b));
    run(&mut window);
    let back = row_top(&window, b).unwrap();
    assert!((back - moved).abs() < 1.0, "{back} vs {moved}");
}

/// Its row comes back to the same place although the list above it changed.
#[test]
fn going_back_to_a_tab_from_another_space_goes_back_to_where_its_row_was() {
    let (mut window, [(_, tabs), (work, work_tabs)]) = two_spaces();
    window.update(|state, _| state.set_separate_favourites(true));
    run(&mut window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let row = row_top(&window, tabs[60]).unwrap();
    let top = row - window.presented("tabs-scroll").unwrap().0[1];
    window.update(|state, _| state.activate(tabs[61]));
    run(&mut window);
    switch(&mut window, work);
    window.update(|state, _| {
        state
            .browser
            .move_tab_to(work_tabs[0], TabSection::Favourite, 0)
            .unwrap();
        for tab in &tabs[10..13] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    assert!(top > window.state.tab_drag.list_height());
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let back = row_top(&window, tabs[60]).unwrap();
    assert!((back - row).abs() < 1.0, "{back} vs {row}");
}

#[test]
fn going_back_to_a_pinned_tile_goes_back_to_where_it_was() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    window.update(|state, _| {
        state.set_pinned_tabs_grid(true);
        for (index, tab) in tabs[..100].iter().enumerate() {
            let pinned = TabSection::Pinned;
            state.browser.move_tab_to(*tab, pinned, index).unwrap();
        }
        state.activate(tabs[60]);
    });
    run(&mut window);
    let y = offset(&window) + 200.0;
    scroll_to(&mut window, y);
    assert!(in_view(&window, tabs[60]));
    let row = row_top(&window, tabs[60]).unwrap();
    window.update(|state, _| state.activate(tabs[110]));
    run(&mut window);
    window.update(|state, _| {
        for tab in &tabs[..10] {
            state.browser.close_tab(*tab);
        }
    });
    run(&mut window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    assert!(in_view(&window, tabs[60]));
    let back = row_top(&window, tabs[60]).unwrap();
    assert!((back - row).abs() < 1.0, "{back} vs {row}");
}

/// The old place of the row can be below the end of a list that got shorter.
#[test]
fn going_back_from_a_page_in_a_smaller_window_still_shows_the_tab() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    let row = row_top(&window, tabs[60]).unwrap();
    assert!(row > 400.0, "{row}");
    window.state.open_tab_in_front("elaris://history").unwrap();
    run(&mut window);
    window.set_viewport((960.0, 400.0), 1.0);
    run(&mut window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    assert!(in_view(&window, tabs[60]));
}

#[test]
fn a_list_scrolled_by_hand_on_a_page_does_not_go_back() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    let y = settle_mid_list(&mut window, &tabs);
    window.state.open_tab_in_front("elaris://history").unwrap();
    run(&mut window);
    let [x, top, w, h] = window.presented("tabs-scroll").unwrap().0;
    window.pointer_move(x + w / 2.0, top + h / 2.0);
    window.wheel(x + w / 2.0, top + h / 2.0, -(y + 100.0));
    run(&mut window);
    assert!(in_view(&window, tabs[60]));
    let put = offset(&window);
    window.update(|state, _| state.activate(tabs[60]));
    run(&mut window);
    assert!(
        (offset(&window) - put).abs() < 0.5,
        "{} vs {put}",
        offset(&window)
    );
}

#[test]
fn switching_spaces_while_collapsed_restores_the_row_once_when_reopened() {
    use crate::shortcuts::{Shortcut, dispatch};

    let (mut window, [(home, tabs), (work, _)]) = two_spaces();
    settle_mid_list(&mut window, &tabs);
    let row = row_top(&window, tabs[60]).unwrap();
    switch(&mut window, work);
    window.update(crate::ui::toggle_sidebar);
    run(&mut window);
    assert!(window.presented("tabs-scroll").is_none());
    window.update(|state, tx| {
        for tab in &tabs[10..30] {
            state.browser.close_tab(*tab);
        }
        dispatch(state, Shortcut::PreviousSpace, tx);
    });
    run(&mut window);
    assert_eq!(window.state.browser.active_space(), home);
    assert!(window.presented("tabs-scroll").is_none());
    window.update(crate::ui::toggle_sidebar);
    run(&mut window);
    assert!((row_top(&window, tabs[60]).unwrap() - row).abs() < 1.0);

    let [x, y, w, h] = window.presented("tabs-scroll").unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.wheel(x, y, 50_000.0);
    run(&mut window);
    assert!(in_view(&window, tabs[0]));
    assert!(!in_view(&window, tabs[60]));
}

#[test]
fn a_fold_or_a_hidden_sidebar_keeps_the_place() {
    let (mut window, [(_, tabs), _]) = two_spaces();
    let folder = &tabs[55..58];
    let folder = window.state.browser.create_folder(folder, "Work").unwrap();
    let y = settle_mid_list(&mut window, &tabs);
    let key = format!("folder-{}", folder.raw());
    let before = window.presented(&key).unwrap().0[1];
    for _ in 0..2 {
        super::click(&mut window, &key);
        run(&mut window);
        let top = window.presented(&key).unwrap().0[1];
        assert!((top - before).abs() < 0.5, "{top} vs {before}");
    }
    for _ in 0..2 {
        window.update(crate::ui::toggle_sidebar);
        run(&mut window);
    }
    assert!((offset(&window) - y).abs() < 0.5);
}
