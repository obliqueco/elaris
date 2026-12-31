// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::shortcuts::{Shortcut, dispatch};
use elaris_ui::{Env, Key, KeyEvent, Runtime};

fn key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

fn focus(window: &Runtime<AppState>) -> Option<String> {
    window.elements().into_iter().find(|el| el.focused)?.key
}

fn downloads() -> Runtime<AppState> {
    let state = AppState::new(Some("example.com"));
    let tab = state.browser.active_tab().unwrap().id();
    for i in 0..4 {
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Err(format!("Failure {i}")),
        );
    }
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.set_full_keyboard_access(true);
    settle(&mut window);
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    window
}

#[test]
fn enter_on_a_download_action_operates_the_focused_button_not_the_highlight() {
    let mut window = downloads();
    let first = window.state.browser.downloads()[0].id;
    let remove = format!("download-action-{}-Remove from list", first.get());
    window.update(|_, tx| tx.focus(&remove, true));
    settle(&mut window);
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.focused && el.key.as_ref() == Some(&remove))
    );
    window.key(key(Key::Enter));
    settle(&mut window);
    let files = window.state.browser.downloads();
    assert_eq!(files.len(), 3);
    assert!(files.iter().all(|item| item.id != first));
    assert!(window.state.downloads_open);
}

#[test]
fn a_downloads_panel_over_the_page_has_distinct_action_targets() {
    let state = AppState::new(Some("elaris://downloads"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.add_saved_file(
        tab,
        elaris_core::context::ProfileId::DEFAULT,
        Err("Unavailable".into()),
    );
    let id = state.browser.downloads()[0].id;
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.set_full_keyboard_access(true);
    settle(&mut window);
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    let suffix = format!("action-{}-Remove from list", id.get());
    let actions: Vec<_> = window
        .elements()
        .into_iter()
        .filter_map(|element| element.key)
        .filter(|key| key.ends_with(&suffix))
        .collect();
    assert_eq!(actions.len(), 2);
    assert_ne!(actions[0], actions[1]);
    let remove = format!("download-{suffix}");
    window.update(|_, tx| tx.focus(&remove, true));
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some(remove.as_str()));
    window.key(key(Key::Enter));
    settle(&mut window);
    assert!(window.state.browser.downloads().is_empty());
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
}

fn shared_panel() -> (
    Runtime<AppState>,
    crate::browser::Browser,
    crate::tab::TabId,
) {
    let mut state = AppState::new(Some("example.com"));
    let mut other = crate::browser::Browser::default();
    let list = std::sync::Arc::default();
    state.browser.share_downloads(
        elaris_core::context::ProfileId::DEFAULT,
        std::sync::Arc::clone(&list),
    );
    other.share_downloads(elaris_core::context::ProfileId::DEFAULT, list);
    let tab = other.open_tab("files.example").unwrap();
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.poll = Some(crate::app::poll);
    settle(&mut window);
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    (window, other, tab)
}

#[test]
fn the_panel_tracks_insertions_and_removals_in_another_window() {
    let (mut window, other, tab) = shared_panel();
    assert_eq!(window.state.downloads_shelf.selected_index(), None);
    for i in 0..3 {
        other.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Err(format!("Failure {i}")),
        );
        settle(&mut window);
        assert_eq!(window.state.downloads_shelf.selected_index(), Some(i));
    }
    let ids: Vec<_> = other.downloads().into_iter().map(|item| item.id).collect();
    other.remove_download(ids[0]).unwrap();
    settle(&mut window);
    assert_eq!(window.state.downloads_shelf.selected_index(), Some(1));
    window.key(key(Key::Delete));
    settle(&mut window);
    let kept = other.downloads();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, ids[2]);
    other.remove_download(ids[2]).unwrap();
    settle(&mut window);
    assert_eq!(window.state.downloads_shelf.selected_index(), None);
}

