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
        "To favourite this tab, create a Space with its container"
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

/// Four favourites, whose favicons are a badge on a colour, one colour, grey and none, then a
/// pinned and a regular tab with a colour.
fn coloured_favourites() -> (elaris_ui::Runtime<AppState>, [TabId; 6]) {
    let icon = |pixel: fn(usize) -> [u8; 4]| {
        crate::engine::TabUpdate::Favicon(Some(elaris::engine_api::Favicon {
            width: 8,
            height: 8,
            rgba: (0..64).flat_map(pixel).collect(),
        }))
    };
    let purple = |_: usize| [92, 88, 240, 255];
    let badge = |at: usize| {
        if at % 8 > 3 && at / 8 > 3 {
            [226, 30, 40, 255]
        } else {
            [92, 88, 240, 255]
        }
    };
    let mut state = AppState::new(Some("badge.example"));
    // The pinned tab is a tile too.
    state.set_pinned_tabs_grid(true);
    let first = state.browser.active_tab().unwrap().id();
    let mut open = |url| state.browser.open_tab(url).unwrap();
    let tabs = [
        first,
        open("purple.example"),
        open("grey.example"),
        open("missing.example"),
        open("pinned.example"),
        open("regular.example"),
    ];
    for (index, section) in [TabSection::Favourite; 4]
        .into_iter()
        .chain([TabSection::Pinned])
        .enumerate()
    {
        let at = if section == TabSection::Pinned {
            0
        } else {
            index
        };
        state.browser.move_tab_to(tabs[index], section, at).unwrap();
    }
    for (tab, icon) in [
        (tabs[0], icon(badge)),
        (tabs[1], icon(purple)),
        (tabs[2], icon(|_| [90, 90, 92, 255])),
        (tabs[4], icon(purple)),
        (tabs[5], icon(purple)),
    ] {
        state.browser.tab_mut(tab).unwrap().update(icon);
    }
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    settle(&mut runtime);
    (runtime, tabs)
}

fn bordered(runtime: &elaris_ui::Runtime<AppState>) -> Vec<String> {
    runtime
        .elements()
        .into_iter()
        .filter_map(|element| element.key.filter(|key| key.contains("favicon-border")))
        .collect()
}

#[test]
fn only_the_favourite_on_screen_takes_a_border_from_its_favicon() {
    let (mut runtime, tabs) = coloured_favourites();
    let [badge, purple, grey, missing, pinned, regular] = tabs;
    for (tab, has_border) in [
        (badge, true),
        (purple, true),
        (grey, true),
        (missing, false),
        (pinned, false),
        (regular, false),
    ] {
        runtime.update(|state, _| state.activate(tab));
        settle(&mut runtime);
        let border = format!("favicon-border-{}", tab.raw());
        let expected: Vec<_> = has_border.then(|| border.clone()).into_iter().collect();
        assert_eq!(bordered(&runtime), expected);
        if has_border {
            let tile = element_rect(&runtime, &format!("favourite-{}", tab.raw()));
            assert_eq!(element_rect(&runtime, &border), tile);
        }
    }

    // Asleep, a favourite keeps its colours. A transparent favicon clears the border.
    runtime.update(|state, _| {
        state.activate(badge);
        state.browser.tab_mut(badge).unwrap().asleep = true;
    });
    settle(&mut runtime);
    assert_eq!(bordered(&runtime).len(), 1);
    runtime.update(|state, _| {
        let tab = state.browser.tab_mut(badge).unwrap();
        tab.update(crate::engine::TabUpdate::Favicon(Some(
            elaris::engine_api::Favicon {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 0],
            },
        )));
    });
    settle(&mut runtime);
    assert!(bordered(&runtime).is_empty());
}

#[test]
fn a_favourite_split_on_screen_takes_the_border_of_its_focused_pane() {
    let (mut runtime, [badge, purple, _, _, _, regular]) = coloured_favourites();
    runtime.update(|state, _| {
        state.activate(badge);
        state.place_split_tab(purple, 1);
    });
    for focused in [badge, purple] {
        runtime.update(|state, _| state.activate(focused));
        settle(&mut runtime);
        let border = format!("favicon-border-{}", focused.raw());
        assert_eq!(bordered(&runtime), [border.as_str()]);
        assert_eq!(
            element_rect(&runtime, &border),
            element_rect(&runtime, &crate::ui::split_tabs::group_key(badge)),
            "it goes round the whole tile"
        );
    }
    runtime.update(|state, _| state.activate(regular));
    settle(&mut runtime);
    assert!(bordered(&runtime).is_empty());
}

