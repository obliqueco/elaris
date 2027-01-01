// SPDX-License-Identifier: GPL-3.0-only

//! A split's item in the sidebar's pinned and regular lists: its panes joined in one row.

use elaris_ui::{El, row};

use crate::app::AppState;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::components::hover_highlight;
use crate::ui::components::surface;
use crate::ui::split_tabs::{self, SplitItem};
use crate::ui::tab_name;
use crate::ui::theme::{self, Theme};

use super::icon::row_leading;
use super::row::TabLook;

/// How a pane shows in its split's row.
#[derive(Clone, Copy)]
struct Pane {
    /// The split is on screen.
    shown: bool,
    /// The pane leads the split.
    focused: bool,
    /// Only the pane's icon shows.
    folded: bool,
}

/// The part of a split's row that shows `tab`.
fn pane_row(state: &AppState, tab: &Tab, look: &TabLook, pane: Pane, theme: &Theme) -> El {
    let (id, active) = (look.id, look.active);
    let leading = if pane.folded {
        let icon = split_tabs::badged_icon(state, tab, active, theme::ICON, theme);
        row_leading(icon, look.speaker, id, active, theme)
    } else {
        look.leading(theme)
    };
    let renaming = tab_name::renaming(state, id);
    let title = if renaming {
        tab_name::field(state, id, theme)
    } else {
        look.name(theme, true)
    };
    let title = title
        .opacity(if pane.folded { 0.0 } else { 1.0 })
        .opacity_motion(theme::spatial_motion(
            state.reduced_motion(),
            theme::TAB_PRESENCE_MOTION,
        ));
    let end = if pane.folded {
        split_tabs::folded_close(state, tab, theme)
    } else {
        look.end(theme)
    };
    let mut row = look.frame(leading, title, end, theme);
    if pane.focused {
        row = row.fill(if pane.shown {
            theme.address_field
        } else {
            theme.tab_drag
        });
    }
    look.actions(row, renaming, pane.folded.then(|| tab.label()))
}

/// The row of a split `width` wide, which is less inside a folder's indent.
pub(super) fn view(
    state: &AppState,
    section: TabSection,
    item: &SplitItem,
    index: usize,
    count: usize,
    width: f32,
    theme: &Theme,
) -> El {
    let panes = item.panes.clone();
    let record = move |state: &mut AppState, rect, tx: &mut elaris_ui::Tx| {
        if state.tab_drag.record_group_rect(section, &panes, rect) {
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
            tx.wake_after(std::time::Duration::ZERO);
        } else {
            tx.live_only();
        }
    };
    let n = item.panes.len();
    let width = width - 2.0 * theme::SPLIT_INSET - (n - 1) as f32 * theme::SPLIT_PANE_GAP;
    // The sidebar has room for titles, so a split off screen never rests to bare icons.
    let fold = split_tabs::fold(state.settings.split_all_titles, item.shown, true, width, n);
    let reorder = theme::spatial_motion(state.reduced_motion(), theme::TAB_REORDER_MOTION);
    let active = state.browser.active_tab().map(|tab| tab.id());
    let group = row()
        .key(item.key())
        .w_full()
        .h(theme::ROW_HEIGHT)
        .gap(theme::SPLIT_PANE_GAP)
        .px(theme::SPLIT_INSET)
        .center_y()
        .position_in_set(index + 1, count)
        .radius(theme::ROW_RADIUS)
        .continuous_corners()
        .on_layout_tx(record);
    let mut group = surface::split_tab(group, item.shown, theme);
    if item.panes.iter().all(|id| state.tab_drag.is_hidden(*id)) {
        group = group.layer_opacity(0.);
    }
    let lit = |id: TabId| {
        id == item.focus || hover_highlight::hovered(state, &format!("tab-{}", id.raw()))
    };
    let mut previous = None;
    for (offset, id) in item.panes.iter().copied().enumerate() {
        let Some(tab) = state.browser.tab(id) else {
            continue;
        };
        let folded = fold.folds(id, item.focus) && state.renaming_tab != Some(id);
        let look = TabLook::of(state, tab, section, Some(id) == active);
        let mut pane = pane_row(
            state,
            tab,
            &look,
            Pane {
                shown: item.shown,
                focused: id == item.focus,
                folded,
            },
            theme,
        )
        .h(theme::ROW_HEIGHT - 2.0 * theme::SPLIT_INSET)
        .radius(theme::ROW_RADIUS - theme::SPLIT_INSET)
        .min_w(0.0)
        .position_in_set(offset + 1, n)
        .motion(reorder)
        .animate_layout();
        pane = if folded {
            let width = split_tabs::folded_width(tab);
            pane.w(width).min_w(width).grow(0.0)
        } else {
            pane.w(0.0).grow(1.0)
        };
        if let Some(previous) = previous {
            pane = pane.child(split_tabs::separator(
                state,
                !lit(previous) && !lit(id),
                theme::ROW_PADDING,
                theme,
            ));
        }
        previous = Some(id);
        group = group.child(pane);
    }
    group
}

/// Whether the marker should appear on a tab of the split on screen that sits apart from its
/// other panes, so no joined item shows the split.
pub(super) fn marked(state: &AppState, id: TabId) -> bool {
    split_tabs::scattered(state, id)
}

/// A short bar along a favourite tile's foot, or down a tab row's leading edge, that marks a tab
/// shown in the split.
pub(super) fn marker(id: TabId, active: bool, tile: bool, theme: &Theme) -> El {
    let bar = theme::SPLIT_MARKER_THICKNESS;
    let mark = elaris_ui::el()
        .key(format!("split-tab-marker-{}", id.raw()))
        .radius(bar / 2.0)
        .fill(if active {
            theme.accent
        } else {
            theme.text_muted
        });
    let lane = if tile {
        row()
            .pin(Some(0.0), None, Some(0.0), Some(bar))
            .justify_center()
            .child(mark.size(theme::ICON, bar))
    } else {
        elaris_ui::col()
            .pin(Some(bar), Some(0.0), None, Some(0.0))
            .justify_center()
            .child(mark.size(bar, theme::ICON))
    };
    lane.inert().a11y_hidden()
}
