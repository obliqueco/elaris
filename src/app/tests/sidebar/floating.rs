// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::settings::PageStyle;

/// Runs `seconds` of short frames, each polling the peek timer before it handles input as the
/// app does.
fn run(runtime: &mut elaris_ui::Runtime<AppState>, seconds: f64) {
    const FRAME: f64 = 0.01;
    runtime.poll = Some(crate::ui::settle_sidebar_peek);
    for _ in 0..(seconds / FRAME).round() as usize {
        runtime.frame(FRAME);
    }
}

/// Handles what is queued, then lets `seconds` pass with nothing happening.
fn wait(runtime: &mut elaris_ui::Runtime<AppState>, seconds: f64) {
    run(runtime, 0.02);
    runtime.frame(seconds);
    run(runtime, 0.02);
}

/// Tells the window and the app that it gained or lost focus, as the host does.
fn focus(runtime: &mut elaris_ui::Runtime<AppState>, focused: bool) {
    runtime.window_focus(focused);
    runtime.update(|state, tx| crate::app::on_window_focus(state, focused, tx));
}

fn collapsed(side: SidebarSide, toolbar: bool) -> AppState {
    let mut state = AppState::new(Some("one.example"));
    state.settings.sidebar_side = side;
    state.settings.collapsed_toolbar = toolbar;
    state.sidebar.collapsed = true;
    state
}

/// The x of a point `distance` in from the window edge the sidebar floats in from.
fn from_edge(side: SidebarSide, distance: f32) -> f32 {
    match side {
        SidebarSide::Left => distance,
        SidebarSide::Right => 960.0 - distance,
    }
}

fn set_fullscreen(state: &mut AppState, on: bool) {
    let tab = state.browser.active_tab().unwrap().id();
    let update = crate::engine::TabUpdate::WebFullscreen(on);
    state.browser.tab_mut(tab).unwrap().update(update);
}

/// Runs `test` with the sidebar on both sides, and the toolbar hidden and shown.
fn each_layout(test: impl Fn(SidebarSide, bool)) {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for toolbar in [false, true] {
            test(side, toolbar);
        }
    }
}

// Input sequences exercise both edges and toolbar states. Geometry tests cover all four layouts.
fn input_layouts(test: impl Fn(SidebarSide, bool)) {
    test(SidebarSide::Left, false);
    test(SidebarSide::Right, true);
}

#[test]
fn reaching_the_window_edge_floats_the_sidebar_in_at_once() {
    each_layout(|side, toolbar| {
        for distance in [2.0, 5.5] {
            let mut runtime = elaris_ui::Runtime::new(
                collapsed(side, toolbar),
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(0.0);
            // Wider than the token where the window's own resize band covers its edge.
            let zone = element_rect(&runtime, "sidebar-peek-zone").unwrap()[2];
            runtime.pointer_move(from_edge(side, zone + 0.5), 320.0);
            wait(&mut runtime, 1.0);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: just outside");

            runtime.pointer_move(from_edge(side, distance), 320.0);
            runtime.frame(0.0);
            assert!(runtime.state.sidebar.peeking, "{side:?}: {distance} in");
        }
    });
}

#[test]
fn dragging_from_the_page_to_the_window_edge_leaves_the_sidebar_hidden() {
    input_layouts(|side, toolbar| {
        let mut runtime = elaris_ui::Runtime::new(
            collapsed(side, toolbar),
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.pointer_move(480.0, 320.0);
        runtime.pointer_down(480.0, 320.0);
        assert!(runtime.pressing(), "the page holds the press");
        runtime.pointer_move(from_edge(side, 2.0), 320.0);
        wait(&mut runtime, 0.5);
        assert!(!runtime.state.sidebar.peeking, "{side:?}: held");

        runtime.pointer_up(from_edge(side, 2.0), 320.0);
        runtime.pointer_move(480.0, 320.0);
        runtime.frame(0.0);
        assert!(!runtime.state.sidebar.peeking, "{side:?}: released");
        runtime.pointer_move(from_edge(side, 2.0), 320.0);
        runtime.frame(0.0);
        assert!(runtime.state.sidebar.peeking, "{side:?}: back unpressed");
    });
}

#[test]
fn the_floating_sidebar_forgives_a_short_way_past_its_edge() {
    each_layout(|side, toolbar| {
        let mut runtime = peeking_runtime(collapsed(side, toolbar));
        let reach = runtime.state.page_inset() + runtime.state.sidebar.width;
        runtime.pointer_move(from_edge(side, reach + 7.0), 320.0);
        wait(&mut runtime, 1.0);
        assert!(runtime.state.sidebar.peeking, "{side:?}");

        runtime.pointer_move(from_edge(side, reach + 9.0), 320.0);
        run(&mut runtime, 0.1);
        assert!(runtime.state.sidebar.peeking, "{side:?}");
        run(&mut runtime, 0.1);
        assert!(!runtime.state.sidebar.peeking, "{side:?}");
    });
}

#[test]
fn the_floating_sidebar_forgives_a_short_way_onto_the_toolbar_above_it() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut runtime = peeking_runtime(collapsed(side, true));
        let top = element_rect(&runtime, "sidebar-peek").unwrap()[1];
        runtime.pointer_move(from_edge(side, 100.0), top - 7.0);
        wait(&mut runtime, 1.0);
        assert!(runtime.state.sidebar.peeking, "{side:?}");

        runtime.pointer_move(from_edge(side, 100.0), top - 9.0);
        run(&mut runtime, 0.1);
        assert!(runtime.state.sidebar.peeking, "{side:?}");
        run(&mut runtime, 0.1);
        assert!(!runtime.state.sidebar.peeking, "{side:?}");
    }
}

