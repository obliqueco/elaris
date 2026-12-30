// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Engine, Owner, Update, ViewCommand};
use elaris::ladybird::{ExtensionBindings, SessionBindings};
use elaris_core::context::ContainerId;

const NEW_TAB: &str = "moz-extension://00000000-0000-4000-8000-000000000001/tab.html?new#top";

#[test]
fn sidebar_shortcut_does_not_need_the_primary_command_modifier() {
    let mut state = AppState::new(Some("example.org"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    fake.updates
        .send(Update::ExtensionBindings(ExtensionBindings {
            normal: vec!["Alt+Shift+Y".into()],
            ..Default::default()
        }))
        .unwrap();
    state.browser.poll();
    let event = KeyEvent {
        key: Key::Text("Y".into()),
        mods: elaris_ui::Mods {
            alt: true,
            shift: true,
            ..Default::default()
        },
    };
    assert!(on_key(&mut state, &event, &mut Tx::default()));
    assert!(fake.commands.try_iter().any(
        |c| matches!(c, Command::View(_,ViewCommand::ExtensionShortcut(s)) if s == "Alt+Shift+Y")
    ));
}

fn bindings() -> Update {
    Update::ExtensionBindings(ExtensionBindings {
        normal: vec!["Ctrl+Shift+Y".into(), "Ctrl+T".into()],
        private: vec!["Ctrl+Shift+Y".into()],
        new_tab: Some(NEW_TAB.into()),
        ..Default::default()
    })
}

#[test]
fn extension_commands_target_the_current_view_and_leave_browser_chords_alone() {
    let mut state = AppState::new(Some("example.org"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    fake.updates.send(bindings()).unwrap();
    state.browser.poll();
    let tab = state.browser.active_tab().unwrap().id();
    let mut tx = Tx::default();
    let key = |c, shift| KeyEvent {
        key: Key::Command(c),
        mods: elaris_ui::Mods {
            cmd: true,
            shift,
            ..Default::default()
        },
    };
    assert!(!on_key(&mut state, &key('x', false), &mut tx));
    assert!(on_key(&mut state, &key('x', true), &mut tx));
    assert!(on_key(&mut state, &key('y', true), &mut tx));
    assert!(on_key(&mut state, &key('t', false), &mut tx));
    let shortcuts: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(id, ViewCommand::ExtensionShortcut(key)) => Some((id, key)),
            _ => None,
        })
        .collect();
    assert_eq!(shortcuts, [(tab, "Ctrl+Shift+Y".to_owned())]);
    assert_eq!(state.browser.active_tab().unwrap().url, NEW_TAB);
    assert!(!state.omnibox.open);
    fake.updates
        .send(Update::ExtensionBindings(Default::default()))
        .unwrap();
    state.browser.poll();
    assert!(!on_key(&mut state, &key('y', true), &mut tx));
    app::open_new_tab_omnibox(&mut state, &mut tx);
    assert!(state.omnibox.open);
    assert_eq!(state.browser.tabs().len(), 2);
}

#[test]
fn new_tab_override_is_ordinary_only_and_private_commands_require_permission() {
    let (engine, fake) = Engine::fake();
    fake.updates.send(bindings()).unwrap();
    let access = Default::default();
    let private = engine.in_mode(true);
    assert!(private.updates_for(Vec::new, true).is_empty());
    assert!(private.extension_new_tab(&access).is_none());
    assert!(!private.has_extension_shortcut("Ctrl+T"));
    assert!(private.has_extension_shortcut("Ctrl+Shift+Y"));
    let other = engine.owned_by(Owner {
        container: ContainerId::from_raw(2).unwrap(),
        ..Owner::DEFAULT
    });
    assert!(other.extension_new_tab(&access).is_none());
    assert!(!other.has_extension_shortcut("Ctrl+Shift+Y"));
    assert_eq!(engine.extension_new_tab(&access).as_deref(), Some(NEW_TAB));
    assert!(elaris_core::address::url_for_address(NEW_TAB).is_err());
}

#[test]
fn a_container_uses_only_what_extensions_turned_on_for_it_bind() {
    let (engine, fake) = Engine::fake();
    let container = |id| Owner {
        container: ContainerId::from_raw(id).unwrap(),
        ..Owner::DEFAULT
    };
    let granted = engine.owned_by(container(2));
    let mut access = elaris_core::extension_access::ExtensionAccess::default();
    access.set("tabs", container(2).profile, container(2).container, true);
    let page = "moz-extension://00000000-0000-4000-8000-000000000002/tab.html";
    fake.updates
        .send(Update::ExtensionBindings(ExtensionBindings {
            normal: vec!["Ctrl+Shift+Y".into()],
            sessions: vec![SessionBindings {
                session: 9,
                container: Some(container(2).key()),
                keys: vec!["Ctrl+Shift+U".into()],
                new_tab: Some(page.into()),
                new_tab_owner: Some("tabs".into()),
            }],
            ..Default::default()
        }))
        .unwrap();
    assert!(granted.updates_for(Vec::new, true).is_empty());
    assert_eq!(granted.extension_new_tab(&access).as_deref(), Some(page));
    assert!(granted.has_extension_shortcut("Ctrl+Shift+U"));
    assert!(!granted.has_extension_shortcut("Ctrl+Shift+Y"));

    // The ordinary container keeps its own, and private windows and other containers get nothing.
    assert!(engine.has_extension_shortcut("Ctrl+Shift+Y"));
    for other in [
        engine.clone(),
        granted.in_mode(true),
        engine.owned_by(container(3)),
    ] {
        assert!(!other.has_extension_shortcut("Ctrl+Shift+U"));
        assert!(other.extension_new_tab(&access).is_none());
    }
}

#[test]
fn initial_override_waits_for_the_engine_without_replacing_typed_input() {
    for typed in ["", "work"] {
        let mut state = AppState::new_window();
        let id = state.browser.active_tab().unwrap().id();
        state.sync_omnibox_tab();
        state.omnibox.input.replace_text(typed.to_owned());
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        fake.updates.send(bindings()).unwrap();
        app::poll(&mut state, 0.0, &mut Tx::default());
        let tab = state.browser.active_tab().unwrap();
        assert_eq!(tab.id(), id);
        if typed.is_empty() {
            assert_eq!(tab.url, NEW_TAB);
            assert!(!tab.can_go_back);
            assert!(!state.omnibox.open);
        } else {
            assert!(tab.is_internal());
            assert_eq!(state.omnibox.input.text, typed);
        }
    }
}

#[test]
fn sign_in_tab_is_adopted_without_a_second_load_and_can_close_itself() {
    let mut state = AppState::new(Some("example.org"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let opener = state.browser.active_tab().unwrap().id();
    fake.updates
        .send(Update::SourceTab(opener, 81, true))
        .unwrap();
    state.browser.poll();
    let auth = state.browser.active_tab().unwrap().id();
    assert_ne!(auth, opener);
    let commands: Vec<_> = fake.commands.try_iter().collect();
    assert!(commands.iter().any(|command| matches!(command, Command::AdoptPopup { source, request: 81, tab, .. } if *source == opener && *tab == auth)));
    assert!(!commands.iter().any(
        |command| matches!(command, Command::View(tab, ViewCommand::Load(_)) if *tab == auth)
    ));
    fake.updates.send(Update::PopupClosed(auth)).unwrap();
    state.browser.poll();
    assert!(state.browser.tab(auth).is_none());
    assert_eq!(state.browser.active_tab().unwrap().id(), opener);
}
