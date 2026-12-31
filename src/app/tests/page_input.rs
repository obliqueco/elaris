// SPDX-License-Identifier: GPL-3.0-only

//! Keys, drags and pinches that only a web page answers leave the browser's own view as built.

use super::*;
use crate::engine::{Command, Engine, FakeEngine, Update, ViewCommand};
use elaris::engine_api::{FormPicker, LinkClick, MouseKind, modifier};
use elaris_core::settings::{AddressBarPosition, CompactToolbarStyle};
use elaris_ui::PhysicalInput::Modifiers;
use elaris_ui::{Cx, El, Env, GesturePhase, MagnifyEvent, Mods, Runtime};
use std::cell::Cell;

const AT: (f32, f32) = (640.0, 400.0);

thread_local! {
    static BUILDS: Cell<usize> = const { Cell::new(0) };
}

fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    BUILDS.set(BUILDS.get() + 1);
    super::site_controls::window_with_site_controls(state, cx)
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

fn release_with_shift(
    window: &mut Runtime<AppState>,
    fake: &FakeEngine,
    (x, y): (f32, f32),
    remaining: Mods,
    shift_at_up: bool,
) -> Vec<(TabId, MouseKind, i32, LinkClick)> {
    if !shift_at_up {
        window.physical_input(Modifiers(remaining));
    }
    window.pointer_up(x, y);
    if shift_at_up {
        window.physical_input(Modifiers(remaining));
    }
    window.frame(0.016);
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(id, ViewCommand::Mouse(event))
                if matches!(event.kind, MouseKind::Up | MouseKind::Cancel) =>
            {
                Some((id, event.kind, event.modifiers, event.link_click))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn page_click_uses_the_modifiers_held_at_mouse_up() {
    use super::page_undo::primary;

    let command = if cfg!(target_os = "macos") {
        modifier::SUPER
    } else {
        modifier::CTRL
    };
    for (shift_at_up, expected) in [(false, command), (true, command | modifier::SHIFT)] {
        for open in [page_window, peek_window] {
            let (mut window, fake) = open();
            let page = window.state.browser.input_page().unwrap();
            window.set_modifier_keys(true);
            window.physical_input(Modifiers(primary(true)));
            window.pointer_down(AT.0, AT.1);
            window.frame(0.016);
            assert_eq!(
                release_with_shift(&mut window, &fake, AT, primary(false), shift_at_up),
                [(page, MouseKind::Up, expected, LinkClick::Engine)],
                "shift_at_up: {shift_at_up}"
            );
        }
    }
}

#[test]
fn peek_backdrop_uses_the_modifiers_held_at_mouse_up() {
    for (shift_at_up, kind, mods, click) in [
        (false, MouseKind::Cancel, 0, LinkClick::Engine),
        (true, MouseKind::Up, modifier::SHIFT, LinkClick::Peek),
    ] {
        let (mut window, fake) = peek_window();
        let source = window.state.browser.active_tab().unwrap().id();
        let [left, top, _, height] = window.state.split_rect;
        let (x, y) = (left + 12.0, top + height / 2.0);
        window.set_modifier_keys(true);
        window.physical_input(Modifiers(Mods {
            shift: true,
            ..Mods::default()
        }));
        window.pointer_down(x, y);
        assert_eq!(
            release_with_shift(&mut window, &fake, (x, y), Mods::default(), shift_at_up),
            [(source, kind, mods, click)],
            "shift_at_up: {shift_at_up}"
        );
        assert!(window.state.browser.peek.is_none());
    }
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

fn caret_reply(fake: &FakeEngine, id: TabId, rect: Option<[i32; 4]>) {
    fake.updates
        .send(Update::Tab(id, crate::engine::TabUpdate::ImeCaret(rect)))
        .unwrap();
}

#[test]
fn moving_caret_reply_updates_the_input_method_without_rebuilding_chrome() {
    let (mut window, fake) = page_window();
    window.check_live_only(false);
    window.poll = Some(crate::app::poll);
    let id = window.state.browser.input_page().unwrap();
    caret_reply(&fake, id, Some([10, 20, 1, 16]));
    settle(&mut window);
    let [left, top, ..] = window.ime_area.unwrap();
    let before = elaris_ui::commit_generation();
    for n in 1..=32 {
        window.key(text("a"));
        window.key_up(text("a"));
        window.frame(0.016);
        caret_reply(&fake, id, Some([10 + n * 8, 20, 1, 16]));
        window.frame(0.016);
        assert_eq!(
            window.ime_area,
            Some([left + (n * 8) as f32, top, 1.0, 16.0])
        );
    }
    let commits = elaris_ui::commit_generation() - before;
    assert_eq!(Input::KeyDown.reached(&fake), 32);
    caret_reply(&fake, id, None);
    window.frame(0.016);
    assert_eq!(window.ime_area, None);
    assert_eq!(commits, 0);
}

#[test]
fn caret_reply_follows_the_focused_page_at_display_scale() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    state.activate(second);
    let _ = state.browser.change_zoom(second, 25);
    assert_eq!(
        state.browser.page_zoom(state.browser.tab(second).unwrap()),
        125
    );
    let peek = peek_window();
    let source = peek.0.state.browser.active_tab().unwrap().id();
    check_focused_caret(window(state), first);
    check_focused_caret(peek, source);
}

#[test]
fn sidebar_caret_reply_takes_over_from_the_page() {
    let (mut ui, fake) = page_window();
    ui.poll = Some(crate::app::poll);
    let source = ui.state.browser.input_page().unwrap();
    fake.updates
        .send(Update::ExtensionSidebarOpen(source, 1, "Notes".into()))
        .unwrap();
    caret_reply(&fake, source, Some([10, 20, 1, 16]));
    settle(&mut ui);
    assert!(ui.ime_area.is_some());
    let [x, y, ..] = ui.presented("extension-sidebar-page").unwrap().0;
    ui.pointer_down(x + 20.0, y + 20.0);
    ui.pointer_up(x + 20.0, y + 20.0);
    settle(&mut ui);
    assert!(ui.ime_area.is_none());
    check_focused_caret((ui, fake), source);
}

#[test]
fn popup_caret_reply_takes_over_from_the_page() {
    let (mut ui, fake) = page_window();
    ui.poll = Some(crate::app::poll);
    let source = ui.state.browser.input_page().unwrap();
    caret_reply(&fake, source, Some([10, 20, 1, 16]));
    settle(&mut ui);
    assert!(ui.ime_area.is_some());
    fake.updates
        .send(Update::ExtensionPopup(source, 1, "Notes".into()))
        .unwrap();
    ui.frame(0.016);
    let popup = ui.state.browser.input_page().unwrap();
    fake.updates
        .send(Update::ExtensionSize(popup, [320, 240]))
        .unwrap();
    settle(&mut ui);
    assert!(ui.ime_area.is_none());
    check_focused_caret((ui, fake), source);
}

fn check_focused_caret((mut ui, fake): (Runtime<AppState>, FakeEngine), other: TabId) {
    ui.poll = Some(crate::app::poll);
    ui.check_live_only(false);
    let id = ui.state.browser.input_page().unwrap();
    assert_ne!(id, other);
    ui.state.browser.page_mut(id).unwrap().loading = false;
    let pixels = |ui: &Runtime<AppState>| {
        let key = crate::ui::viewport::page_focus_key(&ui.state.browser);
        let [x, y, ..] = ui.presented(key).unwrap().0;
        let [left, top, w, h] = ui.ime_area.expect("focused page has no IME area");
        let scale = ui.env.scale;
        [(left - x) * scale, (top - y) * scale, w * scale, h * scale].map(f32::round)
    };
    caret_reply(&fake, id, Some([40, 60, 2, 24]));
    settle(&mut ui);
    assert_eq!(pixels(&ui), [40.0, 60.0, 2.0, 24.0]);
    ui.set_viewport((1280.0, 800.0), 2.0);
    settle(&mut ui);
    assert_eq!(pixels(&ui), [40.0, 60.0, 2.0, 24.0]);
    caret_reply(&fake, other, Some([120, 140, 2, 18]));
    settle(&mut ui);
    assert_eq!(pixels(&ui), [40.0, 60.0, 2.0, 24.0]);
    let before = elaris_ui::commit_generation();
    caret_reply(&fake, other, Some([180, 160, 2, 18]));
    caret_reply(&fake, id, Some([56, 90, 0, 32]));
    ui.frame(0.016);
    assert_eq!(pixels(&ui), [56.0, 90.0, 2.0, 32.0]);
    assert_eq!(elaris_ui::commit_generation(), before);
}

fn peek_window() -> (Runtime<AppState>, FakeEngine) {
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
    fake.commands.try_iter().for_each(drop);
    (window, fake)
}

#[test]
fn typing_in_peek_leaves_the_view_as_built() {
    for check in [false, true] {
        let (mut window, fake) = peek_window();
        window.check_live_only(check);
        let elapsed = if check { 0.3 } else { 0.016 };
        let built = builds_of_each(&mut window, &fake, &INPUTS, elapsed);
        let expected = usize::from(check && cfg!(debug_assertions));
        assert_eq!(built, vec![vec![expected; 6]; INPUTS.len()], "{INPUTS:?}");
        assert!(
            window.live_only_warnings().is_empty(),
            "{:#?}",
            window.live_only_warnings()
        );
    }
}

#[test]
fn peek_hover_and_wheel_reach_the_preview_without_rebuilding_chrome() {
    use MouseKind::{Leave, Move, Wheel};

    let (mut window, fake) = peek_window();
    let preview = window.state.browser.peek.as_ref().unwrap().page.id();
    window.check_live_only(false);
    window.pointer_move(AT.0 + 8.0, AT.1);
    let moved = builds(&mut window, 0.016);
    window.wheel_event(elaris_ui::WheelEvent::new(0.0, 12.0).at(AT.0, AT.1));
    let scrolled = builds(&mut window, 0.016);
    window.pointer_leave();
    let left = builds(&mut window, 0.016);
    window.pointer_move(AT.0, AT.1);
    let entered = builds(&mut window, 0.016);
    let mouse: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(id, ViewCommand::Mouse(event)) => Some((id, event.kind)),
            _ => None,
        })
        .collect();
    let expected = [Move, Wheel, Leave, Move].map(|kind| (preview, kind));
    assert_eq!(mouse, expected);
    assert_eq!([moved, scrolled, left, entered], [0; 4]);

    window.update(|state, _| {
        let page = state.browser.page_mut(preview).unwrap();
        page.loading = false;
        page.hovered_link = "https://preview.example/next".into();
    });
    settle(&mut window);
    assert!(window.presented("page-hovered-link").is_some());
    window.pointer_leave();
    assert!(builds(&mut window, 0.016) > 0);
    settle(&mut window);
    assert!(window.presented("page-hovered-link").is_none());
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
fn native_pinch_reaches_the_page_only_outside_the_element_picker() {
    let (mut window, fake) = page_window();
    let pinch_count = |window: &mut Runtime<AppState>| {
        Input::Pinch.begin(window);
        pinch(window, GesturePhase::Moved, 1.0);
        window.frame(0.016);
        Input::Pinch.end(window);
        Input::Pinch.reached(&fake)
    };
    let before = pinch_count(&mut window);
    let id = start_element_picker(&mut window);
    let picking = pinch_count(&mut window);
    assert!(window.state.picking_element(id));
    press(&mut window, Key::Escape);
    settle(&mut window);
    assert!(!window.state.picking_element(id));
    assert_eq!([before, picking, pinch_count(&mut window)], [1, 0, 1]);
}

#[test]
fn ctrl_wheel_gives_the_canvas_first_refusal_before_site_zoom() {
    let (mut window, fake) = page_window();
    check_ctrl_wheel(&mut window, &fake);
}

#[test]
fn picker_ctrl_wheel_remeasures_the_hover_after_site_zoom() {
    let (mut window, fake) = page_window();
    let id = start_element_picker(&mut window);
    check_ctrl_wheel(&mut window, &fake);
    let mut commands = fake.commands.try_iter();
    assert!(commands.any(|c| c == Command::View(id, ViewCommand::SetZoom(110))));
    assert!(commands.any(|c| matches!(
        c, Command::View(tab, ViewCommand::PreviewElement { point: Some(_), .. }) if tab == id
    )));
}

fn check_ctrl_wheel(window: &mut Runtime<AppState>, fake: &FakeEngine) {
    let id = window.state.browser.active_tab().unwrap().id();
    let zoom = |window: &Runtime<AppState>| {
        window
            .state
            .browser
            .page_zoom(window.state.browser.tab(id).unwrap())
    };
    for (ticks, cancelled, expected) in [(Some(1.0), true, 100), (None, false, 110)] {
        let mut event = MagnifyEvent::new(0.2).at(AT.0, AT.1).wheel(true);
        event.ticks = ticks;
        window.magnify_event(event);
        window.frame(0.016);
        assert_eq!(zoom(window), 100);
        assert!(fake.commands.try_iter().any(|command| matches!(command,
            Command::View(tab, ViewCommand::Mouse(mouse)) if tab == id
                && mouse.kind == MouseKind::Wheel
                && mouse.modifiers & elaris::engine_api::modifier::CTRL != 0
                && mouse.precise == ticks.is_none() && mouse.wheel.1 < 0.0
                && mouse.x > 0 && mouse.y > 0
        )));
        fake.updates
            .send(Update::Tab(
                id,
                crate::engine::TabUpdate::WheelResult {
                    cancelled,
                    scrolled_horizontally: false,
                },
            ))
            .unwrap();
        window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
        assert_eq!(zoom(window), expected);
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
fn switching_tabs_under_the_pointer_needs_no_follow_up_view() {
    let mut state = AppState::new(Some("one.example"));
    let second = state.browser.open_tab("two.example").unwrap();
    let (mut window, _fake) = window(state);
    window.poll = Some(crate::app::poll);
    window.check_live_only(false);
    settle(&mut window);

    let key = KeyEvent {
        key: Key::Command('2'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    window.key(key.clone());
    window.key_up(key);
    window.frame(0.016);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), second);
    assert_eq!(builds(&mut window, 0.016), 0);
}

#[test]
fn crossing_the_page_edge_without_hover_ui_skips_the_view_but_sends_leave() {
    let (mut window, fake) = page_window();
    window.check_live_only(false);
    window.pointer_leave();
    assert_eq!(builds(&mut window, 0.016), 0);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command, Command::View(_, ViewCommand::Mouse(event)) if event.kind == MouseKind::Leave
    )));
    window.pointer_move(AT.0, AT.1);
    assert_eq!(builds(&mut window, 0.016), 0);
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

#[test]
fn reader_follows_the_document_through_same_document_navigation() {
    use crate::engine::TabUpdate;

    let (mut ui, _fake) = page_window();
    let id = ui.state.browser.active_tab().unwrap().id();
    let mut can_read = |updates: Vec<TabUpdate>| {
        let tab = ui.state.browser.tab_mut(id).unwrap();
        tab.engine.pending_load = None;
        for update in updates {
            tab.update(update);
        }
        ui.state.browser.can_check_reader(id)
    };
    let same_document = |url: &str| {
        vec![
            TabUpdate::DocumentUrl(url.into()),
            TabUpdate::Navigation(url.into()),
        ]
    };
    assert!(can_read(vec![
        TabUpdate::NavigationCommitted("https://example.com/".into()),
        TabUpdate::Loading(false),
    ]));
    assert!(can_read(same_document("https://example.com/#history")));
    assert!(can_read(same_document("https://example.com/story/2")));
    // A pending load shows its address before its document, even at one this document had.
    for pending in ["https://example.com/", "https://example.org/"] {
        assert!(!can_read(vec![TabUpdate::Navigation(pending.into())]));
    }
    // Stopping that load shows the document's own address again.
    assert!(can_read(same_document("https://example.com/story/2")));
}

#[test]
fn reader_owns_page_keys_and_size_until_escape() {
    use crate::browser::reader::Reader;
    use crate::engine::TabUpdate;
    use crate::site_controls::SiteControlAction;
    use elaris::ladybird::ReaderSnapshot;
    use elaris_ui::PointerButton;

    let (mut ui, fake) = page_window();
    let id = ui.state.browser.active_tab().unwrap().id();
    ui.update(|state, _| {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.engine.pending_load = None;
        tab.update(TabUpdate::NavigationCommitted(
            "https://example.com/".into(),
        ));
        tab.update(TabUpdate::Loading(false));
    });
    settle(&mut ui);
    let click = |ui: &mut Runtime<AppState>, key: &str| {
        let (x, y) = ui.find(key).unwrap();
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        settle(ui);
    };
    // Only the page's own controls offer Reader View, never the address.
    assert!(ui.presented("reader-button").is_none());
    let tile = format!("site-action-{}", SiteControlAction::Reader as usize);
    let shown = |ui: &mut Runtime<AppState>| {
        ui.update(|state, _| state.site_permissions_open = true);
        settle(ui);
        let elements = ui.elements();
        let found = elements
            .iter()
            .find(|el| el.key.as_deref() == Some(&*tile) && !el.exiting)
            .unwrap();
        (found.label.clone().unwrap(), found.focusable)
    };
    ui.update(move |state, _| state.browser.tab_mut(id).unwrap().loading = true);
    assert_eq!(shown(&mut ui), ("Show Reader View".into(), false));
    click(&mut ui, &tile);
    assert!(
        fake.commands
            .try_iter()
            .all(|command| !matches!(command, Command::View(_, ViewCommand::RequestReader(_))))
    );
    ui.update(move |state, _| {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.loading = false;
        tab.reader = Reader::Ready;
    });
    assert_eq!(shown(&mut ui), ("Show Reader View".into(), true));
    click(&mut ui, &tile);
    assert!(!ui.state.site_permissions_open);
    let token = fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::View(tab, ViewCommand::RequestReader(n)) if tab == id => Some(n),
            _ => None,
        })
        .unwrap();
    let snapshot = serde_json::json!({
        "base":"https://example.com/",
        "nodes":[{"tag":"p","children":[{"text":"A long paragraph in a story. ".repeat(200)}, {"tag":"a","href":"/next","children":[{"text":"Next"}]}]}]
    });
    fake.updates
        .send(Update::Reader(
            id,
            token,
            Some(ReaderSnapshot(snapshot.to_string())),
        ))
        .unwrap();
    ui.update(|state, _| {
        state.browser.poll();
    });
    settle(&mut ui);
    assert!(ui.presented(&format!("reader-{token}-exit")).is_some());
    assert_eq!(shown(&mut ui), ("Exit Reader View".into(), true));
    ui.update(|state, _| state.site_permissions_open = false);
    settle(&mut ui);
    focus_page(&mut ui);
    for button in ["exit", "smaller", "larger", "theme"] {
        press(&mut ui, Key::Tab);
        settle(&mut ui);
        let key = format!("reader-{token}-{button}");
        ui.update(|_, tx| assert_eq!(tx.focused(), Some(key.as_str())));
    }
    focus_page(&mut ui);
    let block = format!("reader-{token}-block-0");
    let top = ui.presented(&block).unwrap().0[1];
    press(&mut ui, Key::Text(" ".into()));
    settle(&mut ui);
    let spaced = ui.presented(&block).unwrap().0[1];
    assert!(spaced < top, "Space should scroll the focused Reader pane");
    press(&mut ui, Key::PageDown);
    settle(&mut ui);
    let paged = ui.presented(&block).unwrap().0[1];
    assert!(paged < spaced);
    ui.wheel_event(elaris_ui::WheelEvent::new(0.0, -60.0).at(500.0, 400.0));
    settle(&mut ui);
    assert!(ui.presented(&block).unwrap().0[1] < paged);
    click(&mut ui, &format!("reader-{token}-larger"));
    click(&mut ui, &format!("reader-{token}-theme"));
    let Reader::Open(article) = &ui.state.browser.tab(id).unwrap().reader else {
        panic!("reader closed while adjusting the text");
    };
    assert_eq!(article.size, 21);
    assert!(article.dark.is_some());
    assert!(fake.commands.try_iter().all(|command| !matches!(
        command,
        Command::View(
            _,
            ViewCommand::Key(_) | ViewCommand::SetZoom(_) | ViewCommand::Load(_)
        )
    )));
    press(&mut ui, Key::Escape);
    settle(&mut ui);
    assert!(!ui.state.browser.tab(id).unwrap().reading());
    assert_eq!(ui.state.browser.input_page(), Some(id));

    // A mouse's Back button leaves Reader View on release, and the page hears none of it.
    ui.state.browser.request_reader(id);
    let token = fake.commands.try_iter().find_map(|command| match command {
        Command::View(_, ViewCommand::RequestReader(n)) => Some(n),
        _ => None,
    });
    let snapshot = ReaderSnapshot(snapshot.to_string());
    let update = Update::Reader(id, token.unwrap(), Some(snapshot));
    fake.updates.send(update).unwrap();
    ui.update(|state, _| {
        state.browser.poll();
    });
    settle(&mut ui);
    for (button, stays) in [(PointerButton::Forward, true), (PointerButton::Back, false)] {
        ui.pointer_move(AT.0, AT.1);
        ui.button_down(AT.0, AT.1, button);
        settle(&mut ui);
        assert!(ui.state.browser.tab(id).unwrap().reading());
        ui.button_up(AT.0, AT.1, button);
        settle(&mut ui);
        assert_eq!(ui.state.browser.tab(id).unwrap().reading(), stays);
    }
    assert!(fake.commands.try_iter().all(|command| !matches!(
        command,
        Command::View(_, ViewCommand::Traverse(_))
            | Command::View(
                _,
                ViewCommand::Mouse(elaris::ladybird::MouseEvent {
                    kind: MouseKind::Down | MouseKind::Up,
                    ..
                })
            )
    )));
    assert_eq!(ui.state.browser.input_page(), Some(id));
}

