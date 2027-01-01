// SPDX-License-Identifier: GPL-3.0-only

//! A two-finger swipe across the sidebar pages between spaces, through the real window.

use elaris_ui::{Env, GesturePhase, Runtime, WheelEvent};

use elaris_session::spaces::SpaceId;

use super::*;
use crate::app::space_actions::SpaceConfirm;

/// A window with two spaces, the first on screen, laid out.
fn window() -> Runtime<AppState> {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.glass_enabled = false;
    let second = state
        .browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    // Enough tabs for the list to scroll, which is when it contends for the gesture.
    for _ in 0..40 {
        state.browser.open_tab("elaris://history").unwrap();
    }
    state.browser.focus_space(state.browser.spaces().first());
    let _ = second;
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    for _ in 0..10 {
        window.frame(0.016);
    }
    window
}

fn pad(dx: f32, dy: f32, phase: GesturePhase) -> WheelEvent {
    WheelEvent::new(dx, dy)
        .phase(phase)
        .precise(true)
        .at(100.0, 300.0)
}

/// Feeds a gesture of `deltas` over the tab list, one frame apart, without lifting.
fn drag(window: &mut Runtime<AppState>, deltas: &[(f32, f32)]) {
    for (index, &(dx, dy)) in deltas.iter().enumerate() {
        let phase = if index == 0 {
            GesturePhase::Began
        } else {
            GesturePhase::Moved
        };
        window.wheel_event(pad(dx, dy, phase));
        window.frame(0.016);
    }
}

/// Where space `id`'s page is drawn, in points from the sidebar's left edge.
fn page_x(window: &Runtime<AppState>, id: SpaceId) -> Option<f32> {
    window
        .presented(&format!("space-page-{}", id.raw()))
        .map(|(rect, _)| rect[0])
}

fn swipe_window() -> (Runtime<AppState>, SpaceId, SpaceId) {
    let mut state = AppState::new(Some("https://first.example"));
    state.settings.webpage_themes = true;
    let first = state.browser.active_space();
    let second = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.focus_space(second);
    state.browser.open_tab("https://second.example").unwrap();
    state.browser.focus_space(first);
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.poll = Some(crate::app::poll);
    for _ in 0..10 {
        window.frame(0.016);
    }
    (window, first, second)
}

#[test]
fn motion_without_a_new_touch_cannot_take_over_a_released_swipe() {
    let (mut window, first, second) = swipe_window();
    let home = page_x(&window, first).unwrap();
    let width = window.state.sidebar.width;
    for (direction, to) in [(-1.0, second), (1.0, first)] {
        drag(&mut window, &[(direction * width * 1.2, 0.0)]);
        let held = page_x(&window, to).unwrap();
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.wheel_event(pad(direction * 18.0, 0.0, GesturePhase::Moved));
        window.frame(0.016);
        assert_eq!(window.state.browser.active_space(), to);
        assert!(!window.state.spaces_ui.swiping());
        let moving = page_x(&window, to).unwrap();
        assert!((moving - held) * direction > 0.0 && (home - moving) * direction > 0.0);
        window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
        window.frame(1.0);
        assert!((page_x(&window, to).unwrap() - home).abs() < 0.5);
    }
}

#[test]
fn a_new_space_preselects_the_profile_on_screen_and_takes_the_one_picked() {
    use elaris_core::context::ProfileId;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    let work = window
        .state
        .browser
        .create_space("Errands", None, None, other)
        .unwrap();
    window.update(|state, tx| state.switch_space(work, tx));
    window.update(|state, tx| state.open_space_editor(None, tx));
    for _ in 0..30 {
        window.frame(0.016);
    }
    assert!(
        window.presented("space-profile-field").is_some(),
        "the picker shows"
    );
    assert_eq!(
        window.state.spaces_ui.editor.as_ref().unwrap().profile,
        Some(other)
    );

    window.update(|state, _| state.pick_space_profile(Some(ProfileId::DEFAULT)));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Reading");
    window.update(|state, tx| state.save_space_editor(tx));
    let made = window.state.browser.active_space();
    assert_ne!(made, work);
    assert_eq!(window.state.browser.space_profile(made), ProfileId::DEFAULT);
}

