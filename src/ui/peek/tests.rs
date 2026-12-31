// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Key, KeyEvent, Mods, Runtime};

use super::*;
use crate::engine::{Engine, FakeEngine, Update};
use crate::tab::TabId;
use crate::ui::viewport;

const TARGET: &str = "https://preview.example/";

fn window(reduced: bool) -> (Runtime<AppState>, FakeEngine, TabId) {
    let mut state = AppState::new(Some("source.example"));
    let source = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut window = Runtime::new(
        state,
        crate::ui::view,
        (1080.0, 720.0),
        Env::new(false, 1.0),
    );
    window.on_key = Some(crate::shortcuts::on_key);
    window.set_system_reduced_motion(reduced);
    window.frame(0.0);
    window.frame(0.016);
    (window, fake, source)
}

fn open(window: &mut Runtime<AppState>, fake: &FakeEngine, source: TabId, time: f64) -> String {
    fake.updates
        .send(Update::Peek(source, TARGET.into(), 1))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, time, tx));
    window.frame(0.01);
    let id = window.state.browser.peek.as_ref().unwrap().page.id();
    format!("peek-panel-{}", id.raw())
}

#[test]
fn keyboard_peek_loads_an_address_and_promotes_the_live_page() {
    let (mut window, fake, source) = window(true);
    let chord = |alt| KeyEvent {
        key: Key::Command('p'),
        mods: Mods {
            cmd: true,
            alt,
            ..Default::default()
        },
    };
    window.key(chord(false));
    window.frame(0.016);
    assert_eq!(window.state.omnibox.mode, crate::omnibox::Mode::Peek);
    for key in [Key::Text(TARGET.into()), Key::Enter] {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        window.frame(0.016);
    }
    let preview = window.state.browser.peek.as_ref().unwrap().page.id();
    assert_eq!(window.state.browser.active_tab().unwrap().id(), source);
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.focused && el.key.as_deref() == Some(PAGE))
    );
    assert!(fake.commands.try_iter().any(|cmd| matches!(cmd,
        crate::engine::Command::View(id, crate::engine::ViewCommand::Load(url)) if id == preview && url == TARGET
    )));
    window.key(chord(true));
    window.frame(0.016);
    assert!(window.state.browser.peek.is_none());
    assert_eq!(window.state.browser.active_tab().unwrap().id(), preview);
}

#[test]
fn panel_tracks_content_and_escape_restores_page_focus() {
    let (mut window, fake, source) = window(false);
    let key = open(&mut window, &fake, source, 0.01);
    let opening = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    assert!(opening.rect[2] > 0.15 * opening.target[2]);
    assert!(opening.rect[2] < 0.25 * opening.target[2]);
    assert!(opening.rect[3] > 0.15 * opening.target[3]);
    assert!(opening.rect[3] < 0.25 * opening.target[3]);
    assert!(opening.opacity < 0.5);
    window.update_if(|state, tx| crate::app::poll(state, 0.09, tx));
    window.frame(0.016);
    let expanding = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.36, tx));
    window.frame(0.016);
    let rebound = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    window.frame(1.0);
    let settled = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    let [x, y, w, h] = window.state.split_rect;
    assert!((settled.rect[0] + settled.rect[2] / 2.0 - (x + w / 2.0)).abs() < 0.05);
    assert!(expanding.rect[2] > opening.rect[2] && expanding.rect[2] < settled.rect[2]);
    assert!(expanding.rect[3] > opening.rect[3] && expanding.rect[3] < settled.rect[3]);
    assert!(rebound.rect[2] <= settled.rect[2] + 0.05);
    assert!(settled.rect[1] < y);
    assert!(settled.rect[2] < w);
    assert!(settled.rect[3] > h);
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.focused && el.key.as_deref() == Some(PAGE))
    );
    let origin = [80.0, 120.0];
    window.state.browser.peek.as_mut().unwrap().origin = origin;
    window.key(KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Mods::default(),
    });
    window.frame(0.01);
    assert!(window.state.browser.peek.is_none());
    let at_dismissal = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    assert!((at_dismissal.rect[2] - settled.rect[2]).abs() < 0.05);
    window.update_if(|state, tx| crate::app::poll(state, 2.0, tx));
    window.update_if(|state, tx| crate::app::poll(state, 2.18, tx));
    window.frame(0.016);
    let shrinking = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key.as_str()))
        .unwrap();
    assert!(shrinking.rect[2] < at_dismissal.rect[2]);
    assert!(shrinking.rect[2] > settled.rect[2] * 0.9);
    assert!(shrinking.opacity < 0.25);
    let [sx, sy, sw, sh] = shrinking.rect;
    let [dx, dy, dw, dh] = at_dismissal.rect;
    assert!((sx + sw / 2.0 - (dx + dw / 2.0)).abs() < 0.05);
    assert!((sy + sh / 2.0 - (dy + dh / 2.0)).abs() < 0.05);
    window.update_if(|state, tx| crate::app::poll(state, 2.25, tx));
    window.frame(0.016);
    assert!(
        !window
            .elements()
            .iter()
            .any(|el| el.key.as_deref() == Some(key.as_str()))
    );
    assert!(
        window.elements().iter().any(|el| el.focused
            && el.key.as_deref() == Some(viewport::focus_key(&window.state.browser)))
    );
}

