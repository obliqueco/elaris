// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::rc::Rc;

use elaris_ui::{El, Spring, row};

use super::folders::{Entry, Strip};
use super::tab::tab_view;
use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::sidebar::drag::{PreviewItem, RowKind};
use crate::ui::sidebar::tabs::line_key;
use crate::ui::split_tabs::{self, Unit};
use crate::ui::theme::{self, Theme};

#[cfg(test)]
mod tests;

const WINDOWED: usize = 96;
pub(super) const REGULAR: &str = "horizontal-regular";

pub(super) struct Columns {
    ids: Vec<TabId>,
    slots: HashMap<TabId, usize>,
}

pub(in crate::ui) fn reveal_key(state: &AppState, tab: &Tab) -> String {
    if tab.section() == TabSection::Regular
        && state.browser.shown_tabs().len() >= WINDOWED
        && split_tabs::members(state, TabSection::Regular, tab.id()).is_none()
    {
        column_key(state, tab.id())
    } else {
        super::key(tab.id())
    }
}

fn column_key(state: &AppState, id: TabId) -> String {
    let kind = RowKind::Item(PreviewItem::Tab(id));
    line_key(state, TabSection::Regular, kind, None, "strip-")
}

impl Columns {
    pub(super) fn new(state: &AppState, strip: &Strip) -> Option<Rc<Self>> {
        if strip.lines.len() < WINDOWED
            || state.tab_drag.has_preview()
            || !state.tab_drag.card_members().is_empty()
        {
            return None;
        }
        let mut ids = Vec::with_capacity(strip.lines.len());
        for line in &strip.lines {
            let Entry::Unit(index) = line.entry else {
                return None;
            };
            let Unit::Item(PreviewItem::Tab(id)) = strip.units[index] else {
                return None;
            };
            ids.push(id);
        }
        let slots = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        Some(Rc::new(Self { ids, slots }))
    }

    pub(super) fn span(&self, id: TabId, start: f32) -> Option<[f32; 2]> {
        let slot = *self.slots.get(&id)?;
        let width = theme::HORIZONTAL_COMPACT_TAB;
        Some([start + slot as f32 * (width + theme::TAB_GAP), width])
    }

    pub(super) fn mount(self: &Rc<Self>, group: El, theme: &Theme, motion: Spring) -> El {
        let keys = self.clone();
        let tiles = self.clone();
        let visible = self.clone();
        let theme = theme.clone();
        let width = theme::HORIZONTAL_COMPACT_TAB;
        let height = theme::HORIZONTAL_TAB_HEIGHT;
        group
            .virtual_cols(
                self.ids.len(),
                width,
                move |state: &AppState, index| column_key(state, keys.ids[index]).into(),
                move |state: &AppState, index| {
                    row()
                        .h(height)
                        .center_y()
                        .motion(motion)
                        .animate_layout()
                        .children(state.browser.tab(tiles.ids[index]).map(|tab| {
                            tab_view(state, tab, width, &theme)
                                .size(width, height)
                                .position_in_set(index + 1, tiles.ids.len())
                        }))
                },
            )
            .virtual_rows_version(&self.ids)
            .virtual_overscan(theme::LIST_OVERSCAN, theme::LIST_REMOUNT_EDGE)
            .on_visible_rows(move |state: &mut AppState, range| {
                let keep = range.start.saturating_sub(2)..range.end.saturating_add(2);
                state.tab_drag.retain_rows(|kind| match kind {
                    RowKind::Item(PreviewItem::Tab(id)) => {
                        visible.slots.get(&id).is_none_or(|row| keep.contains(row))
                    }
                    _ => true,
                });
                false
            })
    }
}