fn reader_window() -> Runtime<AppState> {
    use crate::browser::reader::{Article, Block, Link, Reader};
    let (mut ui, _fake) = page_window();
    ui.update(|state, _| {
        let id = state.browser.active_tab().unwrap().id();
        let tab = state.browser.tab_mut(id).unwrap();
        tab.reader = Reader::Open(Box::new(Article {
            request: 7,
            blocks: vec![
                Block {
                    text: "Read the next chapter".into(),
                    links: vec![Link {
                        range: 0.."Read the next chapter".len(),
                        url: "https://example.com/next".into(),
                    }],
                    ..Default::default()
                },
                Block {
                    text: "A river bends across the floodplain and runs out to the sea.".into(),
                    ..Default::default()
                },
            ],
            size: 19,
            dark: None,
        }));
    });
    settle(&mut ui);
    ui
}

#[test]
fn reader_middle_click_keeps_the_live_page_and_primary_click_follows_the_link() {
    let mut ui = reader_window();
    let [x, y, _, _] = ui.presented("reader-7-block-0").unwrap().0;
    let (x, y) = (x + 20.0, y + 14.0);
    let tab = ui.state.browser.active_tab().unwrap();
    let (id, original) = (tab.id(), tab.url.clone());
    ui.button_down(x, y, elaris_ui::PointerButton::Middle);
    ui.button_up(x, y, elaris_ui::PointerButton::Middle);
    settle(&mut ui);
    let tab = ui.state.browser.tab(id).unwrap();
    assert_eq!(tab.url, original);
    assert!(tab.reading());
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    settle(&mut ui);
    let tab = ui.state.browser.tab(id).unwrap();
    assert_eq!(tab.url, "https://example.com/next");
    assert!(!tab.reading());
}

