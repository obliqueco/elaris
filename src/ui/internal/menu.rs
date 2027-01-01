// SPDX-License-Identifier: GPL-3.0-only

//! The context menu for native pages: navigation, the page's own actions, and shortcuts to the
//! other internal pages.

use crate::ui::components::menu::{Menu, MenuItem, context_menu as menu};
use elaris_ui::{El, Icon, PointerPress, Tx, el};

use crate::app::{self, AppState};
use crate::tab::TabId;
use crate::ui::icons;
use crate::ui::theme::Theme;
use elaris_session::internal::InternalPage;

use crate::ui::viewport::menu::{KEY, page_style, with_header};

/// Internal pages the menu links to, except the one it is on.
type Open = fn(&mut AppState, &mut Tx);

const SHORTCUTS: [(InternalPage, &str, Open, Option<&Icon>); 4] = [
    (InternalPage::Settings, "Settings", app::open_settings, None),
    (
        InternalPage::History,
        "History",
        app::open_history,
        Some(&icons::HISTORY),
    ),
    (
        InternalPage::Bookmarks,
        "Bookmarks",
        app::open_bookmarks,
        None,
    ),
    (
        InternalPage::TaskManager,
        "Task Manager",
        app::open_task_manager,
        None,
    ),
];

/// Builds the menu for the internal page in tab `id`, opened at `point`.
pub(crate) fn context_menu(
    state: &AppState,
    id: TabId,
    point: PointerPress,
    theme: &Theme,
    layer: &mut Vec<El>,
) {
    let Some(tab) = state.browser.active_tab().filter(|tab| tab.id() == id) else {
        return;
    };
    let Some(route) = &tab.internal else {
        return;
    };
    let current = route.page();
    let window_height = crate::ui::window::size(state)[1];
    let mut menu = with_header(
        state,
        menu(KEY, el(), Some(point), window_height)
            .native(move |state| state.page_menu.internal_at(id, point))
            .on_close(|state: &mut AppState| state.dismiss_page_menu()),
        tab,
        theme,
        tab.can_go_back,
    );

    let mut sections: Vec<Vec<MenuItem>> = Vec::new();
    if let Some(page) = current {
        sections.push(
            super::page(page)
                .actions
                .iter()
                .map(|action| item(id, action.label, action.run).disabled(!(action.enabled)(state)))
                .collect(),
        );
    }

    // The route, not the page, so a section and `?q=` filter survive, as in the address bar.
    let address = route.address();
    sections.push(vec![
        item(id, "Copy Page Address", move |_, tx| tx.copy(&address)).icon(&icons::COPY),
    ]);

    sections.push(
        SHORTCUTS
            .into_iter()
            .filter(|(page, ..)| Some(*page) != current)
            .map(|(_, label, open, icon)| {
                let entry = item(id, label, open);
                match icon {
                    Some(icon) => entry.icon(icon),
                    None => entry,
                }
            })
            .collect(),
    );

    menu = page_style(join(menu, sections).separator(), state, id);
    menu.build(state, theme, layer);
}

/// Adds each non-empty section, with a separator between neighbours.
fn join(mut menu: Menu, sections: Vec<Vec<MenuItem>>) -> Menu {
    let mut first = true;
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !first {
            menu = menu.separator();
        }
        first = false;
        for entry in section {
            menu = menu.item(entry);
        }
    }
    menu
}

/// An item that acts only while its tab is still the active one, then closes the menu.
fn item(id: TabId, label: &str, action: impl Fn(&mut AppState, &mut Tx) + 'static) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |state: &mut AppState, tx| {
        state.dismiss_page_menu();
        if state.browser.active_tab().is_some_and(|tab| tab.id() == id) {
            action(state, tx);
        }
    })
}
