// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ui::theme;
use elaris_ui::{Env, Runtime};

mod bookmarks;
mod pickers;
mod prompts;

fn press(ui: &mut Runtime<AppState>, key: Key) {
    ui.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
}

fn scene(state: AppState, size: (f32, f32)) -> Runtime<AppState> {
    let mut ui = Runtime::new(state, crate::ui::view, size, Env::default());
    ui.frame(0.0);
    ui.frame(1.0);
    ui.frame(0.0);
    ui
}

fn button(ui: &Runtime<AppState>, name: &str) -> [f32; 4] {
    ui.elements()
        .into_iter()
        .find(|e| e.role == "button" && e.label.as_deref() == Some(name) && !e.exiting)
        .unwrap_or_else(|| panic!("missing button {name}"))
        .rect
}

fn inside(inner: [f32; 4], outer: [f32; 4]) {
    let [x, y, w, h] = inner;
    let [left, top, width, height] = outer;
    assert!(
        w > 0.0
            && h > 0.0
            && x >= left - 0.5
            && y >= top - 0.5
            && x + w <= left + width + 0.5
            && y + h <= top + height + 0.5,
        "{inner:?} must fit in {outer:?}"
    );
}

#[test]
fn mini_find_ignores_an_unrendered_extension_sidebar() {
    use crate::engine::{Engine, Update};

    let mut state = AppState::new(Some("https://example.org"));
    state.mini = true;
    state.sidebar.collapsed = true;
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    fake.updates
        .send(Update::ExtensionSidebarOpen(id, 1, "Notes".into()))
        .unwrap();
    state.browser.poll();
    assert!(state.browser.shown_sidebar().is_some());
    state.open_find(&mut Tx::default());
    let ui = scene(state, (480.0, 360.0));
    assert!(ui.presented("extension-sidebar").is_none());
    let [x, _, w, _] = ui.presented("find-bar").unwrap().0;
    let [left, _, width, _] = ui.presented("page-layout").unwrap().0;
    assert_eq!(w, theme::FIND_WIDTH);
    assert!((left + width - (x + w) - theme::FIND_INSET).abs() <= 1.0);
}

#[test]
fn mini_find_explains_why_the_page_cannot_be_searched_without_truncation() {
    let check = |url: &str| {
        let mut state = AppState::new(Some(url));
        state.mini = true;
        state.sidebar.collapsed = true;
        state.open_find(&mut Tx::default());
        let ui = scene(state, theme::MINI_WINDOW_MIN_SIZE);
        let message = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("find-unavailable"))
            .unwrap();
        assert!(!message.text_cut, "{url}: {:?}", message.text);
        assert!(message.text_size.unwrap()[0] <= message.visible[2] + 0.5);
        inside(message.rect, ui.presented("find-bar").unwrap().0);
    };
    check("elaris://settings");
    #[cfg(not(feature = "ladybird-bridge"))]
    check("https://example.com/");
}

#[test]
fn file_type_tiles_fit_the_suffix_and_never_present_its_prefix_as_a_type() {
    let state = AppState::new(Some("elaris://downloads"));
    let page = state.browser.active_tab().unwrap().id();
    for name in ["scan.pdf", "guide.wwww", "photo.jpegbackup", "image.ßßßß"] {
        state.browser.add_saved_file(
            page,
            elaris_core::context::ProfileId::DEFAULT,
            Ok(format!("/tmp/{name}").into()),
        );
    }
    let ui = scene(state, (1080.0, 780.0));
    let items = ui.elements();
    for download in ui.state.browser.downloads().iter() {
        let key = format!("page-download-icon-{}", download.id.get());
        let index = items
            .iter()
            .position(|e| e.key.as_deref() == Some(&key))
            .unwrap();
        let mark = items.iter().find(|e| e.parent == Some(index)).unwrap();
        inside(mark.rect, items[index].rect);
        match download.filename.as_str() {
            "scan.pdf" => assert_eq!(mark.text.as_deref(), Some("PDF")),
            "guide.wwww" => assert_eq!(mark.text.as_deref(), Some("WWWW")),
            _ => assert_eq!(mark.role, "icon"),
        }
        assert!(!mark.text_cut);
    }
}

