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

#[test]
fn sidebar_player_toggles_mute_without_pausing_or_switching_tabs() {
    use crate::engine::{Command, Engine, ViewCommand};
    use elaris::engine_api::Playback;
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("radio.example"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let tab = state.browser.active_tab_mut().unwrap();
    let source = tab.id();
    tab.set_playback(Some(Playback {
        playing: true,
        duration: Some(120.0),
        ..Default::default()
    }));
    let active = state.browser.open_tab("notes.example").unwrap();
    state.activate(active);
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    settle(&mut runtime);
    fake.commands.try_iter().for_each(drop);

    for (muted, label) in [(true, "Unmute tab"), (false, "Mute tab")] {
        let (x, y) = runtime.find("player-mute").unwrap();
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        settle(&mut runtime);

        let sent: Vec<_> = fake
            .commands
            .try_iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::View(_, ViewCommand::SetMuted(_) | ViewCommand::Playback(_))
                )
            })
            .collect();
        assert_eq!(sent, [Command::View(source, ViewCommand::SetMuted(muted))]);
        let button = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("player-mute"))
            .unwrap();
        assert_eq!(button.label.as_deref(), Some(label));
        assert!(element_rect(&runtime, "player-pause").is_some());
        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), active);
    }
}
