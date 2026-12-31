// SPDX-License-Identifier: GPL-3.0-only

//! The user's keyboard shortcut overrides from `[keybindings]`, as chords such as `"mod+shift+t"`.
//! `mod` is the platform's shortcut modifier: Command on macOS and Control elsewhere. Which action
//! names exist is the browser's business; this only reads and checks the chords.

use std::collections::BTreeMap;
use std::fmt;

/// One key combination that runs a browser shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The unshifted key, lowercased, as menus show it.
    pub key: char,
    pub shift: bool,
    /// Option on macOS, Alt elsewhere.
    pub option: bool,
    pub control: bool,
    /// An unmodified letter that only a menu may handle.
    pub menu: bool,
    /// Alt with neither `mod` nor `ctrl`. Stored but inactive on macOS.
    pub alt_only: bool,
}

impl Chord {
    pub const fn new(key: char, shift: bool, option: bool) -> Self {
        Self {
            key,
            shift,
            option,
            control: false,
            menu: false,
            alt_only: false,
        }
    }

    pub const fn menu_letter(key: char) -> Self {
        assert!(key.is_ascii_alphabetic());
        Self {
            menu: true,
            ..Self::new(key.to_ascii_lowercase(), false, false)
        }
    }

    /// `key` with Alt and no Control.
    pub const fn alt(key: char, shift: bool) -> Self {
        Self {
            alt_only: true,
            ..Self::new(key, shift, true)
        }
    }

    pub const PAGE_UP: char = '\u{f72c}';
    pub const PAGE_DOWN: char = '\u{f72d}';

    pub const fn function(number: u8, shift: bool) -> Self {
        assert!(number >= 1 && number <= 19);
        Self::new(
            char::from_u32(0xf703 + number as u32).unwrap(),
            shift,
            false,
        )
    }

    pub fn function_number(self) -> Option<u8> {
        ('\u{f704}'..='\u{f716}')
            .contains(&self.key)
            .then(|| (self.key as u32 - 0xf703) as u8)
    }

    pub const fn control(key: char, shift: bool, option: bool) -> Self {
        Self {
            control: cfg!(target_os = "macos"),
            ..Self::new(key, shift, option)
        }
    }

    pub fn key_name(self) -> String {
        if let Some(n) = self.function_number() {
            return format!("f{n}");
        }
        match self.key {
            '\t' => "tab".into(),
            Self::PAGE_UP => "pageup".into(),
            Self::PAGE_DOWN => "pagedown".into(),
            key => key.to_string(),
        }
    }

    /// Reads a chord such as `"mod+t"`, `"mod+shift+["`, `"mod+alt+b"` or `"alt+1"`.
    /// Case and spaces around `+` are ignored, and the `+` key itself is written as `plus`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default().to_ascii_lowercase();
        if let [scope] = parts.as_slice()
            && scope.eq_ignore_ascii_case("menu")
            && let [letter] = key.as_bytes()
            && letter.is_ascii_alphabetic()
        {
            return Ok(Self::menu_letter(char::from(*letter)));
        }
        let (mut primary, mut shift, mut option) = (false, false, false);
        let mut control = false;
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "mod" => &mut primary,
                "ctrl" | "control" => &mut control,
                "shift" => &mut shift,
                "alt" | "option" => &mut option,
                "cmd" | "command" => {
                    return Err(format!(
                        "{text:?} uses {part:?}; write mod, which is Command on macOS and Control elsewhere"
                    ));
                }
                _ => return Err(format!("{text:?} has an unknown modifier {part:?}")),
            };
            if *flag {
                return Err(format!("{text:?} repeats {part:?}"));
            }
            *flag = true;
        }
        if !primary
            && !control
            && !option
            && let Some(n @ 1..=19) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        {
            return Ok(Self::function(n, shift));
        }
        let alt_only = option && !primary && !control;
        if primary == control && !alt_only {
            return Err(format!(
                "{text:?} must include either mod or ctrl, or alt alone"
            ));
        }
        let key = match key.as_str() {
            "plus" => '=',
            "tab" => '\t',
            "pageup" => Self::PAGE_UP,
            "pagedown" => Self::PAGE_DOWN,
            _ => {
                let mut chars = key.chars();
                match (chars.next(), chars.next()) {
                    (Some(key), None)
                        if !key.is_control() && !('\u{f700}'..='\u{f8ff}').contains(&key) =>
                    {
                        lowercase(key)
                    }
                    _ => return Err(format!("{text:?} must end in a single key")),
                }
            }
        };
        Ok(if alt_only {
            Self::alt(key, shift)
        } else if control {
            Self::control(key, shift, option)
        } else {
            Self::new(key, shift, option)
        })
    }
}