#[test]
fn picking_another_profile_for_a_space_reopens_its_tabs_in_place() {
    use crate::tab::TabSection;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    let browser = &mut window.state.browser;
    browser.add_profile(other, None);
    let space = browser.active_space();
    let work = browser.spaces().neighbour(space, 1).unwrap();
    browser.focus_space(work);
    let untouched = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(space);
    let pinned = browser.open_tab("https://one.example/").unwrap();
    browser.move_tab_to(pinned, TabSection::Pinned, 0).unwrap();
    let folder = browser.create_folder(&[pinned], "Reading").unwrap();
    browser.set_folder_collapsed(folder, true);
    let active = browser.open_tab("https://two.example/").unwrap();
    let existing = browser
        .open_tab_as("https://three.example/", other)
        .unwrap();
    browser.begin_split(existing, 0);
    browser.place_split(active, 1);
    browser.activate_tab(active);
    let before: Vec<_> = browser
        .shown_tabs()
        .iter()
        .map(|tab| tab.url.clone())
        .collect();
    let count = browser.tabs().len();
    window.update(|state, tx| state.open_space_editor(Some(space), tx));
    window.update(|state, _| state.pick_space_profile(Some(other)));
    window.update(|state, tx| state.save_space_editor(tx));
    window.update(|state, tx| state.answer_space_reload(true, tx));
    assert!(window.state.spaces_ui.editor.is_none());
    let browser = &window.state.browser;
    assert_eq!(browser.space_profile(space), other);
    assert_eq!(browser.tabs().len(), count);
    assert!(
        browser
            .shown_tabs()
            .iter()
            .all(|tab| tab.profile() == other)
    );
    assert!(browser.shown_tabs().iter().map(|tab| &tab.url).eq(&before));
    assert_eq!(browser.active_tab().unwrap().url, "https://two.example/");
    assert!(browser.tab(active).is_none());
    assert_eq!(
        browser.displayed_split().unwrap().panes(),
        &[Some(existing), Some(browser.active_tab().unwrap().id())]
    );
    let pin = browser.folder_tabs(folder).next().unwrap();
    assert_eq!(pin.pinned_page().unwrap().url, "https://one.example/");
    assert!(browser.folder(folder).unwrap().collapsed);
    assert_ne!(browser.tab(untouched).unwrap().profile(), other);
}

#[test]
fn keeping_the_same_container_leaves_mixed_tabs_in_an_inactive_space_alone() {
    use elaris_core::context::ProfileId;
    let mut state = AppState::new(Some("https://home.example/"));
    let browser = &mut state.browser;
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let home = browser.active_space();
    let work = browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    browser.focus_space(work);
    let first = browser.open_tab("https://one.example/").unwrap();
    let sleeping = browser.open_tab_as("https://two.example/", other).unwrap();
    browser.tab_mut(sleeping).unwrap().asleep = true;
    let last = browser
        .open_tab_as("https://three.example/", other)
        .unwrap();
    browser.activate_tab(last);
    browser.focus_space(home);
    let tx = &mut Tx::default();
    state.open_space_editor(Some(work), tx);
    state.save_space_editor(tx);
    assert_eq!(state.browser.remembered_tab(work), Some(last));
    assert_eq!(state.browser.tab(sleeping).unwrap().profile(), other);

    state.open_space_editor(Some(work), tx);
    state.pick_space_profile(Some(ProfileId::DEFAULT));
    state.save_space_editor(tx);
    let browser = &mut state.browser;
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().unwrap().url, "https://home.example/");
    browser.focus_space(work);
    assert_eq!(browser.active_tab().unwrap().url, "https://three.example/");
    assert!(browser.tab(last).is_some() && browser.tab(sleeping).is_some());
    assert_eq!(browser.shown_tabs()[0].id(), first);
    assert!(browser.shown_tabs()[1].asleep);
    assert_eq!(browser.tab(last).unwrap().profile(), other);
}

