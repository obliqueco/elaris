// SPDX-License-Identifier: GPL-3.0-only

//! How wide each tab in the strip is, from its title and the room left.

use std::collections::HashMap;
use std::rc::Rc;

use super::folders::{self, Entry};
use crate::app::AppState;
use crate::tab::{FolderId, TabId, TabSection};
use crate::ui::sidebar::drag::{PreviewItem, RowKind};
use crate::ui::split_tabs::{self, SplitItem, Unit};
use crate::ui::theme;

/// How a tab of a split joined into one item draws in the strip. Icon sections hold a split as a
/// capsule of icons; full tabs as a row of segments.
#[derive(Clone, Copy)]
pub(super) enum Joined {
    Capsule,
    Segment { folded: bool },
}

fn joined(state: &AppState) -> HashMap<TabId, Joined> {
    let mut joined = HashMap::new();
    if state.browser.splits().next().is_none() && state.tab_drag.landing_rows().is_none() {
        return joined;
    }
    for section in TabSection::ORDER {
        let items: Vec<_> = state
            .browser
            .section_tabs(section)
            .map(|tab| PreviewItem::Tab(tab.id()))
            .collect();
        for unit in split_tabs::units(state, section, &items) {
            let Unit::Split(item) = unit else {
                continue;
            };
            if full_tab(state, section) {
                joined.extend(segments(state, &item));
            } else {
                joined.extend(item.panes.iter().map(|id| (*id, Joined::Capsule)));
            }
        }
    }
    // A split that a dragged selection brings to full tabs already takes the room it has there.
    if let Some((section, rows)) = state.tab_drag.landing_rows()
        && full_tab(state, section)
    {
        for row in rows.iter().filter(|row| row.len() > 1) {
            joined.extend(segments(state, &SplitItem::of(state, row.clone())));
        }
    }
    joined
}

fn segments(state: &AppState, item: &SplitItem) -> impl Iterator<Item = (TabId, Joined)> {
    let fold = strip_fold(state, item);
    item.panes.iter().map(move |&id| {
        let folded = fold.folds(id, item.focus) && state.renaming_tab != Some(id);
        (id, Joined::Segment { folded })
    })
}

/// How a split's segments fold in the strip: the pointer never wakes a resting split there, only
/// a click on it does. The compact bar keeps only the focused pane's title.
fn strip_fold(state: &AppState, item: &SplitItem) -> split_tabs::Fold {
    split_tabs::fold(
        state.settings.split_all_titles && !state.compact_tabs(),
        item.shown,
        false,
        f32::INFINITY,
        item.panes.len(),
    )
}

pub(super) struct Widths {
    pub(super) tabs: HashMap<TabId, f32>,
    pub(super) joined: HashMap<TabId, Joined>,
}

impl Widths {
    pub(super) fn minimum(state: &AppState) -> Self {
        let joined = joined(state);
        let mut tabs = HashMap::new();
        for (&id, layout) in &joined {
            if matches!(layout, Joined::Segment { folded: true })
                && let Some(tab) = state.browser.tab(id)
                && state.browser.shows(tab)
            {
                tabs.insert(id, split_tabs::folded_width(tab));
            }
        }
        Self { tabs, joined }
    }

    /// Tabs `hidden` in closed folders take no share of the `spare` room, and a dragged
    /// selection takes its share where it lands.
    pub(super) fn fit<'a>(
        &mut self,
        state: &AppState,
        hidden: &HashMap<TabId, FolderId>,
        spare: f32,
        strip_for: impl FnOnce(TabSection) -> &'a folders::Strip,
    ) {
        let tabs = state.browser.shown_tabs();
        let mut strip = state.sidebar.strip_widths.borrow_mut();
        let StripWidths {
            preferred, held, ..
        } = &mut *strip;
        let dragging = state.tab_drag.has_preview();
        for tab in tabs {
            if dragging || tab.loading {
                preferred
                    .entry(tab.id())
                    .or_insert_with(|| preferred_width(tab.label()));
            } else {
                preferred.insert(tab.id(), preferred_width(tab.label()));
            }
        }
        if preferred.len() > tabs.len() {
            preferred.retain(|id, _| {
                state
                    .browser
                    .tab(*id)
                    .is_some_and(|tab| state.browser.shows(tab))
            });
        }
        if spare <= 0.0 {
            *held = None;
            return;
        }
        let (landing, moving) = match state.tab_drag.landing_rows() {
            Some((section, rows)) => (Some(section), rows.concat()),
            None => (None, Vec::new()),
        };
        let mut flexible = Vec::with_capacity(tabs.len());
        for tab in tabs {
            let id = tab.id();
            let shown_in = if moving.contains(&id) {
                landing
            } else {
                (!hidden.contains_key(&id)).then(|| tab.section())
            };
            if shown_in.is_some_and(|section| full_tab(state, section))
                && !self.tabs.contains_key(&id)
            {
                flexible.push(id);
            }
        }
        let room = theme::HORIZONTAL_COMPACT_TAB * flexible.len() as f32 + spare;
        self.tabs.reserve(tabs.len() - self.tabs.len());
        if let Some(widths) = held
            .as_mut()
            .filter(|_| !dragging)
            .and_then(|held| held.widths(state, &flexible, room, strip_for))
        {
            self.tabs.extend(widths);
        } else {
            *held = None;
        }
        let mut wanted: Vec<_> = flexible.iter().map(|id| preferred[id]).collect();
        wanted.sort_by(f32::total_cmp);
        let widest = widest(&wanted, room);
        for (&id, &width) in preferred.iter() {
            self.tabs.entry(id).or_insert(width.min(widest));
        }
    }
}

