// SPDX-License-Identifier: GPL-3.0-only

//! Rebinding keyboard shortcuts from Settings: which action is listening for its new chord, and
//! saving what it hears to `[keybindings]`.

use elaris_ui::{Key, KeyEvent};

use super::AppState;
use crate::shortcuts::{self, Shortcut};
use elaris_core::keybindings::{self, Chord, KeyBindings};
use elaris_core::settings::SettingsChange;

#[derive(Default)]
pub(crate) struct ShortcutRecorder {
    /// The action waiting for its new chord. The macOS menu bar's keys pause meanwhile.
    pub(crate) recording: Option<Shortcut>,
    /// What the last recording changed, or why a chord was refused.
    pub(crate) notice: Option<String>,
    /// Whether the notice is a problem to fix rather than news.
    pub(crate) problem: bool,
    /// A chord another action uses, pressed once: pressing it again moves it to the recording
    /// action. Both show the conflict until then.
    pub(crate) pending: Option<(Chord, Shortcut)>,
}

impl AppState {
    /// Listens for `shortcut`'s new chord, or stops if it was already listening.
    pub(crate) fn toggle_recording(&mut self, shortcut: Shortcut) {
        let recording = self.shortcut_recorder.recording != Some(shortcut);
        self.shortcut_recorder = ShortcutRecorder {
            recording: recording.then_some(shortcut),
            ..ShortcutRecorder::default()
        };
    }

    pub(crate) fn stop_recording(&mut self) {
        let recorder = &mut self.shortcut_recorder;
        recorder.recording = None;
        recorder.pending = None;
        if recorder.problem {
            recorder.notice = None;
            recorder.problem = false;
        }
    }

    fn refuse(&mut self, notice: String) {
        self.shortcut_recorder.notice = Some(notice);
        self.shortcut_recorder.problem = true;
    }

    /// Takes every key while an action is listening, so none runs anything else: a chord
    /// becomes the action's only key, Backspace or Delete removes its keys, and Escape stops
    /// listening. A chord another action uses waits for a second press to move it. Returns
    /// whether an action was listening.
    pub(crate) fn record_key(&mut self, event: &KeyEvent, base: Option<char>) -> bool {
        let Some(shortcut) = self.shortcut_recorder.recording else {
            return false;
        };
        match event.key {
            Key::Escape => {
                self.stop_recording();
                return true;
            }
            Key::Backspace | Key::Delete => {
                self.stop_recording();
                self.clear_shortcut(shortcut);
                return true;
            }
            _ => {}
        }
        let chord = if shortcut.menu_only() {
            shortcuts::menu_letter(event)
        } else {
            shortcuts::chord_of(event, base)
        };
        let Some(chord) = chord else {
            self.shortcut_recorder.pending = None;
            self.refuse(if shortcut.menu_only() {
                "Press a single letter without modifiers.".to_owned()
            } else {
                unusable_key(event)
            });
            return true;
        };
        let label = shortcuts::chord_label(chord);
        if let Some(owner) = shortcuts::reserved_by(chord) {
            self.shortcut_recorder.pending = None;
            self.refuse(format!("{label} is reserved for {owner}."));
            return true;
        }
        let Some(name) = shortcut.name() else {
            self.stop_recording();
            return true;
        };
        self.sync_shared_settings();
        self.claim_keybindings();
        let other = shortcuts::owner(chord).filter(|owner| *owner != shortcut);
        if let Some(other) = other
            && self.shortcut_recorder.pending != Some((chord, other))
        {
            self.shortcut_recorder.pending = Some((chord, other));
            let title = shortcuts::title(other).to_lowercase();
            self.refuse(format!(
                "{label} is already used by {title}. Press it again to use it here instead."
            ));
            return true;
        }
        let mut bindings = self.settings.keybindings.clone();
        keybindings::assign(&mut bindings, name, chord);
        // The keys the row shows by default need no override of their own.
        if shortcut.default_chords().next() == Some(chord) {
            bindings.remove(name);
        }
        self.set_keybindings(bindings);
        self.shortcut_recorder = ShortcutRecorder {
            notice: other.map(|other| {
                let title = shortcuts::title(other).to_lowercase();
                format!("{label} moved here from {title}.")
            }),
            ..ShortcutRecorder::default()
        };
        true
    }

    /// Leaves `shortcut` with no keys at all.
    pub(crate) fn clear_shortcut(&mut self, shortcut: Shortcut) {
        if let Some(name) = shortcut.name() {
            self.sync_shared_settings();
            let mut bindings = self.settings.keybindings.clone();
            if shortcut.default_chords().next().is_some() {
                bindings.insert(name.to_owned(), Vec::new());
            } else {
                bindings.remove(name);
            }
            self.set_keybindings(bindings);
        }
    }

    /// Gives `shortcut` its default keys back.
    pub(crate) fn reset_shortcut(&mut self, shortcut: Shortcut) {
        if let Some(name) = shortcut.name() {
            self.sync_shared_settings();
            let mut bindings = self.settings.keybindings.clone();
            bindings.remove(name);
            self.set_keybindings(bindings);
        }
    }

    pub(crate) fn reset_all_shortcuts(&mut self) {
        self.sync_shared_settings();
        self.shortcut_recorder = ShortcutRecorder::default();
        self.set_keybindings(KeyBindings::new());
    }

    /// Whether `[keybindings]` gives `shortcut` other keys than its defaults.
    pub(crate) fn shortcut_customized(&self, shortcut: Shortcut) -> bool {
        shortcut
            .name()
            .and_then(|name| self.settings.keybindings.get(name))
            .is_some_and(|chords| !shortcut.default_chords().eq(chords.iter().copied()))
    }

    /// Keeps the keymap on this window's shortcuts while the window has it.
    pub(crate) fn follow_keybindings(&self) {
        let focused = self.browser.window_focused();
        shortcuts::follow_keybindings(self.window_id, focused, &self.settings.keybindings);
    }

    /// Moves the keymap to this window's shortcuts. Only the focused window gets keys.
    pub(crate) fn claim_keybindings(&self) {
        shortcuts::follow_keybindings(self.window_id, true, &self.settings.keybindings);
    }

    fn set_keybindings(&mut self, bindings: KeyBindings) {
        if self.settings.keybindings == bindings {
            return;
        }
        let issues = shortcuts::keybinding_issues(&bindings);
        if !issues.is_empty() {
            self.configuration_issue = Some(issues.join("\n"));
        }
        self.settings.keybindings = bindings.clone();
        self.claim_keybindings();
        self.save_setting(SettingsChange::KeyBindings(bindings));
    }
}

/// Why `event` can't be a shortcut: it needs a modifier, or it has one but isn't a key that
/// shortcuts can use, such as an arrow.
fn unusable_key(event: &KeyEvent) -> String {
    let mods = event.mods;
    let (modifiers, held) = if cfg!(target_os = "macos") {
        ("⌘ Command or ⌃ Control", mods.cmd != mods.ctrl)
    } else {
        ("Ctrl or Alt", (mods.ctrl || mods.alt) && !mods.logo)
    };
    if held {
        "That key can’t be used. Try a letter, number or symbol.".to_owned()
    } else {
        format!("Hold {modifiers} with the key.")
    }
}
