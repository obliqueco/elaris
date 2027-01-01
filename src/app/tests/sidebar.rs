// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::settings::SidebarSide;

mod download_panel;
mod floating;

fn element_rect(runtime: &elaris_ui::Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .map(|element| element.rect)
}

/// Runs the frame hook's peek timer, as `poll` does, `seconds` after the last frame.
fn settle_peek(runtime: &mut elaris_ui::Runtime<AppState>, seconds: f64) {
    runtime.frame(seconds);
    runtime.update_if(|state, tx| crate::ui::settle_sidebar_peek(state, tx.clock(), tx));
    // Long enough for a leaving sidebar to finish its exit.
    settle(runtime);
}

fn peeking_runtime(state: AppState) -> elaris_ui::Runtime<AppState> {
    let edge = if state.sidebar_on_right() { 958.0 } else { 2.0 };
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.pointer_move(edge, 320.0);
    settle(&mut runtime);
    runtime
}
