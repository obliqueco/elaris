// SPDX-License-Identifier: GPL-3.0-only

//! A two-finger swipe across the sidebar pages between spaces, through the real window.

use elaris_ui::{Env, GesturePhase, Runtime, WheelEvent};

use elaris_session::spaces::SpaceId;

use super::*;
use crate::app::space_actions::SpaceConfirm;

/// A window with two spaces, the first on screen, laid out.
fn window() -> Runtime<AppState> {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.glass_enabled = false;
    let second = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    // Enough tabs for the list to scroll, which is when it contends for the gesture.
    for _ in 0..40 {
        state.browser.open_tab("elaris://history").unwrap();
    }
    state.browser.focus_space(state.browser.spaces().first());
    let _ = second;
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    for _ in 0..10 {
        window.frame(0.016);
    }
    window
}

#[test]
fn pressing_a_space_moves_the_whole_glass_pill() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    let [x, y, w, h] = window
        .presented(&format!("space-tab-{}", second.raw()))
        .unwrap()
        .0;
    let width = |window: &mut Runtime<AppState>| {
        window
            .capture_subtree_pixels("space-pill")
            .unwrap()
            .size()
            .0
    };
    let rest = width(&mut window);
    window.pointer_move(x + w / 2.0, y + h / 2.0);
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    for _ in 0..12 {
        window.frame(0.016);
    }
    let pressed = width(&mut window);
    assert!(pressed > rest, "{pressed} vs {rest}");
    assert!(window.state.press_ripples.is_empty());
    for _ in 0..30 {
        window.frame(0.016);
    }
    assert!(width(&mut window) > rest);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    for _ in 0..60 {
        window.frame(0.016);
    }
    assert_eq!(width(&mut window), rest);
    assert_eq!(window.state.browser.active_space(), second);
}

fn pad(dx: f32, dy: f32, phase: GesturePhase) -> WheelEvent {
    WheelEvent::new(dx, dy)
        .phase(phase)
        .precise(true)
        .at(100.0, 300.0)
}

/// Feeds a gesture of `deltas` over the tab list, one frame apart, without lifting.
fn drag(window: &mut Runtime<AppState>, deltas: &[(f32, f32)]) {
    for (index, &(dx, dy)) in deltas.iter().enumerate() {
        let phase = if index == 0 {
            GesturePhase::Began
        } else {
            GesturePhase::Moved
        };
        window.wheel_event(pad(dx, dy, phase));
        window.frame(0.016);
    }
}

#[test]
fn a_space_preview_builds_only_enough_rows_to_fill_the_window() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.neighbour_space(1).unwrap();
    window.update(|state, _| {
        state.browser.focus_space(second);
        for _ in 0..280 {
            state.browser.open_tab("elaris://history").unwrap();
        }
        state.browser.focus_space(first);
    });
    window.frame(0.0);
    drag(&mut window, &[(-105.0, 0.0)]);
    for height in [720.0, 1680.0, 460.0] {
        window.set_viewport((1080.0, height), 1.0);
        window.frame(0.0);
        window.frame(1.0);
        window.frame(0.0);
        let preview = window.presented("space-ghost").unwrap().0;
        let rows: Vec<_> = window
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key.as_deref().is_some_and(|key| {
                        key.strip_prefix("ghost-")
                            .is_some_and(|suffix| suffix.parse::<u64>().is_ok())
                    })
            })
            .collect();
        let limit = (height / crate::ui::theme::ROW_HEIGHT).ceil() as usize + 1;
        assert!(
            rows.len() <= limit,
            "{} rows for {height} points",
            rows.len()
        );
        assert!(
            rows.iter()
                .any(|e| e.rect[1] + e.rect[3] >= preview[1] + preview[3] - 1.0)
        );
    }
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.frame(1.0);
    assert_eq!(window.state.browser.active_space(), first);
}

#[test]
fn new_space_indicator_stays_put_across_the_release_threshold() {
    let mut window = window();
    window.update(|state, _| {
        let last = state.browser.spaces().all().last().unwrap().id;
        state.browser.focus_space(last);
    });
    let mut bounds = |delta: f32| {
        window.update(|state, _| {
            let pull = crate::app::space_swipe::NEW_FILL + delta;
            state
                .spaces_ui
                .set_position_for_capture(pull / state.sidebar.width);
        });
        for _ in 0..60 {
            window.frame(0.016);
        }
        window.presented("space-edge-disc").unwrap().0
    };
    let before = bounds(-0.5);
    assert_eq!(bounds(0.5), before);
    assert_eq!(bounds(-0.5), before);
}

#[test]
fn a_sideways_swipe_over_the_tab_list_follows_the_fingers() {
    let mut window = window();
    // Small first deltas, as a real trackpad begins, then a steady pull left.
    drag(
        &mut window,
        &[
            (-1.0, 0.0),
            (-2.0, 0.0),
            (-6.0, 0.0),
            (-20.0, 0.0),
            (-20.0, 0.0),
        ],
    );
    assert!(
        window.state.spaces_ui.position > 0.0,
        "position {}",
        window.state.spaces_ui.position
    );
}

/// Runs a frame per event, or as many frames without them, and returns how many times the view
/// ran and how many events said it need not.
fn view_runs(window: &mut Runtime<AppState>, events: &[WheelEvent], send: bool) -> (u64, u64) {
    // The debug check of live-only handlers commits now and then, which would count here.
    window.check_live_only(false);
    let before = (window.stats.rebuilds, window.live_only_events());
    for &event in events {
        if send {
            window.wheel_event(event);
        }
        window.frame(0.016);
    }
    let runs = (
        window.stats.rebuilds - before.0,
        window.live_only_events() - before.1,
    );
    window.check_live_only(true);
    runs
}

/// Fingers resting on the trackpad jitter without showing a direction.
#[test]
fn an_undecided_gesture_runs_no_view() {
    let events: Vec<_> = (0..12)
        .map(|index| match index {
            0 => pad(-0.5, 0.0, GesturePhase::Began),
            _ if index % 2 == 0 => pad(-0.5, 0.0, GesturePhase::Moved),
            _ => pad(0.5, 0.0, GesturePhase::Moved),
        })
        .collect();
    let (idle, idle_skips) = view_runs(&mut window(), &events, false);
    let mut window = window();
    let (runs, skips) = view_runs(&mut window, &events, true);
    assert_eq!(runs, idle, "view runs for {} events", events.len());
    assert_eq!(skips - idle_skips, events.len() as u64);

    // The sidebar still holds the gesture once it turns sideways.
    window.wheel_event(pad(-20.0, 0.0, GesturePhase::Moved));
    window.frame(0.016);
    assert!(window.state.spaces_ui.position > 0.0);
}

#[test]
fn momentum_after_a_swipe_runs_no_view_and_settles_the_same() {
    let events = [pad(-6.0, 0.0, GesturePhase::Moved).momentum(true); 20];
    let coast = |send: bool| {
        let mut window = window();
        let first = window.state.browser.active_space();
        let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
        let travel = window.state.sidebar.width * 1.2;
        drag(&mut window, &[(-travel, 0.0)]);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.frame(0.016);
        assert_eq!(window.state.browser.active_space(), second);
        let mut path = Vec::new();
        let (mut runs, mut skips) = (0, 0);
        for event in &events {
            let counts = view_runs(&mut window, std::slice::from_ref(event), send);
            runs += counts.0;
            skips += counts.1;
            path.push(page_x(&window, second).unwrap());
        }
        (runs, skips, path)
    };
    let (idle, idle_skips, settled) = coast(false);
    let (runs, skips, path) = coast(true);
    assert_eq!(runs, idle, "view runs for {} events", events.len());
    assert_eq!(skips - idle_skips, events.len() as u64);
    assert!(
        path.iter().zip(&settled).all(|(a, b)| (a - b).abs() < 0.5),
        "{path:?} vs {settled:?}"
    );
}

#[test]
fn a_swipe_released_past_half_a_page_switches_space() {
    let mut window = window();
    let first = window.state.browser.active_space();
    // One sample has no flick velocity. At half-speed tracking, this moves the page 60%.
    let travel = window.state.sidebar.width * 1.2;
    drag(&mut window, &[(-travel, 0.0)]);
    assert!(window.state.spaces_ui.position > 0.5);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    for _ in 0..30 {
        window.frame(0.016);
    }
    assert_ne!(window.state.browser.active_space(), first);
    assert_eq!(window.state.spaces_ui.position, 0.0);
}

#[test]
fn a_vertical_gesture_still_scrolls_the_tab_list() {
    let mut window = window();
    drag(&mut window, &[(0.0, -3.0), (0.0, -10.0), (0.0, -10.0)]);
    assert_eq!(window.state.spaces_ui.position, 0.0);
}

#[test]
fn a_swipe_that_starts_a_little_vertical_still_pages() {
    let mut window = window();
    // Fingers rarely land square: the first deltas lean down before the pull sideways takes over.
    drag(
        &mut window,
        &[
            (-0.5, 1.0),
            (-1.0, 1.5),
            (-8.0, 1.0),
            (-20.0, 1.0),
            (-20.0, 0.5),
        ],
    );
    assert!(
        window.state.spaces_ui.position > 0.0,
        "position {}",
        window.state.spaces_ui.position
    );
}

