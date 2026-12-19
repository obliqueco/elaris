// SPDX-License-Identifier: GPL-3.0-only

//! The separate native window for runtime performance diagnostics.

use elaris_ui::{App, AppSpec, Key, KeyEvent, Tx, WindowHandle, WindowSpec};
use std::cell::RefCell;

use crate::app::AppState;
use crate::ui::performance_inspector::{self, State};

const WINDOW_KEY: &str = "elaris-performance-inspector";
const WINDOW_SIZE: (f32, f32) = (1040.0, 720.0);
const WINDOW_MIN_SIZE: (f32, f32) = (600.0, 420.0);

thread_local! {
    static WINDOW: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
}

pub(crate) fn open(browser: &mut AppState, _: &mut Tx) {
    if let Some(window) = WINDOW.with(|slot| slot.borrow().clone()) {
        window.open();
        return;
    }

    let mut spec = AppSpec::new(
        "Performance Inspector",
        WINDOW_SIZE,
        State::default,
        performance_inspector::view,
    );
    spec.min_size = Some(WINDOW_MIN_SIZE);
    spec.poll = Some(performance_inspector::poll);
    spec.on_key = Some(on_key);

    let initial_window_id = browser.window_id;
    let app = App::new(spec)
        .init(move || State::for_window(initial_window_id))
        .on_visibility(performance_inspector::visibility_changed)
        .on_close(on_close);
    let window = elaris_ui::open_window(WindowSpec::from_app(WINDOW_KEY, app));
    WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));
    window.open();
}

fn on_key(_: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape {
        tx.close_window();
        true
    } else {
        false
    }
}

fn on_close(_: &mut State, _: &mut Tx) {
    WINDOW.with(|slot| {
        slot.borrow_mut().take();
    });
}
