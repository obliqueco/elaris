// SPDX-License-Identifier: GPL-3.0-only

use super::state::Gesture;
use super::*;
use crate::browser::Browser;
use crate::browser::folders::{Line, LineKind};
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::theme;

fn tabs(count: usize) -> Vec<Tab> {
    (0..count)
        .map(|index| Tab::new(TabId::from_raw(index as u64 + 1), "about:blank".into()))
        .collect()
}

fn begin(state: &mut TabDragState, tabs: &[Tab], index: usize) {
    state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 300.0]);
    for (row, tab) in tabs.iter().enumerate() {
        state.record_tab_rect(
            TabSection::Regular,
            tab.id(),
            [0.0, 100.0 + row as f32 * 38.0, 220.0, 34.0],
        );
    }
    state.set_viewport([0.0, 100.0, 220.0, 300.0]);
    let y = 100.0 + index as f32 * 38.0 + 17.0;
    state.press(
        tabs[index].id(),
        tabs,
        [20.0, y],
        [10.0, 17.0],
        [200.0, 34.0],
    );
}

#[test]
fn scrolled_drop_targets_count_unmounted_tabs_before_the_visible_rows() {
    for count in [1_000, 2_000] {
        let tabs = tabs(count);
        let mut state = TabDragState::default();
        let section = TabSection::Regular;
        state.set_viewport([0.0, 100.0, 220.0, 300.0]);
        state.set_section_rect(section, [0.0, 100.0, 220.0, count as f32 * 38.0]);
        for (row, tab) in tabs[count - 6..].iter().enumerate() {
            state.record_tab_rect(
                section,
                tab.id(),
                [0.0, 100.0 + row as f32 * 38.0, 220.0, 34.0],
            );
        }
        let target = state.incoming_target(&tabs, [40.0, 210.0]).unwrap();
        assert_eq!(target.section, section);
        assert_eq!(target.index, count - 3);
        assert_eq!(target.slot, Some(count - 3));
    }
}

#[test]
fn a_click_does_not_start_a_preview() {
    let tabs = tabs(3);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 1);
    assert_eq!(state.move_to(&tabs, [24.0, 159.0]), MoveResult::NoChange);
    assert!(!state.is_dragging());
    assert_eq!(state.end(&tabs, false), (false, None));
}

#[test]
fn crossing_the_threshold_starts_the_drag_without_changing_browser_order() {
    let tabs = tabs(3);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 1);
    assert_eq!(state.move_to(&tabs, [20.0, 159.0]), MoveResult::NoChange);
    assert!(!state.is_dragging());
    assert_ne!(state.move_to(&tabs, [20.0, 159.1]), MoveResult::Cancelled);
    assert!(state.is_dragging());
    assert_eq!(
        state.preview_items(&tabs, TabSection::Regular),
        vec![
            PreviewItem::Tab(tabs[0].id()),
            PreviewItem::DropSlot(tabs[1].id(), true),
            PreviewItem::Tab(tabs[2].id()),
        ]
    );
}

#[test]
fn dragging_either_group_member_moves_both_as_one_slot() {
    let tabs = tabs(4);
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 220.0]);
    for (index, tab) in tabs.iter().enumerate() {
        let row = match index {
            0 => 0,
            1 | 2 => 1,
            _ => 2,
        };
        state.record_tab_rect(
            TabSection::Regular,
            tab.id(),
            [0.0, 100.0 + row as f32 * 38.0, 220.0, 34.0],
        );
    }
    state.press_members(
        tabs[2].id(),
        vec![tabs[1].id(), tabs[2].id()],
        &tabs,
        [20.0, 155.0],
        [10.0, 17.0],
        [420.0, 34.0],
    );
    assert_eq!(
        state.move_to(&tabs, [20.0, 240.0]),
        MoveResult::PreviewChanged
    );
    assert_eq!(
        state.preview_items(&tabs, TabSection::Regular),
        vec![
            PreviewItem::Tab(tabs[0].id()),
            PreviewItem::Tab(tabs[3].id()),
            PreviewItem::DropSlot(tabs[2].id(), true),
        ]
    );
    let (_, drop) = state.end(&tabs, false);
    assert_eq!(drop.unwrap().tabs, [tabs[1].id(), tabs[2].id()]);
}

