// SPDX-License-Identifier: GPL-3.0-only

//! Keys, drags and pinches that only a web page answers leave the browser's own view as built.

use super::*;
use crate::engine::{Command, Engine, FakeEngine, Update, ViewCommand};
use elaris::engine_api::{FormPicker, MouseKind};
use elaris_core::settings::{AddressBarPosition, CompactToolbarStyle};
use elaris_ui::{Cx, El, Env, GesturePhase, MagnifyEvent, Mods, Runtime};
use std::cell::Cell;

const AT: (f32, f32) = (640.0, 400.0);

thread_local! {
    static BUILDS: Cell<usize> = const { Cell::new(0) };
}

fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    BUILDS.set(BUILDS.get() + 1);
    crate::ui::view(state, cx)
}

/// A settled window whose page has the keyboard and the pointer.
fn window(state: AppState) -> (Runtime<AppState>, FakeEngine) {
    let mut state = state;
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut window = Runtime::new(state, view, (1280.0, 800.0), Env::new(false, 1.0));
    window.on_key = Some(crate::shortcuts::on_key);
    window.set_system_reduced_motion(true);
    window.frame(0.0);
    focus_page(&mut window);
    window.pointer_move(AT.0, AT.1);
    settle(&mut window);
    fake.commands.try_iter().for_each(drop);
    (window, fake)
}

fn page_window() -> (Runtime<AppState>, FakeEngine) {
    window(AppState::new(Some("example.com")))
}

#[test]
fn mouse_side_buttons_switch_one_space_only_over_the_sidebar() {
    use elaris_ui::PointerButton::{Back, Forward};
    let mut state = AppState::new(Some("example.com"));
    let first = state.browser.active_space();
    let profile = state.browser.active_profile();
    let second = state
        .browser
        .create_space("Two", None, None, profile)
        .unwrap();
    let third = state
        .browser
        .create_space("Three", None, None, profile)
        .unwrap();
    let (mut window, fake) = window(state);
    for (at, button, expected) in [
        (AT, Forward, first),
        ((100.0, 300.0), Back, first),
        ((100.0, 300.0), Forward, second),
        ((100.0, 300.0), Forward, third),
        ((100.0, 300.0), Forward, third),
        ((100.0, 300.0), Back, second),
    ] {
        window.pointer_move(at.0, at.1);
        window.button_down(at.0, at.1, button);
        window.button_up(at.0, at.1, button);
        settle(&mut window);
        assert_eq!(window.state.browser.active_space(), expected);
        let buttons = fake.commands.try_iter().filter(|command| matches!(
            command, Command::View(_, ViewCommand::Mouse(event)) if matches!(event.kind, MouseKind::Down | MouseKind::Up)
        )).count();
        assert_eq!(buttons, if at == AT { 2 } else { 0 });
    }
}

fn focus_page(window: &mut Runtime<AppState>) {
    window.update(|state, tx| tx.focus(crate::ui::viewport::page_focus_key(&state.browser), false));
}

fn settle(window: &mut Runtime<AppState>) {
    for _ in 0..4 {
        window.frame(0.5);
    }
}

/// How many times one frame, `elapsed` seconds on, builds the view.
fn builds(window: &mut Runtime<AppState>, elapsed: f64) -> usize {
    let before = BUILDS.get();
    window.frame(elapsed);
    BUILDS.get() - before
}

fn text(key: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Text(key.into()),
        mods: Mods::default(),
    }
}

fn press(window: &mut Runtime<AppState>, key: Key) {
    window.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
}

fn pinch(window: &mut Runtime<AppState>, phase: GesturePhase, delta: f32) {
    window.magnify_event(MagnifyEvent::new(delta).at(AT.0, AT.1).phase(phase));
}

#[derive(Clone, Copy, Debug)]
enum Input {
    KeyDown,
    KeyUp,
    Drag,
    Pinch,
}

