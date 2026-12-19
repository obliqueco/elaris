// SPDX-License-Identifier: GPL-3.0-only

//! The passkey sheet blocks only its page, and hands the keyboard back when it goes.

use super::passkey_shots::{deliver, runtime, step};

fn pin() -> elaris::engine_api::PasskeyPrompt {
    step(
        1,
        r#""step":"pin","reason":"security_key_required","shortest":4"#,
    )
}

fn settle(runtime: &mut elaris_ui::Runtime<super::AppState>) {
    for _ in 0..90 {
        runtime.frame(0.016);
    }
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
