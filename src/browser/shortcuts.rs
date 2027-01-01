// SPDX-License-Identifier: GPL-3.0-only

//! Window-level key routing, menu refresh and browser command execution.

use elaris_core::keybindings::{Chord, KeyBindings, lowercase};
use elaris_ui::{FileDialogOptions, Key, KeyEvent, Tx};

use crate::app::{self, AppState};
use crate::browser::Browser;
use crate::tab::{Tab, TabId, TabSection};
use crate::ui;
pub(crate) use elaris_commands::{
    Conflict, Shortcut, chord_keycaps, chord_label, command_list, conflicts, reserved_by,
    settings_list, title,
};

pub(crate) fn chord_of(event: &KeyEvent, base: Option<char>) -> Option<Chord> {
    let mods = event.mods;
    if cfg!(target_os = "macos") && mods.ctrl && (mods.cmd || mods.logo)
        || !cfg!(target_os = "macos") && mods.logo
    {
        return None;
    }
    // Off macOS, Alt types nothing of its own: AltGr, which does, never reports as Alt.
    let alt_only = !cfg!(target_os = "macos") && mods.alt && !mods.cmd && !mods.ctrl;
    let key = match &event.key {
        Key::Function(n @ 1..=19) if !mods.cmd && !mods.ctrl && !mods.alt && !mods.logo => {
            return Some(Chord::function(*n, mods.shift));
        }
        Key::Command(c) => *c,
        _ if !mods.cmd && !mods.ctrl && !alt_only => return None,
        Key::Tab => '\t',
        Key::PageUp => Chord::PAGE_UP,
        Key::PageDown => Chord::PAGE_DOWN,
        Key::Text(text) if (mods.ctrl || alt_only) && text.chars().count() == 1 => text
            .chars()
            .next()
            .filter(|c| !c.is_control() && !c.is_whitespace())?,
        _ => return None,
    };
    if alt_only {
        // A layout base is already unshifted. Only infer punctuation when it's missing.
        let key = match base {
            Some(c) if c.is_control() || c.is_whitespace() => return None,
            Some('+') => '=',
            Some(c) => lowercase(c),
            None => elaris_commands::typed_chord(key, mods.shift, false).key,
        };
        return Some(Chord::alt(key, mods.shift));
    }
    let mut chord = elaris_commands::typed_chord(key, mods.shift, mods.alt);
    chord.control = cfg!(target_os = "macos") && mods.ctrl;
    Some(chord)
}

pub(crate) fn menu_letter(event: &KeyEvent) -> Option<Chord> {
    if event.mods == Default::default()
        && let Key::Text(text) = &event.key
        && let [letter] = text.as_bytes()
        && letter.is_ascii_alphabetic()
    {
        Some(Chord::menu_letter(char::from(*letter)))
    } else {
        None
    }
}

pub(crate) fn shortcut(event: &KeyEvent, tx: &Tx) -> Option<Shortcut> {
    owner(chord_of(event, tx.key_base())?)
}

pub(crate) fn owner(chord: Chord) -> Option<Shortcut> {
    #[cfg(test)]
    {
        let overrides = installed();
        if !overrides.is_empty() {
            return elaris_commands::shortcut_with_overrides(&overrides, chord);
        }
    }
    elaris_commands::owner(chord)
}

/// The keymap of the process, and the window whose shortcuts it holds.
struct Installed {
    window: Option<u64>,
    overrides: KeyBindings,
}

thread_local! {
    static INSTALLED: std::cell::RefCell<Installed> = const {
        std::cell::RefCell::new(Installed {
            window: None,
            overrides: KeyBindings::new(),
        })
    };
}

#[cfg(test)]
pub(crate) fn installed() -> KeyBindings {
    INSTALLED.with_borrow(|installed| installed.overrides.clone())
}

pub(crate) fn extension_shortcut(browser: &Browser, event: &KeyEvent, tx: &Tx) -> bool {
    if shortcut(event, tx).is_some() {
        return false;
    }
    let Some((id, page)) = browser
        .input_page()
        .and_then(|id| Some((id, browser.page(id)?)))
        .filter(|(_, page)| page.engine.opened && browser.extensions_run_in(page))
    else {
        return false;
    };
    let Some(engine) = page
        .handle(&browser.engines)
        .filter(|_| browser.engine_error().is_none())
    else {
        return false;
    };
    let mods = event.mods;
    if !cfg!(target_os = "macos") && mods.logo {
        return false;
    }
    if !mods.cmd && !mods.ctrl && !mods.alt && !matches!(event.key, Key::Function(_)) {
        return false;
    }
    let mut key = String::new();
    if mods.alt {
        key.push_str("Alt+");
    }
    if mods.cmd {
        key.push_str("Ctrl+");
    }
    if cfg!(target_os = "macos") && mods.ctrl {
        key.push_str("MacCtrl+");
    }
    if mods.shift {
        key.push_str("Shift+");
    }
    let typed = match &event.key {
        Key::Command(c) => Some(*c),
        Key::Text(s) if s.chars().count() == 1 => s.chars().next(),
        _ => None,
    };
    if let Some(typed) = typed {
        let chord = elaris_commands::typed_chord(
            tx.key_base().filter(char::is_ascii).unwrap_or(typed),
            mods.shift,
            mods.alt,
        );
        if mods.cmd && (owner(chord).is_some() || reserved_by(chord).is_some()) {
            return false;
        }
        let Some(k) = elaris::ladybird::extension_character(chord.key) else {
            return false;
        };
        key.push_str(&k);
    } else {
        match event.key {
            Key::Function(n) => key.push_str(&format!("F{n}")),
            Key::Home => key.push_str("Home"),
            Key::End => key.push_str("End"),
            Key::PageUp => key.push_str("PageUp"),
            Key::PageDown => key.push_str("PageDown"),
            Key::Insert => key.push_str("Insert"),
            Key::Delete => key.push_str("Delete"),
            Key::Left => key.push_str("Left"),
            Key::Right => key.push_str("Right"),
            Key::Up => key.push_str("Up"),
            Key::Down => key.push_str("Down"),
            _ => return false,
        }
    }
    if !engine.has_extension_shortcut(&key) {
        return false;
    }
    if !tx.key_repeat() {
        browser.send(id, crate::engine::ViewCommand::ExtensionShortcut(key));
    }
    true
}