impl Input {
    fn send(self, window: &mut Runtime<AppState>, step: usize) {
        match self {
            Self::KeyDown => window.key(text("a")),
            Self::KeyUp => {
                window.key_up(text("a"));
            }
            Self::Drag => window.pointer_move(AT.0 + 8.0 * (step + 1) as f32, AT.1),
            Self::Pinch => pinch(window, GesturePhase::Moved, 0.05),
        }
    }

    /// What the page needs first, and what ends it.
    fn begin(self, window: &mut Runtime<AppState>) {
        match self {
            Self::Drag => window.pointer_down(AT.0, AT.1),
            Self::Pinch => pinch(window, GesturePhase::Began, 0.0),
            Self::KeyDown | Self::KeyUp => {}
        }
        settle(window);
    }

    fn end(self, window: &mut Runtime<AppState>) {
        match self {
            Self::Drag => window.pointer_up(AT.0, AT.1),
            Self::Pinch => pinch(window, GesturePhase::Ended, 0.0),
            Self::KeyDown | Self::KeyUp => {}
        }
        settle(window);
    }

    fn reached(self, fake: &FakeEngine) -> usize {
        fake.commands
            .try_iter()
            .filter(|command| match (self, command) {
                (Self::KeyDown, Command::View(_, ViewCommand::Key(key))) => key.pressed,
                (Self::KeyUp, Command::View(_, ViewCommand::Key(key))) => !key.pressed,
                (Self::Drag, Command::View(_, ViewCommand::Mouse(event))) => {
                    event.kind == MouseKind::Move && event.buttons != 0
                }
                (Self::Pinch, Command::View(_, ViewCommand::Pinch(_))) => true,
                _ => false,
            })
            .count()
    }
}

/// Sends six of each input, `elapsed` seconds apart, and reports the builds of each.
fn builds_of_each(
    window: &mut Runtime<AppState>,
    fake: &FakeEngine,
    inputs: &[Input],
    elapsed: f64,
) -> Vec<Vec<usize>> {
    inputs
        .iter()
        .map(|&input| {
            input.begin(window);
            fake.commands.try_iter().for_each(drop);
            let each = (0..6)
                .map(|step| {
                    // A release only reaches the page after its press, which is not counted.
                    if matches!(input, Input::KeyUp) {
                        window.key(text("a"));
                        window.frame(elapsed);
                    }
                    input.send(window, step);
                    let each = builds(window, elapsed);
                    if matches!(input, Input::KeyDown) {
                        window.key_up(text("a"));
                        window.frame(elapsed);
                    }
                    each
                })
                .collect();
            assert_eq!(input.reached(fake), 6, "{input:?} reached the page");
            input.end(window);
            each
        })
        .collect()
}

const INPUTS: [Input; 4] = [Input::KeyDown, Input::KeyUp, Input::Drag, Input::Pinch];

#[test]
fn page_input_reaches_the_engine_without_rebuilding_chrome() {
    let (mut window, fake) = page_window();
    window.check_live_only(false);
    let builds = builds_of_each(&mut window, &fake, &INPUTS, 0.016);
    assert_eq!(builds, vec![vec![0; 6]; INPUTS.len()], "{INPUTS:?}");
}

/// Debug builds check a live-only event this long after the last build by building anyway. The
/// same events build nothing with the check off, so each build here is a check that ran.
#[cfg(debug_assertions)]
#[test]
fn page_input_leaves_no_stale_view() {
    let (mut window, fake) = page_window();
    for check in [false, true] {
        window.check_live_only(check);
        let builds = builds_of_each(&mut window, &fake, &INPUTS, 0.3);
        let expected = vec![vec![usize::from(check); 6]; INPUTS.len()];
        assert_eq!(builds, expected, "{INPUTS:?}, checked: {check}");
    }
    assert!(
        window.live_only_warnings().is_empty(),
        "{:#?}",
        window.live_only_warnings()
    );
}