#[test]
fn the_tab_list_moves_on_screen_with_the_swipe() {
    let mut window = window();
    let key = format!("space-page-{}", window.state.browser.active_space().raw());
    let ([before, ..], _) = window.presented(&key).expect("the tab list's page");
    drag(
        &mut window,
        &[(-1.0, 0.0), (-8.0, 0.0), (-40.0, 0.0), (-40.0, 0.0)],
    );
    for _ in 0..5 {
        window.frame(0.016);
    }
    let ([after, ..], _) = window.presented(&key).expect("the tab list's page");
    assert!(after < before - 1.0, "{before} -> {after}");
}

#[test]
fn the_bottom_row_fits_inside_the_sidebar_with_the_dock_centred() {
    let window = window();
    let ([row_x, _, row_w, _], _) = window
        .presented("sidebar-bottom-controls")
        .expect("the bottom row");
    let width = row_x + row_w;
    let ([x, _, w, _], _) = window
        .presented("toolbar-menu")
        .expect("browser menu button");
    let ([dock_x, _, dock_w, _], _) = window.presented("space-dock").expect("the dock");
    assert!(x + w <= width, "menu ends at {} of {width}", x + w);
    // The dock sits in the middle of the row, give or take the buttons' uneven sides.
    let off = (dock_x + dock_w / 2.0 - (row_x + row_w / 2.0)).abs();
    assert!(off < 8.0, "the dock is {off} points off centre");
}

/// Where space `id`'s page is drawn, in points from the sidebar's left edge.
fn page_x(window: &Runtime<AppState>, id: SpaceId) -> Option<f32> {
    window
        .presented(&format!("space-page-{}", id.raw()))
        .map(|(rect, _)| rect[0])
}

fn swipe_window() -> (Runtime<AppState>, SpaceId, SpaceId) {
    let mut state = AppState::new(Some("https://first.example"));
    state.settings.webpage_themes = true;
    let first = state.browser.active_space();
    let second = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(second);
    state.browser.open_tab("https://second.example").unwrap();
    state.browser.focus_space(first);
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.poll = Some(crate::app::poll);
    for _ in 0..10 {
        window.frame(0.016);
    }
    (window, first, second)
}

#[test]
fn motion_without_a_new_touch_cannot_take_over_a_released_swipe() {
    let (mut window, first, second) = swipe_window();
    let home = page_x(&window, first).unwrap();
    let width = window.state.sidebar.width;
    for (direction, to) in [(-1.0, second), (1.0, first)] {
        drag(&mut window, &[(direction * width * 1.2, 0.0)]);
        let held = page_x(&window, to).unwrap();
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.wheel_event(pad(direction * 18.0, 0.0, GesturePhase::Moved));
        window.frame(0.016);
        assert_eq!(window.state.browser.active_space(), to);
        assert!(!window.state.spaces_ui.swiping());
        let moving = page_x(&window, to).unwrap();
        assert!((moving - held) * direction > 0.0 && (home - moving) * direction > 0.0);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.frame(1.0);
        assert!((page_x(&window, to).unwrap() - home).abs() < 0.5);
    }
}

#[test]
fn a_second_swipe_moves_the_pages_without_cutting_the_first_slide_short() {
    for direction in [-1.0, 1.0] {
        let (mut window, first, second) = swipe_window();
        let third = window
            .state
            .browser
            .create_space("Reading", None, None, window.state.browser.active_profile())
            .unwrap();
        let home = page_x(&window, first).unwrap();
        let width = window.state.sidebar.width;
        drag(&mut window, &[(-width * 1.2, 0.0)]);
        let held = page_x(&window, second).unwrap();
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Began).momentum(true));
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended).momentum(true));
        drag(&mut window, &[(direction * 12.0, 0.0)]);
        assert_eq!(window.state.browser.active_space(), second);
        assert!(window.state.spaces_ui.swiping());
        let caught = page_x(&window, second).unwrap();
        assert!((caught - held).abs() < 35.0, "{held} -> {caught}");
        window.wheel_event(pad(direction * width * 1.2, 0.0, GesturePhase::Moved));
        window.frame(0.016);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.frame(1.0);
        let to = if direction < 0.0 { third } else { first };
        assert_eq!(window.state.browser.active_space(), to);
        assert!((page_x(&window, to).unwrap() - home).abs() < 0.5);
        window.update(|state, tx| {
            state.sidebar.width = width + 42.0;
            tx.instant();
        });
        window.frame(0.016);
        assert!((page_x(&window, to).unwrap() - home).abs() < 0.5);
    }
}

#[test]
fn a_reverse_swipe_catches_the_moving_strip_and_releases_from_there() {
    let (mut window, first, second) = swipe_window();
    let home = page_x(&window, first).unwrap();
    let width = window.state.sidebar.width;
    drag(&mut window, &[(-width * 1.2, 0.0)]);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Began).momentum(true));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended).momentum(true));
    window.frame(0.016);
    let moving = page_x(&window, second).unwrap();
    drag(&mut window, &[(24.0, 0.0)]);
    let caught = page_x(&window, second).unwrap();
    assert!((caught - moving - 12.0).abs() < 0.5, "{moving} -> {caught}");
    window.frame(0.032);
    assert!((page_x(&window, second).unwrap() - caught).abs() < 0.5);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    let mut previous = caught;
    for _ in 0..60 {
        window.frame(1.0 / 120.0);
        let x = page_x(&window, second).unwrap();
        assert!(
            x <= previous + 0.5 && previous - x < 20.0,
            "{previous} -> {x}"
        );
        previous = x;
    }
    assert!((previous - home).abs() < 0.5);
}

#[test]
fn an_instant_update_on_lift_does_not_land_the_space_strip() {
    let (mut window, first, second) = swipe_window();
    let home = page_x(&window, first).unwrap();
    let width = window.state.sidebar.width;
    for (delta, to, reduced) in [
        (-0.4, first, false),
        (-1.2, second, false),
        (1.2, first, false),
        (-1.2, second, true),
    ] {
        window.set_system_reduced_motion(reduced);
        drag(&mut window, &[(delta * width, 0.0)]);
        let held = page_x(&window, to).unwrap();
        assert!((held - home).abs() > 40.0);
        window.update(|_, tx| tx.instant());
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.frame(0.016);
        assert_eq!(window.state.browser.active_space(), to);
        let remaining = |window: &Runtime<AppState>| (page_x(window, to).unwrap() - home).abs();
        if !reduced {
            let start = remaining(&window);
            assert!(start > (held - home).abs() * 0.5, "{held} -> {start}");
            window.frame(0.032);
            assert!(remaining(&window) < start && remaining(&window) > 1.0);
            window.frame(1.0);
        }
        assert!(remaining(&window) < 0.5);
    }
}

/// Letting go past half a page carries on from where the fingers were: the pages never jump,
/// and the new one comes to rest in place.
#[test]
fn a_release_carries_on_from_where_the_swipe_let_go() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    let home = page_x(&window, first).unwrap();
    drag(
        &mut window,
        &[(-4.0, 0.0), (-90.0, 0.0), (-90.0, 0.0), (-80.0, 0.0)],
    );
    let held = page_x(&window, second).expect("the next page is drawn while swiping");
    std::thread::sleep(std::time::Duration::from_millis(100));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    let mut previous = held;
    let mut rest = None;
    for index in 0..60 {
        // The trackpad keeps sending the fingers' momentum after the lift.
        if index < 20 {
            window.wheel_event(pad(-6.0, 0.0, GesturePhase::Moved).momentum(true));
        }
        window.frame(0.016);
        let x = page_x(&window, second).expect("the new page stays drawn");
        assert!(
            (x - previous).abs() < 60.0,
            "frame {index}: the page jumped from {previous} to {x}"
        );
        assert!(
            x <= previous + 0.5,
            "frame {index}: it went back, {previous} -> {x}"
        );
        previous = x;
        if (x - home).abs() < 0.5 {
            rest = Some(index);
            break;
        }
    }
    assert_eq!(window.state.browser.active_space(), second);
    assert!(rest.is_some(), "it never came to rest, at {previous}");
    // The page it left is beside it, and does not vanish while it leaves.
    assert!(page_x(&window, first).is_some());
}

/// Letting go before half a page settles back without switching, as one motion.
#[test]
fn a_release_short_of_half_a_page_settles_back() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let home = page_x(&window, first).unwrap();
    drag(&mut window, &[(-4.0, 0.0), (-30.0, 0.0), (-20.0, 0.0)]);
    std::thread::sleep(std::time::Duration::from_millis(100));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    let mut previous = page_x(&window, first).unwrap();
    for index in 0..60 {
        window.frame(0.016);
        let x = page_x(&window, first).unwrap();
        assert!(x >= previous - 0.5, "frame {index}: {previous} -> {x}");
        previous = x;
    }
    assert!((previous - home).abs() < 0.5, "it rests at {previous}");
    assert_eq!(window.state.browser.active_space(), first);
}