#[test]
fn a_dragged_favourite_carries_its_border() {
    let (mut runtime, [badge, purple, ..]) = coloured_favourites();
    for (tab, carried) in [(badge, true), (purple, false)] {
        runtime.update(|state, _| state.activate(badge));
        settle(&mut runtime);
        let [x, y, w, h] = element_rect(&runtime, &format!("favourite-{}", tab.raw())).unwrap();
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.frame(0.0);
        runtime.pointer_move(x + 10.0, y + 4.0);
        runtime.frame(1.0 / 60.0);
        assert!(runtime.state.tab_drag.is_dragging());
        let card = bordered(&runtime).contains(&"drag-favicon-border".to_owned());
        assert_eq!(card, carried, "only the favourite on screen has one");
        runtime.pointer_up(x + 10.0, y + 4.0);
        settle(&mut runtime);
    }
}

#[test]
fn a_favourite_dragged_over_another_window_keeps_its_border() {
    use crate::app::cross_window_drag::DragAppearance;

    let (mut runtime, [badge, purple, ..]) = coloured_favourites();
    runtime.update(|state, _| state.activate(badge));
    settle(&mut runtime);
    let [x, y, w, h] = element_rect(&runtime, &format!("favourite-{}", badge.raw())).unwrap();
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_move(x + 10.0, y + 4.0);
    runtime.frame(1.0 / 60.0);
    let visual = runtime.state.tab_drag.visual().unwrap();
    for (tabs, section, horizontal, has_border) in [
        (&[badge][..], TabSection::Favourite, false, true),
        (&[badge, purple][..], TabSection::Favourite, false, true),
        (&[purple][..], TabSection::Favourite, false, false),
        (&[badge][..], TabSection::Regular, false, false),
        (&[badge][..], TabSection::Favourite, true, false),
    ] {
        let mut visual = visual;
        (visual.section, visual.horizontal) = (section, horizontal);
        let mut other = elaris_ui::Runtime::new(
            (DragAppearance::of(&runtime.state, tabs), visual),
            |(appearance, visual), _| {
                let theme = crate::ui::theme::for_settings(&Default::default(), true);
                crate::ui::floating_drag_preview(appearance, *visual, &theme, true)
            },
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        other.frame(0.0);
        let border = other
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("drag-favicon-border"));
        assert_eq!(border, has_border, "{tabs:?} {section:?} {horizontal}");
    }
}

#[test]
fn a_card_landing_in_another_section_has_no_border_until_its_tile_shows() {
    let (mut runtime, [badge, .., regular]) = coloured_favourites();
    runtime.update(|state, _| state.activate(regular));
    settle(&mut runtime);
    let centre = |runtime: &elaris_ui::Runtime<AppState>, key: &str| {
        let [x, y, w, h] = element_rect(runtime, key).unwrap();
        [x + w / 2.0, y + h / 2.0]
    };
    let from = centre(&runtime, &format!("tab-{}", regular.raw()));
    let to = centre(&runtime, &format!("favourite-{}", badge.raw()));
    runtime.pointer_move(from[0], from[1]);
    runtime.pointer_down(from[0], from[1]);
    runtime.frame(0.0);
    runtime.pointer_move(to[0], to[1]);
    runtime.frame(1.0 / 60.0);
    runtime.pointer_up(to[0], to[1]);
    let mut landing = 0;
    for _ in 0..240 {
        runtime.frame(1.0 / 60.0);
        if runtime.state.tab_drag.has_settle() {
            landing += 1;
            assert!(!bordered(&runtime).contains(&"drag-favicon-border".to_owned()));
        }
    }
    assert!(landing > 1, "the card was seen landing");
    let tab = runtime.state.browser.tab(regular).unwrap();
    assert_eq!(tab.section(), TabSection::Favourite);
    let border = format!("favicon-border-{}", regular.raw());
    assert_eq!(bordered(&runtime), [border]);
}