#[test]
fn keyboard_selection_stays_visible_when_another_window_inserts_a_page_of_downloads() {
    let (mut window, other, tab) = shared_panel();
    for i in 0..3 {
        other.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Err(format!("Failure {i}")),
        );
    }
    settle(&mut window);
    window.key(key(Key::End));
    settle(&mut window);
    let chosen = other.download_index("").0[2].id;
    for i in 0..60 {
        other.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Err(format!("New {i}")),
        );
    }
    settle(&mut window);
    assert_eq!(window.state.downloads_shelf.selected_index(), Some(62));
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
    let [_, top, _, h] = window.presented("downloads-list").unwrap().0;
    let [_, y, _, height] = window
        .presented(&format!("download-row-{}", chosen.get()))
        .expect("the keyboard selection should still be mounted")
        .0;
    assert!(y >= top - 0.5 && y + height <= top + h + 0.5);
}

#[test]
fn removing_a_focused_action_in_another_window_returns_focus_to_the_nearest_row() {
    let (mut window, other, tab) = shared_panel();
    window.set_full_keyboard_access(true);
    for i in 0..4 {
        other.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Err(format!("Failure {i}")),
        );
    }
    settle(&mut window);
    let rows = other.download_index("").0;
    let remove = format!("download-action-{}-Remove from list", rows[2].id.get());
    window.update(|_, tx| tx.focus(&remove, true));
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some(remove.as_str()));
    other.remove_download(rows[2].id).unwrap();
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
    assert_eq!(window.state.downloads_shelf.selected_index(), Some(2));
    window.key(key(Key::Delete));
    settle(&mut window);
    assert!(other.downloads().iter().all(|item| item.id != rows[3].id));
}

#[test]
fn a_failed_screenshot_never_retries_the_page_as_a_download() {
    let (mut window, fake) = super::super::page_undo::window();
    window.poll = Some(crate::app::poll);
    settle(&mut window);
    let tab = window.state.browser.active_tab().unwrap().id();
    window.state.browser.take_screenshot(tab, false);
    fake.updates
        .send(crate::engine::Update::Screenshot(
            tab,
            Err("Disk full".into()),
        ))
        .unwrap();
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
    let id = window.state.browser.downloads()[0].id;
    let retry = format!("download-action-{}-Retry download", id.get());
    let offered = window.presented(&retry).is_some();
    window.key(key(Key::Enter));
    settle(&mut window);
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, crate::engine::Command::StartDownload(..)))
    );
    assert!(!offered);
    assert!(window.state.browser.retry_download(id).is_err());
    assert_eq!(window.state.browser.downloads()[0].id, id);
}

#[test]
fn opening_a_file_without_an_engine_explains_the_failure_after_dismissal() {
    let (mut window, other, tab) = shared_panel();
    other.add_saved_file(
        tab,
        elaris_core::context::ProfileId::DEFAULT,
        Ok("report.pdf".into()),
    );
    settle(&mut window);
    window.key(key(Key::Enter));
    settle(&mut window);
    assert!(!window.state.downloads_open);
    assert_eq!(
        focus(&window).as_deref(),
        Some(crate::ui::viewport::focus_key(&window.state.browser))
    );
    assert!(
        window
            .state
            .toasts
            .shown
            .iter()
            .any(|shown| shown.toast.message.contains("Could not open"))
    );
}