/// Written the way `[keybindings]` reads it back.
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(n) = self.function_number() {
            return write!(f, "{}f{n}", if self.shift { "shift+" } else { "" });
        }
        if self.menu {
            return write!(f, "menu+{}", self.key);
        }
        if self.alt_only {
            let shift = if self.shift { "+shift" } else { "" };
            return write!(f, "alt{shift}+{}", self.key_name());
        }
        f.write_str(if self.control { "ctrl" } else { "mod" })?;
        if self.shift {
            f.write_str("+shift")?;
        }
        if self.option {
            f.write_str("+alt")?;
        }
        write!(f, "+{}", self.key_name())
    }
}

/// The key a typed letter came from, so `Ü` matches `ü`. A letter without a single lowercase
/// character, such as the Turkish `İ`, stays as typed.
pub fn lowercase(typed: char) -> char {
    let mut lower = typed.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(key), None) => key,
        _ => typed,
    }
}

/// Each overridden action's chords, by action name. An empty list removes the action's keys.
pub type KeyBindings = BTreeMap<String, Vec<Chord>>;

/// Makes `chord` the only key for `action`, taking it from any other action that lists it.
pub fn assign(bindings: &mut KeyBindings, action: &str, chord: Chord) {
    for chords in bindings.values_mut() {
        chords.retain(|bound| *bound != chord);
    }
    bindings.insert(action.to_owned(), vec![chord]);
}

#[cfg(test)]
mod tests {
    use super::{Chord, KeyBindings, assign};

    #[test]
    fn assigning_a_chord_takes_it_from_other_actions() {
        let k = Chord::new('k', false, false);
        let j = Chord::new('j', false, false);
        let mut bindings = KeyBindings::from([("find".to_owned(), vec![k, j])]);
        assign(&mut bindings, "new_tab", k);
        assert_eq!(bindings["find"], [j]);
        assert_eq!(bindings["new_tab"], [k]);
    }

    #[test]
    fn parses_modifiers_in_any_order_and_case() {
        assert_eq!(Chord::parse("mod+t"), Ok(Chord::new('t', false, false)));
        assert_eq!(
            Chord::parse("Shift + MOD + T"),
            Ok(Chord::new('t', true, false))
        );
        assert_eq!(Chord::parse("mod+alt+b"), Ok(Chord::new('b', false, true)));
        assert_eq!(
            Chord::parse("mod+option+["),
            Ok(Chord::new('[', false, true))
        );
        assert_eq!(Chord::parse("mod+plus"), Ok(Chord::new('=', false, false)));
        assert_eq!(
            Chord::parse("mod+shift+Ü"),
            Ok(Chord::new('ü', true, false))
        );
    }

    #[test]
    fn rejects_chords_that_cannot_reach_the_browser() {
        for bad in [
            "t",
            "shift+t",
            "mod+",
            "mod+ctrl+tab",
            "mod+mod+t",
            "mod+hyper+t",
            "mod+ ",
            "mod+üñ",
            "mod+\u{7f}",
            "mod+\u{9f}",
        ] {
            assert!(Chord::parse(bad).is_err(), "{bad}");
        }
        let error = Chord::parse("cmd+t").unwrap_err();
        assert!(error.contains("write mod"));
    }

    #[test]
    fn alt_chords_round_trip_on_every_platform() {
        for (text, chord) in [
            ("alt+1", Chord::alt('1', false)),
            ("alt+shift+ü", Chord::alt('ü', true)),
            ("alt+pageup", Chord::alt(Chord::PAGE_UP, false)),
        ] {
            assert_eq!(Chord::parse(text), Ok(chord));
            assert_eq!(chord.to_string(), text);
        }
        assert_eq!(
            Chord::parse("Shift + Option + 1"),
            Ok(Chord::alt('1', true))
        );
        // Control+Alt and Alt alone are different keys.
        assert_ne!(Chord::parse("alt+1"), Chord::parse("mod+alt+1"));
        for bad in ["alt+", "alt+ ", "alt+f4", "alt+left", "alt+alt+1"] {
            assert!(Chord::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn displays_as_it_parses() {
        for text in [
            "menu+z",
            "mod+tab",
            "f6",
            "shift+f6",
            "mod+shift+pageup",
            "mod+pagedown",
            "mod+t",
            "mod+shift+[",
            "mod+alt+b",
            "mod+shift+alt+=",
            "mod+ß",
            "mod+shift+ñ",
        ] {
            assert_eq!(Chord::parse(text).unwrap().to_string(), text);
        }
    }
}
