// SPDX-License-Identifier: GPL-3.0-only

//! Drop geometry: where a pointer lands in the tab lists and which insertion slot that means.

use std::collections::HashSet;

use crate::browser::folders::{LineKind, MAX_FOLDER_DEPTH};
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::theme;

use super::TARGET_HYSTERESIS;
use super::geometry::{
    contains, favourite_columns, favourite_slot_rect, rect_before_pointer, section_index,
    tile_before_pointer,
};
use super::outline;
use super::state::TabDragState;
use super::types::TabDropTarget;

/// What a drop may join.
#[derive(Clone, Copy)]
pub(super) struct Placement {
    /// Only places at the root, as for a tab from another window.
    pub(super) top_level: bool,
    /// The folder dragged whole, which stays within the depth limit.
    pub(super) folder: Option<FolderId>,
    /// How many rows or tiles it fills.
    pub(super) rows: usize,
}

/// Where a drop lands: the tab index, the folder, and the exact entry slot when the list knows it.
pub(super) type Landing = (usize, Option<FolderId>, Option<usize>);

impl TabDragState {
    pub(crate) fn incoming_target(&self, tabs: &[Tab], point: [f32; 2]) -> Option<TabDropTarget> {
        let point = self.list_point(point);
        let section = self.drop_section(point)?;
        // A tab from another window lands outside every folder.
        let (index, folder, slot) = self.insertion_target(
            tabs,
            &HashSet::new(),
            section,
            point,
            self.incoming.map(|(_, target)| target),
            Placement {
                top_level: true,
                folder: None,
                rows: 1,
            },
        );
        Some(TabDropTarget {
            section,
            index,
            folder,
            slot,
        })
    }

    pub(crate) fn target_rect(
        &self,
        tabs: &[Tab],
        dragged: &HashSet<TabId>,
        target: TabDropTarget,
    ) -> [f32; 4] {
        if target.section == TabSection::Favourite
            && let Some(grid) = self.favourite_grid
        {
            let columns = favourite_columns(grid[2]);
            let starts = self.favourite_starts(tabs, dragged);
            let slot = starts
                .iter()
                .position(|start| *start >= target.index)
                .unwrap_or(starts.len());
            return favourite_slot_rect(grid, slot, starts.len() + 1, columns);
        }
        let items = tabs.iter().filter(|tab| tab.section() == target.section);
        let count = items.clone().count();
        if target.index < count {
            if let Some(tab) = items.clone().nth(target.index)
                && let Some(rect) = self.tab_rects.get(&tab.id())
            {
                return *rect;
            }
        } else if let Some(tab) = items.clone().next_back()
            && let Some(rect) = self.tab_rects.get(&tab.id())
        {
            if self.horizontal {
                return [
                    rect[0] + rect[2] + theme::TAB_GAP,
                    rect[1],
                    rect[2],
                    rect[3],
                ];
            }
            return [
                rect[0],
                rect[1] + rect[3] + theme::TAB_GAP,
                rect[2],
                rect[3],
            ];
        }
        let section = self.section_rects[section_index(target.section)].unwrap_or([0.0; 4]);
        if self.horizontal {
            let width = if target.section == TabSection::Regular {
                theme::HORIZONTAL_TAB_MIN
            } else {
                theme::HORIZONTAL_COMPACT_TAB
            };
            return [section[0], section[1], width, theme::HORIZONTAL_TAB_HEIGHT];
        }
        [
            section[0],
            section[1] + section[3] - theme::ROW_HEIGHT,
            section[2],
            theme::ROW_HEIGHT,
        ]
    }

    pub(super) fn section_at(&self, point: [f32; 2]) -> Option<TabSection> {
        // The strip's row, from the tabs' left edge: room past the last tab still ends the regular
        // tabs, so dropping there appends.
        if self.horizontal
            && !self.viewport.is_some_and(|[x, y, _, height]| {
                point[0] >= x && point[1] >= y && point[1] <= y + height
            })
        {
            return None;
        }
        if self
            .empty_favourite_area
            .is_some_and(|area| contains(area, point) && point[1] < area[1] + area[3])
        {
            return Some(TabSection::Favourite);
        }
        TabSection::ORDER
            .into_iter()
            .find(|section| {
                self.section_rects[section_index(*section)]
                    .is_some_and(|rect| contains(rect, point))
            })
            .or_else(|| {
                (self.horizontal
                    && self.section_rects[section_index(TabSection::Regular)]
                        .is_some_and(|rect| point[0] >= rect[0]))
                .then_some(TabSection::Regular)
            })
    }

    /// The section a drop at `point` lands in. Rows scrolled out of the list take none.
    pub(super) fn drop_section(&self, point: [f32; 2]) -> Option<TabSection> {
        if self.horizontal {
            return self.section_at(point);
        }
        let in_list = self.viewport.is_none_or(|list| contains(list, point));
        match self.section_at(point) {
            Some(TabSection::Favourite) => Some(TabSection::Favourite),
            Some(TabSection::Pinned) if in_list => Some(TabSection::Pinned),
            _ => self.blank_below_rows(point),
        }
    }

