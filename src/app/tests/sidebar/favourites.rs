// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn favourite_tiles_fill_each_responsive_row() {
    use elaris_ui::{Env, Runtime};

    for favourite_count in 0..=9 {
        let mut candidate = AppState::new(Some("one.example"));
        let mut candidate_ids = vec![candidate.browser.active_tab().unwrap().id()];
        for index in 1..9 {
            candidate_ids.push(
                candidate
                    .browser
                    .open_tab(&format!("tab-{index}.example"))
                    .unwrap(),
            );
        }
        for (index, id) in candidate_ids
            .iter()
            .take(favourite_count)
            .copied()
            .enumerate()
        {
            candidate
                .browser
                .move_tab_to(id, TabSection::Favourite, index)
                .unwrap();
        }
        let mut runtime = Runtime::new(
            candidate,
            crate::ui::view,
            (960.0, 640.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);

        let elements = runtime.elements();
        if favourite_count == 0 {
            assert!(
                !elements
                    .iter()
                    .any(|element| element.key.as_deref() == Some("favourites-grid"))
            );
            continue;
        }
        let grid = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("favourites-grid"))
            .expect("the favourites grid is visible")
            .rect;
        let tiles: Vec<_> = candidate_ids
            .iter()
            .take(favourite_count)
            .map(|id| {
                elements
                    .iter()
                    .find(|element| {
                        element.key.as_deref() == Some(&format!("favourite-{}", id.raw()))
                    })
                    .expect("each favourite has a tile")
                    .rect
            })
            .collect();

        for (row_index, row) in tiles.chunks(4).enumerate() {
            let row_count = row.len();
            let gap = if row_count > 1 {
                row[1][0] - row[0][0] - row[0][2]
            } else {
                0.0
            };
            let expected_width = (grid[2] - gap * (row_count - 1) as f32) / row_count as f32;
            assert!((row[0][0] - grid[0]).abs() < 0.1);
            assert!(
                (row[0][1]
                    - (grid[1]
                        + row_index as f32 * (48.0 + if row_count > 1 { gap } else { 8.0 })))
                .abs()
                    < 0.1
            );
            for (column, tile) in row.iter().enumerate() {
                assert!((tile[2] - expected_width).abs() < 0.1);
                assert_eq!(tile[3], 48.0);
                if column > 0 {
                    assert!((tile[0] - row[column - 1][0] - expected_width - gap).abs() < 0.1);
                }
            }
            let last = row.last().unwrap();
            assert!((last[0] + last[2] - (grid[0] + grid[2])).abs() < 0.1);
        }
    }

    // The same count reflows against the narrower sidebar's actual content width.
    let mut narrow = AppState::new(Some("one.example"));
    narrow.sidebar.width = 220.0;
    let mut narrow_ids = vec![narrow.browser.active_tab().unwrap().id()];
    for index in 1..4 {
        narrow_ids.push(
            narrow
                .browser
                .open_tab(&format!("narrow-{index}.example"))
                .unwrap(),
        );
    }
    for (index, id) in narrow_ids.iter().copied().enumerate() {
        narrow
            .browser
            .move_tab_to(id, TabSection::Favourite, index)
            .unwrap();
    }
    let mut runtime = Runtime::new(
        narrow,
        crate::ui::view,
        (960.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let elements = runtime.elements();
    let grid = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("favourites-grid"))
        .unwrap()
        .rect;
    let tile = elements
        .iter()
        .find(|element| {
            element.key.as_deref() == Some(&format!("favourite-{}", narrow_ids[0].raw()))
        })
        .unwrap()
        .rect;
    let next = elements
        .iter()
        .find(|element| {
            element.key.as_deref() == Some(&format!("favourite-{}", narrow_ids[1].raw()))
        })
        .unwrap()
        .rect;
    let gap = next[0] - tile[0] - tile[2];
    assert!((tile[2] - (grid[2] - 3.0 * gap) / 4.0).abs() < 0.1);
}

