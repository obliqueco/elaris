// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::settings::SidebarSide;
use elaris_ui::Mods;

mod background;
mod clear_button;
mod close_motion;
mod download_panel;
mod favourites;
mod floating;
mod floating_controls;
mod glass_panels;
mod layout;
mod panels;
mod pinned_grid;
mod pinned_rows;
mod players;
mod reveal;
mod scroll_memory;
mod split_drag;
mod split_rows;
mod tab_actions;
mod tab_choices;
mod tab_drag;
mod windowing;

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

fn click(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    let [x, y, w, h] = element_rect(runtime, key).unwrap_or_else(|| panic!("no {key}"));
    let [x, y] = [x + w / 2.0, y + h / 2.0];
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    settle(runtime);
}

fn press_center(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    let [x, y, w, h] = element_rect(runtime, key).unwrap_or_else(|| panic!("{key} shows"));
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_move(x, y);
    runtime.frame(0.0);
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_up(x, y);
    runtime.frame(1.0 / 60.0);
    runtime.frame(0.5);
}
