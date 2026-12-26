// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Runtime};

use super::*;
use crate::browser::split::Split;
use crate::engine::{Command, Engine, FakeEngine, Update};
use crate::tab::{TabId, TabSection};
use crate::ui::viewport::page_focus_key;

/// Pinned A and B split together, beside regular C and D, with C showing alone.
fn pinned_split_and_regular_tabs() -> (AppState, [TabId; 4]) {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    let d = state.browser.open_tab("d.example").unwrap();
    for (index, tab) in [a, b].into_iter().enumerate() {
        state
            .browser
            .move_tab_to(tab, TabSection::Pinned, index)
            .unwrap();
    }
    state.activate(a);
    state.place_split_tab(b, 1);
    state.activate(c);
    (state, [a, b, c, d])
}

#[test]
fn the_folded_pinned_pane_back_badge_is_reachable_from_the_keyboard() {
    let (mut state, [a, b, _, _]) = pinned_split_and_regular_tabs();
    state.settings.split_all_titles = false;
    state.activate(a);
    state.browser.tab_mut(b).unwrap().url = "https://away.example/".into();
    let mut runtime = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    runtime.set_full_keyboard_access(true);
    runtime.frame(0.0);
    runtime.update(|_, tx| tx.focus(format!("tab-{}", a.raw()), true));
    runtime.frame(1.0);
    let badge = format!("pinned-back-{}", b.raw());
    assert!(runtime.presented(&badge).is_some());
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::End,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(1.0);
    assert_eq!(focused(&runtime), Some(badge));
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(1.0);
    assert!(!runtime.state.browser.tab(b).unwrap().left_pinned_page());
}

#[test]
fn selecting_a_visible_tab_dismisses_only_the_empty_pane() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    state.begin_split_picker(first, 0);
    state.press_tab(first, &mut Tx::default());
    assert!(state.browser.split.is_none());
    state.set_split_view_limit(3);
    state.begin_split_picker(first, 0);
    state.choose_open_tab(second);
    state.browser.set_viewport([1008.0, 640.0]);
    state.browser.resize_split(0, 620.0);
    let before = state.browser.split;
    assert!(state.browser.add_split_pane(true));
    state.choose_open_tab(first);
    assert!(state.browser.split == before);
    assert_eq!(state.browser.active_tab().unwrap().id(), first);
    assert_eq!(state.browser.tabs().len(), 2);
}

#[test]
fn closing_other_tabs_keeps_a_split_of_pinned_tabs() {
    for shown in [false, true] {
        let (mut state, [a, b, c, d]) = pinned_split_and_regular_tabs();
        if shown {
            state.activate(a);
            assert_eq!(state.browser.visible_tabs(), [Some(a), Some(b)]);
        }

        state.close_others(c);

        assert!(state.browser.tab(d).is_none());
        assert_eq!(state.browser.active_tab().unwrap().id(), c);
        assert!(state.browser.displayed_split().is_none());
        state.activate(a);
        assert_eq!(
            state.browser.visible_tabs(),
            [Some(a), Some(b)],
            "shown: {shown}"
        );
    }
}

fn focused(runtime: &Runtime<AppState>) -> Option<String> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .and_then(|element| element.key)
}

/// Panes A, B and C on screen with C's page holding keyboard focus.
fn three_panes_with_last_focused(
    engine: bool,
) -> (Runtime<AppState>, Option<FakeEngine>, [TabId; 3]) {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    for id in [a, b, c] {
        state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }
    let fake = engine.then(|| {
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        fake
    });
    state.browser.split_view_limit = 3;
    state.settings.split_view_limit = 3;
    state.browser.split = Split::of(&[a, b, c], 0.5);
    state.activate(c);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(|state, tx| tx.focus(page_focus_key(&state.browser), false));
    runtime.frame(1.0 / 60.0);
    assert_eq!(focused(&runtime).as_deref(), Some("split-page-2"));
    if let Some(fake) = &fake {
        fake.commands.try_iter().count();
    }
    (runtime, fake, [a, b, c])
}

#[test]
fn the_focused_page_keeps_focus_when_an_approved_close_moves_its_pane() {
    for page_focused in [true, false] {
        close_first_pane(page_focused);
    }
}

