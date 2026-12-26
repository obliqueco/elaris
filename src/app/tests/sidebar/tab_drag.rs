// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_tab_dropped_in_a_later_space_stays_in_the_sidebar_as_it_settles() {
    use elaris_ui::{Env, Runtime};

    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.sidebar_side = side;
        let work = state
            .browser
            .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
        state.browser.focus_space(work);
        let first = state.browser.open_tab("two.example").unwrap();
        let second = state.browser.open_tab("three.example").unwrap();
        let third = state.browser.open_tab("four.example").unwrap();
        let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        settle(&mut window);
        let row = |id: TabId| window.presented(&format!("tab-{}", id.raw())).unwrap().0;
        let [left, top, _, height] = row(second);
        let [_, bottom, _, _] = row(third);
        let x = left + 24.0;
        let y = top + height / 2.0;
        let drop_y = bottom + height / 2.0 + 5.0;

        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.frame(0.0);
        window.pointer_move(x, drop_y);
        window.frame(1.0 / 60.0);
        assert!(window.state.tab_drag.is_dragging());
        window.pointer_up(x, drop_y);
        let mut saw_card = false;
        for _ in 0..60 {
            window.frame(1.0 / 60.0);
            if let Some(([card_x, ..], _)) = window.presented("tab-drag-visual") {
                saw_card = true;
                assert!(
                    (card_x - left).abs() < 1.0,
                    "{side:?} card moved from {left} to {card_x}"
                );
            }
        }
        assert_eq!(
            window
                .state
                .browser
                .space_tabs()
                .map(Tab::id)
                .collect::<Vec<_>>(),
            [first, third, second]
        );
        assert!(saw_card && window.state.tab_drag.visual().is_none());
    }
}

#[test]
fn tab_reorder_survives_polling_with_tabs_in_another_space() {
    use elaris_ui::{Env, Runtime, Tx};

    let mut state = AppState::new(Some("home.example"));
    let home_tab = state.browser.active_tab().unwrap().id();
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    state.browser.focus_space(work);
    let first = state.browser.open_tab("first.example").unwrap();
    let second = state.browser.open_tab("second.example").unwrap();
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    settle(&mut window);
    let row = |id: TabId| window.presented(&format!("tab-{}", id.raw())).unwrap().0;
    let [left, top, _, height] = row(first);
    let x = left + 24.0;
    let y = top + height / 2.0;
    let drop_y = row(second)[1] + height / 2.0 + 5.0;
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move(x, drop_y);
    window.frame(1.0 / 60.0);
    assert!(window.state.tab_drag.is_dragging());
    crate::app::poll(&mut window.state, 1.0, &mut Tx::default());
    assert!(window.state.tab_drag.is_dragging());
    window.pointer_up(x, drop_y);
    settle(&mut window);
    let browser = &window.state.browser;
    assert_eq!(
        browser.space_tabs().map(Tab::id).collect::<Vec<_>>(),
        [second, first]
    );
    assert!(browser.tab(home_tab).is_some());
}

#[test]
fn dragging_a_background_tab_reorders_live_without_activating_it() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);

    let rect = |runtime: &Runtime<AppState>, id: TabId| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(&format!("tab-{}", id.raw())))
            .unwrap()
            .rect
    };
    let before_first_y = rect(&runtime, first)[1];
    let second_rect = rect(&runtime, second);
    let third_rect = rect(&runtime, third);
    let before_order = [first, second, third];
    let pointer_x = second_rect[0] + 24.0;
    let pointer_y = second_rect[1] + second_rect[3] / 2.0;
    runtime.pointer_move(pointer_x, pointer_y);
    runtime.pointer_down(pointer_x, pointer_y);
    runtime.frame(0.0);
    runtime.pointer_move(pointer_x, third_rect[1] + third_rect[3] / 2.0 + 5.0);
    runtime.frame(1.0 / 60.0);

    assert!(runtime.state.tab_drag.is_dragging());
    assert_eq!(
        runtime
            .state
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        before_order,
        "the browser order stays committed until release"
    );
    // The spot to pin into grows in above the list, so rows are measured from the first tab.
    let first_rect = rect(&runtime, first);
    let third_mid_y = rect(&runtime, third)[1] - first_rect[1];
    assert!(
        third_mid_y < third_rect[1] - before_first_y
            && third_mid_y > second_rect[1] - before_first_y,
        "the neighbouring row starts moving into the preview slot"
    );

    let release_y = third_rect[1] + third_rect[3] / 2.0 + 5.0;
    let dragged_visual = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("tab-drag-visual"))
        .expect("drag overlay is visible");
    assert!(
        (dragged_visual.rect[0] - second_rect[0]).abs() < 0.1,
        "drag visual x {} differs from row x {}",
        dragged_visual.rect[0],
        second_rect[0]
    );
    assert!(
        (dragged_visual.rect[1] - (release_y - second_rect[3] / 2.0)).abs() < 0.1,
        "drag visual y {} differs from expected row y {}",
        dragged_visual.rect[1],
        release_y - second_rect[3] / 2.0
    );
    runtime.pointer_up(pointer_x, release_y);
    runtime.frame(1.0 / 60.0);

    assert_eq!(
        runtime
            .state
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        [first, third, second]
    );
    assert_eq!(runtime.state.browser.active_tab().map(Tab::id), Some(first));
    assert!(
        runtime.state.tab_drag.visual().is_some(),
        "the drop is still settling"
    );
}

