// SPDX-License-Identifier: GPL-3.0-only

//! Browser command identities, shortcut resolution and keybinding overrides.
//! The application translates native input into chords and dispatches resolved actions.

mod catalogue;
mod chords;

use std::sync::RwLock;

use elaris_core::keybindings::{Chord, KeyBindings};

pub use catalogue::{Binding, Shortcut, settings_list, title};
use catalogue::{DEFAULTS, RESERVED, names};
pub use chords::{chord_keycaps, chord_label, typed_chord};

/// The keymap in use, shared by every window like the menu bar. `None` until the configuration
/// is first applied, which means [`DEFAULTS`].
static KEYMAP: RwLock<Option<Vec<Binding>>> = RwLock::new(None);

fn with_keymap<R>(read: impl FnOnce(&[Binding]) -> R) -> R {
    let keymap = KEYMAP.read().expect("keymap lock poisoned");
    read(keymap.as_deref().unwrap_or(DEFAULTS))
}

/// A `[keybindings]` entry the keymap could not use, and the action it belongs to when the name
/// is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub shortcut: Option<Shortcut>,
    pub message: String,
}

/// Merges `[keybindings]` into the defaults. An overridden action keeps only the chords it is
/// given, and a chord it claims is taken from whichever action had it by default. Returns the
/// keymap and each override that could not be used.
fn resolve(overrides: &KeyBindings) -> (Vec<Binding>, Vec<Conflict>) {
    let mut keymap: Vec<Binding> = Vec::new();
    let mut overridden = Vec::new();
    let mut issues = Vec::new();
    for (name, chords) in overrides {
        let Some((shortcut, _)) = names().find(|(_, known)| known == name) else {
            issues.push(Conflict {
                shortcut: None,
                message: format!("Unknown action [keybindings].{name}"),
            });
            continue;
        };
        if chords
            .iter()
            .any(|chord| chord.menu != shortcut.menu_only())
            || (shortcut.menu_only() && chords.len() > 1)
        {
            let expected = if shortcut.menu_only() {
                "one menu key such as menu+z"
            } else {
                "a browser shortcut"
            };
            issues.push(Conflict {
                shortcut: Some(shortcut),
                message: format!("[keybindings].{name} needs {expected}"),
            });
            continue;
        }
        let supported = |chord: &Chord| !cfg!(target_os = "macos") || !chord.alt_only;
        if chords.is_empty() || chords.iter().any(supported) {
            overridden.push(shortcut);
        }
        for &chord in chords {
            let problem = if !supported(&chord) {
                "is unavailable on macOS because Option types characters".to_owned()
            } else if let Some(owner) = reserved_by(chord) {
                format!("is reserved for {owner}")
            } else if let Some(taken) = shortcut_in(&keymap, chord) {
                let other = title(taken).to_lowercase();
                format!("is also set for {other}")
            } else {
                keymap.push(Binding { shortcut, chord });
                continue;
            };
            issues.push(Conflict {
                shortcut: Some(shortcut),
                message: format!("[keybindings].{name}: {} {problem}", chord_label(chord)),
            });
        }
    }
    let claimed: Vec<Chord> = keymap.iter().map(|binding| binding.chord).collect();
    keymap.extend(DEFAULTS.iter().copied().filter(|binding| {
        !overridden.contains(&binding.shortcut) && !claimed.contains(&binding.chord)
    }));
    (keymap, issues)
}

/// Installs the process-wide keymap. Callers refresh platform menus after the lock is released.
pub fn install(overrides: &KeyBindings) -> Vec<String> {
    let (keymap, issues) = resolve(overrides);
    *KEYMAP.write().expect("keymap lock poisoned") = Some(keymap);
    issues.into_iter().map(|issue| issue.message).collect()
}

impl Shortcut {
    /// The chord that runs this shortcut, if it has one.
    pub fn binding(self) -> Option<Binding> {
        with_keymap(|keymap| {
            keymap
                .iter()
                .copied()
                .find(|binding| binding.shortcut == self)
        })
    }

    /// The chords this shortcut has without `[keybindings]`, the one menus show first.
    pub fn default_chords(self) -> impl Iterator<Item = Chord> {
        DEFAULTS
            .iter()
            .filter(move |binding| binding.shortcut == self)
            .map(|binding| binding.chord)
    }
}

