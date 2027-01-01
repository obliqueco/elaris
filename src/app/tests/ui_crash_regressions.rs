// SPDX-License-Identifier: GPL-3.0-only

use super::passkey_shots::{deliver, runtime as passkey_runtime, step};
use super::*;
use crate::app::BookmarkEditorOrigin;
use crate::browser::devtools::Panel;
use crate::engine::{Engine, TabUpdate};
use elaris::engine_api::FormPicker;
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime, Tx};

fn settle_frames(runtime: &mut Runtime<AppState>, count: usize) {
    for _ in 0..count {
        runtime.frame(0.016);
    }
}

fn type_letter(runtime: &mut Runtime<AppState>) {
    runtime.key(KeyEvent {
        key: Key::Text("a".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
}

#[test]
fn devtools_resize_drag_survives_closing_devtools_mid_drag() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    let mut runtime = Runtime::new(state, crate::ui::view, (1100.0, 640.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 5);

    let ([rx, ry, rw, rh], _) = runtime
        .presented("devtools-resize")
        .expect("devtools resize handle rendered");
    let (sx, sy) = (rx + rw / 2.0, ry + rh / 2.0);
    runtime.pointer_move(sx, sy);
    runtime.pointer_down(sx, sy);
    runtime.frame(0.016);
    for dx in [-40.0_f32, -80.0, -120.0] {
        runtime.pointer_move(sx + dx, sy);
        runtime.frame(0.016);
    }
    // Close DevTools without rebuilding the frame, then keep dragging and release.
    runtime.state.browser.toggle_devtools(id, false);
    runtime.pointer_move(sx - 160.0, sy);
    runtime.pointer_up(sx - 160.0, sy);
    settle_frames(&mut runtime, 4);
    assert!(runtime.state.browser.devtools_mut(id).is_none());
}

#[test]
fn devtools_picker_pointer_move_survives_closing_devtools_same_frame() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    state.browser.devtools_mut(id).unwrap().picking = true;
    let mut runtime = Runtime::new(state, crate::ui::view, (1100.0, 640.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 5);
    let pane_key = format!("web-pane-{}", id.raw());
    let ([px, py, pw, ph], _) = runtime.presented(&pane_key).expect("page pane rendered");
    runtime.pointer_move(px + pw * 0.4, py + ph * 0.4);
    // Close DevTools without rebuilding the frame before moving the pointer again.
    runtime.state.browser.toggle_devtools(id, false);
    runtime.pointer_move(px + pw * 0.5, py + ph * 0.5);
    runtime.frame(0.016);
    assert!(runtime.state.browser.devtools_mut(id).is_none());
}

#[test]
fn peek_backdrop_shift_drag_survives_closing_split_pane_mid_drag() {
    let mut state = AppState::new(Some("https://one.example/"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let first = state.browser.tabs()[0].id();
    let second = state.browser.open_tab("https://two.example/").unwrap();
    let third = state.browser.open_tab("https://three.example/").unwrap();
    state.set_split_view_limit(3);
    state.activate(first);
    state.browser.place_split(second, 1);
    state.browser.split_to_edge(third, false);
    state.browser.peek = Some(crate::browser::peek::PeekState {
        extension: None,
        page: Box::new(crate::tab::Tab::new(
            crate::tab::TabId::next(),
            "https://preview.example/".into(),
        )),
        source: first,
        origin: [120.0, 100.0],
    });
    let mut runtime = Runtime::new(state, crate::ui::view, (1200.0, 720.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 6);

    let ([rx, ry, rw, rh], _) = runtime
        .presented(&format!("web-pane-{}", third.raw()))
        .expect("third split pane rendered");
    let (sx, sy) = (rx + rw - 16.0, ry + rh - 16.0);
    runtime.physical_input(PhysicalInput::Modifiers(Mods {
        shift: true,
        ..Mods::default()
    }));
    runtime.frame(0.016);
    runtime.pointer_move(sx, sy);
    runtime.pointer_down(sx, sy);
    runtime.frame(0.016);
    // Close the dragged pane before the drag move reaches the stale backdrop.
    runtime.state.browser.close_tab(third);
    runtime.pointer_move(sx - 24.0, sy - 12.0);
    runtime.frame(0.016);
    runtime.pointer_up(sx - 24.0, sy - 12.0);
    runtime.physical_input(PhysicalInput::Modifiers(Mods::default()));
    runtime.frame(0.016);
    assert_eq!(
        runtime
            .state
            .browser
            .visible_tabs()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        [first, second]
    );
}

#[test]
fn page_dialog_input_survives_same_frame_dismissal() {
    let mut state = AppState::new(Some("elaris://about"));
    let id = state.browser.active_tab().unwrap().id();
    state
        .browser
        .page_mut(id)
        .unwrap()
        .update(TabUpdate::PageDialog(Some(
            elaris::engine_api::PageDialog {
                request_id: 1,
                kind: elaris::engine_api::PageDialogKind::Prompt,
                message: "Name?".into(),
                default_text: "old".into(),
            },
        )));
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    runtime.state.browser.page_mut(id).unwrap().page_dialog = None;
    runtime.key(KeyEvent {
        key: Key::Text("a".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    assert!(
        runtime
            .state
            .browser
            .page_mut(id)
            .unwrap()
            .page_dialog
            .is_none()
    );
}

#[test]
fn authentication_dialog_input_survives_same_frame_dismissal() {
    let mut state = AppState::new(Some("elaris://about"));
    let id = state.browser.active_tab().unwrap().id();
    state
        .browser
        .page_mut(id)
        .unwrap()
        .update(TabUpdate::Authentication(Some(
            elaris::engine_api::AuthenticationRequest {
                request_id: 1,
                origin: "https://accounts.example.com".into(),
                cross_site: false,
            },
        )));
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    let username = format!("authentication-{}-1-username", id.raw());
    runtime.update(|_, tx| tx.focus(username.clone(), false));
    runtime.frame(0.016);
    assert_eq!(runtime.presented_focus_key().unwrap(), "input");
    runtime.state.browser.page_mut(id).unwrap().authentication = None;
    runtime.key(KeyEvent {
        key: Key::Text("a".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    assert!(
        runtime
            .state
            .browser
            .page_mut(id)
            .unwrap()
            .authentication
            .is_none()
    );
}

#[test]
fn passkey_pin_input_survives_same_frame_dismissal() {
    let (mut runtime, tab) = passkey_runtime(false);
    deliver(
        &mut runtime,
        tab,
        0.0,
        Some(Some(step(
            1,
            r#""step":"pin","reason":"security_key_required","shortest":4"#,
        ))),
    );
    settle_frames(&mut runtime, 4);
    runtime.state.browser.page_mut(tab).unwrap().passkey = None;
    runtime.key(KeyEvent {
        key: Key::Text("1".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    assert!(
        runtime
            .state
            .browser
            .page_mut(tab)
            .unwrap()
            .passkey
            .is_none()
    );
}

#[test]
fn form_picker_input_survives_same_frame_dismissal() {
    let mut state = AppState::new(Some("elaris://about"));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let tab = state.browser.active_tab().unwrap().id();
    let mut polled = crate::browser::Polled::default();
    polled.form_pickers.push((
        tab,
        Some((
            1,
            FormPicker::Color {
                value: "#112233".into(),
            },
        )),
    ));
    crate::ui::form_picker::poll(&mut state, &mut polled, &mut Tx::default());
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    runtime.state.form_picker = None;
    runtime.key(KeyEvent {
        key: Key::Text("f".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    assert!(runtime.state.form_picker.is_none());
}

#[test]
fn space_editor_input_survives_same_frame_dismissal() {
    let state = AppState::new(Some("elaris://about"));
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    runtime.update(|state, tx| state.open_space_editor(None, tx));
    settle_frames(&mut runtime, 4);
    runtime.state.spaces_ui.editor = None;
    runtime.key(KeyEvent {
        key: Key::Text("w".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    assert!(runtime.state.spaces_ui.editor.is_none());
}

#[test]
fn container_editor_input_survives_same_frame_dismissal() {
    let mut state = AppState::new(Some("elaris://about"));
    state.container_editor = Some(crate::app::containers::ContainerEditor {
        profile: elaris_core::context::ProfileId::DEFAULT,
        id: None,
        copy_extensions: true,
        icon: None,
        url: None,
        name: elaris_ui::TextEdit::default(),
        color: elaris_core::appearance::AccentColor::Blue,
    });
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    assert_eq!(runtime.presented_focus_key().unwrap(), "container-name");
    runtime.state.container_editor = None;
    type_letter(&mut runtime);
}

#[test]
fn bookmark_editor_input_survives_same_frame_dismissal() {
    let state = AppState::new(Some("elaris://bookmarks"));
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Saved", "https://example.com/", 1)
        .unwrap();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.set_system_reduced_motion(true);
    settle_frames(&mut runtime, 4);
    for field in ["bookmark-editor-title", "bookmark-editor-url"] {
        runtime.state.edit_bookmark(id, BookmarkEditorOrigin::Page);
        settle_frames(&mut runtime, 4);
        runtime.update(|_, tx| tx.focus(field, true));
        runtime.frame(0.016);
        assert_eq!(runtime.presented_focus_key().unwrap(), field);
        runtime.state.bookmarks.editor = None;
        type_letter(&mut runtime);
    }
}

#[test]
fn devtools_fields_survive_closing_devtools_same_frame() {
    for (field, panel) in [
        ("devtools-prompt", Panel::Console),
        ("devtools-filter", Panel::Console),
        ("devtools-snippet", Panel::Sources),
    ] {
        let mut state = AppState::new(Some("https://example.com/"));
        let (engine, _fake) = Engine::fake();
        state.browser.connect(engine);
        let id = state.browser.active_tab().unwrap().id();
        state.browser.toggle_devtools(id, false);
        let tools = state.browser.devtools_mut(id).unwrap();
        tools.panel = panel;
        tools.scratch = true;
        let mut runtime =
            Runtime::new(state, crate::ui::view, (1100.0, 640.0), Env::new(true, 2.0));
        runtime.set_system_reduced_motion(true);
        settle_frames(&mut runtime, 4);
        runtime.update(|_, tx| tx.focus(field, true));
        runtime.frame(0.016);
        assert!(runtime.presented_focus_key().is_some(), "{field}");
        runtime.state.browser.toggle_devtools(id, false);
        for key in [Key::Up, Key::Enter] {
            runtime.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
        }
        type_letter(&mut runtime);
    }
}