/// A message for each override that cannot be used.
pub(crate) fn keybinding_issues(overrides: &KeyBindings) -> Vec<String> {
    let issues = conflicts(overrides).into_iter();
    issues.map(|issue| issue.message).collect()
}

/// Makes `overrides` the process's keymap and updates the menu bar's key equivalents, for the
/// focused window or the one whose shortcuts the keymap already holds. Windows can show different
/// profiles, each with its own shortcuts, and keys go to the focused one.
pub(crate) fn follow_keybindings(window: u64, focused: bool, overrides: &KeyBindings) {
    let changed = INSTALLED.with_borrow_mut(|installed| {
        if !focused && installed.window.is_some_and(|holder| holder != window) {
            return false;
        }
        installed.window = Some(window);
        let changed = installed.overrides != *overrides;
        if changed {
            installed.overrides.clone_from(overrides);
        }
        changed
    });
    // Parallel tests share the process keymap and must leave the defaults installed.
    if !changed || cfg!(test) {
        return;
    }
    elaris_commands::install(overrides);
    #[cfg(target_os = "macos")]
    crate::platform::macos::menu::apply_key_equivalents();
}

fn accepts_menu_letter(state: &AppState, tx: &Tx) -> bool {
    state.shortcut_recorder.recording.is_none()
        && matches!(state.context_menu(), Some((Some(_), _)))
        && state.open_menu_submenu.is_none()
        && !tx.text_focused()
        && ui::viewport::ime_target(state, tx).is_none()
}

/// AppKit tracks the menu itself, so window key capture won't see these bindings.
pub(crate) fn native_menu_bindings(state: &AppState, tx: &Tx) -> Vec<(Shortcut, Chord)> {
    let Some((Some(tab), _)) = state.context_menu() else {
        return Vec::new();
    };
    if state.browser.private || state.is_mini() || state.shortcut_recorder.recording.is_some() {
        return Vec::new();
    }
    let actions = [
        (!state.hibernate_targets(None).is_empty()).then_some(Shortcut::SleepTab),
        (accepts_menu_letter(state, tx) && !state.hibernate_targets(Some(tab)).is_empty())
            .then_some(Shortcut::SleepTabMenu),
    ];
    let mut bindings = Vec::new();
    for action in actions.into_iter().flatten() {
        let configured = action
            .name()
            .and_then(|name| state.settings.keybindings.get(name));
        for chord in configured
            .into_iter()
            .flatten()
            .copied()
            .chain(action.default_chords())
        {
            if owner(chord) == Some(action) {
                bindings.push((action, chord));
            }
        }
    }
    bindings
}

pub(crate) fn capture(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    state.cancel_pending_bookmark_focus();
    if state.shortcut_recorder.recording.is_none()
        && event.mods.cmd
        && chord_of(event, tx.key_base()) == Some(Chord::new('q', false, false))
    {
        if !tx.key_repeat() {
            state.quit_shortcut(tx);
        }
        return true;
    }
    // A pointer menu can leave focus on the page. Give it the letter before the
    // page, while keeping typing in focused editors.
    if let Some(letter) = menu_letter(event)
        && accepts_menu_letter(state, tx)
    {
        state.claim_keybindings();
        if owner(letter) == Some(Shortcut::SleepTabMenu) {
            dispatch(state, Shortcut::SleepTabMenu, tx);
            return true;
        }
    }
    ui::focus_regions::capture(state, event, tx)
}

