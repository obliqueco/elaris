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
fn bulk_close_waits_for_every_page_and_cancels_without_removing_tabs() {
    use crate::engine::{Command, Engine, TabUpdate, Update};

    let mut state = AppState::new(Some("first.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("second.example").unwrap();
    let kept = state.browser.open_tab("kept.example").unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    for id in [first, second] {
        state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }

    let decide = |state: &mut AppState, tab, approved| {
        assert!(
            fake.commands
                .try_iter()
                .any(|command| matches!(command, Command::PreflightClose(id) if id == tab))
        );
        fake.updates
            .send(Update::CloseDecision(tab, approved))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut Tx::default());
    };

    state.close_others(kept);
    decide(&mut state, first, true);
    assert_eq!(state.browser.tabs().len(), 3);
    decide(&mut state, second, false);
    assert_eq!(state.browser.tabs().len(), 3);
    assert!(state.recently_closed().is_empty());

    state.close_others(kept);
    decide(&mut state, first, true);
    fake.updates
        .send(Update::Tab(
            first,
            TabUpdate::NavigationCommitted("https://replacement.example".into()),
        ))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
    decide(&mut state, second, true);
    assert_eq!(state.browser.tabs().len(), 3);
    assert!(state.recently_closed().is_empty());

    state.close_others(kept);
    decide(&mut state, first, true);
    assert_eq!(state.browser.tabs().len(), 3);
    decide(&mut state, second, true);
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(state.browser.active_tab().unwrap().id(), kept);
    assert_eq!(state.recently_closed().len(), 2);
}

#[test]
fn split_selection_excludes_tabs_moved_to_another_space() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let work = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    state.tab_selection = vec![first, second];
    assert_eq!(state.splittable_selection(), Some(vec![first, second]));

    assert!(state.browser.move_tab_to_space(second, work));
    assert_eq!(state.splittable_selection(), None);
    state.split_selected_tabs();
    assert!(state.browser.displayed_split().is_none());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(first));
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
fn window_resize_asks_for_a_frame_that_sends_the_page_its_size() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(Some("example.com")),
        crate::ui::view,
        (1000.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    for _ in 0..60 {
        runtime.frame(1.0 / 60.0);
    }
    let rest = runtime.wake_deadline().unwrap_or(f64::INFINITY);

    runtime.set_viewport((1200.0, 800.0), 1.0);
    // Rune lays out at the new size on the frame after it learns of it.
    runtime.frame(1.0 / 60.0);
    runtime.frame(1.0 / 60.0);
    assert!(runtime.wake_deadline().is_some_and(|at| at < rest));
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
fn tab_menu_mutes_and_unmutes_the_tab() {
    let state = AppState::new(Some("example.com"));
    let tab = state.browser.active_tab().unwrap().id();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    for (label, muted) in [("Mute Tab", true), ("Unmute Tab", false)] {
        // The test opens the menu outside an input handler. Schedule the view update
        // explicitly rather than depending on an unrelated hover poll to rebuild it.
        runtime.update(|state, _| {
            state.open_context_menu(Some(tab), elaris_ui::PointerPress { x: 120.0, y: 160.0 })
        });
        for _ in 0..35 {
            runtime.frame(1.0 / 60.0);
        }
        let [x, y, width, height] = runtime
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some(label) && !element.exiting)
            .unwrap_or_else(|| panic!("the tab menu offers {label}"))
            .rect;
        runtime.pointer_down(x + width / 2.0, y + height / 2.0);
        runtime.pointer_up(x + width / 2.0, y + height / 2.0);
        runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state.browser.tab(tab).unwrap().muted, muted);
    }
}

#[test]
fn a_dragged_group_lands_in_order_where_it_was_dropped() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let [b, c, d, e] = ["b.example", "c.example", "d.example", "e.example"]
        .map(|address| state.browser.open_tab(address).unwrap());
    let order = |state: &AppState| {
        state
            .browser
            .section_tabs(TabSection::Regular)
            .map(Tab::id)
            .collect::<Vec<_>>()
    };
    // The index counts the tabs that stay: after E, then between C and D.
    state
        .commit_tab_move_group(&[a, b], TabSection::Regular, 3, None, None)
        .unwrap();
    assert_eq!(order(&state), [c, d, e, a, b]);
    state
        .commit_tab_move_group(&[a, b], TabSection::Regular, 1, None, None)
        .unwrap();
    assert_eq!(order(&state), [c, a, b, d, e]);
}

