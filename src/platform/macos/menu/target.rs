// SPDX-License-Identifier: GPL-3.0-only

//! The Objective-C action target that receives menu clicks and menu-open refreshes.

use objc2_05::runtime::{AnyClass, AnyObject, AnyProtocol, ClassBuilder, Sel};
use objc2_05::{ClassType, msg_send, sel};
use objc2_app_kit_02::{NSApplication, NSEventModifierFlags, NSEventType};
use objc2_foundation_02::MainThreadMarker;

use super::dispatch::perform_action;
use super::items::{Action, EditAction, action_from_id};
use super::window::apply_menu_state;
use super::{APP_HANDLES, MENU_STATE, active_window};
use crate::app::AppState;
use crate::shortcuts::Shortcut;

fn menu_window() -> Option<elaris_ui::AppHandle<AppState>> {
    APP_HANDLES.with_borrow(|handles| {
        active_window()
            .and_then(|id| handles.get(&id))
            .or_else(|| handles.values().next())
            .cloned()
    })
}

unsafe extern "C" fn quit_elaris(_: &AnyObject, _: Sel, sender: &AnyObject) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    if let Some(event) = app.currentEvent()
        && unsafe { event.r#type() == NSEventType::KeyDown }
        && unsafe { event.modifierFlags() }
            .contains(NSEventModifierFlags::NSEventModifierFlagCommand)
        && let Some(handle) = menu_window()
    {
        if !unsafe { event.isARepeat() } {
            handle.update(AppState::quit_shortcut);
        }
        return;
    }
    unsafe { app.terminate(Some(sender)) };
}

fn window_action(tag: isize) -> Option<Action> {
    let action = action_from_id(tag)?;
    #[cfg(elaris_ui = "macos")]
    if let Action::Edit(edit) = action {
        let key = match edit {
            EditAction::Undo | EditAction::Redo => 'z',
            EditAction::Cut => 'x',
            EditAction::Copy => 'c',
            EditAction::Paste => 'v',
            EditAction::SelectAll => 'a',
        };
        if crate::platform::macos::customize::menu_key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Command(key),
            mods: elaris_ui::Mods {
                cmd: true,
                logo: true,
                shift: edit == EditAction::Redo,
                ..Default::default()
            },
        }) {
            return None;
        }
    }
    Some(action)
}