#[test]
fn reduced_motion_keeps_the_panel_in_place_and_outside_click_dismisses() {
    let (mut window, fake, source) = window(true);
    let key = open(&mut window, &fake, source, 0.01);
    let panel = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(&key))
        .unwrap();
    assert!(
        panel
            .rect
            .into_iter()
            .zip(panel.target)
            .all(|(drawn, target)| (drawn - target).abs() < 0.05)
    );
    assert!(panel.opacity < 1.0);
    window.pointer_down(24.0, 160.0);
    window.pointer_up(24.0, 160.0);
    window.frame(0.05);
    assert!(window.state.browser.peek.is_none());
    assert_eq!(window.state.browser.tabs().len(), 1);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), source);
}

#[test]
fn open_in_tab_expands_into_the_viewport_before_transferring_the_live_page() {
    let (mut window, fake, source) = window(false);
    let key = open(&mut window, &fake, source, 0.01);
    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    window.frame(1.0);
    let get_rect = |window: &Runtime<AppState>, key: &str| {
        window
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let start = get_rect(&window, &key);
    let id = window.state.browser.peek.as_ref().unwrap().page.id();
    let [x, y, w, h] = get_rect(&window, "peek-open-tab");
    let [x, y] = [x + w / 2.0, y + h / 2.0];
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.016);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), source);
    assert!((get_rect(&window, &key)[2] - start[2]).abs() < 0.05);
    window.update_if(|state, tx| crate::app::poll(state, 2.0, tx));
    window.update_if(|state, tx| crate::app::poll(state, 2.12, tx));
    window.frame(0.016);
    let midway = get_rect(&window, &key);
    let area = window.state.split_rect;
    assert!(midway[0] < start[0] && midway[0] > area[0]);
    assert!(midway[2] > start[2] && midway[2] < area[2]);
    assert!(midway[1] > start[1] && midway[1] < area[1]);
    assert!(midway[3] < start[3] && midway[3] > area[3]);

    window.update_if(|state, tx| crate::app::poll(state, 2.25, tx));
    window.frame(0.016);
    assert!(window.state.browser.peek.is_none());
    assert_eq!(window.state.browser.active_tab().unwrap().id(), id);
    // The page behind Peek springs back to full size.
    for _ in 0..60 {
        window.frame(0.016);
    }
    let viewport = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(viewport::focus_key(&window.state.browser)))
        .unwrap();
    assert!(viewport.focused);
    assert_eq!(viewport.rect, area);
}

