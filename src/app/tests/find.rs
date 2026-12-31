// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[cfg(feature = "ladybird-bridge")]
#[test]
fn active_find_controls_fit_beside_wide_devtools() {
    use crate::ui::{FIND_INPUT, theme};
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    state.browser.devtools_mut(id).unwrap().width = 800.0;
    let mut runtime = Runtime::new(state, crate::ui::view, (800.0, 640.0), Env::new(false, 2.0));
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    runtime.update(|state, tx| state.open_find(tx));
    settle(&mut runtime);
    runtime.key(KeyEvent {
        key: Key::Text("match".into()),
        mods: Default::default(),
    });
    settle(&mut runtime);
    assert_eq!(runtime.state.find_input.text, "match");

    let elements = runtime.elements();
    let get = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let [left, top, width, height] = get("find-bar").rect;
    let gap = get("devtools").rect[0] - left - width;
    assert!(width < 120.0, "expected a narrow bar, got {width}");
    assert!((gap - theme::FIND_INSET - runtime.state.page_inset()).abs() <= 1.0);
    assert!((left - runtime.state.sidebar.width - theme::FIND_INSET).abs() <= 1.0);
    assert!(get(FIND_INPUT).focused);
    assert!(get(FIND_INPUT).visible[2] >= theme::FIND_BUTTON);
    let count = get("find-result-count");
    assert_eq!(count.label.as_deref(), Some("Searching…"));
    let mut end = left;
    for key in [
        FIND_INPUT,
        "find-previous-button",
        "find-next-button",
        "find-close-button",
    ] {
        let [x, y, w, h] = get(key).rect;
        assert!(w >= theme::CLOSE_BUTTON && h > 0.0, "{key} collapsed");
        assert!(x >= end - 0.5 && x + w <= left + width + 0.5, "{key}");
        assert!(y >= top - 0.5 && y + h <= top + height + 0.5, "{key}");
        end = x + w;
    }
}

#[cfg(feature = "ladybird-bridge")]
#[test]
fn find_accepts_typing_and_escape_with_both_panels_docked() {
    use crate::ui::{FIND_INPUT, theme};
    use elaris_ui::{Env, Key, KeyEvent, Runtime};

    for (width, split, responsive) in [
        (1088.0, false, false),
        (800.0, true, true),
        (theme::WINDOW_MIN_SIZE.0, false, true),
    ] {
        let mut state = AppState::new(Some("https://one.example/"));
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let id = state.browser.active_tab().unwrap().id();
        if split {
            let second = state.browser.open_tab("https://two.example/").unwrap();
            state.activate(id);
            state.place_split_tab(second, 1);
            state.activate(id);
        }
        state.browser.toggle_devtools(id, false);
        state.browser.devtools_mut(id).unwrap().responsive.enabled = responsive;
        fake.updates
            .send(crate::engine::Update::ExtensionSidebarOpen(
                id,
                1,
                "Notes".into(),
            ))
            .unwrap();
        let mut runtime =
            Runtime::new(state, crate::ui::view, (width, 640.0), Env::new(false, 2.0));
        runtime.poll = Some(crate::app::poll);
        runtime.set_system_reduced_motion(true);
        settle(&mut runtime);
        let pane = format!("web-pane-{}", id.raw());
        let before = runtime.presented(&pane).unwrap().0;
        runtime.update(|state, tx| state.open_find(tx));
        settle(&mut runtime);

        let [px, _, pw, _] = before;
        assert_eq!(runtime.presented(&pane).unwrap().0, before);
        let [x, _, w, _] = runtime.presented("find-bar").unwrap().0;
        assert!(x >= px - 0.5 && x + w <= px + pw + 0.5);
        for key in ["devtools", "extension-sidebar"] {
            assert!(x + w <= runtime.presented(key).unwrap().0[0]);
        }
        assert_eq!(runtime.presented_focus_key(), Some(FIND_INPUT));
        let [ix, _, iw, ih] = runtime.presented(FIND_INPUT).unwrap().0;
        let [cx, _, cw, ch] = runtime.presented("find-close-button").unwrap().0;
        assert!(iw >= theme::FIND_BUTTON && ih > 0.0);
        assert!(cw >= theme::CLOSE_BUTTON && ch > 0.0);
        assert!(ix >= x && ix + iw <= cx && cx + cw <= x + w);

        runtime.key(KeyEvent {
            key: Key::Text("match".into()),
            mods: Default::default(),
        });
        settle(&mut runtime);
        assert_eq!(runtime.state.find_input.text, "match");
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        settle(&mut runtime);
        assert!(!runtime.state.find_open);
        assert_eq!(runtime.presented(&pane).unwrap().0, before);
    }
}