/// Rune's hook for keys nothing focused took: runs the shortcut the key is, if any.
pub(crate) fn on_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    state.claim_keybindings();
    if let Some(setup) = &state.setup {
        use crate::app::onboarding::Step::*;
        if event.key == Key::Tab && !(event.mods.cmd || event.mods.ctrl || event.mods.alt) {
            return false;
        }
        if tx.key_repeat() {
            return true;
        }
        if event.key == Key::Enter {
            if setup.step == Bookmarks && setup.transfer.is_none() {
                state.setup_confirm_import(tx);
                return true;
            }
            state.setup_step(
                match setup.step {
                    Welcome => Some(Look),
                    Look => Some(Preferences),
                    Preferences => Some(Bookmarks),
                    Bookmarks => Some(DefaultBrowser),
                    DefaultBrowser => None,
                },
                tx,
            );
        } else if event.key == Key::Escape {
            if let Some(setup) = state.setup.as_mut().filter(|setup| !setup.finishing) {
                setup.make_default = false;
            }
            state.setup_step(None, tx);
        }
        return true;
    }
    if event.key == Key::Escape && state.dismiss_element_picker(tx) {
        return true;
    }
    if event.key == Key::Escape && state.browser.exit_web_fullscreen() {
        return true;
    }
    if event.key == Key::Escape
        && (crate::app::detach::cancel(state) || state.cancel_tab_transfer())
    {
        state.cancel_tab_drag();
        tx.animated();
        tx.motion(ui::TAB_REORDER_MOTION);
        return true;
    }
    if event.key == Key::Escape && ui::peek::dismiss(state, tx) {
        return true;
    }
    if crate::ui::tab_switcher::cycle_key(state, event, tx) {
        return true;
    }
    if event.key == Key::Escape
        && (state.tab_drag.is_dragging() || crate::app::cross_window_drag::clear(state.window_id))
    {
        state.cancel_tab_drag();
        tx.animated();
        tx.motion(ui::TAB_REORDER_MOTION);
        return true;
    }
    if event.key == Key::Escape
        && let Some(side) = state.split_picker_side()
    {
        state.browser.cancel_split_picker(side);
        tx.focus(ui::viewport::focus_key(&state.browser), false);
        tx.animated();
        return true;
    }
    // A menu sits over the find bar, so it closes first.
    if event.key == Key::Escape && crate::ui::components::menu::escape(state) {
        return true;
    }
    if event.key == Key::Escape && state.find_open {
        state.close_find(tx);
        return true;
    }
    if crate::ui::site_permissions::escape(state, event) {
        return true;
    }
    if event.key == Key::Escape && state.toolbar_customize.is_some() {
        state.close_toolbar_customize(tx);
        return true;
    }
    if event.key == Key::Escape
        && !state.omnibox.open
        && let Some(id) = state.browser.active_tab().map(|tab| tab.id())
        && state.browser.exit_reader(id)
    {
        tx.focus(ui::viewport::focus_key(&state.browser), false);
        return true;
    }
    let Some(shortcut) = shortcut(event, tx) else {
        return extension_shortcut(&state.browser, event, tx);
    };
    dispatch(state, shortcut, tx);
    true
}

/// Runs a browser shortcut from either Rune's key hook or a native menu action.
pub(crate) fn dispatch(state: &mut AppState, shortcut: Shortcut, tx: &mut Tx) {
    dispatch_with_repeat(state, shortcut, tx.key_repeat(), tx);
}