#[test]
fn reader_link_still_opens_from_the_keyboard() {
    let mut ui = reader_window();
    ui.update(|_, tx| tx.focus("reader-7-theme", false));
    settle(&mut ui);
    press(&mut ui, Key::Tab);
    settle(&mut ui);
    press(&mut ui, Key::Enter);
    settle(&mut ui);
    assert_eq!(
        ui.state.browser.active_tab().unwrap().url,
        "https://example.com/next"
    );
}

#[test]
fn reader_drag_selects_plain_text_and_focuses_the_pane() {
    drag_in_inactive_reader("reader-7-block-1", "A river", "sea");
}

#[test]
fn reader_drag_from_a_link_focuses_the_pane_without_navigating() {
    drag_in_inactive_reader("reader-7-block-0", "Read the", "chapter");
}

fn inactive_reader() -> (Runtime<AppState>, TabId) {
    let mut ui = reader_window();
    let reader = ui.state.browser.active_tab().unwrap().id();
    ui.update(|state, _| {
        let other = state.browser.open_tab("other.example").unwrap();
        state.activate(reader);
        state.place_split_tab(other, 1);
        state.activate(other);
    });
    settle(&mut ui);
    assert_ne!(ui.state.browser.active_tab().unwrap().id(), reader);
    (ui, reader)
}

