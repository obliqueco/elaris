// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, Cx, El, GAP, LABELS, PADDING, THUMBNAIL_ASPECT, Tab};
use crate::ui::{horizontal_tabs, sidebar, theme};
use elaris_ui::{Align, Side, tok::space};

const WIDTH: f32 = 266.0;
const MIN_WIDTH: f32 = 250.0;
const EDGE: f32 = space::S3;

pub(super) struct Placement {
    key: String,
    side: Side,
    gap: f32,
    width: f32,
    pub(super) media_height: f32,
}

impl Placement {
    pub(super) fn for_tab(state: &AppState, cx: &Cx<AppState>, tab: &Tab) -> Option<Self> {
        let key = sidebar::tabs::tab_key(state, tab.id(), tab.section());
        let (w, h) = cx.window_size();
        let max_width = WIDTH.min((w - 2.0 * EDGE).max(0.0));
        let (side, gap, width, top) = if state.horizontal_tabs() {
            let [left, _, strip, _] = cx.layout(horizontal_tabs::SCROLL)?;
            let bottom = cx.window_layout_with(&key, move |[x, y, width, height]| {
                (x < left + strip && x + width > left).then_some(y + height)
            })??;
            (Side::Bottom, GAP, max_width, bottom + GAP)
        } else {
            let [x, width] = cx.window_layout_with(&key, |[x, _, w, _]| [x, w])?;
            let [sidebar_left, sidebar_right] =
                cx.layout_with("sidebar", |[x, _, w, _]| [x, x + w])?;
            let right_gap = (sidebar_right - (x + width)).max(0.0) + GAP;
            let right_space = w - EDGE - x - width - right_gap;
            let left_gap = if state.sidebar_on_right() && x >= sidebar_left {
                x - sidebar_left + GAP - theme::SIDEBAR_PAGE_PADDING
            } else {
                GAP
            };
            if right_space >= MIN_WIDTH {
                (Side::Right, right_gap, WIDTH.min(right_space), EDGE)
            } else if x - left_gap - max_width >= EDGE {
                (Side::Left, left_gap, max_width, EDGE)
            } else {
                (Side::Bottom, GAP, max_width, EDGE)
            }
        };
        let aspect = THUMBNAIL_ASPECT.0 as f32 / THUMBNAIL_ASPECT.1 as f32;
        let media_height = ((width - 2.0 * PADDING).max(0.0) / aspect)
            .min((h - top - EDGE - 2.0 * PADDING - GAP - LABELS).max(0.0));
        Some(Self {
            key,
            side,
            gap,
            width,
            media_height,
        })
    }

    pub(super) fn place(self, card: El) -> El {
        card.w(self.width)
            .anchored_fit(self.key, self.side, Align::Center, self.gap)
            .popup_window()
            .anchored_unscaled()
    }
}