#[test]
fn a_short_slip_onto_the_page_never_moves_the_floating_sidebar() {
    input_layouts(|side, toolbar| {
        let mut runtime = peeking_runtime(collapsed(side, toolbar));
        let shown = runtime.presented("sidebar-peek").unwrap().0;
        for _ in 0..3 {
            for (x, seconds) in [(480.0, 0.1), (from_edge(side, 100.0), 0.4)] {
                runtime.pointer_move(x, 320.0);
                run(&mut runtime, seconds);
                assert!(runtime.state.sidebar.peeking, "{side:?}");
                assert_eq!(runtime.presented("sidebar-peek").unwrap().0, shown);
            }
        }
    });
}

#[test]
fn leaving_the_window_across_its_edge_keeps_the_floating_sidebar_until_the_pointer_returns() {
    each_layout(|side, toolbar| {
        let edge = from_edge(side, 1.0);
        for (from, stays) in [
            ([edge, 320.0], true),
            ([from_edge(side, 100.0), 320.0], true),
            ([from_edge(side, 2.0), 623.0], true),
            ([from_edge(side, 2.0), 624.0], false),
            ([from_edge(side, 4.0), 639.0], false),
            ([from_edge(side, 2.0), 632.0], false),
            ([from_edge(side, 100.0), 639.0], false),
            ([480.0, 320.0], false),
            ([from_edge(side, 959.0), 320.0], false),
        ] {
            for focused in [true, false] {
                let mut runtime = peeking_runtime(collapsed(side, toolbar));
                runtime.pointer_move(from[0], from[1]);
                runtime.pointer_leave();
                runtime.update(|state, _| state.browser.set_window_focus(focused));
                let exit = format!("{side:?} from {from:?}, focused: {focused}");
                run(&mut runtime, 0.1);
                assert!(runtime.state.sidebar.peeking, "{exit}");
                run(&mut runtime, 0.1);
                assert_eq!(runtime.state.sidebar.peeking, stays, "{exit}");
                if stays {
                    wait(&mut runtime, 10.0);
                    assert!(runtime.state.sidebar.peeking, "{exit}: no time limit");
                }
            }
        }
    });
}

#[test]
fn coming_back_to_the_floating_sidebar_keeps_it_and_to_the_page_closes_it() {
    input_layouts(|side, toolbar| {
        for back in [1.0, 100.0] {
            let mut runtime = peeking_runtime(collapsed(side, toolbar));
            let shown = runtime.presented("sidebar-peek").unwrap().0;
            runtime.pointer_move(from_edge(side, 1.0), 320.0);
            runtime.pointer_leave();
            wait(&mut runtime, 5.0);
            runtime.pointer_move(from_edge(side, back), 320.0);
            wait(&mut runtime, 1.0);
            assert!(runtime.state.sidebar.peeking, "{side:?}, {back} in");
            assert_eq!(runtime.presented("sidebar-peek").unwrap().0, shown);

            runtime.pointer_move(from_edge(side, 1.0), 320.0);
            runtime.pointer_leave();
            wait(&mut runtime, 5.0);
            runtime.pointer_move(480.0, 320.0);
            run(&mut runtime, 0.1);
            assert!(runtime.state.sidebar.peeking, "{side:?}: on the page");
            run(&mut runtime, 0.1);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: it closes");
        }
    });
}