#[test]
fn dragging_a_tab_in_a_window_without_pinned_tabs_offers_a_spot_to_pin_it() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("one.example"));
    state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    let spot = "pinned-drop-placeholder";
    assert!(element_rect(&runtime, spot).is_none());

    let [x, y, w, h] = element_rect(&runtime, &format!("tab-{}", third.raw())).unwrap();
    let [x, y] = [x + w / 2.0, y + h / 2.0];
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x, y + 12.0);
    runtime.frame(1.0 / 60.0);
    runtime.frame(2.0 / 60.0);
    assert!(element_rect(&runtime, spot).is_some());
    let growing = element_rect(&runtime, "pinned-section").unwrap()[3];
    assert!(
        growing < crate::ui::theme::ROW_HEIGHT,
        "the spot's space opens smoothly rather than at once: {growing}"
    );
    for frame in 3..60 {
        runtime.frame(f64::from(frame) / 60.0);
    }
    let [sx, sy, sw, sh] = element_rect(&runtime, spot).unwrap();
    assert_eq!(sh, crate::ui::theme::ROW_HEIGHT);

    let [x, y] = [sx + sw / 2.0, sy + sh / 2.0];
    runtime.pointer_move(x, y);
    runtime.frame(61.0 / 60.0);
    runtime.pointer_up(x, y);
    for frame in 62..120 {
        runtime.frame(f64::from(frame) / 60.0);
    }
    assert_eq!(
        runtime.state.browser.tab(third).map(Tab::section),
        Some(TabSection::Pinned)
    );
    assert!(element_rect(&runtime, spot).is_none());
}

#[test]
fn escape_cancels_a_live_tab_preview_without_persisting_an_order_change() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    let row = |runtime: &Runtime<AppState>, id: TabId| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(&format!("tab-{}", id.raw())))
            .unwrap()
            .rect
    };
    let second_rect = row(&runtime, second);
    let third_rect = row(&runtime, third);
    let (x, y) = (second_rect[0] + 24.0, second_rect[1] + second_rect[3] / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x, third_rect[1] + third_rect[3] / 2.0 + 5.0);
    runtime.frame(1.0 / 60.0);
    assert!(runtime.state.tab_drag.is_dragging());

    runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    runtime.frame(1.0 / 60.0);

    assert_eq!(
        runtime
            .state
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        [first, second, third]
    );
    assert!(!runtime.state.tab_drag.is_dragging());
    assert!(
        runtime.state.tab_drag.visual().is_some(),
        "cancellation settles the shared visual back to its source"
    );
}

#[test]
fn a_tab_dropped_under_the_tab_list_lands_last() {
    use elaris_ui::{Env, Runtime};

    // In the blank space of the list, then on the sidebar's foot below it.
    for on_foot in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        let first = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("two.example").unwrap();
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        settle(&mut runtime);
        let row = element_rect(&runtime, &format!("tab-{}", first.raw())).unwrap();
        let list = element_rect(&runtime, "tabs-scroll").unwrap();
        let sidebar = element_rect(&runtime, "sidebar-body").unwrap();
        let (x, y) = (row[0] + 24.0, row[1] + row[3] / 2.0);
        let end = if on_foot { sidebar } else { list };
        let drop_y = end[1] + end[3] - 4.0;
        assert_eq!(drop_y > list[1] + list[3], on_foot);

        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.frame(0.0);
        runtime.pointer_move(x, drop_y);
        runtime.frame(1.0 / 60.0);
        runtime.pointer_up(x, drop_y);
        settle(&mut runtime);

        assert_eq!(
            runtime
                .state
                .browser
                .tabs()
                .iter()
                .map(Tab::id)
                .collect::<Vec<_>>(),
            [second, first],
            "on the foot: {on_foot}"
        );
    }
}