#[test]
fn a_single_tab_can_move_to_another_section() {
    let tabs = tabs(1);
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 100.0]);
    state.set_section_rect(TabSection::Favourite, [0.0, 20.0, 220.0, 70.0]);
    state.set_favourite_grid([0.0, 35.0, 220.0, 40.0]);
    state.record_tab_rect(TabSection::Regular, tabs[0].id(), [0.0, 100.0, 220.0, 34.0]);
    state.press(
        tabs[0].id(),
        &tabs,
        [20.0, 117.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    assert_eq!(
        state.move_to(&tabs, [20.0, 60.0]),
        MoveResult::PreviewChanged
    );
    assert_eq!(
        state.preview_items(&tabs, TabSection::Regular),
        vec![PreviewItem::SourceSlot(tabs[0].id())]
    );
    assert_eq!(
        state.preview_items(&tabs, TabSection::Favourite),
        vec![PreviewItem::DropSlot(tabs[0].id(), false)]
    );
}

#[test]
fn crossing_sections_previews_a_new_slot_without_changing_browser_order() {
    let tabs = tabs(3);
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [0.0, 130.0, 220.0, 220.0]);
    state.set_section_rect(TabSection::Favourite, [0.0, 20.0, 220.0, 80.0]);
    state.set_favourite_grid([0.0, 35.0, 220.0, 40.0]);
    for (index, tab) in tabs.iter().enumerate() {
        state.record_tab_rect(
            TabSection::Regular,
            tab.id(),
            [0.0, 130.0 + index as f32 * 38.0, 220.0, 34.0],
        );
    }
    state.press(
        tabs[1].id(),
        &tabs,
        [20.0, 147.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    state.move_to(&tabs, [20.0, 60.0]);
    assert_eq!(
        state.preview_items(&tabs, TabSection::Regular),
        vec![
            PreviewItem::Tab(tabs[0].id()),
            PreviewItem::SourceSlot(tabs[1].id()),
            PreviewItem::Tab(tabs[2].id())
        ]
    );
    assert_eq!(
        state.preview_items(&tabs, TabSection::Favourite),
        vec![PreviewItem::DropSlot(tabs[1].id(), false)]
    );
    assert_eq!(
        tabs.iter().map(Tab::id).collect::<Vec<_>>(),
        [TabId::from_raw(1), TabId::from_raw(2), TabId::from_raw(3),]
    );
}

#[test]
fn a_drag_over_the_page_does_not_scroll_the_list() {
    let tabs = tabs(4);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 0);
    state.scroll.set([100.0, 400.0]);
    for y in [105.0, 395.0] {
        state.move_to(&tabs, [320.0, y]);
        assert_eq!(state.scroll_target(1.0), None, "at {y}");
    }
    // Just below the list, still in its column.
    state.move_to(&tabs, [20.0, 420.0]);
    assert!(state.scroll_target(1.0).is_some_and(|y| y > 100.0));
}

#[test]
fn a_drag_over_or_above_the_favourites_does_not_scroll_the_list() {
    let tabs = tabs(4);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 0);
    state.set_section_rect(TabSection::Favourite, [0.0, 20.0, 220.0, 70.0]);
    state.set_favourite_grid([0.0, 35.0, 220.0, 40.0]);
    state.scroll.set([100.0, 400.0]);
    for y in [60.0, 5.0] {
        state.move_to(&tabs, [20.0, y]);
        assert!(state.is_dragging());
        assert_eq!(state.scroll_target(1.0), None, "at {y}");
    }
    // The gap between them and the list.
    state.move_to(&tabs, [20.0, 95.0]);
    assert!(state.scroll_target(1.0).is_some_and(|y| y < 100.0));
}

#[test]
fn a_drag_over_the_first_favourites_preview_does_not_scroll_the_list() {
    let tabs = tabs(4);
    let mut state = TabDragState::default();
    state.set_empty_favourites_anchor([0.0, 100.0, 220.0, 300.0]);
    begin(&mut state, &tabs, 0);
    state.scroll.set([100.0, 400.0]);
    state.move_to(&tabs, [20.0, 80.0]);
    assert_eq!(state.scroll_target(1.0), None);
    // The preview takes the list's old top and pushes the list down.
    state.set_section_rect(TabSection::Favourite, [0.0, 100.0, 220.0, 48.0]);
    state.set_viewport([0.0, 164.0, 220.0, 236.0]);
    state.move_to(&tabs, [20.0, 124.0]);
    assert_eq!(state.scroll_target(1.0), None);
}

#[test]
fn cancellation_or_a_changed_tab_order_cannot_commit_a_drop() {
    let mut tabs = tabs(3);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 1);
    state.move_to(&tabs, [20.0, 195.0]);
    assert_eq!(state.end(&tabs, true), (true, None));
    assert!(!state.is_dragging());
    assert!(
        state.visual().is_some(),
        "cancel settles back to the source"
    );

    state.cancel();
    begin(&mut state, &tabs, 1);
    state.move_to(&tabs, [20.0, 195.0]);
    tabs.remove(1);
    assert_eq!(state.move_to(&tabs, [20.0, 160.0]), MoveResult::Cancelled);
    assert_eq!(state.end(&tabs, false), (false, None));
}

#[test]
fn favourite_rows_wrap_at_four_and_fill_the_last_row() {
    let expected = [
        vec![],
        std::iter::once(0..1).collect(),
        std::iter::once(0..2).collect(),
        std::iter::once(0..3).collect(),
        std::iter::once(0..4).collect(),
        vec![0..4, 4..5],
        vec![0..4, 4..6],
        vec![0..4, 4..7],
        vec![0..4, 4..8],
        vec![0..4, 4..8, 8..9],
    ];
    for (count, ranges) in expected.iter().enumerate() {
        assert_eq!(favourite_row_ranges(count, 4), *ranges, "count {count}");
    }
}