fn close_first_pane(page_focused: bool) {
    let (mut runtime, fake, [a, b, c]) = three_panes_with_last_focused(true);
    let fake = fake.unwrap();
    if !page_focused {
        runtime.update(|_, tx| tx.focus("omnibox-launcher", false));
        runtime.frame(1.5 / 60.0);
    }

    runtime.update(|state, _| state.close_now(a));
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::PreflightClose(a))
    );
    fake.updates.send(Update::CloseDecision(a, true)).unwrap();
    runtime.update(|state, tx| {
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, tx);
    });
    runtime.frame(2.0 / 60.0);

    assert_eq!(runtime.state.browser.visible_tabs(), [Some(b), Some(c)]);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), c);
    let expected = if page_focused {
        "right-page-viewport"
    } else {
        "omnibox-launcher"
    };
    assert_eq!(focused(&runtime).as_deref(), Some(expected));
}

#[test]
fn a_config_reload_trimming_the_split_keeps_focus_on_the_page() {
    for page_focused in [true, false] {
        let (mut runtime, _, [a, b, c]) = three_panes_with_last_focused(false);
        if !page_focused {
            runtime.update(|_, tx| tx.focus("omnibox-launcher", false));
            runtime.frame(1.5 / 60.0);
        }

        runtime.update(|state, tx| {
            state.apply_config_load(
                elaris_core::config::parse("[split_view]\nmax_panes = 2").unwrap(),
                0,
                tx,
            );
        });
        runtime.frame(2.0 / 60.0);

        assert_eq!(runtime.state.browser.active_tab().unwrap().id(), c);
        assert!(runtime.state.browser.displayed_split().is_none());
        assert_eq!(runtime.state.browser.split_members(a), [a, b]);
        let expected = if page_focused {
            crate::ui::VIEWPORT
        } else {
            "omnibox-launcher"
        };
        assert_eq!(focused(&runtime).as_deref(), Some(expected));
    }
}

#[cfg(not(feature = "ladybird-bridge"))]
#[test]
fn the_ui_only_badge_is_only_on_the_pane_missing_a_web_engine() {
    let mut state = AppState::new(Some("elaris://settings"));
    let settings = state.browser.active_tab().unwrap().id();
    let web = state.browser.open_tab("example.com").unwrap();
    state.browser.split = Split::of(&[settings, web], 0.5);
    state.activate(settings);
    let mut runtime = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::default());
    runtime.frame(0.0);
    let badges: Vec<_> = runtime
        .elements()
        .into_iter()
        .filter(|node| node.key.as_deref() == Some("ui-only-mode") && !node.exiting)
        .collect();
    assert_eq!(badges.len(), 1);
    assert!(badges[0].target[0] > 640.0);
}

#[test]
fn find_sits_at_the_top_right_of_each_pane_in_a_grid() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let tabs = [
        a,
        state.browser.open_tab("b.example").unwrap(),
        state.browser.open_tab("c.example").unwrap(),
        state.browser.open_tab("d.example").unwrap(),
    ];
    state.browser.split_view_limit = 4;
    state.settings.split_view_limit = 4;
    state.browser.split = Split::of(&tabs, 0.5);
    state.activate(a);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1600.0, 1000.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let rect = |runtime: &Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
            .unwrap_or_else(|| panic!("missing {key}"))
            .target
    };

    for (index, tab) in tabs.into_iter().enumerate() {
        let clock = index as f64 * 2.0;
        runtime.update(|state, tx| {
            state.close_find(tx);
            state.activate(tab);
        });
        runtime.frame(clock + 1.0);
        runtime.update(|state, tx| state.open_find(tx));
        runtime.frame(clock + 2.0);

        let pane = rect(&runtime, &format!("web-pane-{}", tab.raw()));
        let bar = rect(&runtime, "find-bar");
        let inset = crate::ui::theme::FIND_INSET;
        assert!(
            (bar[0] + bar[2] - (pane[0] + pane[2] - inset)).abs() <= 1.0,
            "pane {index}: bar {bar:?} in {pane:?}"
        );
        assert!(
            (bar[1] - (pane[1] + inset)).abs() <= 1.0,
            "pane {index}: bar {bar:?} in {pane:?}"
        );
    }
}

