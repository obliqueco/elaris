// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[cfg(target_os = "macos")]
#[test]
fn sidebar_glass_scales_with_the_pressed_launcher() {
    let mut state = AppState::new(Some("elaris://settings/appearance"));
    state.settings.glass_enabled = false;
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.set_system_reduced_transparency(false);
    runtime.frame(0.0);
    runtime.frame(1.0);
    let key = "omnibox-launcher";
    let [x, y, w, h] = runtime.presented(key).unwrap().0;
    let width = runtime.capture_subtree_pixels(key).unwrap().size().0;
    runtime.pointer_move(x + w / 2.0, y + h / 2.0);
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    for _ in 0..30 {
        runtime.frame(1.0 / 120.0);
    }
    let pressed = runtime.capture_subtree_pixels(key).unwrap().size().0;
    assert!(pressed < width, "glass stayed at {pressed}/{width}");
    assert!((pressed as f32 - w * crate::ui::theme::PRESS_SCALE).abs() < 2.0);
}

#[cfg(target_os = "macos")]
#[test]
fn disabling_window_glass_keeps_the_address_and_downloads_glass() {
    let mut state = AppState::new(Some("elaris://settings/appearance"));
    state.settings.glass_enabled = true;
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.set_system_reduced_transparency(false);
    runtime.frame(0.0);
    runtime.update(|state, _| state.settings.glass_enabled = false);
    runtime.frame(1.0);
    runtime.frame(1.0);
    assert!(runtime.system_materials().is_empty());
    let address = runtime.capture_subtree_pixels("omnibox-launcher").unwrap();
    assert_eq!(address.rgba()[address.size().0 as usize / 2 * 4 + 3], 0);
    runtime.update(|state, _| state.downloads_open = true);
    runtime.frame(1.0);
    runtime.frame(1.0);
    let panel = element_rect(&runtime, "downloads-panel").unwrap();
    let materials = runtime.system_materials();
    assert_eq!(materials.len(), 1, "{materials:?}");
    assert_eq!(materials[0].material, elaris_ui::SystemMaterial::Glass);
    assert!((materials[0].rect[2] - panel[2]).abs() < 0.5);
    runtime.set_system_reduced_transparency(true);
    runtime.frame(1.0);
    let address = runtime.capture_subtree_pixels("omnibox-launcher").unwrap();
    assert!(address.rgba()[address.size().0 as usize / 2 * 4 + 3] > 0);
    assert!(runtime.system_materials().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn address_glass_respects_system_accessibility_preferences() {
    fn runtime(
        reduced_transparency: bool,
        collapsed_sidebar: bool,
        reveal_peek: bool,
        toolbar_address_bar: bool,
    ) -> Box<elaris_ui::Runtime<AppState>> {
        let mut state = AppState::new(Some("one.example"));
        state.settings.glass_enabled = true;
        state.settings.collapsed_toolbar = false;
        if toolbar_address_bar {
            state.settings.address_bar = elaris_core::settings::AddressBarPosition::Toolbar;
        }
        state.sidebar.collapsed = collapsed_sidebar;
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.set_system_reduced_transparency(reduced_transparency);
        runtime.frame(0.0);
        if collapsed_sidebar && reveal_peek {
            runtime.pointer_move(2.0, 320.0);
        }
        runtime.frame(1.0);
        runtime.frame(1.0);
        Box::new(runtime)
    }

    let glass = runtime(false, false, false, false);
    let address = element_rect(&glass, "omnibox-launcher").expect("sidebar address");
    assert!(glass.system_materials().iter().any(|material| {
        material.material == elaris_ui::SystemMaterial::Glass && material.rect == address
    }));

    let mut peeking = runtime(false, true, true, false);
    let sidebar_peek_alpha = peeking
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("sidebar-peek"))
        .expect("floating sidebar panel")
        .fill
        .a;
    let address = element_rect(&peeking, "omnibox-launcher").expect("floating sidebar address");
    let panel = element_rect(&peeking, "sidebar-peek").expect("floating sidebar panel");
    assert!(
        peeking.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == panel
        }),
        "floating sidebar uses a native Liquid Glass host"
    );
    assert!(
        !peeking.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == address
        }),
        "the peek panel owns the native material"
    );
    peeking.pointer_move(800.0, 320.0);
    peeking.frame(0.0);
    peeking.frame(crate::ui::theme::SIDEBAR_PEEK_KEEP);
    peeking.update_if(|state, tx| crate::ui::settle_sidebar_peek(state, tx.clock(), tx));
    peeking.frame(0.0);
    assert!(
        peeking.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass
                && material.rect == element_rect(&peeking, "sidebar-peek").expect("closing peek")
        }),
        "native glass stays mounted while the peek slides closed"
    );
    peeking.frame(1.0);
    peeking.frame(0.0);
    assert!(element_rect(&peeking, "sidebar-peek").is_none());
    assert!(
        !peeking
            .system_materials()
            .iter()
            .any(|material| { material.material == elaris_ui::SystemMaterial::Glass }),
        "native glass is released once the peek has fully closed"
    );

    let toolbar_peek = runtime(false, true, true, true);
    let toolbar_peek_alpha = toolbar_peek
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("sidebar-peek"))
        .expect("floating sidebar panel with toolbar address")
        .fill
        .a;
    assert!(
        toolbar_peek_alpha > sidebar_peek_alpha,
        "peek tint stays opaque when the toolbar owns the address bar: {toolbar_peek_alpha} vs {sidebar_peek_alpha}"
    );

    let closed = runtime(false, true, false, false);
    assert!(element_rect(&closed, "sidebar-peek").is_none());

    let reduced = runtime(true, false, false, false);
    assert!(element_rect(&reduced, "sidebar-address-glass").is_none());
    let address = element_rect(&reduced, "omnibox-launcher").expect("sidebar address");
    assert!(!reduced.system_materials().iter().any(|material| {
        material.material == elaris_ui::SystemMaterial::Glass && material.rect == address
    }));

    for (mut window, key) in [
        (glass, "omnibox-launcher"),
        (runtime(false, false, false, true), "toolbar-address-bar"),
        (runtime(false, true, true, false), "sidebar-peek"),
    ] {
        window.set_system_increased_contrast(true);
        settle(&mut window);
        let field = window
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .expect(key);
        assert_eq!(field.fill.a, 1.0, "{key}");
        assert!(!window.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass && material.rect == field.rect
        }));
    }
}

#[test]
fn glass_panels_yield_to_a_higher_dialog_and_recover_after_dismissal() {
    for key in ["omnibox-panel", "downloads-panel"] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.glass_enabled = true;
        if key == "downloads-panel" {
            state.downloads_open = true;
        } else {
            state.open_omnibox(crate::omnibox::Mode::New);
        }
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.set_system_reduced_transparency(false);
        for (frame, covered) in [false, true, false].into_iter().enumerate() {
            runtime.update(|state, _| state.quit_confirmation = covered);
            runtime.frame(frame as f64);
            let panel = element_rect(&runtime, key).expect("mounted panel");
            assert!(panel[2] > 0.0 && panel[3] > 0.0, "{key} must stay mounted");
            let glass = runtime.system_materials().iter().any(|material| {
                material.material == elaris_ui::SystemMaterial::Glass
                    && (material.rect[2] - panel[2]).abs() < 0.5
            });
            assert_eq!(
                glass,
                cfg!(target_os = "macos") && !covered,
                "{key} on frame {frame}"
            );
        }
    }
}