/// Peek's page shares the key handler, but not the others.
#[test]
fn typing_in_peek_leaves_the_view_as_built() {
    for check in [false, true] {
        let (mut window, fake) = page_window();
        let source = window.state.browser.active_tab().unwrap().id();
        fake.updates
            .send(Update::Peek(source, "https://preview.example/".into(), 1))
            .unwrap();
        for clock in 1..6 {
            window.update_if(|state, tx| crate::app::poll(state, f64::from(clock), tx));
            window.frame(1.0);
        }
        assert!(window.state.browser.peek.is_some());
        focus_page(&mut window);
        settle(&mut window);
        window.check_live_only(check);
        let elapsed = if check { 0.3 } else { 0.016 };
        let built = builds_of_each(&mut window, &fake, &[Input::KeyDown], elapsed);
        let expected = usize::from(check && cfg!(debug_assertions));
        assert_eq!(built, [vec![expected; 6]]);
        assert!(
            window.live_only_warnings().is_empty(),
            "{:#?}",
            window.live_only_warnings()
        );
    }
}

#[test]
fn a_key_that_unfolds_the_floating_toolbar_rebuilds_it() {
    for key in [Key::Home, Key::PageUp, Key::Up] {
        let mut state = AppState::new(Some("example.com"));
        state.set_address_bar(AddressBarPosition::CompactToolbar);
        state.set_compact_toolbar_style(CompactToolbarStyle::Floating);
        let (mut window, _fake) = window(state);
        window.check_live_only(false);
        let width =
            |window: &Runtime<AppState>| window.presented("toolbar-address-bar").unwrap().0[2];
        let wide = width(&window);
        let down = -crate::ui::theme::TOOLBAR_SCROLL.shrink_after * 2.0;
        window.wheel_event(elaris_ui::WheelEvent::new(0.0, down).at(AT.0, AT.1));
        settle(&mut window);
        assert!(width(&window) < wide);

        press(&mut window, key.clone());
        assert!(builds(&mut window, 0.016) > 0, "{key:?}");
        settle(&mut window);
        assert_eq!(width(&window), wide, "{key:?}");
        press(&mut window, key.clone());
        assert_eq!(builds(&mut window, 0.016), 0, "{key:?} again");
    }
}

#[test]
fn input_that_can_change_the_chrome_still_rebuilds_it() {
    let (mut window, fake) = page_window();
    window.check_live_only(false);
    window.pointer_down(AT.0, AT.1);
    assert!(builds(&mut window, 0.016) > 0, "press");
    window.pointer_up(AT.0, AT.1);
    assert!(builds(&mut window, 0.016) > 0, "release");

    window.magnify_event(MagnifyEvent::new(0.2).at(AT.0, AT.1).wheel(true).ticks(1.0));
    assert!(builds(&mut window, 0.016) > 0, "Ctrl and the wheel");

    let tab = window.state.browser.active_tab().unwrap().id();
    let picker: FormPicker = serde_json::from_str(
        r#"{
            "kind":"datalist","x":120,"y":160,"minimum_width":400,"height":48,
            "rows":[{"id":37,"value":"LDN","label":"London","highlighted":true}]
        }"#,
    )
    .unwrap();
    fake.updates
        .send(Update::FormPicker(tab, Some((1, picker))))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    settle(&mut window);
    assert!(window.state.form_picker.is_some());
    press(&mut window, Key::Down);
    assert!(builds(&mut window, 0.016) > 0, "a key in an open datalist");
}

#[test]
fn the_link_address_goes_when_the_pointer_leaves_the_page() {
    let (mut window, _fake) = page_window();
    window.check_live_only(false);
    let shown = |window: &Runtime<AppState>| {
        window
            .elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("page-hovered-link") && !el.exiting)
    };
    window.update(|state, _| {
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().hovered_link = "https://example.com/next".into();
    });
    window.frame(0.016);
    assert!(shown(&window));

    window.pointer_leave();
    window.frame(0.016);
    window.frame(0.016);
    assert!(!shown(&window));
}