#[test]
fn a_group_moves_to_favourites_whole_or_not_at_all() {
    use elaris_core::context::ProfileId;

    let mut state = AppState::new(Some("home.example"));
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    let home_tab = state.browser.active_tab().unwrap().id();
    let work_tab = state.browser.open_tab_as("work.example", work).unwrap();
    let pair = [home_tab, work_tab];
    state.activate(home_tab);
    state.place_split_tab(work_tab, 1);
    let folder = state.browser.create_folder(&pair, "Both").unwrap();
    let layout = |state: &AppState| {
        let tabs: Vec<_> = state
            .browser
            .tabs()
            .iter()
            .map(|tab| (tab.id(), tab.section(), tab.folder()))
            .collect();
        (tabs, state.browser.visible_tabs())
    };
    let before = layout(&state);
    assert_eq!(before.0[0], (home_tab, TabSection::Regular, Some(folder)));

    // No space shows Work's favourites, so neither tab may leave.
    for tabs in [pair, [work_tab, home_tab]] {
        state
            .commit_tab_move_group(&tabs, TabSection::Favourite, 0, None, None)
            .unwrap_err();
        assert_eq!(layout(&state), before);
    }

    state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    state
        .commit_tab_move_group(&pair, TabSection::Favourite, 0, None, None)
        .unwrap();
    for (tab, profile) in [(home_tab, ProfileId::DEFAULT), (work_tab, work)] {
        let tab = state.browser.tab(tab).unwrap();
        assert_eq!(
            (tab.section(), tab.profile()),
            (TabSection::Favourite, profile)
        );
    }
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

/// Clicks `tab` in the tab bar, down the side or along the top, with `mods` held.
fn click_tab(runtime: &mut elaris_ui::Runtime<AppState>, tab: TabId, mods: Mods) {
    use elaris_ui::PhysicalInput;

    let keys = [
        format!("tab-{}", tab.raw()),
        crate::ui::horizontal_tabs::key(tab),
    ];
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|node| !node.exiting && node.key.as_ref().is_some_and(|key| keys.contains(key)))
        .unwrap()
        .rect;
    let [x, y] = [x + w / 2.0, y + h / 2.0];
    runtime.physical_input(PhysicalInput::Modifiers(mods));
    runtime.frame(0.016);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.016);
    runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
    runtime.frame(0.016);
}

fn shift() -> Mods {
    Mods {
        shift: true,
        ..Mods::default()
    }
}