#[test]
fn favourite_tile_widths_distribute_available_space_without_overflow() {
    for content_width in [40.0, 96.0, 196.0, 360.0] {
        for count in 1..=4 {
            let tile_width = favourite_tile_width(content_width, count);
            let row_width = tile_width * count as f32 + theme::FAVOURITE_GAP * (count - 1) as f32;
            assert!(row_width <= content_width + f32::EPSILON);
            if content_width
                >= theme::FAVOURITE_TILE_MIN_WIDTH * count as f32
                    + theme::FAVOURITE_GAP * (count - 1) as f32
            {
                assert!((row_width - content_width).abs() < f32::EPSILON);
            }
        }
    }
    assert_eq!(favourite_columns(200.0), 4);
    assert_eq!(favourite_columns(180.0), 3);
    assert_eq!(favourite_tile_width(24.0, 1), 24.0);
}

#[test]
fn favourite_destination_rect_uses_partial_row_width_and_index() {
    let tabs = tabs(5);
    let mut state = TabDragState::default();
    state.set_favourite_grid([10.0, 20.0, 200.0, 96.0]);
    let existing: Vec<_> = tabs
        .into_iter()
        .enumerate()
        .map(|(index, mut tab)| {
            if index < 4 {
                tab.set_section(TabSection::Favourite);
            }
            tab
        })
        .collect();
    let target = state.target_rect(
        &existing,
        &[existing[4].id()].into(),
        TabDropTarget {
            section: TabSection::Favourite,
            index: 4,
            folder: None,
            slot: None,
        },
    );
    assert_eq!(target, [10.0, 76.0, 200.0, 48.0]);
}

#[test]
fn favourite_insertion_uses_responsive_grid_slots_across_rows() {
    let mut tabs = tabs(6);
    for tab in &mut tabs[..5] {
        tab.set_section(TabSection::Favourite);
    }
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Favourite, [10.0, 20.0, 200.0, 104.0]);
    state.set_favourite_grid([10.0, 20.0, 200.0, 104.0]);
    for (index, tab) in tabs[..5].iter().enumerate() {
        let row = index / 4;
        let col = index % 4;
        let width = if row == 0 { 44.0 } else { 200.0 };
        let x = if row == 0 {
            10.0 + col as f32 * 52.0
        } else {
            10.0
        };
        let y = 20.0 + row as f32 * 56.0;
        state.record_tab_rect(TabSection::Favourite, tab.id(), [x, y, width, 48.0]);
    }
    let source = tabs[5].id();
    state.press(source, &tabs, [100.0, 160.0], [10.0, 17.0], [200.0, 34.0]);
    state.move_to(&tabs, [60.0, 100.0]);
    assert_eq!(
        state.gesture.as_ref().and_then(|gesture| match gesture {
            Gesture::Dragging(dragging) => dragging.target,
            Gesture::Pressed(_) => None,
        }),
        Some(TabDropTarget {
            section: TabSection::Favourite,
            index: 4,
            folder: None,
            slot: None,
        })
    );
}

#[test]
fn menu_transition_uses_the_committed_destination_layout() {
    let tab = tabs(1).remove(0);
    let mut state = TabDragState::default();
    state.transition(
        tab.id(),
        TabSection::Regular,
        TabSection::Favourite,
        [12.0, 180.0, 200.0, 34.0],
    );

    let initial = state.visual().unwrap();
    assert_eq!(initial.to, [12.0, 180.0]);
    assert_eq!(initial.to_size, [200.0, 34.0]);

    assert!(state.record_tab_rect(TabSection::Favourite, tab.id(), [16.0, 196.0, 184.0, 48.0],));
    let moving = state.visual().unwrap();
    assert_eq!(moving.section, TabSection::Favourite);
    assert_eq!(moving.to, [16.0, 196.0]);
    assert_eq!(moving.to_size, [184.0, 48.0]);
}

#[test]
fn cross_section_drop_waits_for_the_destination_after_layout_reflow() {
    let tabs = tabs(1);
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [12.0, 120.0, 196.0, 100.0]);
    state.set_section_rect(TabSection::Favourite, [12.0, 64.0, 196.0, 48.0]);
    state.set_favourite_grid([12.0, 64.0, 196.0, 48.0]);
    state.record_tab_rect(
        TabSection::Regular,
        tabs[0].id(),
        [12.0, 120.0, 196.0, 34.0],
    );
    state.press(
        tabs[0].id(),
        &tabs,
        [32.0, 137.0],
        [12.0, 17.0],
        [196.0, 34.0],
    );
    state.move_to(&tabs, [32.0, 92.0]);
    state.record_placeholder(TabSection::Favourite, [12.0, 64.0, 196.0, 48.0]);

    let (dragged, drop) = state.end(&tabs, false);
    assert!(dragged);
    assert_eq!(drop.unwrap().target.section, TabSection::Favourite);
    let waiting = state.visual().unwrap();
    assert_eq!(waiting.section, TabSection::Regular);
    assert_eq!(waiting.to, [20.0, 75.0]);

    assert!(state.record_tab_rect(
        TabSection::Favourite,
        tabs[0].id(),
        [12.0, 120.0, 196.0, 48.0],
    ));
    let settled = state.visual().unwrap();
    assert_eq!(settled.section, TabSection::Favourite);
    assert_eq!(settled.to, [12.0, 120.0]);
}