#[test]
fn adding_a_favourite_animates_existing_tile_and_favicon_during_preview() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("one.example"));
    let favourite = state.browser.active_tab().unwrap().id();
    let regular = state.browser.open_tab("two.example").unwrap();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);

    let element = |runtime: &Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap()
    };
    let favourite_tile = format!("favourite-{}", favourite.raw());
    let initial_tile = element(&runtime, &favourite_tile);
    let initial_icon = element(&runtime, &format!("favourite-icon-{}", favourite.raw()));
    let regular_row = element(&runtime, &format!("tab-{}", regular.raw()));
    let grid = element(&runtime, "favourites-grid").rect;
    let pointer = [
        regular_row.rect[0] + 24.0,
        regular_row.rect[1] + regular_row.rect[3] / 2.0,
    ];
    runtime.pointer_move(pointer[0], pointer[1]);
    runtime.pointer_down(pointer[0], pointer[1]);
    runtime.frame(0.0);

    let destination = [grid[0] + grid[2] * 0.75, grid[1] + grid[3] / 2.0];
    runtime.pointer_move(destination[0], destination[1]);
    runtime.frame(1.0 / 60.0);

    assert!(runtime.state.tab_drag.is_dragging());
    assert_eq!(
        runtime.state.browser.tab(regular).unwrap().section(),
        TabSection::Regular
    );
    let preview = element(&runtime, &favourite_tile);
    let preview_icon = element(&runtime, &format!("favourite-icon-{}", favourite.raw()));
    assert!(preview.target[2] < initial_tile.rect[2] * 0.75);
    assert!(
        preview.rect[2] < initial_tile.rect[2] && preview.rect[2] > preview.target[2],
        "the existing tile eases to its new width during the drag: {:?} -> {:?}",
        preview.rect,
        preview.target
    );
    assert!(
        preview_icon.target[0] < initial_icon.rect[0]
            && preview_icon.rect[0] < initial_icon.rect[0]
            && preview_icon.rect[0] > preview_icon.target[0],
        "the favicon follows the tile's live horizontal layout motion: {:?} -> {:?}",
        preview_icon.rect,
        preview_icon.target
    );
    assert_eq!(
        runtime.state.browser.active_tab().map(Tab::id),
        Some(favourite),
        "dragging a background tab must not activate it"
    );
}

#[test]
fn favourite_morph_keeps_the_dragged_favicon_moving_inside_the_tile() {
    use elaris_ui::{Env, Runtime};

    let state = AppState::new(Some("one.example"));
    let tab = state.browser.active_tab().unwrap().id();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    let rect = |runtime: &Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let row = rect(&runtime, &format!("tab-{}", tab.raw()));
    let scroll = rect(&runtime, "tabs-scroll");
    let (x, y) = (row[0] + 24.0, row[1] + row[3] / 2.0);
    let destination_y = scroll[1] - 20.0;
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x, destination_y);
    runtime.frame(1.0 / 60.0);
    assert!(runtime.state.tab_drag.is_dragging());

    let tracking_point = [x + 40.0, destination_y + 4.0];
    runtime.pointer_move(tracking_point[0], tracking_point[1]);
    runtime.frame(1.0 / 60.0);
    let live_visual = rect(&runtime, "tab-drag-visual");
    assert!((live_visual[0] - (tracking_point[0] - 24.0)).abs() < 0.1);
    assert!((live_visual[1] - (tracking_point[1] - 17.0)).abs() < 0.1);

    runtime.pointer_up(tracking_point[0], tracking_point[1]);
    for _ in 0..5 {
        runtime.frame(1.0 / 60.0);
    }
    assert_eq!(
        runtime.state.browser.tab(tab).map(Tab::section),
        Some(TabSection::Favourite)
    );

    let visual = rect(&runtime, "tab-drag-visual");
    let icon = rect(&runtime, "drag-tab-icon");
    assert!(
        icon[0] + icon[2] / 2.0 > visual[0] + visual[2] / 3.0,
        "the favicon moves toward the tile center during the morph: icon {icon:?}, visual {visual:?}"
    );

    for step in [0.007, 0.014, 0.005, 0.022].into_iter().cycle().take(80) {
        runtime.frame(step);
    }
    assert!(runtime.state.tab_drag.visual().is_none());
    assert!(element_rect(&runtime, &format!("favourite-{}", tab.raw())).is_some());
}