#[test]
fn detached_button_promotes_to_the_right_split_pane() {
    let (mut window, fake, source) = window(false);
    let panel_key = open(&mut window, &fake, source, 0.01);
    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    window.frame(1.0);
    let [x, y, w, h] = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("peek-open-split"))
        .unwrap()
        .rect;
    let panel = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(panel_key.as_str()))
        .unwrap();
    assert!(x >= panel.rect[0] + panel.rect[2] + peek::ACTION_GAP - 0.05);
    let close = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("peek-close"))
        .unwrap();
    assert!((close.rect[1] - panel.rect[1]).abs() < 0.05);
    let id = window.state.browser.peek.as_ref().unwrap().page.id();
    let [px, py] = [x + w / 2.0, y + h / 2.0];
    window.pointer_down(px, py);
    window.pointer_up(px, py);
    window.frame(0.01);
    assert_eq!(window.state.browser.visible_tabs(), [Some(source), None]);
    window.update_if(|state, tx| crate::app::poll(state, 2.0, tx));
    window.update_if(|state, tx| crate::app::poll(state, 2.12, tx));
    window.frame(0.016);
    let moving = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(panel_key.as_str()))
        .unwrap()
        .rect;
    assert!(moving[0] > panel.rect[0] && moving[2] < panel.rect[2]);
    window.update_if(|state, tx| crate::app::poll(state, 2.25, tx));
    window.frame(0.016);
    assert!(window.state.browser.peek.is_none());
    assert_eq!(
        window.state.browser.visible_tabs(),
        [Some(source), Some(id)]
    );
}

