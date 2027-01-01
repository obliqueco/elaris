// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use elaris_ui::{El, Spring, el};

use super::folders::{Entry, Strip, entry_width, tab_line_key};
use super::overflow::Tracker;
use super::tab::line_view;
use super::widths::{Widths, item_width};
use crate::app::AppState;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::sidebar::drag::{PreviewItem, RowKind};
use crate::ui::split_tabs::{self, Unit};
use crate::ui::theme::{self, Theme};

const WINDOWED: usize = 96;
pub(super) const REGULAR: &str = "horizontal-regular";

struct Slot {
    index: usize,
    left: f32,
    width: f32,
}

pub(super) struct Columns {
    strip: Rc<Strip>,
    layout: Rc<Widths>,
    widths: Rc<[f32]>,
    slots: HashMap<RowKind, Slot>,
    spans: Vec<[f32; 2]>,
    version: u64,
}

pub(in crate::ui) fn reveal_key(state: &AppState, tab: &Tab) -> String {
    if tab.section() != TabSection::Regular {
        return super::key(tab.id());
    }
    let browser = &state.browser;
    if let Some(panes) = split_tabs::members(state, tab.section(), tab.id())
        && panes
            .iter()
            .all(|&id| browser.tab(id).is_some_and(|pane| browser.shows(pane)))
    {
        // The column mounts the split. Its pane can still be outside the viewport.
        format!(
            "{}/{}/{}",
            tab_line_key(panes[0]),
            split_tabs::group_key(panes[0]),
            super::key(tab.id())
        )
    } else {
        tab_line_key(tab.id())
    }
}

impl Columns {
    pub(super) fn new(
        state: &AppState,
        strip: &Rc<Strip>,
        layout: &Rc<Widths>,
        folded: &HashMap<FolderId, usize>,
    ) -> Option<Rc<Self>> {
        if strip.lines.len() < WINDOWED
            || state.tab_drag.has_preview()
            || !state.tab_drag.card_members().is_empty()
        {
            return None;
        }
        let mut widths = Vec::with_capacity(strip.lines.len());
        let mut spans = Vec::with_capacity(strip.lines.len());
        let mut slots = HashMap::with_capacity(strip.lines.len());
        let mut keys = DefaultHasher::new();
        let mut left = 0.0;
        for (index, line) in strip.lines.iter().enumerate() {
            line.kind.hash(&mut keys);
            let width = entry_width(state, strip, line.entry, &layout.tabs);
            if let Entry::Unit(at) = line.entry
                && let Unit::Split(split) = &strip.units[at]
            {
                // One column for reveal and drag, but each pane can be clipped separately.
                let mut left = left + theme::SPLIT_INSET;
                for &id in &split.panes {
                    let pane = PreviewItem::Tab(id);
                    let width = item_width(state, strip.section, pane, &layout.tabs);
                    spans.push([left, left + width]);
                    slots.insert(RowKind::Item(pane), Slot { index, left, width });
                    left += width + theme::SPLIT_PANE_GAP;
                }
            } else {
                let count = match line.kind {
                    RowKind::Header(id) => folded.get(&id).copied().unwrap_or(0),
                    RowKind::Item(_) => 1,
                };
                spans.extend(std::iter::repeat_n([left, left + width], count));
                slots.insert(line.kind, Slot { index, left, width });
            }
            widths.push(width);
            left += width + theme::TAB_GAP;
        }
        Some(Rc::new(Self {
            strip: strip.clone(),
            layout: layout.clone(),
            widths: widths.into(),
            slots,
            spans,
            version: keys.finish(),
        }))
    }

    pub(super) fn span(
        &self,
        id: TabId,
        covering: Option<FolderId>,
        start: f32,
    ) -> Option<[f32; 2]> {
        let kind = covering.map_or(RowKind::Item(PreviewItem::Tab(id)), RowKind::Header);
        let slot = self.slots.get(&kind)?;
        Some([start + slot.left, slot.width])
    }

    pub(super) fn hidden(&self, left: f32, right: f32) -> usize {
        let first = self.spans.partition_point(|span| span[0] < left);
        let visible = self.spans[first..].partition_point(|span| span[1] <= right);
        self.spans.len() - visible
    }

    pub(super) fn mount(self: &Rc<Self>, group: El, theme: &Theme, motion: Spring) -> El {
        let keys = self.strip.clone();
        let tiles = self.clone();
        let visible = self.clone();
        let theme = theme.clone();
        group
            .virtual_cols_sized(
                self.widths.clone(),
                move |state: &AppState, index| keys.key(state, index).into(),
                move |state: &AppState, index| {
                    line_view(
                        state,
                        &tiles.strip,
                        index,
                        &tiles.layout,
                        &mut Tracker::default(),
                        &theme,
                        motion,
                    )
                    .unwrap_or_else(el)
                },
            )
            .virtual_rows_version(self.version)
            .virtual_overscan(theme::LIST_OVERSCAN, theme::LIST_REMOUNT_EDGE)
            .on_visible_rows(move |state: &mut AppState, range| {
                let keep = range.start.saturating_sub(2)..range.end.saturating_add(2);
                state.tab_drag.retain_rows(|kind| {
                    visible
                        .slots
                        .get(&kind)
                        .is_none_or(|slot| keep.contains(&slot.index))
                });
                false
            })
    }
}
