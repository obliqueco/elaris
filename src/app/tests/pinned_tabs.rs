// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Engine, FakeEngine, TabUpdate, Update};
use crate::shortcuts::{Shortcut, dispatch};
use crate::tab::{TabId, TabSection};
use elaris_core::settings::{PinnedClose, TabLayout};

const HOME: &str = "https://home.example/";
const DEEP: &str = "https://home.example/deep/page";

/// A window showing a pinned tab that has wandered off its pinned page, beside a regular tab.
fn window(engine: bool) -> (AppState, Option<FakeEngine>, TabId, TabId) {
    let mut state = AppState::new(Some(HOME));
    let fake = engine.then(|| {
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        fake
    });
    let pinned = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(pinned, TabSection::Pinned, 0)
        .unwrap();
    let regular = state.browser.open_tab("https://other.example/").unwrap();
    let tab = state.browser.tab_mut(pinned).unwrap();
    tab.update(TabUpdate::Navigation(DEEP.into()));
    tab.update(TabUpdate::History {
        back: true,
        forward: false,
    });
    state.activate(pinned);
    if let Some(fake) = &fake {
        fake.commands.try_iter().count();
    }
    (state, fake, pinned, regular)
}

/// Lets the page unload, as Ladybird's beforeunload check answers.
pub(super) fn approve_close(state: &mut AppState, fake: &FakeEngine, tab: TabId) {
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::PreflightClose(tab))
    );
    fake.updates.send(Update::CloseDecision(tab, true)).unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
}

fn lone_pin(section: TabSection) -> (AppState, TabId) {
    let mut state = AppState::new(Some(HOME));
    let pin = state.browser.active_tab().unwrap().id();
    state.browser.move_tab_to(pin, section, 0).unwrap();
    (state, pin)
}

#[test]
fn closing_a_new_tab_leaves_restored_pins_and_favourites_unopened() {
    for section in [TabSection::Pinned, TabSection::Favourite] {
        let (previous, _) = lone_pin(section);
        let mut state = AppState::new(None);
        state.restore_persistent_tabs(&previous.session_snapshot());
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let pin = state.browser.tabs()[0].id();
        assert!(state.browser.tab(pin).unwrap().engine.deferred_load);

        let new = state.open_tab_in_front("elaris://newtab").unwrap();
        state.close(new);
        assert_eq!(state.browser.active_tab().map(Tab::id), None, "{section:?}");
        assert!(!state.browser.tab(pin).unwrap().engine.opened);
        assert!(
            !fake
                .commands
                .try_iter()
                .any(|cmd| matches!(cmd, Command::Open(..)))
        );

        state.activate(pin);
        assert!(state.browser.tab(pin).unwrap().engine.opened);
        let new = state.open_tab_in_front("elaris://newtab").unwrap();
        state.close(new);
        assert_eq!(state.browser.active_tab().map(Tab::id), Some(pin));
    }
}

fn close_folder_beside_unopened_pin(layout: TabLayout) -> (AppState, TabId) {
    let mut state = AppState::new(Some("https://example.org/"));
    state.settings.tab_layout = layout;
    let active = state.browser.active_tab().unwrap().id();
    let folder = state.browser.create_folder(&[active], "Work").unwrap();
    let saved = state
        .browser
        .restore_tab_in_section(HOME, "Saved", true, TabSection::Pinned)
        .unwrap();
    state.close_folder(folder, &mut Tx::default());
    assert!(state.browser.tab(active).is_none());
    (state, saved)
}

#[test]
fn horizontal_folder_undo_returns_from_an_untouched_start_tab_only() {
    for navigate in [false, true] {
        let (mut state, saved) = close_folder_beside_unopened_pin(TabLayout::Horizontal);
        assert_eq!(active_url(&state), "elaris://newtab");
        let start = state.browser.active_tab().unwrap().id();
        if navigate {
            state
                .browser
                .navigate(start, "https://later.example/")
                .unwrap();
        }
        let undo = state.toasts.shown.last().unwrap().id;
        crate::toast::Toasts::run_action(&mut state, undo, &mut Tx::default());
        if navigate {
            assert_eq!(active_url(&state), "https://later.example/");
        } else {
            assert_eq!(active_url(&state), "https://example.org/");
        }
        assert!(state.browser.tab(saved).unwrap().engine.deferred_load);
    }
}