/// Native menu actions can arrive without the originating key in the transaction.
pub(crate) fn dispatch_with_repeat(
    state: &mut AppState,
    shortcut: Shortcut,
    key_repeat: bool,
    tx: &mut Tx,
) {
    use crate::browser::peek::Destination;
    if key_repeat
        && !matches!(
            shortcut,
            Shortcut::NextTab
                | Shortcut::PreviousTab
                | Shortcut::PageNextTab
                | Shortcut::PagePreviousTab
                | Shortcut::PreviousSpace
                | Shortcut::NextSpace
                | Shortcut::FocusNextPane
                | Shortcut::FocusPreviousPane
                | Shortcut::MovePaneLeft
                | Shortcut::MovePaneRight
                | Shortcut::FindNext
                | Shortcut::FindPrevious
                | Shortcut::ZoomIn
                | Shortcut::ZoomOut
                | Shortcut::Close
                | Shortcut::Back
                | Shortcut::Forward
        )
    {
        return;
    }
    if !matches!(
        shortcut,
        Shortcut::PeekToTab | Shortcut::PeekToSplit | Shortcut::ClosePeek | Shortcut::ZapElement
    ) && ui::peek::dismiss(state, tx)
        && matches!(
            shortcut,
            Shortcut::Close | Shortcut::ClosePinnedTab | Shortcut::SleepTab
        )
    {
        return;
    }
    if shortcut != Shortcut::SearchTabs {
        ui::tab_switcher::finish(state, None, tx);
    }
    let active = state.browser.active_tab().map(Tab::id);
    match shortcut {
        Shortcut::PeekToTab | Shortcut::PeekToSplit | Shortcut::ClosePeek
            if state.browser.extension_popup().is_some() || state.browser.peek.is_none() => {}
        Shortcut::PeekToTab => ui::peek::promote(state, tx, Destination::Tab),
        Shortcut::PeekToSplit => ui::peek::promote(state, tx, Destination::Split),
        Shortcut::ClosePeek => {
            ui::peek::dismiss(state, tx);
        }
        Shortcut::OpenPeek | Shortcut::CommandPalette => {
            if state.is_mini() {
                return;
            }
            if shortcut == Shortcut::OpenPeek {
                if active.is_none() {
                    state.toasts.show(tx, "Open a tab first to use Peek");
                    return;
                }
                state.open_omnibox(crate::omnibox::Mode::Peek);
            } else {
                state.open_omnibox(crate::omnibox::Mode::New);
                state.omnibox.set_scope(crate::omnibox::Scope::Commands);
            }
            tx.focus("omnibox-input", false);
        }
        Shortcut::OpenExtensions => app::open_extensions(state, tx),
        Shortcut::OpenClearData => {
            app::open_history(state, tx);
            state.open_clear_data();
        }
        Shortcut::CustomizeToolbar | Shortcut::CustomizeAppearance if state.is_mini() => {}
        Shortcut::CustomizeToolbar => state.open_toolbar_customize(tx),
        Shortcut::CustomizeAppearance => state.open_customize(),
        Shortcut::DuplicateTab
        | Shortcut::CloseOtherTabs
        | Shortcut::ExitSplit
        | Shortcut::RemovePane => {
            if let Some(tab) = active {
                match shortcut {
                    Shortcut::DuplicateTab => state.duplicate(tab),
                    Shortcut::CloseOtherTabs => state.close_others(tab),
                    Shortcut::ExitSplit => state.exit_split_of(tab, tx),
                    _ => state.remove_split_pane(tab, tx),
                }
            }
        }
        Shortcut::ToggleMute => state.with_active_tab(Browser::toggle_muted),
        Shortcut::ClearInactiveTabs => state.clear_inactive_tabs(),
        Shortcut::NewFolder | Shortcut::FolderWithTab | Shortcut::RemoveFromFolder => {
            if !state.has_spaces() {
                return;
            }
            if shortcut == Shortcut::RemoveFromFolder {
                if let Some(tab) = active {
                    state.move_tab_out_of_folder(tab);
                }
                return;
            }
            if state.sidebar.collapsed {
                ui::flip_sidebar(state, tx);
            }
            if shortcut == Shortcut::NewFolder {
                state.new_empty_folder(TabSection::Regular, None, tx);
            } else if let Some(tab) = active {
                state.new_folder_with_tab(tab, tx);
            }
        }
        Shortcut::NewSpace | Shortcut::EditSpace => {
            if !state.has_spaces() {
                return;
            }
            let target = (shortcut == Shortcut::EditSpace).then(|| state.browser.active_space());
            state.omnibox.close();
            state.open_space_editor(target, tx);
        }
        Shortcut::SelectSpace(index) => {
            if state.has_spaces()
                && let Some(space) = state.browser.spaces().all().get(index)
            {
                state.switch_space(space.id, tx);
            }
        }
        Shortcut::MoveSpaceLeft | Shortcut::MoveSpaceRight => {
            if state.has_spaces() {
                let step = if shortcut == Shortcut::MoveSpaceLeft {
                    -1
                } else {
                    1
                };
                state.move_space(state.browser.active_space(), step, tx);
            }
        }
        Shortcut::MoveTabPreviousSpace | Shortcut::MoveTabNextSpace => {
            let step = if shortcut == Shortcut::MoveTabPreviousSpace {
                -1
            } else {
                1
            };
            if state.has_spaces()
                && let (Some(tab), Some(space)) = (active, state.neighbour_space(step))
            {
                state.move_tab_to_space(tab, space, tx);
            }
        }
        Shortcut::NewWindow => state.open_related_window(None, false, tx),
        Shortcut::NewPrivateWindow => state.open_related_window(None, true, tx),
        Shortcut::NewTab => toggle_new_tab_omnibox(state, tx),
        Shortcut::OpenFile => open_file(state, tx),
        Shortcut::ReopenClosedTab => {
            if state.reopen_last_close(tx) {
                tx.focus(ui::viewport::focus_key(&state.browser), false);
            }
        }
        Shortcut::Close | Shortcut::ClosePinnedTab => {
            let tab_owns_search = state.horizontal_tabs()
                || (shortcut == Shortcut::Close && new_tab_owns_search(state));
            if state.omnibox.open && !tab_owns_search {
                state.omnibox.close();
                tx.focus(ui::viewport::focus_key(&state.browser), false);
            } else if let Some(tab) = state.browser.active_tab().map(Tab::id) {
                if shortcut == Shortcut::ClosePinnedTab {
                    state.forget_close_prompt();
                    state.close_now(tab);
                } else if state.confirm_close(tab, key_repeat, tx) {
                    state.close(tab);
                }
                if tab_owns_search {
                    state.sync_omnibox_tab();
                }
                if tab_owns_search && state.omnibox.open {
                    tx.focus("omnibox-input", false);
                } else if state.browser.active_tab().is_some() {
                    tx.focus(ui::viewport::focus_key(&state.browser), false);
                }
            } else if shortcut == Shortcut::Close && state.close_requested(tx) {
                tx.close_window();
            }
        }
        Shortcut::SleepTab | Shortcut::SleepTabMenu => {
            let target = match (shortcut, state.context_menu()) {
                (Shortcut::SleepTab, _) => None,
                (_, Some((Some(tab), _))) => Some(tab),
                _ => return,
            };
            state.hibernate(target);
            if state.browser.active_tab().map(Tab::id) != active {
                tx.focus(ui::viewport::focus_key(&state.browser), false);
            }
        }
        Shortcut::BackToPinnedPage => {
            if let Some(tab) = state
                .browser
                .active_tab()
                .filter(|tab| tab.pinned_page().is_some())
                .map(Tab::id)
            {
                state.reset_pinned(tab);
                tx.focus(ui::viewport::focus_key(&state.browser), false);
            }
        }
        // Private windows keep no pinned tabs, and a held key would pin and unpin in turn.
        Shortcut::TogglePin | Shortcut::ToggleFavourite if state.browser.private => {}
        Shortcut::TogglePin | Shortcut::ToggleFavourite => {
            if let Some(tab) = state.browser.active_tab() {
                let target = if shortcut == Shortcut::TogglePin {
                    TabSection::Pinned
                } else {
                    TabSection::Favourite
                };
                let section = if tab.section() == target {
                    TabSection::Regular
                } else {
                    target
                };
                state.move_tab_to_section_animated(tab.id(), section, tx);
            }
        }
        // Command-Y is Redo while the omnibox is being typed in, as Control-Y is in every field.
        #[cfg(target_os = "macos")]
        Shortcut::OpenHistory if state.omnibox.open => {
            let text = state.omnibox.input.text.clone();
            state.omnibox.input.redo();
            if state.omnibox.input.text != text {
                crate::app::omnibox_input_change(state, tx);
            }
        }
        #[cfg(target_os = "macos")]
        Shortcut::OpenHistory if ui::viewport::redo(state, tx) => {}
        Shortcut::FocusOmnibox => focus_omnibox(state, tx),
        Shortcut::CopyAddress => copy_address(state, tx),
        Shortcut::Find => state.open_find(tx),
        Shortcut::FocusNextRegion | Shortcut::FocusPreviousRegion => {
            ui::focus_regions::cycle(state, shortcut == Shortcut::FocusPreviousRegion, tx);
        }
        Shortcut::PastePlainText => {
            if let Some(id) = state.browser.input_page() {
                ui::viewport::paste(id, true, tx);
            }
        }
        Shortcut::SearchTabs => ui::tab_switcher::search(state, tx),
        Shortcut::CycleRecentTab | Shortcut::CycleRecentTabBack => {
            ui::tab_switcher::cycle(state, shortcut == Shortcut::CycleRecentTabBack, false, tx);
            ui::tab_switcher::commit(state, tx);
        }
        Shortcut::FindNext | Shortcut::FindPrevious => {
            if !state.find_open {
                state.open_find(tx);
            }
            if let Some(tab) = state.find_tab {
                if shortcut == Shortcut::FindPrevious {
                    let _ = state.browser.find_previous(tab);
                } else {
                    let _ = state.browser.find_next(tab);
                }
                tx.focus(ui::FIND_INPUT, false);
            }
        }
        Shortcut::Back => state.with_active_tab(Browser::go_back),
        Shortcut::Forward => state.with_active_tab(Browser::go_forward),
        Shortcut::Reload => state.with_active_tab(Browser::reload),
        Shortcut::ReloadBypassingCache => state.with_active_tab(Browser::reload_bypassing_cache),
        Shortcut::ViewSource => state.with_active_tab(Browser::view_source),
        Shortcut::ZapElement => state.toggle_element_picker(tx),
        Shortcut::ToggleDevTools => {
            if !state.is_mini() && state.browser.engine_ready() {
                tx.instant();
                state.cancel_shields_picker();
                if let Some(id) = active {
                    ui::devtools::toggle(state, id);
                }
                tx.focus(ui::viewport::page_focus_key(&state.browser), false);
            }
        }
        Shortcut::ZoomIn | Shortcut::ZoomOut | Shortcut::ResetZoom => {
            if let Some(id) = state.browser.active_tab().map(|tab| tab.id()) {
                let delta = match shortcut {
                    Shortcut::ZoomIn => 10,
                    Shortcut::ZoomOut => -10,
                    _ => 0,
                };
                state.change_page_zoom(id, delta);
            }
        }
        Shortcut::ToggleSidebar => ui::toggle_sidebar(state, tx),
        Shortcut::OpenSettings => app::open_settings(state, tx),
        Shortcut::OpenHistory => app::open_history(state, tx),
        Shortcut::OpenDownloads if !state.is_mini() => ui::toggle_downloads(state, tx),
        Shortcut::OpenDownloads => {}
        Shortcut::OpenShortcutCheatsheet => ui::toggle_shortcut_cheatsheet(state, tx),
        Shortcut::BookmarkPage => state.bookmark_active_tab_with_toast(tx),
        Shortcut::BookmarkAllTabs => state.bookmark_all_tabs(tx),
        Shortcut::OpenBookmarks => app::open_bookmarks(state, tx),
        Shortcut::ToggleBookmarksBar => state.toggle_bookmarks_bar(),
        Shortcut::SearchBookmarks => app::search_bookmarks(state, tx),
        Shortcut::OpenTaskManager => app::open_task_manager(state, tx),
        Shortcut::OpenPerformanceInspector => app::open_performance_inspector(state, tx),
        Shortcut::AddSplitPane => state.add_split_pane(false, tx),
        Shortcut::AddSplitPaneBelow => state.add_split_pane(true, tx),
        Shortcut::FocusNextPane => state.focus_pane(1, tx),
        Shortcut::FocusPreviousPane => state.focus_pane(-1, tx),
        Shortcut::MovePaneRight => state.move_active_pane(1, tx),
        Shortcut::MovePaneLeft => state.move_active_pane(-1, tx),
        Shortcut::PreviousSpace => state.switch_space_beside(-1, tx),
        Shortcut::NextSpace => state.switch_space_beside(1, tx),
        Shortcut::PreviousTab
        | Shortcut::NextTab
        | Shortcut::PagePreviousTab
        | Shortcut::PageNextTab
        | Shortcut::SelectTab(_)
        | Shortcut::SelectLastTab => {
            if let Some(tab) = target(&state.browser, shortcut) {
                state.activate(tab);
                app::focus_opened_tab(state, tx);
            }
        }
    }
}