#[test]
fn empty_favourite_anchor_matches_the_grid_position_after_it_appears() {
    let tabs = tabs(1);
    let mut state = TabDragState::default();
    state.set_empty_favourites_anchor([12.0, 150.0, 196.0, 300.0]);
    assert_eq!(state.favourite_grid, Some([12.0, 150.0, 196.0, 0.0]));
    let target = state.target_rect(
        &tabs,
        &[tabs[0].id()].into(),
        TabDropTarget {
            section: TabSection::Favourite,
            index: 0,
            folder: None,
            slot: None,
        },
    );
    assert_eq!(target, [12.0, 150.0, 196.0, 48.0]);
}

#[test]
fn empty_favourite_preview_remains_valid_when_the_grid_becomes_visible() {
    let tabs = tabs(1);
    let mut state = TabDragState::default();
    state.set_empty_favourites_anchor([12.0, 150.0, 196.0, 300.0]);
    state.set_section_rect(TabSection::Regular, [12.0, 150.0, 196.0, 100.0]);
    state.record_tab_rect(
        TabSection::Regular,
        tabs[0].id(),
        [12.0, 150.0, 196.0, 34.0],
    );
    state.press(
        tabs[0].id(),
        &tabs,
        [30.0, 167.0],
        [10.0, 17.0],
        [196.0, 34.0],
    );
    assert_eq!(
        state.move_to(&tabs, [30.0, 130.0]),
        MoveResult::PreviewChanged
    );
    assert!(state.empty_favourite_area.is_some());

    state.set_section_rect(TabSection::Favourite, [12.0, 150.0, 196.0, 48.0]);
    assert_eq!(state.refresh_target(&tabs), MoveResult::NoChange);
    assert_eq!(
        state.gesture.as_ref().and_then(|gesture| match gesture {
            Gesture::Dragging(dragging) => dragging.target,
            Gesture::Pressed(_) => None,
        }),
        Some(TabDropTarget {
            section: TabSection::Favourite,
            index: 0,
            folder: None,
            slot: None,
        })
    );
}

#[test]
fn incoming_preview_uses_destination_order_and_clears_without_changing_tabs() {
    let tabs = tabs(3);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 0);
    state.cancel();
    let incoming = TabId::from_raw(50);
    let target = state.incoming_target(&tabs, [35.0, 141.0]).unwrap();
    assert_eq!(
        target,
        TabDropTarget {
            section: TabSection::Regular,
            index: 1,
            folder: None,
            slot: Some(1),
        }
    );
    assert!(state.set_incoming(Some((incoming, target))));
    assert_eq!(
        state.preview_items(&tabs, TabSection::Regular),
        [
            PreviewItem::Tab(tabs[0].id()),
            PreviewItem::DropSlot(incoming, false),
            PreviewItem::Tab(tabs[1].id()),
            PreviewItem::Tab(tabs[2].id()),
        ]
    );
    assert!(state.set_incoming(None));
    assert_eq!(state.preview_items(&tabs, TabSection::Regular).len(), 3);
    assert!(state.incoming_target(&tabs, [35.0, 410.0]).is_none());
}

#[test]
fn incoming_tab_can_preview_an_empty_favourites_region() {
    let tabs = tabs(1);
    let mut state = TabDragState::default();
    state.set_empty_favourites_anchor([0.0, 180.0, 220.0, 300.0]);
    let target = state.incoming_target(&tabs, [35.0, 170.0]).unwrap();
    assert_eq!(
        target,
        TabDropTarget {
            section: TabSection::Favourite,
            index: 0,
            folder: None,
            slot: None,
        }
    );
}

#[test]
fn outgoing_drag_keeps_source_gap_closed_until_handoff_resolves() {
    let tabs = tabs(3);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 1);
    state.move_to(&tabs, [320.0, 155.0]);
    state.set_outside(true);
    let remaining = [
        PreviewItem::Tab(tabs[0].id()),
        PreviewItem::Tab(tabs[2].id()),
    ];
    assert_eq!(state.preview_items(&tabs, TabSection::Regular), remaining);

    state.end(&tabs, true);
    assert_eq!(state.preview_items(&tabs, TabSection::Regular), remaining);
    state.set_outside(false);
    assert_eq!(state.preview_items(&tabs, TabSection::Regular).len(), 3);
    assert!(state.visual().unwrap().settling);
}