#[test]
fn narrow_downloads_keep_the_filename_and_all_file_actions_visible() {
    let mut state = AppState::new(Some("elaris://downloads"));
    let downloads = state.browser.active_tab().unwrap().id();
    state.browser.add_saved_file(
        downloads,
        elaris_core::context::ProfileId::DEFAULT,
        Ok("/tmp/report.pdf".into()),
    );
    let id = state.browser.downloads()[0].id.get();
    let right = state.browser.open_tab("elaris://history").unwrap();
    state.activate(downloads);
    state.place_split_tab(right, 1);
    let mut ui = scene(state, (640.0, 860.0));
    let tile = format!("page-download-icon-{id}");
    assert!(ui.presented(&tile).is_none());
    for width in [1200.0, 640.0] {
        ui.set_viewport((width, 860.0), 1.0);
        ui.frame(0.0);
        ui.frame(1.0);
        ui.frame(0.0);
        assert_eq!(ui.presented(&tile).is_some(), width == 1200.0);
    }
    let pane = ui.presented(crate::ui::VIEWPORT).unwrap().0;
    let details = ui
        .presented(&format!("page-download-details-{id}"))
        .unwrap()
        .0;
    inside(details, pane);
    assert!(details[2] > 100.0);
    for label in ["Open file", "Reveal in file manager", "Remove from list"] {
        let key = format!("page-download-action-{id}-{label}");
        let action = ui.presented(&key).unwrap().0;
        inside(action, pane);
        assert!(action[1] >= details[1] + details[3]);
        if label == "Remove from list" {
            let x = action[0] + action[2] / 2.0;
            let y = action[1] + action[3] / 2.0;
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.0);
        }
    }
    assert!(ui.state.browser.downloads().is_empty());
}

#[test]
fn split_settings_keep_search_and_general_controls_in_reach() {
    for width in [640.0, 720.0] {
        let mut state = AppState::new(Some("elaris://settings"));
        let settings = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("elaris://bookmarks").unwrap();
        state.activate(settings);
        state.place_split_tab(second, 1);
        let mut ui = scene(state, (width, 860.0));
        let pane = ui.presented(crate::ui::VIEWPORT).unwrap().0;
        for key in [
            "settings-strip",
            "settings-search-field",
            "settings-startup-field",
        ] {
            inside(ui.presented(key).unwrap().0, pane);
        }
        assert!(
            !ui.elements()
                .iter()
                .any(|e| e.label.as_deref() == Some("Restore Default"))
        );
        let folder = tempfile::tempdir().unwrap();
        ui.update(|state, _| {
            state.settings.download_directory =
                elaris_core::settings::DownloadDirectory::Custom(folder.path().to_owned())
        });
        ui.frame(1.0);
        for key in ["settings-startup-field", "settings-start-in-field"] {
            let field = ui.presented(key).unwrap().0;
            let edge = pane[0] + pane[2] - theme::PAGE_GROUP_PADDING;
            assert!(field[0] + field[2] <= edge, "{key}: {field:?}");
        }
        for target in ["Restore Default", "New Space"] {
            let area = button(&ui, target);
            assert!(area[0] >= pane[0] && area[0] + area[2] <= pane[0] + pane[2]);
        }
        let [x, y, w, h] = ui.presented("settings-appearance-nav").unwrap().0;
        ui.pointer_down(x + w / 2.0, y + h / 2.0);
        ui.pointer_up(x + w / 2.0, y + h / 2.0);
        ui.frame(0.0);
        ui.frame(1.0);
        assert!(ui.presented("settings-appearance").is_some());
        inside(ui.presented("settings-search-field").unwrap().0, pane);
        ui.update(|state, _| state.settings_search.replace_text("zoom"));
        ui.frame(0.0);
        ui.frame(1.0);
        inside(ui.presented("settings-clear-search").unwrap().0, pane);
        let results = ui.presented("settings-search-results").unwrap().0;
        assert!(results[2] <= pane[2]);
    }
}