/// A dock click slides the old page out and the new one in, in one motion, never a jump.
#[test]
fn a_dock_click_slides_both_pages_together() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    let home = page_x(&window, first).unwrap();
    window.update(|state, tx| state.switch_space(second, tx));
    let gap = |window: &Runtime<AppState>| {
        page_x(window, second).unwrap() - page_x(window, first).unwrap()
    };
    let mut seen = vec![];
    for _ in 0..40 {
        window.frame(0.016);
        seen.push(page_x(&window, second).unwrap());
        // The pages stay a page apart: they move as one surface.
        assert!((gap(&window) - window.state.sidebar.width).abs() < 0.5);
    }
    assert!(
        seen.windows(2).all(|pair| pair[1] <= pair[0] + 0.01),
        "{seen:?}"
    );
    assert!(seen[0] > home + 20.0, "it began at once: {}", seen[0]);
    assert!((seen[39] - home).abs() < 0.5, "it ended at {}", seen[39]);
}

/// Site controls, the page's menus and an address error belong to the page that was on screen.
#[test]
fn switching_space_closes_what_the_page_left_open() {
    use crate::shortcuts::{Shortcut, dispatch};
    use crate::ui::ZoomAnchor;
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    // The other space has a page of its own, which the site controls would otherwise move to.
    window.update(|state, tx| state.switch_space(second, tx));
    window.state.browser.open_tab("elaris://history").unwrap();
    window.update(|state, tx| state.switch_space(first, tx));
    let tab = window.state.browser.active_tab().unwrap().id();
    window.update(|state, _| {
        state.site_permissions_open = true;
        state.zoom_menu = Some((tab, ZoomAnchor::AddressBar));
        state.translate_menu = Some(tab);
        state.pane_menu = Some(tab);
        state.address_error = Some("Not an address".to_owned());
    });

    // The space on screen is not a change of page.
    window.update(|state, tx| state.switch_space(first, tx));
    assert!(window.state.site_permissions_open);
    assert!(window.state.zoom_menu.is_some());

    window.update(|state, tx| dispatch(state, Shortcut::NextSpace, tx));
    let state = &window.state;
    assert_eq!(state.browser.active_space(), second);
    assert_ne!(state.browser.active_tab().unwrap().id(), tab);
    assert!(!state.site_permissions_open);
    assert_eq!(state.zoom_menu, None);
    assert_eq!(state.translate_menu, None);
    assert_eq!(state.pane_menu, None);
    assert_eq!(state.address_error, None);
}

#[test]
fn a_space_searches_with_the_engine_it_chose() {
    use elaris_core::address::SearchEngine;
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    let default = window.state.settings.search_engine;
    assert_eq!(window.state.default_search_engine(), default);
    window
        .state
        .browser
        .set_space_search_engine(second, Some(SearchEngine::Brave.config_key(&[]).to_owned()));
    // Only the space that chose it searches with it.
    assert_eq!(window.state.default_search_engine(), default);
    window.update(|state, tx| state.switch_space(second, tx));
    assert_eq!(window.state.default_search_engine(), SearchEngine::Brave);
    window.update(|state, tx| state.switch_space(first, tx));
    assert_eq!(window.state.default_search_engine(), default);
}

#[test]
fn editing_a_space_keeps_the_actions_inside_the_panel() {
    let mut window = window();
    let first = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(first), tx));
    for _ in 0..30 {
        window.frame(0.016);
    }
    press_editor(&mut window, "space-more");
    settle(&mut window);
    let ([left, top, width, height], _) = window.presented("space-editor").unwrap();
    assert!((left + width / 2.0 - 540.0).abs() < 0.5);
    assert!((top + height / 2.0 - 360.0).abs() < 0.5);
    for key in [
        "space-icon-button",
        "space-profile-field",
        "space-search-engine-field",
        "space-new",
        "space-move--1",
        "space-move-1",
        "space-delete",
        "space-save",
    ] {
        let ([x, y, w, h], _) = window.presented(key).unwrap();
        assert!(x >= left && x + w <= left + width, "{key} outside panel");
        assert!(y >= top && y + h <= top + height, "{key} outside panel");
    }
}

#[test]
fn keyboard_creates_a_space_and_jumps_back_by_number() {
    use elaris_ui::{Key, KeyEvent, Mods};
    let mut window = window();
    window.on_key = Some(crate::shortcuts::on_key);
    let first = window.state.browser.active_space();
    let chord = |c| KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    };
    window.key(chord('n'));
    window.frame(0.016);
    assert!(window.state.making_space());
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.focused && el.key.as_deref() == Some("space-name"))
    );
    for key in [Key::Text("Reading".into()), Key::Enter] {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        window.frame(0.016);
    }
    let browser = &window.state.browser;
    assert_eq!(
        browser.spaces().get(browser.active_space()).unwrap().name,
        "Reading"
    );
    window.key(chord('1'));
    window.frame(0.016);
    assert_eq!(window.state.browser.active_space(), first);
}

#[test]
fn the_new_space_shortcut_leaves_a_hidden_sidebar_hidden() {
    use elaris_ui::{Key, KeyEvent, Mods};
    let mut window = window();
    window.on_key = Some(crate::shortcuts::on_key);
    window.state.sidebar.collapsed = true;
    window.state.settings.sidebar_collapsed = true;
    let press = |window: &mut Runtime<AppState>, key, mods| {
        window.key(KeyEvent { key, mods });
        for _ in 0..60 {
            window.frame(0.016);
        }
        let state = &window.state;
        assert!(state.sidebar.collapsed);
        assert!(window.presented("sidebar-peek").is_none(), "nor floats");
        assert!(state.settings.sidebar_collapsed, "the preference is kept");
    };
    let chord = Mods {
        cmd: true,
        alt: true,
        ..Default::default()
    };
    press(&mut window, Key::Command('n'), chord);
    assert!(window.presented("space-creator").is_some());
    press(&mut window, Key::Escape, Mods::default());
    assert!(!window.state.making_space());
    assert_eq!(window.state.browser.spaces().len(), 2);

    press(&mut window, Key::Command('n'), chord);
    press(&mut window, Key::Text("Reading".into()), Mods::default());
    press(&mut window, Key::Enter, Mods::default());
    assert!(!window.state.making_space());
    let browser = &window.state.browser;
    assert_eq!(
        browser.spaces().get(browser.active_space()).unwrap().name,
        "Reading"
    );
}

#[test]
fn creating_a_space_from_the_page_keeps_its_name_and_engine() {
    let mut window = window();
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Reading");
    window.state.spaces_ui.editor.as_mut().unwrap().engine = Some("brave".into());
    window.update(|state, tx| state.save_space_editor(tx));
    let spaces = window.state.browser.spaces();
    let made = spaces.get(window.state.browser.active_space()).unwrap();
    assert_eq!(made.name, "Reading");
    assert_eq!(made.search_engine.as_deref(), Some("brave"));
    assert!(window.state.spaces_ui.editor.is_none());
}

#[test]
fn a_new_space_preselects_the_profile_on_screen_and_takes_the_one_picked() {
    use elaris_core::context::ProfileId;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    let work = window
        .state
        .browser
        .create_space("Errands", None, None, other)
        .unwrap();
    window.update(|state, tx| state.switch_space(work, tx));
    window.update(|state, tx| state.open_space_editor(None, tx));
    for _ in 0..30 {
        window.frame(0.016);
    }
    assert!(
        window.presented("space-profile-field").is_some(),
        "the picker shows"
    );
    assert_eq!(
        window.state.spaces_ui.editor.as_ref().unwrap().profile,
        Some(other)
    );

    window.update(|state, _| state.pick_space_profile(Some(ProfileId::DEFAULT)));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Reading");
    window.update(|state, tx| state.save_space_editor(tx));
    let made = window.state.browser.active_space();
    assert_ne!(made, work);
    assert_eq!(window.state.browser.space_profile(made), ProfileId::DEFAULT);
}