pub(crate) fn open_file(state: &AppState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open File".into(),
        ..Default::default()
    };
    tx.open_file(
        options,
        state.profile_dialog(|state: &mut AppState, result, tx| match result {
            Ok(Some(path)) => {
                let url = elaris_core::address::file_url(&path);
                match state.browser.open_tab(&url) {
                    Ok(tab) => {
                        state.omnibox.close();
                        state.activate(tab);
                        tx.focus(ui::viewport::focus_key(&state.browser), false);
                    }
                    Err(error) => {
                        elaris_core::log::warn!("commands", "cannot open the chosen file: {error}")
                    }
                }
            }
            Ok(None) => {}
            Err(error) => elaris_core::log::warn!("commands", "file dialog failed: {error}"),
        }),
    );
}

/// The tab a tab-selecting shortcut picks.
fn target(browser: &Browser, shortcut: Shortcut) -> Option<TabId> {
    let active = || browser.active_tab().map(Tab::id);
    match shortcut {
        Shortcut::PreviousTab | Shortcut::PagePreviousTab => browser.tab_beside(active()?, -1),
        Shortcut::NextTab | Shortcut::PageNextTab => browser.tab_beside(active()?, 1),
        Shortcut::SelectTab(index) => browser.space_tabs().nth(index).map(Tab::id),
        Shortcut::SelectLastTab => browser.space_tabs().last().map(Tab::id),
        _ => None,
    }
}

