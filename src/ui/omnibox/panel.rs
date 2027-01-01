// SPDX-License-Identifier: GPL-3.0-only

//! The omnibox panel, centred or expanding from the compact toolbar.

use super::editor::{editor, leading};
use super::results::{PANEL_RADIUS, results};
use crate::app::AppState;
use crate::omnibox::Scope;
use crate::ui::components::anchored_panel::{AnchoredPanel, place};
use crate::ui::theme::{self, Theme};
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, col, el, icon, row, text};

pub(in crate::ui) fn compact_editor(state: &AppState) -> bool {
    state.compact_toolbar()
        && state.browser.fullscreen_tab().is_none()
        && state.browser.peek.is_none()
        && state.tab_switcher.is_none()
        && state.omnibox.open
        && state.omnibox.mode == crate::omnibox::Mode::Current
}

impl AppState {
    fn omnibox_header(&self, scope: Scope, count: usize) -> (f32, Option<&str>) {
        let height = if compact_editor(self) {
            theme::COMPACT_FIELD_HEIGHT
        } else if count == 0 {
            theme::OMNIBOX_COMPACT_INPUT_HEIGHT
        } else {
            theme::OMNIBOX_INPUT_HEIGHT
        };
        if count > 0 {
            return (height, None);
        }
        let status = match scope {
            Scope::Bookmarks => Some("No matching bookmarks"),
            Scope::Commands => Some("No matching commands"),
            Scope::All | Scope::Engine => self.address_error.as_deref(),
        };
        (height, status)
    }

    pub(crate) fn omnibox_panel_height(&self, scope: Scope, count: usize) -> f32 {
        let (input, status) = self.omnibox_header(scope, count);
        if count == 0 {
            return input + status.map_or(0.0, |_| theme::OMNIBOX_ROW_HEIGHT);
        }
        let pitch = super::results::row_height(self) + theme::OMNIBOX_ROW_GAP;
        let rows = count as f32 * pitch - theme::OMNIBOX_ROW_GAP;
        input + rows.min(self.omnibox.results_limit.get())
    }
}

pub(crate) fn view(state: &AppState, cx: &mut Cx<AppState>, theme: &Theme, frontmost: bool) -> El {
    let place = place("omnibox-place");
    if !state.omnibox.open || compact_editor(state) {
        return place;
    }

    let anchor =
        AnchoredPanel::new(state, cx, "omnibox-panel", frontmost).with_radius(PANEL_RADIUS);
    let panel = editor_panel(state, cx, theme, &anchor, anchor.raised_surface(theme));
    anchor.float(cx, theme, "omnibox-dim", state.omnibox.mode, place, panel)
}

pub(super) fn editor_panel(
    state: &AppState,
    cx: &Cx<AppState>,
    theme: &Theme,
    anchor: &AnchoredPanel,
    panel: El,
) -> El {
    let reduced_motion = cx.is_reduced_motion();
    let suggestions = state.suggestions();
    let (input_height, status) = state.omnibox_header(state.omnibox.scope, suggestions.len());
    let input = row()
        .key("omnibox-input-row")
        .w_full()
        .h(input_height)
        .px(theme::ROW_PADDING)
        .gap(theme::ROW_GAP)
        .center_y()
        .child(leading(state, theme, reduced_motion).unwrap_or_else(|| {
            el().w(theme::OMNIBOX_GLYPH_WIDTH)
                .center()
                .a11y_hidden()
                .child(
                    icon(&crate::ui::icons::SEARCH, theme::OMNIBOX_SEARCH_ICON).color(theme.icon),
                )
        }))
        .child(editor(state, &suggestions, theme, theme.text_muted));

    let status = status.map(|message| {
        row()
            .key("omnibox-status")
            .w_full()
            .h(theme::OMNIBOX_ROW_HEIGHT)
            .px(theme::ROW_PADDING)
            .center_y()
            .child(text(message).font(type_::LABEL).color(theme.text_muted))
    });
    let results_limit = anchor.list_limit(if compact_editor(state) {
        input_height
    } else {
        theme::OMNIBOX_INPUT_HEIGHT
    });
    let results = results(state, &suggestions, theme, results_limit, reduced_motion);

    // Rows change at once while the panel's height eases around them.
    let contents = col()
        .key("omnibox-contents")
        .w_full()
        .clip_soft(0.0)
        .child(input)
        .child(results.instant_changes())
        .children(status);
    panel
        .preserve_focus_on_press(true)
        .modal_tx(true, |state: &mut AppState, tx| {
            state.omnibox.close();
            tx.focus(crate::ui::VIEWPORT, false);
        })
        // A click outside, on a sidebar tab say, closes the omnibox and still lands.
        .modal_primary_repost(true)
        .role("dialog")
        .label(match state.omnibox.scope {
            Scope::All => "Search and navigation",
            Scope::Bookmarks => "Search bookmarks",
            Scope::Commands => "Command palette",
            Scope::Engine => "Search with one engine",
        })
        .child(contents)
}