#[test]
fn picking_another_profile_for_a_space_reopens_its_tabs_in_place() {
    use crate::tab::TabSection;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    let browser = &mut window.state.browser;
    browser.add_profile(other, None);
    let space = browser.active_space();
    let work = browser.spaces().neighbour(space, 1).unwrap();
    browser.focus_space(work);
    let untouched = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(space);
    let pinned = browser.open_tab("https://one.example/").unwrap();
    browser.move_tab_to(pinned, TabSection::Pinned, 0).unwrap();
    let folder = browser.create_folder(&[pinned], "Reading").unwrap();
    browser.set_folder_collapsed(folder, true);
    let active = browser.open_tab("https://two.example/").unwrap();
    let existing = browser
        .open_tab_as("https://three.example/", other)
        .unwrap();
    browser.begin_split(existing, 0);
    browser.place_split(active, 1);
    browser.activate_tab(active);
    let before: Vec<_> = browser
        .shown_tabs()
        .iter()
        .map(|tab| tab.url.clone())
        .collect();
    let count = browser.tabs().len();
    window.update(|state, tx| state.open_space_editor(Some(space), tx));
    window.update(|state, _| state.pick_space_profile(Some(other)));
    window.update(|state, tx| state.save_space_editor(tx));
    window.update(|state, tx| state.answer_space_reload(true, tx));
    assert!(window.state.spaces_ui.editor.is_none());
    let browser = &window.state.browser;
    assert_eq!(browser.space_profile(space), other);
    assert_eq!(browser.tabs().len(), count);
    assert!(
        browser
            .shown_tabs()
            .iter()
            .all(|tab| tab.profile() == other)
    );
    assert!(browser.shown_tabs().iter().map(|tab| &tab.url).eq(&before));
    assert_eq!(browser.active_tab().unwrap().url, "https://two.example/");
    assert!(browser.tab(active).is_none());
    assert_eq!(
        browser.displayed_split().unwrap().panes(),
        &[Some(existing), Some(browser.active_tab().unwrap().id())]
    );
    let pin = browser.folder_tabs(folder).next().unwrap();
    assert_eq!(pin.pinned_page().unwrap().url, "https://one.example/");
    assert!(browser.folder(folder).unwrap().collapsed);
    assert_ne!(browser.tab(untouched).unwrap().profile(), other);
}

#[test]
fn keeping_the_same_container_leaves_mixed_tabs_in_an_inactive_space_alone() {
    use elaris_core::context::ProfileId;
    let mut state = AppState::new(Some("https://home.example/"));
    let browser = &mut state.browser;
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let home = browser.active_space();
    let work = browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    browser.focus_space(work);
    let first = browser.open_tab("https://one.example/").unwrap();
    let sleeping = browser.open_tab_as("https://two.example/", other).unwrap();
    browser.tab_mut(sleeping).unwrap().asleep = true;
    let last = browser
        .open_tab_as("https://three.example/", other)
        .unwrap();
    browser.activate_tab(last);
    browser.focus_space(home);
    let tx = &mut Tx::default();
    state.open_space_editor(Some(work), tx);
    state.save_space_editor(tx);
    assert_eq!(state.browser.remembered_tab(work), Some(last));
    assert_eq!(state.browser.tab(sleeping).unwrap().profile(), other);

    state.open_space_editor(Some(work), tx);
    state.pick_space_profile(Some(ProfileId::DEFAULT));
    state.save_space_editor(tx);
    let browser = &mut state.browser;
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().unwrap().url, "https://home.example/");
    browser.focus_space(work);
    assert_eq!(browser.active_tab().unwrap().url, "https://three.example/");
    assert!(browser.tab(last).is_some() && browser.tab(sleeping).is_some());
    assert_eq!(browser.shown_tabs()[0].id(), first);
    assert!(browser.shown_tabs()[1].asleep);
    assert_eq!(browser.tab(last).unwrap().profile(), other);
}

#[test]
fn changing_a_space_profile_waits_for_live_pages_and_isolates_the_replacement() {
    use crate::engine::{Command, Engine, TabUpdate, Update};
    use elaris_core::context::ProfileId;
    for (approve, add_tab) in [(false, false), (true, true), (true, false)] {
        let mut state = AppState::new(Some("https://first.example/"));
        let other = crate::profiles::other_profile_id();
        let space = state.browser.active_space();
        let first = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("https://second.example/").unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.add_profile(other, None);
        for id in [first, second] {
            state.browser.tab_mut(id).unwrap().engine.pending_load = None;
        }
        let tx = &mut Tx::default();
        state.open_space_editor(Some(space), tx);
        state.pick_space_profile(Some(other));
        state.save_space_editor(tx);
        state.answer_space_reload(true, tx);
        assert!(state.spaces_ui.editor.is_none());
        for (id, answer) in [(first, true), (second, approve)] {
            assert_eq!(state.browser.active_profile(), ProfileId::DEFAULT);
            assert!(state.browser.tab(first).is_some());
            assert!(
                fake.commands
                    .try_iter()
                    .any(|cmd| cmd == Command::PreflightClose(id))
            );
            if id == second && add_tab {
                state.browser.open_tab("https://later.example/").unwrap();
            }
            fake.updates
                .send(Update::CloseDecision(id, answer))
                .unwrap();
            let polled = state.browser.poll();
            state.poll_tab_close(&polled, tx);
        }
        if !approve || add_tab {
            assert_eq!(state.browser.active_profile(), ProfileId::DEFAULT);
            assert!(state.browser.tab(first).is_some() && state.browser.tab(second).is_some());
            assert!(
                !fake
                    .commands
                    .try_iter()
                    .any(|cmd| matches!(cmd, Command::Close(_)))
            );
            continue;
        }
        let fresh = state.browser.active_tab().unwrap().id();
        assert_ne!(fresh, first);
        assert_eq!(state.browser.active_profile(), other);
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert!(commands.contains(&Command::Close(first)));
        assert!(commands.contains(&Command::Close(second)));
        assert!(commands.iter().any(|cmd| matches!(cmd,
            Command::Open(id, _, context, ..) if *id == fresh && context.key.profile() == other)));
        assert_eq!(
            commands
                .iter()
                .filter(|cmd| matches!(cmd, Command::Open(..)))
                .count(),
            1
        );
        fake.updates
            .send(Update::Tab(first, TabUpdate::Title("Old page".into())))
            .unwrap();
        state.browser.poll();
        assert_ne!(state.browser.active_tab().unwrap().title, "Old page");
    }
}

/// A trackpad sends events faster than frames: the last moves and the lift can land in one frame,
/// and the release must still settle on its spring rather than snap.
#[test]
fn a_lift_in_the_same_frame_as_the_last_moves_still_settles() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.browser.spaces().neighbour(first, 1).unwrap();
    drag(&mut window, &[(-4.0, 0.0), (-90.0, 0.0), (-90.0, 0.0)]);
    std::thread::sleep(std::time::Duration::from_millis(100));
    window.wheel_event(pad(-30.0, 0.0, GesturePhase::Moved));
    window.wheel_event(pad(-30.0, 0.0, GesturePhase::Moved));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.frame(0.016);
    let start = page_x(&window, second).unwrap();
    window.frame(0.016);
    let next = page_x(&window, second).unwrap();
    // Neither frame has landed: it is still on its way.
    assert!(start > 30.0 && next > 6.5, "snapped: {start} then {next}");
}

#[test]
fn the_space_editor_lists_the_search_providers_of_the_profile_picked() {
    use elaris_core::address::CustomSearchEngine;
    use elaris_core::context::ProfileId;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    window.state.settings.custom_search_engines =
        vec![CustomSearchEngine::new("kagi", "Kagi", "https://kagi.com/search?q=%s").unwrap()];
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.update(|state, _| state.pick_space_engine(Some("kagi".into())));
    let listed = |state: &crate::app::AppState| {
        state
            .space_editor_settings()
            .custom_search_engines
            .iter()
            .any(|engine| engine.key() == "kagi")
    };
    assert!(listed(&window.state));

    window.update(|state, _| state.pick_space_profile(Some(other)));
    let editor = window.state.spaces_ui.editor.as_ref().unwrap();
    assert!(!listed(&window.state), "the other profile has no Kagi");
    assert_eq!(editor.engine, None, "a provider it lacks is dropped");

    window.update(|state, _| state.pick_space_profile(Some(ProfileId::DEFAULT)));
    assert!(listed(&window.state));
}

