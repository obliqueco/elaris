// SPDX-License-Identifier: GPL-3.0-only

//! The omnibox panel, centred or expanding from the compact toolbar.

use super::editor::{editor, leading};
use super::results::{DROPDOWN_RADIUS, PANEL_RADIUS, results};
use crate::app::AppState;
use crate::omnibox::Scope;
use crate::ui::components::anchored_panel::{AnchoredPanel, place};
use crate::ui::theme::{self, Theme};
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, col, el, icon, row, text};

pub(in crate::ui) fn compact_editor(state: &AppState) -> bool {
    state.compact_toolbar()
        && state.browser.fullscreen_tab().is_none()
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
    if !state.omnibox.open {
        return place;
    }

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
    let compact = compact_editor(state);
    let (anchor, place) = if compact {
        let width = cx.window_size().0;
        let [left, y, room, _] = cx
            .window_layout("compact-toolbar-slot")
            .unwrap_or([0.0, 0.0, width, 0.0]);
        let top = y
            + state.page_inset()
            + (theme::COMPACT_TOOLBAR_HEIGHT - theme::COMPACT_FIELD_HEIGHT) / 2.0;
        let anchor = AnchoredPanel::at_top(state, cx, "omnibox-panel", frontmost, top)
            .with_radius(DROPDOWN_RADIUS);
        let place = place
            .pt(top)
            .pl(left + theme::ROW_PADDING)
            .pr((width - left - room).max(0.0) + theme::ROW_PADDING);
        (anchor, place)
    } else {
        (
            AnchoredPanel::new(state, cx, "omnibox-panel", frontmost).with_radius(PANEL_RADIUS),
            place,
        )
    };
    let results_limit = anchor.list_limit(if compact {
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
    // A matched crop centres the contents vertically until the surface reaches full height.
    let contents = if compact && !reduced_motion {
        contents.sequence(elaris_ui::Sequence::new(theme::COMPACT_OMNIBOX_REVEAL))
    } else {
        contents
    };
    let panel = anchor
        .raised_surface(theme)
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
        .child(contents);
    if compact {
        let panel = super::compact_morph(panel.max_w(theme::COMPACT_OMNIBOX_WIDTH));
        return place.child(anchor.host(cx, theme, panel));
    }
    anchor.float(cx, theme, "omnibox-dim", state.omnibox.mode, place, panel)
}