#[test]
fn incoming_drop_settles_from_pointer_into_laid_out_favourite_tile() {
    let mut tabs = tabs(1);
    tabs[0].set_section(TabSection::Favourite);
    let id = tabs[0].id();
    let mut state = TabDragState::default();
    let target = TabDropTarget {
        section: TabSection::Favourite,
        index: 0,
        folder: None,
        slot: None,
    };
    state.record_placeholder(target.section, [10.0, 80.0, 220.0, 58.0]);
    state.settle_incoming(
        DragVisual {
            horizontal: false,
            tab: id,
            section: TabSection::Regular,
            to: [80.0, 125.0],
            to_size: [240.0, 34.0],
            settling: false,
            tile: false,
        },
        target,
        vec![id],
    );

    assert!(state.is_incoming_settle(id));
    assert_eq!(state.visual().unwrap().to, [80.0, 125.0]);
    assert!(state.is_hidden(id));
    assert!(state.record_tab_rect(target.section, id, [12.0, 88.0, 218.0, 56.0]));
    let visual = state.visual().unwrap();
    assert!(visual.settling);
    assert_eq!(visual.section, TabSection::Favourite);
    assert_eq!(visual.to, [12.0, 88.0]);
    assert_eq!(visual.to_size, [218.0, 56.0]);
}

#[test]
fn blank_space_below_new_tab_accepts_a_tab_in_an_empty_window() {
    let mut state = TabDragState::default();
    state.set_viewport([10.0, 100.0, 220.0, 340.0]);
    state.set_section_rect(TabSection::Regular, [10.0, 100.0, 220.0, 34.0]);
    assert_eq!(
        state.incoming_target(&[], [70.0, 210.0]),
        Some(TabDropTarget {
            section: TabSection::Regular,
            index: 0,
            folder: None,
            slot: Some(0),
        })
    );
    assert!(state.incoming_target(&[], [245.0, 210.0]).is_none());
}

#[test]
fn favourite_settle_rejects_stale_landings_and_cancels_when_the_tab_closes() {
    let mut browser = Browser::default();
    let id = browser.open_tab("a.example").unwrap();
    let mut state = TabDragState::default();
    state.transition(
        id,
        TabSection::Regular,
        TabSection::Favourite,
        [10.0, 140.0, 200.0, 34.0],
    );
    assert!(state.record_tab_rect(TabSection::Favourite, id, [10.0, 80.0, 100.0, 58.0]));
    let old_visual = state.visual().unwrap();
    assert!(state.record_tab_rect(TabSection::Favourite, id, [20.0, 80.0, 120.0, 58.0]));
    assert!(!state.finish_settle(old_visual));
    assert_eq!(state.visual().unwrap().to_size, [120.0, 58.0]);
    assert!(!state.cancel_missing_settle(&browser));
    browser.close_tab(id);
    assert!(state.cancel_missing_settle(&browser));
    assert!(state.visual().is_none());
}

#[test]
fn a_split_settle_cancels_when_the_split_breaks_up_before_it_lands() {
    let mut browser = Browser::default();
    browser.set_split_view_limit(3);
    let [a, b, c] =
        ["a.example", "b.example", "c.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    browser.place_split(c, 2);
    let mut state = TabDragState::default();
    state.settle_incoming(
        DragVisual {
            horizontal: false,
            tab: a,
            section: TabSection::Regular,
            to: [10.0, 140.0],
            to_size: [200.0, 34.0],
            settling: false,
            tile: false,
        },
        TabDropTarget {
            section: TabSection::Favourite,
            index: 0,
            folder: None,
            slot: None,
        },
        vec![a, b, c],
    );
    assert!(!state.cancel_missing_settle(&browser));

    // A config reload lowers the limit before the favourite tiles lay out: c leaves the split.
    browser.set_split_view_limit(2);
    assert!(state.cancel_missing_settle(&browser));
    assert!(state.visual().is_none());
}

#[test]
fn a_split_pair_dropped_into_favourites_lands_on_one_tile() {
    let tabs = tabs(2);
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [12.0, 120.0, 196.0, 100.0]);
    state.set_section_rect(TabSection::Favourite, [12.0, 64.0, 196.0, 48.0]);
    state.set_favourite_grid([12.0, 64.0, 196.0, 48.0]);
    for tab in &tabs {
        state.record_tab_rect(TabSection::Regular, tab.id(), [12.0, 120.0, 196.0, 34.0]);
    }
    state.press_members(
        tabs[1].id(),
        vec![tabs[0].id(), tabs[1].id()],
        &tabs,
        [32.0, 137.0],
        [12.0, 17.0],
        [196.0, 34.0],
    );
    state.move_to(&tabs, [32.0, 92.0]);
    state.record_placeholder(TabSection::Favourite, [12.0, 64.0, 196.0, 48.0]);

    let (_, drop) = state.end(&tabs, false);
    let drop = drop.unwrap();
    assert_eq!(drop.target.section, TabSection::Favourite);
    assert_eq!(drop.tabs, [tabs[0].id(), tabs[1].id()]);
    // The split lands as one tile, so both tabs wait for the card.
    assert!(state.is_hidden(tabs[0].id()));
    assert!(state.is_hidden(tabs[1].id()));

    assert!(!state.record_tab_rect(
        TabSection::Favourite,
        tabs[1].id(),
        [140.0, 70.0, 26.0, 26.0],
    ));
    assert!(state.record_group_rect(
        TabSection::Favourite,
        &[tabs[0].id(), tabs[1].id()],
        [110.0, 64.0, 98.0, 48.0],
    ));
    let settled = state.visual().unwrap();
    assert_eq!(settled.section, TabSection::Favourite);
    assert_eq!(settled.to, [110.0, 64.0]);
}