#[test]
fn custom_filter_actions_fit_even_when_validation_fails() {
    for error in [None, Some("Unsupported filter option. ".repeat(12))] {
        let mut state = AppState::new(Some("elaris://settings/privacy"));
        state.open_custom_content_blocker_rules();
        let invalid = error.is_some();
        state.content_blocking_error = error;
        let size = theme::WINDOW_MIN_SIZE;
        let mut ui = scene(state, size);
        assert_eq!(ui.state.content_blocking_error.is_some(), invalid);
        let dialog = ui
            .presented("custom-content-blocker-rules-dialog")
            .unwrap()
            .0;
        inside(dialog, [0.0, 0.0, size.0, size.1]);
        inside(button(&ui, "Save"), dialog);
        let cancel = button(&ui, "Cancel");
        inside(cancel, dialog);
        let (x, y) = (cancel[0] + cancel[2] / 2.0, cancel[1] + cancel[3] / 2.0);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.0);
        assert!(ui.state.content_blocking_dialog.is_none());
    }
}

#[test]
fn the_custom_filter_editor_remains_visible_above_the_actions() {
    let mut state = AppState::new(Some("elaris://settings/privacy"));
    state.open_custom_content_blocker_rules();
    state
        .custom_content_blocker_filters
        .replace_text("||ads.example^\n".repeat(30));
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    for error in [None, Some("Unsupported filter option. ".repeat(24))] {
        ui.update(move |state, _| state.content_blocking_error = error);
        for height in [360.0, 820.0, 360.0] {
            ui.set_viewport((theme::WINDOW_MIN_SIZE.0, height), 1.0);
            ui.frame(0.0);
            ui.frame(1.0);
            ui.frame(0.0);
            let dialog = ui
                .presented("custom-content-blocker-rules-dialog")
                .unwrap()
                .0;
            let editor = ui.presented("custom-content-blocker-rules").unwrap().0;
            let save = button(&ui, "Save");
            inside(save, dialog);
            inside(editor, dialog);
            assert!(
                editor[3] >= 72.0 && editor[1] + editor[3] < save[1],
                "editor {editor:?}, Save {save:?}"
            );
            assert!(ui.state.custom_content_blocker_filters.focused);
        }
    }
}

#[test]
fn long_filter_errors_scroll_by_keyboard_without_hiding_the_editor() {
    let mut state = AppState::new(Some("elaris://settings/privacy"));
    state.open_custom_content_blocker_rules();
    state.content_blocking_error = Some("Unsupported filter option.\n".repeat(30));
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    ui.set_full_keyboard_access(true);
    ui.update(|_, tx| tx.focus("filter-error", true));
    ui.frame(0.0);
    press(&mut ui, Key::End);
    let [_, y, _, h] = ui.presented("filter-error").unwrap().0;
    let message = ui
        .elements()
        .into_iter()
        .find(|e| e.role == "alert" && !e.exiting)
        .unwrap();
    assert!(message.rect[3] > h);
    assert!((message.rect[1] + message.rect[3] - y - h).abs() < 1.0);
    press(&mut ui, Key::Tab);
    assert!(ui.state.custom_content_blocker_filters.focused);
}

#[test]
fn custom_filters_accept_multiple_rules_without_a_pointer_click() {
    let mut state = AppState::new(Some("elaris://settings/privacy"));
    state.open_custom_content_blocker_rules();
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    for key in [
        Key::Text("||first.example^".into()),
        Key::Enter,
        Key::Text("||second.example^".into()),
    ] {
        ui.key(KeyEvent {
            key,
            mods: Default::default(),
        });
        ui.frame(0.0);
    }
    assert_eq!(
        ui.state.custom_content_blocker_filters.text,
        "||first.example^\n||second.example^"
    );
    assert!(ui.state.content_blocking_dialog.is_some());
}

