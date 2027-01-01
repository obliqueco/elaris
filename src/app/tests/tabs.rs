// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use elaris_ui::Mods;

#[test]
fn cmd_shift_t_reopens_the_last_closed_tab() {
    let mut state = AppState::new(Some("example.com"));
    let original = state.browser.active_tab().unwrap().id();
    state.close(original);
    assert!(state.omnibox.open);

    let event = KeyEvent {
        key: Key::Command('t'),
        mods: Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    };
    assert!(crate::shortcuts::on_key(
        &mut state,
        &event,
        &mut Tx::default()
    ));

    let reopened = state.browser.active_tab().unwrap();
    assert_ne!(reopened.id(), original);
    assert_eq!(reopened.url, "https://example.com");
    assert!(!state.omnibox.open);
    assert!(state.recently_closed().is_empty());
}
#[test]
fn closing_a_favourite_keeps_it_and_moves_to_a_neighbour() {
    let mut state = AppState::new(Some("favourite.example"));
    let favourite = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    let regular = state.browser.open_tab("regular.example").unwrap();
    state.activate(favourite);

    state.close(favourite);
    assert!(state.browser.tab(favourite).is_some());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(regular));
    assert!(state.recently_closed().is_empty());

    // As the only tab, it is kept and the window shows the blank page.
    state.close(regular);
    state.close(favourite);
    assert!(state.browser.tab(favourite).is_some());
    assert_eq!(state.browser.active_tab().map(Tab::id), None);
    assert!(!state.omnibox.open);
}
#[test]
fn close_others_keeps_favourites() {
    let mut state = AppState::new(Some("favourite.example"));
    let favourite = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    let kept = state.browser.open_tab("kept.example").unwrap();
    let closed = state.browser.open_tab("closed.example").unwrap();
    state.activate(kept);

    state.close_others(kept);
    assert!(state.browser.tab(favourite).is_some());
    assert!(state.browser.tab(closed).is_none());
    assert_eq!(state.recently_closed().len(), 1);
}
#[test]
fn clear_regular_tabs_keeps_favourites_open() {
    let mut state = AppState::new(Some("favourite.example"));
    let favourite = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    state.browser.open_tab("one.example").unwrap();
    state.browser.open_tab("two.example").unwrap();

    state.clear_regular_tabs();
    let remaining: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(remaining, [favourite]);
    assert_eq!(state.recently_closed().len(), 2);
}
#[test]
fn omnibox_routes_internal_pages_and_keeps_ordinary_web_navigation() {
    let mut state = AppState::new(Some("example.com"));
    let tab = state.browser.active_tab().unwrap().id();
    state.open_omnibox(omnibox::Mode::Current);
    state
        .omnibox
        .input
        .replace_text("elaris://settings".to_owned());
    state.submit_omnibox();
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert!(state.browser.active_tab().unwrap().is_internal());
    assert_eq!(active_url(&state), "elaris://settings");

    state.open_omnibox(omnibox::Mode::Current);
    state.omnibox.input.replace_text("example.org".to_owned());
    state.submit_omnibox();
    assert!(!state.browser.active_tab().unwrap().is_internal());
    assert_eq!(active_url(&state), "https://example.org");
}
#[test]
fn closing_the_last_tab_returns_to_the_empty_omnibox() {
    let mut state = AppState::new(Some("example.com"));
    let only = state.browser.active_tab().unwrap().id();
    state.close(only);
    assert!(state.browser.tabs().is_empty());
    assert!(state.omnibox.open);
    assert!(state.omnibox.input.text.is_empty());
}

