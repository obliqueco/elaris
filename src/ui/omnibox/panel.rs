// SPDX-License-Identifier: GPL-3.0-only

//! The centred omnibox panel.

use super::editor::{editor, leading};
use super::results::{PANEL_RADIUS, results};
use crate::app::AppState;
use crate::omnibox::Scope;
use crate::ui::components::anchored_panel::AnchoredPanel;
use crate::ui::theme::{self, Theme};
use elaris_ui::tok::type_;
use elaris_ui::{Cx, El, el, icon, row, text};

pub(crate) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    frontmost: bool,
) -> Option<El> {
    if !state.omnibox.open {
        return None;
    }

    let reduced_motion = cx.is_reduced_motion();
    let suggestions = state.suggestions();
    let input = row()
        .key("omnibox-input-row")
        .w_full()
        .h(if suggestions.is_empty() {
            theme::OMNIBOX_COMPACT_INPUT_HEIGHT
        } else {
            theme::OMNIBOX_INPUT_HEIGHT
        })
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
        .child(editor(state, &suggestions, theme));

    // Only something worth saying takes a line under the input; the keys speak for themselves.
    let status = match suggestions.len() {
        0 if state.omnibox.scope == Scope::Bookmarks => Some("No matching bookmarks"),
        0 if state.omnibox.scope == Scope::Commands => Some("No matching commands"),
        0 => state.address_error.as_deref(),
        _ => None,
    }
    .map(|message| {
        row()
            .key("omnibox-status")
            .w_full()
            .h(theme::OMNIBOX_ROW_HEIGHT)
            .px(theme::ROW_PADDING)
            .center_y()
            .child(text(message).font(type_::LABEL).color(theme.text_muted))
    });
    let anchor =
        AnchoredPanel::new(state, cx, "omnibox-panel", frontmost).with_radius(PANEL_RADIUS);
    let results_limit = anchor.list_limit(theme::OMNIBOX_INPUT_HEIGHT);
    let results = results(state, &suggestions, theme, results_limit);

    let panel = anchor
        .surface(theme)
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
        .child(input)
        .child(results)
        .children(status);

    // Keep the scrim stationary so the glass samples the page throughout the reveal.
    let panel = if state.omnibox.from_compact_launcher {
        panel.transition(theme::overlay_reveal(reduced_motion))
    } else {
        panel
    };
    Some(anchor.wrap(cx, theme, "omnibox-scrim", panel))
}