fn command() -> Mods {
    Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

/// The selected tabs of the space on screen, in tab order.
fn selected(state: &AppState) -> Vec<TabId> {
    state
        .browser
        .space_tabs()
        .map(Tab::id)
        .filter(|tab| state.tab_selected(*tab))
        .collect()
}

/// A window with six tabs in its sidebar, the first one active.
fn six_tabs() -> (AppState, [TabId; 6]) {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let [two, three, four, five, six] = [
        "two.example",
        "three.example",
        "four.example",
        "five.example",
        "six.example",
    ]
    .map(|url| state.browser.open_tab(url).unwrap());
    (state, [one, two, three, four, five, six])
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

#[test]
fn shift_click_selects_the_range_from_the_last_picked_tab() {
    let (state, tabs) = six_tabs();
    let mut runtime = sidebar_window(state);
    click_tab(&mut runtime, tabs[0], Mods::default());
    click_tab(&mut runtime, tabs[4], shift());
    assert_eq!(selected(&runtime.state), tabs[..5]);
    assert_eq!(
        runtime.state.browser.active_tab().map(Tab::id),
        Some(tabs[0]),
        "selecting shows no other tab"
    );

    click_tab(&mut runtime, tabs[2], shift());
    assert_eq!(
        selected(&runtime.state),
        tabs[..3],
        "the range keeps its start"
    );

    click_tab(&mut runtime, tabs[5], command());
    click_tab(&mut runtime, tabs[4], shift());
    assert_eq!(
        selected(&runtime.state),
        tabs[4..],
        "a range runs backwards from the tab Ctrl picked"
    );

    click_tab(&mut runtime, tabs[1], command());
    click_tab(
        &mut runtime,
        tabs[2],
        Mods {
            shift: true,
            ..command()
        },
    );
    assert_eq!(
        selected(&runtime.state),
        [tabs[1], tabs[2], tabs[4], tabs[5]],
        "Ctrl and Shift together add the range"
    );

    click_tab(&mut runtime, tabs[3], Mods::default());
    assert!(runtime.state.tab_selection.is_empty());
    assert_eq!(
        runtime.state.browser.active_tab().map(Tab::id),
        Some(tabs[3])
    );
}

#[test]
fn a_shift_range_crosses_sections_and_skips_tabs_in_closed_folders() {
    let (mut state, tabs) = six_tabs();
    state
        .browser
        .move_tab_to(tabs[0], TabSection::Pinned, 0)
        .unwrap();
    let folder = state.browser.create_folder(&tabs[2..4], "Later").unwrap();
    state.browser.set_folder_collapsed(folder, true);
    let mut runtime = sidebar_window(state);
    click_tab(&mut runtime, tabs[5], shift());
    let selected = selected(&runtime.state);
    assert_eq!(selected.len(), 4);
    for tab in [tabs[0], tabs[1], tabs[4], tabs[5]] {
        assert!(selected.contains(&tab));
    }
}

#[test]
fn a_shift_range_follows_the_rows_on_screen_around_a_split() {
    for horizontal in [false, true] {
        let (mut state, tabs) = six_tabs();
        if horizontal {
            state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
        }
        // The split's row holds tabs 0 and 2, above tab 1.
        state.activate(tabs[0]);
        state.place_split_tab(tabs[2], 1);
        let mut runtime = sidebar_window(state);
        click_tab(&mut runtime, tabs[1], Mods::default());
        click_tab(&mut runtime, tabs[3], shift());
        assert_eq!(selected(&runtime.state), [tabs[1], tabs[3]]);

        click_tab(&mut runtime, tabs[4], shift());
        assert_eq!(
            selected(&runtime.state),
            [tabs[1], tabs[3], tabs[4]],
            "the range keeps its start"
        );
        click_tab(&mut runtime, tabs[2], shift());
        assert_eq!(selected(&runtime.state), [tabs[1], tabs[2]]);

        click_tab(&mut runtime, tabs[5], command());
        click_tab(
            &mut runtime,
            tabs[4],
            Mods {
                shift: true,
                ..command()
            },
        );
        assert_eq!(
            selected(&runtime.state),
            [tabs[1], tabs[2], tabs[4], tabs[5]]
        );
    }
}

#[test]
fn a_shift_range_takes_a_split_that_peeks_out_of_a_closed_folder() {
    let (mut state, tabs) = six_tabs();
    state.activate(tabs[1]);
    state.place_split_tab(tabs[3], 1);
    let folder = state
        .browser
        .create_folder(&[tabs[1], tabs[2], tabs[3]], "Later")
        .unwrap();
    state.browser.set_folder_collapsed(folder, true);
    state.activate(tabs[1]);
    let mut runtime = sidebar_window(state);
    click_tab(&mut runtime, tabs[0], Mods::default());
    let key = |tab: TabId| format!("tab-{}", tab.raw());
    let peeking = runtime
        .elements()
        .iter()
        .any(|node| !node.exiting && node.key.as_deref() == Some(key(tabs[3]).as_str()));
    click_tab(&mut runtime, tabs[4], shift());
    let selected = selected(&runtime.state);
    assert!(!selected.contains(&tabs[2]), "a hidden tab stays out");
    assert_eq!(selected.contains(&tabs[1]), peeking);
    assert_eq!(selected.contains(&tabs[3]), peeking);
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

fn space_of(state: &AppState, tab: TabId) -> elaris_session::spaces::SpaceId {
    state.browser.tab(tab).unwrap().space()
}

#[test]
fn move_to_space_takes_every_selected_tab_in_order() {
    let (mut state, tabs) = six_tabs();
    let home = state.browser.active_space();
    let office = state
        .browser
        .create_space(
            "Office",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    let mut runtime = sidebar_window(state);
    click_tab(&mut runtime, tabs[0], Mods::default());
    click_tab(&mut runtime, tabs[4], shift());
    pick_tab_submenu_item(&mut runtime, tabs[2], "Move to Space", "Office");

    let state = &mut runtime.state;
    assert_eq!(
        tabs.map(|tab| space_of(state, tab) == office),
        [true, true, true, true, true, false]
    );
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(tabs[5]));
    assert!(state.tab_selection.is_empty());
    state.browser.focus_space(office);
    let moved: Vec<_> = state.browser.space_tabs().map(Tab::id).collect();
    assert_eq!(moved, tabs[..5]);
}

#[test]
fn move_to_space_on_an_unselected_tab_leaves_the_selection() {
    let (mut state, tabs) = six_tabs();
    let office = state
        .browser
        .create_space(
            "Office",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    let mut runtime = sidebar_window(state);
    click_tab(&mut runtime, tabs[0], Mods::default());
    click_tab(&mut runtime, tabs[2], shift());
    pick_tab_submenu_item(&mut runtime, tabs[4], "Move to Space", "Office");
    let state = &runtime.state;
    assert_eq!(
        tabs.map(|tab| space_of(state, tab) == office),
        [false, false, false, false, true, false]
    );
    assert_eq!(selected(state), tabs[..3]);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(tabs[0]));
}

#[test]
fn move_to_space_on_one_pane_takes_the_split_and_the_selection_around_it() {
    let (mut state, tabs) = six_tabs();
    let office = state
        .browser
        .create_space(
            "Office",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    let split = crate::browser::split::Split::of(&[tabs[2], tabs[1]], 0.3).unwrap();
    state.browser.parked_splits.push(split);
    state.activate(tabs[5]);
    state.tab_selection = vec![tabs[0], tabs[1]];
    let mut runtime = sidebar_window(state);
    pick_tab_submenu_item(&mut runtime, tabs[2], "Move to Space", "Office");

    let state = &mut runtime.state;
    assert_eq!(
        tabs.map(|tab| space_of(state, tab) == office),
        [true, true, true, false, false, false]
    );
    assert!(state.tab_selection.is_empty());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(tabs[5]));

    let bytes = elaris_session::encode(&[state.session_snapshot()], true).unwrap();
    let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    let panes: Vec<_> = restored
        .browser
        .splits()
        .next()
        .unwrap()
        .tabs()
        .map(|tab| restored.browser.tab(tab).unwrap().url.clone())
        .collect();
    assert_eq!(panes, ["https://three.example", "https://two.example"]);
}

#[test]
fn a_split_too_wide_for_the_space_says_so_and_stays() {
    let (mut state, tabs) = six_tabs();
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let office = state
        .browser
        .create_space("Office", None, None, other)
        .unwrap();
    state.browser.set_split_view_limit(3);
    state.browser.set_other_split_limit(other, 2);
    let split = crate::browser::split::Split::of(&tabs[..3], 0.5).unwrap();
    state.browser.parked_splits.push(split);
    state.tab_selection = tabs[..4].to_vec();

    state.move_tab_to_space(tabs[0], office, &mut Tx::default());
    assert!(tabs.iter().all(|tab| space_of(&state, *tab) != office));
    assert!(state.browser.parked_splits == [split]);
    assert_eq!(selected(&state), tabs[..4]);
    assert!(
        state.toasts.shown[0]
            .toast
            .message
            .contains("up to 2 panes")
    );
}

#[test]
fn split_left_and_right_add_a_pane_below_the_limit() {
    let mut state = AppState::new(Some("one.example"));
    state.browser.split_view_limit = 4;
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let fourth = state.browser.open_tab("four.example").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);

    pick_tab_submenu_item(&mut runtime, third, "Split View", "Split Right");
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(first), Some(second), Some(third)]
    );
    pick_tab_submenu_item(&mut runtime, fourth, "Split View", "Split Left");
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(fourth), Some(first), Some(second), Some(third)]
    );
}