#[test]
fn a_reset_waits_for_the_page_to_agree_to_unload() {
    let (mut state, fake, pinned, _) = window(true);
    let fake = fake.unwrap();
    state.browser.tab_mut(pinned).unwrap().engine.pending_load = None;
    let decide = |state: &mut AppState, approved| {
        state.reset_pinned(pinned);
        assert!(
            fake.commands
                .try_iter()
                .any(|command| command == Command::PreflightClose(pinned))
        );
        assert_eq!(state.browser.tab(pinned).unwrap().url, DEEP);
        fake.updates
            .send(Update::CloseDecision(pinned, approved))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut Tx::default());
        state.browser.tab(pinned).unwrap().url.clone()
    };
    assert_eq!(decide(&mut state, false), DEEP);
    assert_eq!(decide(&mut state, true), HOME);
}

#[test]
fn pinned_tabs_restore_on_their_pinned_page_when_asked() {
    let saved = |state: &AppState| {
        let session = state.session_snapshot();
        assert_eq!(session.pinned, [0]);
        session
    };
    let (state, _, _, _) = window(false);
    let session = saved(&state);
    assert_eq!(session.tabs[0].url, DEEP);
    assert_eq!(session.tabs[0].pinned_page.as_ref().unwrap().url, HOME);

    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    let tab = &restored.browser.tabs()[0];
    assert_eq!(
        (tab.section(), tab.url.as_str()),
        (TabSection::Pinned, DEEP)
    );
    assert!(tab.left_pinned_page());

    let mut restored = AppState::new(None);
    restored.settings.pinned_restore_home = true;
    restored.restore_session(&session);
    let tab = &restored.browser.tabs()[0];
    assert_eq!(tab.url, HOME);
    assert_eq!(tab.pinned_page().unwrap().url, HOME);
}

#[test]
fn changing_the_close_setting_takes_the_close_prompt_away() {
    let (mut state, _, _, _) = window(false);
    let mut tx = Tx::default();
    dispatch(&mut state, Shortcut::Close, &mut tx);
    assert_eq!(state.toasts.shown.len(), 1);
    state.set_pinned_close(PinnedClose::Close);
    assert!(state.toasts.shown.is_empty());
    assert!(state.close_prompt.is_none());
}

#[test]
fn a_blank_pinned_tab_survives_a_restart() {
    let (mut state, _, pinned, _) = window(false);
    state.browser.tab_mut(pinned).unwrap().url = "about:blank".to_owned();
    let session = state.session_snapshot();
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.browser.tabs()[0].section(), TabSection::Pinned);
}

#[test]
fn the_close_shortcut_asks_again_once_the_prompt_leaves() {
    let (mut state, _, pinned, _) = window(false);
    state.settings.pinned_close = PinnedClose::Close;
    let mut tx = Tx::default();
    dispatch(&mut state, Shortcut::Close, &mut tx);
    state.toasts.settle(f64::INFINITY);
    dispatch(&mut state, Shortcut::Close, &mut tx);
    assert!(state.browser.tab(pinned).is_some());
    assert_eq!(state.toasts.shown.len(), 1);
}

/// A window with two loaded regular tabs, the first asking whether its page may close.
fn one_tab_checking() -> (AppState, FakeEngine, TabId, TabId) {
    let (mut state, fake, _, asking) = window(true);
    let fake = fake.unwrap();
    let other = state.browser.open_tab("https://third.example/").unwrap();
    for tab in [asking, other] {
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    }
    state.close_now(asking);
    (state, fake, asking, other)
}

#[test]
fn close_others_finishes_in_the_original_space_without_switching_back() {
    let (mut state, fake, pinned, regular) = window(true);
    state.browser.tab_mut(regular).unwrap().engine.pending_load = None;
    let work = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.close_others(pinned);
    state.switch_space(work, &mut Tx::default());
    let current = state.browser.open_tab("work.example").unwrap();
    state.activate(current);
    approve_close(&mut state, &fake.unwrap(), regular);
    assert!(state.browser.tab(regular).is_none());
    assert!(state.browser.tab(pinned).is_some());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(current));
    assert_eq!(state.browser.active_space(), work);
}