#[test]
fn an_incoming_drop_lands_in_regular_where_the_last_pinned_tab_was() {
    let mut tabs = tabs(2);
    tabs[0].set_section(TabSection::Pinned);
    let mut state = TabDragState::default();
    state.set_viewport([0.0, 0.0, 220.0, 400.0]);
    state.set_section_rect(TabSection::Pinned, [0.0, 0.0, 220.0, 40.0]);
    state.set_section_rect(TabSection::Regular, [0.0, 40.0, 220.0, 360.0]);

    state.forget_empty_pinned(&tabs);
    let point = [20.0, 20.0];
    assert_eq!(
        state.incoming_target(&tabs, point).unwrap().section,
        TabSection::Pinned
    );

    // The pinned tab closes and the regular rows move up without the list changing size.
    tabs.remove(0);
    state.set_section_rect(TabSection::Regular, [0.0, 0.0, 220.0, 400.0]);
    state.forget_empty_pinned(&tabs);
    assert_eq!(
        state.incoming_target(&tabs, point).unwrap().section,
        TabSection::Regular
    );
}

#[test]
fn replacing_a_folder_between_polls_forgets_the_old_header() {
    let mut app = crate::app::AppState::new(Some("https://example.org"));
    let section = TabSection::Regular;
    let old = app
        .browser
        .create_empty_folder(section, None, "Old")
        .unwrap();
    app.tab_drag
        .record_folder_rect(old, [0.0, 0.0, 220.0, 34.0]);
    app.tab_drag.sync_membership(&app.browser);
    assert!(app.browser.delete_empty_folder(old));
    let new = app
        .browser
        .create_empty_folder(section, None, "New")
        .unwrap();
    app.tab_drag
        .record_folder_rect(new, [0.0, 0.0, 220.0, 34.0]);
    app.tab_drag.sync_membership(&app.browser);
    assert!(!app.tab_drag.folder_rects.contains_key(&old));
    assert!(app.tab_drag.folder_rects.contains_key(&new));
}

#[test]
fn sparse_row_geometry_forgets_closed_tabs_before_the_cache_fills() {
    let mut tabs = tabs(120);
    let mut state = TabDragState::default();
    let first = tabs[0].id();
    let second = tabs[1].id();
    state.record_tab_rect(TabSection::Regular, first, [0.0, 0.0, 220.0, 34.0]);
    state.record_tab_rect(TabSection::Regular, second, [0.0, 38.0, 220.0, 34.0]);
    state.record_group_rect(
        TabSection::Regular,
        &[first, second],
        [0.0, 0.0, 220.0, 34.0],
    );
    tabs.remove(0);
    state.forget_closed(&tabs, &[]);
    assert!(state.tab_rect(first).is_none());
    assert!(state.group_rect(first).is_none());
    assert!(state.tab_rect(second).is_some());
}

#[test]
fn a_list_shorter_than_its_scroll_edges_scrolls_to_the_nearer_one() {
    let mut state = TabDragState::default();
    state.scroll_live().set([50.0, 200.0]);
    state.set_viewport([0.0, 100.0, 220.0, 40.0]);
    let mut held_at = |y| state.edge_scroll_target(0.0, [110.0, y]);
    assert!(held_at(105.0).unwrap() < 50.0);
    assert_eq!(held_at(120.0), None);
    assert!(held_at(135.0).unwrap() > 50.0);
}

/// Six regular rows: tab 0, folder F's header, F's tabs 1 and 2, then tabs 3 and 4. Rows the
/// folder hides are left out and the rows below move up.
fn folder_list(hidden: bool) -> (Vec<Tab>, FolderId, TabDragState) {
    let mut tabs = tabs(5);
    let folder = FolderId::next();
    tabs[1].set_folder(Some(folder));
    tabs[2].set_folder(Some(folder));
    let mut state = TabDragState::default();
    state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 300.0]);
    state.set_viewport([0.0, 100.0, 220.0, 300.0]);
    let row = |at: usize| [0.0, 100.0 + at as f32 * 38.0, 220.0, 34.0];
    state.record_folder_rect(folder, row(1));
    let mut at = 0;
    for (index, tab) in tabs.iter().enumerate() {
        if index == 1 {
            at += 1;
        }
        if hidden && tab.folder().is_some() {
            continue;
        }
        state.record_tab_rect(TabSection::Regular, tab.id(), row(at));
        at += 1;
    }
    let header = |folder| (LineKind::Header(folder), None, 0, false);
    let tab = |index: usize, parent: Option<FolderId>| {
        (
            LineKind::Tab(tabs[index].id()),
            parent,
            usize::from(parent.is_some()),
            hidden && parent.is_some(),
        )
    };
    state.set_outline(
        TabSection::Regular,
        outline(&[
            tab(0, None),
            header(folder),
            tab(1, Some(folder)),
            tab(2, Some(folder)),
            tab(3, None),
            tab(4, None),
        ]),
    );
    (tabs, folder, state)
}