#[test]
fn split_left_and_right_replace_an_edge_only_at_the_limit() {
    let mut state = AppState::new(Some("one.example"));
    state.browser.split_view_limit = 3;
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let third = state.browser.open_tab("three.example").unwrap();
    let fourth = state.browser.open_tab("four.example").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    state.split_tab_to_edge(third, false);
    assert_eq!(
        state.browser.visible_tabs(),
        [Some(first), Some(second), Some(third)]
    );

    // A tab already in the split moves to that edge without growing it.
    state.split_tab_to_edge(third, true);
    assert_eq!(
        state.browser.visible_tabs(),
        [Some(third), Some(first), Some(second)]
    );

    state.split_tab_to_edge(fourth, false);
    assert_eq!(
        state.browser.visible_tabs(),
        [Some(third), Some(first), Some(fourth)]
    );
    assert!(state.browser.tab(second).is_some());
}

#[test]
fn split_left_from_outside_a_hidden_split_opens_the_picker() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let [b, c] = ["b.example", "c.example"].map(|address| state.browser.open_tab(address).unwrap());
    state.activate(a);
    state.place_split_tab(b, 1);
    state.activate(c);

    assert!(state.split_to_side(c, true));
    assert!(state.browser.splits().any(|split| split.tabs().eq([a, b])));
}

/// Tabs A, B, C and D with A, B and C split on screen, three panes allowed.
fn three_pane_split() -> (AppState, [TabId; 4]) {
    let mut state = AppState::new(Some("a.example"));
    state.browser.split_view_limit = 3;
    let a = state.browser.active_tab().unwrap().id();
    let [b, c, d] = ["b.example", "c.example", "d.example"]
        .map(|address| state.browser.open_tab(address).unwrap());
    state.activate(a);
    state.place_split_tab(b, 1);
    state.split_tab_to_edge(c, false);
    assert_eq!(state.browser.visible_tabs(), [Some(a), Some(b), Some(c)]);
    (state, [a, b, c, d])
}

#[test]
fn closing_or_removing_a_middle_pane_keeps_the_split() {
    let (mut state, [a, b, c, _]) = three_pane_split();
    state.close(b);
    assert_eq!(state.browser.visible_tabs(), [Some(a), Some(c)]);

    let (state, [a, b, c, _]) = three_pane_split();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    pick_tab_submenu_item(&mut runtime, b, "Split View", "Remove Pane");
    assert_eq!(runtime.state.browser.visible_tabs(), [Some(a), Some(c)]);
    assert!(runtime.state.browser.tab(b).is_some());
}

#[test]
fn closing_a_background_split_member_keeps_the_active_tab() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.activate(a);
    state.place_split_tab(b, 1);
    state.activate(c);
    state.close(a);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(c));
}

#[test]
fn the_tab_menu_acts_on_the_clicked_tabs_own_split() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.activate(a);
    state.place_split_tab(b, 1);
    state.activate(c);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);

    pick_tab_submenu_item(&mut runtime, a, "Split View", "Swap Panes");
    assert_eq!(runtime.state.browser.split_members(a), [b, a]);
    assert_eq!(runtime.state.browser.active_tab().map(Tab::id), Some(c));

    let open_split_submenu =
        |runtime: &mut elaris_ui::Runtime<AppState>, tab: TabId| -> Vec<String> {
            let key = format!("tab-{}", tab.raw());
            let [x, y, w, h] = runtime
                .elements()
                .into_iter()
                .find(|node| !node.exiting && node.key.as_deref() == Some(key.as_str()))
                .unwrap()
                .rect;
            runtime.secondary_down(x + w / 2.0, y + h / 2.0);
            runtime.secondary_up(x + w / 2.0, y + h / 2.0);
            for frame in 1..30 {
                runtime.frame(frame as f64 * 0.016);
            }
            let [sx, sy, sw, sh] = runtime
                .elements()
                .into_iter()
                .find(|node| !node.exiting && node.label.as_deref() == Some("Split View"))
                .expect("Split View submenu in tab context menu")
                .rect;
            runtime.pointer_move(sx + sw / 2.0, sy + sh / 2.0);
            for frame in 1..30 {
                runtime.frame(frame as f64 * 0.016);
            }
            runtime
                .elements()
                .into_iter()
                .filter(|node| !node.exiting)
                .filter_map(|node| node.label)
                .collect()
        };

    // A tab outside a split opens Split View with only the creation actions.
    let unsplit_labels = open_split_submenu(&mut runtime, c);
    assert!(unsplit_labels.iter().any(|label| label == "Close Tab"));
    for item in ["Split Left", "Split Right"] {
        assert!(
            unsplit_labels.iter().any(|label| label == item),
            "Split View submenu should show {item}"
        );
    }
    for item in ["Swap Panes", "Remove Pane", "Exit Split View"] {
        assert!(!unsplit_labels.iter().any(|label| label == item), "{item}");
    }
    runtime.update(|state, _| state.dismiss_context_menu());
    for frame in 1..15 {
        runtime.frame(frame as f64 * 0.016);
    }

    // A tab inside a split exposes the split-management actions inside Split View.
    let split_labels = open_split_submenu(&mut runtime, a);
    for item in [
        "Split Left",
        "Split Right",
        "Swap Panes",
        "Remove Pane",
        "Exit Split View",
    ] {
        assert!(
            split_labels.iter().any(|label| label == item),
            "Split View submenu for split tab should show {item}"
        );
    }
}

