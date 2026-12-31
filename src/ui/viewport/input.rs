// SPDX-License-Identifier: GPL-3.0-only

//! Keyboard, IME and clipboard input for the page, and the native edit menu actions.

use super::panes::page_focus_key;
use crate::app::AppState;
use crate::engine::ViewCommand;
use crate::tab::TabId;
use elaris::engine_api::{Edit, MouseKind, PastedContent};
use elaris_ui::{Ime, Key, KeyEvent, Phase, Tx};

pub(in crate::ui) fn mouse_kind(phase: Phase, cancelled: bool) -> MouseKind {
    match phase {
        Phase::Down => MouseKind::Down,
        Phase::Move => MouseKind::Move,
        Phase::Up if cancelled => MouseKind::Cancel,
        Phase::Up => MouseKind::Up,
    }
}

/// Pastes the clipboard into the page. Plain text pastes alone when `plain_text_only` is set.
pub(crate) fn paste(id: TabId, plain_text_only: bool, tx: &mut Tx) {
    tx.read_clipboard(move |s: &mut AppState, content, tx| {
        let has_content = !content.text().is_empty()
            || (!plain_text_only && (content.html().is_some() || content.image().is_some()));
        if !s.omnibox.open
            && tx.focused() == Some(page_focus_key(&s.browser))
            && s.browser.input_page() == Some(id)
            && !s.picking_element(id)
            && has_content
        {
            let pasted = PastedContent {
                text: content.text().to_owned(),
                html: content
                    .html()
                    .filter(|_| !plain_text_only)
                    .map(str::to_owned),
                png: content
                    .image()
                    .filter(|_| !plain_text_only)
                    .map(|image| image.png().to_vec()),
                plain_text_only,
            };
            s.forget_filter_undo();
            s.browser.send(id, ViewCommand::Edit(Edit::Paste(pasted)));
        }
    });
}

#[cfg(target_os = "macos")]
pub(crate) enum PageEdit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Applies a native edit menu action to the focused Ladybird page, if it owns focus.
#[cfg(target_os = "macos")]
pub(crate) fn menu_edit(state: &mut AppState, edit: PageEdit, tx: &mut Tx) -> bool {
    let Some(id) = state.browser.input_page().filter(|id| {
        tx.focused() == Some(page_focus_key(&state.browser))
            && !state.omnibox.open
            && state
                .browser
                .page(*id)
                .is_some_and(|page| !page.is_internal())
    }) else {
        return false;
    };
    if state.picking_element(id) {
        return true;
    }
    if matches!(edit, PageEdit::Cut | PageEdit::Paste) {
        state.forget_filter_undo();
    }
    match edit {
        PageEdit::Cut => state.browser.send(id, ViewCommand::Edit(Edit::Cut)),
        PageEdit::Copy => state.browser.send(id, ViewCommand::Edit(Edit::Copy)),
        PageEdit::Paste => paste(id, false, tx),
        PageEdit::SelectAll => state.browser.send(id, ViewCommand::Edit(Edit::SelectAll)),
    }
    true
}