#[test]
fn favourite_morph_reverses_and_removes_the_overlay_under_both_motion_preferences() {
    use elaris_ui::{Env, Runtime};

    for reduced in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        state.set_reduce_motion(reduced);
        let tab = state.browser.active_tab().unwrap().id();
        let mut runtime =
            Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
        runtime.frame(0.0);
        runtime
            .update(|state, tx| state.move_tab_to_section_animated(tab, TabSection::Favourite, tx));
        runtime.frame(0.011);
        runtime.frame(0.007);
        runtime
            .update(|state, tx| state.move_tab_to_section_animated(tab, TabSection::Regular, tx));
        for dt in [0.004, 0.019, 0.006, 0.012].into_iter().cycle().take(90) {
            runtime.frame(dt);
        }
        assert_eq!(
            runtime.state.browser.tab(tab).unwrap().section(),
            TabSection::Regular
        );
        assert!(runtime.state.tab_drag.visual().is_none());
        assert!(element_rect(&runtime, &format!("tab-{}", tab.raw())).is_some());
        assert!(element_rect(&runtime, "tab-drag-visual").is_none());
    }
}

/// A window on a Work space holding a Default tab above a Work one, with Default's own space
/// beside it unless `homeless`.
fn foreign_tab_window(homeless: bool) -> (elaris_ui::Runtime<AppState>, TabId) {
    let mut state = AppState::new(Some("elaris://newtab"));
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let personal = state.browser.active_space();
    state.browser.focus_space(office);
    let tab = state
        .browser
        .open_tab_as("mail.example", elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    state.browser.open_tab_as("work.example", work).unwrap();
    if homeless {
        state.browser.set_space_profile(personal, work);
    }
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    (runtime, tab)
}

#[test]
fn dropping_a_tab_on_favourites_shown_elsewhere_leaves_no_card_behind() {
    for homeless in [false, true] {
        let (mut runtime, tab) = foreign_tab_window(homeless);
        let space = runtime.state.browser.active_space();
        let row = element_rect(&runtime, &format!("tab-{}", tab.raw())).unwrap();
        let scroll = element_rect(&runtime, "tabs-scroll").unwrap();
        let (x, y) = (row[0] + 24.0, row[1] + row[3] / 2.0);
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.frame(0.0);
        runtime.pointer_move(x, scroll[1] - 20.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.tab_drag.is_dragging());
        runtime.pointer_up(x, scroll[1] - 20.0);
        for _ in 0..60 {
            runtime.frame(1.0 / 60.0);
        }
        assert!(runtime.state.tab_drag.visual().is_none());

        let state = &runtime.state;
        let section = if homeless {
            TabSection::Regular
        } else {
            TabSection::Favourite
        };
        assert_eq!(state.browser.tab(tab).unwrap().section(), section);
        assert_eq!(state.browser.active_space(), space);
        assert_eq!(state.toasts.shown.len(), 1);
        assert_eq!(state.toasts.shown[0].toast.action.is_some(), !homeless);
    }
}

#[test]
fn a_tab_favourites_cannot_take_says_why() {
    let (mut runtime, tab) = foreign_tab_window(true);
    runtime.update(|state, tx| state.move_tab_to_section_animated(tab, TabSection::Favourite, tx));
    let state = &runtime.state;
    assert_eq!(
        state.browser.tab(tab).unwrap().section(),
        TabSection::Regular
    );
    assert!(state.tab_drag.visual().is_none());
    assert_eq!(
        state.toasts.shown[0].toast.message,
        "Favourites need a space with this tab's profile"
    );
}

#[test]
fn showing_a_favourite_that_has_since_closed_changes_nothing() {
    let (mut runtime, tab) = foreign_tab_window(false);
    let space = runtime.state.browser.active_space();
    runtime.update(|state, tx| state.move_tab_to_section_animated(tab, TabSection::Favourite, tx));
    let toast = runtime.state.toasts.shown[0].id;
    runtime.update(|state, tx| {
        state.browser.close_tab(tab);
        crate::toast::Toasts::run_action(state, toast, tx);
    });
    assert_eq!(runtime.state.browser.active_space(), space);
}