#[test]
fn tab_menu_quick_actions_share_a_row_and_mute_the_target() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    state.open_context_menu(Some(second), elaris_ui::PointerPress { x: 70.0, y: 120.0 });
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1000.0, 800.0),
        elaris_ui::Env::new(true, 1.0),
    );
    for frame in 0..30 {
        ui.frame(frame as f64 * 0.016);
    }
    let rect = |label| {
        ui.elements()
            .into_iter()
            .find(|node| {
                node.label.as_deref() == Some(label)
                    && node.key.as_deref().is_some_and(|key| {
                        key.starts_with("tab-action-")
                            || key.starts_with("sidebar-context-menu-item")
                    })
            })
            .unwrap()
            .rect
    };
    let [x, y, w, h] = rect("Mute Tab");
    let pin = rect("Pin Tab");
    let duplicate = rect("Duplicate");
    assert_eq!((pin[1], duplicate[1]), (y, y));
    assert!(pin[0] + pin[2] < x && x + w < duplicate[0]);
    assert_eq!((h, rect("Reload")[3]), (28.0, 28.0));
    ui.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.pointer_up(x + w / 2.0, y + h / 2.0);
    ui.frame(0.5);
    assert!(ui.state.context_menu().is_none());
    assert!(ui.state.browser.tab(second).unwrap().muted);
    assert!(!ui.state.browser.tab(first).unwrap().muted);
}

#[test]
fn ctrl_clicked_tabs_split_from_the_context_menu() {
    use elaris_ui::PhysicalInput;

    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let center = |runtime: &elaris_ui::Runtime<AppState>,
                  pick: &dyn Fn(&elaris_ui::ElementInfo) -> bool| {
        let [x, y, w, h] = runtime.elements().into_iter().find(pick).unwrap().rect;
        [x + w / 2.0, y + h / 2.0]
    };
    let row = |tab: TabId| {
        let key = format!("tab-{}", tab.raw());
        move |node: &elaris_ui::ElementInfo| node.key.as_deref() == Some(key.as_str())
    };

    runtime.physical_input(PhysicalInput::Modifiers(Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    }));
    runtime.frame(0.0);
    let [x, y] = center(&runtime, &row(third));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
    runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
    runtime.frame(0.0);
    assert_eq!(runtime.state.browser.active_tab().map(Tab::id), Some(first));
    assert_eq!(
        runtime.state.splittable_selection(),
        Some(vec![first, third])
    );

    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    for frame in 1..30 {
        runtime.frame(frame as f64 * 0.016);
    }
    let [x, y] = center(&runtime, &|node| {
        node.label.as_deref() == Some("Split Tabs")
    });
    runtime.pointer_move(x, y);
    runtime.frame(0.5);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.52);
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(first), Some(third)]
    );
    assert!(runtime.state.tab_selection.is_empty());
    assert!(runtime.state.browser.tab(second).is_some());
}

