// SPDX-License-Identifier: GPL-3.0-only

//! How wide each tab in the strip is, from its title and the room left.

use std::collections::HashMap;

use crate::app::AppState;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::sidebar::drag::PreviewItem;
use crate::ui::split_tabs::{self, SplitItem, Unit};
use crate::ui::theme;

/// How a tab of a split joined into one item draws in the strip. Icon sections hold a split as a
/// capsule of icons; full tabs as a row of segments.
#[derive(Clone, Copy)]
pub(super) enum Joined {
    Capsule,
    Segment { folded: bool },
}

pub(super) fn joined(state: &AppState) -> HashMap<TabId, Joined> {
    let mut joined = HashMap::new();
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

/// The width a joined tab keeps however wide the strip is.
pub(super) fn fixed_width(joined: Option<&Joined>, tab: &Tab) -> Option<f32> {
    matches!(joined?, Joined::Segment { folded: true }).then(|| split_tabs::folded_width(tab))
}

/// Each tab's width. Tabs `hidden` in closed folders take no share of the `spare` room, and a
/// dragged selection takes its share where it lands.
pub(super) fn regular_widths(
    state: &AppState,
    joined: &HashMap<TabId, Joined>,
    hidden: &HashMap<TabId, FolderId>,
    spare: f32,
) -> HashMap<TabId, f32> {
    let tabs = state.browser.shown_tabs();
    let mut preferred = state.sidebar.preferred_tab_widths.borrow_mut();
    let freeze = state.tab_drag.has_preview();
    let (landing, moving) = match state.tab_drag.landing_rows() {
        Some((section, rows)) => (Some(section), rows.concat()),
        None => (None, Vec::new()),
    };
    let mut widths = HashMap::with_capacity(tabs.len());
    let mut extra = 0.0;
    let mut flexible = 0;
    for tab in tabs {
        let id = tab.id();
        let measure = || preferred_width(tab.label());
        let width = if freeze || tab.loading {
            preferred.get(&id).copied().unwrap_or_else(measure)
        } else {
            measure()
        };
        preferred.insert(id, width);
        widths.insert(id, width);
        let shown_in = if moving.contains(&id) {
            landing
        } else {
            (!hidden.contains_key(&id)).then(|| tab.section())
        };
        if shown_in.is_some_and(|section| full_tab(state, section))
            && fixed_width(joined.get(&id), tab).is_none()
        {
            flexible += 1;
            extra += width - theme::HORIZONTAL_TAB_MIN;
        }
    }
    preferred.retain(|id, _| widths.contains_key(id));
    let square = theme::HORIZONTAL_COMPACT_TAB;
    let title_room = (theme::HORIZONTAL_TAB_MIN - square) * flexible as f32;
    let shared = (square + spare.max(0.0) / flexible.max(1) as f32).min(theme::HORIZONTAL_TAB_MIN);
    let fraction = if extra > 0.0 {
        ((spare - title_room) / extra).clamp(0.0, 1.0)
    } else {
        0.0
    };
    for tab in tabs {
        let id = tab.id();
        if let Some(width) = widths.get_mut(&id) {
            *width = fixed_width(joined.get(&id), tab)
                .unwrap_or(shared + (*width - theme::HORIZONTAL_TAB_MIN) * fraction);
        }
    }
    widths
}

/// About how wide `title` draws on one line, up to its first 32 characters. The real text is
/// shaped and truncated when drawn.
pub(super) fn label_width(title: &str) -> f32 {
    use elaris_ui::tok::space;
    title
        .chars()
        .take(32)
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
    (label + chrome).clamp(theme::HORIZONTAL_TAB_MIN, theme::HORIZONTAL_TAB_MAX)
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