/// The widest a tab gets when tabs that want the `wanted` widths, narrowest first, share `room`.
/// The longest titles give way first. Past [`theme::HORIZONTAL_TAB_MAX`] tabs only take room that
/// dragging the window can spare.
fn widest(wanted: &[f32], room: f32) -> f32 {
    let share = |mut room: f32| {
        for (index, &width) in wanted.iter().enumerate() {
            let share = room / (wanted.len() - index) as f32;
            if width > share {
                return share;
            }
            room -= width;
        }
        theme::HORIZONTAL_TAB_ROOMY
    };
    let widest = share(room);
    if widest <= theme::HORIZONTAL_TAB_MAX {
        return widest;
    }
    share(room - theme::HORIZONTAL_DRAG_ROOM).max(theme::HORIZONTAL_TAB_MAX)
}

/// What the strip remembers of its tabs' widths from one view to the next.
#[derive(Default)]
pub(in crate::ui) struct StripWidths {
    /// The width each title asks for. A loading tab keeps that of its last title.
    preferred: HashMap<TabId, f32>,
    shown: Option<Rc<Widths>>,
    pointer_inside: bool,
    held: Option<Held>,
}

/// The widths tabs keep after one closes under the pointer, until the pointer leaves the strip.
struct Held {
    widths: HashMap<TabId, f32>,
    closing: Option<(TabId, TabSection, ClosePosition)>,
}

enum ClosePosition {
    Index(usize),
    /// Removing a split's anchor can move panes that were drawn before it.
    After(Vec<RowKind>),
}

impl Held {
    /// The held widths of the `flexible` tabs, unless one is new or they no longer fit `room`.
    fn widths<'a>(
        &mut self,
        state: &AppState,
        flexible: &[TabId],
        room: f32,
        strip_for: impl FnOnce(TabSection) -> &'a folders::Strip,
    ) -> Option<Vec<(TabId, f32)>> {
        if let Some((closed, section, position)) = self
            .closing
            .take_if(|(id, ..)| state.browser.tab(*id).is_none())
        {
            let next = match position {
                ClosePosition::Index(index) if section == TabSection::Favourite => {
                    state.browser.section_tabs(section).nth(index)?;
                    None
                }
                ClosePosition::Index(index) => Some(entries(strip_for(section)).nth(index)?),
                ClosePosition::After(prefix) => {
                    let mut items = entries(strip_for(section));
                    if !items.by_ref().take(prefix.len()).eq(prefix) {
                        return None;
                    }
                    Some(items.next()?)
                }
            };
            if let Some(RowKind::Item(PreviewItem::Tab(next))) = next
                && let Some(width) = self.widths.remove(&closed)
            {
                self.widths.insert(next, width);
            }
        }
        let mut widths = Vec::with_capacity(flexible.len());
        let mut total = 0.0;
        let mut reserve = 0.0;
        for &id in flexible {
            let width = *self.widths.get(&id)?;
            if width > theme::HORIZONTAL_TAB_MAX {
                reserve = theme::HORIZONTAL_DRAG_ROOM;
            }
            total += width;
            widths.push((id, width));
        }
        (total + reserve <= room + 0.5).then_some(widths)
    }
}

impl StripWidths {
    pub(super) fn show(&mut self, widths: &Rc<Widths>) {
        self.shown = Some(widths.clone());
    }

    /// Notes whether the pointer is on the strip, and lets go of held widths once it leaves.
    /// Returns whether there were any.
    pub(super) fn set_pointer_inside(&mut self, inside: bool) -> bool {
        self.pointer_inside = inside;
        !inside && self.held.take().is_some()
    }
}

fn close_position(state: &AppState, id: TabId) -> Option<(TabId, TabSection, ClosePosition)> {
    let section = state.browser.tab(id)?.section();
    let position = if section == TabSection::Favourite
        || state.browser.folders().is_empty() && state.browser.splits().next().is_none()
    {
        ClosePosition::Index(state.browser.index_in_section(id)?)
    } else {
        let strip = folders::strip(state, section, &state.folder_outline(section));
        let tab = RowKind::Item(PreviewItem::Tab(id));
        let index = entries(&strip).position(|entry| entry == tab)?;
        if state.browser.splits().any(|split| split.contains(id)) {
            ClosePosition::After(entries(&strip).take(index).collect())
        } else {
            ClosePosition::Index(index)
        }
    };
    Some((id, section, position))
}