#[test]
fn split_shortcuts_focus_move_and_add_panes() {
    let (mut runtime, _, [a, b, c]) = three_panes_with_last_focused(false);
    runtime.state.browser.split_view_limit = 4;
    runtime.on_key = Some(crate::shortcuts::on_key);
    let press = |runtime: &mut Runtime<AppState>, key: char, shift: bool, alt: bool| {
        runtime.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Command(key),
            mods: elaris_ui::Mods {
                cmd: true,
                shift,
                alt,
                ..elaris_ui::Mods::default()
            },
        });
        runtime.frame(0.0);
    };

    press(&mut runtime, '[', false, true);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), b);
    assert_eq!(focused(&runtime).as_deref(), Some("right-page-viewport"));

    press(&mut runtime, '{', true, true);
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(b), Some(a), Some(c)]
    );
    assert_eq!(focused(&runtime).as_deref(), Some(crate::ui::VIEWPORT));

    press(&mut runtime, '|', true, false);
    let split = runtime.state.browser.split.unwrap();
    assert_eq!(split.row_ranges(), [0..2, 2..3, 3..4]);
    assert_eq!(
        focused(&runtime).as_deref(),
        Some(crate::ui::viewport::PICKER)
    );
}

#[test]
fn add_pane_shortcuts_from_a_single_tab_keep_it_and_open_the_picker_beside_or_below() {
    for below in [false, true] {
        for pick in [true, false] {
            let mut state = AppState::new(Some("a.example"));
            let a = state.browser.active_tab().unwrap().id();
            let b = state.browser.open_tab("b.example").unwrap();
            state.activate(a);
            let mut runtime = Runtime::new(
                state,
                crate::ui::view,
                (1040.0, 640.0),
                Env::new(false, 1.0),
            );
            runtime.on_key = Some(crate::shortcuts::on_key);
            runtime.frame(0.0);
            let key = |runtime: &mut Runtime<AppState>, key, mods| {
                runtime.key(elaris_ui::KeyEvent { key, mods });
                runtime.frame(0.1);
            };

            key(
                &mut runtime,
                elaris_ui::Key::Command(if below { '|' } else { '\\' }),
                elaris_ui::Mods {
                    cmd: true,
                    shift: below,
                    ..elaris_ui::Mods::default()
                },
            );
            let split = runtime.state.browser.split.unwrap();
            assert_eq!(split.panes(), [Some(a), None], "below: {below}");
            assert_eq!(split.row_ranges().len(), if below { 2 } else { 1 });
            assert_eq!(
                focused(&runtime).as_deref(),
                Some(crate::ui::viewport::PICKER)
            );

            let mods = elaris_ui::Mods::default();
            if pick {
                key(&mut runtime, elaris_ui::Key::Enter, mods);
                assert_eq!(runtime.state.browser.visible_tabs(), [Some(a), Some(b)]);
            } else {
                key(&mut runtime, elaris_ui::Key::Escape, mods);
                assert!(runtime.state.browser.split.is_none());
                assert_eq!(runtime.state.browser.visible_tabs(), [Some(a), None]);
            }
        }
    }
}

#[test]
fn add_pane_shortcuts_do_nothing_in_web_fullscreen() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    state.set_split_view_limit(4);
    state.browser.split = Split::of(&[a, b], 0.5);
    state.browser.activate_tab(b);
    state.browser.tab_mut(b).unwrap().web_fullscreen = true;
    let split = state.browser.split;
    let mut tx = elaris_ui::Tx::default();

    for below in [false, true] {
        state.add_split_pane(below, &mut tx);
    }

    assert!(state.browser.split == split);
    assert!(state.browser.parked_splits.is_empty());
}

