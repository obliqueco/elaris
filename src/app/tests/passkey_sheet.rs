// SPDX-License-Identifier: GPL-3.0-only

//! The passkey sheet blocks only its page, and hands the keyboard back when it goes.

use super::passkey_shots::{deliver, runtime, step};
use super::settle;

fn pin() -> elaris::engine_api::PasskeyPrompt {
    step(
        1,
        r#""step":"pin","reason":"security_key_required","shortest":4"#,
    )
}

#[test]
fn the_sheet_covers_its_page_and_leaves_the_sidebar_usable() {
    let (mut runtime, tab) = runtime(false);
    deliver(&mut runtime, tab, 0.0, Some(Some(pin())));
    settle(&mut runtime);
    let pane = format!("web-pane-{}", tab.raw());
    let (page, _) = runtime.presented(&pane).expect("the page pane");
    let (backdrop, _) = runtime.presented("passkey-backdrop").expect("the backdrop");
    assert_eq!(
        backdrop, page,
        "the backdrop dims the page and nothing else"
    );
    let ([x, y, w, h], _) = runtime.presented("sidebar").expect("the sidebar");
    let picked = runtime
        .element_at_with(
            x + w / 2.0,
            y + h / 2.0,
            elaris_ui::Pick::new().interactive(true),
        )
        .and_then(|picked| picked.key().map(str::to_owned));
    assert!(
        picked
            .as_deref()
            .is_none_or(|key| !key.starts_with("passkey")),
        "the sheet does not take presses on the sidebar: {picked:?}"
    );
}

#[test]
fn the_page_has_the_keyboard_again_when_the_engine_ends_the_step() {
    let (mut runtime, tab) = runtime(false);
    // A site asks for a passkey from the page, which has the keyboard.
    runtime.update(|state, tx| tx.focus(crate::ui::viewport::focus_key(&state.browser), false));
    settle(&mut runtime);
    deliver(&mut runtime, tab, 0.0, Some(Some(pin())));
    settle(&mut runtime);
    runtime.update(|state, tx| {
        let page = crate::ui::viewport::focus_key(&state.browser);
        assert_ne!(tx.focused(), Some(page), "the PIN field has the keyboard");
        assert!(tx.focused().is_some());
    });
    deliver(&mut runtime, tab, 1.0, Some(None));
    settle(&mut runtime);
    runtime.update(|state, tx| {
        assert!(state.browser.page_mut(tab).unwrap().passkey.is_none());
        let page = crate::ui::viewport::focus_key(&state.browser);
        assert_eq!(tx.focused(), Some(page), "focus is back on the page");
    });
}

#[test]
fn a_replacement_pin_prompt_ignores_a_queued_paste_before_and_after_rebuild() {
    use elaris_ui::Key;

    let prompt = |id| {
        step(
            id,
            r#""step":"pin","reason":"new_browser_pin","shortest":4"#,
        )
    };
    for rebuild in [false, true] {
        let (mut runtime, tab) = runtime(false);
        let clipboard = elaris_ui::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        deliver(&mut runtime, tab, 0.0, Some(Some(prompt(1))));
        settle(&mut runtime);
        assert!(runtime.has_secure_focus());

        // Capture the old field's path without requesting a rebuild.
        clipboard.set_text("old");
        runtime.update_if(|_, tx| {
            tx.request_paste();
            false
        });
        let page = runtime.state.browser.page_mut(tab).unwrap();
        page.update(crate::engine::TabUpdate::Passkey(Some(prompt(2))));
        if !rebuild {
            // Route through the old field while the tab already holds the replacement.
            runtime.frame(0.0);
        }
        // Otherwise the runtime rebuilds for the new focus before routing the reply.
        deliver(&mut runtime, tab, 1.0, None);
        settle(&mut runtime);
        let page = runtime.state.browser.page(tab).unwrap();
        let passkey = page.passkey.as_ref().unwrap();
        assert!(passkey.pin.text.is_empty(), "rebuild = {rebuild}");
        assert!(passkey.pin_again.text.is_empty());

        runtime.key(Key::Text("new".into()).into());
        runtime.key(Key::Tab.into());
        runtime.frame(0.0);
        clipboard.set_text("fresh");
        runtime.update(|_, tx| tx.request_paste());
        runtime.frame(0.0);
        let page = runtime.state.browser.page(tab).unwrap();
        let passkey = page.passkey.as_ref().unwrap();
        assert_eq!(passkey.pin.text, "new");
        assert_eq!(passkey.pin_again.text, "fresh");
    }
}

fn escape(runtime: &mut elaris_ui::Runtime<super::AppState>) {
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    settle(runtime);
}

#[test]
fn escape_in_the_pin_field_cancels_the_step() {
    let (mut runtime, tab) = runtime(false);
    deliver(&mut runtime, tab, 0.0, Some(Some(pin())));
    // Past the guard's arming, so the sheet takes answers.
    deliver(&mut runtime, tab, 1.0, None);
    settle(&mut runtime);
    runtime.update(|state, tx| {
        let page = crate::ui::viewport::focus_key(&state.browser);
        assert_ne!(tx.focused(), Some(page), "the PIN field has the keyboard");
        assert!(tx.focused().is_some());
    });
    escape(&mut runtime);
    let page = runtime.state.browser.page_mut(tab).unwrap();
    assert!(
        page.passkey
            .as_ref()
            .is_some_and(|passkey| passkey.answered),
        "Escape answered the step"
    );
}

#[test]
fn escape_takes_away_a_sheet_that_shows_success() {
    let (mut runtime, tab) = runtime(false);
    deliver(&mut runtime, tab, 0.0, Some(Some(pin())));
    deliver(&mut runtime, tab, 1.0, None);
    settle(&mut runtime);
    deliver(
        &mut runtime,
        tab,
        1.5,
        Some(Some(step(1, r#""step":"succeeded""#))),
    );
    runtime.frame(0.016);
    assert!(
        runtime
            .state
            .browser
            .page_mut(tab)
            .unwrap()
            .passkey
            .as_ref()
            .is_some_and(|passkey| passkey.succeeded()),
        "the sheet shows its success"
    );
    escape(&mut runtime);
    assert!(
        runtime
            .state
            .browser
            .page_mut(tab)
            .unwrap()
            .passkey
            .is_none()
    );
}