#[test]
fn changing_a_space_profile_waits_for_live_pages_and_isolates_the_replacement() {
    use crate::engine::{Command, Engine, TabUpdate, Update};
    use elaris_core::context::ProfileId;
    for (approve, add_tab) in [(false, false), (true, true), (true, false)] {
        let mut state = AppState::new(Some("https://first.example/"));
        let other = crate::profiles::other_profile_id();
        let space = state.browser.active_space();
        let first = state.browser.active_tab().unwrap().id();
        let second = state.browser.open_tab("https://second.example/").unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.add_profile(other, None);
        for id in [first, second] {
            state.browser.tab_mut(id).unwrap().engine.pending_load = None;
        }
        let tx = &mut Tx::default();
        state.open_space_editor(Some(space), tx);
        state.pick_space_profile(Some(other));
        state.save_space_editor(tx);
        state.answer_space_reload(true, tx);
        assert!(state.spaces_ui.editor.is_none());
        for (id, answer) in [(first, true), (second, approve)] {
            assert_eq!(state.browser.active_profile(), ProfileId::DEFAULT);
            assert!(state.browser.tab(first).is_some());
            assert!(
                fake.commands
                    .try_iter()
                    .any(|cmd| cmd == Command::PreflightClose(id))
            );
            if id == second && add_tab {
                state.browser.open_tab("https://later.example/").unwrap();
            }
            fake.updates
                .send(Update::CloseDecision(id, answer))
                .unwrap();
            let polled = state.browser.poll();
            state.poll_tab_close(&polled, tx);
        }
        if !approve || add_tab {
            assert_eq!(state.browser.active_profile(), ProfileId::DEFAULT);
            assert!(state.browser.tab(first).is_some() && state.browser.tab(second).is_some());
            assert!(
                !fake
                    .commands
                    .try_iter()
                    .any(|cmd| matches!(cmd, Command::Close(_)))
            );
            continue;
        }
        let fresh = state.browser.active_tab().unwrap().id();
        assert_ne!(fresh, first);
        assert_eq!(state.browser.active_profile(), other);
        let commands: Vec<_> = fake.commands.try_iter().collect();
        assert!(commands.contains(&Command::Close(first)));
        assert!(commands.contains(&Command::Close(second)));
        assert!(commands.iter().any(|cmd| matches!(cmd,
            Command::Open(id, _, context, ..) if *id == fresh && context.key.profile() == other)));
        assert_eq!(
            commands
                .iter()
                .filter(|cmd| matches!(cmd, Command::Open(..)))
                .count(),
            1
        );
        fake.updates
            .send(Update::Tab(first, TabUpdate::Title("Old page".into())))
            .unwrap();
        state.browser.poll();
        assert_ne!(state.browser.active_tab().unwrap().title, "Old page");
    }
}

#[test]
fn the_space_editor_lists_the_search_providers_of_the_profile_picked() {
    use elaris_core::address::CustomSearchEngine;
    use elaris_core::context::ProfileId;
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    window.state.settings.custom_search_engines =
        vec![CustomSearchEngine::new("kagi", "Kagi", "https://kagi.com/search?q=%s").unwrap()];
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.update(|state, _| state.pick_space_engine(Some("kagi".into())));
    let listed = |state: &crate::app::AppState| {
        state
            .space_editor_settings()
            .custom_search_engines
            .iter()
            .any(|engine| engine.key() == "kagi")
    };
    assert!(listed(&window.state));

    window.update(|state, _| state.pick_space_profile(Some(other)));
    let editor = window.state.spaces_ui.editor.as_ref().unwrap();
    assert!(!listed(&window.state), "the other profile has no Kagi");
    assert_eq!(editor.engine, None, "a provider it lacks is dropped");

    window.update(|state, _| state.pick_space_profile(Some(ProfileId::DEFAULT)));
    assert!(listed(&window.state));
}

