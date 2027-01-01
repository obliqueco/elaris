// SPDX-License-Identifier: GPL-3.0-only

//! Folders among the strip's pinned and regular tabs, drawn as Chrome draws tab groups. A folder is a chip
//! in its colour with its icon and name, with a line in that colour under its tabs while it is
//! open; a closed folder is the chip alone. A subfolder is its own chip inside its parent's run,
//! and the line under its tabs takes its colour.
//!
//! Every chip and tab sits in its own holder, all side by side in one row, so a dragged tab keeps
//! its place in the tree as it moves into or out of a folder.

use std::collections::HashMap;

use elaris_ui::{El, TextStyle, Tx, el, row, text};

use super::widths::unit_width;
use crate::app::AppState;
use crate::browser::folders::{Folder, Line, LineKind};
use crate::tab::{FolderId, TabId, TabSection};
use crate::ui::components::controls::keyboard_reachable;
use crate::ui::components::hover_highlight;
use crate::ui::sidebar::drag::{PreviewItem, PreviewRow, RowKind};
use crate::ui::sidebar::folder_panel;
use crate::ui::sidebar::tabs::{
    folder_drag_handler, folder_glyph, folder_key, line_key, name_field,
};
use crate::ui::split_tabs::{Unit, units};
use crate::ui::theme::{self, Theme};

const CHIP_HEIGHT: f32 = theme::HORIZONTAL_TAB_HEIGHT;
const CHIP_RADIUS: f32 = 6.0;
const CHIP_PADDING: f32 = theme::ROW_PADDING;
const CHIP_ICON: f32 = theme::ICON;
const CHIP_ICON_GAP: f32 = 4.0;
const CHIP_TYPE: TextStyle = TextStyle::new(12.5, 600.0);
const LINE_HEIGHT: f32 = 2.0;
/// The room between a tab's bottom and the line under it.
const LINE_GAP: f32 = 1.0;
/// How far a run's line stops short of its last tab, so it never sticks out past the active tab.
const LINE_END: f32 = 2.0;

/// One thing the strip shows among its regular tabs.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Chip(FolderId),
    /// The unit at this index of [`Strip::units`].
    Unit(usize),
}

pub(super) struct StripLine {
    pub(super) entry: Entry,
    pub(super) kind: RowKind,
    /// The open folders it sits in, outermost first. An open folder's chip sits in its own.
    folders: Vec<FolderId>,
    /// Draws its part of the folder line: its run of open folders shows a tab.
    lined: bool,
}

/// The tabs as the strip lays them out: chips and units in order.
pub(super) struct Strip {
    pub(super) section: TabSection,
    pub(super) units: Vec<Unit>,
    pub(super) lines: Vec<StripLine>,
    /// The held tab of a selection that lands elsewhere. Its press lives on here without room.
    pub(super) outgoing: Option<TabId>,
}

pub(super) fn tab_line_key(id: TabId) -> String {
    format!("strip-tab-line-{}", id.raw())
}

impl Strip {
    pub(super) fn key(&self, state: &AppState, index: usize) -> String {
        let kind = self.lines[index].kind;
        // The strip already grouped each split under its leader. Only a drag can
        // replace individual panes with slots that need their group looked up.
        if let RowKind::Item(PreviewItem::Tab(id)) = kind
            && !state.tab_drag.has_preview()
        {
            return tab_line_key(id);
        }
        line_key(
            state,
            self.section,
            kind,
            state.tab_drag.dragged_folder(),
            "strip-",
        )
    }

    /// Whether the section shows nothing and stays only for the held tab's press, without room.
    pub(super) fn only_holds_press(&self) -> bool {
        self.lines.is_empty() && self.outgoing.is_some()
    }
}

/// The tabs hidden in closed folders, which take no room in the strip.
pub(super) fn hidden_tabs(outline: &[Line]) -> HashMap<TabId, FolderId> {
    let mut hidden = HashMap::new();
    let mut visible_folder = None;
    for line in outline {
        match line.kind {
            LineKind::Header(id) if !line.hidden => visible_folder = Some(id),
            LineKind::Tab(id) if line.hidden => {
                if let Some(folder) = visible_folder {
                    hidden.insert(id, folder);
                }
            }
            _ => {}
        }
    }
    hidden
}