#[test]
fn the_last_space_of_a_profile_can_change_it_and_asks_before_deleting_its_favourites() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let (work, play) = (host.create("Work").unwrap(), host.create("Play").unwrap());
    let mut state = AppState::new(Some("https://home.example/"));
    assert_eq!(state.represent_profile(work.raw()), Some(work));
    let space = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let favourite = state
        .browser
        .restore_tab_into(
            "https://mail.example/",
            "Work mail",
            true,
            crate::tab::TabSection::Favourite,
            space,
            work,
        )
        .unwrap();
    let tx = &mut Tx::default();
    state.open_space_editor(Some(space), tx);
    state.ask_delete_space(tx);
    assert!(matches!(
        &state.spaces_ui.editor.as_ref().unwrap().confirm,
        Some(SpaceConfirm::Favourites { delete, .. }) if delete.favourites() == [favourite]
    ));
    state.delete_space_confirmed(tx);
    state.cancel_delete_space();
    assert!(state.browser.spaces().get(space).is_some());
    assert_eq!(state.browser.space_profile(space), work);

    state.pick_space_profile(Some(play));
    state.save_space_editor(tx);
    assert!(state.spaces_ui.editor.is_none());
    assert_eq!(state.browser.space_profile(space), play);
    let kept = state.browser.tab(favourite).unwrap();
    assert_eq!(kept.profile(), work);
    assert_eq!(state.browser.home_space(kept), None);
    assert!(
        state.represented.contains_key(&work),
        "the hidden favourite still uses its profile"
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn the_creator_leaves_the_window_untinted_as_the_card_lands_in_the_dock() {
    for reduced in [false, true] {
        let mut window = window();
        window.set_system_reduced_motion(reduced);
        window.update(|state, tx| state.open_space_editor(None, tx));
        let draft = window.state.spaces_ui.editor.as_mut().unwrap();
        draft.name = elaris_ui::TextEdit::new("Reading");
        let id = window.state.browser.spaces().next_id().unwrap();
        let tint = format!("space-tint-{}", id.raw());
        let mark = format!("space-mark-{}", id.raw());
        window.frame(1.0);
        assert!(window.presented(&tint).is_none());
        let start = window.presented("space-name-row").unwrap().0;
        window.update(|state, tx| state.save_space_editor(tx));
        assert_eq!(window.state.browser.active_space(), id);
        let mut path = Vec::new();
        for _ in 0..60 {
            window.frame(0.016);
            assert!(window.presented(&tint).is_none());
            path.push(window.presented(&mark).unwrap().0[1]);
        }
        let end = *path.last().unwrap();
        if reduced {
            assert!((path[0] - end).abs() < 0.5, "{path:?}");
        } else {
            assert!(path[0] < (start[1] + end) / 2.0, "{path:?}");
            assert!(path.windows(2).all(|p| p[1] >= p[0] - 0.5), "{path:?}");
        }
    }
}

#[test]
fn new_space_modal_offers_data_choices_and_discards_without_creating() {
    let dir = tempfile::tempdir().unwrap();
    let _host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    let mut window = window();
    window.state.settings.containers_enabled = true;
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.frame(1.0);
    let [x, y, width, height] = window.presented("space-creator").unwrap().0;
    assert_eq!([x + width / 2.0, y + height / 2.0], [540.0, 360.0]);
    let click = |window: &mut Runtime<AppState>, key: &str| {
        let [x, y, w, h] = window.presented(key).unwrap().0;
        window.pointer_move(x + w / 2.0, y + h / 2.0);
        window.pointer_down(x + w / 2.0, y + h / 2.0);
        window.pointer_up(x + w / 2.0, y + h / 2.0);
        window.frame(1.0);
    };
    let ([.., foot, _, _], _) = window.presented("space-cancel").unwrap();
    assert!(window.presented("space-search-engine-field").is_none());
    for key in [
        "space-icon-button",
        "space-name",
        "space-separate-profile",
        "space-profile-field",
        "space-profile-options",
    ] {
        let ([left, top, w, h], _) = window.presented(key).unwrap();
        assert!(left >= x && left + w <= x + width, "{key} outside panel");
        assert!(top >= y && top + h <= foot, "{key} under the actions");
    }
    assert!(window.presented("space-container-field").is_none());
    click(&mut window, "space-separate-profile");
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .profile
            .is_none()
    );
    assert!(window.presented("space-container-field").is_none());
    assert!(window.presented("space-profile-field").is_none());
    click(&mut window, "space-separate-profile");
    assert!(window.presented("space-profile-field").is_some());
    click(&mut window, "space-cancel");
    assert!(!window.state.making_space());
    assert_eq!(window.state.browser.spaces().len(), 2);
}

#[test]
fn separate_space_profiles_are_created_only_on_save_and_can_be_shared() {
    let mut window = window();
    let dir = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    let original = window.state.browser.active_profile();
    let count = || host.list().unwrap().len();
    let initial = count();
    window.update(|state, tx| state.open_space_editor(None, tx));
    assert_eq!(
        window.state.spaces_ui.editor.as_ref().unwrap().profile,
        Some(original)
    );
    window.state.pick_space_profile(None);
    window.update(|state, tx| state.save_space_editor(tx));
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    window.state.close_space_editor();
    assert_eq!(count(), initial);

    window.update(|state, tx| state.open_space_editor(None, tx));
    window.state.pick_space_profile(None);
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Research");
    assert_eq!(count(), initial);
    window.update(|state, tx| state.save_space_editor(tx));
    assert!(window.state.spaces_ui.editor.is_none());
    let created = window.state.browser.active_profile();
    assert_ne!(created, original);
    assert_eq!(count(), initial + 1);
    assert!(
        host.list()
            .unwrap()
            .iter()
            .any(|p| p.id == created && p.name == "Research")
    );
    assert!(window.state.browser.profile_lease(created).is_some());

    window.update(|state, tx| state.open_space_editor(None, tx));
    window.state.pick_space_profile(Some(original));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Shared");
    window.update(|state, tx| state.save_space_editor(tx));
    assert_eq!(window.state.browser.active_profile(), original);
    assert_eq!(count(), initial + 1);
}

fn press_editor(window: &mut Runtime<AppState>, key: &str) {
    let (x, y) = window.find(key).unwrap_or_else(|| panic!("missing {key}"));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
}

fn icon_drawer() -> Runtime<AppState> {
    let mut window = window();
    window.poll = Some(crate::app::poll);
    let id = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    settle(&mut window);
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    window
}

#[test]
fn space_icon_drawer_folds_when_the_icon_lands() {
    let mut window = icon_drawer();
    let width = window.presented("space-icon-button").unwrap().0[2];
    let height = window.presented("space-icon-drawer").unwrap().0[3];
    press_editor(&mut window, "space-icon-moon");
    window.frame(0.0);
    for _ in 0..9 {
        window.frame(0.02);
    }
    assert_eq!(window.presented("space-icon-drawer").unwrap().0[3], height);
    for _ in 0..5 {
        window.frame(0.02);
        if window.presented("space-icon-drawer").unwrap().0[3] < height - 0.5 {
            assert_eq!(window.presented("space-icon-button").unwrap().0[2], width);
            settle(&mut window);
            assert!(window.presented("space-icons").is_none());
            window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-button")));
            return;
        }
    }
    panic!("the drawer was still open 280 ms after choosing an icon");
}

#[test]
fn space_icon_drawer_retarget_and_reopen_cancel_the_previous_landing() {
    let mut window = icon_drawer();
    press_editor(&mut window, "space-icon-moon");
    window.frame(0.0);
    window.frame(0.12);
    press_editor(&mut window, "space-icon-camera");
    window.frame(0.0);
    window.frame(0.15);
    assert!(window.presented("space-icons").is_some());
    assert_eq!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .icon
            .as_deref(),
        Some("camera")
    );
    press_editor(&mut window, "space-icon-button");
    window.frame(0.04);
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .icon_lands_at
            .is_none()
    );
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    assert!(window.presented("space-icons").is_some());
    window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-camera")));
}

#[test]
fn space_icon_drawer_reverses_mid_motion_and_returns_focus() {
    let mut window = window();
    window.poll = Some(crate::app::poll);
    window.update(|state, tx| state.open_space_editor(None, tx));
    settle(&mut window);
    let circle = window.presented("space-icon-button").unwrap().0;
    let name = window.presented("space-name").unwrap().0;
    press_editor(&mut window, "space-icon-button");
    window.frame(0.08);
    assert!(window.presented("space-icons").is_some());
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    assert!(window.presented("space-icons").is_none());
    assert_eq!(window.presented("space-name").unwrap().0, name);
    window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-button")));
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    assert_eq!(window.presented("space-icon-button").unwrap().0, circle);
    let [_, top, _, height] = window.presented("space-icons").unwrap().0;
    assert!(circle[1] + circle[3] <= top);
    assert!(top + height <= window.presented("space-name").unwrap().0[1]);
    let cell = window.presented("space-icon-camera").unwrap().0;
    press_editor(&mut window, "space-icon-camera");
    window.frame(0.0);
    window.frame(0.04);
    let flight = window.presented("space-icon-camera-glyph").unwrap().0;
    assert!(
        flight[1] > circle[1] + circle[3] / 2.0 && flight[1] < cell[1],
        "{flight:?}"
    );
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Default::default(),
    });
    settle(&mut window);
    assert!(window.presented("space-icons").is_none());
    assert_eq!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .icon
            .as_deref(),
        Some("camera")
    );
    window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-button")));
    window.set_system_reduced_motion(true);
    window.frame(0.0);
    press_editor(&mut window, "space-icon-button");
    window.frame(0.0);
    assert_eq!(window.presented("space-icons").unwrap().0[3], height);
    press_editor(&mut window, "space-icon-flask");
    window.frame(0.0);
    assert!(window.presented("space-icons").is_none());
    assert_eq!(window.presented("space-name").unwrap().0, name);
}

#[test]
fn compact_space_drawer_keeps_the_grid_above_the_footer() {
    let state = AppState::new(Some("elaris://newtab"));
    let mut window = Runtime::new(
        state,
        crate::ui::view,
        crate::ui::WINDOW_MIN_SIZE,
        Env::default(),
    );
    window.update(|state, tx| state.open_space_editor(None, tx));
    settle(&mut window);
    let circle = window.presented("space-icon-button").unwrap().0;
    window.poll = Some(crate::app::poll);
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    assert_eq!(window.presented("space-icon-button").unwrap().0, circle);
    let [_, y, _, h] = window.presented("space-icon-grid").unwrap().0;
    let [_, footer, _, height] = window.presented("space-save").unwrap().0;
    assert!(y + h <= footer && footer + height <= crate::ui::WINDOW_MIN_SIZE.1);
    press_editor(&mut window, "space-icon-grid");
    window.frame(0.04);
    window.update(|state, _| state.close_space_editor());
    settle(&mut window);
    assert!(window.state.spaces_ui.editor.is_none() && window.state.open_dropdown.is_none());
    assert!(window.presented("space-icon-grid-glyph").is_none());
}

