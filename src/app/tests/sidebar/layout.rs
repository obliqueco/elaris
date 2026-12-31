// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn layout_submenu_stays_open_across_parent_rows_until_the_pointer_turns_away() {
    use elaris_ui::{Env, PointerPress, Runtime};

    // At the right window edge the submenu opens to the left.
    for x in [40.0, 920.0] {
        let mut state = AppState::new(Some("one.example"));
        state.open_context_menu(None, PointerPress { x, y: 80.0 });
        let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        settle(&mut window);
        let row = |window: &Runtime<AppState>, label: &str| {
            window
                .elements()
                .into_iter()
                .find(|item| !item.exiting && item.label.as_deref() == Some(label))
                .unwrap()
                .rect
        };
        let [left, top, width, height] = row(&window, "Browser Layout");
        let (x, y) = (left + width / 2.0, top + height / 2.0);
        window.pointer_move(x, y);
        settle(&mut window);
        let [edge, top, width, height] = row(&window, "Compact toolbar");
        let end = if edge > x {
            edge + 2.0
        } else {
            edge + width - 2.0
        };
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            window.pointer_move(x + (end - x) * t, y + (top + height / 2.0 - y) * t);
            window.frame(1.0 / 60.0);
            assert!(window.state.open_menu_submenu.is_some(), "step {step}");
        }
        settle(&mut window);
        assert!(window.state.open_menu_submenu.is_some());
        window.pointer_move(x, y + 3.0 * height);
        settle(&mut window);
        assert!(window.state.open_menu_submenu.is_none());
    }
}

#[test]
fn a_hidden_sidebar_can_take_the_toolbar_along() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    state.settings.collapsed_toolbar = false;
    assert!(state.toolbar_hidden() && !state.toolbar_address_bar());
    let runtime = peeking_runtime(state);

    let panel = element_rect(&runtime, "sidebar-peek").expect("the sidebar floats in");
    let inset = runtime.state.page_inset();
    assert_eq!(
        [panel[0], panel[1], panel[3]],
        [inset, inset, 640.0 - 2.0 * inset]
    );
    assert!(
        element_rect(&runtime, "header").is_none(),
        "no toolbar over the page"
    );
    for key in ["sidebar-peek-header", "toggle-sidebar", "omnibox-launcher"] {
        let rect = element_rect(&runtime, key).unwrap_or_else(|| panic!("{key} floats in"));
        assert!(rect[0] >= panel[0] && rect[0] + rect[2] <= panel[0] + panel[2]);
    }
}

#[cfg(elaris_ui = "macos")]
#[test]
fn a_floating_toolbar_reserves_the_native_traffic_light_slot() {
    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    state.settings.collapsed_toolbar = false;
    let mut runtime = peeking_runtime(state);
    let inset = crate::ui::theme::traffic_lights_origin().0
        + crate::ui::theme::TrafficLights::current().width();
    runtime.set_titlebar_inset(inset);
    for _ in 0..35 {
        runtime.frame(1.0 / 60.0);
    }

    let controls = element_rect(&runtime, "window-controls").expect("traffic-light placeholders");
    let (_, native_y) = crate::ui::theme::native_titlebar(
        crate::ui::theme::HEADER_HEIGHT,
        runtime.state.page_inset(),
    )
    .traffic_lights_origin()
    .expect("the macOS titlebar places its traffic lights");
    assert_eq!(
        controls[1],
        native_y,
        "traffic-light placeholders {controls:?}, header {:?}",
        element_rect(&runtime, "sidebar-peek-header")
    );
    let toggle = element_rect(&runtime, "toggle-sidebar").expect("the sidebar toggle");
    assert!(toggle[0] >= controls[0] + controls[2] + crate::ui::theme::NAV_GAP);
}

#[test]
fn new_windows_open_the_sidebar_as_it_was_last_left() {
    use elaris_ui::{Env, Runtime};

    let state = AppState::new(Some("one.example"));
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    let handle = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("sidebar-resize"))
        .unwrap()
        .rect;
    let (x, y) = (handle[0] + handle[2] / 2.0, handle[1] + handle[3] / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x + 40.0, y);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_up(x + 40.0, y);
    runtime.frame(2.0 / 60.0);
    runtime.update(crate::ui::toggle_sidebar);

    let settings = &runtime.state.settings;
    assert_eq!(settings.sidebar_width, Some(300));
    assert!(settings.sidebar_collapsed);
    let sidebar = crate::ui::SidebarState::remembered(settings);
    assert_eq!(sidebar.width, 300.0);
    assert!(sidebar.collapsed);
}

#[test]
fn the_gap_beside_the_page_matches_the_gap_below_it() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.sidebar_side = side;
        let tab = state.browser.active_tab().unwrap().id();
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);
        let page = element_rect(&runtime, &format!("web-pane-{}", tab.raw())).expect("page");
        let row = element_rect(&runtime, &format!("tab-{}", tab.raw())).expect("tab row");
        let below = 640.0 - (page[1] + page[3]);
        let beside = match side {
            SidebarSide::Left => page[0] - (row[0] + row[2]),
            SidebarSide::Right => row[0] - (page[0] + page[2]),
        };
        assert!(
            (beside - below).abs() < 0.5,
            "{side:?}: beside {beside}, below {below}"
        );
    }
}