#[test]
fn the_last_space_of_a_profile_can_change_it_and_asks_before_deleting_its_favourites() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let (work, play) = (host.create("Work").unwrap(), host.create("Play").unwrap());
    let mut state = AppState::new(Some("https://home.example/"));
    assert_eq!(state.represent_profile(work.raw()), Some(work));
    let space = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let favourite = state
        .browser
        .restore_tab_into(
            "https://mail.example/",
            "Work mail",
            true,
            crate::tab::TabSection::Favourite,
            space,
            work,
        )
        .unwrap();
    let tx = &mut Tx::default();
    state.open_space_editor(Some(space), tx);
    state.ask_delete_space(tx);
    assert!(matches!(
        &state.spaces_ui.editor.as_ref().unwrap().confirm,
        Some(SpaceConfirm::Favourites { delete, .. }) if delete.favourites() == [favourite]
    ));
    state.delete_space_confirmed(tx);
    state.cancel_delete_space();
    assert!(state.browser.spaces().get(space).is_some());
    assert_eq!(state.browser.space_profile(space), work);

    state.pick_space_profile(Some(play));
    state.save_space_editor(tx);
    assert!(state.spaces_ui.editor.is_none());
    assert_eq!(state.browser.space_profile(space), play);
    let kept = state.browser.tab(favourite).unwrap();
    assert_eq!(kept.profile(), work);
    assert_eq!(state.browser.home_space(kept), None);
    assert!(
        state.represented.contains_key(&work),
        "the hidden favourite still uses its profile"
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn separate_space_profiles_are_created_only_on_save_and_can_be_shared() {
    let mut window = window();
    let dir = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    let original = window.state.browser.active_profile();
    let count = || host.list().unwrap().len();
    let initial = count();
    window.update(|state, tx| state.open_space_editor(None, tx));
    assert_eq!(
        window.state.spaces_ui.editor.as_ref().unwrap().profile,
        Some(original)
    );
    window.state.pick_space_profile(None);
    window.update(|state, tx| state.save_space_editor(tx));
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    window.state.close_space_editor();
    assert_eq!(count(), initial);

    window.update(|state, tx| state.open_space_editor(None, tx));
    window.state.pick_space_profile(None);
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Research");
    assert_eq!(count(), initial);
    window.update(|state, tx| state.save_space_editor(tx));
    assert!(window.state.spaces_ui.editor.is_none());
    let created = window.state.browser.active_profile();
    assert_ne!(created, original);
    assert_eq!(count(), initial + 1);
    assert!(
        host.list()
            .unwrap()
            .iter()
            .any(|p| p.id == created && p.name == "Research")
    );
    assert!(window.state.browser.profile_lease(created).is_some());

    window.update(|state, tx| state.open_space_editor(None, tx));
    window.state.pick_space_profile(Some(original));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Shared");
    window.update(|state, tx| state.save_space_editor(tx));
    assert_eq!(window.state.browser.active_profile(), original);
    assert_eq!(count(), initial + 1);
}

fn press_editor(window: &mut Runtime<AppState>, key: &str) {
    let (x, y) = window.find(key).unwrap_or_else(|| panic!("missing {key}"));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
}

fn icon_drawer() -> Runtime<AppState> {
    let mut window = window();
    window.poll = Some(crate::app::poll);
    let id = window.state.browser.active_space();
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    settle(&mut window);
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    window
}

#[test]
fn space_icon_drawer_retarget_and_reopen_cancel_the_previous_landing() {
    let mut window = icon_drawer();
    press_editor(&mut window, "space-icon-moon");
    window.frame(0.0);
    window.frame(0.12);
    press_editor(&mut window, "space-icon-camera");
    window.frame(0.0);
    window.frame(0.15);
    assert!(window.presented("space-icons").is_some());
    assert_eq!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .icon
            .as_deref(),
        Some("camera")
    );
    press_editor(&mut window, "space-icon-button");
    window.frame(0.04);
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .icon_lands_at
            .is_none()
    );
    press_editor(&mut window, "space-icon-button");
    settle(&mut window);
    assert!(window.presented("space-icons").is_some());
    window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-camera")));
}