#[test]
fn crossing_the_window_edge_too_fast_for_the_hot_zone_floats_the_sidebar_in() {
    each_layout(|side, toolbar| {
        for (from, crosses) in [
            ([from_edge(side, 8.0), 320.0], true),
            ([from_edge(side, 12.0), 320.0], false),
            ([from_edge(side, 952.0), 320.0], false),
            ([from_edge(side, 8.0), 8.0], false),
            ([from_edge(side, 8.0), 630.0], false),
            ([480.0, 1.0], false),
            ([480.0, 639.0], false),
        ] {
            let mut runtime = elaris_ui::Runtime::new(
                collapsed(side, toolbar),
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            let exit = format!("{side:?} from {from:?}");
            runtime.frame(0.0);
            runtime.pointer_move(480.0, 320.0);
            runtime.frame(0.0);
            // Both reach the window before its next frame.
            runtime.pointer_move(from[0], from[1]);
            runtime.pointer_leave();
            run(&mut runtime, 0.05);
            assert_eq!(runtime.state.sidebar.peeking, crosses, "{exit}");
            runtime.update(|state, _| state.browser.set_window_focus(false));
            wait(&mut runtime, 5.0);
            assert_eq!(runtime.state.sidebar.peeking, crosses, "{exit}");
            if !crosses {
                continue;
            }
            runtime.pointer_move(from_edge(side, 100.0), 320.0);
            wait(&mut runtime, 1.0);
            assert!(runtime.state.sidebar.peeking, "{exit}: back on it");
            runtime.pointer_move(480.0, 320.0);
            run(&mut runtime, 0.2);
            assert!(!runtime.state.sidebar.peeking, "{exit}: on the page");
            runtime.pointer_leave();
            wait(&mut runtime, 0.5);
            assert!(!runtime.state.sidebar.peeking, "{exit}: left elsewhere");
        }
    });
}

#[test]
fn losing_focus_opens_and_keeps_nothing_while_the_pointer_stays_in_the_window() {
    input_layouts(|side, toolbar| {
        let mut runtime = elaris_ui::Runtime::new(
            collapsed(side, toolbar),
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        // No resize band beside the strip that opens it, so the pointer rests clear of it.
        runtime.set_maximized(true);
        focus(&mut runtime, true);
        runtime.frame(0.0);
        runtime.pointer_move(480.0, 320.0);
        runtime.frame(0.0);
        runtime.pointer_move(from_edge(side, 8.0), 320.0);
        run(&mut runtime, 0.2);
        assert!(!runtime.state.sidebar.peeking, "{side:?}: resting");
        focus(&mut runtime, false);
        wait(&mut runtime, 0.4);
        assert!(!runtime.state.sidebar.peeking, "{side:?}: unfocused");

        let mut runtime = peeking_runtime(collapsed(side, toolbar));
        focus(&mut runtime, true);
        runtime.pointer_move(from_edge(side, 100.0), 320.0);
        run(&mut runtime, 0.2);
        focus(&mut runtime, false);
        wait(&mut runtime, 0.4);
        assert!(!runtime.state.sidebar.peeking, "{side:?}: it closes");
        runtime.pointer_leave();
        wait(&mut runtime, 0.4);
        assert!(
            !runtime.state.sidebar.peeking,
            "{side:?}: too far in to cross the edge once it is closed"
        );
    });
}

#[test]
fn crossing_the_window_edge_counts_whether_focus_goes_before_or_after() {
    input_layouts(|side, toolbar| {
        for (shown, from) in [(false, 8.0), (true, 1.0), (true, 100.0)] {
            for focus_first in [true, false] {
                // Both in one frame, or a few apart.
                for apart in [0.0, 0.05] {
                    let mut runtime = elaris_ui::Runtime::new(
                        collapsed(side, toolbar),
                        crate::ui::view,
                        (960.0, 640.0),
                        elaris_ui::Env::new(false, 1.0),
                    );
                    runtime.set_maximized(true);
                    focus(&mut runtime, true);
                    runtime.frame(0.0);
                    if shown {
                        runtime.pointer_move(from_edge(side, 2.0), 320.0);
                        wait(&mut runtime, 0.5);
                    }
                    runtime.pointer_move(from_edge(side, from), 320.0);
                    run(&mut runtime, 0.02);
                    assert_eq!(runtime.state.sidebar.peeking, shown);

                    if focus_first {
                        focus(&mut runtime, false);
                        run(&mut runtime, apart);
                        runtime.pointer_leave();
                    } else {
                        runtime.pointer_leave();
                        run(&mut runtime, apart);
                        focus(&mut runtime, false);
                    }
                    let exit = format!(
                        "{side:?}, shown: {shown}, from {from}, focus first: {focus_first}, {apart} apart"
                    );
                    wait(&mut runtime, 0.3);
                    assert!(runtime.state.sidebar.peeking, "{exit}");
                    wait(&mut runtime, 10.0);
                    assert!(runtime.state.sidebar.peeking, "{exit}: no time limit");
                    runtime.pointer_move(480.0, 320.0);
                    wait(&mut runtime, 0.3);
                    assert!(!runtime.state.sidebar.peeking, "{exit}: back on the page");
                }
            }
        }
    });
}

#[test]
fn dragging_out_across_the_window_edge_leaves_the_sidebar_hidden() {
    input_layouts(|side, toolbar| {
        let near = from_edge(side, 8.0);
        for pressed_at in [480.0, near] {
            let mut runtime = elaris_ui::Runtime::new(
                collapsed(side, toolbar),
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(0.0);
            runtime.pointer_move(pressed_at, 320.0);
            runtime.pointer_down(pressed_at, 320.0);
            if pressed_at != near {
                runtime.pointer_move(near, 320.0);
            }
            runtime.pointer_leave();
            wait(&mut runtime, 0.5);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: held");
            runtime.pointer_up(from_edge(side, -20.0), 320.0);
            wait(&mut runtime, 0.5);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: released");
        }
    });
}

#[test]
fn crossing_the_window_edge_opens_nothing_over_fullscreen_or_an_open_panel() {
    input_layouts(|side, toolbar| {
        for fullscreen in [true, false] {
            let mut state = collapsed(side, toolbar);
            if fullscreen {
                set_fullscreen(&mut state, true);
            } else {
                state.downloads_open = true;
            }
            let mut runtime = elaris_ui::Runtime::new(
                state,
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(0.0);
            runtime.pointer_move(from_edge(side, 8.0), 320.0);
            runtime.pointer_leave();
            wait(&mut runtime, 0.5);
            assert!(!runtime.state.sidebar.peeking, "{side:?}, {fullscreen}");
        }
    });
}

#[test]
fn a_sidebar_kept_by_an_exit_does_not_outlast_fullscreen_or_docking() {
    input_layouts(|side, toolbar| {
        for fullscreen in [true, false] {
            let mut runtime = peeking_runtime(collapsed(side, toolbar));
            runtime.pointer_move(from_edge(side, 1.0), 320.0);
            runtime.pointer_leave();
            wait(&mut runtime, 1.0);
            assert!(runtime.state.sidebar.peeking, "{side:?}, {fullscreen}");
            for on in [true, false] {
                runtime.update(|state, tx| {
                    if fullscreen {
                        set_fullscreen(state, on);
                    } else {
                        crate::ui::toggle_sidebar(state, tx);
                    }
                });
                wait(&mut runtime, 1.0);
                assert!(!runtime.state.sidebar.peeking, "{side:?}, {fullscreen}");
            }
            assert!(runtime.state.sidebar.collapsed);
            runtime.pointer_leave();
            wait(&mut runtime, 0.5);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: a stale leave");
        }
    });
}

#[test]
fn changing_sides_forgets_an_exit_across_the_old_side() {
    let choose: fn(&mut AppState, SidebarSide) = AppState::set_sidebar_side;
    // Chosen in another window, or by the profile of the space shown next.
    let adopt: fn(&mut AppState, SidebarSide) = |state, side| {
        let mut settings = state.settings.clone();
        settings.sidebar_side = side;
        state.prepare_chrome(&settings);
        state.settings = settings;
    };
    input_layouts(|side, toolbar| {
        let other = match side {
            SidebarSide::Left => SidebarSide::Right,
            SidebarSide::Right => SidebarSide::Left,
        };
        for change in [choose, adopt] {
            let mut runtime = elaris_ui::Runtime::new(
                collapsed(side, toolbar),
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            // No resize band beside the strip that opens it, so the pointer rests clear of it.
            runtime.set_maximized(true);
            runtime.frame(0.0);
            runtime.pointer_move(from_edge(side, 8.0), 320.0);
            run(&mut runtime, 0.2);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: resting");
            runtime.update(|state, _| change(state, other));
            runtime.pointer_leave();
            run(&mut runtime, 0.05);
            assert!(!runtime.state.sidebar.peeking, "{side:?}: opened");

            for left_first in [true, false] {
                let mut runtime = peeking_runtime(collapsed(side, toolbar));
                if left_first {
                    runtime.pointer_leave();
                    wait(&mut runtime, 1.0);
                    assert!(runtime.state.sidebar.peeking, "{side:?}: kept");
                }
                runtime.update(|state, _| change(state, other));
                if !left_first {
                    runtime.pointer_leave();
                }
                wait(&mut runtime, 1.0);
                assert!(
                    !runtime.state.sidebar.peeking,
                    "{side:?}: held, left first: {left_first}"
                );
            }
        }
    });
}

#[test]
fn coming_back_near_the_floating_sidebar_as_its_time_runs_out_keeps_it() {
    input_layouts(|side, toolbar| {
        // The frames around the deadline, one of which passes it before it hears the move.
        let mut kept = 0;
        for frames in 12..=18 {
            let mut runtime = peeking_runtime(collapsed(side, toolbar));
            let reach = runtime.state.page_inset() + runtime.state.sidebar.width;
            runtime.pointer_move(480.0, 320.0);
            run(&mut runtime, f64::from(frames) * 0.01);
            if !runtime.state.sidebar.peeking {
                break;
            }
            runtime.pointer_move(from_edge(side, reach + 6.0), 320.0);
            wait(&mut runtime, 0.4);
            assert!(runtime.state.sidebar.peeking, "{side:?}, {frames} frames");
            kept += 1;
        }
        assert!(
            (1..7).contains(&kept),
            "{side:?}: the deadline is among them"
        );
    });
}

#[test]
fn page_that_a_leaving_sidebar_has_uncovered_does_not_bring_it_back() {
    each_layout(|side, toolbar| {
        let mut runtime = peeking_runtime(collapsed(side, toolbar));
        let shown = runtime.presented("sidebar-peek").unwrap().0[0];
        runtime.pointer_move(480.0, 320.0);
        for _ in 0..60 {
            let x = runtime.presented("sidebar-peek").unwrap().0[0];
            if (x - shown).abs() > 150.0 {
                break;
            }
            run(&mut runtime, 0.01);
        }
        assert!(!runtime.state.sidebar.peeking, "{side:?}");
        assert!(element_rect(&runtime, "sidebar-peek").is_some(), "{side:?}");

        runtime.pointer_move(from_edge(side, 200.0), 320.0);
        run(&mut runtime, 0.05);
        assert!(!runtime.state.sidebar.peeking, "{side:?}");
        run(&mut runtime, 1.0);
        assert!(element_rect(&runtime, "sidebar-peek").is_none(), "{side:?}");
    });
}

#[test]
fn a_leaving_sidebar_turns_back_from_where_it_is() {
    each_layout(|side, toolbar| {
        let mut runtime = peeking_runtime(collapsed(side, toolbar));
        let x = |runtime: &elaris_ui::Runtime<AppState>| {
            runtime.presented("sidebar-peek").unwrap().0[0]
        };
        let shown = x(&runtime);
        runtime.pointer_move(480.0, 320.0);
        for _ in 0..30 {
            if runtime.state.sidebar.peeking {
                run(&mut runtime, 0.01);
            }
        }
        assert!(!runtime.state.sidebar.peeking, "{side:?}: it starts out");
        run(&mut runtime, 0.05);
        assert!(x(&runtime) != shown, "{side:?}: it is on its way out");

        runtime.pointer_move(from_edge(side, 2.0), 320.0);
        let away: Vec<f32> = (0..60)
            .map(|_| {
                run(&mut runtime, 0.01);
                (x(&runtime) - shown).abs()
            })
            .collect();
        // The spring carries its speed into the turn, so it slows down before coming back.
        let turn = (0..away.len())
            .max_by(|&a, &b| away[a].total_cmp(&away[b]))
            .unwrap();
        assert!(turn < 8, "{side:?}: it turns at once, {away:?}");
        assert!(away[turn] < 260.0, "{side:?}: before it is gone, {away:?}");
        assert!(
            away[turn..].windows(2).all(|pair| pair[1] <= pair[0] + 0.5),
            "{side:?}: and comes straight back, {away:?}"
        );
        assert!(runtime.state.sidebar.peeking, "{side:?}");
        assert!(away[59] < 0.5, "{side:?}: it is back");
    });
}

#[test]
fn floating_sidebar_closes_when_the_pointer_crosses_the_page_and_leaves_before_a_frame() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    runtime.pointer_move(1.0, 320.0);
    runtime.frame(0.0);

    runtime.pointer_move(480.0, 320.0);
    runtime.pointer_leave();
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.2);
    assert!(element_rect(&runtime, "sidebar-peek").is_none());
}

#[test]
fn a_tab_name_field_keeps_the_floating_sidebar_open_until_it_closes() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    runtime.update(|state, tx| {
        let tab = state.browser.active_tab().unwrap().id();
        state.start_tab_rename(tab, tx);
    });
    runtime.pointer_move(480.0, 320.0);
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.2);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());

    runtime.update(|state, _| state.cancel_tab_rename());
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.2);
    assert!(element_rect(&runtime, "sidebar-peek").is_none());
}

