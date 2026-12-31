// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Engine, TabUpdate, ViewCommand};
use elaris::engine_api::PageDialogKind;

#[test]
fn a_long_origin_and_message_do_not_push_prompt_controls_out_of_a_split() {
    for mini in [false, true] {
        check_prompt(mini);
    }
}

fn check_prompt(mini: bool) {
    let site = format!("https://{}.example/", "verylongdomain.".repeat(12));
    let mut state = AppState::new(Some(&site));
    state.mini = mini;
    state.sidebar.collapsed = mini;
    let first = state.browser.active_tab().unwrap().id();
    if !mini {
        let second = state.browser.open_tab("https://second.example/").unwrap();
        state.activate(first);
        state.place_split_tab(second, 1);
    }
    let tab = state.browser.tab_mut(first).unwrap();
    tab.committed_url = site;
    tab.update(TabUpdate::PageDialog(Some(
        elaris::engine_api::PageDialog {
            request_id: 1,
            kind: elaris::engine_api::PageDialogKind::Prompt,
            message: "Long page message ".repeat(100),
            default_text: "Suggested reply".into(),
        },
    )));
    let size = if mini {
        theme::MINI_WINDOW_MIN_SIZE
    } else {
        theme::WINDOW_MIN_SIZE
    };
    let ui = scene(state, size);
    let prompt = ui
        .state
        .browser
        .tab(first)
        .unwrap()
        .page_dialog
        .as_ref()
        .unwrap();
    assert_eq!(prompt.response.text, "Suggested reply");
    let pane = ui
        .presented(&format!("web-pane-{}", first.raw()))
        .unwrap()
        .0;
    let dialog = ui
        .presented(&format!("page-dialog-{}-dialog", first.raw()))
        .unwrap()
        .0;
    inside(dialog, pane);
    inside(ui.presented("page-dialog-response").unwrap().0, dialog);
    for name in ["Cancel", "OK"] {
        inside(button(&ui, name), dialog);
    }
    let elements = ui.elements();
    let title = elements
        .iter()
        .find(|e| {
            e.text
                .as_deref()
                .is_some_and(|s| s.starts_with("https://verylongdomain"))
        })
        .unwrap();
    assert!(title.text_cut || title.text_size.unwrap()[0] <= title.rect[2] + 1.0);
    let message = elements
        .iter()
        .find(|e| {
            e.text
                .as_deref()
                .is_some_and(|s| s.starts_with("Long page message"))
        })
        .unwrap();
    assert!(
        message.visible[3] >= elaris_ui::tok::type_::BODY.line_px(),
        "{:?}",
        message.visible
    );
}

fn prompt(tab: &mut crate::tab::Tab, request_id: u64, kind: PageDialogKind) {
    tab.update(TabUpdate::PageDialog(Some(
        elaris::engine_api::PageDialog {
            request_id,
            kind,
            message: format!("Question {request_id}"),
            default_text: String::new(),
        },
    )));
}

