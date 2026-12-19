// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Update};
use elaris_core::processes::Process;

fn process(id: u64, kind: &str, site: &str) -> Process {
    Process {
        id,
        pid: 100 + id as i64,
        kind: kind.into(),
        private: false,
        title: None,
        site: site.into(),
        owner: None,
        cpu: 0.5,
        memory: 1024 * 1024,
        spare: false,
        tabs: Vec::new(),
        frames: Vec::new(),
        contexts: Vec::new(),
    }
}

#[test]
fn task_manager_lists_engine_processes_and_ends_the_selected_one() {
    let mut state = AppState::new(Some("elaris://processes"));
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    let asked = |fake: &crate::engine::FakeEngine| {
        fake.commands
            .try_iter()
            .filter(|command| *command == Command::Processes(tab))
            .count()
    };
    assert_eq!(asked(&fake), 1);
    // The engine has not answered, so the page does not ask again.
    runtime.frame(0.016);
    assert_eq!(asked(&fake), 0);

    let mut private_content = process(3, "WebContent", "private.example");
    private_content.private = true;
    fake.updates
        .send(Update::Processes(
            tab,
            Ok(vec![
                process(1, "Browser", ""),
                process(2, "WebContent", "example.com"),
                private_content,
            ]),
        ))
        .unwrap();
    runtime.frame(0.032);
    let overview = runtime.state.task_manager.overview.as_ref().unwrap();
    assert_eq!(overview.browser.len(), 1);
    assert_eq!(overview.sites.len(), 1);
    assert_eq!(overview.sites[0].name, "example.com");
    assert!(overview.process(3).is_none());

    // The browser's own process cannot be ended.
    runtime.update(|state, _| {
        state.select_process(1);
        state.end_selected_process();
    });
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::EndProcess(..)))
    );
    runtime.update(|state, _| {
        state.select_process(2);
        state.end_selected_process();
    });
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::EndProcess(tab, 2, 102))
    );
    assert_eq!(runtime.state.task_manager.selected, None);
}

#[test]
fn task_manager_reports_a_missing_engine() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(Some("elaris://processes")),
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    assert!(runtime.state.task_manager.load_error.is_some());
}

#[test]
fn task_manager_lists_tabs_with_their_usage_and_sleeps_one() {
    let mut state = AppState::new(Some("elaris://processes"));
    let manager = state.browser.active_tab().unwrap().id();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let page = state.browser.open_tab("https://example.com/").unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    let mut content = process(2, "WebContent", "example.com");
    content.tabs.push(elaris_core::processes::ProcessTab {
        view: page.raw(),
        title: "Example".into(),
    });
    fake.updates
        .send(Update::Processes(manager, Ok(vec![content])))
        .unwrap();
    runtime.frame(0.016);
    runtime.frame(0.032);
    let row = format!("task-manager-tab:{}", page.raw());
    assert!(runtime.presented(&row).is_some(), "the tab is listed");
    fake.commands.try_iter().count();

    runtime.update(|state, _| state.sleep_now(page));
    // The page may ask to stay first, as closing it would.
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::PreflightClose(page))
    );
    fake.updates
        .send(Update::CloseDecision(page, true))
        .unwrap();
    runtime.frame(0.040);
    assert!(fake.commands.try_iter().any(|command| command
        == Command::View(
            page,
            crate::engine::ViewCommand::Sleep {
                memory_pressure: true,
                force: true
            }
        )));

    // A sleeping tab stays listed, without figures.
    runtime.update(|state, _| state.browser.tab_mut(page).unwrap().asleep = true);
    runtime.frame(0.048);
    assert!(
        runtime.presented(&row).is_some(),
        "a sleeping tab is listed"
    );
}
