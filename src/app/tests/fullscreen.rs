// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::{Command, TabUpdate, Update, ViewCommand};
use elaris_ui::{Key, KeyEvent, Mods};

#[cfg(target_os = "linux")]
#[test]
fn unfocused_windows_follow_desktop_blur_and_colour_changes_without_changing_glass() {
    use crate::platform::linux::appearance::{Backdrop, Compositor, WindowLook};
    use elaris_session::spaces::SpaceTheme;
    use elaris_ui::WindowBackdrop;

    for mix in [None, Some(SpaceTheme::default())] {
        let (mut runtime, _fake) = super::page_undo::window();
        runtime.set_window_backdrop_supported(WindowBackdrop::Blur, true);
        runtime.poll = Some(crate::app::poll);
        let look = |backdrop| WindowLook {
            backdrop,
            corner_radius: None,
        };
        let (desktop, changes) = tokio::sync::watch::channel(look(Backdrop::Unknown));
        runtime.update(|state, tx| {
            state.set_glass_enabled(true);
            state.set_space_theme(mix);
            state.compositor = Compositor::subscribe(changes);
            crate::app::on_window_focus(state, false, tx);
        });
        runtime.frame(0.016);
        let on = Backdrop::On { srgb: true };
        for next in [
            on,
            Backdrop::On { srgb: false },
            Backdrop::Off,
            on,
            Backdrop::Unknown,
            on,
        ] {
            desktop.send(look(next)).unwrap();
            runtime.frame(0.016);
            let state = &runtime.state;
            assert!(!state.browser.window_focused());
            assert!(state.settings.glass_enabled);
            assert_eq!(state.compositor.srgb(), next == on);
            let blur = matches!(next, Backdrop::On { .. });
            assert_eq!(
                state.requested_backdrop,
                Some(WindowBackdrop::None),
                "{mix:?} {next:?}"
            );
            assert_eq!(
                crate::ui::theme::for_window(state, true).window.a < 1.0,
                blur
            );
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn inactive_windows_fade_to_solid_and_release_the_backdrop() {
    use elaris_ui::WindowBackdrop;
    let material = if cfg!(target_os = "windows") {
        WindowBackdrop::Acrylic
    } else {
        WindowBackdrop::Blur
    };
    let (mut runtime, _fake) = super::page_undo::window();
    runtime.set_window_backdrop_supported(material, true);
    runtime.set_window_backdrop(material);
    runtime.poll = Some(crate::app::poll);
    runtime.update(|state, _| state.set_glass_enabled(true));
    let solid = |ui: &elaris_ui::Runtime<crate::app::AppState>| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("window-solid"))
            .unwrap()
            .opacity
    };
    runtime.frame(0.016);
    runtime.frame(1.0);
    assert_eq!(solid(&runtime), 0.0);
    assert_eq!(runtime.state.requested_backdrop, Some(material));
    for focused in [false, true, false] {
        runtime.update(move |state, tx| crate::app::on_window_focus(state, focused, tx));
        runtime.frame(0.016);
        runtime.frame(0.06);
        let opacity = solid(&runtime);
        assert!(
            opacity > 0.0 && opacity < 1.0,
            "focused={focused} opacity={opacity}"
        );
        assert_eq!(runtime.state.requested_backdrop, Some(material));
        runtime.frame(0.3);
        runtime.frame(0.016);
        assert_eq!(solid(&runtime), if focused { 0.0 } else { 1.0 });
        assert_eq!(
            runtime.state.requested_backdrop,
            Some(if focused {
                material
            } else {
                WindowBackdrop::None
            })
        );
        assert!(runtime.state.settings.glass_enabled);
        assert!(runtime.state.backdrop_release_at.is_none());
    }
    runtime.update(|state, tx| crate::app::on_window_focus(state, true, tx));
    runtime.frame(0.016);
    runtime.frame(0.05);
    let partial = solid(&runtime);
    assert!(partial > 0.0 && partial < 1.0);
    runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
    runtime.frame(0.016);
    runtime.update(|state, tx| crate::app::on_window_focus(state, true, tx));
    runtime.frame(0.016);
    runtime.frame(0.35);
    assert_eq!(solid(&runtime), 0.0);
    assert!(runtime.state.backdrop_release_at.is_none());
    assert_eq!(runtime.state.requested_backdrop, Some(material));
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.016);
    runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
    runtime.frame(0.016);
    assert_eq!(solid(&runtime), 1.0);
    assert_eq!(runtime.state.requested_backdrop, Some(WindowBackdrop::None));
}