/// The tabs and folders from a section `outline`, with the drag's slots in
/// place.
pub(super) fn strip(state: &AppState, section: TabSection, outline: &[Line]) -> Strip {
    let mut rows = state.tab_drag.preview_rows(section, outline);
    let outgoing = state.tab_drag.outgoing_tab(section);
    if outgoing.is_some() {
        rows.retain(|row| !matches!(row.kind, RowKind::Item(PreviewItem::SourceSlot(_))));
    }
    Strip {
        outgoing,
        ..build(state, section, &rows)
    }
}

fn build(state: &AppState, section: TabSection, rows: &[PreviewRow]) -> Strip {
    let items: Vec<PreviewItem> = rows
        .iter()
        .filter_map(|row| match row.kind {
            RowKind::Item(item) => Some(item),
            RowKind::Header(_) => None,
        })
        .collect();
    let units = units(state, section, &items);
    if units.len() == rows.len() && rows.iter().all(|row| !row.hidden) {
        let lines = rows
            .iter()
            .enumerate()
            .map(|(index, row)| StripLine {
                entry: Entry::Unit(index),
                kind: row.kind,
                folders: Vec::new(),
                lined: false,
            })
            .collect();
        return Strip {
            section,
            units,
            lines,
            outgoing: None,
        };
    }
    // A unit shows where its first shown item is; a split's other panes add nothing.
    let mut unit_at = HashMap::with_capacity(items.len());
    for (index, unit) in units.iter().enumerate() {
        match unit {
            Unit::Item(item) => {
                unit_at.insert(*item, index);
            }
            Unit::Split(split) => {
                unit_at.extend(split.panes.iter().map(|&id| (PreviewItem::Tab(id), index)));
            }
        }
    }
    let mut placed = vec![false; units.len()];
    // The folders the current row sits in, with their depths and whether each is open.
    let mut stack: Vec<(FolderId, usize, bool)> = Vec::new();
    let mut lines = Vec::new();
    for row in rows.iter().filter(|row| !row.hidden) {
        while stack
            .last()
            .is_some_and(|&(_, depth, _)| depth >= row.depth)
        {
            stack.pop();
        }
        let entry = match row.kind {
            RowKind::Header(folder) => {
                let open = state
                    .browser
                    .folder(folder)
                    .is_some_and(|folder| !folder.collapsed);
                stack.push((folder, row.depth, open));
                Entry::Chip(folder)
            }
            RowKind::Item(item) => match unit_at.get(&item) {
                Some(&unit) if !placed[unit] => {
                    placed[unit] = true;
                    Entry::Unit(unit)
                }
                _ => continue,
            },
        };
        let folders = stack
            .iter()
            .filter(|&&(_, _, open)| open)
            .map(|&(folder, _, _)| folder)
            .collect();
        // The first visible pane can differ from the leader that keys the joined column.
        let kind = if let Entry::Unit(at) = entry
            && let Unit::Split(split) = &units[at]
        {
            RowKind::Item(PreviewItem::Tab(split.panes[0]))
        } else {
            row.kind
        };
        lines.push(StripLine {
            entry,
            kind,
            folders,
            lined: false,
        });
    }
    let mut strip = Strip {
        section,
        units,
        lines,
        outgoing: None,
    };
    // A run is the entries under one outermost open folder; it draws a line once it shows a tab.
    let mut start = 0;
    while start < strip.lines.len() {
        let outer = strip.lines[start].folders.first().copied();
        let end = strip.lines[start..]
            .iter()
            .position(|line| line.folders.first().copied() != outer)
            .map_or(strip.lines.len(), |length| start + length);
        let lined = outer.is_some()
            && strip.lines[start..end].iter().any(|line| {
                matches!(line.entry, Entry::Unit(_))
                    && strip_folder(state, &strip, line.entry).is_none()
            });
        for line in &mut strip.lines[start..end] {
            line.lined = lined;
        }
        start = end;
    }
    strip
}