/// Commands that can run directly from the palette or shortcuts panel.
pub fn command_list() -> &'static [(&'static str, Shortcut, String)] {
    static LIST: std::sync::LazyLock<Vec<(&str, Shortcut, String)>> =
        std::sync::LazyLock::new(|| {
            settings_list()
                .iter()
                .filter(|(_, action, _)| !action.menu_only())
                .cloned()
                .collect()
        });
    &LIST
}

/// The overrides in `[keybindings]` the keymap could not use.
pub fn conflicts(overrides: &KeyBindings) -> Vec<Conflict> {
    resolve(overrides).1
}

/// What a reserved chord does, if `chord` is one.
pub fn reserved_by(chord: Chord) -> Option<&'static str> {
    RESERVED
        .iter()
        .find(|(reserved, _)| *reserved == chord)
        .map(|(_, owner)| *owner)
}

pub fn browser_chords() -> Vec<Chord> {
    with_keymap(|keymap| {
        keymap
            .iter()
            .map(|binding| binding.chord)
            .filter(|chord| !chord.menu)
            .chain(RESERVED.iter().map(|(chord, _)| *chord))
            .collect()
    })
}

/// The action `chord` runs now, if any.
pub fn owner(chord: Chord) -> Option<Shortcut> {
    with_keymap(|keymap| shortcut_in(keymap, chord))
}

/// Resolve a chord against the current keymap.
pub fn shortcut(pressed: Chord) -> Option<Shortcut> {
    owner(pressed)
}

/// Resolve a chord without replacing the process-wide keymap.
pub fn shortcut_with_overrides(overrides: &KeyBindings, chord: Chord) -> Option<Shortcut> {
    shortcut_in(&resolve(overrides).0, chord)
}