fn outline(lines: &[(LineKind, Option<FolderId>, usize, bool)]) -> Vec<Line> {
    lines
        .iter()
        .map(|&(kind, parent, depth, hidden)| Line {
            kind,
            parent,
            depth,
            hidden,
        })
        .collect()
}

/// Drags the last tab to `y` and releases it there.
fn drop_last_at(tabs: &[Tab], state: &mut TabDragState, from_y: f32, y: f32) -> super::types::Drop {
    state.press(
        tabs[4].id(),
        tabs,
        [20.0, from_y],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    state.move_to(tabs, [20.0, y]);
    state.end(tabs, false).1.expect("the drag drops")
}

#[test]
fn the_middle_of_a_folder_header_adds_to_an_open_folders_top_and_a_shut_ones_end() {
    let (tabs, folder, mut state) = folder_list(false);
    let drop = drop_last_at(&tabs, &mut state, 307.0, 155.0);
    assert_eq!((drop.target.index, drop.target.folder), (1, Some(folder)));
    let (tabs, folder, mut state) = folder_list(true);
    let drop = drop_last_at(&tabs, &mut state, 307.0, 155.0);
    assert_eq!((drop.target.index, drop.target.folder), (3, Some(folder)));
}

#[test]
fn the_edge_above_a_folder_header_lands_outside_it() {
    let (tabs, _, mut state) = folder_list(false);
    let drop = drop_last_at(&tabs, &mut state, 307.0, 140.0);
    assert_eq!((drop.target.index, drop.target.folder), (1, None));
}

#[test]
fn the_gap_between_folder_tabs_lands_inside() {
    let (tabs, folder, mut state) = folder_list(false);
    let drop = drop_last_at(&tabs, &mut state, 307.0, 212.0);
    assert_eq!((drop.target.index, drop.target.folder), (2, Some(folder)));
}

#[test]
fn a_collapsed_folders_hidden_tabs_count_toward_the_drop_index() {
    let (tabs, _, mut state) = folder_list(true);
    // Tab 4 is the fourth visible row. The lower edge of the header lands after the folder.
    let drop = drop_last_at(&tabs, &mut state, 231.0, 170.0);
    assert_eq!((drop.target.index, drop.target.folder), (3, None));
}

#[test]
fn a_dragged_folder_nests_between_another_folders_tabs() {
    let (mut tabs, folder, mut state) = folder_list(false);
    let other = FolderId::next();
    tabs[3].set_folder(Some(other));
    tabs[4].set_folder(Some(other));
    // Header O takes row 4, so tabs 3 and 4 move down a row.
    state.record_folder_rect(other, [0.0, 100.0 + 4.0 * 38.0, 220.0, 34.0]);
    for (index, row) in [(3, 5.0), (4, 6.0)] {
        state.record_tab_rect(
            TabSection::Regular,
            tabs[index].id(),
            [0.0, 100.0 + row * 38.0, 220.0, 34.0],
        );
    }
    let line =
        |kind, parent: Option<FolderId>| (kind, parent, usize::from(parent.is_some()), false);
    let id = |index: usize| LineKind::Tab(tabs[index].id());
    state.set_outline(
        TabSection::Regular,
        outline(&[
            line(id(0), None),
            line(LineKind::Header(folder), None),
            line(id(1), Some(folder)),
            line(id(2), Some(folder)),
            line(LineKind::Header(other), None),
            line(id(3), Some(other)),
            line(id(4), Some(other)),
        ]),
    );
    state.press_folder(
        folder,
        TabSection::Regular,
        vec![tabs[1].id(), tabs[2].id()],
        &tabs,
        [20.0, 155.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    // The pointer crosses the middle of O's header and stops between O's tabs.
    state.move_to(&tabs, [20.0, 269.0]);
    assert_eq!(state.drop_header(), Some(other));
    let section = TabSection::Regular;
    let rows = state.preview_rows(section, &state.outline(section, &tabs));
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row.kind, RowKind::Item(PreviewItem::DropSlot(..))))
    );
    assert!(state.move_to(&tabs, [20.0, 326.0]) != MoveResult::Cancelled);
    assert_eq!(state.drop_header(), None);
    let rows = state.preview_rows(section, &state.outline(section, &tabs));
    assert!(
        rows.iter()
            .any(|row| matches!(row.kind, RowKind::Item(PreviewItem::DropSlot(..))))
    );
    assert_eq!(state.dragged_folder(), Some(folder));
    let drop = state.end(&tabs, false).1.expect("the folder drops");
    assert_eq!(drop.folder, Some(folder));
    assert_eq!(drop.tabs, [tabs[1].id(), tabs[2].id()]);
    // Between O's tabs, the folder nests in O after its first tab.
    assert_eq!(
        (drop.target.index, drop.target.folder, drop.target.slot),
        (2, Some(other), Some(1))
    );
}

