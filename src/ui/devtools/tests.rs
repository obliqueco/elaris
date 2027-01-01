// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command as Request, Engine, Update, ViewCommand};
use elaris::engine_api::devtools::Event;
use elaris_ui::{Env, Runtime};

mod responsive;

fn tools(state: &mut AppState, id: TabId) -> &mut State {
    state.browser.devtools_mut(id).expect("mounted inspector")
}

#[test]
fn background_traffic_is_recorded_without_invalidating_the_window() {
    use elaris::engine_api::devtools::Message;

    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).receive(9, Event::Reset);
    state.browser.poll();
    let send = |event| {
        fake.updates
            .send(Update::DevTools(id, 9, Box::new(event)))
            .unwrap()
    };
    let mut redraws = 0;
    for i in 0..100 {
        send(Event::Console(Message::default()));
        send(serde_json::from_str(&format!(
            r#"{{"kind":"network","phase":"start","id":{i},"url":"/","method":"GET","initiator":"fetch","headers":[]}}"#
        )).unwrap());
        redraws += usize::from(state.browser.poll().changed);
    }
    assert_eq!(tools(&mut state, id).log.len(), 100);
    assert_eq!(tools(&mut state, id).network.entries.len(), 100);
    assert_eq!(redraws, 0);
    switch(&mut state, id, 1);
    send(Event::Console(Message::default()));
    assert!(state.browser.poll().changed);
    let other = state.browser.open_tab("example.org").unwrap();
    state.browser.activate_tab(other);
    state.browser.poll();
    send(Event::Console(Message::default()));
    assert!(!state.browser.poll().changed);
    assert_eq!(tools(&mut state, id).log.len(), 102);
}