#[test]
fn close_shortcut_in_an_empty_space_waits_for_hidden_pages_to_agree() {
    use crate::engine::{Command, Engine, Update};

    let mut state = AppState::new(Some("draft.example"));
    state.settings.confirm_quit = false;
    let draft = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(draft).unwrap().engine.pending_load = None;
    let empty = state
        .browser
        .create_space(
            "Empty",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state.switch_space(empty, &mut Tx::default());
    let mut window = sidebar_window(state);
    window.on_key = Some(crate::shortcuts::on_key);
    window.poll = Some(crate::app::poll);
    for approved in [false, true] {
        assert!(window.state.browser.active_tab().is_none());
        window.key(KeyEvent {
            key: Key::Command('w'),
            mods: super::page_undo::primary(false),
        });
        window.frame(0.016);
        assert!(window.shell_request.is_none());
        assert!(
            fake.commands
                .try_iter()
                .any(|cmd| cmd == Command::PreflightClose(draft))
        );
        fake.updates
            .send(Update::CloseDecision(draft, approved))
            .unwrap();
        window.frame(0.016);
        assert_eq!(window.shell_request.is_some(), approved);
        assert!(window.state.browser.tab(draft).is_some());
    }
}

#[test]
fn window_closes_when_a_page_never_answers_its_unload_check() {
    use crate::engine::Engine;

    let mut state = AppState::new(Some("hung.example"));
    let hung = state.browser.active_tab().unwrap().id();
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(hung).unwrap().engine.pending_load = None;

    assert!(!state.close_requested(&mut Tx::default()));
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
    assert!(!state.closing_tabs.is_empty(), "a fresh check still waits");

    state.closing_tabs[0].asked -= std::time::Duration::from_secs(10);
    let polled = state.browser.poll();
    let mut tx = Tx::default();
    state.poll_tab_close(&polled, &mut tx);
    assert!(state.closing_tabs.is_empty());
    assert!(!state.browser.tab(hung).unwrap().awaiting_close);

    // A later close request is not swallowed by the earlier check.
    assert!(!state.close_requested(&mut Tx::default()));
    assert!(!state.closing_tabs.is_empty());
}

#[test]
fn closing_a_mini_window_never_waits_for_the_regular_windows_quit_dialog() {
    let mut state = AppState::new(Some("example.com"));
    state.make_mini();
    state.settings.confirm_quit = true;

    assert!(!state.holds_close_for_quit_dialog(1));
    assert!(!state.quit_confirmation);
    assert!(!state.holds_close_for_quit_dialog(0));
}

/// Elaris's own close button and the system's close share one check, so "Ask before quitting"
/// holds the last window either way and never holds one of several.
#[cfg(target_os = "linux")]
#[test]
fn closing_the_last_window_waits_for_the_quit_dialog() {
    let mut state = AppState::new(Some("example.com"));
    state.settings.confirm_quit = true;
    assert!(
        !state.holds_close_for_quit_dialog(2),
        "one of several windows closes without asking"
    );
    assert!(!state.quit_confirmation);

    state.settings.confirm_quit = false;
    assert!(
        !state.holds_close_for_quit_dialog(1),
        "with the setting off the last window closes without asking"
    );

    state.settings.confirm_quit = true;
    assert!(state.holds_close_for_quit_dialog(1));
    assert!(
        state.quit_confirmation,
        "the last window opens the quit dialog"
    );
    assert!(
        state.closing_tabs.is_empty(),
        "no page is asked to unload before the user answers"
    );

    // A second click while the dialog is open still waits for it.
    assert!(state.holds_close_for_quit_dialog(1));
    state.confirm_window_close(&mut Tx::default());
    assert!(!state.quit_confirmation, "confirming closes the dialog");
}

#[cfg(target_os = "linux")]
#[test]
fn quit_dialog_confirms_with_enter_and_cancels_after_shift_tab() {
    use crate::engine::{Command, Engine, FakeEngine, ViewCommand};
    use elaris_ui::{Env, Runtime};

    fn dialog_runtime() -> (Runtime<AppState>, FakeEngine) {
        let mut state = AppState::new(Some("example.com"));
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let ids: Vec<_> = state
            .browser
            .tabs()
            .iter()
            .map(crate::tab::Tab::id)
            .collect();
        for id in ids {
            state.browser.tab_mut(id).unwrap().engine.pending_load = None;
        }
        let mut runtime = Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.update(|state, tx| {
            tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
        });
        runtime.frame(1.0 / 60.0);
        // `close_requested` opens the dialog only with a registered window, so simulate its
        // outcome: the page holds focus when the confirmation appears.
        runtime.update(|state, _| {
            state.quit_confirmation = true;
        });
        runtime.frame(2.0 / 60.0);
        assert!(runtime.state.quit_confirmation);
        fake.commands.try_iter().for_each(drop);
        (runtime, fake)
    }

    fn no_enter_reached_page(fake: &FakeEngine) {
        assert!(
            !fake.commands.try_iter().any(|command| matches!(&command,
                Command::View(_, ViewCommand::Key(key))
                    if key.key == elaris::engine_api::Key::Return
            )),
            "Enter never reaches the page while the quit dialog is open"
        );
    }

    // Enter on the focused Quit button confirms the quit instead of reaching the page.
    let (mut runtime, fake) = dialog_runtime();
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(3.0 / 60.0);
    assert!(
        !runtime.state.quit_confirmation,
        "Enter confirms the quit dialog"
    );
    assert!(
        !runtime.state.closing_tabs.is_empty(),
        "confirming starts the window close"
    );
    no_enter_reached_page(&fake);

    // Shift+Tab moves back to Cancel, where Enter cancels instead of confirming.
    let (mut runtime, fake) = dialog_runtime();
    runtime.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    runtime.frame(3.0 / 60.0);
    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(4.0 / 60.0);
    assert!(
        !runtime.state.quit_confirmation,
        "Shift+Tab then Enter dismisses the quit dialog"
    );
    assert!(
        runtime.state.closing_tabs.is_empty(),
        "cancelling never starts the window close"
    );
    no_enter_reached_page(&fake);
}

#[test]
fn an_engine_restart_while_a_page_decides_on_leaving_keeps_the_tab() {
    use crate::engine::{Command, Engine};

    let mut state = AppState::new(Some("first.example"));
    let tab = state.browser.open_tab("second.example").unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine.clone());
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    state.close(tab);
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::PreflightClose(tab))
    );

    // The restart ends the page that was asked, so nothing will answer and nothing is showing.
    engine.fake_restart();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
    assert!(!state.browser.tab(tab).unwrap().awaiting_close);
    assert!(state.closing_tabs.is_empty());
}