#[test]
fn typing_after_resize_answers_only_the_focused_split_pane() {
    let mut state = AppState::new(Some("https://one.example/"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let left = state.browser.active_tab().unwrap().id();
    let right = state.browser.open_tab("https://two.example/").unwrap();
    state.activate(left);
    state.place_split_tab(right, 1);
    for id in [left, right] {
        prompt(
            state.browser.tab_mut(id).unwrap(),
            1,
            PageDialogKind::Prompt,
        );
    }
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    for (id, reply, size) in [(right, "right", (960., 520.)), (left, "left", (720., 360.))] {
        let pane = ui.presented(&format!("web-pane-{}", id.raw())).unwrap().0;
        let field = ui
            .elements()
            .into_iter()
            .find(|e| {
                e.label.as_deref() == Some("Response")
                    && e.rect[0] >= pane[0]
                    && e.rect[0] < pane[0] + pane[2]
                    && !e.exiting
            })
            .unwrap();
        inside(field.rect, pane);
        let [x, y, w, h] = field.rect;
        ui.pointer_down(x + w / 2., y + h / 2.);
        ui.pointer_up(x + w / 2., y + h / 2.);
        ui.frame(0.);
        ui.set_viewport(size, 1.0);
        ui.frame(0.);
        ui.frame(1.);
        press(&mut ui, Key::Text(reply.into()));
        ui.repeat_key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        ui.frame(0.);
        let response = &ui
            .state
            .browser
            .tab(id)
            .unwrap()
            .page_dialog
            .as_ref()
            .unwrap()
            .response;
        assert_eq!(response.text, reply);
        press(&mut ui, Key::Enter);
        let answers: Vec<_> = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(
                    tab,
                    ViewCommand::ReplyToDialog {
                        request_id,
                        response,
                    },
                ) => Some((tab, request_id, response)),
                _ => None,
            })
            .collect();
        assert_eq!(answers, [(id, 1, Some(reply.to_owned()))]);
    }
}

#[test]
fn releasing_a_press_does_not_accept_the_next_request_from_the_same_tab() {
    let mut state = AppState::new(Some("https://one.example/"));
    let tab = state.browser.active_tab().unwrap().id();
    prompt(
        state.browser.tab_mut(tab).unwrap(),
        1,
        PageDialogKind::Confirm,
    );
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    let [x, y, w, h] = button(&ui, "OK");
    let (x, y) = (x + w / 2., y + h / 2.);
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.);
    ui.update(move |state, _| {
        prompt(
            state.browser.tab_mut(tab).unwrap(),
            2,
            PageDialogKind::Confirm,
        )
    });
    ui.frame(0.);
    ui.pointer_up(x, y);
    ui.frame(0.);
    ui.frame(1.);
    assert_eq!(
        ui.state
            .browser
            .tab(tab)
            .unwrap()
            .page_dialog
            .as_ref()
            .map(|d| d.request_id),
        Some(2)
    );
    let [x, y, w, h] = button(&ui, "OK");
    ui.pointer_down(x + w / 2., y + h / 2.);
    ui.pointer_up(x + w / 2., y + h / 2.);
    ui.frame(0.);
    assert!(ui.state.browser.tab(tab).unwrap().page_dialog.is_none());
}