/// The page in `tab` answers its unload check with a "Leave site?" prompt.
pub(super) fn show_leave_prompt(state: &mut AppState, fake: &FakeEngine, tab: TabId) {
    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::PageDialog(Some(elaris::engine_api::PageDialog {
                request_id: 1,
                kind: elaris::engine_api::PageDialogKind::BeforeUnload,
                message: String::new(),
                default_text: String::new(),
            })),
        ))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
}

#[test]
fn a_window_close_held_up_by_a_prompt_shows_that_prompt() {
    let (mut state, fake, asking, other) = one_tab_checking();
    show_leave_prompt(&mut state, &fake, asking);
    state.activate(other);

    assert!(!state.close_requested(&mut Tx::default()));
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(asking));
}

#[test]
fn a_window_close_held_up_by_a_prompt_closes_peek_to_show_it() {
    let (mut state, fake, asking, _) = one_tab_checking();
    show_leave_prompt(&mut state, &fake, asking);
    fake.updates
        .send(Update::Peek(asking, "https://target.example/".into(), 9))
        .unwrap();
    state.browser.poll();
    assert!(state.browser.peek.is_some());

    assert!(!state.close_requested(&mut Tx::default()));
    assert!(state.browser.peek.is_none());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(asking));
}

#[test]
fn a_leave_prompt_dims_only_its_page_and_comes_back_with_its_tab() {
    use elaris_ui::{ElementInfo, Env, Runtime};

    fn find(runtime: &Runtime<AppState>, key: &str) -> Option<ElementInfo> {
        runtime
            .elements()
            .into_iter()
            .find(|element| !element.exiting && element.key.as_deref() == Some(key))
    }
    fn click_row(runtime: &mut Runtime<AppState>, tab: TabId) {
        let [x, y, _, h] = find(runtime, &format!("tab-{}", tab.raw())).unwrap().rect;
        let (x, y) = (x + 24.0, y + h / 2.0);
        runtime.pointer_move(x, y);
        runtime.pointer_down(x, y);
        runtime.frame(0.0);
        runtime.pointer_up(x, y);
        for step in 1..30 {
            runtime.frame(f64::from(step) / 60.0);
        }
    }

    let (mut state, fake, asking, other) = one_tab_checking();
    show_leave_prompt(&mut state, &fake, asking);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(asking));
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.frame(0.016);
    let prompt = format!("page-dialog-{}", asking.raw());
    let scrim = find(&runtime, &format!("{prompt}-scrim")).expect("the prompt shows");
    let page = find(&runtime, &format!("web-pane-{}", asking.raw())).unwrap();
    assert_eq!(scrim.rect, page.rect, "the dimming covers the page only");

    click_row(&mut runtime, other);
    assert_eq!(runtime.state.browser.active_tab().map(Tab::id), Some(other));
    assert!(find(&runtime, &format!("{prompt}-dialog")).is_none());

    click_row(&mut runtime, asking);
    assert_eq!(
        runtime.state.browser.active_tab().map(Tab::id),
        Some(asking)
    );
    assert!(find(&runtime, &format!("{prompt}-dialog")).is_some());
}

