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
