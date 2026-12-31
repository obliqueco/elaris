// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn a_floating_sidebar_skips_an_empty_dock_row_but_keeps_custom_controls() {
    use elaris_core::settings::ToolbarItem;

    let mut state = AppState::new(Some("one.example"));
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());
    assert!(element_rect(&runtime, "downloads-button").is_some());
    assert!(element_rect(&runtime, "toolbar-menu").is_some());
    assert!(element_rect(&runtime, "space-dock").is_none());
    assert!(element_rect(&runtime, "sidebar-bottom-controls").is_none());

    runtime.update(|state, _| state.settings.toolbar.end.push(ToolbarItem::History));
    settle(&mut runtime);
    assert!(element_rect(&runtime, "sidebar-bottom-controls").is_some());
    assert!(element_rect(&runtime, "toolbar-history").is_some());

    runtime.update(|state, _| state.settings.toolbar.end = vec![ToolbarItem::Spacer]);
    settle(&mut runtime);
    assert!(element_rect(&runtime, "sidebar-bottom-controls").is_some());
    assert!(element_rect(&runtime, "toolbar-spacer-end-0").is_some());

    runtime.update(|state, tx| {
        state.settings.toolbar.end.clear();
        state.open_toolbar_customize(tx);
    });
    settle(&mut runtime);
    assert!(element_rect(&runtime, "sidebar-bottom-controls").is_some());
    assert!(element_rect(&runtime, "toolbar-end-slot").is_some());
}

#[test]
fn the_space_menu_and_its_editor_hold_the_floating_sidebar_until_dismissal() {
    for side in [SidebarSide::Left, SidebarSide::Right] {
        let mut state = AppState::new(Some("elaris://settings"));
        state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        state.settings.sidebar_side = side;
        state.sidebar.collapsed = true;
        let mut runtime = peeking_runtime(state);
        click(&mut runtime, "space-actions");
        for editing in [false, true] {
            runtime.pointer_move(480.0, 320.0);
            settle_peek(&mut runtime, 0.0);
            settle_peek(&mut runtime, 0.3);
            assert!(
                element_rect(&runtime, "sidebar-peek").is_some(),
                "{side:?} editing={editing}"
            );
            if !editing {
                let edit = runtime
                    .elements()
                    .into_iter()
                    .find(|item| item.label.as_deref() == Some("Edit Space…"))
                    .unwrap();
                click(&mut runtime, edit.key.as_deref().unwrap());
            }
        }
        assert!(runtime.state.spaces_ui.editor.is_some());
        runtime.update(|state, _| state.dismiss_space_editor());
        settle_peek(&mut runtime, 0.0);
        settle_peek(&mut runtime, 0.3);
        assert!(element_rect(&runtime, "sidebar-peek").is_none());
    }
}

#[test]
fn new_space_from_the_floating_sidebar_shows_a_usable_creator() {
    let mut state = AppState::new(Some("elaris://settings"));
    state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.sidebar.collapsed = true;
    state.settings.sidebar_collapsed = true;
    let mut runtime = peeking_runtime(state);
    click(&mut runtime, "space-actions");
    let new_space = runtime
        .elements()
        .into_iter()
        .find(|item| item.label.as_deref() == Some("New Space…"))
        .unwrap();
    click(&mut runtime, new_space.key.as_deref().unwrap());
    assert!(runtime.state.making_space());
    assert!(runtime.presented("space-creator").is_some());
    assert!(runtime.state.sidebar.collapsed);
    assert!(runtime.state.settings.sidebar_collapsed);

    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("Reading".into()),
        mods: Mods::default(),
    });
    settle(&mut runtime);
    click(&mut runtime, "space-save");
    let browser = &runtime.state.browser;
    assert_eq!(
        browser.spaces().get(browser.active_space()).unwrap().name,
        "Reading"
    );
    assert!(!runtime.state.making_space());
}

#[test]
fn a_floating_sidebar_reveals_and_runs_its_address_buttons() {
    // A hidden toolbar floats the address with the sidebar; a kept one holds it in the toolbar.
    for kept_toolbar in [false, true] {
        for side in [SidebarSide::Left, SidebarSide::Right] {
            for button in ["bookmark-star", "copy-link", "site-controls"] {
                let mut state = AppState::new(Some("https://one.example/"));
                state.settings.sidebar_side = side;
                state.settings.collapsed_toolbar = kept_toolbar;
                state.settings.reduce_motion = true;
                state.sidebar.collapsed = true;
                assert_eq!(state.toolbar_address_bar(), kept_toolbar);
                assert_eq!(state.toolbar_hidden(), !kept_toolbar);
                let mut runtime = peeking_runtime(state);
                let case = format!("{button} kept_toolbar={kept_toolbar} {side:?}");
                assert!(element_rect(&runtime, "sidebar-peek").is_some(), "{case}");
                for key in ["bookmark-star", "copy-link", "site-controls"] {
                    assert!(element_rect(&runtime, key).is_some(), "{key}: {case}");
                }

                press_center(&mut runtime, button);
                let state = &runtime.state;
                match button {
                    "bookmark-star" => assert!(state.bookmarks.editor.is_some(), "{case}"),
                    "copy-link" => assert_eq!(
                        state
                            .toasts
                            .shown
                            .last()
                            .map(|shown| shown.toast.message.as_str()),
                        Some("Copied address"),
                        "{case}"
                    ),
                    _ => assert!(state.site_permissions_open, "{case}"),
                }
                assert!(element_rect(&runtime, button).is_some(), "{case}");
            }
        }
    }
}

