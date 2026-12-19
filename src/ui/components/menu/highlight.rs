// SPDX-License-Identifier: GPL-3.0-only

//! Tracks the menu row under the pointer or keyboard focus for animated icons.

use elaris_ui::{El, Tx};

use crate::app::AppState;

const POINTER_HIGHLIGHT_POLL_DELAY: std::time::Duration = std::time::Duration::from_millis(17);

/// The row-key prefix for the open menu, or "" when none is open.
pub(crate) fn scope(state: &AppState) -> &'static str {
    if state.context_menu().is_some() {
        "sidebar-context-menu-item"
    } else if state.page_menu.open() {
        "page-context-menu-item"
    } else if state.bookmarks.sidebar_menu {
        "bookmarks-sidebar-menu-item"
    } else if !state.bookmarks.open_folders.is_empty() {
        // Each bar folder's menu is keyed by its folder.
        "bookmark-folder-"
    } else if state.bookmarks.row_menu.is_some() {
        "bookmarks-menu-"
    } else if state
        .bookmarks
        .editor
        .as_ref()
        .is_some_and(|editor| editor.folder_menu_open)
    {
        "bookmark-editor-folder-item"
    } else if state.translate_menu.is_some() {
        "translate-menu-item"
    } else {
        ""
    }
}

/// Moves the highlight when a pointer row's delay expires or keyboard focus changes.
pub(crate) fn poll(state: &mut AppState, tx: &mut Tx) -> bool {
    let scope = scope(state);
    if scope.is_empty() {
        state.context_menu_focus = None;
        state.context_menu_hover = None;
        let cleared = state.context_menu_highlight.take().is_some();
        if cleared {
            tx.animated();
        }
        return cleared;
    }
    let focused = tx
        .focused()
        .filter(|key| key.starts_with(scope))
        .map(str::to_owned);
    let next = match state.context_menu_hover.take() {
        Some((hovered, at)) if focused.as_deref() == Some(hovered.as_str()) => {
            state.context_menu_focus = focused.clone();
            if tx.clock() < at {
                state.context_menu_hover = Some((hovered, at));
                return false;
            }
            Some(hovered)
        }
        Some((_, _)) if focused != state.context_menu_focus => {
            state.context_menu_focus = focused.clone();
            focused
        }
        Some((hovered, at)) if tx.clock() < at => {
            state.context_menu_hover = Some((hovered, at));
            return false;
        }
        Some((hovered, _)) => Some(hovered),
        None if focused.is_some() && focused != state.context_menu_focus => {
            state.context_menu_focus = focused.clone();
            focused
        }
        None => return false,
    };
    if next == state.context_menu_highlight {
        return false;
    }
    state.context_menu_highlight = next;
    tx.animated();
    true
}

/// Pointer entry moves the highlight on a short delayed poll so an accompanying pointer-focus
/// change can commit first; a context menu opts this element out of the popover's instant layout.
pub(super) fn hover_row(state: &mut AppState, key: &str, inside: bool, tx: &mut Tx) {
    let scope = scope(state);
    if inside
        && !scope.is_empty()
        && key.starts_with(scope)
        && state.context_menu_highlight.as_deref() != Some(key)
    {
        let at = tx.clock() + POINTER_HIGHLIGHT_POLL_DELAY.as_secs_f64();
        state.context_menu_hover = Some((key.to_owned(), at));
        tx.live_only();
        tx.wake_after(POINTER_HIGHLIGHT_POLL_DELAY);
    }
}

/// Leaving the panel clears the pointer's highlight.
pub(crate) fn track(panel: El) -> El {
    panel.on_hover_change(|state: &mut AppState, inside, tx| {
        if !inside {
            state.context_menu_hover = None;
            if state.context_menu_highlight.take().is_some() {
                tx.animated();
            }
        }
    })
}