#[test]
fn switching_tabs_pauses_dom_work_and_ignores_late_snapshots() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).receive(9, Event::Reset);
    state.browser.poll();
    let subscriptions = || {
        fake.commands
            .try_iter()
            .filter_map(|cmd| match cmd {
                Request::View(tab, ViewCommand::DevTools(9, Command::Elements { visible }))
                    if tab == id =>
                {
                    Some(visible)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let other = state.browser.open_tab("example.org").unwrap();
    state.browser.activate_tab(other);
    state.browser.poll();
    state.browser.poll();
    assert_eq!(subscriptions(), [false]);
    fake.updates
        .send(Update::DevTools(id, 9, Box::new(tree())))
        .unwrap();
    assert!(!state.browser.poll().changed);
    assert!(inspector(&state, id).tree.visible.is_empty());
    state.browser.activate_tab(id);
    state.browser.poll();
    state.browser.poll();
    assert_eq!(subscriptions(), [true]);
    fake.updates
        .send(Update::DevTools(id, 9, Box::new(tree())))
        .unwrap();
    assert!(state.browser.poll().changed);
    assert_eq!(inspector(&state, id).selected, 5);
    state.browser.suspend_window();
    assert_eq!(subscriptions(), [false]);
    state.browser.resume_window();
    state.browser.poll();
    assert_eq!(subscriptions(), [true]);
}

#[test]
fn stale_inspections_hidden_details_and_duplicate_hover_do_not_rebuild() {
    let mut t = State::open();
    t.receive(9, Event::Reset);
    t.receive(9, tree());
    let computed = Event::Computed {
        node: 5,
        value: serde_json::json!({"color": "blue"}),
    };
    assert!(!t.affects_view(9, &computed));
    t.detail = 1;
    assert!(t.affects_view(9, &computed));
    assert!(!t.affects_view(8, &computed));
    t.select(6);
    assert!(!t.affects_view(9, &computed));
    let hover = || Event::Hover {
        node: 6,
        value: Default::default(),
    };
    assert!(t.affects_view(9, &hover()));
    t.receive(9, hover());
    assert!(!t.affects_view(9, &hover()));
}

#[test]
fn computed_styles_only_mount_visible_properties_and_can_filter_to_the_last_row() {
    let mut state = AppState::new(Some("example.com"));
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    let t = tools(&mut state, id);
    t.receive(9, Event::Reset);
    t.receive(9, tree());
    t.detail = 1;
    let values = (0..1000)
        .map(|i| (format!("--prop-{i:03}"), serde_json::json!(i)))
        .collect();
    t.receive(
        9,
        Event::Computed {
            node: 5,
            value: serde_json::Value::Object(values),
        },
    );
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    assert!(ui.presented("property-0").is_some());
    assert!(ui.presented("property-999").is_none());
    ui.update(|s, _| tools(s, id).filter.replace_text("PROP-999"));
    ui.frame(0.016);
    assert!(ui.presented("property-999").is_some());
    assert!(ui.presented("property-0").is_none());
}

#[test]
fn overflow_opens_network_and_keeps_the_selection_when_resized() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).width = 304.0;
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    click(&mut ui, "devtools-more");
    for _ in 0..5 {
        ui.frame(0.016);
    }
    click(&mut ui, "devtools-panels-item3");
    for (width, strip, menu) in [
        (304., 182., true),
        (420., 258., true),
        (500., 304., false),
        (304., 182., true),
    ] {
        ui.update(|s, _| tools(s, id).width = width);
        for _ in 0..5 {
            ui.frame(0.016);
        }
        assert!(tools(&mut ui.state, id).panel == Panel::Network);
        assert!(ui.presented("network-record").is_some());
        let [x, _, w, _] = ui.presented("devtools-tabs").unwrap().0;
        assert_eq!(w, strip);
        assert_eq!(ui.presented("devtools-more").is_some(), menu);
        let center = |key: &str| {
            let [x, _, width, _] = ui.presented(key).unwrap().0;
            x + width / 2.0
        };
        assert!(
            (x + w / 2.0 - (center("devtools-pick") + center("devtools-close")) / 2.0).abs() < 1.
        );
    }
}

#[test]
fn both_docks_can_close_beside_a_split_at_minimum_window_width() {
    use crate::ui::theme::{SIDEBAR_MAX_WIDTH, WINDOW_MIN_SIZE};

    for key in ["devtools-close", "extension-sidebar-close"] {
        let mut state = AppState::new(Some("example.com"));
        state.sidebar.width = SIDEBAR_MAX_WIDTH;
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let id = state.browser.open_tab("example.org").unwrap();
        state.place_split_tab(id, 1);
        state.browser.toggle_devtools(id, false);
        fake.updates
            .send(Update::ExtensionSidebarOpen(id, 1, "Notes".into()))
            .unwrap();
        state.browser.poll();
        let mut ui = Runtime::new(state, crate::ui::view, WINDOW_MIN_SIZE, Env::default());
        ui.set_system_reduced_motion(true);
        ui.frame(0.0);
        assert_eq!(ui.presented("devtools").unwrap().0[2], 122.0);
        assert!(ui.presented("devtools-more").is_some());
        click(&mut ui, key);
        let browser = &mut ui.state.browser;
        let closed_tools = key == "devtools-close";
        assert_eq!(browser.devtools_mut(id).is_none(), closed_tools);
        assert_eq!(browser.shown_sidebar().is_some(), closed_tools);
    }
}

#[test]
fn only_elements_subscribes_to_dom_changes() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).receive(9, Event::Reset);
    for panel in [1, 2, 3] {
        switch(&mut state, id, panel);
        assert_eq!(tools(&mut state, id).receive(9, tree()), None);
    }
    switch(&mut state, id, 0);
    let subscriptions: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|request| match request {
            Request::View(tab, ViewCommand::DevTools(9, Command::Elements { visible }))
                if tab == id =>
            {
                Some(visible)
            }
            _ => None,
        })
        .collect();
    assert_eq!(subscriptions, [false, true]);
}

#[test]
fn network_keeps_request_names_visible_when_the_dock_narrows() {
    let mut state = AppState::new(Some("example.com"));
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    let t = tools(&mut state, id);
    t.receive(1, Event::Reset);
    let request = r#"{"kind":"network","phase":"start","id":1,"url":"/main.js","method":"GET","initiator":"fetch","headers":[]}"#;
    t.receive(1, serde_json::from_str(request).unwrap());
    let view = |s: &AppState, cx: &mut Cx<AppState>| {
        let id = s.browser.active_tab().unwrap().id();
        let theme = crate::ui::theme::for_window(s, false);
        col().w_full().h_full().child(network::view(
            id,
            inspector(s, id),
            &theme,
            cx.window_size().0,
        ))
    };
    let mut ui = Runtime::new(state, view, (298.0, 400.0), Env::default());
    ui.set_system_reduced_motion(true);
    for width in [298.0, 116.0, 298.0] {
        ui.set_viewport((width, 400.0), 1.0);
        for _ in 0..5 {
            ui.frame(0.016);
        }
        let elements = ui.elements();
        let cell = |value: &str| {
            elements
                .iter()
                .find(|e| !e.exiting && e.text.as_deref() == Some(value))
        };
        for value in ["Name", "main.js"] {
            assert!(cell(value).unwrap().rect[2] >= 90.0, "{value} at {width}");
        }
        for value in ["Method", "GET", "Status", "Pending", "Time", "—"] {
            assert_eq!(cell(value).is_some(), width == 298.0, "{value} at {width}");
        }
    }
}