#[test]
fn a_floating_sidebar_hides_its_address_buttons_once_the_pointer_leaves() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.settings.collapsed_toolbar = false;
    state.settings.reduce_motion = true;
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    assert!(element_rect(&runtime, "copy-link").is_some());

    // Still floating during its keep delay, but no longer under the pointer.
    runtime.pointer_move(800.0, 320.0);
    runtime.frame(0.05);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());
    assert!(element_rect(&runtime, "copy-link").is_none());
}

#[test]
fn a_bookmark_editor_keeps_its_floating_sidebar_anchor_past_the_hide_delay() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.settings.collapsed_toolbar = false;
    state.settings.reduce_motion = true;
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    press_center(&mut runtime, "bookmark-star");
    assert!(runtime.state.bookmarks.editor.is_some());
    runtime.pointer_move(800.0, 320.0);
    settle_peek(&mut runtime, 0.05);
    settle_peek(&mut runtime, 1.0);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());
    assert!(element_rect(&runtime, "bookmark-star").is_some());
}

#[test]
fn site_controls_keep_a_floating_sidebars_buttons_for_their_popover() {
    let mut state = AppState::new(Some("https://one.example/"));
    state.settings.collapsed_toolbar = false;
    state.settings.reduce_motion = true;
    state.sidebar.collapsed = true;
    let mut runtime = peeking_runtime(state);
    press_center(&mut runtime, "site-controls");
    assert!(runtime.state.site_permissions_open);

    runtime.pointer_move(800.0, 320.0);
    settle_peek(&mut runtime, 1.0);
    assert!(element_rect(&runtime, "sidebar-peek").is_some());
    assert!(element_rect(&runtime, "site-controls").is_some());
}

#[test]
fn zoom_hud_in_a_collapsed_sidebar_window_does_not_hold_the_sidebar_open() {
    let mut state = AppState::new(Some("https://example.org"));
    state.sidebar.collapsed = true;
    state.settings.collapsed_toolbar = false;
    let id = state.browser.active_tab().unwrap().id();
    state.zoom_menu = Some((id, crate::ui::ZoomAnchor::Hud));
    let mut runtime = peeking_runtime(state);
    assert!(element_rect(&runtime, "zoom-hud").is_some());
    runtime.pointer_move(800.0, 320.0);
    settle_peek(&mut runtime, 0.0);
    settle_peek(&mut runtime, 0.5);
    assert!(element_rect(&runtime, "sidebar-peek").is_none());
    assert!(element_rect(&runtime, "page-zoom-in").is_some());
}

#[test]
fn the_bookmarks_menu_holds_the_peeking_sidebar_open() {
    use elaris_core::settings::ToolbarArea::{End, Start};
    use elaris_core::settings::ToolbarItem::Bookmarks;

    for (kept_toolbar, area) in [(false, End), (false, Start), (true, End)] {
        let mut state = AppState::new(Some("https://one.example/"));
        state.settings.collapsed_toolbar = kept_toolbar;
        state.settings.reduce_motion = true;
        state.settings.toolbar.place(Bookmarks, None, (area, 1));
        state.sidebar.collapsed = true;
        let mut runtime = peeking_runtime(state);
        runtime.on_key = Some(crate::shortcuts::on_key);
        press_center(&mut runtime, "bookmarks-button");
        assert!(runtime.state.bookmarks.sidebar_menu);
        runtime.pointer_move(800.0, 320.0);
        settle_peek(&mut runtime, 0.05);
        settle_peek(&mut runtime, 1.0);
        assert!(
            element_rect(&runtime, "sidebar-peek").is_some(),
            "peeking sidebar closed while its bookmarks menu was open"
        );

        runtime.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: Mods::default(),
        });
        settle_peek(&mut runtime, 0.0);
        assert!(!runtime.state.bookmarks.sidebar_menu);
        settle_peek(&mut runtime, 0.2);
        assert!(element_rect(&runtime, "sidebar-peek").is_none());
    }
}

#[test]
fn the_fixed_toolbars_bookmarks_menu_lets_the_peeking_sidebar_close() {
    use elaris_core::settings::ToolbarArea::{End, Start};
    use elaris_core::settings::ToolbarItem::Bookmarks;

    for area in [Start, End] {
        let mut state = AppState::new(Some("https://one.example/"));
        state.settings.collapsed_toolbar = true;
        state.settings.reduce_motion = true;
        state.settings.toolbar.place(Bookmarks, None, (area, 1));
        state.settings.horizontal_toolbar.end.push(Bookmarks);
        state.sidebar.collapsed = true;
        let mut runtime = peeking_runtime(state);
        runtime.poll = Some(crate::ui::settle_sidebar_peek);
        runtime.pointer_move(800.0, 320.0);
        runtime.frame(0.05);
        assert!(runtime.state.sidebar.peeking);

        press_center(&mut runtime, "bookmarks-button");
        settle(&mut runtime);
        assert!(element_rect(&runtime, "sidebar-peek").is_none());
        assert!(runtime.presented("bookmarks-sidebar-menu-menu").is_some());
    }
}
