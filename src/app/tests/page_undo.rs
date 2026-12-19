// SPDX-License-Identifier: GPL-3.0-only

//! Undo and redo chords typed in a web page.

use super::*;
use crate::engine::{Command, Engine, FakeEngine, ViewCommand};
use elaris::engine_api::{Key as PageKey, KeyEvent as PageKeyEvent, modifier};
use elaris_ui::{Env, Key, KeyEvent, Mods, PhysicalInput, PhysicalKeyCode, Runtime};

const PRIMARY: i32 = if cfg!(target_os = "macos") {
    modifier::SUPER
} else {
    modifier::CTRL
};

/// A window whose page has the keyboard.
pub(super) fn window() -> (Runtime<AppState>, FakeEngine) {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        Env::new(false, 1.0),
    );
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
    });
    runtime.frame(0.1);
    fake.commands.try_iter().for_each(drop);
    (runtime, fake)
}

/// The primary modifier as the window reports it: `cmd`, and the key it is on this platform.
pub(super) fn primary(shift: bool) -> Mods {
    Mods {
        cmd: true,
        ctrl: cfg!(not(target_os = "macos")),
        logo: cfg!(target_os = "macos"),
        shift,
        ..Mods::default()
    }
}

pub(super) fn send(
    runtime: &mut Runtime<AppState>,
    code: PhysicalKeyCode,
    key: Key,
    mods: Mods,
    pressed: bool,
    repeat: bool,
) {
    let input = PhysicalInput::Key {
        key: code,
        mods,
        pressed,
        repeat,
        text: None,
        consumed_mods: Default::default(),
    };
    runtime.physical_key_input(input, KeyEvent { key, mods }, None);
    runtime.frame(0.2);
}

fn page_keys(fake: &FakeEngine) -> Vec<PageKeyEvent> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::Key(key)) => Some(key),
            _ => None,
        })
        .collect()
}

#[test]
fn undo_and_redo_reach_the_page_and_are_released() {
    let (mut runtime, fake) = window();
    let shifted = if cfg!(target_os = "macos") { 'z' } else { 'Z' };
    let mut chords = vec![
        (PhysicalKeyCode::KeyZ, 'z', false, 'z'),
        (PhysicalKeyCode::KeyZ, 'z', true, shifted),
    ];
    // Command-Y opens History on macOS.
    if cfg!(not(target_os = "macos")) {
        chords.push((PhysicalKeyCode::KeyY, 'y', false, 'y'));
    }
    for (code, typed, shift, expected) in chords {
        let mods = primary(shift);
        let chord = Key::Command(typed);
        send(&mut runtime, code, chord.clone(), mods, true, false);
        send(&mut runtime, code, chord, mods, true, true);
        // The modifiers are let go first, so the release arrives as a plain letter.
        let plain = Key::Text(typed.to_string());
        send(&mut runtime, code, plain, Mods::default(), false, false);

        let held = PRIMARY | if shift { modifier::SHIFT } else { 0 };
        let event = |pressed, repeat, modifiers| PageKeyEvent {
            key: PageKey::Character(expected),
            pressed,
            modifiers,
            repeat,
        };
        assert_eq!(
            page_keys(&fake),
            [
                event(true, false, held),
                event(true, true, held),
                event(false, false, 0)
            ],
            "{typed} with shift {shift}"
        );
    }
}

#[test]
fn a_letter_typed_before_the_modifier_is_still_released() {
    let (mut runtime, fake) = window();
    let code = PhysicalKeyCode::KeyK;
    let typed = Key::Text("k".into());
    send(&mut runtime, code, typed, Mods::default(), true, false);
    send(
        &mut runtime,
        code,
        Key::Command('k'),
        primary(false),
        false,
        false,
    );
    let keys = page_keys(&fake);
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(keys[0].pressed && !keys[1].pressed);
    assert_eq!(keys[1].key, PageKey::Character('k'));
}

#[test]
fn a_shifted_browser_shortcut_still_runs_and_stays_out_of_the_page() {
    let (mut runtime, fake) = window();
    let code = PhysicalKeyCode::Slash;
    let chord = Key::Command('/');
    let mods = primary(true);
    send(&mut runtime, code, chord.clone(), mods, true, false);
    send(&mut runtime, code, chord, mods, false, false);
    assert!(runtime.state.shortcut_cheatsheet_open);
    assert_eq!(page_keys(&fake), []);
}

/// The macOS Redo behind Command-Y sends its chord with `cmd` alone.
#[test]
fn a_redo_chord_made_by_the_app_holds_the_primary_modifier() {
    let (mut runtime, fake) = window();
    let chord = KeyEvent {
        key: Key::Command('z'),
        mods: Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    };
    for pressed in [true, false] {
        assert!(runtime.state.browser.key(&chord, pressed, false, None));
    }
    let keys = page_keys(&fake);
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(
        keys.iter()
            .all(|key| key.modifiers == PRIMARY | modifier::SHIFT)
    );
}