#[test]
fn network_follows_navigation_filters_and_ignores_cleared_transfers() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    switch(&mut state, id, 3);
    let t = tools(&mut state, id);
    let event = |json| serde_json::from_str(json).unwrap();
    t.receive(1, Event::Reset);
    t.receive(1,event(r#"{"kind":"network","phase":"start","id":3,"url":"https://example.com/page","method":"GET","initiator":"document","headers":[]}"#));
    t.receive(2, Event::Reset);
    t.receive(
        2,
        event(
            r#"{"kind":"network","phase":"headers","id":3,"status":200,"cache":"","headers":[]}"#,
        ),
    );
    t.receive(2,event(r#"{"kind":"network","phase":"start","id":4,"url":"https://example.com/other","method":"POST","initiator":"fetch","headers":[]}"#));
    t.filter.replace_text("page");
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    assert!(ui.presented("request-4").is_none());
    click(&mut ui, "request-3");
    click(&mut ui, "network-detail-1");
    assert!(ui.presented("request-3-details-1").is_some());
    click(&mut ui, "network-record");
    assert!(fake.commands.try_iter().any(|request| matches!(
        request,
        Request::View(
            _,
            ViewCommand::DevTools(2, Command::Record { enabled: false })
        )
    )));
    click(&mut ui, "network-clear");
    let t = tools(&mut ui.state, id);
    t.receive(2,event(r#"{"kind":"network","phase":"finish","id":3,"size":5,"elapsed":7,"dns":0,"connect":0,"wait":3,"download":4,"preview":"hello"}"#));
    assert!(t.network.entries.is_empty() && t.network.selected.is_none() && t.network.paused);
}

#[test]
fn failed_requests_include_http_and_transport_errors_and_respect_the_filter() {
    let mut state = AppState::new(Some("example.com"));
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    switch(&mut state, id, 3);
    let t = tools(&mut state, id);
    t.receive(1, Event::Reset);
    for i in 1..=4 {
        t.receive(1, serde_json::from_str(&format!(
            r#"{{"kind":"network","phase":"start","id":{i},"url":"/api/{i}","method":"GET","initiator":"fetch","headers":[]}}"#
        )).unwrap());
    }
    for event in [
        r#"{"kind":"network","phase":"headers","id":1,"status":200,"cache":"","headers":[]}"#,
        r#"{"kind":"network","phase":"headers","id":2,"status":404,"cache":"","headers":[]}"#,
        r#"{"kind":"network","phase":"finish","id":3,"size":0,"elapsed":7,"dns":0,"connect":0,"wait":3,"download":4,"error":"timeout"}"#,
    ] {
        t.receive(1, serde_json::from_str(event).unwrap());
    }
    t.width = 304.0;
    let mut ui = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    for _ in 0..5 {
        ui.frame(0.016);
    }
    click(&mut ui, "network-failed");
    let found = |ui: &Runtime<AppState>| {
        (1..=4)
            .filter(|i| ui.presented(&format!("request-{i}")).is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&ui), [2, 3]);
    ui.update(|s, _| tools(s, id).filter.replace_text("404"));
    ui.frame(0.016);
    assert_eq!(found(&ui), [2]);
    ui.update(|s, _| tools(s, id).filter.replace_text(""));
    click(&mut ui, "network-failed");
    assert_eq!(found(&ui), [1, 2, 3, 4]);
}

#[test]
fn console_recalls_inputs_not_page_logs_and_restores_the_draft() {
    use elaris_ui::{Key, KeyEvent, Mods};
    let mut state = AppState::new(Some("example.com"));
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    switch(&mut state, id, 1);
    let t = tools(&mut state, id);
    for input in ["document.title", "innerWidth"] {
        t.prompt.replace_text(input);
        t.evaluate().unwrap();
        t.push(Default::default());
    }
    t.prompt.replace_text("draft");
    let mut ui = Runtime::new(state, crate::ui::view, (1024.0, 640.0), Env::new(true, 1.0));
    ui.frame(0.0);
    click(&mut ui, "devtools-prompt");
    for (key, expected) in [
        (Key::Up, "innerWidth"),
        (Key::Up, "document.title"),
        (Key::Down, "innerWidth"),
        (Key::Down, "draft"),
    ] {
        ui.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        ui.frame(0.016);
        assert_eq!(inspector(&ui.state, id).prompt.text, expected);
    }
    let t = tools(&mut ui.state, id);
    t.prompt.replace_text("first\nsecond");
    assert!(!t.recall(true));
    t.clear_log();
    t.prompt.replace_text("");
    assert!(!t.recall(true));
}

fn press(ui: &mut Runtime<AppState>, key: &str) -> (f32, f32) {
    let ([x, y, w, h], _) = ui.presented(key).unwrap_or_else(|| panic!("missing {key}"));
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    (x, y)
}

fn click(ui: &mut Runtime<AppState>, key: &str) {
    let (x, y) = press(ui, key);
    ui.pointer_up(x, y);
    ui.frame(0.016);
}

fn tree() -> Event {
    serde_json::from_str(
        r##"{"kind":"tree","nodes":[
        {"id":1,"name":"#document","type":"document"},
        {"id":2,"parent":1,"name":"HTML","type":"element"},
        {"id":3,"parent":2,"name":"HEAD","type":"element"},
        {"id":4,"parent":3,"name":"META","type":"element"},
        {"id":5,"parent":2,"name":"BODY","type":"element"},
        {"id":6,"parent":5,"name":"MAIN","type":"element","attributes":{"style":"color: blue"}},
        {"id":7,"parent":6,"name":"#text","type":"text","text":"Hello"}
    ]}"##,
    )
    .unwrap()
}

#[test]
fn picking_reveals_hidden_nodes_and_navigation_drops_old_replies() {
    let mut state = State::open();
    state.receive(1, Event::Reset);
    assert_eq!(state.receive(1, tree()), Some(Command::Inspect { node: 5 }));
    assert_eq!(state.tree.visible.len(), 5);
    state.tree.toggle(5);
    assert_eq!(state.tree.visible.len(), 4);
    state.receive(1, Event::Picked { node: 6 });
    assert_eq!(state.tree.visible.len(), 6);
    assert_eq!(state.value.text, "color: blue");
    state.value.replace_text("color: red");
    state.receive(1, tree());
    assert_eq!(state.value.text, "color: red");
    state.receive(2, Event::Reset);
    state.receive(1, tree());
    assert!(state.tree.visible.is_empty());
    assert!(state.value.text.is_empty());
    assert_eq!(state.apply(), None);
}

#[test]
fn mutations_keep_the_caret_and_do_not_overwrite_a_new_style_draft() {
    let mut state = State::open();
    state.receive(1, Event::Reset);
    state.receive(1, tree());
    state.select(6);
    state.value.set_selection(7, 11);
    state.receive(1, tree());
    assert_eq!(state.value.selected(), "blue");
    state.override_style("padding", "12px");
    assert_eq!(state.value.selected(), "12px");
    assert_eq!(state.value.text, "color: blue; padding: 12px;");
    state.apply().unwrap();
    state.value.replace_text("padding: 4px");
    state.receive(1, Event::Edited);
    state.receive(1, tree());
    assert_eq!(state.value.text, "padding: 4px");
}

#[test]
fn running_a_snippet_evaluates_it_in_the_inspected_document_and_opens_console() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    tools(&mut state, id).receive(9, Event::Reset);
    switch(&mut state, id, 2);
    let t = tools(&mut state, id);
    t.scratch = true;
    t.snippet.replace_text("document.title");
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    ui.frame(0.0);
    click(&mut ui, "devtools-run");
    assert!(ui.presented("devtools-prompt").is_some());
    assert!(fake.commands.try_iter().any(|request| matches!(
        request,
        Request::View(tab, ViewCommand::DevTools(9, Command::Evaluate { text }))
        if tab == id && text == "document.title"
    )));
}

#[test]
fn switching_panels_does_not_wait_for_the_engine_or_mount_entire_buffers() {
    use elaris::engine_api::devtools::{Message, Source};

    let mut state = AppState::new(Some("example.com"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    let t = tools(&mut state, id);
    t.receive(9, Event::Reset);
    for i in 0..500 {
        t.push(Message {
            message: format!("Message {i}"),
            ..Message::default()
        });
    }
    t.receive(
        9,
        Event::Sources {
            sources: vec![Source {
                document: 1,
                script: 2,
                url: "https://example.com/main.js".into(),
                line: 1,
                inline: false,
            }],
        },
    );
    let code = "let x = '水';\n".repeat(100_000) + &"水".repeat(250_000);
    t.receive(
        9,
        Event::Source {
            document: 1,
            script: 2,
            text: code.into(),
        },
    );
    assert_eq!(t.code.row(100_000).0, 100_001);
    assert_eq!(t.code.row(100_001).0, 0);
    assert!(t.code.row(100_001).1.len() <= 256);
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.frame(0.0);
    ui.update(|s, _| switch(s, id, 2));
    ui.frame(0.016);
    assert!(ui.presented("code-0").is_some());
    assert!(ui.presented("code-50016").is_none());
    ui.update(|s, _| switch(s, id, 1));
    ui.frame(0.032);
    assert!(ui.presented("devtools-prompt").is_some());
    assert!(ui.presented("devtools-code").is_none());
    assert!(ui.presented("log-250").is_none());
}

#[test]
fn tabs_stay_centered_when_the_refresh_action_hides() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    for panel in [0, 1, 2] {
        ui.update(|s, _| switch(s, id, panel));
        for _ in 0..5 {
            ui.frame(0.016);
        }
        let center = |key: &str| {
            let [x, _, width, _] = ui.presented(key).unwrap().0;
            x + width / 2.0
        };
        let middle = (center("devtools-pick") + center("devtools-close")) / 2.0;
        assert!((center("devtools-tabs") - middle).abs() < 1.0);
    }
}

#[test]
fn devtools_ignores_button_releases_after_the_shortcut_closes_it() {
    for key in [
        "devtools-pick",
        "devtools-responsive",
        "devtools-refresh",
        "devtools-close",
        "network-clear",
        "network-reload",
    ] {
        let mut state = AppState::new(Some("example.com"));
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let id = state.browser.active_tab().unwrap().id();
        state.browser.toggle_devtools(id, false);
        if key.starts_with("network-") {
            switch(&mut state, id, 3);
        }
        let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
        ui.set_system_reduced_motion(true);
        for _ in 0..5 {
            ui.frame(0.016);
        }
        let (x, y) = press(&mut ui, key);
        ui.update(|s, tx| {
            crate::shortcuts::dispatch(s, elaris_commands::Shortcut::ToggleDevTools, tx)
        });
        assert!(ui.state.browser.devtools_mut(id).is_none());
        fake.commands.try_iter().for_each(drop);
        ui.pointer_up(x, y);
        ui.frame(0.016);
        assert!(ui.state.browser.devtools_mut(id).is_none(), "{key}");
        assert!(
            !fake.commands.try_iter().any(|request| matches!(
                request,
                Request::View(_, ViewCommand::DevTools(..) | ViewCommand::Reload)
            )),
            "{key}"
        );
    }
}

#[test]
fn dock_applies_edits_to_the_inspected_tab_and_releases_the_picker() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    let mut ui = Runtime::new(state, crate::ui::view, (1200.0, 800.0), Env::new(true, 1.0));
    ui.set_system_reduced_motion(true);
    ui.frame(0.0);
    let width = ui.presented("viewport-container").unwrap().0[2];
    ui.update(|s, tx| crate::shortcuts::dispatch(s, elaris_commands::Shortcut::ToggleDevTools, tx));
    for event in [Event::Reset, tree(), Event::Picked { node: 6 }] {
        fake.updates
            .send(Update::DevTools(id, 9, Box::new(event)))
            .unwrap();
    }
    ui.update(|s, _| {
        s.browser.poll();
    });
    for _ in 0..5 {
        ui.frame(0.016);
    }
    assert!(ui.presented("viewport-container").unwrap().0[2] < width);
    assert!(ui.presented("dom-6").is_some());
    click(&mut ui, "devtools-value");
    ui.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text(";".into()),
        mods: Default::default(),
    });
    click(&mut ui, "devtools-apply");
    assert!(fake.commands.try_iter().any(|request| matches!(request,
        Request::View(tab, ViewCommand::DevTools(9, Command::Attribute { node: 6, name, text }))
        if tab == id && name == "style" && text.contains(';')
    )));
    click(&mut ui, "devtools-pick");
    assert!(tools(&mut ui.state, id).picking);
    let key = viewport::page_focus_key(&ui.state.browser);
    click(&mut ui, key);
    assert!(fake.commands.try_iter().any(|request| matches!(
        request,
        Request::View(_, ViewCommand::DevTools(9, Command::Pick { .. }))
    )));
    click(&mut ui, "devtools-close");
    assert!(ui.state.browser.devtools_mut(id).is_none());
    assert!(fake.commands.try_iter().any(|request| matches!(
        request,
        Request::View(_, ViewCommand::DevTools(_, Command::Close))
    )));
}