/// Opens what belongs to the page on screen: site controls, its menus and an address error.
fn open_page_ui(state: &mut AppState) {
    let tab = state.browser.active_tab().unwrap().id();
    let point = elaris_ui::PointerPress { x: 100.0, y: 100.0 };
    state.site_permissions_open = true;
    state.navigation_menu = Some((tab, point));
    state.reload_menu = Some((tab, point));
    state.zoom_menu = Some((tab, crate::ui::ZoomAnchor::AddressBar));
    state.translate_menu = Some(tab);
    state.address_error = Some("Not an address".to_owned());
}

fn page_ui_open(state: &AppState) -> [bool; 6] {
    [
        state.site_permissions_open,
        state.navigation_menu.is_some(),
        state.reload_menu.is_some(),
        state.zoom_menu.is_some(),
        state.translate_menu.is_some(),
        state.address_error.is_some(),
    ]
}

/// Every way another page comes on screen closes what the last one left open, including those that
/// never go through `activate`.
#[test]
fn a_change_of_page_closes_what_the_last_one_left_open() {
    type Change = fn(&mut AppState, &mut Tx);
    let changes: [(&str, Change); 4] = [
        ("a tab opened in front", |state, _| {
            state.open_tab_in_front("https://front.example/").unwrap();
        }),
        ("the browser closing the tab", |state, _| {
            let tab = state.browser.active_tab().unwrap().id();
            state.browser.close_tab(tab);
        }),
        ("the tab moving to another space", |state, tx| {
            let tab = state.browser.active_tab().unwrap().id();
            let other = state.browser.spaces().all().last().unwrap().id;
            state.move_tab_to_space(tab, other, tx);
        }),
        ("the space being deleted", |state, tx| {
            let space = state.browser.active_space();
            state.open_space_editor(Some(space), tx);
            state.ask_delete_space(tx);
            state.delete_space_confirmed(tx);
        }),
    ];
    for (case, change) in changes {
        let mut state = AppState::new(Some("elaris://history"));
        let first = state.browser.active_space();
        state
            .browser
            .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
        let target = state.browser.space_successor(first).unwrap();
        state.browser.focus_space(target);
        state.open_tab_in_front("elaris://bookmarks").unwrap();
        state.browser.focus_space(first);
        state.browser.open_tab("elaris://history").unwrap();
        state.browser.open_tab("elaris://bookmarks").unwrap();
        let mut window = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            elaris_ui::Env::default(),
        );
        window.poll = Some(crate::app::poll);
        window.frame(0.016);
        window.update(|state, _| open_page_ui(state));
        window.frame(0.016);
        assert_eq!(page_ui_open(&window.state), [true; 6], "{case}: open");
        let before = window.state.browser.active_tab().unwrap().id();

        window.update(change);
        window.frame(0.016);

        let after = window.state.browser.active_tab().map(Tab::id);
        assert_ne!(after, Some(before), "{case}: another page");
        assert_eq!(page_ui_open(&window.state), [false; 6], "{case}: closed");
    }
}

#[test]
fn closing_a_background_tab_keeps_the_page_ui_of_the_active_one() {
    let mut state = AppState::new(Some("active.example"));
    let active = state.browser.active_tab().unwrap().id();
    let idle = state.browser.open_tab("idle.example").unwrap();
    state.activate(active);
    open_page_ui(&mut state);

    state.close_now(idle);
    assert!(state.browser.tab(idle).is_none());
    assert!(!state.sync_page_ui());
    assert_eq!(page_ui_open(&state), [true; 6]);

    let other = state.browser.open_tab("other.example").unwrap();
    state.close_now(active);
    assert!(state.sync_page_ui());
    assert_eq!(state.browser.active_tab().unwrap().id(), other);
    assert_eq!(page_ui_open(&state), [false; 6]);
}

/// The pane menu asks for the next Escape, so it goes with its pane or its split.
#[test]
fn a_pane_menu_closes_with_its_split() {
    for close_menu_pane in [true, false] {
        let mut state = AppState::new(Some("a.example"));
        let a = state.browser.active_tab().unwrap().id();
        let b = state.browser.open_tab("b.example").unwrap();
        state.activate(a);
        state.place_split_tab(b, 1);
        state.activate(a);
        assert!(state.browser.displayed_split().is_some());
        state.pane_menu = Some(a);
        assert!(!state.sync_page_ui());
        assert_eq!(state.pane_menu, Some(a), "stays with its split");

        state.close_now(if close_menu_pane { a } else { b });
        state.sync_page_ui();
        assert_eq!(state.pane_menu, None, "closed its own: {close_menu_pane}");
    }
}

