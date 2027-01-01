// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::keybindings::{Chord, lowercase};

use crate::Shortcut;

impl Shortcut {
    /// The chord as a menu shows it: "⇧⌘D" on macOS, "Ctrl+Shift+D" elsewhere.
    pub fn hint(self) -> Option<String> {
        self.binding().map(|binding| chord_label(binding.chord))
    }

    /// The current binding as keycap labels.
    pub fn keycaps(self) -> Option<Vec<String>> {
        self.binding().map(|binding| chord_keycaps(binding.chord))
    }
}

/// A chord as menus show it: "⌥⇧⌘D" on macOS, "Ctrl+Shift+Alt+D" elsewhere.
pub fn chord_label(chord: Chord) -> String {
    let separator = if cfg!(target_os = "macos") { "" } else { "+" };
    chord_keycaps(chord).join(separator)
}

/// A chord as one label per key, modifiers first, for drawing each as a keycap. The platform
/// picks the names: glyphs on macOS, words elsewhere.
pub fn chord_keycaps(chord: Chord) -> Vec<String> {
    if chord.menu {
        return vec![chord.key.to_ascii_uppercase().to_string()];
    }
    if let Some(n) = chord.function_number() {
        let mut caps = Vec::new();
        if chord.shift {
            caps.push(
                if cfg!(target_os = "macos") {
                    "⇧"
                } else {
                    "Shift"
                }
                .into(),
            );
        }
        caps.push(format!("F{n}"));
        return caps;
    }
    let key = match chord.key {
        '\t' => "Tab".into(),
        Chord::PAGE_UP => "Page Up".into(),
        Chord::PAGE_DOWN => "Page Down".into(),
        key => key.to_ascii_uppercase().to_string(),
    };
    let mut caps = Vec::with_capacity(4);
    if cfg!(target_os = "macos") {
        caps.extend(chord.option.then(|| "⌥".to_owned()));
        caps.extend(chord.shift.then(|| "⇧".to_owned()));
        if !chord.alt_only {
            caps.push(if chord.control { "⌃" } else { "⌘" }.to_owned());
        }
    } else if chord.alt_only {
        caps.push("Alt".to_owned());
        caps.extend(chord.shift.then(|| "Shift".to_owned()));
    } else {
        caps.push("Ctrl".to_owned());
        caps.extend(chord.shift.then(|| "Shift".to_owned()));
        caps.extend(chord.option.then(|| "Alt".to_owned()));
    }
    caps.push(key);
    caps
}

/// The unshifted key a typed character came from, so `{` and `+` match `[` and `=`, and Option-B
/// (typed as `∫` on a US Mac layout) matches `b`, as Option-[ and Option-] (`“` and `‘`, with
/// Shift `”` and `’`) match `[` and `]`.
pub fn typed_chord(typed: char, shift: bool, option: bool) -> Chord {
    let key = match lowercase(typed) {
        '{' => '[',
        '}' => ']',
        '+' => '=',
        '?' => '/',
        '<' if shift => ',',
        '>' if shift => '.',
        '∫' | 'ı' if option => 'b',
        '|' => '\\',
        '“' | '”' => '[',
        '‘' | '’' => ']',
        key => key,
    };
    Chord::new(key, shift, option)
}
