// SPDX-License-Identifier: GPL-3.0-only

//! A web page's pointer lock: the request, Escape releasing it, and a request the host never applies.

use super::page_undo::window;
use super::*;
use crate::engine::{Command, FakeEngine, Update, ViewCommand};
use elaris_ui::{Key, KeyEvent, Mods};

/// The pointer lock answers and releases the page received.
fn answers(fake: &FakeEngine) -> Vec<ViewCommand> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(
                _,
                command @ (ViewCommand::AnswerPointerLock(_) | ViewCommand::ReleasePointerLock),
            ) => Some(command),
            _ => None,
        })
        .collect()
}

/// One app frame at `clock`: drains the engine's updates and runs the pointer lock sync, then draws.
fn pump(runtime: &mut elaris_ui::Runtime<AppState>, clock: f64) {
    runtime.update_if(|state, tx| crate::app::poll(state, clock, tx));
    runtime.frame(clock);
}

#[test]
fn escape_releases_a_pointer_lock_the_page_holds() {
    let (mut runtime, fake) = window();
    let tab = runtime.state.browser.active_tab().unwrap().id();

    fake.updates.send(Update::PointerLock(tab, true)).unwrap();
    pump(&mut runtime, 0.1);
    runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    pump(&mut runtime, 0.2);

    assert_eq!(answers(&fake), [ViewCommand::ReleasePointerLock]);
}

#[test]
fn a_lock_the_host_never_applies_is_refused_after_the_wait() {
    let (mut runtime, fake) = window();
    let tab = runtime.state.browser.active_tab().unwrap().id();

    fake.updates.send(Update::PointerLock(tab, true)).unwrap();
    pump(&mut runtime, 0.1);
    pump(&mut runtime, 1.0);
    assert!(answers(&fake).is_empty(), "the request waits for the host");

    pump(&mut runtime, 3.5);
    assert_eq!(answers(&fake), [ViewCommand::ReleasePointerLock]);
    pump(&mut runtime, 4.0);
    assert!(
        answers(&fake).is_empty(),
        "a refused request is answered once"
    );
}

#[test]
fn the_page_ending_its_own_lock_clears_the_request() {
    let (mut runtime, fake) = window();
    let tab = runtime.state.browser.active_tab().unwrap().id();

    fake.updates.send(Update::PointerLock(tab, true)).unwrap();
    pump(&mut runtime, 0.1);
    fake.updates.send(Update::PointerLock(tab, false)).unwrap();
    pump(&mut runtime, 0.2);

    assert!(
        answers(&fake).is_empty(),
        "the engine already ended the lock, so nothing is sent back"
    );
}