/// A split with a pinned tab, on screen or brought back after being parked, opens Peek from
/// either pane and both actions take the preview.
#[test]
fn peek_opens_and_acts_from_either_pane_of_a_split_with_a_pinned_tab() {
    for pinned_left in [true, false] {
        for parked in [false, true] {
            for pane in [0, 1] {
                for button in ["peek-open-tab", "peek-open-split"] {
                    let case = format!(
                        "pinned_left={pinned_left} parked={parked} pane={pane} button={button}"
                    );
                    let (mut window, fake, first) = window(false);
                    let second = window.state.browser.open_tab("other.example").unwrap();
                    let third = window.state.browser.open_tab("third.example").unwrap();
                    let pinned = if pinned_left { first } else { second };
                    window
                        .state
                        .browser
                        .move_tab_to(pinned, crate::tab::TabSection::Pinned, 0)
                        .unwrap();
                    window.state.activate(first);
                    window.state.place_split_tab(second, 1);
                    assert_eq!(
                        window.state.browser.visible_tabs(),
                        [Some(first), Some(second)],
                        "{case}"
                    );
                    if parked {
                        window.state.browser.park_split();
                        window.state.activate(third);
                    }
                    let source = [first, second][pane];
                    window.state.activate(source);
                    window.frame(0.016);
                    assert_eq!(
                        window.state.browser.visible_tabs(),
                        [Some(first), Some(second)],
                        "{case}"
                    );
                    open(&mut window, &fake, source, 0.01);
                    let preview = window.state.browser.peek.as_ref().unwrap().page.id();
                    window.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
                    window.frame(1.0);
                    let [x, y, w, h] = window
                        .elements()
                        .into_iter()
                        .find(|el| el.key.as_deref() == Some(button))
                        .unwrap_or_else(|| panic!("no {button}: {case}"))
                        .rect;
                    window.pointer_down(x + w / 2.0, y + h / 2.0);
                    window.pointer_up(x + w / 2.0, y + h / 2.0);
                    window.frame(0.01);
                    window.update_if(|state, tx| crate::app::poll(state, 2.0, tx));
                    window.update_if(|state, tx| crate::app::poll(state, 2.25, tx));
                    window.frame(0.016);
                    assert!(window.state.browser.peek.is_none(), "{case}");
                    assert_eq!(
                        window.state.browser.active_tab().map(|tab| tab.id()),
                        Some(preview),
                        "{case}"
                    );
                    let visible = window.state.browser.visible_tabs();
                    if button == "peek-open-split" {
                        assert!(visible.contains(&Some(source)), "{case}: {visible:?}");
                        assert!(visible.contains(&Some(preview)), "{case}: {visible:?}");
                    } else {
                        assert_eq!(visible, [Some(preview), None], "{case}");
                        window.state.activate(source);
                        assert_eq!(
                            window.state.browser.visible_tabs(),
                            [Some(first), Some(second)],
                            "{case}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn enabling_reduced_motion_during_open_skips_dismissal_travel() {
    let (mut window, fake, source) = window(false);
    open(&mut window, &fake, source, 0.01);
    window.update(|state, tx| {
        state.settings.reduce_motion = true;
        assert!(dismiss(state, tx));
        assert!(state.peek_presentation.animation.is_none());
    });
    assert!(window.state.browser.peek.is_none());
    assert_eq!(window.state.browser.active_tab().unwrap().id(), source);
}

#[test]
fn extension_popup_reflows_hidden_until_the_first_ready_frame() {
    let (mut window, fake, source) = window(false);
    fake.updates
        .send(Update::ExtensionPopup(source, 73, "Example".into()))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.02, tx));
    window.frame(0.016);
    let id = window.state.browser.input_page().unwrap();
    for (time, size) in [(0.08, [320, 396]), (0.52, [254, 396])] {
        fake.updates
            .send(Update::ExtensionMeasure(id, size))
            .unwrap();
        window.update_if(|state, tx| crate::app::poll(state, time, tx));
        window.frame(0.016);
        assert!(window.presented("extension-popover").is_none());
        assert!(fake.commands.try_iter().any(|cmd| matches!(
            cmd,
            crate::engine::Command::View(tab, crate::engine::ViewCommand::Resize { width, height, .. })
                if tab == id && [width as u32, height as u32] == size
        )));
    }
    fake.updates
        .send(Update::ExtensionSize(id, [254, 396]))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.58, tx));
    window.frame(0.016);
    assert!(window.presented("extension-popover").is_some());
    assert_eq!(window.presented(PAGE).unwrap().0[2..], [254.0, 396.0]);
}

#[test]
fn extension_entrance_uses_the_ready_frame_and_never_resizes_the_page_for_motion() {
    for reduced in [false, true] {
        let (mut window, fake, source) = window(reduced);
        window.poll = Some(crate::app::poll);
        fake.updates
            .send(Update::ExtensionPopup(source, 73, "Example".into()))
            .unwrap();
        window.frame(0.016);
        let id = window.state.browser.input_page().unwrap();
        assert!(window.presented(PAGE).is_none());
        fake.commands.try_iter().for_each(drop);
        for size in [[259, 60], [300, 200], [300, 200]] {
            fake.updates
                .send(Update::ExtensionMeasure(id, size))
                .unwrap();
        }
        window.frame(0.016);
        assert!(window.presented("extension-opening").is_none());
        let resizes: Vec<_> = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                crate::engine::Command::View(
                    tab,
                    crate::engine::ViewCommand::Resize { width, height, .. },
                ) if tab == id => Some((width, height)),
                _ => None,
            })
            .collect();
        assert_eq!(resizes, [(300, 200)]);
        for _ in 0..20 {
            window.frame(0.016);
        }
        assert!(window.presented(PAGE).is_none());
        assert_eq!(element(&window, "extension-opening").opacity, 1.0);
        fake.commands.try_iter().for_each(drop);
        fake.updates
            .send(Update::ExtensionSize(id, [300, 200]))
            .unwrap();
        window.frame(0.016);
        assert!(window.presented("extension-opening").is_none());
        let first = element(&window, "extension-popover");
        assert_eq!(first.opacity < 1.0, !reduced);
        assert_eq!(element(&window, PAGE).rect[2..], [300.0, 200.0]);
        for _ in 0..4 {
            window.frame(0.016);
        }
        let midway = element(&window, "extension-popover");
        if !reduced {
            assert!(midway.opacity > first.opacity && midway.opacity < 1.0);
            assert!(midway.rect[1] > first.rect[1]);
        }
        for _ in 0..5 {
            window.frame(0.016);
        }
        let settled = element(&window, "extension-popover");
        assert_eq!(settled.opacity, 1.0);
        assert_near(settled.rect, settled.target, "popup");
        assert!(element(&window, PAGE).focused);
        assert!(!fake.commands.try_iter().any(|command| matches!(command,
            crate::engine::Command::View(tab, crate::engine::ViewCommand::Resize { .. }) if tab == id
        )));
        fake.updates
            .send(Update::ExtensionSize(id, [340, 290]))
            .unwrap();
        window.frame(0.016);
        assert_eq!(element(&window, "extension-popover").opacity, 1.0);
        assert_eq!(element(&window, PAGE).rect[2..], [340.0, 290.0]);
    }
}