#[test]
fn ctrl_wheel_over_an_inactive_reader_keeps_the_other_pane_focused() {
    let (mut ui, _) = inactive_reader();
    let other = ui.state.browser.active_tab().unwrap().id();
    let [x, y, _, _] = ui.presented("reader-7-block-1").unwrap().0;
    ui.magnify_event(
        MagnifyEvent::new(0.2)
            .at(x + 10.0, y + 10.0)
            .wheel(true)
            .ticks(1.0),
    );
    settle(&mut ui);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), other);
}

fn drag_in_inactive_reader(block: &str, start: &str, end: &str) {
    let (mut ui, reader) = inactive_reader();
    let [x, y, _, _] = ui.presented(block).unwrap().0;
    let y = y + 14.0;
    ui.pointer_down(x + 3.0, y);
    settle(&mut ui);
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), reader);
    ui.pointer_move(x + 118.0, y);
    settle(&mut ui);
    ui.pointer_up(x + 118.0, y);
    settle(&mut ui);
    let tab = ui.state.browser.active_tab().unwrap();
    assert_eq!(tab.id(), reader);
    assert!(tab.reading());
    let selected = ui.selected_text().unwrap_or_default();
    assert!(
        selected.starts_with(start) && !selected.contains(end),
        "selected {selected:?}"
    );
    ui.update(|state, tx| {
        assert_eq!(
            tx.focused(),
            Some(crate::ui::viewport::page_focus_key(&state.browser))
        )
    });
}