#[test]
fn a_floating_sidebar_leaves_an_inactive_window() {
    let mut runtime = peeking_runtime(collapsed(SidebarSide::Left, false));
    runtime.pointer_move(480.0, 320.0);
    runtime.frame(0.0);
    runtime.set_live_visible(false);
    runtime.update(|state, tx| {
        crate::app::poll(state, tx.clock(), tx);
        assert_eq!(state.window_active, Some(false));
        assert!(crate::app::poll(state, tx.clock() + 1.0, tx), "it redraws");
        assert!(!state.sidebar.peeking);
    });
}

#[test]
fn a_collapsed_sidebar_floats_over_the_page_while_the_pointer_is_on_its_edge() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.collapsed_toolbar = true;
    state.sidebar.collapsed = true;
    let tab = state.browser.active_tab().unwrap().id();
    let row = format!("tab-{}", tab.raw());
    let mut runtime = peeking_runtime(state);

    let panel = element_rect(&runtime, "sidebar-peek").expect("the sidebar floats in");
    assert!(element_rect(&runtime, "sidebar-peek-header").is_none());
    let inset = runtime.state.page_inset();
    assert_eq!(
        [panel[0], panel[1]],
        [inset, crate::ui::theme::HORIZONTAL_STRIP_HEIGHT],
        "the floating sidebar starts directly below the visible toolbar"
    );
    let body = element_rect(&runtime, "sidebar-body").unwrap();
    assert_eq!(body[1] - panel[1], crate::ui::theme::SIDEBAR_PAGE_PADDING);
    let row_rect = element_rect(&runtime, &row).expect("its tabs float with it");
    assert!(row_rect[0] >= panel[0] && row_rect[0] + row_rect[2] <= panel[0] + panel[2]);

    runtime.pointer_move(800.0, 320.0);
    runtime.frame(0.05);
    runtime.update_if(|state, tx| crate::ui::settle_sidebar_peek(state, tx.clock(), tx));
    runtime.frame(0.0);
    assert!(
        element_rect(&runtime, "sidebar-peek").is_some(),
        "a slip off its edge keeps it"
    );
    settle_peek(&mut runtime, crate::ui::theme::SIDEBAR_PEEK_KEEP);
    assert!(element_rect(&runtime, "sidebar-peek").is_none());
    assert!(element_rect(&runtime, "sidebar-peek-zone").is_some());
}

