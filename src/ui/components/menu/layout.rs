// SPDX-License-Identifier: GPL-3.0-only

//! The registered browser layout presets shared by the sidebar menus.

use elaris_core::settings::{BookmarksBar, LAYOUT_PRESETS};
use elaris_ui::Tx;

use crate::app::AppState;

use super::{Menu, MenuItem, Submenu};

pub(crate) fn layout_presets(state: &AppState, menu: Menu, close: fn(&mut AppState)) -> Menu {
    menu.submenu("Browser Layout", presets(state, close))
        .submenu("Show Bookmarks Bar", bookmarks(state, close))
}

pub(crate) fn layout_tools(state: &AppState, tools: Submenu, close: fn(&mut AppState)) -> Submenu {
    tools
        .separator()
        .group_label("Browser Layout")
        .items(presets(state, close))
        .separator()
        .group_label("Show Bookmarks Bar")
        .items(bookmarks(state, close))
}

fn presets(state: &AppState, close: fn(&mut AppState)) -> impl Iterator<Item = MenuItem> {
    LAYOUT_PRESETS.iter().map(move |preset| {
        let id = preset.id;
        MenuItem::new(preset.label)
            .checked(state.layout_preset() == Some(id))
            .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                state.open_menu_submenu = None;
                close(state);
                state.set_layout_preset(id);
                // Apply the new viewport once, without intermediate page sizes.
                tx.instant();
            })
    })
}

fn bookmarks(state: &AppState, close: fn(&mut AppState)) -> impl IntoIterator<Item = MenuItem> {
    let toggle = state.toggled_bookmarks_bar();
    BookmarksBar::ALL.map(|mode| {
        let item = MenuItem::new(mode.label())
            .checked(state.settings.bookmarks_bar == mode)
            .on_select(move |state: &mut AppState| {
                state.open_menu_submenu = None;
                close(state);
                state.set_bookmarks_bar(mode);
            });
        if mode == toggle {
            item.shortcut_of(crate::shortcuts::Shortcut::ToggleBookmarksBar)
        } else {
            item
        }
    })
}