#[test]
fn edit_space_moves_to_both_ends_without_wrapping() {
    let mut window = window();
    let id = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    settle(&mut window);
    press_editor(&mut window, "space-more");
    settle(&mut window);
    assert!(window.presented("space-profile-field").is_some());
    for (step, index) in [(-1, 0), (1, 1), (1, 1), (-1, 0)] {
        press_editor(&mut window, &format!("space-move-{step}"));
        settle(&mut window);
        assert_eq!(window.state.browser.spaces().index_of(id), Some(index));
    }
}

#[test]
fn editing_a_space_with_its_own_profile_keeps_container_and_search() {
    let state = AppState::new(Some("elaris://newtab"));
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    window.state.settings.containers_enabled = true;
    let id = window.state.browser.active_space();
    for single in [true, false] {
        if !single {
            let other = crate::profiles::other_profile_id();
            window.state.browser.add_profile(other, None);
            window
                .state
                .browser
                .create_space("Work", None, None, other)
                .unwrap();
        }
        window.update(|state, tx| state.open_space_editor(Some(id), tx));
        settle(&mut window);
        assert!(window.presented("space-container-field").is_none());
        assert!(window.presented("space-separate-profile").is_some());
        assert!(window.presented("space-profile-field").is_none());
        press_editor(&mut window, "space-more");
        settle(&mut window);
        for key in ["space-move--1", "space-move-1", "space-delete"] {
            assert_eq!(window.presented(key).is_none(), single, "{key}");
        }
        assert!(window.presented("space-profile-field").is_some());
        assert!(window.presented("space-container-field").is_none());
        assert!(window.presented("space-search-engine-field").is_some());
    }
}

#[test]
fn space_icons_can_be_chosen_discarded_and_cleared() {
    let mut window = window();
    window.poll = Some(crate::app::poll);
    let click = |window: &mut Runtime<AppState>, key: &str| {
        settle(window);
        press_editor(window, key);
        settle(window);
    };
    window.update(|state, tx| state.open_space_editor(None, tx));

    click(&mut window, "space-icon-button");
    assert!(window.presented("space-icon-folder").is_some());
    click(&mut window, "space-name");
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("Lab".into()),
        mods: Default::default(),
    });
    settle(&mut window);
    window.update(|state, tx| {
        assert_eq!(tx.focused(), Some("space-name"));
        assert_eq!(state.spaces_ui.editor.as_ref().unwrap().name.text, "Lab");
    });
    assert!(window.presented("space-icons").is_some());
    let escape = |window: &mut Runtime<AppState>| {
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: Default::default(),
        });
        settle(window);
    };
    escape(&mut window);
    assert!(window.presented("space-icons").is_none());
    assert!(window.state.making_space());
    click(&mut window, "space-icon-button");
    click(&mut window, "space-icon-flask");
    assert!(window.presented("space-icons").is_none());
    click(&mut window, "space-save");
    let id = window.state.browser.active_space();
    let mark = format!("space-mark-{}", id.raw());
    let icon =
        |window: &Runtime<AppState>| window.state.browser.spaces().get(id).unwrap().icon.clone();
    assert_eq!(icon(&window).as_deref(), Some("flask"));
    assert!(window.presented(&mark).unwrap().0[2] > crate::ui::theme::SPACE_DOT_SQUEEZED);
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    click(&mut window, "space-icon-button");
    click(&mut window, "space-icon-planet");
    click(&mut window, "space-icon-button");
    escape(&mut window);
    assert!(window.state.spaces_ui.editor.is_some());
    escape(&mut window);
    assert!(window.state.spaces_ui.editor.is_none());
    assert_eq!(icon(&window).as_deref(), Some("flask"));
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    click(&mut window, "space-icon-button");
    click(&mut window, "space-icon-none");
    click(&mut window, "space-save");
    assert_eq!(icon(&window), None);
    assert_eq!(
        window.presented(&mark).unwrap().0[2],
        crate::ui::theme::SPACE_DOT_OPEN
    );
}

#[test]
fn a_new_space_keeps_the_engine_picked_after_its_profile() {
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.update(|state, _| state.pick_space_profile(Some(other)));
    window.state.pick_space_engine(Some("brave".into()));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Reading");
    window.update(|state, tx| state.save_space_editor(tx));
    let id = window.state.browser.active_space();
    let made = window.state.browser.spaces().get(id).unwrap();
    assert_eq!(made.search_engine.as_deref(), Some("brave"));
    assert_eq!(window.state.browser.space_profile(id), other);
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    window.frame(1.0);
    press_editor(&mut window, "space-more");
    settle(&mut window);
    for key in ["space-search-engine-field", "space-search-engine-item1"] {
        let (x, y) = window.find(key).unwrap();
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        for _ in 0..40 {
            window.frame(0.016);
        }
    }
    let editor = window.state.spaces_ui.editor.as_ref().unwrap();
    let engine = editor.engine.clone();
    assert!(engine.is_some());
    window.update(|state, tx| state.save_space_editor(tx));
    let browser = &window.state.browser;
    let made = browser.spaces().get(browser.active_space()).unwrap();
    assert_eq!(made.name, "Reading");
    assert_eq!(made.search_engine, engine);
    assert_eq!(browser.space_profile(made.id), other);
}

#[test]
fn space_modal_dismisses_the_dropdown_before_the_editor() {
    let mut window = window();
    let first = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(first), tx));
    window.frame(1.0);
    press_editor(&mut window, "space-more");
    settle(&mut window);
    let ([x, y, w, h], _) = window.presented("space-search-engine-field").unwrap();
    window.pointer_move(x + w / 2.0, y + h / 2.0);
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    window.frame(1.0);
    assert_eq!(window.state.open_dropdown, Some("space-search-engine"));
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Default::default(),
    });
    window.frame(1.0);
    assert!(window.state.open_dropdown.is_none());
    assert!(window.state.spaces_ui.editor.is_some());
    window.pointer_move(20.0, 100.0);
    window.pointer_down(20.0, 100.0);
    window.pointer_up(20.0, 100.0);
    window.frame(1.0);
    assert!(window.state.spaces_ui.editor.is_none());
}

#[test]
fn the_space_engine_dropdown_sits_above_its_editor_and_dismisses_first() {
    let mut window = window();
    let first = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(first), tx));
    let settle = |window: &mut Runtime<AppState>| {
        for _ in 0..40 {
            window.frame(0.016);
        }
    };
    let click = |window: &mut Runtime<AppState>, (x, y)| {
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(window);
    };
    settle(&mut window);

    press_editor(&mut window, "space-more");
    settle(&mut window);
    let trigger = window.find("space-search-engine-field").unwrap();
    click(&mut window, trigger);
    let [left, top, width, height] = window.presented("space-editor").unwrap().0;
    let overlapping_choice = window
        .elements()
        .into_iter()
        .filter_map(|item| Some((item.key?, item.rect)))
        .filter(|(key, _)| {
            key.starts_with("space-search-engine-item") && key != "space-search-engine-item0"
        })
        .find_map(|(key, [x, y, w, h])| {
            let (x, y) = (x + w / 2.0, y + h / 2.0);
            (x > left && x < left + width && y > top && y < top + height).then_some((key, (x, y)))
        })
        .expect("a menu choice overlaps the owning dialog");
    let (x, y) = overlapping_choice.1;
    assert_eq!(
        window
            .element_at_with(x, y, elaris_ui::Pick::new().interactive(true))
            .and_then(|picked| picked.key().map(str::to_owned)),
        Some(overlapping_choice.0),
        "the visible menu row must win over the editor and its backdrop",
    );
    click(&mut window, (x, y));
    assert!(window.state.open_dropdown.is_none());
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .engine
            .is_some()
    );

    click(&mut window, trigger);
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    settle(&mut window);
    assert!(window.state.open_dropdown.is_none());
    assert!(
        window.state.spaces_ui.editor.is_some(),
        "Escape must close only the child first"
    );

    click(&mut window, trigger);
    click(&mut window, (1000.0, 600.0));
    assert!(window.state.open_dropdown.is_none());
    assert!(
        window.state.spaces_ui.editor.is_some(),
        "outside press must close only the child first"
    );
    click(&mut window, (1000.0, 600.0));
    assert!(window.state.spaces_ui.editor.is_none());
}