#[test]
fn page_dialog_hides_the_permission_prompt_until_it_closes() {
    let mut state = AppState::new(Some("https://one.example/"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(tab).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: "https://one.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    assert!(ui.presented("website-permission").is_some());

    ui.update(|state, _| {
        state
            .browser
            .tab_mut(tab)
            .unwrap()
            .update(TabUpdate::PageDialog(Some(
                elaris::engine_api::PageDialog {
                    request_id: 2,
                    kind: PageDialogKind::Confirm,
                    message: "Leave this page?".into(),
                    default_text: String::new(),
                },
            )));
    });
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
    assert!(
        ui.presented("website-permission").is_none(),
        "permission prompt stayed above the page dialog"
    );

    ui.update(|state, _| {
        state
            .browser
            .tab_mut(tab)
            .unwrap()
            .update(TabUpdate::PageDialog(None));
    });
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
    assert!(
        ui.presented("website-permission").is_some(),
        "permission prompt did not return after the dialog closed"
    );
}

#[test]
fn extension_prompt_hides_the_permission_prompt_until_it_closes() {
    use elaris::ladybird::{ExtensionPrompt, ExtensionPromptKind};

    let mut state = AppState::new(Some("https://one.example/"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(tab).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: "https://one.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    assert!(ui.presented("website-permission").is_some());

    ui.update(|state, _| {
        state.browser.tab_mut(tab).unwrap().extension_prompt = Some(ExtensionPrompt {
            token: 2,
            kind: ExtensionPromptKind::Permission,
            message: "Allow access?".into(),
        });
    });
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
    assert!(
        ui.presented("website-permission").is_none(),
        "permission prompt stayed above the extension prompt"
    );

    ui.update(|state, _| {
        state.browser.tab_mut(tab).unwrap().extension_prompt = None;
    });
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
    assert!(
        ui.presented("website-permission").is_some(),
        "permission prompt did not return after the extension prompt closed"
    );
}

#[test]
fn short_prompts_below_find_show_the_requester_and_scroll_to_the_last_choice() {
    use crate::browser::split::PaneDrop;
    use elaris_core::settings::AddressBarPosition;

    for mini in [false, true] {
        let mut state = AppState::new(Some("https://one.example/"));
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let first = state.browser.active_tab().unwrap().id();
        let size = if mini {
            state.mini = true;
            state.sidebar.collapsed = true;
            theme::MINI_WINDOW_MIN_SIZE
        } else {
            state.set_address_bar(AddressBarPosition::CompactToolbar);
            let lower = state.browser.open_tab("https://two.example/").unwrap();
            state.activate(first);
            state.place_split_tab(lower, 1);
            assert!(state.browser.move_pane(1, 0, PaneDrop::Below));
            theme::WINDOW_MIN_SIZE
        };
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().permission_prompt =
            Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
                request_id: 1,
                origin: "https://host.example".into(),
                requesting_origin: "https://camera.example".into(),
                key: "camera".into(),
                os_denied: false,
            }));
        let mut ui = scene(state, size);
        ui.poll = Some(crate::app::poll);
        ui.set_system_reduced_motion(true);
        ui.update(|state, tx| state.open_find(tx));
        settle(&mut ui);
        let [_, fy, _, fh] = ui.presented("find-bar").unwrap().0;
        let [x, y, w, h] = ui.presented("website-permission").unwrap().0;
        assert!(mini || fy > size.1 / 2.0);
        assert!(y >= fy + fh && y + h <= size.1);
        let title = ui
            .elements()
            .into_iter()
            .find(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|s| s.starts_with("https://camera.example embedded"))
            })
            .unwrap();
        let [left, top, width, _] = title.rect;
        inside(
            [left, top, width, elaris_ui::tok::type_::TITLE.line_px()],
            title.visible,
        );

        ui.wheel(x + w / 2.0, y + h / 2.0, -1000.0);
        settle(&mut ui);
        let block = ui
            .elements()
            .into_iter()
            .find(|e| e.role == "button" && e.label.as_deref() == Some("Never allow"))
            .unwrap();
        inside(block.rect, block.visible);
        let [x, y, w, h] = block.rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.0);
        assert!(fake.commands.try_iter().any(|command| matches!(command,
            Command::View(tab, ViewCommand::ReplyToPermission { request_id: 1, choice: Some(false), .. }) if tab == id
        )));
    }
}

#[test]
fn permission_prompt_keeps_the_requester_and_choices_visible_beside_both_docks() {
    let mut state = AppState::new(Some("https://host.example/"));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    fake.updates
        .send(crate::engine::Update::ExtensionSidebarOpen(
            id,
            1,
            "Notes".into(),
        ))
        .unwrap();
    state.browser.poll();
    state.browser.tab_mut(id).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://host.example".into(),
            requesting_origin: "https://camera.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));

    let ui = scene(state, (1088.0, 640.0));
    assert!(ui.presented("page-layout").unwrap().0[2] <= 64.0);
    let card = ui.presented("website-permission").unwrap().0;
    for dock in ["devtools", "extension-sidebar"] {
        let [x, ..] = ui.presented(dock).unwrap().0;
        inside(card, [0.0, 0.0, x, 640.0]);
    }
    let title = ui
        .elements()
        .into_iter()
        .find(|e| {
            e.text
                .as_deref()
                .is_some_and(|s| s.starts_with("https://camera.example embedded"))
        })
        .unwrap();
    assert!(title.visible[2] >= 160.0);
    inside(title.rect, title.visible);
    inside(title.rect, card);
    for name in ["Always allow", "Allow while visiting", "Never allow"] {
        inside(button(&ui, name), card);
    }
}