fn new_tab_owns_search(state: &AppState) -> bool {
    state.settings.new_tab_opens == elaris_core::settings::NewTabTarget::Page
        && state.omnibox.open
        && state.omnibox.mode == crate::omnibox::Mode::New
        && state.omnibox.scope == crate::omnibox::Scope::All
        && state.browser.active_tab().is_some_and(|tab| {
            tab.section() == TabSection::Regular
                && tab
                    .internal
                    .as_ref()
                    .is_some_and(|route| route.is_new_tab())
        })
}

/// Cmd+T toggles the omnibox only when it stands in for a new tab.
fn toggle_new_tab_omnibox(state: &mut AppState, tx: &mut Tx) {
    // A menu command isn't input to the window, and would otherwise apply without motion.
    tx.animated();
    if state.omnibox.open && state.defers_new_tab() {
        state.omnibox.close();
        tx.focus(ui::viewport::focus_key(&state.browser), false);
    } else {
        app::open_new_tab_omnibox(state, tx);
    }
}

/// Opens the omnibox over the active page, whether or not the sidebar is shown.
fn focus_omnibox(state: &mut AppState, tx: &mut Tx) {
    tx.animated();
    state.open_omnibox(crate::omnibox::Mode::Current);
    tx.focus("omnibox-input", false);
}

/// Copies the address the omnibox shows, as the sidebar's copy button does, and confirms it.
fn copy_address(state: &mut AppState, tx: &mut Tx) {
    let address = state
        .browser
        .active_tab()
        .map(|tab| tab.url.as_str())
        .filter(|url| !url.is_empty() && *url != "about:blank")
        .map(str::to_owned);
    match address {
        Some(address) => state.toasts.copy_url(tx, &address),
        None => state.toasts.show(tx, "No address to copy"),
    }
}

#[cfg(test)]
mod extension_tests;

#[cfg(test)]
mod tests {
    use elaris_ui::Mods;

    use super::*;
    #[test]
    fn text_input_is_never_a_command() {
        let typed = KeyEvent {
            key: Key::Text("t".into()),
            mods: Mods::default(),
        };
        assert_eq!(shortcut(&typed, &Tx::default()), None);
        assert_eq!(chord_of(&typed, Some('t')), None);
    }

    #[test]
    fn new_tab_shortcut_toggles_the_omnibox_without_making_a_tab() {
        let mut state = AppState::new(Some("example.com"));
        let original = state.browser.active_tab().unwrap().id();
        let address = state.browser.active_tab().unwrap().url.clone();

        dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
        assert_eq!(state.browser.tabs().len(), 1);
        assert!(state.omnibox.open);
        assert_eq!(state.omnibox.mode, crate::omnibox::Mode::New);
        assert_eq!(state.omnibox.input.text, "");

        dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
        assert_eq!(state.browser.tabs().len(), 1);
        assert!(!state.omnibox.open);

        dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
        dispatch(&mut state, Shortcut::Close, &mut Tx::default());
        assert!(!state.omnibox.open, "Close dismisses the omnibox first");
        assert_eq!(state.browser.tabs().len(), 1);
        assert_eq!(state.browser.active_tab().unwrap().id(), original);
        assert_eq!(state.browser.active_tab().unwrap().url, address);
    }

    #[test]
    fn an_address_committed_after_new_tab_opens_a_tab_and_keeps_the_page() {
        let mut state = AppState::new(Some("example.com"));
        let original = state.browser.active_tab().unwrap().id();
        let address = state.browser.active_tab().unwrap().url.clone();

        dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
        state
            .omnibox
            .input
            .replace_text("https://example.org/".to_owned());
        state.submit_omnibox();

        assert_eq!(state.browser.tabs().len(), 2);
        let active = state.browser.active_tab().unwrap();
        assert_ne!(active.id(), original);
        assert_eq!(active.url, "https://example.org/");
        assert_eq!(state.browser.tab(original).unwrap().url, address);
    }

