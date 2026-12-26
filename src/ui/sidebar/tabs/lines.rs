// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use crate::app::AppState;
use crate::browser::Browser;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::sidebar::drag::{PreviewItem, RowKind, TabDragState};
use crate::ui::split_tabs::{SplitItem, Unit, units};

pub(super) struct Lines {
    pub(super) rows: Vec<Line>,
    pub(super) deepest: usize,
    pub(super) version: u64,
    pub(super) held: Option<usize>,
    tabs: HashMap<TabId, TabLocation>,
    headers: HashMap<FolderId, usize>,
}

struct TabLocation {
    slot: usize,
    row: Option<usize>,
}

pub(super) struct Line {
    pub(super) kind: RowKind,
    pub(super) depth: usize,
    pub(super) split: Option<SplitItem>,
    pub(super) folders: Rc<[(FolderId, usize)]>,
}

impl Line {
    pub(super) fn key(&self, state: &AppState, section: TabSection) -> String {
        if let RowKind::Item(PreviewItem::Tab(id)) = self.kind {
            let id = self.split.as_ref().map_or(id, |split| split.panes[0]);
            return format!("tab-line-{}", id.raw());
        }
        super::sections::line_key(
            state,
            section,
            self.kind,
            state.tab_drag.dragged_folder(),
            "",
        )
    }
}

impl Lines {
    pub(super) fn tab<'a>(&self, browser: &'a Browser, id: TabId) -> Option<&'a Tab> {
        let slot = self.tabs.get(&id)?.slot;
        browser.tabs().get(slot).filter(|tab| tab.id() == id)
    }

    pub(super) fn retain_visible(&self, drag: &mut TabDragState, range: Range<usize>) {
        let keep = range.start.saturating_sub(2)..range.end.saturating_add(2);
        drag.retain_rows(|kind| match kind {
            RowKind::Header(id) => self.headers.get(&id).is_none_or(|row| keep.contains(row)),
            RowKind::Item(PreviewItem::Tab(id)) => self
                .tabs
                .get(&id)
                .is_none_or(|tab| tab.row.is_some_and(|row| keep.contains(&row))),
            _ => true,
        });
    }

    pub(super) fn new(state: &AppState, section: TabSection) -> Self {
        let preview = state
            .tab_drag
            .preview_rows(section, &state.folder_outline(section));
        let shown = state.browser.shown_tabs();
        let mut tabs: HashMap<_, _> = section
            .range(shown, Tab::section)
            .map(|slot| (shown[slot].id(), TabLocation { slot, row: None }))
            .collect();
        let mut headers = HashMap::new();
        let mut group_of = HashMap::new();
        let mut groups = Vec::new();
        if !preview.is_empty() && state.browser.splits().next().is_some() {
            let items: Vec<_> = preview
                .iter()
                .filter_map(|line| match line.kind {
                    RowKind::Item(item) => Some(item),
                    RowKind::Header(_) => None,
                })
                .collect();
            for unit in units(state, section, &items) {
                if let Unit::Split(split) = unit {
                    for pane in &split.panes {
                        group_of.insert(*pane, groups.len());
                    }
                    groups.push(Some(split));
                }
            }
        }
        let mut rows = Vec::with_capacity(preview.len());
        let mut deepest = 0;
        let mut held = None;
        let mut keys = DefaultHasher::new();
        state.tab_drag.box_shows().hash(&mut keys);
        let mut folders: Rc<[(FolderId, usize)]> = Rc::from([]);
        for line in preview.into_iter().filter(|line| !line.hidden) {
            let split = if let RowKind::Item(PreviewItem::Tab(tab)) = line.kind
                && let Some(&index) = group_of.get(&tab)
            {
                let Some(split) = groups[index].take() else {
                    continue;
                };
                Some(split)
            } else {
                None
            };
            let header = match line.kind {
                RowKind::Header(id) => {
                    headers.insert(id, rows.len());
                    Some(id)
                }
                RowKind::Item(PreviewItem::Tab(id)) => {
                    let panes = split
                        .as_ref()
                        .map_or(std::slice::from_ref(&id), |group| group.panes.as_slice());
                    for tab in panes {
                        if let Some(location) = tabs.get_mut(tab) {
                            location.row = Some(rows.len());
                        }
                    }
                    None
                }
                RowKind::Item(PreviewItem::SourceSlot(_) | PreviewItem::DropSlot(_, true)) => {
                    held = Some(rows.len());
                    None
                }
                RowKind::Item(PreviewItem::DropSlot(_, false) | PreviewItem::PeerSlot(_)) => None,
            };
            if header.is_some()
                || folders
                    .last()
                    .is_some_and(|(_, depth)| *depth >= line.depth)
            {
                let mut path: Vec<_> = folders
                    .iter()
                    .copied()
                    .take_while(|(_, depth)| *depth < line.depth)
                    .collect();
                if let Some(folder) = header {
                    path.push((folder, line.depth));
                }
                folders = path.into();
            }
            line.kind.hash(&mut keys);
            split.as_ref().map(|item| item.panes[0]).hash(&mut keys);
            deepest = deepest.max(line.depth);
            rows.push(Line {
                kind: line.kind,
                depth: line.depth,
                split,
                folders: Rc::clone(&folders),
            });
        }
        Self {
            rows,
            deepest,
            held,
            version: keys.finish(),
            tabs,
            headers,
        }
    }
}