#[test]
fn a_crowded_dock_leaves_room_for_the_buttons_beside_it() {
    for count in [6, 16] {
        let mut state = AppState::new(Some("elaris://newtab"));
        state.settings.glass_enabled = false;
        state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
        for at in 1..count {
            state
                .browser
                .create_space(
                    &format!("Space {at}"),
                    None,
                    None,
                    elaris_core::context::ProfileId::DEFAULT,
                )
                .unwrap();
        }
        let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
        for _ in 0..10 {
            window.frame(0.016);
        }
        let rect = |key: &str| window.presented(key).expect(key).0;
        let [row_x, _, row_w, _] = rect("toolbar-end");
        let [dock_x, _, dock_w, _] = rect("space-dock");
        let [menu_x, _, menu_w, _] = rect("toolbar-menu");
        assert!(
            dock_x + dock_w <= menu_x,
            "the dock ends at {} over the menu at {menu_x}",
            dock_x + dock_w
        );
        assert!(
            menu_x + menu_w <= row_x + row_w,
            "Menu ends at {} past the row's end at {}",
            menu_x + menu_w,
            row_x + row_w
        );
    }
}

#[test]
fn a_crowded_customized_dock_keeps_its_cells_visible() {
    use elaris_core::settings::ToolbarItem::*;
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.glass_enabled = false;
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    state.settings.toolbar.end = vec![Spacer, Spaces, Spacer, Settings, Bookmarks, History];
    for at in 1..16 {
        state
            .browser
            .create_space(
                &format!("Space {at}"),
                None,
                None,
                elaris_core::context::ProfileId::DEFAULT,
            )
            .unwrap();
    }
    let ids: Vec<_> = state
        .browser
        .spaces()
        .all()
        .iter()
        .map(|space| space.id)
        .collect();
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    for at in 0..10 {
        window.update(|state, tx| {
            crate::app::poll(state, at as f64 * 0.016, tx);
        });
        window.frame(0.016);
    }
    let rect = |key: &str| window.presented(key).expect(key).0;
    let [row_x, _, row_w, _] = rect("toolbar-end");
    let [dock_x, _, dock_w, _] = rect("space-dock");
    let [settings_x, _, _, _] = rect("sidebar-settings");
    let [last_x, _, last_w, _] = rect("toolbar-history");
    assert!(dock_w >= 16.0 * crate::ui::theme::SPACE_DOT_SQUEEZED);
    assert!(dock_x + dock_w <= settings_x + 0.5);
    assert!(last_x + last_w <= row_x + row_w + 0.5);
    for id in ids {
        let [_, _, width, _] = rect(&format!("space-tab-{}", id.raw()));
        assert!(width >= crate::ui::theme::SPACE_DOT_SQUEEZED);
    }
}

#[test]
fn a_window_spanning_dock_does_not_use_the_sidebar_budget() {
    use elaris_core::settings::ToolbarItem::*;
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.glass_enabled = false;
    state.settings.collapsed_toolbar = true;
    state.sidebar.collapsed = true;
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    state.settings.toolbar.start = vec![Spaces];
    state.settings.toolbar.end.retain(|item| *item != Spaces);
    for at in 1..10 {
        state
            .browser
            .create_space(
                &format!("Space {at}"),
                None,
                None,
                elaris_core::context::ProfileId::DEFAULT,
            )
            .unwrap();
    }
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    for _ in 0..10 {
        window.frame(0.016);
    }
    let dock = window
        .presented("space-dock")
        .expect("the window-spanning dock")
        .0;
    assert_eq!(dock[2], 10.0 * crate::ui::theme::SPACE_CELL_MAX);
}

#[test]
fn tab_reaches_settings_and_the_arrows_stay_among_the_spaces() {
    use elaris_ui::{Key, KeyEvent, Mods};

    let mut window = window();
    window.update(|state, _| {
        *state.settings.toolbar.end.last_mut().unwrap() =
            elaris_core::settings::ToolbarItem::Settings;
    });
    window.frame(1.0);
    let ids: Vec<_> = window
        .state
        .browser
        .spaces()
        .all()
        .iter()
        .map(|space| format!("space-tab-{}", space.id.raw()))
        .collect();
    let press = |window: &mut Runtime<AppState>, key: Key| {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        for _ in 0..5 {
            window.frame(0.016);
        }
        let mut focused = None;
        window.update(|_, tx| focused = tx.focused().map(str::to_owned));
        focused
    };
    let focus = |window: &mut Runtime<AppState>, key: &str| {
        let key = key.to_owned();
        window.update(move |_, tx| tx.focus(key.as_str(), true));
        window.frame(0.016);
    };

    focus(&mut window, &ids[0]);
    assert_eq!(
        press(&mut window, Key::Tab).as_deref(),
        Some("sidebar-settings"),
        "Tab leaves the space radiogroup for Settings"
    );
    focus(&mut window, &ids[1]);
    assert_eq!(
        press(&mut window, Key::Right).as_deref(),
        Some(ids[0].as_str()),
        "Right wraps from the last space to the first"
    );
}

#[test]
fn a_space_preview_opens_with_its_divider_when_it_shows_no_favourites() {
    let mut window = window();
    window.update(|state, _| {
        let home = state.browser.active_space();
        let work = state.neighbour_space(1).unwrap();
        let tab = state.browser.open_tab("https://fav.example/").unwrap();
        state
            .browser
            .move_tab_to(tab, crate::tab::TabSection::Favourite, 0)
            .unwrap();
        state.browser.focus_space(work);
        state.browser.open_tab("https://work.example/").unwrap();
        state.browser.focus_space(home);
    });
    window.frame(0.0);
    drag(&mut window, &[(-105.0, 0.0)]);
    for separate in [false, true] {
        window.update(|state, _| state.set_separate_favourites(separate));
        window.frame(0.0);
        assert!(window.presented("space-ghost").is_some());
        assert_eq!(
            window.presented("ghost-regular-divider").is_some(),
            separate
        );
    }
}

#[test]
fn clicking_or_swiping_spaces_returns_to_a_favourite_and_falls_back_if_closed() {
    use crate::tab::TabSection;

    let settle = |window: &mut Runtime<AppState>| {
        for _ in 0..60 {
            window.frame(0.016);
        }
    };

    for separate in [false, true] {
        let mut window = window();
        let mut ids = None;
        window.update(|state, _| {
            state.set_separate_favourites(separate);
            let first = state.browser.active_space();
            let second = state.neighbour_space(1).unwrap();
            let first_tab = state
                .browser
                .section_tabs(TabSection::Regular)
                .next()
                .unwrap()
                .id();
            let fav = state.browser.open_tab("https://fav.example/").unwrap();
            state
                .browser
                .move_tab_to(fav, TabSection::Favourite, 0)
                .unwrap();
            state.browser.focus_space(second);
            let second_tab = state.browser.open_tab("https://second.example/").unwrap();
            state.browser.focus_space(first);
            state.browser.activate_tab(fav);
            ids = Some((first, second, first_tab, second_tab, fav));
        });
        let (first, second, first_tab, second_tab, fav) = ids.unwrap();
        settle(&mut window);

        // Clicking to switch A -> B -> A returns to the favourite.
        window.update(|state, tx| state.switch_space(second, tx));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), second);
        assert_eq!(
            window.state.browser.active_tab().map(Tab::id),
            Some(second_tab)
        );
        window.update(|state, tx| state.switch_space(first, tx));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), first);
        assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(fav));

        // Swiping A -> B -> A returns to the favourite too.
        let travel = window.state.sidebar.width * 1.2;
        drag(&mut window, &[(-travel, 0.0)]);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), second);
        assert_eq!(
            window.state.browser.active_tab().map(Tab::id),
            Some(second_tab)
        );

        drag(&mut window, &[(travel, 0.0)]);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), first);
        assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(fav));

        // Closing the favourite while in B makes swiping back to A fall back to A's tab.
        drag(&mut window, &[(-travel, 0.0)]);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), second);
        window.update(|state, _| {
            state.browser.close_tab(fav);
        });
        settle(&mut window);
        drag(&mut window, &[(travel, 0.0)]);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), first);
        assert_eq!(
            window.state.browser.active_tab().map(Tab::id),
            Some(first_tab)
        );
    }
}

#[test]
fn space_tint_and_grain_follow_the_drag_then_settle_or_reverse() {
    use elaris_session::spaces::SpaceTheme;
    let (mut window, first, second) = swipe_window();
    window.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    window.update(|state, tx| {
        state.settings.webpage_themes = false;
        state.settings.glass_enabled = false;
        state.settings.grain_enabled = false;
        state.browser.set_space_theme(
            second,
            Some(SpaceTheme {
                intensity: 45,
                noise: 100,
                ..Default::default()
            }),
        );
        tx.settle();
    });
    window.frame(1.0);
    let sample = |ui: &mut Runtime<AppState>| {
        let pixels = ui.capture_subtree_pixels("window-tint").unwrap();
        let rgba = pixels.rgba();
        let alpha = rgba[3];
        let grain = ui
            .capture_subtree_pixels("window-grain")
            .map_or(0, |p| p.rgba()[3]);
        (alpha, grain)
    };
    let plain = sample(&mut window);
    let width = window.state.sidebar.width;
    drag(&mut window, &[(-width, 0.0)]);
    let half = sample(&mut window);
    assert!(
        half.0 < plain.0 && half.1 > plain.1,
        "{plain:?} -> {half:?}"
    );
    window.frame(0.2);
    assert_eq!(sample(&mut window), half);
    window.wheel_event(pad(width * 0.5, 0.0, GesturePhase::Moved));
    window.frame(0.016);
    let back = sample(&mut window);
    assert!(half.0 < back.0 && back.0 < plain.0 && back.1 < half.1);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.frame(0.016);
    assert_ne!(sample(&mut window), plain);
    assert!(crate::ui::theme::window_glass_requested(&window.state));
    window.frame(1.0);
    assert_eq!(window.state.browser.active_space(), first);
    assert_eq!(sample(&mut window), plain);
    assert!(!crate::ui::theme::window_glass_requested(&window.state));

    drag(&mut window, &[(-width * 1.2, 0.0)]);
    let held = sample(&mut window);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.frame(0.032);
    let moving = sample(&mut window);
    window.frame(1.0);
    let end = sample(&mut window);
    assert_eq!(window.state.browser.active_space(), second);
    assert!(end.0 < moving.0 && moving.0 < held.0 && held.0 < half.0);
    assert!(end.1 > moving.1 && moving.1 >= held.1 && held.1 > half.1);

    window.set_system_reduced_motion(true);
    drag(&mut window, &[(width * 1.2, 0.0)]);
    assert_eq!(sample(&mut window), end);
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.frame(0.016);
    assert_eq!(window.state.browser.active_space(), first);
    assert_eq!(sample(&mut window), plain);
}