unsafe extern "C" fn menu_action(_: &AnyObject, _: Sel, sender: &AnyObject) {
    let tag: isize = unsafe { msg_send![sender, tag] };
    let Some(action) = window_action(tag) else {
        return;
    };
    let handle = menu_window();
    // AppKit dispatches key equivalents before the window sees them. Read repeat state
    // now; the queued update's transaction doesn't carry this event.
    let key_repeat = matches!(action, Action::Shortcut(_) | Action::Edit(EditAction::Undo))
        && MainThreadMarker::new()
            .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
            .is_some_and(|event| {
                // SAFETY: isARepeat is only valid on keyboard events.
                unsafe { event.r#type() == NSEventType::KeyDown && event.isARepeat() }
            });
    if let Some(handle) = handle {
        handle.update(move |state, tx| perform_action(state, action, key_repeat, tx));
    } else if key_repeat {
        // The first press is still opening a window.
    } else if action == Action::Shortcut(Shortcut::NewWindow) {
        crate::open_browser_window();
    } else if action == Action::Shortcut(Shortcut::NewPrivateWindow) {
        crate::open_private_browser_window();
    }
}

#[cfg(all(test, elaris_ui = "macos"))]
#[test]
fn edit_menu_bypasses_the_page_while_customize_is_showing() {
    use super::items::action_id;
    use crate::platform::macos::customize;
    use elaris_ui::{App, Env, Runtime};

    let mut app = App::new(crate::app_spec(AppState::new_window, false));
    customize::install(&mut app);
    let mut page = Runtime::new(
        AppState::new(Some("https://example.com")),
        crate::ui::view,
        (1280., 800.),
        Env::default(),
    );
    page.frame(0.016);
    page.update(|state, tx| tx.focus(crate::ui::viewport::focus_key(&state.browser), false));
    page.frame(0.016);
    let paste = Action::Edit(EditAction::Paste);
    assert_eq!(window_action(action_id(paste)), Some(paste));
    page.update(|state, tx| {
        crate::shortcuts::dispatch(state, Shortcut::CustomizeAppearance, tx);
        state.customize.as_mut().unwrap().screen_anchor = Some([0., 0., 1., 1.]);
        customize::poll(state);
        assert_eq!(
            tx.focused(),
            Some(crate::ui::viewport::focus_key(&state.browser))
        );
        for edit in [
            EditAction::Paste,
            EditAction::Cut,
            EditAction::Copy,
            EditAction::SelectAll,
            EditAction::Undo,
            EditAction::Redo,
        ] {
            assert_eq!(window_action(action_id(Action::Edit(edit))), None);
        }
        state.close_customize();
        customize::poll(state);
    });
    assert_eq!(window_action(action_id(paste)), Some(paste));
}

#[cfg(all(test, elaris_ui = "macos"))]
#[test]
fn edit_menu_follows_the_key_browser_while_customize_is_still_shown() {
    use super::items::action_id;
    use crate::platform::macos::customize;
    use elaris_ui::{App, Env, Runtime};

    let mut app = App::new(crate::app_spec(AppState::new_window, false));
    customize::install(&mut app);
    let mut page = Runtime::new(
        AppState::new(Some("https://example.com")),
        crate::ui::view,
        (1280., 800.),
        Env::default(),
    );
    page.frame(0.016);
    page.update(|state, tx| {
        crate::shortcuts::dispatch(state, Shortcut::CustomizeAppearance, tx);
        state.customize.as_mut().unwrap().screen_anchor = Some([0., 0., 1., 1.]);
        customize::poll(state);
        crate::app::on_window_focus(state, true, tx);
        crate::shortcuts::dispatch(state, Shortcut::FocusOmnibox, tx);
    });
    page.frame(0.016);
    page.update(|state, tx| {
        assert!(state.customize.is_some());
        assert_eq!(tx.focused(), Some("omnibox-input"));
    });
    let mut other = AppState::new(None);
    for browser in [&mut page.state, &mut other] {
        crate::app::on_window_focus(browser, true, &mut Default::default());
        for edit in [
            EditAction::Paste,
            EditAction::Cut,
            EditAction::Copy,
            EditAction::SelectAll,
            EditAction::Undo,
            EditAction::Redo,
        ] {
            let action = Action::Edit(edit);
            assert_eq!(window_action(action_id(action)), Some(action));
        }
        crate::app::on_window_focus(browser, false, &mut Default::default());
    }
    page.state.close_customize();
    customize::poll(&mut page.state);
}

unsafe extern "C" fn refresh_from_menu(_: &AnyObject, _: Sel, _: &AnyObject) {
    MENU_STATE.with(|slot| {
        if let Some(snapshot) = *slot.borrow()
            && let Some(mtm) = MainThreadMarker::new()
        {
            apply_menu_state(snapshot, mtm);
        }
    });
}

pub(super) fn menu_target_class() -> &'static AnyClass {
    const NAME: &str = "ElarisApplicationMenuTarget";
    if let Some(class) = AnyClass::get(NAME) {
        return class;
    }
    let mut builder = ClassBuilder::new(NAME, objc2_05::runtime::NSObject::class())
        .expect("register Elaris menu target");
    if let Some(protocol) = AnyProtocol::get("NSMenuDelegate") {
        builder.add_protocol(protocol);
    }
    unsafe {
        builder.add_method(
            sel!(quitElaris:),
            quit_elaris as unsafe extern "C" fn(_, _, _),
        );
        builder.add_method(
            sel!(menuAction:),
            menu_action as unsafe extern "C" fn(_, _, _),
        );
        builder.add_method(
            sel!(menuNeedsUpdate:),
            refresh_from_menu as unsafe extern "C" fn(_, _, _),
        );
    }
    builder.register()
}
