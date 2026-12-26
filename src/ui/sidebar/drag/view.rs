// SPDX-License-Identifier: GPL-3.0-only

//! Per-frame view helpers: the displayed order of each section and the floating drag visual.

use std::borrow::Cow;

use crate::browser::folders::{Line, LineKind};
use crate::tab::{Tab, TabId, TabSection};

use super::outline;
use super::state::{Dragging, Gesture, Pressed, TabDragState};
use super::types::{DragVisual, PreviewItem, PreviewRow, RowKind, TabDropTarget};

/// The slot row for `item` where `target` lands in `lines`, and the position it goes in: at its
/// exact slot, or before the tab its index names.
fn slot_row(lines: &[Line], target: TabDropTarget, item: PreviewItem) -> (usize, PreviewRow) {
    let (at, depth) = match target.slot {
        Some(slot) => (
            outline::position(lines, target.folder, slot),
            outline::inner_depth(lines, target.folder),
        ),
        None => {
            let at = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| matches!(line.kind, LineKind::Tab(_)))
                .nth(target.index)
                .map_or(lines.len(), |(at, _)| at);
            (at, lines.get(at).map_or(0, |line| line.depth))
        }
    };
    let row = PreviewRow {
        kind: RowKind::Item(item),
        depth,
        hidden: false,
    };
    (at, row)
}

impl TabDragState {
    /// The drag and the slot the list opens for a whole selection, whose rows then leave their
    /// old places. Without a slot they all stay where they are.
    pub(super) fn gathered(&self) -> Option<(&Dragging, TabDropTarget)> {
        match &self.gesture {
            Some(Gesture::Dragging(drag))
                if drag.valid && !self.outside && !drag.pressed.rows.is_empty() =>
            {
                Some((drag, drag.shown?))
            }
            _ => None,
        }
    }

    /// Whether the held tile keeps a slot of its own, apart from the one it would drop into.
    fn keeps_tile(&self, pressed: &Pressed, target: TabDropTarget) -> bool {
        target.section == TabSection::Pinned
            && pressed.folder.is_none()
            && self.pinned_tile(pressed.tab)
            && target.folder != pressed.source.folder
    }

    /// Whether the held row's own element takes the slot, or leaves `source` for one elsewhere.
    fn held_in_slot(&self, pressed: &Pressed, target: TabDropTarget) -> bool {
        pressed.source.section == target.section && !self.keeps_tile(pressed, target)
    }

    /// The slots of a dragged selection, one for each row or tile it fills.
    fn selection_slots(&self, pressed: &Pressed, target: TabDropTarget) -> Vec<PreviewItem> {
        pressed
            .rows
            .iter()
            .map(|row| {
                if row.contains(&pressed.tab) {
                    PreviewItem::DropSlot(pressed.tab, self.held_in_slot(pressed, target))
                } else {
                    PreviewItem::PeerSlot(row[0])
                }
            })
            .collect()
    }

    /// The held tab of a selection whose slot opens somewhere its element can't follow, while it
    /// stays mounted in `section` for the press but takes no room there.
    pub(crate) fn gathered_away(&self, section: TabSection) -> Option<TabId> {
        let (drag, target) = self.gathered()?;
        (drag.pressed.source.section == section && !self.held_in_slot(&drag.pressed, target))
            .then_some(drag.pressed.tab)
    }

    /// The held tab whose card has left `section`, which keeps only a slot without room for it.
    pub(crate) fn outgoing_tab(&self, section: TabSection) -> Option<TabId> {
        if let Some(tab) = self.gathered_away(section) {
            return Some(tab);
        }
        let Some(Gesture::Dragging(drag)) = &self.gesture else {
            return None;
        };
        (self.outside && drag.pressed.source.section == section).then_some(drag.pressed.tab)
    }

    /// The displayed order for a sidebar section, with distinct source and destination slots.
    pub(crate) fn preview_items(&self, tabs: &[Tab], section: TabSection) -> Vec<PreviewItem> {
        let mut items: Vec<_> = tabs[section.range(tabs, Tab::section)]
            .iter()
            .map(|tab| PreviewItem::Tab(tab.id()))
            .collect();
        let Some(Gesture::Dragging(dragging)) = &self.gesture else {
            if self.outside
                && let Some(settling) = &self.settling
            {
                items.retain(|item| *item != PreviewItem::Tab(settling.tab));
            }
            if let Some((id, target)) = self
                .incoming
                .filter(|(_, target)| target.section == section)
            {
                items.insert(
                    target.index.min(items.len()),
                    PreviewItem::DropSlot(id, false),
                );
            }
            return items;
        };
        if let Some((drag, target)) = self.gathered() {
            items.retain(
                |item| !matches!(item, PreviewItem::Tab(id) if drag.pressed.moving.contains(id)),
            );
            if target.section == section {
                let at = target.index.min(items.len());
                items.splice(at..at, self.selection_slots(&drag.pressed, target));
            }
            return items;
        }
        if dragging.pressed.source.section == section {
            items.retain(|item| {
                !matches!(item, PreviewItem::Tab(id) if dragging.pressed.members.contains(id))
            });
        }
        if self.outside {
            return items;
        }
        let target = dragging.target.filter(|_| dragging.valid);
        if dragging.pressed.source.section == section {
            let moving_within_section = target.is_some_and(|target| target.section == section);
            let slot = if moving_within_section {
                target.expect("checked target").index
            } else {
                dragging.pressed.source.index
            };
            let item = if moving_within_section {
                PreviewItem::DropSlot(dragging.pressed.tab, true)
            } else {
                PreviewItem::SourceSlot(dragging.pressed.tab)
            };
            items.insert(slot.min(items.len()), item);
        } else if let Some(target) = target.filter(|target| target.section == section) {
            items.insert(
                target.index.min(items.len()),
                PreviewItem::DropSlot(dragging.pressed.tab, false),
            );
        }
        items
    }