#[test]
fn a_floating_sidebar_covers_the_pages_corners_at_the_window_edge() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for style in [PageStyle::Card, PageStyle::EdgeToEdge] {
            let mut state = AppState::new(Some("one.example"));
            state.settings.sidebar_side = side;
            state.settings.page_style = style;
            state.settings.collapsed_toolbar = false;
            state.sidebar.collapsed = true;
            let page_radius = state.page_radius();
            let mut runtime = peeking_runtime(state);
            // Native glass on macOS is translucent by design; this measures the opaque panel.
            runtime.set_system_reduced_transparency(true);
            runtime.frame(1.0);
            runtime.frame(1.0);
            let panel = runtime.capture_subtree_pixels("sidebar-peek").unwrap();
            let (width, height) = panel.size();
            let rgba = panel.rgba();
            // `x` counts in from the window's edge, `y` from the top or bottom.
            let alpha = |x: u32, y: u32, bottom: bool| {
                let x = if side == SidebarSide::Right {
                    width - 1 - x
                } else {
                    x
                };
                let y = if bottom { height - 1 - y } else { y };
                f32::from(rgba[((y * width + x) * 4 + 3) as usize]) / 255.0
            };
            for bottom in [false, true] {
                for (x, y) in (0..24).flat_map(|x| (0..24).map(move |y| (x, y))) {
                    let from_center = |at: u32| (page_radius - at as f32 - 0.5).max(0.0);
                    let page =
                        (page_radius + 0.5 - from_center(x).hypot(from_center(y))).clamp(0.0, 1.0);
                    let showing = page * (1.0 - alpha(x, y, bottom));
                    assert!(
                        showing < 0.02,
                        "{side:?} {style:?}: {showing} of the page shows at {x}, {y}, bottom {bottom}"
                    );
                }
                assert!(
                    alpha(width - 1, 0, bottom) < 0.02,
                    "{side:?} {style:?}: the corners over the page stay round"
                );
            }
        }
    }
}