#[test]
fn sidebar_reverses_toward_its_remembered_width() {
    for reduced in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        state.set_reduce_motion(reduced);
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let expanded = element_rect(&runtime, "sidebar").unwrap()[2];
        runtime.update(crate::ui::toggle_sidebar);
        runtime.frame(0.025);
        let closing = element_rect(&runtime, "sidebar").unwrap()[2];
        assert!(closing < expanded);
        if !reduced {
            assert!(closing > 0.0);
        }
        runtime.update(crate::ui::toggle_sidebar);
        runtime.frame(0.0);
        let reversed = element_rect(&runtime, "sidebar").unwrap()[2];
        if !reduced {
            assert!((reversed - closing).abs() < 0.5);
        }
        runtime.frame(1.0);
        assert!(!runtime.state.sidebar.collapsed);
        assert!((element_rect(&runtime, "sidebar").unwrap()[2] - expanded).abs() < 0.5);
    }
}

#[test]
fn resize_release_starts_at_the_dragged_width_and_a_new_drag_can_cancel_it() {
    use crate::ui::theme::SIDEBAR_MAX_WIDTH;
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("one.example"));
    state.sidebar.width = SIDEBAR_MAX_WIDTH - 10.0;
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    let x = runtime.state.sidebar.width;
    let y = 120.0;
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x + 40.0, y);
    runtime.frame(0.024);
    let released = runtime.state.sidebar.width;
    assert!(released > SIDEBAR_MAX_WIDTH);
    runtime.pointer_up(x + 40.0, y);
    runtime.frame(0.0);
    assert_eq!(runtime.state.sidebar.width, released);

    runtime.frame(0.070);
    runtime.update_if(crate::ui::settle_sidebar);
    let current = runtime.state.sidebar.width;
    assert_ne!(current, released);
    runtime.frame(0.0);
    runtime.pointer_move(current, y);
    runtime.pointer_down(current, y);
    runtime.frame(0.0);
    runtime.pointer_move(current - 100.0, y);
    runtime.frame(0.019);
    assert!(runtime.state.sidebar.width < SIDEBAR_MAX_WIDTH);
    runtime.cancel_pointer();
    runtime.frame(0.0);
    assert_eq!(runtime.state.sidebar.width, current.min(SIDEBAR_MAX_WIDTH));
    runtime.frame(1.0);
    assert!(!runtime.update_if(crate::ui::settle_sidebar));
}

#[test]
fn space_heading_opens_actions_and_can_be_hidden() {
    let mut state = AppState::new(Some("one.example"));
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(work);
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    settle(&mut window);
    let key = format!("space-heading-{}", work.raw());
    assert!(element_rect(&window, &key).is_some());
    click(&mut window, "space-actions");
    assert!(
        window
            .elements()
            .iter()
            .any(|item| item.label.as_deref() == Some("Edit Space…"))
    );
    window.update(|state, _| state.set_show_space_name(false));
    settle(&mut window);
    assert!(!window.state.spaces_ui.menu_open);
    assert!(element_rect(&window, &key).is_none());
    assert!(element_rect(&window, "space-actions").is_none());
}

#[test]
fn single_space_hides_sidebar_space_chrome_until_a_second_space_exists() {
    let state = AppState::new(Some("one.example"));
    let first = state.browser.active_space();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    settle(&mut window);
    assert!(element_rect(&window, "space-dock").is_none());
    assert!(element_rect(&window, &format!("space-heading-{}", first.raw())).is_none());
    assert!(element_rect(&window, "toolbar-menu").is_some());

    window.update(|state, tx| {
        let id = state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        state.switch_space(id, tx);
    });
    let second = window.state.browser.active_space();
    settle(&mut window);
    assert!(element_rect(&window, "space-dock").is_some());
    assert!(element_rect(&window, &format!("space-heading-{}", second.raw())).is_some());

    window.update(|state, tx| {
        assert!(state.browser.delete_space(second).is_some());
        state.switch_space(first, tx);
    });
    settle(&mut window);
    assert!(element_rect(&window, "space-dock").is_none());
    assert!(element_rect(&window, &format!("space-heading-{}", first.raw())).is_none());
    assert!(element_rect(&window, "toolbar-menu").is_some());
}

#[test]
fn single_space_hides_horizontal_tabs_space_switcher_until_a_second_space_exists() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.tab_layout = elaris_core::settings::TabLayout::Horizontal;
    let first = state.browser.active_space();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    settle(&mut window);
    assert!(element_rect(&window, "toolbar-spaces").is_none());

    window.update(|state, tx| {
        let id = state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        state.switch_space(id, tx);
    });
    let second = window.state.browser.active_space();
    settle(&mut window);
    assert!(element_rect(&window, "toolbar-spaces").is_some());

    window.update(|state, tx| {
        assert!(state.browser.delete_space(second).is_some());
        state.switch_space(first, tx);
    });
    settle(&mut window);
    assert!(element_rect(&window, "toolbar-spaces").is_none());
}