#[test]
fn find_bar_tracks_a_narrow_page_and_fades_in_place_on_close() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("example.com"));
    state.sidebar.collapsed = true;
    let mut runtime = Runtime::new(state, crate::ui::view, (420.0, 360.0), Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.update(|state, tx| state.open_find(tx));
    runtime.frame(1.0 / 120.0);

    let elements = runtime.elements();
    let page = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(crate::ui::VIEWPORT))
        .expect("page viewport is rendered");
    let bar = elements
        .iter()
        .find(|element| element.key.as_deref() == Some("find-bar"))
        .expect("find bar is rendered");
    assert!(bar.rect[0] >= page.rect[0]);
    assert!(bar.rect[0] + bar.rect[2] <= page.rect[0] + page.rect[2]);
    assert!(bar.opacity < 1.0, "opening should fade in");
    #[cfg(feature = "ladybird-bridge")]
    assert!(elements.iter().any(|element| {
        element.focused && element.key.as_deref() == Some(crate::ui::FIND_INPUT)
    }));

    let resting_rect = bar.target;
    runtime.frame(1.0);
    runtime.update(|state, tx| state.close_find(tx));
    runtime.frame(1.0 / 60.0);
    let closing = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("find-bar"))
        .expect("closing bar remains for its exit transition");
    assert!(closing.exiting);
    assert_eq!(closing.rect, resting_rect);
    assert!(closing.opacity < 1.0, "closing should fade out");
    runtime.frame(1.0);
    assert!(
        !runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("find-bar") && !element.exiting)
    );
}
#[test]
fn find_bar_reduced_motion_lands_and_closes_without_transition() {
    use elaris_ui::{Env, Runtime};

    let mut runtime = Runtime::new(
        AppState::new(Some("example.com")),
        crate::ui::view,
        (960.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    runtime.update(|state, tx| state.open_find(tx));
    runtime.frame(1.0 / 60.0);
    let bar = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("find-bar"))
        .expect("find bar is rendered");
    assert_eq!(bar.rect, bar.target);
    assert_eq!(bar.opacity, 1.0);

    runtime.update(|state, tx| state.close_find(tx));
    runtime.frame(1.0);
    assert!(
        !runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("find-bar") && !element.exiting)
    );
}
#[test]
fn find_queries_follow_tabs_and_a_closed_tab_cannot_seed_another() {
    let mut state = AppState::new(Some("first.example"));
    let first = state.browser.active_tab().unwrap().id();
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let second = state.browser.open_tab("second.example").unwrap();
    state.open_find(&mut Tx::default());
    state.find_input.replace_text("alpha");
    state.find_input_changed();
    assert_eq!(state.browser.tab(first).unwrap().find.query, "alpha");

    state.activate(second);
    assert!(state.find_input.text.is_empty());
    state.find_input.replace_text("beta");
    state.find_input_changed();
    assert_eq!(state.browser.tab(second).unwrap().find.query, "beta");

    state.activate(first);
    assert_eq!(state.find_input.text, "alpha");
    state.close(first);
    assert_eq!(state.browser.active_tab().unwrap().id(), second);
    assert_eq!(state.find_input.text, "beta");
    assert_eq!(state.browser.tab(second).unwrap().find.query, "beta");
}
#[cfg(feature = "ladybird-bridge")]
#[test]
fn find_shortcuts_buttons_and_escape_keep_input_focus_and_route_to_the_active_tab() {
    use crate::engine::{Command, ViewCommand};
    use elaris_ui::{Key, KeyEvent, Mods, Runtime};

    let state = AppState::new(Some("example.com"));
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = crate::engine::Engine::fake();
    let mut state = state;
    state.browser.connect(engine);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);

    runtime.update(|state, tx| {
        crate::shortcuts::on_key(
            state,
            &KeyEvent {
                key: Key::Command('f'),
                mods: Mods {
                    cmd: true,
                    ..Mods::default()
                },
            },
            tx,
        );
    });
    runtime.frame(0.3);
    assert!(runtime.state.find_open);
    assert!(runtime.elements().iter().any(|element| {
        element.focused && element.key.as_deref() == Some(crate::ui::FIND_INPUT)
    }));
    let _ = fake.commands.try_iter().collect::<Vec<_>>();

    runtime.key(KeyEvent {
        key: Key::Text("match".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.find_input.text, "match");
    let commands = fake.commands.try_iter().collect::<Vec<_>>();
    assert!(commands.iter().any(|command| matches!(command,
        Command::View(id, ViewCommand::Find { query, .. }) if *id == tab && query == "match"
    )));

    for (key, shift, expected_previous) in [
        (Key::Enter, false, false),
        (Key::Enter, true, true),
        (Key::Command('g'), false, false),
        (Key::Command('G'), true, true),
    ] {
        let command = matches!(&key, Key::Command(_));
        runtime.key(KeyEvent {
            key,
            mods: Mods {
                cmd: command,
                shift,
                ..Mods::default()
            },
        });
        runtime.frame(0.0);
        let commands = fake.commands.try_iter().collect::<Vec<_>>();
        let has_next = commands.iter().any(|command| {
            matches!(command,
                Command::View(id, ViewCommand::FindNext { .. }) if *id == tab
            )
        });
        let has_previous = commands.iter().any(|command| {
            matches!(command,
                Command::View(id, ViewCommand::FindPrevious { .. }) if *id == tab
            )
        });
        assert_eq!(has_next, !expected_previous);
        assert_eq!(has_previous, expected_previous);
    }

    for (button_key, expected_previous) in
        [("find-previous-button", true), ("find-next-button", false)]
    {
        let button = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(button_key))
            .expect("find navigation button is rendered");
        let point = [
            button.rect[0] + button.rect[2] / 2.0,
            button.rect[1] + button.rect[3] / 2.0,
        ];
        runtime.pointer_down(point[0], point[1]);
        runtime.frame(0.0);
        runtime.pointer_up(point[0], point[1]);
        runtime.frame(0.0);
        let focused = runtime
            .elements()
            .into_iter()
            .filter(|element| element.focused)
            .map(|element| (element.key, element.label))
            .collect::<Vec<_>>();
        assert!(
            runtime.elements().iter().any(|element| {
                element.focused && element.key.as_deref() == Some(crate::ui::FIND_INPUT)
            }),
            "focused elements after {button_key}: {focused:?}"
        );
        let commands = fake.commands.try_iter().collect::<Vec<_>>();
        let has_next = commands.iter().any(|command| {
            matches!(command,
                Command::View(id, ViewCommand::FindNext { .. }) if *id == tab
            )
        });
        let has_previous = commands.iter().any(|command| {
            matches!(command,
                Command::View(id, ViewCommand::FindPrevious { .. }) if *id == tab
            )
        });
        assert_eq!(has_next, !expected_previous);
        assert_eq!(has_previous, expected_previous);
    }

    runtime.state.find_input.anchor = 2;
    runtime.state.find_input.focus = 2;
    runtime.key(KeyEvent {
        key: Key::Command('f'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state.find_input.anchor, 0);
    assert_eq!(runtime.state.find_input.focus, "match".len());

    runtime.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    runtime.frame(0.0);
    assert!(!runtime.state.find_open);
    assert!(
        runtime.elements().iter().any(|element| {
            element.focused && element.key.as_deref() == Some(crate::ui::VIEWPORT)
        })
    );
    assert!(fake.commands.try_iter().any(|command| matches!(command,
        Command::View(id, ViewCommand::FindEnd) if id == tab
    )));
}

#[test]
fn find_bar_clears_docked_devtools_in_normal_and_responsive_modes() {
    use elaris_ui::{Env, Runtime};

    for dark in [true, false] {
        for responsive in [false, true] {
            let mut state = AppState::new(Some("https://example.com/"));
            let (engine, _fake) = crate::engine::Engine::fake();
            state.browser.connect(engine);
            let id = state.browser.active_tab().unwrap().id();
            state.browser.toggle_devtools(id, false);
            let tools = state.browser.devtools_mut(id).unwrap();
            tools.width = 800.0;
            tools.responsive.enabled = responsive;
            let mut runtime =
                Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::new(dark, 2.0));
            runtime.poll = Some(crate::app::poll);
            runtime.set_system_reduced_motion(true);
            for _ in 0..4 {
                runtime.frame(0.016);
            }
            runtime.update(|state, tx| state.open_find(tx));
            for _ in 0..6 {
                runtime.frame(0.016);
            }
            let ([dx, ..], _) = runtime.presented("devtools").expect("devtools rendered");
            let ([fx, _, fw, _], _) = runtime.presented("find-bar").expect("find bar rendered");
            let gap = dx - (fx + fw);
            let expected = crate::ui::theme::FIND_INSET + runtime.state.page_inset();
            let theme = if dark { "dark" } else { "light" };
            assert!(
                gap >= 0.0 && (gap - expected).abs() <= 1.0,
                "find bar gap {gap} to devtools in responsive={responsive} {theme}, expected {expected}"
            );
        }
    }
}

#[test]
fn docked_devtools_keep_split_find_and_zoom_inside_the_focused_pane() {
    check_split_find_and_zoom(1100.0, false);
    check_split_find_and_zoom(crate::ui::theme::WINDOW_MIN_SIZE.0, true);
}

fn check_split_find_and_zoom(width: f32, both_docks: bool) {
    use crate::ui::theme;
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("https://one.example/"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("https://two.example/").unwrap();
    state.activate(first);
    state.place_split_tab(second, 1);
    state.activate(first);
    state.browser.toggle_devtools(first, false);
    state.browser.devtools_mut(first).unwrap().width = 400.0;
    if both_docks {
        state.sidebar.width = theme::SIDEBAR_MAX_WIDTH;
        fake.updates
            .send(crate::engine::Update::ExtensionSidebarOpen(
                first,
                1,
                "Notes".into(),
            ))
            .unwrap();
    }
    state.change_page_zoom(first, 10);
    let mut runtime = Runtime::new(state, crate::ui::view, (width, 640.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    for _ in 0..4 {
        runtime.frame(0.016);
    }
    runtime.update(|state, tx| state.open_find(tx));
    for _ in 0..8 {
        runtime.frame(0.016);
    }
    let ([px, _, pw, _], _) = runtime
        .presented(&format!("web-pane-{}", first.raw()))
        .expect("focused pane rendered");
    let ([dx, ..], _) = runtime.presented("devtools").expect("devtools rendered");
    let ([fx, fy, fw, fh], _) = runtime.presented("find-bar").expect("find bar rendered");
    let ([zx, zy, zw, _], _) = runtime.presented("zoom-hud").expect("zoom hud rendered");
    if both_docks {
        assert!((fx + fw - (px + pw)).abs() <= 1.0);
    }
    assert!((zy - (fy + fh) - theme::FIND_INSET).abs() <= 1.0);
    assert!(
        fx + fw <= dx && fx >= px && fx + fw <= px + pw + 1.0,
        "find bar {fx}..{} strayed from focused pane {px}..{} or into devtools at {dx}",
        fx + fw,
        px + pw
    );
    assert!(
        (zx + zw - (fx + fw)).abs() <= 1.0 && zx >= px && zx + zw <= px + pw + 1.0,
        "zoom hud {zx}..{} did not follow find bar and focused pane {px}..{}",
        zx + zw,
        px + pw
    );
}

#[test]
fn permission_prompt_clears_docked_devtools() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("https://one.example/"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.toggle_devtools(id, false);
    state.browser.devtools_mut(id).unwrap().width = 800.0;
    state.browser.tab_mut(id).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: "https://one.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let mut runtime = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    for _ in 0..4 {
        runtime.frame(0.016);
    }
    let ([dx, ..], _) = runtime.presented("devtools").expect("devtools rendered");
    let ([cx, _, cw, _], _) = runtime
        .presented("website-permission")
        .expect("permission prompt rendered");
    assert!(
        cx + cw <= dx + 0.5,
        "permission prompt right edge ({}) overlapped devtools at {dx}",
        cx + cw
    );
}

#[test]
fn docked_extension_sidebar_keeps_find_bar_and_permission_prompt_out() {
    use elaris_ui::{Env, Runtime};

    let mut state = AppState::new(Some("https://one.example/"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    fake.updates
        .send(crate::engine::Update::ExtensionSidebarOpen(
            id,
            1,
            "Notes".into(),
        ))
        .unwrap();
    state.browser.tab_mut(id).unwrap().permission_prompt =
        Some(std::sync::Arc::new(elaris::engine_api::PermissionPrompt {
            request_id: 1,
            origin: "https://one.example".into(),
            requesting_origin: "https://one.example".into(),
            key: "camera".into(),
            os_denied: false,
        }));
    let mut runtime = Runtime::new(state, crate::ui::view, (1000.0, 640.0), Env::new(true, 2.0));
    runtime.poll = Some(crate::app::poll);
    runtime.set_system_reduced_motion(true);
    for _ in 0..4 {
        runtime.frame(0.016);
    }
    let allow_focusable = |runtime: &Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "button" && e.label.as_deref() == Some("Always allow") && !e.exiting
            })
            .expect("permission choice rendered")
            .focusable
    };
    runtime.frame(crate::ui::theme::PERMISSION_PROMPT_ARM_SECONDS);
    assert!(allow_focusable(&runtime));
    runtime.update(|state, tx| state.open_find(tx));
    for _ in 0..8 {
        runtime.frame(0.016);
    }
    let ([sx, ..], _) = runtime
        .presented("extension-sidebar")
        .expect("extension sidebar rendered");
    let ([cx, cy, cw, ch], _) = runtime
        .presented("website-permission")
        .expect("permission prompt rendered");
    let ([fx, fy, fw, fh], _) = runtime.presented("find-bar").expect("find bar rendered");
    assert!(
        cx + cw <= sx + 0.5,
        "permission prompt right edge ({}) overlapped extension sidebar at {sx}",
        cx + cw
    );
    assert!(
        fx + fw <= sx + 0.5,
        "find bar right edge ({}) overlapped extension sidebar at {sx}",
        fx + fw
    );
    assert!(
        cy >= fy + fh && ch > 0.0 && cy + ch <= 640.0,
        "permission prompt {cy}..{} must fit below Find ending at {}",
        cy + ch,
        fy + fh
    );
    assert!(!allow_focusable(&runtime));
    runtime.frame(crate::ui::theme::PERMISSION_PROMPT_ARM_SECONDS);
    assert!(allow_focusable(&runtime));
}