#[test]
fn a_floating_sidebar_leaves_out_the_buttons_its_toolbar_shows() {
    let mut state = AppState::new(Some("one.example"));
    state
        .settings
        .toolbar
        .end
        .push(elaris_core::settings::ToolbarItem::Settings);
    state.settings.collapsed_toolbar = true;
    state.settings.hide_idle_downloads_button = false;
    state.sidebar.collapsed = true;
    let runtime = peeking_runtime(state);
    let labelled = |label: &str| {
        runtime
            .elements()
            .into_iter()
            .filter(|item| !item.exiting && item.role == "button")
            .filter(|item| item.label.as_deref() == Some(label))
            .count()
    };
    assert_eq!(labelled("Downloads"), 1);
    assert_eq!(labelled("Browser menu"), 1);
    let panel = element_rect(&runtime, "sidebar-peek").unwrap();
    let settings = element_rect(&runtime, "sidebar-settings").expect("the sidebar keeps Settings");
    assert!(settings[0] >= panel[0] && settings[0] + settings[2] <= panel[0] + panel[2]);
}

#[test]
fn a_floating_sidebar_stays_while_something_it_opened_is_open() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    runtime.update(|state, _| state.downloads_open = true);
    runtime.pointer_move(800.0, 320.0);
    settle_peek(&mut runtime, 1.0);
    settle_peek(&mut runtime, 1.0);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());

    runtime.update(|state, _| state.downloads_open = false);
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.2);
    assert!(element_rect(&runtime, "sidebar-peek").is_none());
}

#[test]
fn dragging_the_floating_sidebars_edge_resizes_it_like_the_docked_one() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for page_style in [PageStyle::Card, PageStyle::EdgeToEdge] {
            let mut state = AppState::new(Some("one.example"));
            state.settings.sidebar_side = side;
            state.settings.page_style = page_style;
            state.sidebar.collapsed = true;
            let mut runtime = peeking_runtime(state);
            let start = runtime.state.sidebar.width;
            let right = side == SidebarSide::Right;
            // The panel's edge facing the page, and the way that widens it.
            let inner_edge = |[x, _, width, _]: [f32; 4]| if right { x } else { x + width };
            let grow = if right { -1.0 } else { 1.0 };
            let edge = inner_edge(element_rect(&runtime, "sidebar-peek").unwrap());

            runtime.pointer_move(edge, 320.0);
            runtime.pointer_down(edge, 320.0);
            runtime.frame(0.0);
            let dragged = edge + grow * 30.0;
            runtime.pointer_move(dragged, 320.0);
            runtime.frame(0.05);
            assert_eq!(runtime.state.sidebar.width, start + 30.0);
            assert_eq!(
                inner_edge(element_rect(&runtime, "sidebar-peek").unwrap()),
                dragged,
                "the edge stays under the pointer"
            );
            runtime.pointer_up(dragged, 320.0);
            runtime.frame(0.0);

            assert_eq!(runtime.state.sidebar.width, start + 30.0);
            assert_eq!(
                runtime.state.settings.sidebar_width,
                Some((start + 30.0) as u16)
            );
            assert!(runtime.state.sidebar.collapsed);
            assert!(element_rect(&runtime, "sidebar-peek").is_some());
            runtime.update(crate::ui::toggle_sidebar);
            runtime.frame(1.0);
            assert_eq!(
                element_rect(&runtime, "sidebar").unwrap()[2],
                start + 30.0,
                "it docks at the width it floated at"
            );
        }
    }
}