#[test]
fn a_folder_dragged_over_the_favourites_still_scrolls_the_list() {
    let (tabs, folder, mut state) = folder_list(false);
    state.set_section_rect(TabSection::Favourite, [0.0, 20.0, 220.0, 70.0]);
    state.scroll.set([100.0, 400.0]);
    state.press_folder(
        folder,
        TabSection::Regular,
        vec![tabs[1].id(), tabs[2].id()],
        &tabs,
        [20.0, 155.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    state.move_to(&tabs, [20.0, 60.0]);
    assert_eq!(state.dragged_folder(), Some(folder));
    assert!(state.scroll_target(1.0).is_some_and(|y| y < 100.0));
}

#[test]
fn the_folder_a_drag_would_drop_into_is_known_until_it_drops() {
    let (tabs, folder, mut state) = folder_list(true);
    state.press(
        tabs[4].id(),
        &tabs,
        [20.0, 231.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    state.move_to(&tabs, [20.0, 180.0]);
    assert_eq!(state.drop_folder(), None);
    state.move_to(&tabs, [20.0, 155.0]);
    assert_eq!(state.drop_folder(), Some(folder));
    state.end(&tabs, false);
    assert_eq!(state.drop_folder(), None);
}

#[test]
fn only_the_inside_zone_highlights_the_header() {
    let (tabs, folder, mut state) = folder_list(false);
    state.press(
        tabs[4].id(),
        &tabs,
        [20.0, 307.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    for (y, expected) in [
        (144.0, None),
        (145.0, Some(folder)),
        (170.0, Some(folder)),
        (212.0, None),
    ] {
        state.move_to(&tabs, [20.0, y]);
        assert_eq!(state.drop_header(), expected, "at {y}");
    }
    assert_eq!(state.drop_folder(), Some(folder));
}

#[test]
fn a_drop_under_the_rows_lands_last_only_inside_the_sidebar() {
    // Blank list, the sidebar's foot, past the sidebar, and the page beside each.
    for (point, lands) in [
        ([20.0, 300.0], true),
        ([20.0, 440.0], true),
        ([20.0, 500.0], false),
        ([320.0, 300.0], false),
        ([320.0, 440.0], false),
    ] {
        let tabs = tabs(3);
        let mut state = TabDragState::default();
        begin(&mut state, &tabs, 0);
        state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 110.0]);
        state.set_sidebar_rect([0.0, 0.0, 220.0, 480.0]);
        state.move_to(&tabs, point);
        let drop = state.end(&tabs, false).1;
        assert_eq!(
            drop.map(|drop| (drop.target.section, drop.target.index)),
            lands.then_some((TabSection::Regular, 2)),
            "at {point:?}"
        );
        // A tab from another window lands after all three.
        let incoming = state.incoming_target(&tabs, point);
        assert_eq!(
            incoming.map(|target| (target.section, target.index)),
            lands.then_some((TabSection::Regular, 3)),
            "incoming at {point:?}"
        );
    }
}

#[test]
fn a_drag_under_the_list_skips_rows_scrolled_out_behind_the_foot() {
    let tabs = tabs(20);
    let mut state = TabDragState::default();
    begin(&mut state, &tabs, 0);
    state.set_section_rect(TabSection::Regular, [0.0, 100.0, 220.0, 756.0]);
    state.set_sidebar_rect([0.0, 0.0, 220.0, 480.0]);
    state.move_to(&tabs, [20.0, 440.0]);
    // The list ends at 400, just past the eighth row's middle.
    let drop = state.end(&tabs, false).1.expect("the tab drops");
    assert_eq!(drop.target.index, 7);
}

#[test]
fn a_pinned_tab_drops_into_an_empty_regular_list() {
    let mut tabs = tabs(1);
    tabs[0].set_section(TabSection::Pinned);
    let mut state = TabDragState::default();
    state.set_viewport([0.0, 100.0, 220.0, 300.0]);
    state.set_section_rect(TabSection::Pinned, [0.0, 100.0, 220.0, 34.0]);
    state.set_section_rect(TabSection::Regular, [0.0, 143.0, 220.0, 0.0]);
    state.record_tab_rect(TabSection::Pinned, tabs[0].id(), [0.0, 100.0, 220.0, 34.0]);
    state.press(
        tabs[0].id(),
        &tabs,
        [20.0, 117.0],
        [10.0, 17.0],
        [200.0, 34.0],
    );
    state.move_to(&tabs, [20.0, 250.0]);
    let drop = state.end(&tabs, false).1.expect("the tab drops");
    assert_eq!(
        (drop.target.section, drop.target.index),
        (TabSection::Regular, 0)
    );
}

#[test]
fn rows_scrolled_out_above_the_list_take_no_drops() {
    let tabs = tabs(20);
    // Over a pinned row and a regular row, both above the list's top at 100.
    for point in [[20.0, 70.0], [20.0, 95.0]] {
        let mut state = TabDragState::default();
        begin(&mut state, &tabs, 0);
        state.set_section_rect(TabSection::Pinned, [0.0, 50.0, 220.0, 34.0]);
        state.set_section_rect(TabSection::Regular, [0.0, 90.0, 220.0, 756.0]);
        assert_eq!(state.incoming_target(&tabs, point), None, "at {point:?}");
        state.move_to(&tabs, point);
        assert!(state.is_dragging());
        assert!(state.end(&tabs, false).1.is_none(), "at {point:?}");
    }
}