/// Count each pane and each chip in display order. A chip blocks the width transfer.
fn entries(strip: &folders::Strip) -> impl Iterator<Item = RowKind> {
    let tab = |id| RowKind::Item(PreviewItem::Tab(id));
    strip.lines.iter().flat_map(move |line| {
        // A split's line already names its first pane.
        let rest = if let Entry::Unit(at) = line.entry
            && let Unit::Split(split) = &strip.units[at]
        {
            &split.panes[1..]
        } else {
            &[]
        };
        std::iter::once(line.kind).chain(rest.iter().copied().map(tab))
    })
}

/// Keeps the strip's widths while the pointer closes `id`, which its page may still refuse.
/// Once the last tab has closed the others take its room, as nothing follows it to the pointer.
pub(in crate::ui) fn hold_for_close(state: &mut AppState, id: TabId) {
    if !state.sidebar.strip_widths.get_mut().pointer_inside {
        return;
    }
    let closing = close_position(state, id);
    let strip = state.sidebar.strip_widths.get_mut();
    let Some((shown, closing)) = strip.shown.as_ref().zip(closing) else {
        strip.held = None;
        return;
    };
    strip.held = Some(Held {
        widths: state
            .browser
            .shown_tabs()
            .iter()
            .map(|tab| tab.id())
            .filter(|id| !matches!(shown.joined.get(id), Some(Joined::Segment { folded: true })))
            .map(|id| {
                let width = shown.tabs.get(&id).copied();
                (id, width.unwrap_or(theme::HORIZONTAL_COMPACT_TAB))
            })
            .collect(),
        closing: Some(closing),
    });
}

/// About how wide `title` draws on one line, up to the 64 characters that fill the widest tab
/// even in narrow letters. The real text is shaped and truncated when drawn.
pub(super) fn label_width(title: &str) -> f32 {
    use elaris_ui::tok::space;
    title
        .chars()
        .take(64)
        .map(|ch| match ch {
            'i' | 'l' | 'I' | ' ' | '.' | ':' | '!' => space::S1,
            'm' | 'w' | 'M' | 'W' => space::S3,
            ch if ch.is_ascii() => space::S2,
            _ => theme::ICON,
        })
        .sum::<f32>()
}

pub(super) fn preferred_width(title: &str) -> f32 {
    let label = label_width(title);
    let chrome =
        theme::ICON + theme::COMPACT_CLOSE_BUTTON + 1.5 * theme::ROW_PADDING + 2.0 * theme::ROW_GAP;
    (label + chrome).clamp(theme::HORIZONTAL_TAB_MIN, theme::HORIZONTAL_TAB_ROOMY)
}

/// The room a split's own background takes around and between its `panes` in `section`.
pub(super) fn split_chrome(state: &AppState, section: TabSection, panes: usize) -> f32 {
    let (inset, gap) = if full_tab(state, section) {
        (theme::SPLIT_INSET, theme::SPLIT_PANE_GAP)
    } else {
        (CAPSULE_INSET, CAPSULE_GAP)
    };
    2.0 * inset + panes.saturating_sub(1) as f32 * gap
}

pub(super) const CAPSULE_INSET: f32 = 2.0;
pub(super) const CAPSULE_GAP: f32 = 1.0;

/// Whether `section` shows its tabs with titles; the others show only their icons.
pub(in crate::ui) fn full_tab(state: &AppState, section: TabSection) -> bool {
    section == TabSection::Regular
        || section == TabSection::Pinned && state.settings.horizontal_full_pinned_tabs
}

pub(super) fn item_width(
    state: &AppState,
    section: TabSection,
    item: PreviewItem,
    widths: &HashMap<TabId, f32>,
) -> f32 {
    let id = match item {
        PreviewItem::Tab(id) => id,
        slot => {
            // A dragged split's slot keeps the room of all its panes.
            let (id, members) = match slot {
                PreviewItem::PeerSlot(id) | PreviewItem::DropSlot(id, _) => {
                    (id, state.tab_drag.slot_members(id))
                }
                PreviewItem::Tab(id) | PreviewItem::SourceSlot(id) => {
                    (id, state.tab_drag.members(id))
                }
            };
            if members.len() > 1 {
                return members
                    .iter()
                    .map(|member| item_width(state, section, PreviewItem::Tab(*member), widths))
                    .sum::<f32>()
                    + split_chrome(state, section, members.len());
            }
            id
        }
    };
    if full_tab(state, section)
        && let Some(width) = widths.get(&id)
    {
        return *width;
    }
    theme::HORIZONTAL_COMPACT_TAB
}

/// The width `unit` takes in the strip: a joined split holds its panes and its own chrome.
pub(super) fn unit_width(
    state: &AppState,
    section: TabSection,
    unit: &Unit,
    widths: &HashMap<TabId, f32>,
) -> f32 {
    match unit {
        Unit::Split(item) => {
            item.panes
                .iter()
                .map(|id| item_width(state, section, PreviewItem::Tab(*id), widths))
                .sum::<f32>()
                + split_chrome(state, section, item.panes.len())
        }
        Unit::Item(item) => item_width(state, section, *item, widths),
    }
}