#[test]
fn a_floating_sidebar_stays_while_its_edge_is_dragged_past_its_limit() {
    use crate::ui::theme::SIDEBAR_MAX_WIDTH;

    // Let go or cancelled, over the page or still out of the window.
    for (cancel, outside) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut state = AppState::new(Some("one.example"));
        state.sidebar.collapsed = true;
        let mut runtime = peeking_runtime(state);
        let start = runtime.state.sidebar.width;
        let [x, _, width, _] = element_rect(&runtime, "sidebar-peek").unwrap();
        runtime.pointer_move(x + width, 320.0);
        runtime.pointer_down(x + width, 320.0);
        runtime.frame(0.0);

        // The edge stops following, so the pointer is over the page, then out of the window.
        runtime.pointer_move(800.0, 320.0);
        settle_peek(&mut runtime, 0.0);
        settle_peek(&mut runtime, 1.0);
        assert!(element_rect(&runtime, "sidebar-peek").is_some());
        runtime.pointer_leave();
        settle_peek(&mut runtime, 0.0);
        settle_peek(&mut runtime, 1.0);
        assert!(element_rect(&runtime, "sidebar-peek").is_some());
        assert!(runtime.state.sidebar.width > SIDEBAR_MAX_WIDTH);
        // A release out there comes at the last position in the window.
        if !outside {
            runtime.pointer_move(800.0, 320.0);
        }

        if cancel {
            runtime.cancel_pointer();
        } else {
            runtime.pointer_up(800.0, 320.0);
        }
        // The spring back within the limits doesn't hold it open.
        settle_peek(&mut runtime, 0.0);
        settle_peek(&mut runtime, 0.2);
        assert!(
            element_rect(&runtime, "sidebar-peek").is_none(),
            "it hides once the edge is let go, cancel: {cancel}, outside: {outside}"
        );
        runtime.update_if(crate::ui::settle_sidebar);
        let kept = if cancel { start } else { SIDEBAR_MAX_WIDTH };
        assert_eq!(runtime.state.sidebar.width, kept);
    }
}

#[test]
fn a_spacer_alone_keeps_the_floating_sidebars_top_row() {
    use elaris_core::settings::{AddressBarPosition, Toolbar, ToolbarItem};

    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.address_bar = AddressBarPosition::Sidebar;
        state.settings.sidebar_side = side;
        state.settings.collapsed_toolbar = false;
        state.settings.toolbar = Toolbar {
            start: vec![ToolbarItem::Spacer],
            end: vec![ToolbarItem::SidebarToggle],
        };
        state.sidebar.collapsed = true;
        let mut runtime = peeking_runtime(state);
        let row = element_rect(&runtime, "sidebar-peek-header").expect("the spacer's row");
        let body = element_rect(&runtime, "sidebar-body").unwrap();
        assert_eq!(row[3], crate::ui::theme::HEADER_HEIGHT, "{side:?}");
        assert_eq!(body[1], row[1] + row[3], "{side:?}");

        runtime.update(|state, _| state.settings.toolbar.start.clear());
        settle(&mut runtime);
        assert_eq!(
            element_rect(&runtime, "sidebar-peek-header").is_none(),
            cfg!(elaris_ui = "linux"),
            "{side:?}"
        );
    }
}

#[test]
fn a_floating_sidebar_that_shrinks_from_under_a_resting_pointer_leaves() {
    each_layout(|side, toolbar| {
        let mut state = collapsed(side, toolbar);
        state.settings.page_style = PageStyle::EdgeToEdge;
        let mut runtime = peeking_runtime(state);
        let width = runtime.state.sidebar.width;
        runtime.pointer_move(from_edge(side, width + 6.0), 320.0);
        run(&mut runtime, 0.5);
        assert!(runtime.state.sidebar.peeking, "{side:?}: within its slop");

        runtime.update(|state, _| state.sidebar.width -= 20.0);
        run(&mut runtime, 0.4);
        assert!(!runtime.state.sidebar.peeking, "{side:?}");
    });
}

#[test]
fn clicking_a_floating_sidebar_docks_it_without_sliding_it_in_again() {
    each_layout(|side, toolbar| {
        for reduced in [false, true] {
            let mut state = collapsed(side, toolbar);
            state.settings.reduce_motion = reduced;
            let mut runtime = peeking_runtime(state);
            let source = runtime.presented("sidebar-body").unwrap().0;
            let surface = |r: &elaris_ui::Runtime<AppState>| {
                r.elements()
                    .into_iter()
                    .find(|el| el.key.as_deref() == Some("sidebar-surface"))
                    .unwrap()
            };
            let page_width =
                |r: &elaris_ui::Runtime<AppState>| r.presented("page-layout").unwrap().0[2];
            let before = page_width(&runtime);
            let (x, y) = runtime.find("toggle-sidebar").unwrap();
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.frame(0.0);
            runtime.pointer_up(x, y);
            runtime.frame(1.0 / 60.0);

            assert!(!runtime.state.sidebar.collapsed);
            assert!(element_rect(&runtime, "sidebar-peek").is_none());
            assert_eq!(surface(&runtime).visible[2], source[2]);
            if !reduced {
                assert_eq!(surface(&runtime).fill.a, 1.0);
            }
            let body = runtime.presented("sidebar-body").unwrap().0;
            let start = page_width(&runtime);
            runtime.frame(0.1);
            let middle = page_width(&runtime);
            if !reduced {
                assert_eq!(
                    surface(&runtime).fill.a,
                    1.0,
                    "the panel covers the moving page"
                );
            }
            settle(&mut runtime);
            let end = page_width(&runtime);
            assert_eq!(
                surface(&runtime).fill.a,
                0.0,
                "the dock shows the window material"
            );
            assert!(end < before);
            if reduced {
                assert_eq!(start, end);
            } else {
                for axis in 0..2 {
                    assert!(
                        (body[axis] - source[axis]).abs() <= runtime.state.page_inset(),
                        "{side:?} toolbar={toolbar}: {source:?} -> {body:?}"
                    );
                }
                assert!(
                    before >= start && start > middle && middle > end,
                    "{side:?} toolbar={toolbar}: {before} -> {start} -> {middle} -> {end}"
                );
            }
        }
    });
}