#[test]
fn reader_wheel_scrolls_the_article_in_wide_and_narrow_panes() {
    use crate::browser::reader::{Block, Reader};
    for viewport in [(1600.0, 900.0), (420.0, 800.0)] {
        let mut ui = reader_window();
        let id = ui.state.browser.active_tab().unwrap().id();
        ui.set_viewport(viewport, 1.0);
        ui.update(|state, _| {
            let Reader::Open(article) = &mut state.browser.tab_mut(id).unwrap().reader else { unreachable!() };
            article.blocks.extend((1..=40).map(|n| Block {
                text: format!("{n}. The river takes a different course each spring. A fresh line of gravel and sand shows where the water crossed the old floodplain."),
                ..Default::default()
            }));
        });
        settle(&mut ui);
        let [x, y, width, height] = ui.presented("reader-scroll-7").unwrap().0;
        let top = |ui: &Runtime<AppState>| ui.presented("reader-7-block-2").unwrap().0[1];
        let before = top(&ui);
        ui.wheel_event(
            elaris_ui::WheelEvent::new(0.0, -160.0).at(x + width * 0.5, y + height * 0.5),
        );
        settle(&mut ui);
        let after = top(&ui);
        assert!(after < before, "{viewport:?}: {before} -> {after}");
    }
}