#[test]
fn editing_a_space_with_its_own_profile_keeps_container_and_search() {
    let state = AppState::new(Some("elaris://newtab"));
    let mut window = Runtime::new(state, crate::ui::view, (1080.0, 720.0), Env::default());
    window.state.settings.containers_enabled = true;
    let id = window.state.browser.active_space();
    for single in [true, false] {
        if !single {
            let other = crate::profiles::other_profile_id();
            window.state.browser.add_profile(other, None);
            window
                .state
                .browser
                .create_space("Work", None, None, other)
                .unwrap();
        }
        window.update(|state, tx| state.open_space_editor(Some(id), tx));
        settle(&mut window);
        assert!(window.presented("space-container-field").is_none());
        assert!(window.presented("space-separate-profile").is_some());
        assert!(window.presented("space-profile-field").is_none());
        press_editor(&mut window, "space-more");
        settle(&mut window);
        for key in ["space-move--1", "space-move-1", "space-delete"] {
            assert_eq!(window.presented(key).is_none(), single, "{key}");
        }
        assert!(window.presented("space-profile-field").is_some());
        assert!(window.presented("space-container-field").is_none());
        assert!(window.presented("space-search-engine-field").is_some());
    }
}

#[test]
fn open_space_pickers_survive_a_screen_reader_change() {
    for key in [
        AppState::SPACE_PROFILE_PICKER,
        AppState::SPACE_SEARCH_ENGINE_PICKER,
    ] {
        let mut window = window();
        window
            .state
            .profile_directory
            .push(elaris_core::profiles::ProfileInfo {
                id: elaris_core::context::ProfileId::DEFAULT,
                name: "Personal".into(),
                state: elaris_core::profiles::ProfileState::Active,
                color: None,
                icon: None,
            });
        let id = window.state.browser.active_space();
        window.update(|state, tx| state.open_space_editor(Some(id), tx));
        settle(&mut window);
        press_editor(&mut window, "space-more");
        settle(&mut window);
        press_editor(&mut window, &format!("{key}-field"));
        settle(&mut window);
        assert_eq!(window.state.open_dropdown, Some(key));
        crate::ui::components::menu::with_native(|| {
            window.update(|_, _| {});
            settle(&mut window);
            press_editor(&mut window, &format!("{key}-item0"));
            settle(&mut window);
            assert_eq!(window.state.open_dropdown, None);
        });
    }
}

#[test]
fn a_new_space_keeps_the_engine_picked_after_its_profile() {
    let mut window = window();
    let other = crate::profiles::other_profile_id();
    window.state.browser.add_profile(other, None);
    window.update(|state, tx| state.open_space_editor(None, tx));
    window.update(|state, _| state.pick_space_profile(Some(other)));
    window.state.pick_space_engine(Some("brave".into()));
    window.state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Reading");
    window.update(|state, tx| state.save_space_editor(tx));
    let id = window.state.browser.active_space();
    let made = window.state.browser.spaces().get(id).unwrap();
    assert_eq!(made.search_engine.as_deref(), Some("brave"));
    assert_eq!(window.state.browser.space_profile(id), other);
    window.update(|state, tx| state.open_space_editor(Some(id), tx));
    window.frame(1.0);
    press_editor(&mut window, "space-more");
    settle(&mut window);
    for key in ["space-search-engine-field", "space-search-engine-item1"] {
        let (x, y) = window.find(key).unwrap();
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        for _ in 0..40 {
            window.frame(0.016);
        }
    }
    let editor = window.state.spaces_ui.editor.as_ref().unwrap();
    let engine = editor.engine.clone();
    assert!(engine.is_some());
    window.update(|state, tx| state.save_space_editor(tx));
    let browser = &window.state.browser;
    let made = browser.spaces().get(browser.active_space()).unwrap();
    assert_eq!(made.name, "Reading");
    assert_eq!(made.search_engine, engine);
    assert_eq!(browser.space_profile(made.id), other);
}