    #[test]
    fn new_tab_shortcut_toggles_the_omnibox_of_a_window_without_tabs() {
        let mut state = AppState::new(None);
        assert!(state.browser.tabs().is_empty());

        for _ in 0..2 {
            dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
            assert!(state.omnibox.open);
            dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
            assert!(!state.omnibox.open);
        }
        dispatch(&mut state, Shortcut::NewTab, &mut Tx::default());
        state
            .omnibox
            .input
            .replace_text("https://example.org/".to_owned());
        state.submit_omnibox();
        assert_eq!(state.browser.tabs().len(), 1);
    }

    #[test]
    fn cmd_t_toggles_the_omnibox_off_and_on_while_its_field_has_focus() {
        use elaris_ui::{Env, Runtime};

        let mut state = AppState::new(Some("example.com"));
        state.open_omnibox(crate::omnibox::Mode::New);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.update(|_, tx| tx.focus("omnibox-input", false));
        runtime.frame(0.0);
        let cmd_t = KeyEvent {
            key: Key::Command('t'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        };
        for expected in [false, true, false] {
            runtime.key(cmd_t.clone());
            runtime.frame(0.1);
            assert_eq!(runtime.state.omnibox.open, expected);
            assert_eq!(runtime.state.browser.tabs().len(), 1);
        }
    }

    #[test]
    fn copy_address_confirms_with_a_toast() {
        let mut state = AppState::new(Some("example.com"));
        dispatch(&mut state, Shortcut::CopyAddress, &mut Tx::default());
        let toast = &state.toasts.shown.last().unwrap().toast;
        assert_eq!(toast.message, "Copied address");
        assert!(toast.detail.is_some());

        let mut empty = AppState::new(Some("about:blank"));
        dispatch(&mut empty, Shortcut::CopyAddress, &mut Tx::default());
        assert_eq!(
            empty.toasts.shown.last().unwrap().toast.message,
            "No address to copy"
        );
    }

    #[test]
    fn sleep_tab_dispatch_moves_off_the_active_tab() {
        let mut state = AppState::new(Some("example.com"));
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let background = state.browser.open_tab("https://example.org/").unwrap();
        let active = state.browser.active_tab().unwrap().id();
        fake.commands.try_iter().count();

        dispatch(&mut state, Shortcut::SleepTab, &mut Tx::default());
        assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
        assert!(
            fake.commands.try_iter().any(|command| command
                == crate::engine::Command::View(
                    active,
                    crate::engine::ViewCommand::Sleep {
                        memory_pressure: true,
                        force: true
                    }
                )),
            "the tab left behind is asked to sleep"
        );

        // With no active tab there is nothing to sleep.
        let mut blank = AppState::new(Some("example.com"));
        blank.browser.show_no_tab();
        dispatch(&mut blank, Shortcut::SleepTab, &mut Tx::default());
        assert!(blank.browser.active_tab().is_none());
    }

    #[test]
    fn sleep_tab_first_closes_an_open_peek() {
        use crate::browser::peek::PeekState;

        let mut state = AppState::new(Some("example.com"));
        let active = state.browser.active_tab().unwrap().id();
        state.browser.peek = Some(PeekState {
            extension: None,
            page: Box::new(Tab::new(TabId::next(), "https://example.org/".into())),
            source: active,
            origin: [0.0, 0.0],
        });
        dispatch(&mut state, Shortcut::SleepTab, &mut Tx::default());
        assert!(state.browser.peek.is_none());
        assert_eq!(state.browser.active_tab().map(Tab::id), Some(active));
        assert!(
            !state.browser.tab(active).unwrap().engine.sleep_requested,
            "the first press only closes Peek"
        );
    }

    /// A laid-out web view can ask before unloading. The fake engine must answer the same
    /// asynchronous preflight that native Ladybird does.
    fn approve_hibernation(
        runtime: &mut elaris_ui::Runtime<AppState>,
        fake: &crate::engine::FakeEngine,
        active: TabId,
    ) {
        assert_eq!(
            runtime.state.browser.active_tab().map(Tab::id),
            Some(active)
        );
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert!(commands.contains(&crate::engine::Command::PreflightClose(active)));
        assert!(!commands.iter().any(|command| matches!(
            command,
            crate::engine::Command::View(_, crate::engine::ViewCommand::Sleep { .. })
        )));
        fake.updates
            .send(crate::engine::Update::CloseDecision(active, true))
            .unwrap();
        runtime.update(|state, tx| {
            crate::app::poll(state, 0.0, tx);
        });
        runtime.frame(0.0);
    }

    #[test]
    fn sleep_tab_ignores_key_repeat() {
        use elaris_ui::{Env, Runtime};

        let mut state = AppState::new(Some("example.com"));
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let background = state.browser.open_tab("https://example.org/").unwrap();
        let active = state.browser.active_tab().unwrap().id();
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.frame(0.0);
        runtime.update(|state, _| {
            state.browser.tab_mut(active).unwrap().engine.pending_load = None;
        });
        fake.commands.try_iter().for_each(drop);

        let sleep = KeyEvent {
            key: Key::Command('s'),
            mods: Mods {
                cmd: true,
                alt: true,
                ..Mods::default()
            },
        };
        runtime.key(sleep.clone());
        runtime.frame(0.0);
        approve_hibernation(&mut runtime, &fake, active);
        assert_eq!(
            runtime.state.browser.active_tab().map(Tab::id),
            Some(background)
        );
        assert!(
            fake.commands
                .try_iter()
                .collect::<Vec<_>>()
                .contains(&crate::engine::Command::View(
                    active,
                    crate::engine::ViewCommand::Sleep {
                        memory_pressure: true,
                        force: true
                    }
                )),
            "the first press sleeps the active tab"
        );

        // Holding the shortcut repeats the key without sleeping another tab.
        runtime.repeat_key(sleep);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.browser.active_tab().map(Tab::id),
            Some(background),
            "a repeat never sleeps the next tab"
        );
        assert!(
            fake.commands.try_iter().next().is_none(),
            "a repeat asks Ladybird for nothing"
        );
    }

