// SPDX-License-Identifier: GPL-3.0-only

//! A tab's name field. It takes the place of the title where the tab shows one, and sits in a
//! small card under the tab where the tab shows only its icon.

use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{Cx, El, Key, row, text_input};

use crate::app::AppState;
use crate::app::tab_rename::rename_key;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui::components::surface;
use crate::ui::components::widgets::block_pointer;
use crate::ui::theme::{self, Theme};

const CARD_WIDTH: f32 = 220.0;
const EDGE: f32 = space::S3;
const GAP: f32 = space::S2;

/// The field. Return or leaving it saves the name; Escape keeps the old one. Return and Escape
/// give focus back to the tab.
pub(in crate::ui) fn field(state: &AppState, tab: TabId, theme: &Theme) -> El {
    text_input(&state.tab_name_input, type_::BODY)
        .key(rename_key(tab))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .label("Tab name")
        .on_edit(|state: &mut AppState| &mut state.tab_name_input)
        .on_input_key(move |state: &mut AppState, event, tx| {
            match event.key {
                Key::Enter => state.commit_tab_rename(),
                Key::Escape => state.cancel_tab_rename(),
                _ => return false,
            }
            // Back to the tab, which a card's field leaves for the page otherwise. The ring
            // shows only when the keys opened the field.
            if let Some(found) = state.browser.tab(tab) {
                let key = crate::ui::sidebar::tabs::tab_key(state, tab, found.section());
                crate::ui::reveal_tab(state, found, tx);
                tx.focus_when_shown(key, tx.focus_visible());
            }
            true
        })
        .on_focus_change(move |state: &mut AppState, focused, _| {
            // Another tab's rename may have taken the field state as focus moved there.
            if !focused && state.renaming_tab == Some(tab) {
                state.commit_tab_rename();
            }
        })
}

/// Whether `id` has its name field open.
pub(in crate::ui) fn renaming(state: &AppState, id: TabId) -> bool {
    state.renaming_tab == Some(id)
}

/// Whether `tab` shows its title, so its name field goes in place of the title. A split's
/// folded pane unfolds while it is renamed.
pub(in crate::ui) fn inline(state: &AppState, tab: &Tab) -> bool {
    if state.horizontal_tabs() {
        crate::ui::horizontal_tabs::full_tab(state, tab.section())
            && state
                .tab_drag
                .tab_rect(tab.id())
                .is_none_or(|rect| !crate::ui::horizontal_tabs::icon_only(tab, rect[2]))
    } else {
        tab.section() != TabSection::Favourite && !crate::ui::sidebar::tabs::tiled(state, tab)
    }
}

fn card_tab(state: &AppState) -> Option<&Tab> {
    let tab = state.browser.tab(state.renaming_tab?)?;
    (!inline(state, tab)).then_some(tab)
}

/// A neighbouring tab's tooltip can cover the card. An inline field affects only its own tab.
pub(in crate::ui) fn allows_tooltip(state: &AppState, id: TabId) -> bool {
    !renaming(state, id) && card_tab(state).is_none()
}

/// The card holding the name field of a tab that shows only its icon, under that tab.
pub(super) fn card(state: &AppState, cx: &mut Cx<AppState>, theme: &Theme) -> Option<El> {
    let tab = card_tab(state)?;
    let id = tab.id();
    let anchor = crate::ui::sidebar::tabs::tab_key(state, id, tab.section());
    let anchor = cx.window_layout(&anchor)?;
    let window: [f32; 2] = cx.window_size().into();
    let width = CARD_WIDTH.min((window[0] - 2.0 * EDGE).max(0.0));
    let x =
        (anchor[0] + (anchor[2] - width) / 2.0).clamp(EDGE, (window[0] - EDGE - width).max(EDGE));
    let height = theme::ROW_HEIGHT + 2.0 * space::S1;
    let y = card_y(anchor, window[1], height);
    Some(block_pointer(
        surface::popover(row(), radius::LG, theme.overlay_panel, theme)
            .key("tab-name-card")
            .absolute(x, y)
            .w(width)
            .h(height)
            .px(space::S3)
            .center_y()
            .role("dialog")
            .label("Rename tab")
            .child(field(state, id, theme)),
    ))
}

/// The card's top: under the tab, or over it when the window ends first, and always inside it.
fn card_y(anchor: [f32; 4], window_h: f32, height: f32) -> f32 {
    let below = anchor[1] + anchor[3] + GAP;
    let y = if below + height + EDGE <= window_h {
        below
    } else {
        anchor[1] - GAP - height
    };
    y.min(window_h - EDGE - height).max(EDGE)
}
