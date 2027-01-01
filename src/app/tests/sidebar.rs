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
fn sidebar_player_controls_only_the_background_tab() {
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
        elapsed: Some(15.0),
        duration: Some(120.0),
        ..Default::default()
    }));
    let active = state.browser.open_tab("notes.example").unwrap();
    state.activate(active);
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    settle(&mut runtime);
    fake.commands.try_iter().for_each(drop);

    for key in ["player-previous", "player-next"] {
        let (x, y) = runtime.find(key).unwrap();
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
    }
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::View(_, ViewCommand::Playback(_))))
    );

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

#[test]
fn sidebar_player_stack_keeps_controls_centered_and_targets_each_tab() {
    use elaris::engine_api::Playback;
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("radio.example"));
    state.sidebar.width = crate::ui::theme::SIDEBAR_MIN_WIDTH;
    let radio = state.browser.active_tab().unwrap().id();
    let music = state.browser.open_tab("music.example").unwrap();
    for id in [radio, music] {
        state
            .browser
            .tab_mut(id)
            .unwrap()
            .set_playback(Some(Playback {
                playing: true,
                previous: id == music,
                next: id == music,
                elapsed: (id == music).then_some(15.0),
                duration: Some(120.0),
                ..Default::default()
            }));
    }
    let active = state.browser.open_tab("notes.example").unwrap();
    state.activate(active);
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    settle(&mut runtime);
    let radio_mute = format!("player-mute-{}", radio.raw());
    let music_mute = format!("player-mute-{}", music.raw());
    assert!(runtime.find(&radio_mute).is_none());
    let (x, y) = runtime.find(&music_mute).unwrap();
    runtime.pointer_move(x, y);
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    let elements = runtime.elements();
    for id in [radio, music] {
        let key = |name: &str| format!("player-{name}-{}", id.raw());
        let element = |name| {
            let key = key(name);
            elements
                .iter()
                .find(|item| item.key.as_deref() == Some(&key))
                .unwrap()
        };
        let card = element("card");
        let [left, top, width, height] = card.rect;
        assert_eq!(card.radius, 12.0);
        assert_eq!(height, 36.0);
        assert!(element_rect(&runtime, &key("seek")).is_none());
        let (center, _) = runtime.find(&key("pause")).unwrap();
        assert!((center - left - width / 2.0).abs() < 1.0);
        let mut edge = left;
        for name in ["source", "previous", "pause", "next", "mute"] {
            let button = element(name);
            let [x, y, w, _] = button.rect;
            let inset = card.radius - button.radius;
            assert_eq!(y - top, inset);
            if name == "source" {
                assert_eq!(x - left, inset);
            } else if name == "mute" {
                assert_eq!(left + width - x - w, inset);
            }
            assert!(x >= edge && x + w <= left + width);
            edge = x + w;
        }
    }
    let (x, y) = runtime.find(&radio_mute).unwrap();
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    settle(&mut runtime);
    assert!(runtime.state.browser.tab(radio).unwrap().muted);
    assert!(!runtime.state.browser.tab(music).unwrap().muted);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), active);
    runtime.pointer_move(600.0, 300.0);
    settle(&mut runtime);
    assert!(runtime.find(&radio_mute).is_none());
    assert!(runtime.find(&music_mute).is_some());
}

#[cfg(elaris_ui = "macos")]
#[test]
fn sidebar_player_glass_respects_transparency_and_contrast() {
    let mut state = AppState::new(Some("radio.example"));
    let tab = state.browser.active_tab_mut().unwrap();
    let key = format!("player-card-{}", tab.id().raw());
    tab.set_playback(Some(elaris::engine_api::Playback {
        playing: true,
        duration: Some(120.0),
        ..Default::default()
    }));
    let active = state.browser.open_tab("notes.example").unwrap();
    state.activate(active);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    for (reduced, contrast) in [(false, false), (true, false), (false, true)] {
        runtime.set_system_reduced_transparency(reduced);
        runtime.set_system_increased_contrast(contrast);
        settle(&mut runtime);
        let card = element_rect(&runtime, &key).unwrap();
        let glass = runtime.system_materials().iter().any(|draw| {
            draw.material == elaris_ui::SystemMaterial::Glass
                && draw
                    .rect
                    .into_iter()
                    .zip(card)
                    .all(|(a, b)| (a - b).abs() < 1.0)
        });
        assert_eq!(glass, !reduced && !contrast);
    }
}