/// In a split of three, the split outlives the closed pane, and the active page does not change.
#[test]
fn a_pane_menu_closes_with_its_pane_while_the_split_stays() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = crate::browser::split::Split::of(&[a, b, c], 0.5);
    state.activate(a);
    state.sync_page_ui();
    state.pane_menu = Some(c);
    assert!(!state.sync_page_ui());
    assert_eq!(state.pane_menu, Some(c), "stays with its pane");

    state.close_now(c);
    assert!(state.sync_page_ui());
    assert_eq!(state.browser.visible_tabs(), [Some(a), Some(b)]);
    assert_eq!(state.browser.active_tab().unwrap().id(), a);
    assert_eq!(state.pane_menu, None);
}

/// Back from a tab a link opened closes it and shows the page with the link. History, beside the
/// closed tab, is active in between and has no Find.
#[test]
fn going_back_to_a_links_page_keeps_find_open_past_history() {
    let mut state = AppState::new(Some("source.example"));
    let source = state.browser.active_tab().unwrap().id();
    state.browser.open_tab("elaris://history").unwrap();
    let link = state.browser.open_tab("link.example").unwrap();
    state.browser.tab_mut(link).unwrap().link_source = Some(source);
    state.activate(link);
    state.open_find(&mut Tx::default());
    assert!(state.find_open);

    state.browser.go_back(link);
    assert!(state.return_to_link_source());

    assert!(state.browser.tab(link).is_none());
    assert_eq!(state.browser.active_tab().unwrap().id(), source);
    assert!(state.find_open);
    assert_eq!(state.find_tab, Some(source));
}

/// Closing a tab a favourite's link opened shows the favourite again. Closing it along with other
/// tabs shows a neighbour, as closing several always does.
#[test]
fn only_closing_a_link_tab_by_itself_returns_to_its_source() {
    use crate::engine::{Engine, Update};

    for several in [false, true] {
        let mut state = AppState::new(Some("source.example"));
        let source = state.browser.active_tab().unwrap().id();
        let other = state.browser.open_tab("other.example").unwrap();
        state
            .browser
            .move_tab_to(source, TabSection::Favourite, 0)
            .unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        fake.updates
            .send(Update::NewTab(
                source,
                "https://link.example/".into(),
                1,
                true,
            ))
            .unwrap();
        state.browser.poll();
        let link = state.browser.active_tab().unwrap().id();
        assert_ne!(link, source);
        let extra = state.browser.open_tab("extra.example").unwrap();
        for tab in [link, extra] {
            // Pages that never loaded have nothing to ask before closing.
            state.browser.tab_mut(tab).unwrap().engine.pending_load = Some("about:blank".into());
        }

        if several {
            state.begin_close(
                vec![link, extra],
                crate::app::tabs::CloseAction::Tabs { keep: None },
            );
        } else {
            state.close(link);
        }
        assert!(state.browser.tab(link).is_none());
        let expected = if several { other } else { source };
        assert_eq!(state.browser.active_tab().unwrap().id(), expected);
    }
}

#[test]
fn an_address_error_shows_until_another_page_does() {
    // A start page that cannot open leaves the restored tabs and its error for the first sync.
    let mut state = AppState::new(Some("example.com"));
    state.address_error = Some("Not an address".to_owned());
    assert!(!state.sync_page_ui());
    assert!(state.address_error.is_some());

    // With no page on screen, an error goes once one opens.
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.close_tab(tab);
    state.sync_page_ui();
    assert!(state.browser.active_tab().is_none());
    state.address_error = Some("Not an address".to_owned());
    assert!(!state.sync_page_ui());
    assert!(state.address_error.is_some());
    state.open_tab_in_front("https://front.example/").unwrap();
    assert!(state.sync_page_ui());
    assert!(state.address_error.is_none());
}

fn answer_hibernate(
    state: &mut AppState,
    fake: &crate::engine::FakeEngine,
    id: TabId,
    approved: bool,
) {
    assert!(state.browser.tab(id).unwrap().awaiting_close);
    fake.updates
        .send(crate::engine::Update::CloseDecision(id, approved))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
}

fn right_click_tab(ui: &mut elaris_ui::Runtime<AppState>, tab: TabId) {
    let [x, y, w, h] = ui.presented(&format!("tab-{}", tab.raw())).unwrap().0;
    ui.secondary_down(x + w / 2., y + h / 2.);
    ui.secondary_up(x + w / 2., y + h / 2.);
    ui.frame(0.1);
    assert_eq!(ui.state.context_menu().unwrap().0, Some(tab));
}