/// A close or a Space's profile change whose page shows its leave prompt, read for longer than a
/// page may take to answer, then answered with the button `label`.
fn answered_leave_prompt(
    profile: bool,
    label: &str,
) -> (elaris_ui::Runtime<AppState>, FakeEngine, TabId) {
    let mut state = AppState::new(Some("https://form.example/"));
    let asking = state.browser.active_tab().unwrap().id();
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    state
        .browser
        .open_tab_as("https://other.example/", work)
        .unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(asking).unwrap().engine.pending_load = None;
    if profile {
        state.open_space_editor(Some(state.browser.active_space()), &mut Tx::default());
        state.pick_space_profile(Some(work));
        state.save_space_editor(&mut Tx::default());
        state.answer_space_reload(true, &mut Tx::default());
    } else {
        state.close_now(asking);
    }
    show_leave_prompt(&mut state, &fake, asking);
    state.closing_tabs[0].asked -= std::time::Duration::from_secs(10);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    super::settle(&mut runtime);
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| {
            element.role == "button" && element.label.as_deref() == Some(label) && !element.exiting
        })
        .unwrap()
        .rect;
    runtime.pointer_move(x + w / 2.0, y + h / 2.0);
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.0);
    let tab = runtime.state.browser.tab(asking).unwrap();
    assert!(tab.page_dialog.is_none(), "{label} answers the prompt");
    poll_close(&mut runtime.state);
    assert_eq!(
        runtime.state.closing_tabs.len(),
        1,
        "the page gets time to act on {label}"
    );
    assert!(runtime.state.browser.tab(asking).is_some());
    (runtime, fake, asking)
}

fn poll_close(state: &mut AppState) {
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
}

#[test]
fn a_leave_prompt_read_for_long_still_does_what_was_answered() {
    for profile in [false, true] {
        for leave in [false, true] {
            let label = if leave { "Leave" } else { "Stay" };
            let (mut runtime, fake, asking) = answered_leave_prompt(profile, label);
            fake.updates
                .send(Update::CloseDecision(asking, leave))
                .unwrap();
            let state = &mut runtime.state;
            poll_close(state);
            assert!(state.closing_tabs.is_empty());
            assert_eq!(state.browser.tab(asking).is_none(), leave);
            assert_eq!(
                state.browser.active_profile() != elaris_core::context::ProfileId::DEFAULT,
                profile && leave
            );
        }
    }
}

#[test]
fn a_page_silent_after_its_leave_prompt_times_out_without_overruling_stay() {
    for (profile, label, closes) in [
        (false, "Leave", true),
        (false, "Stay", false),
        (true, "Leave", false),
    ] {
        let (mut runtime, _fake, asking) = answered_leave_prompt(profile, label);
        let state = &mut runtime.state;
        state.closing_tabs[0].asked -= std::time::Duration::from_secs(10);
        poll_close(state);
        assert!(state.closing_tabs.is_empty());
        assert_eq!(state.browser.tab(asking).is_none(), closes);
        if let Some(tab) = state.browser.tab(asking) {
            assert!(!tab.awaiting_close);
        }
    }
}

/// Pins `tab` from its menu in the sidebar.
fn pin_from_menu(window: &mut elaris_ui::Runtime<AppState>, tab: TabId) {
    window.update(|state, _| {
        state.open_context_menu(Some(tab), elaris_ui::PointerPress { x: 120.0, y: 160.0 });
    });
    window.frame(0.016);
    window.frame(0.5);
    let [x, y, w, h] = window
        .elements()
        .into_iter()
        .find(|element| !element.exiting && element.label.as_deref() == Some("Pin Tab"))
        .expect("the menu pins the tab")
        .rect;
    window.pointer_move(x + w / 2.0, y + h / 2.0);
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    window.frame(0.016);
    window.frame(1.0);
}

#[test]
fn inactive_web_and_internal_tabs_pinned_from_the_menu_return_after_a_restart() {
    let mut state = AppState::new(Some(HOME));
    let web = state.browser.open_tab("https://other.example/").unwrap();
    let extensions = state.browser.open_tab("elaris://extensions").unwrap();
    let settings = state.browser.open_tab("elaris://settings").unwrap();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    window.frame(0.0);
    for tab in [web, extensions, settings] {
        assert_ne!(window.state.browser.active_tab().unwrap().id(), tab);
        pin_from_menu(&mut window, tab);
    }

    let mut restored = AppState::new(None);
    restored.restore_session(&window.state.session_snapshot());
    let pinned: Vec<_> = restored
        .browser
        .section_tabs(TabSection::Pinned)
        .map(|tab| (tab.url.as_str(), tab.pinned_page().unwrap().url.as_str()))
        .collect();
    assert_eq!(
        pinned,
        [
            "https://other.example/",
            "elaris://extensions",
            "elaris://settings"
        ]
        .map(|url| (url, url))
    );
}
