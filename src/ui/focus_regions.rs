// SPDX-License-Identifier: GPL-3.0-only

//! F6 and Shift+F6 move keyboard focus between the window's regions: the toolbar, the tabs and
//! the page, in the order Tab walks them. Tab only walks the page once the page has focus, so without this a keyboard user
//! cannot leave a web page for the browser's own controls except through the address bar.
//!
//! The cycle never reaches a region that is not shown, and it leaves modal surfaces
//! to their own keys.

use crate::shortcuts::{self, Shortcut};
use elaris_ui::{KeyEvent, Tx};

use super::sidebar::tabs;
use crate::app::AppState;

/// The toolbar control focus lands on: always present, and always enabled.
const TOOLBAR_ENTRY: &str = "reload";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Region {
    Tabs,
    Toolbar,
    Page,
}

pub(crate) fn capture(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if state.setup.is_some() || state.shortcut_recorder.recording.is_some() {
        return false;
    }
    state.claim_keybindings();
    match shortcuts::shortcut(event, tx) {
        Some(Shortcut::FocusNextRegion) => cycle(state, false, tx),
        Some(Shortcut::FocusPreviousRegion) => cycle(state, true, tx),
        _ => false,
    }
}

pub(crate) fn cycle(state: &AppState, backwards: bool, tx: &mut Tx) -> bool {
    if state.omnibox.open || tx.has_window_modal() {
        return false;
    }
    let regions = regions(state);
    let here = tx.focused().map(|key| classify(state, key));
    let target = next(&regions, here, backwards);
    if let Some((region, key)) = target {
        if *region == Region::Tabs
            && let Some(tab) = state.browser.active_tab()
        {
            if let Some(folder) = tabs::covering_folder(state, tab) {
                tabs::reveal_folder(state, folder, tx);
                tx.focus_when_shown(tabs::folder_key(folder), true);
            } else {
                tabs::reveal_tab(state, tab, tx);
                tx.focus_when_shown(key.clone(), true);
            }
            return true;
        }
        // The ring shows for the chrome, where the keyboard has just arrived; a page draws its own.
        tx.focus(key.clone(), *region != Region::Page);
    }
    true
}

/// The regions on screen, in the order F6 visits them, each with the key focus lands on.
fn regions(state: &AppState) -> Vec<(Region, String)> {
    let mut regions = Vec::new();
    if !state.toolbar_hidden() {
        regions.push((Region::Toolbar, TOOLBAR_ENTRY.to_owned()));
    }
    if let Some(tab) = state.browser.active_tab()
        && (state.horizontal_tabs() || !state.sidebar.collapsed)
    {
        regions.push((Region::Tabs, tabs::tab_key(state, tab.id(), tab.section())));
    }
    regions.push((
        Region::Page,
        super::viewport::page_focus_key(&state.browser).to_owned(),
    ));
    regions
}

/// The region `key` belongs to. Anything that is not the page or a tab control (the toolbar's
/// buttons, the find bar) is taken for the toolbar, so the next press reaches the page.
fn classify(state: &AppState, key: &str) -> Region {
    if key == super::viewport::page_focus_key(&state.browser) {
        Region::Page
    } else if key.starts_with("tab-")
        || key.starts_with("horizontal-tab-")
        || key.starts_with("favourite-")
        || key.starts_with("folder-")
        || key.starts_with("audio-")
        || key.starts_with("pinned-back-")
        || key == "omnibox-launcher"
        || key == "new-tab"
    {
        Region::Tabs
    } else {
        Region::Toolbar
    }
}

/// The region after `here` going forward, or before it going backward, wrapping. With focus
/// nowhere, forward starts at the first region and backward at the last.
fn next(
    regions: &[(Region, String)],
    here: Option<Region>,
    backward: bool,
) -> Option<&(Region, String)> {
    let len = regions.len();
    let position = here.and_then(|here| regions.iter().position(|(region, _)| *region == here));
    let index = match (position, backward) {
        (Some(at), false) => (at + 1) % len,
        (Some(at), true) => (at + len - 1) % len,
        (None, false) => 0,
        (None, true) => len.checked_sub(1)?,
    };
    regions.get(index)
}

/// The focus keys of the regions F6 would visit, for tests of what is skipped.
#[cfg(test)]
pub(crate) fn regions_for_test(state: &AppState) -> Vec<String> {
    regions(state).into_iter().map(|(_, key)| key).collect()
}