    /// Regular tabs, for a point in the list at or under where their rows start.
    fn blank_below_rows(&self, point: [f32; 2]) -> Option<TabSection> {
        let rows = self.section_rects[section_index(TabSection::Regular)]?;
        // Before the list has laid out, the rows stand in for it.
        let list = self.viewport.unwrap_or(rows);
        (contains(list, point) && point[1] >= rows[1]).then_some(TabSection::Regular)
    }

    /// A point under the list, within the sidebar, counts as the list's bottom edge, so a drop
    /// there never picks a row scrolled out behind the sidebar's foot.
    pub(super) fn list_point(&self, point: [f32; 2]) -> [f32; 2] {
        let (Some([x, y, width, height]), Some(end)) = (self.viewport, self.sidebar_end) else {
            return point;
        };
        if (x..=x + width).contains(&point[0]) && point[1] > y + height && point[1] <= end {
            [point[0], y + height]
        } else {
            point
        }
    }

    pub(super) fn insertion_target(
        &self,
        tabs: &[Tab],
        dragged: &HashSet<TabId>,
        section: TabSection,
        pointer: [f32; 2],
        previous: Option<TabDropTarget>,
        placement: Placement,
    ) -> Landing {
        let previous = previous.filter(|target| target.section == section);
        if section == TabSection::Favourite
            && let Some(grid) = self.favourite_grid
        {
            let index = self.favourite_insertion_index(
                tabs,
                dragged,
                pointer,
                previous,
                grid,
                placement.rows,
            );
            return (index, None, None);
        }
        if self.horizontal && section == TabSection::Favourite {
            let others = tabs
                .iter()
                .filter(|tab| tab.section() == section && !dragged.contains(&tab.id()))
                .collect::<Vec<_>>();
            return (self.strip_index(&others, pointer, previous), None, None);
        }
        self.list_target(tabs, section, dragged, pointer, previous, placement)
    }

    fn strip_index(
        &self,
        others: &[&Tab],
        pointer: [f32; 2],
        previous: Option<TabDropTarget>,
    ) -> usize {
        let mut index = 0;
        for tab in others {
            let Some(rect) = self.tab_rects.get(&tab.id()) else {
                continue;
            };
            let hysteresis = match previous {
                Some(target) if index >= target.index => TARGET_HYSTERESIS,
                Some(_) => -TARGET_HYSTERESIS,
                None => 0.0,
            };
            if pointer[0] > rect[0] + rect[2] / 2.0 + hysteresis {
                index += 1;
            } else {
                break;
            }
        }
        index
    }