/// Lands on something the page says has `title`, rests there, and returns the tooltip's box.
fn page_tooltip(
    window: &mut Runtime<AppState>,
    tab: TabId,
    title: &str,
    (x, y): (f32, f32),
) -> [f32; 4] {
    window.pointer_move(x, y);
    window.update(|state, _| {
        let tab = state.browser.tab_mut(tab).unwrap();
        tab.update(crate::engine::TabUpdate::Tooltip(title.into()));
    });
    window.frame(0.016);
    window.frame(window.help_delay + 0.1);
    let (text, rect) = window.help_tooltip().expect("the page's tooltip");
    assert_eq!(text, title);
    rect
}

#[test]
fn a_page_tooltip_shows_by_the_pointer_in_each_pane() {
    let (mut window, _fake) = page_window();
    let left = window.state.browser.active_tab().unwrap().id();
    let mut right = left;
    window.update(|state, _| {
        right = state.browser.open_tab("other.example").unwrap();
        state.browser.place_split(left, 0);
    });
    settle(&mut window);
    // One link straight after another, then a link in the other pane.
    for (tab, title, at) in [
        (left, "First", (500.0, 120.0)),
        (left, "Second", (560.0, 300.0)),
        (right, "Third", (1100.0, 200.0)),
        (right, "Fourth", (1270.0, 780.0)),
    ] {
        let [x, y, w, h] = page_tooltip(&mut window, tab, title, at);
        assert!(x >= 0.0 && x + w <= 1280.0 && y >= 0.0 && y + h <= 800.0);
        assert!(
            x <= at.0 && at.0 <= x + w + 12.0,
            "{title} at {x} for {at:?}"
        );
        let gap = (y - at.1).max(at.1 - (y + h));
        assert!((0.0..=24.0).contains(&gap), "{title} is {gap} from {at:?}");
    }
}