#[test]
fn extension_confirms_the_last_measured_layout_without_revealing_it() {
    use crate::engine::{Command, ViewCommand};

    for (reduced, scale, percent) in [(false, 1, 100), (true, 2, 100), (true, 2, 80)] {
        let (mut window, fake, source) = window(reduced);
        window.poll = Some(crate::app::poll);
        window.update(|state, _| state.set_ui_scale(percent));
        window.set_viewport((1080.0, 720.0), scale as f32);
        window.frame(0.016);
        fake.updates
            .send(Update::ExtensionPopup(source, 74, "Reading List".into()))
            .unwrap();
        window.frame(0.016);
        let id = window.state.browser.input_page().unwrap();
        let opened = fake.commands.try_iter().collect::<Vec<_>>();
        assert!(opened.iter().any(|command| matches!(command,
            Command::AdoptPopup { tab, surface, .. } if *tab == id && surface.extension_popup
        )));
        for size in [[302, 25], [302, 308]] {
            fake.updates
                .send(Update::ExtensionMeasure(id, size))
                .unwrap();
        }
        window.frame(0.016);
        let commands = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(
                    tab,
                    cmd @ (ViewCommand::Resize { .. } | ViewCommand::PopupLayout(_)),
                ) if tab == id => Some(cmd),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            commands,
            [
                ViewCommand::Resize {
                    width: 302 * scale,
                    height: 308 * scale,
                    scale: f64::from(scale)
                },
                ViewCommand::PopupLayout([302, 308]),
            ]
        );
        assert!(window.presented("extension-popover").is_none());
        assert!(window.presented(PAGE).is_none());
        for _ in 0..20 {
            window.frame(0.016);
        }
        assert!(window.presented("extension-opening").is_some());
        assert!(window.presented(PAGE).is_none());
        fake.updates
            .send(Update::ExtensionSize(id, [302, 308]))
            .unwrap();
        window.frame(0.016);
        assert!(window.presented("extension-opening").is_none());
        assert_eq!(
            element(&window, "extension-popover").opacity < 1.0,
            !reduced
        );
        let [_, _, w, h] = element(&window, PAGE).rect;
        assert_eq!([w, h].map(|n| (n * window.zoom()).round()), [302.0, 308.0]);
        assert!(element(&window, PAGE).focused);
    }
}

#[test]
fn fast_extension_opens_from_its_address_pin_without_showing_progress() {
    let (mut window, fake, source) = window(false);
    window.poll = Some(crate::app::poll);
    window.update(|state, _| {
        state.browser.tab_mut(source).unwrap().extensions =
            Some(vec![std::sync::Arc::new(crate::tab::TabExtensionButton {
                serial: 7,
                id: "notes".into(),
                name: "Notes".into(),
                enabled: true,
                icon: None,
            })]);
        state.set_address_pin("notes", "Notes", true);
        state.run_toolbar_extension("notes", 7, true);
    });
    fake.updates
        .send(Update::ExtensionPopup(source, 73, "Notes".into()))
        .unwrap();
    window.frame(0.016);
    let id = window.state.browser.input_page().unwrap();
    fake.updates
        .send(Update::ExtensionSize(id, [130, 150]))
        .unwrap();
    window.frame(0.016);
    assert!(element(&window, "extension-popover").opacity < 1.0);
    for _ in 0..18 {
        assert!(window.find("extension-opening").is_none());
        window.frame(0.016);
    }
    let [x, y, w, _] = element(&window, "extension-popover").rect;
    let [left, top, width, height] = element(&window, "toolbar-pinned-extension-notes").rect;
    assert!((x + w / 2.0 - left - width / 2.0).abs() < 0.5);
    assert!(y >= top + height);
    window.pointer_down(900.0, 500.0);
    window.pointer_up(900.0, 500.0);
    window.frame(0.016);
    assert!(window.find("extension-popover").is_none());
    assert_eq!(window.state.browser.input_page(), Some(source));
}