#[test]
fn the_focused_pane_handle_opens_a_pane_menu_and_fades_when_idle() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b, c], 0.5);
    state.browser.activate_tab(a);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    let handle = |runtime: &Runtime<AppState>, id: TabId| {
        let label = format!("{} pane", runtime.state.browser.tab(id).unwrap().label());
        runtime
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some(label.as_str()) && !element.exiting)
            .unwrap()
    };
    let press = |runtime: &mut Runtime<AppState>, [x, y, w, h]: [f32; 4], step: f64| {
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(step);
    };
    runtime.frame(0.0);

    // The focused pane's handle shows when focus lands on it, and fades out of the way.
    assert!(!handle(&runtime, a).inert);
    assert!(handle(&runtime, b).inert);
    runtime.frame(3.0);
    assert!(handle(&runtime, a).inert);

    // Moving focus wakes the new pane's handle, and a click on it opens its menu.
    runtime.state.activate(b);
    runtime.invalidate();
    runtime.frame(0.1);
    assert!(!handle(&runtime, b).inert);
    let rect = handle(&runtime, b).rect;
    press(&mut runtime, rect, 0.1);
    assert_eq!(runtime.state.pane_menu, Some(b));
    runtime.frame(5.0);
    assert!(!handle(&runtime, b).inert, "an open menu keeps its handle");

    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.role == "menuitem" && element.label.as_deref() == Some("Move Left"))
        .unwrap()
        .rect;
    press(&mut runtime, [x, y, w, h], 0.1);
    assert_eq!(runtime.state.pane_menu, None);
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(b), Some(a), Some(c)]
    );
    assert_eq!(
        runtime.state.browser.active_tab().map(|tab| tab.id()),
        Some(b)
    );
}

/// An empty pane takes every handle off screen, and Escape on it removes the pane first.
#[test]
fn a_pane_menu_stays_closed_after_an_empty_pane_is_cancelled() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b], 0.5);
    state.browser.activate_tab(a);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.frame(0.0);
    let menu_shown = |runtime: &Runtime<AppState>| {
        runtime.elements().into_iter().any(|element| {
            element.role == "menuitem"
                && element.label.as_deref() == Some("Even Out Panes")
                && !element.exiting
        })
    };
    let label = format!("{} pane", runtime.state.browser.tab(a).unwrap().label());
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.label.as_deref() == Some(label.as_str()) && !element.exiting)
        .unwrap()
        .rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.1);
    assert_eq!(runtime.state.pane_menu, Some(a));
    assert!(menu_shown(&runtime));

    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('\\'),
        mods: elaris_ui::Mods {
            cmd: true,
            ..elaris_ui::Mods::default()
        },
    });
    runtime.frame(0.1);
    assert_eq!(
        runtime.state.browser.visible_tabs(),
        [Some(a), Some(b), None]
    );
    assert!(!menu_shown(&runtime));

    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(0.1);
    assert_eq!(runtime.state.browser.visible_tabs(), [Some(a), Some(b)]);
    assert!(!menu_shown(&runtime), "the menu came back");
    assert_eq!(runtime.state.pane_menu, None);
}

#[test]
fn dragging_a_pane_handle_shows_the_card_at_once_and_escape_puts_it_back() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b, c], 0.5);
    state.browser.activate_tab(a);
    let split = state.browser.split;
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    // Debug builds re-run the view after a live-only event, which would hide a missing rebuild.
    runtime.check_live_only(false);
    runtime.frame(0.0);
    let card = |runtime: &Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .any(|element| element.key.as_deref() == Some("pane-drag-card") && !element.exiting)
    };
    let label = format!("{} pane", runtime.state.browser.tab(a).unwrap().label());
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.label.as_deref() == Some(label.as_str()))
        .unwrap()
        .rect;
    let [x, y] = [x + w / 2.0, y + h / 2.0];

    runtime.pointer_move(x, y);
    runtime.frame(0.01);
    runtime.pointer_down(x, y);
    runtime.frame(0.01);
    runtime.pointer_move(x + 6.0, y + 6.0);
    runtime.frame(0.01);
    assert!(runtime.state.pane_drag.is_some());
    assert_eq!(runtime.state.pane_drag.and_then(|drag| drag.target), None);
    assert!(
        card(&runtime),
        "the card shows on the first move past the slop"
    );

    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(0.01);
    assert_eq!(runtime.state.pane_drag, None);
    assert_eq!(runtime.state.pane_menu, None);
    runtime.pointer_up(x + 6.0, y + 6.0);
    runtime.frame(0.5);
    assert_eq!(
        runtime.state.pane_menu, None,
        "no menu after a cancelled drag"
    );
    assert!(runtime.state.browser.split == split);
    assert!(!card(&runtime));
}