#[test]
fn feedback_opens_with_keyboard_focus_on_the_title() {
    let mut state = AppState::new(None);
    state.feedback.open = true;
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    ui.key(KeyEvent {
        key: Key::Text("Title".into()),
        mods: Default::default(),
    });
    ui.frame(0.0);
    assert_eq!(ui.state.feedback.title.text, "Title");
    assert!(!ui.state.feedback.consent);
}

#[test]
fn feedback_keeps_the_actions_and_the_end_of_a_long_description_reachable() {
    let mut state = AppState::new(None);
    state.feedback.open = true;
    state.feedback.title.replace_text("Page layout");
    state
        .feedback
        .description
        .replace_text("A line in the report\n".repeat(100));
    state.feedback.result = Some(Err("Unable to send feedback. Please try again."));
    let mut ui = scene(state, theme::WINDOW_MIN_SIZE);
    ui.set_full_keyboard_access(true);
    press(&mut ui, Key::Tab);
    assert!(ui.state.feedback.description.focused);
    press(&mut ui, Key::Text("End".into()));
    assert!(ui.state.feedback.description.text.ends_with("End"));
    for size in [theme::WINDOW_MIN_SIZE, (960.0, 640.0)] {
        ui.set_viewport(size, 1.0);
        ui.frame(0.0);
        ui.frame(1.0);
        ui.frame(0.0);
        let dialog = ui.presented("feedback-dialog").unwrap().0;
        inside(button(&ui, "Cancel"), dialog);
        inside(button(&ui, "Create public issue"), dialog);
        let editor = ui.presented("feedback-description").unwrap().0;
        let caret = ui.elements().into_iter().find_map(|e| e.caret).unwrap();
        inside(caret, editor);
        inside(caret, ui.presented("feedback-fields").unwrap().0);
        assert!(
            editor[3] < dialog[3] * 0.5,
            "description {editor:?} inside {dialog:?}"
        );
    }
    ui.set_viewport(theme::WINDOW_MIN_SIZE, 1.0);
    ui.frame(0.0);
    press(&mut ui, Key::Tab);
    assert_eq!(ui.presented_focus_key(), Some("feedback-consent"));
    inside(
        ui.presented("feedback-consent").unwrap().0,
        ui.presented("feedback-fields").unwrap().0,
    );
    assert!(!ui.state.feedback.consent && !ui.state.feedback.can_submit());
}

#[test]
fn mini_permission_prompt_keeps_all_choices_visible() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.mini = true;
    state.sidebar.collapsed = true;
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(tab).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: format!("https://{}.example", "very-long-origin".repeat(8)),
            key: "camera".into(),
            os_denied: false,
        }));
    let size = theme::MINI_WINDOW_MIN_SIZE;
    let ui = scene(state, size);
    let card = ui.presented("website-permission").unwrap().0;
    inside(card, [0.0, 0.0, size.0, size.1]);
    for name in ["Always allow", "Allow while visiting", "Never allow"] {
        inside(button(&ui, name), card);
    }
}

#[test]
fn external_link_actions_stay_in_the_window_for_long_urls() {
    for mini in [false, true] {
        let mut state = AppState::new(Some("https://one.example/"));
        state.mini = mini;
        state.sidebar.collapsed = mini;
        state.sidebar.width = theme::SIDEBAR_MAX_WIDTH;
        let tab = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(tab).unwrap().external_url =
            Some(std::sync::Arc::new(elaris::engine_api::ExternalUrl {
                request_id: 1,
                origin: "https://one.example".into(),
                application: "Mail".into(),
                url: format!(
                    "mailto:a@example.org?body={}",
                    "long%20message%20".repeat(120)
                ),
                unavailable: false,
            }));
        let size = if mini {
            theme::MINI_WINDOW_MIN_SIZE
        } else {
            theme::WINDOW_MIN_SIZE
        };
        let ui = scene(state, size);
        let card = ui.presented("external-link").unwrap().0;
        inside(card, [0.0, 0.0, size.0, size.1]);
        inside(button(&ui, "Cancel"), card);
        inside(button(&ui, "Open"), card);
    }
}