#[test]
fn dismissing_a_slow_extension_does_not_let_a_late_size_reopen_it() {
    let (mut window, fake, source) = window(false);
    window.poll = Some(crate::app::poll);
    fake.updates
        .send(Update::ExtensionPopup(source, 73, "Example".into()))
        .unwrap();
    window.frame(0.016);
    let id = window.state.browser.input_page().unwrap();
    for _ in 0..4 {
        window.frame(0.016);
    }
    assert!(window.presented("extension-opening").is_none());
    window.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    fake.updates
        .send(Update::ExtensionSize(id, [300, 200]))
        .unwrap();
    window.frame(0.3);
    assert!(window.presented("extension-opening").is_none());
    assert!(window.presented("extension-popover").is_none());
    assert_eq!(window.state.browser.input_page(), Some(source));
}

#[test]
fn extension_popup_routes_input_and_resizes_without_becoming_a_tab() {
    use crate::engine::{Command, ViewCommand};
    let (mut window, fake, source) = window(true);
    fake.updates
        .send(Update::ExtensionPopup(
            source,
            73,
            "Example extension".into(),
        ))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.02, tx));
    window.frame(0.02);
    let id = window.state.browser.input_page().unwrap();
    // It stays hidden until the page reports a size, so it never opens at a guess.
    assert!(window.presented("extension-popover").is_none());
    assert_ne!(id, source);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), source);
    assert!(fake.commands.try_iter().any(|cmd| matches!(cmd, Command::AdoptPopup {source: opener, request:73, tab, ..} if opener==source && tab==id)));
    fake.updates
        .send(Update::ExtensionSize(id, [304, 240]))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.04, tx));
    window.frame(0.04);
    window.frame(1.0);
    assert!(window.presented("peek-actions").is_none());
    assert!(window.presented("site-controls").is_some());
    let [w, h] = window.presented(PAGE).unwrap().0[2..].try_into().unwrap();
    assert_eq!([w, h], [304.0, 240.0]);
    // The engine lays the page out at the card's size, with no layout pass in between.
    let resized = |fake: &FakeEngine| {
        fake.commands
            .try_iter()
            .filter_map(|cmd| match cmd {
                Command::View(tab, ViewCommand::Resize { width, height, .. }) if tab == id => {
                    Some((width, height))
                }
                _ => None,
            })
            .last()
    };
    assert_eq!(resized(&fake), Some((304, 240)));
    // A page that grows past the limits is held to them, and one that shrinks follows it.
    fake.updates
        .send(Update::ExtensionSize(id, [2000, 40]))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.05, tx));
    window.frame(0.05);
    window.frame(0.06);
    let [_, _, w2, h2] = window.presented(PAGE).unwrap().0;
    assert!(w2 > 700.0 && w2 <= 800.0 && h2 == 40.0, "{w2}x{h2}");
    assert_eq!(resized(&fake), Some((w2 as u32 as _, 40)));
    fake.updates
        .send(Update::ExtensionSize(id, [304, 240]))
        .unwrap();
    window.update_if(|state, tx| crate::app::poll(state, 0.07, tx));
    window.frame(0.07);
    window.frame(0.08);
    let [x, y, w, h] = window.presented(PAGE).unwrap().0;
    assert_eq!([w, h], [304.0, 240.0]);
    assert!(x >= 0.0 && y >= 0.0 && x + w <= 1080.0 && y + h <= 720.0);
    window.pointer_move(x + 20.0, y + 10.0);
    window.pointer_down(x + 20.0, y + 10.0);
    window.pointer_up(x + 20.0, y + 10.0);
    window.frame(0.016);
    assert!(fake.commands.try_iter().any(|cmd| matches!(cmd, Command::View(tab, ViewCommand::Mouse(event)) if tab == id && event.kind == elaris::engine_api::MouseKind::Up && (event.x,event.y)==(20,10))));
    window.key(KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: Mods::default(),
    });
    window.frame(0.016);
    assert_eq!(window.state.browser.input_page(), Some(source));
    assert!(
        fake.commands
            .try_iter()
            .any(|cmd| matches!(cmd, Command::Close(tab) if tab==id))
    );
}

fn element(window: &Runtime<AppState>, key: &str) -> elaris_ui::ElementInfo {
    window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn assert_near(a: [f32; 4], b: [f32; 4], when: &str) {
    let near = a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05);
    assert!(near, "{when}: {a:?} is not {b:?}");
}

/// Where the layer belongs over the page.
fn layer_bounds(window: &Runtime<AppState>) -> [f32; 4] {
    let [x, y, w, h] = window.state.split_rect;
    let inset = theme::VIEWPORT_INSET;
    [x, y - inset, w + inset, h + 2.0 * inset]
}