#[cfg(target_os = "linux")]
#[test]
fn compositor_blur_follows_window_glass_and_page_fullscreen() {
    use elaris_ui::WindowBackdrop;

    let (mut runtime, fake) = super::page_undo::window();
    runtime.set_window_backdrop_supported(WindowBackdrop::Blur, true);
    runtime.poll = Some(crate::app::poll);
    let id = runtime.state.browser.active_tab().unwrap().id();
    for (glass, full, expected) in [
        (false, false, WindowBackdrop::None),
        (true, false, WindowBackdrop::Blur),
        (false, false, WindowBackdrop::None),
        (true, false, WindowBackdrop::Blur),
        (true, true, WindowBackdrop::None),
        (true, false, WindowBackdrop::Blur),
        (true, true, WindowBackdrop::None),
        (false, true, WindowBackdrop::None),
        (false, false, WindowBackdrop::None),
    ] {
        runtime.update(|state, _| state.set_glass_enabled(glass));
        if runtime.state.browser.fullscreen_tab().is_some() != full {
            fake.updates
                .send(Update::Tab(id, TabUpdate::WebFullscreen(full)))
                .unwrap();
        }
        runtime.frame(0.016);
        assert_eq!(
            runtime.state.requested_backdrop,
            Some(expected),
            "glass={glass} fullscreen={full}"
        );
    }
}

#[test]
fn fullscreen_omnibox_shortcuts_show_the_focused_input() {
    use elaris_core::settings::{AddressBarPosition, TabLayout};

    for (layout, shortcut) in [
        (TabLayout::Vertical, 't'),
        (TabLayout::Vertical, 'l'),
        (TabLayout::Horizontal, 'l'),
    ] {
        let (mut runtime, fake) = super::page_undo::window();
        runtime.poll = Some(crate::app::poll);
        runtime.update(|state, _| {
            state.set_tab_layout(layout);
            state.set_address_bar(AddressBarPosition::Toolbar);
        });
        let id = runtime.state.browser.active_tab().unwrap().id();
        fake.updates
            .send(Update::Tab(id, TabUpdate::WebFullscreen(true)))
            .unwrap();
        runtime.set_full_screen(true);
        settle(&mut runtime);
        assert!(runtime.state.browser.fullscreen_tab().is_some());

        runtime.key(KeyEvent {
            key: Key::Command(shortcut),
            mods: super::page_undo::primary(false),
        });
        settle(&mut runtime);
        assert!(
            runtime.presented("omnibox-input").is_some(),
            "{layout:?} {shortcut}"
        );
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
        assert!(!page_takes_f(&mut runtime, &fake, id));
        assert_eq!(runtime.state.omnibox.input.text, "f");
        runtime.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        settle(&mut runtime);
        assert!(page_takes_f(&mut runtime, &fake, id));
    }
}