fn lift_before_new_touch(window: &mut Runtime<AppState>) {
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Began).momentum(true));
    window.wheel_event(pad(0.0, 0.0, GesturePhase::Ended).momentum(true));
}

#[test]
fn catching_a_cancelled_swipe_uses_the_neighbour_for_window_and_page_grain() {
    let mut window = window();
    let first = window.state.browser.active_space();
    let second = window.state.neighbour_space(1).unwrap();
    window.update(|state, tx| {
        state.settings.webpage_themes = false;
        state.settings.grain_enabled = false;
        state.browser.set_space_theme(
            second,
            Some(elaris_session::spaces::SpaceTheme {
                noise: 100,
                ..Default::default()
            }),
        );
        let third = state
            .browser
            .create_space("Third", None, None, state.browser.active_profile())
            .unwrap();
        state.browser.focus_space(third);
        state.browser.open_tab("elaris://history").unwrap();
        state.browser.focus_space(first);
        tx.settle();
    });
    window.frame(1.0);
    window.update(|state, tx| state.switch_space_beside(2, tx));
    settle(&mut window);
    let grain = |ui: &mut Runtime<AppState>| {
        ["window-grain", "pane-grain-0"]
            .map(|key| ui.capture_subtree_pixels(key).unwrap().rgba()[3])
    };
    let width = window.state.sidebar.width;
    drag(&mut window, &[(width * 0.8, 0.0)]);
    let [outside, inside] = grain(&mut window);
    assert!(
        outside > 0 && outside == inside,
        "{outside} vs {inside}, offset {}",
        window.state.spaces_ui.position
    );
    lift_before_new_touch(&mut window);
    window.frame(0.032);
    let returning = grain(&mut window);
    drag(&mut window, &[(10.0, 0.0)]);
    assert!(window.state.spaces_ui.swiping());
    let caught = grain(&mut window);
    assert!(caught[0] > 0 && caught[0] == caught[1]);
    assert!(
        caught[0].abs_diff(returning[0]) <= 1,
        "{returning:?} -> {caught:?}"
    );
}

#[test]
fn a_swipe_previews_the_next_profiles_own_glass_and_grain() {
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let work = profiles.services(other).unwrap();
    let mut state = AppState::new(Some("https://first.example"));
    state.settings.webpage_themes = false;
    state.settings.grain_enabled = false;
    state.settings.glass_enabled = false;
    let mut look = state.settings.clone();
    look.glass_enabled = true;
    look.grain_enabled = true;
    look.grain = 100;
    work.shared().sharing().choose(Default::default(), &look);
    work.shared().publish_settings(&look);
    state.browser.add_profile(other, None);
    state.represented.insert(other, work);
    let first = state.browser.active_space();
    state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(first);
    let mut window = Runtime::new(state, crate::ui::view, (960.0, 640.0), Env::default());
    window.set_window_backdrop_supported(elaris_ui::WindowBackdrop::Blur, true);
    settle(&mut window);
    let width = window.state.sidebar.width;
    drag(&mut window, &[(-width, 0.0)]);
    assert!(window.state.spaces_ui.swiping());
    assert!(crate::ui::theme::window_glass_requested(&window.state));
    assert!(
        window
            .capture_subtree_pixels("window-grain")
            .unwrap()
            .rgba()[3]
            > 0
    );
}