fn resize(window: &mut Runtime<AppState>, size: (f32, f32)) {
    window.set_viewport(size, 1.0);
    for _ in 0..4 {
        window.frame(1.0 / 60.0);
    }
}

#[test]
fn the_layer_follows_the_page_only_while_it_holds_a_card() {
    use crate::engine::{Command, ViewCommand};

    for reduced in [false, true] {
        let (mut window, fake, source) = window(reduced);
        window.check_live_only(false);
        // The second round opens Peek again after a resize the empty layer sat out.
        for (time, empty, open_at) in [
            (1.0, (1200.0, 760.0), (1100.0, 700.0)),
            (10.0, (1300.0, 800.0), (1000.0, 680.0)),
        ] {
            window.frame(1.0);
            let waiting = element(&window, "peek-layer").rect;
            let runs = window.stats.rebuilds;
            resize(&mut window, empty);
            assert_eq!(
                window.stats.rebuilds, runs,
                "an empty layer needs no view at {empty:?}, reduced: {reduced}"
            );
            assert_near(element(&window, "peek-layer").rect, waiting, "empty");

            // The page under the waiting layer is whole and takes its presses.
            let page = window.state.split_rect;
            assert_near(element(&window, "page-layout").rect, page, "page");
            let [x, y, w, h] = page;
            for [x, y] in [[x + w / 2.0, y + h / 2.0], [x + w - 40.0, y + h - 40.0]] {
                fake.commands.try_iter().for_each(drop);
                window.pointer_down(x, y);
                window.pointer_up(x, y);
                window.frame(1.0 / 60.0);
                assert!(fake.commands.try_iter().any(|command| matches!(
                    command,
                    Command::View(id, ViewCommand::Mouse(_)) if id == source
                )));
            }
            // A page that grows under a resting pointer hears it enter, which runs the view.
            window.pointer_leave();
            window.frame(1.0 / 60.0);

            // The layer is in place on the first frame, and the card still grows and fades in.
            let key = open(&mut window, &fake, source, time);
            let bounds = layer_bounds(&window);
            assert_near(element(&window, "peek-layer").rect, bounds, "opening");
            let card = element(&window, &key);
            assert!(card.opacity < 1.0);
            assert_eq!(card.rect[2] < 0.5 * card.target[2], !reduced);

            window.update_if(|state, tx| crate::app::poll(state, time + 1.0, tx));
            window.frame(1.0);
            resize(&mut window, open_at);
            window.update_if(|state, tx| crate::app::poll(state, time + 1.1, tx));
            window.frame(1.0);
            let bounds = layer_bounds(&window);
            assert_near(element(&window, "peek-layer").rect, bounds, "resized");
            let card = element(&window, &key);
            assert_near(card.rect, card.target, "resized card");
            let [x, _, w, _] = window.state.split_rect;
            assert!((card.rect[0] + card.rect[2] / 2.0 - (x + w / 2.0)).abs() < 0.05);

            // The card leaves from where it was.
            window.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
            window.frame(0.016);
            assert!(window.state.browser.peek.is_none());
            assert_near(element(&window, "peek-layer").rect, bounds, "closing");
            assert_near(element(&window, &key).rect, card.rect, "closing card");
            for step in [1.2, 1.3, 2.0] {
                window.update_if(|state, tx| crate::app::poll(state, time + step, tx));
                window.frame(1.0);
            }
            assert!(
                window
                    .elements()
                    .iter()
                    .all(|el| el.key.as_deref() != Some(&key))
            );
            assert_near(element(&window, "peek-layer").rect, bounds, "empty again");
        }
    }
}

#[test]
fn a_peek_opened_from_the_address_bar_starts_over_the_resized_page() {
    let (mut window, _fake, _) = window(false);
    resize(&mut window, (1300.0, 800.0));
    window.update(|state, tx| {
        assert!(state.browser.peek_address(TARGET));
        tx.animated();
    });
    window.frame(0.016);
    let bounds = layer_bounds(&window);
    assert_near(element(&window, "peek-layer").rect, bounds, "opening");
}