#[test]
fn a_tab_dropped_mid_pane_replaces_it_and_only_its_edge_adds_a_pane() {
    use crate::ui::viewport::{DropPreview, drop_preview};

    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b], 0.5);
    state.browser.activate_tab(a);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    // The page's rect reaches the state on the frame after the first layout.
    runtime.frame(1.0 / 60.0);
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("page-layout"))
        .unwrap()
        .rect;
    let at = |fx: f32, fy: f32| drop_preview(&runtime.state, c, false, [x + w * fx, y + h * fy]);

    // The grown layout's new pane covers the bottom half, but its middle still replaces b.
    assert_eq!(at(0.75, 0.6), Some(DropPreview::Side(1)));
    assert_eq!(at(0.75, 0.9), Some(DropPreview::Side(2)));
    assert_eq!(at(0.25, 0.3), Some(DropPreview::Side(0)));
}

#[test]
fn undo_on_the_toast_puts_a_removed_pane_back() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    let b = state.browser.open_tab("b.example").unwrap();
    let c = state.browser.open_tab("c.example").unwrap();
    state.set_split_view_limit(3);
    state.browser.split = Split::of(&[a, b, c], 0.5);
    state.browser.activate_tab(a);
    let split = state.browser.split;
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    let click = |runtime: &mut Runtime<AppState>, role: &str, label: &str| {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|element| {
                element.role == role && element.label.as_deref() == Some(label) && !element.exiting
            })
            .unwrap_or_else(|| panic!("no {role} {label}"))
            .rect;
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(0.1);
    };

    runtime.state.pane_menu = Some(a);
    runtime.invalidate();
    runtime.frame(0.1);
    click(&mut runtime, "menuitem", "Remove from Split");
    assert_eq!(runtime.state.browser.visible_tabs(), [Some(b), Some(c)]);
    assert!(runtime.state.recently_closed.is_empty());

    click(&mut runtime, "button", "Undo");
    assert!(runtime.state.browser.split == split);
    assert_eq!(
        runtime.state.browser.active_tab().map(|tab| tab.id()),
        Some(a)
    );
    assert!(runtime.state.toasts.shown.is_empty());
}

#[test]
fn escape_on_a_live_page_closes_its_pane_menu() {
    let (mut runtime, _fake, [_, _, c]) = three_panes_with_last_focused(true);
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.state.pane_menu = Some(c);
    runtime.invalidate();
    runtime.frame(0.1);
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(0.2);
    assert_eq!(runtime.state.pane_menu, None);
    assert_eq!(focused(&runtime).as_deref(), Some("split-page-2"));
}

#[test]
fn escape_on_a_live_page_closes_its_pane_menu_before_find() {
    let (mut runtime, _fake, [_, _, c]) = three_panes_with_last_focused(true);
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.state.find_open = true;
    runtime.state.pane_menu = Some(c);
    runtime.invalidate();
    runtime.frame(0.1);
    assert_eq!(focused(&runtime).as_deref(), Some("split-page-2"));
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Escape,
        mods: elaris_ui::Mods::default(),
    });
    runtime.frame(0.2);
    assert_eq!(runtime.state.pane_menu, None);
    assert!(runtime.state.find_open);
    assert_eq!(focused(&runtime).as_deref(), Some("split-page-2"));
}

#[test]
fn undo_of_an_exited_split_with_a_picker_focuses_the_picker() {
    let mut state = AppState::new(Some("a.example"));
    let a = state.browser.active_tab().unwrap().id();
    state.browser.open_tab("b.example").unwrap();
    state.activate(a);
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 640.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.update(|state, tx| {
        state.begin_split_picker(a, 1);
        tx.focus(crate::ui::viewport::PICKER, false);
    });
    runtime.frame(0.1);
    runtime.update(|state, tx| state.exit_split_of(a, tx));
    runtime.frame(0.2);
    assert!(!runtime.state.has_split_picker());

    let undo = runtime
        .state
        .toasts
        .shown
        .iter()
        .find(|shown| shown.toast.action.is_some())
        .expect("an Undo toast is up")
        .id;
    runtime.update(|state, tx| crate::toast::Toasts::run_action(state, undo, tx));
    runtime.frame(0.3);
    assert!(runtime.state.has_split_picker());
    assert_eq!(
        focused(&runtime).as_deref(),
        Some(crate::ui::viewport::PICKER)
    );
}