#[test]
fn hibernate_menu_key_reaches_the_focused_editor() {
    for (key, field) in [('l', "omnibox-input"), ('f', crate::ui::HISTORY_SEARCH)] {
        let mut state = AppState::new(Some("elaris://history"));
        let tab = state.browser.open_tab("two.example").unwrap();
        let (engine, _fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        let mut ui = sidebar_window(state);
        ui.set_on_key_capture(Some(crate::shortcuts::capture));
        ui.on_key = Some(crate::shortcuts::on_key);
        right_click_tab(&mut ui, tab);
        ui.key(KeyEvent {
            key: Key::Command(key),
            mods: command(),
        });
        settle(&mut ui);
        assert!(ui.state.context_menu().is_none());
        if key == 'f' {
            // A pointer menu can also open while the History search field has focus.
            right_click_tab(&mut ui, tab);
        }
        ui.update(|_, tx| assert_eq!(tx.focused(), Some(field)));
        ui.key(KeyEvent {
            key: Key::Text("z".into()),
            mods: Mods::default(),
        });
        ui.frame(0.1);
        let input = if key == 'l' {
            &ui.state.omnibox.input
        } else {
            &ui.state.history_page.input
        };
        assert_eq!(input.text, "z");
        assert!(ui.state.closing_tabs.is_empty());
    }
}

#[test]
fn hibernate_menu_key_targets_the_right_clicked_tab_or_its_selection() {
    use elaris_ui::Key;
    let (mut state, tabs) = six_tabs();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut ui = sidebar_window(state);
    ui.set_on_key_capture(Some(crate::shortcuts::capture));
    ui.on_key = Some(crate::shortcuts::on_key);
    for &id in &tabs[1..4] {
        ui.state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }
    let z = KeyEvent {
        key: Key::Text("z".into()),
        mods: Mods::default(),
    };

    click_tab(&mut ui, tabs[1], command());
    click_tab(&mut ui, tabs[2], command());
    click_tab(&mut ui, tabs[0], command());
    assert_eq!(selected(&ui.state), tabs[1..3]);
    right_click_tab(&mut ui, tabs[3]);
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    ui.frame(0.1);
    assert!(ui.state.context_menu().is_none());
    ui.key(z.clone());
    ui.frame(0.1);
    assert!(ui.state.closing_tabs.is_empty());

    right_click_tab(&mut ui, tabs[3]);
    ui.key(z.clone());
    ui.frame(0.1);
    assert!(ui.state.context_menu().is_none());
    answer_hibernate(&mut ui.state, &fake, tabs[3], true);
    assert_eq!(selected(&ui.state), tabs[1..3]);
    right_click_tab(&mut ui, tabs[1]);
    assert!(
        ui.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Hibernate Selected Tabs"))
    );
    ui.key(z);
    ui.frame(0.1);
    assert!(ui.state.context_menu().is_none());
    assert_eq!(ui.state.browser.active_tab().map(Tab::id), Some(tabs[0]));
    for &id in &tabs[1..3] {
        answer_hibernate(&mut ui.state, &fake, id, true);
    }
    let requested: Vec<_> = ui
        .state
        .browser
        .space_tabs()
        .filter(|t| t.engine.sleep_requested)
        .map(Tab::id)
        .collect();
    assert_eq!(requested, tabs[1..4]);
}

#[test]
fn hibernate_shortcut_waits_for_every_page_before_moving_to_an_unselected_tab() {
    let (mut state, tabs) = six_tabs();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    for &id in &tabs[..2] {
        state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }
    state.tab_selection = tabs[..5].to_vec();
    state.browser.tab_mut(tabs[4]).unwrap().asleep = true;

    for approved in [false, true] {
        let shortcut = KeyEvent {
            key: Key::Command('s'),
            mods: Mods {
                alt: true,
                ..command()
            },
        };
        assert!(crate::shortcuts::on_key(
            &mut state,
            &shortcut,
            &mut Tx::default()
        ));
        answer_hibernate(&mut state, &fake, tabs[0], true);
        assert!(state.browser.tab(tabs[1]).unwrap().awaiting_close);
        assert!(
            state
                .browser
                .tabs()
                .iter()
                .all(|t| !t.engine.sleep_requested)
        );
        answer_hibernate(&mut state, &fake, tabs[1], approved);
        assert_eq!(
            state.browser.active_tab().map(Tab::id),
            Some(if approved { tabs[5] } else { tabs[0] })
        );
        for &id in &tabs {
            assert_eq!(
                state.browser.tab(id).unwrap().engine.sleep_requested,
                approved && tabs[..4].contains(&id)
            );
        }
    }
}

#[test]
fn hibernate_shortcut_ignores_an_unselected_tabs_menu() {
    let (mut state, tabs) = six_tabs();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.tab_selection = tabs[1..3].to_vec();
    let mut ui = sidebar_window(state);
    ui.set_on_key_capture(Some(crate::shortcuts::capture));
    ui.on_key = Some(crate::shortcuts::on_key);
    for &id in &tabs[1..4] {
        ui.state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }
    right_click_tab(&mut ui, tabs[3]);
    ui.key(KeyEvent {
        key: Key::Command('s'),
        mods: Mods {
            alt: true,
            ..command()
        },
    });
    ui.frame(0.1);
    for &id in &tabs[1..3] {
        answer_hibernate(&mut ui.state, &fake, id, true);
    }
    assert!(ui.state.closing_tabs.is_empty());
    assert!(ui.state.context_menu().is_none());
}

#[test]
fn hibernate_menu_key_reaches_a_focused_web_form() {
    use crate::engine::{Command, TabUpdate, ViewCommand};

    let (mut ui, fake) = super::page_undo::window();
    ui.set_on_key_capture(Some(crate::shortcuts::capture));
    let id = ui.state.browser.input_page().unwrap();
    ui.state
        .browser
        .tab_mut(id)
        .unwrap()
        .update(TabUpdate::ImeCaret(Some([1, 1, 1, 1])));
    right_click_tab(&mut ui, id);
    ui.key(KeyEvent {
        key: Key::Text("z".into()),
        mods: Mods::default(),
    });
    ui.frame(0.1);
    assert!(fake.commands.try_iter().any(|command| matches!(command,
        Command::View(tab, ViewCommand::Key(key)) if tab == id && key.pressed
    )));
    assert!(ui.state.closing_tabs.is_empty());
}

#[test]
fn escape_dismisses_the_tab_menu_while_a_web_page_has_focus() {
    let (mut ui, _fake) = super::page_undo::window();
    ui.set_on_key_capture(Some(crate::shortcuts::capture));
    let id = ui.state.browser.input_page().unwrap();
    right_click_tab(&mut ui, id);
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    ui.frame(0.1);
    assert!(ui.state.context_menu().is_none());
}

#[test]
fn switching_spaces_retires_the_previous_tab_menu_and_its_targets() {
    let (mut state, tabs) = six_tabs();
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.tab_selection = tabs[..2].to_vec();
    let mut ui = sidebar_window(state);
    right_click_tab(&mut ui, tabs[0]);
    ui.update(|state, tx| state.switch_space(work, tx));
    settle(&mut ui);
    assert!(ui.state.context_menu().is_none());
    assert!(ui.state.hibernate_targets(Some(tabs[0])).is_empty());
}

fn native_tab_menu(ui: &mut elaris_ui::Runtime<AppState>, tab: TabId) {
    use crate::ui::components::menu::{present_native, with_native};
    with_native(|| {
        right_click_tab(ui, tab);
        ui.poll = Some(|state, _, tx| {
            present_native(state, tx, true);
            false
        });
        ui.frame(0.1);
    });
}

fn hidden_binding(ui: &elaris_ui::Runtime<AppState>, key: char, mods: Mods) -> Option<&str> {
    use elaris_ui::PopupEntry;
    ui.popup_menu()
        .unwrap()
        .entries()
        .iter()
        .find_map(|entry| match entry {
            PopupEntry::Item(item) if item.hidden_key() == Some((key, mods)) => Some(item.id()),
            _ => None,
        })
}

#[test]
fn native_hibernate_keys_target_the_selection_and_the_menu_tab_separately() {
    use elaris_core::keybindings::Chord;
    let option = Mods {
        alt: true,
        ..command()
    };
    for (key, mods) in [
        ('s', option),
        ('j', option),
        ('ü', command()),
        ('z', Mods::default()),
    ] {
        let (mut state, tabs) = six_tabs();
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        state.settings.keybindings.insert(
            "hibernate_tab".into(),
            vec![
                Chord::new('s', false, true),
                Chord::new('j', false, true),
                Chord::new('ü', false, false),
            ],
        );
        state.claim_keybindings();
        state.tab_selection = tabs[1..3].to_vec();
        for &id in &tabs[1..4] {
            state.browser.tab_mut(id).unwrap().engine.pending_load = None;
        }
        let mut ui = sidebar_window(state);
        native_tab_menu(&mut ui, tabs[3]);
        let id = hidden_binding(&ui, key, mods)
            .unwrap_or_else(|| panic!("missing native binding for {key}"))
            .to_owned();
        ui.resolve_popup(Some(&id)).unwrap();
        for &tab in if mods.cmd { &tabs[1..3] } else { &tabs[3..4] } {
            answer_hibernate(&mut ui.state, &fake, tab, true);
        }
        assert!(ui.state.closing_tabs.is_empty());
    }
}

#[test]
fn native_hibernate_menu_letter_leaves_focused_forms_alone() {
    use crate::ui::components::menu::native_row;
    let (mut ui, _fake) = super::page_undo::window();
    let id = ui.state.browser.input_page().unwrap();
    ui.state
        .browser
        .tab_mut(id)
        .unwrap()
        .update(crate::engine::TabUpdate::ImeCaret(Some([1, 1, 1, 1])));
    native_tab_menu(&mut ui, id);
    let menu = ui.popup_menu().unwrap();
    let row = menu.find(native_row(menu, "Hibernate").unwrap()).unwrap();
    assert_eq!(
        row.key_equivalent_shortcut(),
        Some(&"mod+alt+s".parse().unwrap())
    );
    assert!(hidden_binding(&ui, 'z', Mods::default()).is_none());
}

#[test]
fn native_hibernate_menu_letter_leaves_history_search_alone() {
    let mut state = AppState::new(Some("elaris://history"));
    let tab = state.browser.open_tab("two.example").unwrap();
    let mut ui = sidebar_window(state);
    ui.update(|_, tx| tx.focus(crate::ui::HISTORY_SEARCH, false));
    settle(&mut ui);
    ui.update(|_, tx| assert_eq!(tx.focused(), Some(crate::ui::HISTORY_SEARCH)));
    native_tab_menu(&mut ui, tab);
    assert!(hidden_binding(&ui, 'z', Mods::default()).is_none());
}