#[test]
fn fullscreen_reentry_keeps_page_keys() {
    for split in [false, true] {
        let (mut runtime, fake) = super::page_undo::window();
        runtime.poll = Some(crate::app::poll);
        let id = runtime.state.browser.active_tab().unwrap().id();
        if split {
            runtime.update(|state, tx| {
                let other = state.browser.open_tab("other.example").unwrap();
                state.browser.split = crate::browser::split::Split::of(&[other, id], 0.5);
                state.browser.activate_tab(id);
                tx.focus_when_shown(crate::ui::viewport::focus_key(&state.browser), false);
            });
        }
        runtime.frame(0.15);
        for full in [true, false, true, false] {
            let key = KeyEvent {
                key: Key::Text("f".into()),
                mods: Mods::default(),
            };
            runtime.key(key.clone());
            runtime.frame(0.016);
            let keys = fake
                .commands
                .try_iter()
                .filter_map(|command| match command {
                    Command::View(tab, ViewCommand::Key(key)) if tab == id => Some(key.pressed),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(keys, [true], "split={split} entering={full}");
            fake.updates
                .send(Update::Tab(id, TabUpdate::WebFullscreen(full)))
                .unwrap();
            if !split {
                runtime.frame(0.017);
            }
            runtime.set_full_screen(full);
            runtime.set_viewport(if full { (1920., 1080.) } else { (1280., 800.) }, 1.);
            runtime.frame(0.017);
            runtime.key_up(key);
            runtime.frame(0.017);
            let mut resizes = Vec::new();
            let mut releases = 0;
            for command in fake.commands.try_iter() {
                match command {
                    Command::View(tab, ViewCommand::Focus(false)) if tab == id => {
                        panic!("page lost focus")
                    }
                    Command::View(tab, ViewCommand::Key(event)) if tab == id && !event.pressed => {
                        releases += 1
                    }
                    Command::View(tab, ViewCommand::Resize { width, height, .. }) if tab == id => {
                        resizes.push((width, height))
                    }
                    _ => {}
                }
            }
            assert_eq!(releases, 1);
            if cfg!(target_os = "linux") {
                let expected = if full {
                    (1920, 1080)
                } else if split {
                    (503, 788)
                } else {
                    (1014, 788)
                };
                assert_eq!(resizes, [expected], "split={split} entering={full}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn window_blur_during_fullscreen_exit_releases_f_before_reentry() {
    let (mut runtime, fake) = super::page_undo::window();
    runtime.poll = Some(crate::app::poll);
    let id = runtime.state.browser.active_tab().unwrap().id();
    let key = KeyEvent {
        key: Key::Text("f".into()),
        mods: Mods::default(),
    };
    for full in [true, false, true] {
        runtime.key(key.clone());
        runtime.frame(0.017);
        fake.updates
            .send(Update::Tab(id, TabUpdate::WebFullscreen(full)))
            .unwrap();
        runtime.frame(0.017);
        if !full {
            for focused in [false, true] {
                runtime.window_focus(focused);
                runtime.update(|state, tx| crate::app::on_window_focus(state, focused, tx));
                runtime.frame(0.017);
            }
        }
        runtime.key_up(key.clone());
        runtime.frame(0.017);
        let keys = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(tab, ViewCommand::Key(key)) if tab == id => Some(key.pressed),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(keys, [true, false], "entering={full}");
    }
}

#[test]
fn fullscreen_resizes_even_when_the_compositor_keeps_the_window_size() {
    let (mut runtime, fake) = super::page_undo::window();
    runtime.poll = Some(crate::app::poll);
    let id = runtime.state.browser.active_tab().unwrap().id();
    runtime.frame(0.016);
    fake.updates
        .send(Update::Tab(id, TabUpdate::WebFullscreen(true)))
        .unwrap();
    runtime.frame(0.016);
    runtime.frame(0.1);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::View(
            _,
            ViewCommand::Resize {
                width: 1280,
                height: 800,
                ..
            }
        )
    )));
}

#[cfg(target_os = "linux")]
#[test]
fn old_layout_stays_until_the_page_has_laid_out_for_fullscreen() {
    let (mut runtime, fake) = super::page_undo::window();
    runtime.poll = Some(crate::app::poll);
    let id = runtime.state.browser.active_tab().unwrap().id();
    runtime.frame(0.016);
    runtime.frame(0.1);
    let resizes = || {
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(_, ViewCommand::Resize { width, height, .. }) => {
                    Some((width, height))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let windowed = runtime.state.browser.active_tab().unwrap().engine.viewport;
    let (width, height, _) = windowed.unwrap();
    resizes();
    for (full, size) in [(true, (1280, 800)), (false, (width * 2, height * 2))] {
        if !full {
            runtime.set_viewport((1280., 800.), 2.);
            runtime.frame(0.1);
            runtime.frame(0.1);
            resizes();
        }
        fake.updates
            .send(Update::Tab(id, TabUpdate::FullscreenAsked(full)))
            .unwrap();
        for _ in 0..10 {
            runtime.frame(0.016);
        }
        assert_eq!(resizes(), [size], "entering={full}");
        assert_eq!(
            runtime.state.browser.fullscreen_tab().is_some(),
            !full,
            "the old layout stays"
        );
        fake.updates
            .send(Update::Tab(id, TabUpdate::WebFullscreen(full)))
            .unwrap();
        for _ in 0..10 {
            runtime.frame(0.016);
        }
        assert_eq!(resizes(), [], "the page already has its size");
        assert_eq!(runtime.state.browser.fullscreen_tab().is_some(), full);
    }
}

/// Whether the next plain `f` goes to page `id`, as YouTube's fullscreen key needs.
fn page_takes_f(
    runtime: &mut elaris_ui::Runtime<crate::app::AppState>,
    fake: &crate::engine::FakeEngine,
    id: crate::tab::TabId,
) -> bool {
    fake.commands.try_iter().for_each(drop);
    runtime.key(KeyEvent {
        key: Key::Text("f".into()),
        mods: Mods::default(),
    });
    runtime.frame(0.016);
    fake.commands
        .try_iter()
        .any(|command| matches!(command, Command::View(tab, ViewCommand::Key(_)) if tab == id))
}

#[test]
fn page_takes_keys_at_startup_without_a_click() {
    let mut state = crate::app::AppState::new(Some("youtube.com"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.window_focus(true);
    for _ in 0..5 {
        runtime.frame(0.05);
    }
    let id = runtime.state.browser.active_tab().unwrap().id();
    assert!(page_takes_f(&mut runtime, &fake, id));
}

#[test]
fn page_takes_keys_after_its_sidebar_tab_is_clicked() {
    let (mut runtime, fake) = super::page_undo::window();
    runtime.poll = Some(crate::app::poll);
    let first = runtime.state.browser.active_tab().unwrap().id();
    let video = runtime.state.browser.open_tab("youtube.com").unwrap();
    runtime.state.browser.activate_tab(first);
    runtime.update(|_, _| {});
    runtime.frame(0.1);
    let (x, y) = runtime.find(&format!("tab-{}", video.raw())).unwrap();
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.1);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), video);
    assert!(page_takes_f(&mut runtime, &fake, video));
}

#[test]
fn page_keeps_keys_after_a_press_that_focuses_nothing_else() {
    for spot in ["empty sidebar", "toggle-sidebar", "back"] {
        let (mut runtime, fake) = super::page_undo::window();
        runtime.poll = Some(crate::app::poll);
        runtime.frame(0.1);
        let id = runtime.state.browser.active_tab().unwrap().id();
        let (x, y) = if spot == "empty sidebar" {
            let ([x, y, w, h], _) = runtime.presented("sidebar").unwrap();
            (x + w / 2.0, y + h * 0.7)
        } else {
            runtime.find(spot).unwrap()
        };
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        for _ in 0..3 {
            runtime.frame(0.1);
        }
        assert!(page_takes_f(&mut runtime, &fake, id), "{spot}");
    }
}

#[test]
fn split_page_takes_keys_when_fullscreen_lands_as_focus_clears() {
    let (mut runtime, fake) = super::page_undo::window();
    runtime.poll = Some(crate::app::poll);
    let id = runtime.state.browser.active_tab().unwrap().id();
    runtime.update(|state, tx| {
        let other = state.browser.open_tab("other.example").unwrap();
        state.browser.split = crate::browser::split::Split::of(&[other, id], 0.5);
        state.browser.activate_tab(id);
        tx.focus_when_shown(crate::ui::viewport::focus_key(&state.browser), false);
    });
    runtime.frame(0.15);
    runtime.frame(0.15);
    runtime.update(|_, tx| tx.blur());
    runtime.frame(0.016);
    // The next poll is the first to see focus gone.
    fake.updates
        .send(Update::Tab(id, TabUpdate::WebFullscreen(true)))
        .unwrap();
    for _ in 0..3 {
        runtime.frame(0.1);
    }
    assert!(runtime.state.browser.fullscreen_tab().is_some());
    assert!(page_takes_f(&mut runtime, &fake, id));
}

#[cfg(target_os = "linux")]
#[test]
fn fullscreen_answers_once_when_the_target_size_is_known() {
    for (already_full, target) in [
        (true, (1280, 800)),
        (false, (1280, 800)),
        (false, (1920, 1080)),
    ] {
        let (mut runtime, fake) = super::page_undo::window();
        runtime.poll = Some(crate::app::poll);
        runtime.frame(0.1);
        runtime.state.browser.set_viewport([1280., 800.]);
        let id = runtime.state.browser.active_tab().unwrap().id();
        let resizes = || {
            fake.commands
                .try_iter()
                .filter_map(|command| match command {
                    Command::View(tab, ViewCommand::Resize { width, height, .. }) if tab == id => {
                        Some((width, height))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        resizes();
        assert_eq!(
            runtime.state.browser.active_tab().unwrap().engine.viewport,
            Some((1280, 800, 1.0))
        );
        if already_full {
            runtime.state.fullscreen.observe_window(true, false);
        }
        fake.updates
            .send(Update::Tab(id, TabUpdate::FullscreenAsked(true)))
            .unwrap();
        runtime.frame(0.001);
        if !already_full {
            assert!(resizes().is_empty());
            runtime
                .state
                .browser
                .confirm_fullscreen_size((target.0 as u32, target.1 as u32), 1.0);
            if target != (1280, 800) {
                assert!(resizes().is_empty());
                runtime.set_viewport((1920., 1080.), 1.);
                runtime.frame(0.001);
                runtime.frame(0.001);
            }
        }
        assert_eq!(resizes(), [target]);
        fake.updates
            .send(Update::Tab(id, TabUpdate::WebFullscreen(true)))
            .unwrap();
        runtime.frame(0.001);
        runtime.frame(0.001);
        assert!(resizes().is_empty());
        fake.updates
            .send(Update::Tab(id, TabUpdate::FullscreenAsked(false)))
            .unwrap();
        runtime.frame(0.001);
        assert_eq!(resizes(), [(1280, 800)]);
        runtime.frame(0.1);
        assert!(resizes().is_empty());
    }
}

#[test]
fn making_a_space_over_a_fullscreen_page_opens_the_creator_in_a_dialog() {
    let plain = |key| KeyEvent {
        key,
        mods: Mods::default(),
    };
    let new_space = |runtime: &mut elaris_ui::Runtime<crate::app::AppState>| {
        runtime.update(|state, tx| {
            crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::NewSpace, tx);
        });
        settle(runtime);
    };
    for collapsed in [false, true] {
        let (mut runtime, fake) = super::page_undo::window();
        runtime.poll = Some(crate::app::poll);
        let id = runtime.state.browser.active_tab().unwrap().id();
        runtime.update(|state, _| state.sidebar.collapsed = collapsed);
        let show_fullscreen = |runtime: &mut elaris_ui::Runtime<crate::app::AppState>, full| {
            fake.updates
                .send(Update::Tab(id, TabUpdate::WebFullscreen(full)))
                .unwrap();
            settle(runtime);
        };
        show_fullscreen(&mut runtime, true);
        assert!(runtime.state.browser.fullscreen_tab().is_some());

        new_space(&mut runtime);
        assert!(runtime.presented("space-editor-layer").is_some());
        assert_eq!(creators(&runtime), 1, "collapsed={collapsed}");
        assert!(
            runtime
                .elements()
                .iter()
                .any(|el| el.focused && el.key.as_deref() == Some("space-name"))
        );
        runtime.key(plain(Key::Escape));
        settle(&mut runtime);
        assert!(!runtime.state.making_space());
        assert_eq!(creators(&runtime), 0, "collapsed={collapsed}");
        assert!(
            runtime.state.browser.fullscreen_tab().is_some(),
            "Escape closes the dialog, not the fullscreen page"
        );

        // Leaving fullscreen keeps the draft in the dialog and the sidebar as it was.
        new_space(&mut runtime);
        runtime.key(plain(Key::Text("Reading".into())));
        runtime.frame(0.016);
        show_fullscreen(&mut runtime, false);
        assert!(runtime.presented("space-editor-layer").is_some());
        assert_eq!(creators(&runtime), 1, "collapsed={collapsed}");
        assert_eq!(runtime.state.sidebar.collapsed, collapsed);
        let editor = runtime.state.spaces_ui.editor.as_ref().unwrap();
        assert_eq!(editor.name.text, "Reading");
    }
}

fn settle(runtime: &mut elaris_ui::Runtime<crate::app::AppState>) {
    for _ in 0..60 {
        runtime.frame(0.016);
    }
}

/// How many pages that make a space are on screen.
fn creators(runtime: &elaris_ui::Runtime<crate::app::AppState>) -> usize {
    runtime
        .elements()
        .iter()
        .filter(|el| !el.exiting && el.key.as_deref() == Some("space-creator"))
        .count()
}