    /// The drop in a sidebar list, read from the section's folder outline without the dragged
    /// rows. The middle of a header drops into that folder: at the top when it shows rows inside,
    /// else at the end. A gap lands in the deepest folder holding the rows on both sides, where a
    /// header above counts as inside its folder, so the gap under an open header leads into it
    /// and the gap under a folder's last row leads out. Rows hidden in collapsed folders take no
    /// drops but count. The strip's regular tabs run sideways, so there it reads every rect and
    /// the pointer with their axes swapped.
    fn list_target(
        &self,
        tabs: &[Tab],
        section: TabSection,
        dragged: &HashSet<TabId>,
        pointer: [f32; 2],
        previous: Option<TabDropTarget>,
        placement: Placement,
    ) -> Landing {
        let full = self.outline(section, tabs);
        let lines = outline::prune(&full, dragged, placement.folder);
        // A folder from the other section counts the levels it spans there.
        let height = placement.folder.map_or(0, |folder| {
            [TabSection::Pinned, TabSection::Regular]
                .into_iter()
                .map(|from| self.outline(from, tabs))
                .find(|lines| outline::header(lines, folder).is_some())
                .map_or(1, |lines| outline::height(&lines, folder))
        });
        let fits = |container: Option<FolderId>| {
            outline::inner_depth(&lines, container) + height <= MAX_FOLDER_DEPTH
        };
        let pointer = if self.horizontal {
            [pointer[1], pointer[0]]
        } else {
            pointer
        };
        let along = |[x, y, w, h]: [f32; 4]| {
            if self.horizontal {
                [y, x, h, w]
            } else {
                [x, y, w, h]
            }
        };
        let landing = |container: Option<FolderId>, slot: usize| {
            let at = outline::position(&lines, container, slot);
            (outline::tabs_before(&lines, at), container, Some(slot))
        };
        let mut above = None;
        // Whether the pointer is in the same grid row as the tile before it.
        let mut beside = false;
        let mut below = None;
        let mut tab_count = 0;
        for (at, line) in lines.iter().enumerate() {
            let before = tab_count;
            tab_count += usize::from(matches!(line.kind, LineKind::Tab(_)));
            if line.hidden {
                continue;
            }
            let rect = match line.kind {
                LineKind::Header(folder) => self.folder_rects.get(&folder),
                LineKind::Tab(tab) => self.tab_rects.get(&tab),
            };
            let Some(rect) = rect else { continue };
            let moving_down = previous.is_some_and(|target| before >= target.index);
            let moving_up = previous.is_some_and(|target| before < target.index);
            let rect = &along(*rect);
            if let LineKind::Header(folder) = line.kind
                && !placement.top_level
                && contains(*rect, pointer)
                && line.depth + 1 + height <= MAX_FOLDER_DEPTH
                && pointer[1] >= rect[1] + rect[3] * 0.2
            {
                // The lower edge of a closed or empty folder drops past its entire subtree,
                // even if a tab is peeking out.
                if pointer[1] > rect[1] + rect[3] * 0.8
                    && (self.collapsed.contains(&folder) || !outline::shows_inside(&lines, folder))
                {
                    let parent = line.parent;
                    return landing(parent, outline::slot_after(&lines, parent, at));
                }
                // An open folder takes it at the top, where the slot shows right under the
                // header; one that shows nothing inside takes it at the end.
                let slot = if outline::shows_inside(&lines, folder) {
                    0
                } else {
                    outline::entries(&lines, Some(folder)).len()
                };
                return landing(Some(folder), slot);
            }
            let tile = section == TabSection::Pinned
                && matches!(line.kind, LineKind::Tab(tab) if self.pinned_tile(tab));
            let before = if tile {
                tile_before_pointer(*rect, pointer, moving_down, moving_up)
            } else {
                rect_before_pointer(*rect, pointer, moving_down, moving_up)
            };
            if before {
                above = Some(at);
                beside = tile && pointer[1] <= rect[1] + rect[3];
            } else {
                below = Some(at);
                break;
            }
        }
        let Some(above) = above else {
            return landing(None, 0);
        };
        let below = below.map_or_else(Vec::new, |at| outline::chain(&lines, at, false));
        let mut container = if placement.top_level {
            None
        } else if beside {
            // The rest of a tile's row belongs to its folder, even past the folder's last tab.
            lines[above].parent
        } else {
            outline::chain(&lines, above, true)
                .into_iter()
                .find(|folder| below.contains(folder))
        };
        let mut slot = outline::slot_after(&lines, container, above);
        // A folder too deep to fit goes up to the level where it does, just past its parent.
        while !fits(container) {
            let Some(folder) = container else { break };
            let parent = outline::header(&lines, folder).and_then(|at| lines[at].parent);
            slot = outline::header(&lines, folder)
                .map_or(0, |at| outline::slot_after(&lines, parent, at));
            container = parent;
        }
        landing(container, slot)
    }

    /// Where each favourite tile starts among the favourite tabs, leaving out `dragged`. A split
    /// the grid joins is one tile, placed where its first tab is.
    fn favourite_starts(&self, tabs: &[Tab], dragged: &HashSet<TabId>) -> Vec<usize> {
        let mut joined = Vec::new();
        let mut starts = Vec::new();
        for (index, tab) in tabs
            .iter()
            .filter(|tab| tab.section() == TabSection::Favourite && !dragged.contains(&tab.id()))
            .enumerate()
        {
            match self
                .favourite_splits
                .iter()
                .find(|split| split.contains(&tab.id()))
            {
                Some(split) if joined.contains(&split[0]) => {}
                Some(split) => {
                    joined.push(split[0]);
                    starts.push(index);
                }
                None => starts.push(index),
            }
        }
        starts
    }

    fn favourite_insertion_index(
        &self,
        tabs: &[Tab],
        dragged: &HashSet<TabId>,
        pointer: [f32; 2],
        previous: Option<TabDropTarget>,
        grid: [f32; 4],
        tiles: usize,
    ) -> usize {
        let starts = self.favourite_starts(tabs, dragged);
        let tab_count = tabs
            .iter()
            .filter(|tab| tab.section() == TabSection::Favourite && !dragged.contains(&tab.id()))
            .count();
        let index = |slot: usize| starts.get(slot).copied().unwrap_or(tab_count);
        let existing_count = starts.len();
        let final_count = existing_count + tiles;
        let columns = favourite_columns(grid[2]);
        let center = |slot: usize| {
            let rect = favourite_slot_rect(grid, slot, final_count, columns);
            [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]
        };
        let distance = |slot: usize| {
            let [x, y] = center(slot);
            (pointer[0] - x).hypot(pointer[1] - y)
        };
        let closest = (0..=existing_count)
            .min_by(|left, right| distance(*left).total_cmp(&distance(*right)))
            .unwrap_or(0);

        if let Some(previous) = previous.filter(|target| target.section == TabSection::Favourite)
            && let Some(previous) = (0..=existing_count).find(|slot| index(*slot) == previous.index)
            && distance(previous) <= distance(closest) + 2.0 * TARGET_HYSTERESIS
        {
            return index(previous);
        }
        index(closest)
    }
}