/// The folder `entry` shows as a chip: its own, or the dragged folder's for the drag's slots.
fn strip_folder(state: &AppState, strip: &Strip, entry: Entry) -> Option<FolderId> {
    match entry {
        Entry::Chip(folder) => Some(folder),
        Entry::Unit(unit) => match strip.units[unit] {
            Unit::Item(PreviewItem::SourceSlot(_) | PreviewItem::DropSlot(_, true)) => {
                state.tab_drag.dragged_folder()
            }
            _ => None,
        },
    }
}

/// Offscreen chips need the same text measurement as a mounted name. Renaming
/// keeps the width the chip had before the field opened.
fn chip_width(state: &AppState, folder: FolderId) -> f32 {
    if state.renaming_folder == Some(folder) || state.tab_drag.dragged_folder() == Some(folder) {
        let key = line_key(
            state,
            TabSection::Regular,
            RowKind::Header(folder),
            None,
            "strip-",
        );
        if let Some([width, _]) = elaris_ui::memo::layout_size(&key) {
            return width;
        }
    }
    let name = state
        .browser
        .folder(folder)
        .map_or("", |folder| folder.name.as_str());
    (CHIP_ICON
        + 2.0 * CHIP_ICON_GAP
        + theme::COMPACT_CLOSE_ICON
        + elaris_ui::text::measure(name, &[], CHIP_TYPE, None).0
        + 2.0 * CHIP_PADDING)
        .min(theme::HORIZONTAL_TAB_MAX)
}

pub(super) fn entry_width(
    state: &AppState,
    strip: &Strip,
    entry: Entry,
    widths: &HashMap<TabId, f32>,
) -> f32 {
    match (strip_folder(state, strip, entry), entry) {
        (Some(folder), _) => chip_width(state, folder),
        (None, Entry::Unit(unit)) => unit_width(state, strip.section, &strip.units[unit], widths),
        (None, Entry::Chip(_)) => 0.0,
    }
}

/// The width the regular tabs take, with a gap between each entry.
pub(super) fn strip_width(state: &AppState, strip: &Strip, widths: &HashMap<TabId, f32>) -> f32 {
    let entries = strip
        .lines
        .iter()
        .map(|line| entry_width(state, strip, line.entry, widths))
        .sum::<f32>();
    entries + strip.lines.len().saturating_sub(1) as f32 * theme::TAB_GAP
}

/// Where each entry of `strip` starts and how wide it is, from the section's start.
pub(super) fn spans(
    state: &AppState,
    strip: &Strip,
    widths: &HashMap<TabId, f32>,
) -> Vec<(PreviewItem, [f32; 2])> {
    let mut x = 0.0;
    let mut spans = Vec::new();
    for line in &strip.lines {
        let width = entry_width(state, strip, line.entry, widths);
        if let Entry::Unit(unit) = line.entry
            && let Unit::Item(item) = strip.units[unit]
        {
            spans.push((item, [x, width]));
        }
        x += width + theme::TAB_GAP;
    }
    spans
}