#[test]
fn a_finished_transfer_does_not_move_keyboard_focus_from_pause_to_an_unrelated_action() {
    use elaris_core::downloads::{DownloadId, Status, Update};
    let (mut window, fake) = super::super::page_undo::window();
    window.set_full_keyboard_access(true);
    window.poll = Some(crate::app::poll);
    let id = DownloadId::next().unwrap();
    let report = |status| {
        fake.updates
            .send(crate::engine::Update::Download(
                id,
                Update {
                    filename: "book.pdf".into(),
                    source_url: "https://example.com/book.pdf".into(),
                    destination: Some("book.pdf".into()),
                    status,
                    bytes_downloaded: 0,
                    total_bytes: None,
                    error: None,
                    private: false,
                    can_resume: true,
                    retrying: false,
                    announced: status == Status::Pending,
                    native_id: 1,
                },
                elaris_core::context::ContextKey::DEFAULT,
            ))
            .unwrap();
    };
    report(Status::Pending);
    settle(&mut window);
    window.update(crate::ui::toggle_downloads);
    settle(&mut window);
    let pause = format!("download-action-{}-Pause download", id.get());
    assert!(window.presented(&pause).is_none());
    report(Status::Downloading);
    settle(&mut window);
    window.update(|_, tx| tx.focus(&pause, true));
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some(pause.as_str()));
    report(Status::Failed);
    settle(&mut window);
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
    let retry = format!("download-action-{}-Retry download", id.get());
    assert!(window.presented(&retry).is_some());
    window.update(|state, _| state.set_ask_download_location(true));
    window.key(key(Key::Enter));
    settle(&mut window);
    assert_eq!(
        window.file_dialog().unwrap().1.file_name.as_deref(),
        Some("book.pdf")
    );
    window.resolve_file_dialog(None).unwrap();
    settle(&mut window);
    assert_eq!(
        window.state.browser.download(id).unwrap().status,
        Status::Failed
    );
    assert!(
        fake.commands
            .try_iter()
            .all(|command| !matches!(command, crate::engine::Command::StartDownload(..)))
    );
    window.key(key(Key::Enter));
    settle(&mut window);
    let path = std::path::PathBuf::from("/tmp/renamed.pdf");
    window.resolve_file_dialog(Some(path.clone())).unwrap();
    settle(&mut window);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        crate::engine::Command::StartDownload(_, request)
            if request.url == "https://example.com/book.pdf" && request.destination.as_ref() == Some(&path)
    )));
}

#[test]
fn removing_a_download_by_button_returns_the_keyboard_to_the_adjacent_row() {
    for index in [0, 1, 3] {
        let mut window = downloads();
        let (files, _) = window.state.browser.download_index("");
        let remove = format!("download-action-{}-Remove from list", files[index].id.get());
        let next = files[if index == 3 { 2 } else { index + 1 }].id;
        window.update(|_, tx| tx.focus(&remove, true));
        settle(&mut window);
        window.key(key(Key::Enter));
        settle(&mut window);
        assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
        assert_eq!(
            window.state.downloads_shelf.selected_index(),
            Some(index.min(2))
        );
        window.repeat_key(key(Key::Enter));
        settle(&mut window);
        assert_eq!(window.state.browser.downloads().len(), 3);
        window.key(key(Key::Delete));
        settle(&mut window);
        let files = window.state.browser.downloads();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|item| item.id != next));
    }
}

#[test]
fn holding_delete_never_removes_the_next_download() {
    let mut window = downloads();
    assert_eq!(focus(&window).as_deref(), Some("downloads-panel"));
    window.key(key(Key::Delete));
    settle(&mut window);
    assert_eq!(window.state.browser.downloads().len(), 3);
    window.repeat_key(key(Key::Delete));
    settle(&mut window);
    assert_eq!(window.state.browser.downloads().len(), 3);
    window.key(key(Key::Delete));
    settle(&mut window);
    assert_eq!(window.state.browser.downloads().len(), 2);
}

#[test]
fn home_and_end_move_the_highlight_in_both_panels() {
    let mut window = downloads();
    for (button, index) in [(Key::End, 3), (Key::Home, 0)] {
        window.key(key(button));
        settle(&mut window);
        assert_eq!(window.state.downloads_shelf.selected_index(), Some(index));
    }
    window.update(crate::ui::toggle_shortcut_cheatsheet);
    settle(&mut window);
    let last = crate::shortcuts::command_list().len() - 1;
    for (button, index) in [(Key::End, last), (Key::Home, 0)] {
        window.key(key(button));
        settle(&mut window);
        assert_eq!(window.state.shortcut_cheatsheet_selected, index);
        let [_, y, _, height] = window
            .presented(&format!("shortcut-row-{index}"))
            .unwrap()
            .0;
        let [_, top, _, h] = window.presented("shortcuts-list").unwrap().0;
        assert!(y >= top - 0.5 && y + height <= top + h + 0.5);
    }
    window.repeat_key(key(Key::Enter));
    settle(&mut window);
    assert!(window.state.shortcut_cheatsheet_open);
}