    /// The displayed rows of a pinned or regular list: `lines`, its folder outline, without what
    /// is dragged, plus distinct source and destination slots.
    pub(crate) fn preview_rows(&self, section: TabSection, lines: &[Line]) -> Vec<PreviewRow> {
        let mut lines = Cow::Borrowed(lines);
        let gathered = self.gathered();
        if let Some((drag, _)) = gathered {
            lines = Cow::Owned(outline::prune(&lines, &drag.pressed.moving, None));
        }
        let slot = match &self.gesture {
            _ if gathered.is_some() => None,
            Some(Gesture::Dragging(dragging)) => {
                let pressed = &dragging.pressed;
                let target = dragging
                    .shown
                    .filter(|target| dragging.valid && target.section == section);
                let keep_tile =
                    !self.outside && target.is_some_and(|target| self.keeps_tile(pressed, target));
                let move_slot = pressed.source.section == section && !keep_tile;
                if move_slot {
                    let held = pressed.members.iter().copied().collect();
                    lines = Cow::Owned(outline::prune(&lines, &held, pressed.folder));
                }
                match target {
                    _ if self.outside => None,
                    // Keep the held row in place while the header alone marks the drop.
                    Some(target) if dragging.header.is_some() => {
                        move_slot.then_some((target, PreviewItem::SourceSlot(pressed.tab)))
                    }
                    Some(target) => Some((target, PreviewItem::DropSlot(pressed.tab, move_slot))),
                    None if move_slot => {
                        Some((pressed.source, PreviewItem::SourceSlot(pressed.tab)))
                    }
                    None => None,
                }
            }
            None | Some(Gesture::Pressed(_)) => {
                if self.outside
                    && let Some(settling) = &self.settling
                {
                    lines
                        .to_mut()
                        .retain(|line| line.kind != LineKind::Tab(settling.tab));
                }
                self.incoming
                    .filter(|(_, target)| target.section == section)
                    .map(|(id, target)| (target, PreviewItem::DropSlot(id, false)))
            }
        };
        let mut rows: Vec<PreviewRow> = lines
            .iter()
            .map(|line| PreviewRow {
                kind: match line.kind {
                    LineKind::Header(folder) => RowKind::Header(folder),
                    LineKind::Tab(tab) => RowKind::Item(PreviewItem::Tab(tab)),
                },
                depth: line.depth,
                hidden: line.hidden,
            })
            .collect();
        if let Some((target, item)) = slot {
            let (at, row) = slot_row(&lines, target, item);
            rows.insert(at, row);
        }
        if let Some((drag, target)) = gathered.filter(|(_, target)| target.section == section) {
            for item in self
                .selection_slots(&drag.pressed, target)
                .into_iter()
                .rev()
            {
                let (at, row) = slot_row(&lines, target, item);
                rows.insert(at, row);
            }
        }
        if let Some(id) = self.outgoing_tab(section) {
            rows.push(PreviewRow {
                kind: RowKind::Item(PreviewItem::SourceSlot(id)),
                depth: 0,
                hidden: false,
            });
        }
        rows
    }

    /// The tab card the native overlay draws past the window edge. A folder or selection drag has
    /// none: its inline preview stays, since it can't move to another window.
    #[cfg(target_os = "macos")]
    pub(crate) fn dragged_card(&self) -> Option<(DragVisual, [f32; 2])> {
        let Some(Gesture::Dragging(drag)) = &self.gesture else {
            return None;
        };
        if drag.pressed.folder.is_some() || !drag.pressed.selection.is_empty() {
            return None;
        }
        Some((self.visual()?, drag.pressed.grab))
    }

    pub(crate) fn visual(&self) -> Option<DragVisual> {
        let tile = |section: TabSection, members: &[TabId]| {
            section == TabSection::Favourite
                || section == TabSection::Pinned
                    && matches!(members, [tab] if self.pinned_tile(*tab))
        };
        match &self.gesture {
            Some(Gesture::Dragging(dragging)) => Some(DragVisual {
                tab: dragging.pressed.tab,
                section: dragging.pressed.source.section,
                horizontal: self.horizontal,
                to: [
                    dragging.pressed.pointer[0] - dragging.pressed.grab[0],
                    dragging.pressed.pointer[1] - dragging.pressed.grab[1],
                ],
                to_size: dragging.pressed.size,
                settling: false,
                tile: dragging.pressed.folder.is_none()
                    && tile(dragging.pressed.source.section, &dragging.pressed.members),
            }),
            _ => self.settling.as_ref().map(|settling| {
                let section = if settling.start_pending {
                    settling.source_section
                } else {
                    settling.target_section
                };
                DragVisual {
                    tab: settling.tab,
                    section,
                    horizontal: self.horizontal,
                    to: if settling.start_pending {
                        settling.from
                    } else {
                        settling.to
                    },
                    to_size: if settling.start_pending {
                        settling.from_size
                    } else {
                        settling.to_size
                    },
                    settling: !settling.start_pending,
                    tile: tile(section, &settling.members),
                }
            }),
        }
    }
}
