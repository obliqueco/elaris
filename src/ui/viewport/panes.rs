// SPDX-License-Identifier: GPL-3.0-only

//! Which pane each side shows: the focus and page keys, and the drop target for a dragged tab.

use crate::app::AppState;
use crate::browser::Browser;
use crate::browser::split::PaneDrop;
use crate::tab::TabId;
use crate::ui::VIEWPORT;

pub(crate) fn focus_key(browser: &Browser) -> &'static str {
    pane_key(browser.focused_side())
}

pub(crate) fn page_focus_key(browser: &Browser) -> &'static str {
    if browser.peek.is_some() {
        crate::ui::peek::PAGE
    } else if browser.shown_sidebar().is_some_and(|panel| panel.focused) {
        crate::ui::extension_sidebar::PAGE
    } else {
        focus_key(browser)
    }
}

pub(super) fn pane_key(side: usize) -> &'static str {
    PANE_KEYS
        .get(side)
        .copied()
        .unwrap_or("right-page-viewport")
}

const PANE_KEYS: [&str; 64] = [
    VIEWPORT,
    "right-page-viewport",
    "split-page-2",
    "split-page-3",
    "split-page-4",
    "split-page-5",
    "split-page-6",
    "split-page-7",
    "split-page-8",
    "split-page-9",
    "split-page-10",
    "split-page-11",
    "split-page-12",
    "split-page-13",
    "split-page-14",
    "split-page-15",
    "split-page-16",
    "split-page-17",
    "split-page-18",
    "split-page-19",
    "split-page-20",
    "split-page-21",
    "split-page-22",
    "split-page-23",
    "split-page-24",
    "split-page-25",
    "split-page-26",
    "split-page-27",
    "split-page-28",
    "split-page-29",
    "split-page-30",
    "split-page-31",
    "split-page-32",
    "split-page-33",
    "split-page-34",
    "split-page-35",
    "split-page-36",
    "split-page-37",
    "split-page-38",
    "split-page-39",
    "split-page-40",
    "split-page-41",
    "split-page-42",
    "split-page-43",
    "split-page-44",
    "split-page-45",
    "split-page-46",
    "split-page-47",
    "split-page-48",
    "split-page-49",
    "split-page-50",
    "split-page-51",
    "split-page-52",
    "split-page-53",
    "split-page-54",
    "split-page-55",
    "split-page-56",
    "split-page-57",
    "split-page-58",
    "split-page-59",
    "split-page-60",
    "split-page-61",
    "split-page-62",
    "split-page-63",
];

/// Where a tab dragged over the page would land, for the highlight and the drop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DropPreview {
    /// One pane, by index, which a single tab takes.
    Side(usize),
    /// The whole page, which a split's row replaces with that split.
    Page,
}

/// Where dropping `id` at `point` lands. With `grouped`, the drag holds `id`'s whole split, which
/// takes the whole page unless it is already on screen.
pub(crate) fn drop_preview(
    state: &AppState,
    id: TabId,
    grouped: bool,
    point: [f32; 2],
) -> Option<DropPreview> {
    if !grouped {
        return drop_side(state, id, point).map(DropPreview::Side);
    }
    let shown = state
        .browser
        .displayed_split()
        .is_some_and(|split| split.contains(id));
    (over_page(state, point) && !shown).then_some(DropPreview::Page)
}

pub(crate) fn over_page(state: &AppState, point: [f32; 2]) -> bool {
    let [x, y, width, height] = state.split_rect;
    !crate::ui::sidebar::covers(state, point)
        && (x..x + width).contains(&point[0])
        && (y..y + height).contains(&point[1])
}

fn drop_side(state: &AppState, id: TabId, point: [f32; 2]) -> Option<usize> {
    if !over_page(state, point) {
        return None;
    }
    let [x, _, width, _] = state.split_rect;
    let Some(current) = state.browser.displayed_split() else {
        // A single page splits on the half the tab is dropped over.
        let side = usize::from(point[0] >= x + width / 2.0);
        return state.browser.split_partner(id).map(|_| side);
    };
    let panes = current.panes();
    let side = current.pane_at(state.split_rect, point)?;
    // Where the grown layout's new pane overlaps a pane, the middle of that pane still replaces
    // it and only its edges add a pane.
    let [x, y, width, height] = current.pane_rect(state.split_rect, side);
    let edge = PaneDrop::at([(point[0] - x) / width, (point[1] - y) / height]) != PaneDrop::Swap;
    if panes.len() < state.browser.split_limit(current.tabs())
        && !panes.contains(&Some(id))
        && !panes.contains(&None)
        && edge
        && current.grown().pane_at(state.split_rect, point) == Some(panes.len())
    {
        return Some(panes.len());
    }
    (panes[side] != Some(id)).then_some(side)
}