    #[test]
    fn holding_close_does_not_confirm_its_own_prompt() {
        use elaris_ui::{Env, Runtime};

        let mut state = AppState::new(Some("example.com"));
        state.settings.pinned_close = elaris_core::settings::PinnedClose::Close;
        let pinned = state.browser.active_tab().unwrap().id();
        state
            .browser
            .move_tab_to(pinned, crate::tab::TabSection::Pinned, 0)
            .unwrap();
        state.browser.open_tab("https://example.org/").unwrap();
        state.activate(pinned);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.frame(0.0);

        let close = KeyEvent {
            key: Key::Command('w'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        };
        runtime.key(close.clone());
        runtime.frame(0.0);
        runtime.repeat_key(close.clone());
        runtime.frame(0.0);
        assert!(
            runtime.state.browser.tab(pinned).is_some(),
            "a repeat never answers the prompt"
        );

        runtime.key(close);
        runtime.frame(0.0);
        assert!(
            runtime.state.browser.tab(pinned).is_none(),
            "a second press closes it"
        );
    }

    #[test]
    fn holding_close_for_good_closes_one_tab() {
        use elaris_ui::{Env, Runtime};

        let mut state = AppState::new(Some("example.com"));
        let pinned = state.browser.active_tab().unwrap().id();
        state
            .browser
            .move_tab_to(pinned, crate::tab::TabSection::Pinned, 0)
            .unwrap();
        let next = state.browser.open_tab("https://example.org/").unwrap();
        state.activate(pinned);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.frame(0.0);

        let close = KeyEvent {
            key: Key::Command('w'),
            mods: Mods {
                cmd: true,
                shift: true,
                ..Mods::default()
            },
        };
        runtime.key(close.clone());
        runtime.frame(0.0);
        assert!(runtime.state.browser.tab(pinned).is_none());
        runtime.repeat_key(close);
        runtime.frame(0.0);
        assert!(
            runtime.state.browser.tab(next).is_some(),
            "a repeat never closes the next tab"
        );
    }

    #[test]
    fn sleep_tab_without_a_change_keeps_omnibox_focus() {
        use elaris_ui::{Env, Runtime};

        let mut state = AppState::new(Some("example.com"));
        // The toolbar keeps the address bar focusable, so a stray refocus would leave it.
        state.settings.address_bar = elaris_core::settings::AddressBarPosition::Toolbar;
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let background = state.browser.open_tab("https://example.org/").unwrap();
        let active = state.browser.active_tab().unwrap().id();
        state.open_omnibox(crate::omnibox::Mode::New);
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.on_key = Some(crate::shortcuts::on_key);
        runtime.update(|_, tx| {
            tx.focus("omnibox-input", false);
        });
        runtime.frame(0.0);
        assert!(runtime.state.omnibox.open);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.focused && element.key.as_deref() == Some("omnibox-input")),
            "the omnibox starts focused"
        );
        runtime.update(|state, _| {
            state.browser.tab_mut(active).unwrap().engine.pending_load = None;
        });
        fake.commands.try_iter().for_each(drop);

        let sleep = KeyEvent {
            key: Key::Command('s'),
            mods: Mods {
                cmd: true,
                alt: true,
                ..Mods::default()
            },
        };
        // A private window sleeps nothing, so focus stays where it was.
        runtime.update(|state, _| state.browser.private = true);
        runtime.frame(0.0);
        fake.commands.try_iter().for_each(drop);
        runtime.key(sleep.clone());
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.browser.active_tab().map(Tab::id),
            Some(active)
        );
        assert!(runtime.state.omnibox.open);
        assert!(
            runtime
                .elements()
                .iter()
                .any(|element| element.focused && element.key.as_deref() == Some("omnibox-input")),
            "a tab that sleeps nothing keeps omnibox focus"
        );
        assert!(
            fake.commands.try_iter().next().is_none(),
            "a private tab is left alone"
        );

        // Once the tab can sleep, the same shortcut moves on and refocuses.
        runtime.update(|state, _| state.browser.private = false);
        runtime.frame(0.0);
        fake.commands.try_iter().for_each(drop);
        runtime.key(sleep);
        runtime.frame(0.0);
        approve_hibernation(&mut runtime, &fake, active);
        assert_eq!(
            runtime.state.browser.active_tab().map(Tab::id),
            Some(background)
        );
    }
}