pub(in crate::ui) fn page_key(state: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    state.claim_keybindings();
    // One Escape ends a pointer lock and a web fullscreen together, as a browser does.
    let released_lock = key.key == Key::Escape && state.browser.release_pointer_lock();
    if key.key == Key::Escape && state.browser.exit_web_fullscreen() {
        return true;
    }
    if released_lock {
        return true;
    }
    let datalist = crate::ui::form_picker::datalist_open(state);
    if key.key == Key::Escape && !datalist && crate::ui::peek::dismiss(state, tx) {
        return true;
    }
    // A pointer menu can leave focus on the page, which would keep Escape.
    if key.key == Key::Escape
        && (state.tab_drag.is_dragging()
            || state.has_split_picker()
            || state.pane_menu.is_some()
            || state.context_menu().is_some())
    {
        return crate::shortcuts::on_key(state, key, tx);
    }
    if crate::ui::tab_switcher::cycle_key(state, key, tx) {
        return true;
    }
    let Some(id) = state.browser.input_page().filter(|id| {
        state
            .browser
            .page(*id)
            .is_some_and(|page| !page.is_internal())
    }) else {
        return false;
    };
    if state.omnibox.open || state.page_menu.open() {
        return false;
    }
    if key.key == Key::Escape && !datalist && state.browser.exit_reader(id) {
        return true;
    }
    if key.edit_command() == Some('z')
        && !key.mods.shift
        && !tx.key_repeat()
        && state.undo_element(tx)
    {
        return true;
    }
    if matches!(
        key.key,
        Key::Text(_) | Key::Backspace | Key::Delete | Key::Enter
    ) || matches!(key.edit_command(), Some('x' | 'v' | 'z' | 'y'))
    {
        state.forget_filter_undo();
    }
    if let Some(action) = crate::shortcuts::shortcut(key, tx) {
        if action == crate::shortcuts::Shortcut::PastePlainText {
            paste(id, true, tx);
            return true;
        }
        if !matches!(key.key, Key::Command(_)) {
            return false;
        }
    }
    if crate::shortcuts::extension_shortcut(&state.browser, key, tx) {
        return true;
    }
    // A keyboard jump to the start puts the first line back below a floating toolbar.
    let unfolded = (matches!(key.key, Key::Home | Key::PageUp)
        || (key.key == Key::Up && !datalist))
        && super::toolbar::jumped_to_top(state, id, tx);
    if key.mods.cmd
        && !key.mods.shift
        && !key.mods.alt
        && let Key::Command(c) = key.key
    {
        let edit = match c {
            'a' => Some(Edit::SelectAll),
            'x' => Some(Edit::Cut),
            'c' => Some(Edit::Copy),
            'v' => {
                paste(id, false, tx);
                return true;
            }
            _ => None,
        };
        if let Some(edit) = edit {
            state.browser.send(id, ViewCommand::Edit(edit));
            return true;
        }
    }
    if key.mods.cmd
        && let Key::Command(typed) = key.key
    {
        for character in [typed, tx.key_base().filter(char::is_ascii).unwrap_or(typed)] {
            let chord = elaris_commands::typed_chord(character, key.mods.shift, key.mods.alt);
            if crate::shortcuts::owner(chord).is_some() {
                return false;
            }
            if crate::shortcuts::reserved_by(chord).is_some()
                && !matches!(key.edit_command(), Some('z' | 'y'))
            {
                return false;
            }
        }
        let character = crate::runtime::input::command_character(typed, key.mods);
        let event = KeyEvent {
            key: Key::Text(character.to_string()),
            mods: key.mods,
        };
        return state
            .browser
            .key(&event, true, tx.key_repeat(), tx.physical_key());
    }
    if let Key::Text(s) = &key.key
        && s.chars().count() > 1
    {
        state
            .browser
            .send(id, ViewCommand::Edit(Edit::Commit(s.clone())));
        return true;
    }
    // The page draws what the key does. An open datalist is the browser's to redraw.
    if !unfolded && !datalist {
        tx.live_only();
    }
    let sent = state
        .browser
        .key(key, true, tx.key_repeat(), tx.physical_key());
    if sent && !tx.key_repeat() && crate::runtime::input::opens_page_menu(key) {
        state.page_menu.pending = Some((id, super::menu::Opener::Key));
    }
    sent
}

/// Redoes in the page's focused text field, as ⇧⌘Z does: the engine has no ⌘Y of its own.
/// Reports whether a field in the page had the keyboard.
#[cfg(target_os = "macos")]
pub(crate) fn redo(state: &mut AppState, tx: &mut Tx) -> bool {
    let editing = state
        .browser
        .input_page()
        .and_then(|id| state.browser.page(id))
        .is_some_and(|tab| {
            !tab.is_internal() && !state.picking_element(tab.id()) && tab.ime_caret.is_some()
        });
    if !editing || tx.focused() != Some(page_focus_key(&state.browser)) || state.page_menu.open() {
        return false;
    }
    let mods = elaris_ui::Mods {
        cmd: true,
        shift: true,
        ..elaris_ui::Mods::default()
    };
    let chord = KeyEvent {
        key: Key::Command('z'),
        mods,
    };
    for pressed in [true, false] {
        state.browser.key(&chord, pressed, false, None);
    }
    true
}

pub(crate) fn ime_target(state: &AppState, tx: &Tx) -> Option<TabId> {
    if tx.focused() != Some(page_focus_key(&state.browser))
        || state.omnibox.open
        || state.page_menu.open()
    {
        return None;
    }
    state
        .browser
        .input_page()
        .and_then(|id| state.browser.page(id))
        .filter(|tab| tab.ime_caret.is_some())
        .map(|tab| tab.id())
}

pub(crate) fn ime(state: &mut AppState, event: &Ime, tx: &mut Tx) -> bool {
    let Some(id) = ime_target(state, tx) else {
        return false;
    };
    if state.picking_element(id) {
        return true;
    }
    let edit = match event {
        Ime::Preedit(text, ..) => Edit::Mark(text.clone()),
        Ime::Commit(text) => Edit::Commit(text.clone()),
        Ime::Disabled => Edit::Mark(String::new()),
        _ => return false,
    };
    if matches!(event, Ime::Commit(_) | Ime::Preedit(..)) {
        state.cancel_pending_bookmark_focus();
        state.forget_filter_undo();
    }
    state.browser.send(id, ViewCommand::Edit(edit));
    true
}