#[cfg(test)]
thread_local! {
    pub(super) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Holds `element`, the entry at `index` of `strip`, with its part of the folder line under it:
/// in the colour of the innermost open folder it sits in, carried over the gap to the next entry
/// while that one stays in the same run.
pub(super) fn holder(
    state: &AppState,
    strip: &Strip,
    index: usize,
    element: El,
    theme: &Theme,
) -> El {
    #[cfg(test)]
    if strip.section == TabSection::Regular {
        BUILT.set(BUILT.get() + 1);
    }
    let line = &strip.lines[index];
    let key = strip.key(state, index);
    let mut holder = row()
        .key(key.as_str())
        .h(theme::HORIZONTAL_TAB_HEIGHT)
        .center_y()
        .child(element);
    if line.lined && !line.folders.is_empty() {
        let next = strip
            .lines
            .get(index + 1)
            .is_some_and(|next| next.folders.first() == line.folders.first());
        let end = if next { -theme::TAB_GAP } else { LINE_END };
        holder = holder.child(
            el().key(format!("{key}-folder-line"))
                .pin(Some(0.0), None, Some(end), Some(-(LINE_GAP + LINE_HEIGHT)))
                .h(LINE_HEIGHT)
                .fill(theme.text_muted)
                .inert()
                .a11y_hidden(),
        );
    }
    holder
}

/// A folder's chip: its icon and name on its colour. Pressing it or Enter opens or closes the
/// folder, the secondary press or the Menu key opens the folder menu, and dragging it moves the
/// whole folder.
pub(super) fn chip(state: &AppState, folder: &Folder, theme: &Theme) -> El {
    let id = folder.id;
    let renaming = state.renaming_folder == Some(id);
    let ink = theme.text_muted;
    let fill = ink.alpha(0.14);
    let name = if renaming {
        name_field(state, id, theme)
            .font(CHIP_TYPE)
            .color(ink)
            .caret(ink, theme.selection)
    } else {
        text(&folder.name)
            .font(CHIP_TYPE)
            .color(ink)
            .single_line()
            .truncate()
            .min_w(0.0)
            .shrink()
    };
    let mut chip = keyboard_reachable(row())
        .key(folder_key(id))
        .h(CHIP_HEIGHT)
        .max_w(theme::HORIZONTAL_TAB_MAX)
        .px(CHIP_PADDING)
        .center_y()
        .radius(CHIP_RADIUS)
        .continuous_corners()
        .fill(fill)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .label(&folder.name)
        .description_static("Folder")
        .expanded(!folder.collapsed)
        .gap(CHIP_ICON_GAP)
        .child(
            folder_glyph(folder, CHIP_ICON, None)
                .color(ink)
                .a11y_hidden(),
        )
        .child(name)
        .child(
            elaris_ui::icon(
                if folder.collapsed {
                    &crate::ui::icons::CHEVRON_DOWN
                } else {
                    &crate::ui::icons::CHEVRON_UP
                },
                theme::COMPACT_CLOSE_ICON,
            )
            .color(ink)
            .a11y_hidden(),
        );
    if renaming {
        chip = chip.w(chip_width(state, id));
    } else {
        chip = chip.press_scale(theme::PRESS_SCALE);
    }
    if state.tab_drag.drop_header() == Some(id) {
        chip = chip.border(1.5, theme.tab_drop_indicator);
    }
    let chip = hover_highlight::attach(chip)
        .on_secondary_press(move |state: &mut AppState, press, tx| {
            state.open_folder_menu(id, press);
            // The Menu key and Shift+F10 open it from the focused chip; a click leaves focus be.
            if tx.focused() == Some(folder_key(id).as_str()) {
                tx.focus("sidebar-context-menu-menu", true);
            }
        })
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            if state.tab_drag.record_folder_rect(id, rect) {
                folder_panel::header_moved(state, id, tx);
            }
            tx.live_only();
        });
    let chip = folder_panel::attach(chip, id);
    if renaming {
        return chip;
    }
    folder_drag_handler(
        chip.on_press_tx(move |state: &mut AppState, tx: &mut Tx| {
            state.toggle_folder(id);
            tx.animated();
            tx.keep_on_screen(folder_key(id));
        }),
        id,
    )
}

/// Where a dragged folder will land, drawn as the strip's other drop slots and keeping the
/// chip's key so the drag goes on.
pub(super) fn folder_slot(state: &AppState, folder: FolderId, target: bool, theme: &Theme) -> El {
    let slot = el()
        .key(folder_key(folder))
        .size(chip_width(state, folder), theme::HORIZONTAL_TAB_HEIGHT)
        .radius(theme::HORIZONTAL_TAB_RADIUS);
    let slot = if target {
        slot.fill(theme.tab_drop_indicator).opacity(0.38)
    } else {
        slot
    };
    folder_drag_handler(slot, folder)
}