#[test]
fn a_floating_sidebar_takes_no_split_drop() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    let panel = element_rect(&runtime, "sidebar-peek").unwrap();
    let on_panel = [panel[0] + panel[2] - 4.0, 320.0];
    assert_eq!(
        crate::ui::viewport::drop_preview(&runtime.state, third, false, on_panel),
        None
    );

    runtime.pointer_move(800.0, 320.0);
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.2);
    assert_eq!(
        crate::ui::viewport::drop_preview(&runtime.state, third, false, on_panel),
        Some(crate::ui::viewport::DropPreview::Side(0)),
        "the same point takes the drop once the sidebar leaves"
    );
}

fn sidebar_with_engine(
    toolbar: bool,
    reduced: bool,
) -> (elaris_ui::Runtime<AppState>, crate::engine::FakeEngine) {
    let mut state = collapsed(SidebarSide::Left, toolbar);
    state.settings.reduce_motion = reduced;
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut runtime = peeking_runtime(state);
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    page_resizes(&fake);
    (runtime, fake)
}

fn page_resizes(fake: &crate::engine::FakeEngine) -> Vec<[i32; 2]> {
    use crate::engine::{Command, ViewCommand};

    fake.commands
        .try_iter()
        .filter_map(|cmd| match cmd {
            Command::View(_, ViewCommand::Resize { width, height, .. }) => Some([width, height]),
            _ => None,
        })
        .collect()
}

fn page_size(runtime: &elaris_ui::Runtime<AppState>) -> [i32; 2] {
    let [_, _, width, height] = runtime.state.split_rect;
    [width, height].map(|points| crate::input::device(points, 1.0))
}

#[test]
fn opening_sidebar_holds_page_resize_until_settled() {
    for toolbar in [false, true] {
        let (mut runtime, fake) = sidebar_with_engine(toolbar, false);
        let closed = page_size(&runtime);
        runtime.update(crate::ui::toggle_sidebar);
        runtime.frame(1.0 / 60.0);
        runtime.frame(0.1);
        assert!(page_resizes(&fake).is_empty(), "toolbar={toolbar}");
        settle(&mut runtime);
        let open = page_size(&runtime);
        assert!(open[0] < closed[0]);
        if toolbar {
            assert!(open[1] > closed[1]);
        }
        assert_eq!(page_resizes(&fake), [open], "toolbar={toolbar}");

        runtime.update(crate::ui::toggle_sidebar);
        runtime.frame(1.0 / 60.0);
        runtime.frame(0.0);
        assert_eq!(page_resizes(&fake), [closed], "toolbar={toolbar}");
        settle(&mut runtime);
        assert!(page_resizes(&fake).is_empty(), "toolbar={toolbar}");
    }
}

#[test]
fn reversing_sidebar_open_mid_slide_sends_no_page_resize() {
    for toolbar in [false, true] {
        let (mut runtime, fake) = sidebar_with_engine(toolbar, false);
        runtime.update(crate::ui::toggle_sidebar);
        runtime.frame(1.0 / 60.0);
        runtime.update(crate::ui::toggle_sidebar);
        settle(&mut runtime);
        assert!(page_resizes(&fake).is_empty(), "toolbar={toolbar}");
    }
}

#[test]
fn reduced_motion_sidebar_toggle_resizes_page_immediately() {
    for toolbar in [false, true] {
        let (mut runtime, fake) = sidebar_with_engine(toolbar, true);
        for _ in 0..2 {
            runtime.update(crate::ui::toggle_sidebar);
            runtime.frame(1.0 / 60.0);
            runtime.frame(0.0);
            assert_eq!(
                page_resizes(&fake),
                [page_size(&runtime)],
                "toolbar={toolbar}"
            );
        }
    }
}

#[test]
fn shrinking_the_window_during_docking_resizes_the_page_immediately() {
    let (mut runtime, fake) = sidebar_with_engine(true, false);
    runtime.update(crate::ui::toggle_sidebar);
    runtime.frame(1.0 / 60.0);
    assert!(page_resizes(&fake).is_empty());

    runtime.set_viewport((880.0, 560.0), 1.0);
    runtime.frame(1.0 / 60.0);
    runtime.frame(0.0);
    assert_eq!(page_resizes(&fake), [page_size(&runtime)]);
    settle(&mut runtime);
    assert!(page_resizes(&fake).is_empty());
}