#[test]
fn a_saved_screenshot_does_not_queue_downloads_behind_another_panel() {
    for shortcut in [Shortcut::OpenShortcutCheatsheet, Shortcut::FocusOmnibox] {
        let (mut window, fake) = super::super::page_undo::window();
        window.poll = Some(crate::app::poll);
        settle(&mut window);
        let tab = window.state.browser.active_tab().unwrap().id();
        window.update(move |state, tx| dispatch(state, shortcut, tx));
        settle(&mut window);
        assert!(
            window.state.shortcut_cheatsheet_open || window.state.omnibox.open,
            "{shortcut:?}: {:?}",
            focus(&window)
        );
        window.state.browser.take_screenshot(tab, false);
        fake.updates
            .send(crate::engine::Update::Screenshot(
                tab,
                Ok("/tmp/capture.png".into()),
            ))
            .unwrap();
        settle(&mut window);
        assert_eq!(window.state.browser.downloads().len(), 1);
        assert!(!window.state.downloads_open, "{shortcut:?}");
        window.key(key(Key::Escape));
        settle(&mut window);
        assert!(window.presented("downloads-panel").is_none());
    }
}

#[test]
fn long_lists_leave_room_for_dismissing_the_panel_in_a_small_window() {
    for (key, shortcuts) in [("shortcuts-panel", true), ("downloads-panel", false)] {
        let mut state = AppState::new(Some("one.example"));
        let tab = state.browser.active_tab().unwrap().id();
        for index in 0..40 {
            state.browser.add_saved_file(
                tab,
                elaris_core::context::ProfileId::DEFAULT,
                Ok(format!("/tmp/{index}.png").into()),
            );
        }
        state.shortcut_cheatsheet_open = shortcuts;
        state.downloads_open = !shortcuts;
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (720.0, 360.0),
            elaris_ui::Env::default(),
        );
        runtime.frame(0.0);
        runtime.frame(1.0);
        let [x, y, w, h] = element_rect(&runtime, key).unwrap();
        let inset = crate::ui::theme::FIELD_PADDING;
        assert!(x >= inset && x + w <= 720.0 - inset, "{key}: {x} + {w}");
        assert!(y >= inset && y + h <= 360.0 - inset, "{key}: {y} + {h}");
        assert!(h >= crate::ui::theme::DOWNLOADS_HEADER_HEIGHT + 80.0);
    }
}

#[test]
fn switching_from_shortcuts_replaces_the_panel_instead_of_stacking_it() {
    for (command, key) in [
        (Shortcut::OpenDownloads, "downloads-panel"),
        (Shortcut::FocusOmnibox, "omnibox-panel"),
    ] {
        let mut ui = Runtime::new(
            AppState::new(Some("example.com")),
            crate::ui::view,
            (960.0, 640.0),
            Env::default(),
        );
        ui.frame(0.0);
        ui.update(|state, tx| dispatch(state, Shortcut::OpenShortcutCheatsheet, tx));
        ui.frame(1.0);
        assert!(ui.presented("shortcuts-panel").is_some());
        ui.update(move |state, tx| dispatch(state, command, tx));
        ui.frame(1.0);
        assert!(ui.presented(key).is_some(), "{key} should be visible");
        assert!(ui.presented("shortcuts-panel").is_none());
        ui.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        ui.frame(1.0);
        assert!(ui.presented(key).is_none());
        assert!(ui.presented("shortcuts-panel").is_none());
    }
}