fn shortcut_in(keymap: &[Binding], chord: Chord) -> Option<Shortcut> {
    keymap
        .iter()
        .find(|binding| binding.chord == chord)
        .map(|binding| binding.shortcut)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn keycaps_list_modifiers_first_then_the_key() {
        let chord = Chord {
            menu: false,
            alt_only: false,
            control: false,
            key: 't',
            shift: true,
            option: true,
        };
        let expected: &[&str] = if cfg!(target_os = "macos") {
            &["⌥", "⇧", "⌘", "T"]
        } else {
            &["Ctrl", "Shift", "Alt", "T"]
        };
        assert_eq!(chord_keycaps(chord), expected);
        let plain = Chord {
            menu: false,
            alt_only: false,
            control: false,
            key: 'w',
            shift: false,
            option: false,
        };
        assert_eq!(chord_keycaps(plain).len(), 2);
    }

    fn press(key: char, shift: bool) -> Option<Shortcut> {
        shortcut(typed_chord(key, shift, false))
    }

    fn press_alt(key: char, shift: bool) -> Option<Shortcut> {
        shortcut(typed_chord(key, shift, true))
    }

    #[test]
    fn knows_the_browser_shortcuts() {
        assert_eq!(press('n', false), Some(Shortcut::NewWindow));
        assert_eq!(press('n', true), Some(Shortcut::NewPrivateWindow));
        assert_eq!(press('t', false), Some(Shortcut::NewTab));
        assert_eq!(press('t', true), Some(Shortcut::ReopenClosedTab));
        assert_eq!(press('T', true), Some(Shortcut::ReopenClosedTab));
        assert_eq!(press('w', false), Some(Shortcut::Close));
        assert_eq!(press('W', true), Some(Shortcut::ClosePinnedTab));
        assert_eq!(press('H', true), Some(Shortcut::BackToPinnedPage));
        assert_eq!(press('P', true), Some(Shortcut::TogglePin));
        assert_eq!(press('l', false), Some(Shortcut::FocusOmnibox));
        assert_eq!(press('c', true), Some(Shortcut::CopyAddress));
        assert_eq!(press('r', false), Some(Shortcut::Reload));
        assert_eq!(press('R', true), Some(Shortcut::ReloadBypassingCache));
        assert_eq!(press('=', false), Some(Shortcut::ZoomIn));
        assert_eq!(press('-', false), Some(Shortcut::ZoomOut));
        assert_eq!(press('0', false), Some(Shortcut::ResetZoom));
        assert_eq!(press('f', false), Some(Shortcut::Find));
        assert_eq!(press('g', false), Some(Shortcut::FindNext));
        assert_eq!(press('G', true), Some(Shortcut::FindPrevious));
        assert_eq!(press('s', false), Some(Shortcut::ToggleSidebar));
        assert_eq!(press(',', false), Some(Shortcut::OpenSettings));
        assert_eq!(press('{', true), Some(Shortcut::PreviousTab));
        assert_eq!(press(']', true), Some(Shortcut::NextTab));
        assert_eq!(press('1', false), Some(Shortcut::SelectTab(0)));
        assert_eq!(press('8', false), Some(Shortcut::SelectTab(7)));
        assert_eq!(press('9', false), Some(Shortcut::SelectLastTab));
        assert_eq!(press('d', false), Some(Shortcut::BookmarkPage));
        assert_eq!(press('D', true), Some(Shortcut::BookmarkAllTabs));
        assert_eq!(press_alt('s', false), Some(Shortcut::SleepTab));
        assert_eq!(press_alt('S', true), None);
        assert_eq!(press('O', true), Some(Shortcut::SearchBookmarks));
        assert_eq!(press('?', true), Some(Shortcut::OpenShortcutCheatsheet));
        assert_eq!(press_alt('b', false), Some(Shortcut::OpenBookmarks));
        assert_eq!(press_alt('b', true), Some(Shortcut::ToggleBookmarksBar));
        assert_eq!(press_alt('ı', true), Some(Shortcut::ToggleBookmarksBar));
    }

    #[test]
    fn shift_i_inspects_the_page_and_option_shift_i_inspects_performance() {
        assert_eq!(press('I', true), Some(Shortcut::ToggleDevTools));
        assert_eq!(
            press_alt('I', true),
            Some(Shortcut::OpenPerformanceInspector)
        );
        #[cfg(target_os = "macos")]
        assert_eq!(press_alt('i', false), Some(Shortcut::ToggleDevTools));
    }

    #[test]
    fn every_binding_answers_to_its_own_chord() {
        // A chord shadowed by an earlier entry, or listed twice, fails here.
        for binding in DEFAULTS {
            assert_eq!(
                shortcut(binding.chord),
                Some(binding.shortcut),
                "{binding:?}"
            );
            assert!(
                binding.shortcut.name().is_some(),
                "{binding:?} has no [keybindings] name"
            );
        }
    }

    fn overrides(entries: &[(&str, &[&str])]) -> KeyBindings {
        entries
            .iter()
            .map(|(name, chords)| {
                let chords = chords
                    .iter()
                    .map(|text| Chord::parse(text).unwrap())
                    .collect();
                ((*name).to_owned(), chords)
            })
            .collect()
    }

    #[test]
    fn all_default_shortcuts_are_listed_remappable_and_clearable() {
        for binding in DEFAULTS {
            let action = binding.shortcut;
            let name = action.name().unwrap();
            assert!(
                settings_list().iter().any(|(_, entry, _)| *entry == action),
                "{name}"
            );
            assert_eq!(Chord::parse(&binding.chord.to_string()), Ok(binding.chord));
            let replacement = if action.menu_only() {
                "menu+j"
            } else {
                "mod+shift+alt+j"
            };
            let (changed, errors) = resolve(&overrides(&[(name, &[replacement])]));
            assert!(errors.is_empty(), "{name}: {errors:?}");
            assert_eq!(
                shortcut_in(&changed, Chord::parse(replacement).unwrap()),
                Some(action)
            );
            assert_eq!(shortcut_in(&changed, binding.chord), None, "{name}");
            let (cleared, _) = resolve(&overrides(&[(name, &[])]));
            assert!(
                !cleared.iter().any(|entry| entry.shortcut == action),
                "{name}"
            );
        }
    }

    #[test]
    fn menu_letters_are_scoped_to_menu_actions() {
        let (keymap, issues) = resolve(&overrides(&[
            ("new_tab", &["menu+x"]),
            ("hibernate_tab_menu", &["mod+j"]),
        ]));
        assert_eq!(issues.len(), 2);
        assert_eq!(
            shortcut_in(&keymap, Chord::menu_letter('z')),
            Some(Shortcut::SleepTabMenu)
        );
        assert_eq!(
            shortcut_in(&keymap, Chord::new('t', false, false)),
            Some(Shortcut::NewTab)
        );
        assert!(!browser_chords().iter().any(|chord| chord.menu));
        assert!(
            !command_list()
                .iter()
                .any(|(_, action, _)| action.menu_only())
        );
    }

    #[test]
    fn overrides_replace_an_actions_keys_and_take_their_chords() {
        let (keymap, issues) = resolve(&overrides(&[
            ("new_tab", &["mod+y"]),
            ("toggle_sidebar", &["mod+shift+t", "mod+alt+s"]),
            ("copy_address", &[]),
        ]));
        assert!(issues.is_empty(), "{issues:?}");
        let run = |text| shortcut_in(&keymap, Chord::parse(text).unwrap());
        assert_eq!(run("mod+y"), Some(Shortcut::NewTab));
        assert_eq!(run("mod+t"), None);
        assert_eq!(run("mod+shift+t"), Some(Shortcut::ToggleSidebar));
        assert_eq!(run("mod+alt+s"), Some(Shortcut::ToggleSidebar));
        assert_eq!(run("mod+s"), None);
        assert_eq!(run("mod+shift+c"), None);
        assert_eq!(run("mod+w"), Some(Shortcut::Close));
        // The first chord an override lists is the one menus show.
        let sidebar = keymap
            .iter()
            .find(|b| b.shortcut == Shortcut::ToggleSidebar);
        assert_eq!(sidebar.unwrap().chord, Chord::parse("mod+shift+t").unwrap());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn alt_alone_is_its_own_chord_and_leaves_control_alt_alone() {
        let alt_1 = Chord::alt('1', false);
        assert_eq!(chord_label(alt_1), "Alt+1");
        assert_eq!(chord_label(Chord::alt('b', true)), "Alt+Shift+B");
        // Nothing uses Alt alone until the user says so.
        assert!(DEFAULTS.iter().all(|binding| !binding.chord.alt_only));

        let (keymap, issues) = resolve(&overrides(&[
            ("select_tab_1", &["alt+1"]),
            ("find", &["alt+tab"]),
        ]));
        assert_eq!(shortcut_in(&keymap, alt_1), Some(Shortcut::SelectTab(0)));
        assert_eq!(
            shortcut_in(&keymap, Chord::new('1', false, true)),
            Some(Shortcut::SelectSpace(0))
        );
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[0].message,
            "[keybindings].find: Alt+Tab is reserved for switching windows"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn option_typing_skips_only_alt_chords_and_preserves_explicit_clears() {
        let (keymap, issues) = resolve(&overrides(&[
            ("find", &["alt+1", "mod+g"]),
            ("reload", &["alt+shift+2"]),
            ("new_tab", &[]),
        ]));
        let run = |text| shortcut_in(&keymap, Chord::parse(text).unwrap());
        assert_eq!(run("alt+1"), None);
        assert_eq!(run("alt+shift+2"), None);
        assert_eq!(run("mod+g"), Some(Shortcut::Find));
        assert_eq!(run("mod+f"), None);
        assert_eq!(run("mod+r"), Some(Shortcut::Reload));
        assert_eq!(run("mod+t"), None);
        assert_eq!(issues.len(), 2);
        assert_eq!(
            issues[0].message,
            "[keybindings].find: ⌥1 is unavailable on macOS because Option types characters"
        );
        assert_eq!(issues[1].shortcut, Some(Shortcut::Reload));
    }

    #[test]
    fn non_english_letters_match_the_chords_saved_for_them() {
        for (typed, shift, saved) in [
            ('ü', false, "mod+ü"),
            ('Ü', true, "mod+shift+ü"),
            // Caps Lock types the capital without Shift.
            ('Ü', false, "mod+ü"),
            ('ß', false, "mod+ß"),
            // A dotless i without Option is a Turkish key, not US Option-B.
            ('ı', false, "mod+ı"),
            ('Д', true, "mod+shift+д"),
            // The lowercase of this Turkish letter is two characters.
            ('İ', true, "mod+shift+İ"),
        ] {
            let pressed = typed_chord(typed, shift, false);
            assert_eq!(pressed.to_string(), saved);
            let (keymap, issues) = resolve(&overrides(&[("new_tab", &[saved])]));
            assert!(issues.is_empty(), "{issues:?}");
            assert_eq!(shortcut_in(&keymap, pressed), Some(Shortcut::NewTab));
        }
    }

    #[test]
    fn unusable_overrides_are_reported_and_skipped() {
        let (keymap, issues) = resolve(&overrides(&[
            ("open_task_manager", &["mod+k"]),
            ("reload", &["mod+k"]),
            ("find", &["mod+c"]),
            ("teleport", &["mod+j"]),
        ]));
        let (copy, palette) = if cfg!(target_os = "macos") {
            ("⌘C", "⌘K")
        } else {
            ("Ctrl+C", "Ctrl+K")
        };
        // `find` sorts before `open_task_manager` and `reload`, and `open_task_manager` claims
        // mod+k before `reload` does.
        assert_eq!(
            issues,
            [
                Conflict {
                    shortcut: Some(Shortcut::Find),
                    message: format!("[keybindings].find: {copy} is reserved for Copy"),
                },
                Conflict {
                    shortcut: Some(Shortcut::Reload),
                    message: format!(
                        "[keybindings].reload: {palette} is also set for task manager"
                    ),
                },
                Conflict {
                    shortcut: None,
                    message: "Unknown action [keybindings].teleport".into(),
                },
            ]
        );
        let run = |text| shortcut_in(&keymap, Chord::parse(text).unwrap());
        assert_eq!(run("mod+k"), Some(Shortcut::OpenTaskManager));
        assert_eq!(run("mod+r"), None);
        assert_eq!(run("mod+f"), None);
    }

    #[test]
    fn shifted_space_chords_accept_the_typed_punctuation() {
        assert_eq!(press_alt('<', true), Some(Shortcut::MoveTabPreviousSpace));
        assert_eq!(press_alt('>', true), Some(Shortcut::MoveTabNextSpace));
    }

    #[test]
    fn palette_actions_can_be_assigned_and_number_keys_can_be_cleared() {
        for &(_, action, _) in command_list() {
            let name = action.name().unwrap();
            let (map, issues) = resolve(&overrides(&[(name, &["mod+1"])]));
            assert!(issues.is_empty());
            assert_eq!(
                shortcut_in(&map, Chord::new('1', false, false)),
                Some(action)
            );
            let (cleared, issues) = resolve(&overrides(&[(name, &[])]));
            assert!(issues.is_empty());
            if let Some(binding) = action.binding() {
                assert_eq!(shortcut_in(&cleared, binding.chord), None);
            }
        }
    }

    #[test]
    fn every_named_action_is_distinct() {
        let names: Vec<_> = names().collect();
        for (index, (shortcut, name)) in names.iter().enumerate() {
            assert!(
                names[index + 1..]
                    .iter()
                    .all(|(other, other_name)| other != shortcut && other_name != name),
                "{name}"
            );
        }
    }

    #[test]
    fn element_picker_can_be_reassigned_without_taking_cut() {
        assert_eq!(press('x', true), Some(Shortcut::ZapElement));
        let (map, issues) = resolve(&overrides(&[("zap_element", &["mod+alt+x"])]));
        assert!(issues.is_empty());
        assert_eq!(shortcut_in(&map, Chord::new('x', true, false)), None);
        assert_eq!(
            shortcut_in(&map, Chord::new('x', false, true)),
            Some(Shortcut::ZapElement)
        );
    }

    #[test]
    fn menus_show_the_registry_chord() {
        let back = Shortcut::Back.binding().unwrap();
        assert_eq!(back.chord, Chord::new('[', false, false));
        assert!(Shortcut::OpenBookmarks.binding().unwrap().chord.option);
        assert_eq!(Shortcut::OpenTaskManager.binding(), None);
    }

    #[test]
    fn leaves_other_keys_alone() {
        assert_eq!(press('q', true), None);
        assert_eq!(press('[', false), Some(Shortcut::Back));
        assert_eq!(press(']', false), Some(Shortcut::Forward));
        assert_eq!(press('0', true), None);
        assert_eq!(press('q', false), None);
        assert_eq!(press('c', false), None);
        assert_eq!(press('x', false), None);
    }
}