#[test]
fn catching_a_direct_space_switch_keeps_the_displayed_gradient() {
    use elaris_session::spaces::{SpaceTheme, ThemeMode};
    for skip in [false, true] {
        let (mut window, first, second) = swipe_window();
        window.update(|state, tx| {
            state.settings.webpage_themes = false;
            state.settings.glass_enabled = false;
            state.browser.set_space_theme(
                first,
                Some(SpaceTheme {
                    mode: ThemeMode::Light,
                    glass: false,
                    ..Default::default()
                }),
            );
            if skip {
                state
                    .browser
                    .create_space("Third", None, None, state.browser.active_profile())
                    .unwrap();
            }
            state.browser.focus_space(first);
            tx.settle();
        });
        window.frame(1.0);
        let target = if skip {
            window.state.neighbour_space(2).unwrap()
        } else {
            second
        };
        let sample = |ui: &mut Runtime<AppState>| {
            let tint = ui.capture_subtree_pixels("window-tint").unwrap();
            let rgba = tint.rgba();
            [0, 320, 639].map(|y| rgba[4 * 960 * y])
        };
        let initial = sample(&mut window);
        window.update(|state, tx| state.switch_space(target, tx));
        window.frame(0.032);
        let moving = sample(&mut window);
        assert_ne!(moving, initial);
        drag(&mut window, &[(8.0, 0.0)]);
        let caught = sample(&mut window);
        for (a, b) in moving.into_iter().zip(caught) {
            assert!(a.abs_diff(b) <= 8, "skip={skip} {moving:?} -> {caught:?}");
        }
    }
}

fn lift_before_new_touch(window: &mut Runtime<AppState>) {
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Began).momentum(true));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended).momentum(true));
}

#[test]
fn catching_a_cancelled_swipe_uses_the_neighbour_for_window_and_page_grain() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.neighbour_space(1).unwrap();
    window.update(|state, tx| {
        state.settings.webpage_themes = false;
        state.settings.grain_enabled = false;
        state.browser.set_space_theme(
            second,
            Some(elaris_session::spaces::SpaceTheme {
                noise: 100,
                ..Default::default()
            }),
        );
        let third = state
            .browser
            .create_space("Third", None, None, state.browser.active_profile())
            .unwrap();
        state.browser.focus_space(third);
        state.browser.open_tab("elaris://history").unwrap();
        state.browser.focus_space(first);
        tx.settle();
    });
    window.frame(1.0);
    window.update(|state, tx| state.switch_space_beside(2, tx));
    settle(&mut window);
    let grain = |ui: &mut Runtime<AppState>| {
        ["window-grain", "pane-grain-0"]
            .map(|key| ui.capture_subtree_pixels(key).unwrap().rgba()[3])
    };
    let width = window.state.sidebar.width;
    drag(&mut window, &[(width * 0.8, 0.0)]);
    let [outside, inside] = grain(&mut window);
    assert!(
        outside > 0 && outside == inside,
        "{outside} vs {inside}, offset {}",
        window.state.spaces_ui.position
    );
    lift_before_new_touch(&mut window);
    window.frame(0.032);
    let returning = grain(&mut window);
    drag(&mut window, &[(10.0, 0.0)]);
    assert!(window.state.spaces_ui.swiping());
    let caught = grain(&mut window);
    assert!(caught[0] > 0 && caught[0] == caught[1]);
    assert!(
        caught[0].abs_diff(returning[0]) <= 1,
        "{returning:?} -> {caught:?}"
    );
}

#[test]
fn interrupting_a_jump_retains_the_blend_but_can_reach_the_skipped_space() {
    for cancel in [false, true] {
        let (mut window, first, second) = swipe_window();
        window.update(|state, tx| {
            state.settings.webpage_themes = false;
            state.settings.grain_enabled = false;
            state.browser.set_space_theme(
                if cancel { first } else { second },
                Some(elaris_session::spaces::SpaceTheme {
                    noise: 100,
                    ..Default::default()
                }),
            );
            let third = state
                .browser
                .create_space("Third", None, None, state.browser.active_profile())
                .unwrap();
            state.browser.focus_space(third);
            state.browser.open_tab("elaris://history").unwrap();
            state.browser.focus_space(first);
            tx.settle();
        });
        window.frame(1.0);
        let grain = |ui: &mut Runtime<AppState>| {
            ui.capture_subtree_pixels("window-grain").unwrap().rgba()[3]
        };
        window.update(|state, tx| state.switch_space_beside(2, tx));
        window.frame(if cancel { 0.032 } else { 0.1 });
        let width = window.state.sidebar.width;
        drag(&mut window, &[(8.0, 0.0)]);
        if cancel {
            lift_before_new_touch(&mut window);
            window.frame(0.032);
            let returning = grain(&mut window);
            assert!(returning > 1);
            drag(&mut window, &[(8.0, 0.0)]);
            assert!(window.state.spaces_ui.swiping());
            let caught = grain(&mut window);
            assert!(returning.abs_diff(caught) <= 1, "{returning} -> {caught}");
        } else {
            window.wheel_event(pad(2.0 * width, 0.0, GesturePhase::Moved));
            window.frame(0.016);
            let preview = grain(&mut window);
            window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
            window.frame(1.0);
            assert_eq!(window.state.browser.active_space(), second);
            assert_eq!(preview, grain(&mut window));
        }
    }
}

#[test]
fn a_swipe_after_two_quick_switches_keeps_the_departing_grain() {
    let (mut window, first, second) = swipe_window();
    window.update(|state, tx| {
        state.settings.webpage_themes = false;
        state.settings.grain_enabled = false;
        state.browser.set_space_theme(
            first,
            Some(elaris_session::spaces::SpaceTheme {
                noise: 100,
                ..Default::default()
            }),
        );
        let third = state
            .browser
            .create_space("Third", None, None, state.browser.active_profile())
            .unwrap();
        state.browser.focus_space(third);
        state.browser.open_tab("elaris://history").unwrap();
        state.browser.focus_space(first);
        tx.settle();
    });
    window.frame(1.0);
    window.update(|state, tx| state.switch_space(second, tx));
    window.frame(0.032);
    window.update(|state, tx| state.switch_space_beside(1, tx));
    window.frame(0.032);
    let grain =
        |ui: &mut Runtime<AppState>, key: &str| ui.capture_subtree_pixels(key).unwrap().rgba()[3];
    let moving = grain(&mut window, "window-grain");
    assert!(moving > 2);
    drag(&mut window, &[(8.0, 0.0)]);
    let held = grain(&mut window, "window-grain");
    assert!(held.abs_diff(moving) <= 2, "{moving} -> {held}");
    drag(&mut window, &[(12.0, 0.0)]);
    assert_eq!(
        grain(&mut window, "window-grain"),
        grain(&mut window, "pane-grain-0")
    );
}

#[test]
fn a_swipe_previews_the_next_profiles_own_glass_and_grain() {
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let work = profiles.services(other).unwrap();
    let mut state = AppState::new(Some("https://first.example"));
    state.settings.webpage_themes = false;
    state.settings.grain_enabled = false;
    state.settings.glass_enabled = false;
    let mut look = state.settings.clone();
    look.glass_enabled = true;
    look.grain_enabled = true;
    look.grain = 100;
    work.shared().sharing().choose(Default::default(), &look);
    work.shared().publish_settings(&look);
    state.browser.add_profile(other, None);
    state.represented.insert(other, work);
    let first = state.browser.active_space();
    state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(first);
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    settle(&mut window);
    let width = window.state.sidebar.width;
    drag(&mut window, &[(-width, 0.0)]);
    assert!(window.state.spaces_ui.swiping());
    assert!(crate::ui::theme::window_glass_requested(&window.state));
    assert!(
        window
            .capture_subtree_pixels("window-grain")
            .unwrap()
            .rgba()[3]
            > 0
    );
}