#[test]
fn moving_a_live_permission_prompt_restarts_the_delay_until_the_dock_settles() {
    use crate::engine::Update;

    let mut state = AppState::new(Some("https://one.example/"));
    state.sidebar.width = theme::SIDEBAR_MAX_WIDTH;
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(id).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: "https://one.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let size = (theme::SIDEBAR_MAX_WIDTH + 580.0, 640.0);
    let mut ui = Runtime::new(state, crate::ui::view, size, Env::default());
    ui.poll = Some(crate::app::poll);
    ui.set_system_reduced_motion(true);
    let armed = |ui: &Runtime<AppState>| {
        ui.elements()
            .into_iter()
            .find(|e| {
                e.role == "button" && e.label.as_deref() == Some("Always allow") && !e.exiting
            })
            .unwrap()
            .focusable
    };
    let delay = theme::PERMISSION_PROMPT_ARM_SECONDS;
    ui.frame(0.0);
    assert!(!armed(&ui));
    ui.frame(delay);
    assert!(armed(&ui));
    let original = ui.presented("website-permission").unwrap().0;

    fake.updates
        .send(Update::ExtensionSidebarOpen(id, 1, "Notes".into()))
        .unwrap();
    ui.frame(0.0);
    let narrow = ui.presented("website-permission").unwrap().0;
    assert!(narrow[2] < original[2]);
    assert!(!armed(&ui));
    let [x, y, w, h] = button(&ui, "Always allow");
    ui.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.pointer_up(x + w / 2.0, y + h / 2.0);
    ui.frame(delay * 0.75);
    assert!(!fake.commands.try_iter().any(|command| matches!(
        command,
        Command::View(_, ViewCommand::ReplyToPermission { .. })
    )));

    // At the minimum card width, widening the dock only moves the card left.
    ui.update(|state, _| state.browser.resize_extension_sidebar(340.0));
    ui.frame(0.0);
    let shifted = ui.presented("website-permission").unwrap().0;
    assert!(shifted[0] < narrow[0] && shifted[2] == narrow[2]);
    ui.frame(delay * 0.5);
    assert!(!armed(&ui));
    ui.frame(delay);
    assert!(armed(&ui));

    ui.update(|state, _| assert!(state.browser.close_extension_sidebar()));
    ui.frame(0.0);
    assert_eq!(ui.presented("website-permission").unwrap().0, original);
    assert!(!armed(&ui));
    ui.frame(delay);
    assert!(armed(&ui));
}

#[test]
fn external_link_actions_fit_when_the_left_split_is_too_narrow() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.settings.sidebar_side = elaris_core::settings::SidebarSide::Right;
    state.sidebar.width = theme::SIDEBAR_MAX_WIDTH;
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("https://two.example/").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    state.activate(first);
    state.browser.tab_mut(first).unwrap().external_url =
        Some(std::sync::Arc::new(elaris::engine_api::ExternalUrl {
            request_id: 1,
            origin: "https://one.example".into(),
            application: "Mail".into(),
            url: "mailto:a@example.org".into(),
            unavailable: false,
        }));

    let size = theme::WINDOW_MIN_SIZE;
    let ui = scene(state, size);
    let card = ui.presented("external-link").unwrap().0;
    let pane = ui
        .presented(&format!("web-pane-{}", first.raw()))
        .unwrap()
        .0;
    assert!(card[2] > pane[2]);
    inside(card, [0.0, 0.0, size.0, size.1]);
    let cancel = button(&ui, "Cancel");
    let open = button(&ui, "Open");
    inside(cancel, card);
    inside(open, card);
    assert!(cancel[0] + cancel[2] <= open[0]);
}
