// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn downloads_open_in_the_omnibox_panel_and_give_way_to_it() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(Some("one.example")),
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(element_rect(&runtime, "downloads-panel").is_none());
    assert!(element_rect(&runtime, "downloads-strip").is_none());

    runtime.update(|state, _| state.downloads_open = true);
    runtime.frame(1.0);
    let panel = element_rect(&runtime, "downloads-panel").expect("downloads panel");
    assert_eq!(panel[1], crate::ui::theme::OMNIBOX_TOP_OFFSET);
    assert!(element_rect(&runtime, "downloads-empty").is_some());
    assert_eq!(
        runtime
            .elements()
            .iter()
            .filter(|element| element.key.as_deref() == Some("downloads-panel"))
            .count(),
        1,
        "the panel content is mounted once"
    );

    runtime.update(|state, _| state.open_omnibox(crate::omnibox::Mode::New));
    runtime.frame(2.0);
    assert!(!runtime.state.downloads_open);
    assert!(element_rect(&runtime, "downloads-panel").is_none());
    assert!(element_rect(&runtime, "omnibox-panel").is_some());
}

#[test]
fn downloads_panel_escape_dismisses_and_preserves_history() {
    use elaris_ui::{Key, KeyEvent, Mods};

    let state = AppState::new(Some("one.example"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.add_saved_file(
        tab,
        elaris_core::context::ProfileId::DEFAULT,
        Ok(std::path::PathBuf::from("/tmp/one.png")),
    );
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(crate::ui::toggle_downloads);
    runtime.frame(1.0);
    let row = format!(
        "download-row-{}",
        runtime.state.browser.downloads()[0].id.get()
    );
    assert!(element_rect(&runtime, &row).is_some());

    runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    runtime.frame(2.0);
    assert!(!runtime.state.downloads_open);
    assert_eq!(runtime.state.browser.downloads().len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn downloads_reduced_scrim_still_dismisses_and_respects_reduced_transparency() {
    fn runtime(reduced_transparency: bool) -> elaris_ui::Runtime<AppState> {
        let mut state = AppState::new(Some("one.example"));
        state.settings.glass_enabled = true;
        state.downloads_open = true;
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.set_system_reduced_transparency(reduced_transparency);
        runtime.frame(0.0);
        runtime
    }

    let hosted_path = runtime(false);
    let panel = element_rect(&hosted_path, "downloads-panel").expect("panel");
    assert!(
        hosted_path.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass
                && (material.rect[2] - panel[2]).abs() < 0.5
        }),
        "native glass mode keeps the panel's themed material as its parent-pass fallback"
    );
    assert!(element_rect(&hosted_path, "downloads-scrim").is_some());

    let fallback_path = runtime(true);
    let panel = element_rect(&fallback_path, "downloads-panel").expect("panel");
    assert!(
        !fallback_path.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass
                && (material.rect[2] - panel[2]).abs() < 0.5
        }),
        "reduced transparency uses the opaque themed panel without a native material"
    );

    let mut dismiss = hosted_path;
    dismiss.pointer_down(480.0, 620.0);
    dismiss.pointer_up(480.0, 620.0);
    dismiss.frame(1.0);
    assert!(
        !dismiss.state.downloads_open,
        "outside dismissal does not depend on scrim opacity"
    );
}

#[test]
fn arrow_keys_move_the_downloads_selection() {
    use elaris_ui::{Key, KeyEvent, Mods};

    let state = AppState::new(Some("one.example"));
    let tab = state.browser.active_tab().unwrap().id();
    for name in ["one.png", "two.png"] {
        state.browser.add_saved_file(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            Ok(std::path::PathBuf::from(format!("/tmp/{name}"))),
        );
    }
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(crate::ui::toggle_downloads);
    runtime.frame(1.0);
    assert_eq!(runtime.state.downloads_shelf.selected_index(), Some(0));
    assert!(
        runtime.presented("downloads-highlight").is_none(),
        "selection paints on the row without a moving overlay"
    );

    runtime.key(KeyEvent {
        key: Key::Down,
        mods: Mods::default(),
    });
    runtime.frame(2.0);
    assert_eq!(runtime.state.downloads_shelf.selected_index(), Some(1));
    assert!(runtime.presented("downloads-highlight").is_none());

    runtime.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    runtime.frame(3.0);
    assert!(
        !runtime.state.downloads_open,
        "Return opens the selected file and closes the panel"
    );
}

#[test]
fn the_downloads_shelf_waits_for_the_pointer_to_reach_it() {
    let state = AppState::new(Some("one.example"));
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.add_saved_file(
        tab,
        elaris_core::context::ProfileId::DEFAULT,
        Ok(std::path::PathBuf::from("/tmp/one.png")),
    );
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let [x, y, width, height] = element_rect(&runtime, "downloads-button").unwrap();
    runtime.pointer_move(x + width / 2.0, y + height / 2.0);
    runtime.frame(1.0);
    let [sx, sy, sw, sh] = element_rect(&runtime, "downloads-strip").expect("hover shows it");

    // Crossing the gap above the button keeps it.
    runtime.pointer_move(x + width / 2.0, y - 2.0);
    runtime.frame(1.1);
    assert!(element_rect(&runtime, "downloads-strip").is_some());

    runtime.pointer_move(sx + sw / 2.0, sy + sh / 2.0);
    runtime.frame(3.0);
    runtime.update_if(|state, tx| crate::ui::settle_downloads_shelf(state, tx.clock(), tx));
    runtime.frame(3.0);
    assert!(
        element_rect(&runtime, "downloads-strip").is_some(),
        "the shelf stays while the pointer is on it"
    );

    runtime.pointer_move(sx + sw / 2.0, 20.0);
    runtime.frame(4.0);
    runtime.frame(5.0);
    assert!(element_rect(&runtime, "downloads-strip").is_none());
}

#[test]
fn downloads_can_reenter_during_exit_with_either_motion_preference() {
    for reduced in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        state.set_reduce_motion(reduced);
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.update(crate::ui::toggle_downloads);
        runtime.frame(0.011);
        runtime.update(crate::ui::toggle_downloads);
        runtime.frame(0.007);
        runtime.update(crate::ui::toggle_downloads);
        runtime.frame(0.023);
        runtime.frame(1.0);
        assert!(runtime.state.downloads_open);
        assert_eq!(
            runtime
                .elements()
                .iter()
                .filter(|element| { element.key.as_deref() == Some("downloads-panel") })
                .count(),
            1,
        );
        runtime.update(crate::ui::toggle_downloads);
        runtime.frame(1.0);
        assert!(element_rect(&runtime, "downloads-panel").is_none());
    }
}