fn date_picker(input_type: &str, value: &str, maximum: &str) -> (Runtime<AppState>, FakeEngine) {
    let (mut window, fake) = page_window();
    let tab = window.state.browser.active_tab().unwrap().id();
    let picker = FormPicker::Date {
        input_type: input_type.into(),
        value: value.into(),
        minimum: String::new(),
        maximum: maximum.into(),
    };
    fake.updates
        .send(Update::FormPicker(tab, Some((11, picker))))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    settle(&mut window);
    window.update(|_, tx| tx.focus("page-picker-value", false));
    window.frame(0.016);
    assert_eq!(window.presented_focus_key(), Some("page-picker-value"));
    fake.commands.try_iter().for_each(drop);
    (window, fake)
}

fn picker_replies(fake: &FakeEngine) -> Vec<Option<Vec<u8>>> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(
                _,
                ViewCommand::ReplyToPicker {
                    request_id: 11,
                    response,
                },
            ) => Some(response),
            _ => None,
        })
        .collect()
}

#[test]
fn enter_in_a_time_picker_submits_a_valid_value_once() {
    let (mut window, fake) = date_picker("time", "09:30:00", "09:30");
    press(&mut window, Key::Enter);
    settle(&mut window);
    assert_eq!(picker_replies(&fake), [Some(b"09:30:00".to_vec())]);

    let (mut window, fake) = date_picker("time", "09:30:01", "09:30");
    press(&mut window, Key::Enter);
    settle(&mut window);
    assert!(picker_replies(&fake).is_empty(), "past the maximum");
    assert!(window.state.form_picker.is_some());
}

#[test]
fn a_date_picker_keeps_clear_after_its_initial_value_is_emptied() {
    let (mut window, fake) = date_picker("date", "2026-06-01", "");
    for _ in 0.."2026-06-01".len() {
        press(&mut window, Key::Backspace);
    }
    settle(&mut window);
    let [x, y, w, h] = window
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.role == "button" && e.label.as_deref() == Some("Clear"))
        .expect("Clear stays while the page still holds a value")
        .rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(picker_replies(&fake), [Some(Vec::new())]);
}