fn sidebar_window(state: AppState) -> elaris_ui::Runtime<AppState> {
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 760.0),
        elaris_ui::Env::new(true, 1.0),
    );
    runtime.frame(0.0);
    runtime
}

/// Picks `label` from the context menu of tab `tab`'s sidebar row.
pub(super) fn pick_tab_submenu_item(
    runtime: &mut elaris_ui::Runtime<AppState>,
    tab: TabId,
    submenu: &str,
    label: &str,
) {
    let center = |runtime: &elaris_ui::Runtime<AppState>,
                  pick: &dyn Fn(&elaris_ui::ElementInfo) -> bool| {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|node| !node.exiting && pick(node))
            .unwrap()
            .rect;
        [x + w / 2.0, y + h / 2.0]
    };
    let key = format!("tab-{}", tab.raw());
    let [x, y] = center(runtime, &|node| node.key.as_deref() == Some(key.as_str()));
    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    for frame in 1..30 {
        runtime.frame(frame as f64 * 0.016);
    }
    let [sx, sy] = center(runtime, &|node| node.label.as_deref() == Some(submenu));
    runtime.pointer_move(sx, sy);
    for frame in 1..30 {
        runtime.frame(frame as f64 * 0.016);
    }
    let [x, y] = center(runtime, &|node| {
        node.role.starts_with("menuitem") && node.label.as_deref() == Some(label)
    });
    runtime.pointer_move(x, y);
    runtime.frame(0.5);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.52);
}

#[test]
fn a_speaker_button_sits_evenly_between_the_tab_icon_and_title() {
    use crate::ui::theme;

    for horizontal in [false, true] {
        for muted in [false, true] {
            let mut state = AppState::new(Some("https://home.example/"));
            let id = state.browser.open_tab("https://music.example/").unwrap();
            let tab = state.browser.tab_mut(id).unwrap();
            tab.title = "Morning mix".into();
            tab.playing_audio = true;
            tab.muted = muted;
            if horizontal {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            }
            let mut runtime = elaris_ui::Runtime::new(
                state,
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            runtime.frame(1.0);
            let (button, _) = runtime.presented(&format!("audio-{}", id.raw())).unwrap();
            let title = runtime
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.text.as_deref() == Some("Morning mix")
                        && (e.rect[1]..e.rect[1] + e.rect[3]).contains(&(button[1] + 10.0))
                })
                .unwrap();
            let gap = title.rect[0] - (button[0] + button[2]);
            assert!(
                (gap - theme::AUDIO_GAP).abs() < 0.5,
                "horizontal {horizontal}, muted {muted}: {gap}"
            );
            assert_eq!(button[2], theme::AUDIO_BUTTON);
        }
    }
}
