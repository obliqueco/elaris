// SPDX-License-Identifier: GPL-3.0-only

use super::pinned_tabs::{approve_close, show_leave_prompt};
use super::*;
use crate::engine::{Command, Engine, FakeEngine, SessionCommand, ViewCommand};
use crate::tab::TabSection;
use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_core::paths::Paths;

const MAIL: &str = "https://mail.example.test/";

#[test]
fn containers_group_spaces_by_site_and_use_profile_names_for_defaults() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let lease = host.services(home).unwrap().lease();
    let work = lease.create_container("Work", "green").unwrap();
    let other = host.create("Client").unwrap();
    host.services(other)
        .unwrap()
        .lease()
        .create_container("Old Gmail", "pink")
        .unwrap();
    let mut state = AppState::new(Some(MAIL));
    let first = state.browser.active_space();
    state.browser.rename_space(first, "Personal");
    let reading = state
        .browser
        .create_space("Reading", None, None, home)
        .unwrap();
    state
        .browser
        .set_space_container(reading, Some(ContainerId::DEFAULT.raw()));
    let university = state
        .browser
        .create_space("University", None, None, home)
        .unwrap();
    state
        .browser
        .set_space_container(university, Some(work.raw()));
    state.publish_spaces();
    state.browser.move_space(reading, 0);
    state.browser.rename_space(first, "Home");
    state.sync_profile_directory();
    let list = state.containers();
    assert_eq!(
        list.iter().map(|s| s.label).collect::<Vec<_>>(),
        [
            host.list().unwrap()[0].name.as_str(),
            "Work",
            "Client",
            "Old Gmail"
        ]
    );
    assert_eq!(list[0].space, Some(first));
    assert_eq!((list[1].profile, list[1].container), (home, work));
    assert_eq!(list[1].color, elaris_core::appearance::AccentColor::Green);
    assert!(list[2..].iter().all(|s| s.space.is_none()));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_lone_space_can_join_a_profile_and_use_one_without_spaces() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let other = host.create("School").unwrap();
    let mut state = AppState::new(Some(MAIL));
    let first = state.browser.active_space();
    let mut tx = Tx::default();
    state.open_space_editor(Some(first), &mut tx);
    state.pick_space_profile(Some(other));
    state.save_space_editor(&mut tx);
    assert!(matches!(
        state.spaces_ui.editor.as_ref().unwrap().confirm,
        Some(crate::app::space_actions::SpaceConfirm::Reload)
    ));
    state.answer_space_reload(false, &mut tx);
    assert_eq!(state.browser.space_profile(first), other);
    state
        .browser
        .create_space("Reading", None, None, home)
        .unwrap();
    state.open_space_editor(Some(first), &mut tx);
    state.pick_space_profile(Some(home));
    state.save_space_editor(&mut tx);
    assert_eq!(
        state.browser.space_container_key(first),
        Some((home, ContainerId::DEFAULT))
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_saved_space_without_a_container_starts_new_tabs_with_its_own_container() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let named = host
        .services(home)
        .unwrap()
        .lease()
        .create_container("Work", "blue")
        .unwrap();
    for stored in [None, Some(ContainerId::DEFAULT.raw())] {
        let mut state = AppState::new(Some(MAIL));
        state
            .browser
            .set_space_container(state.browser.active_space(), stored);
        state.open_in_container(home, named, MAIL, &mut Tx::default());
        let saved = elaris_session::encode(&[state.session_snapshot()], true).unwrap();
        let mut restored = AppState::new(None);
        restored.restore_session(&elaris_session::decode(&saved).unwrap().unwrap()[0]);
        assert_eq!(restored.browser.active_tab().unwrap().container_id(), named);
        let tab = restored.browser.open_tab(MAIL).unwrap();
        assert_eq!(
            restored.browser.tab(tab).unwrap().container_id(),
            ContainerId::DEFAULT
        );
        for window in [restored, state] {
            crate::app::unregister_window(window.window_id);
        }
    }
}

#[test]
fn new_spaces_share_separate_or_isolate_data_and_editing_preserves_the_choice() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let lease = host.services(home).unwrap().lease();
    let mut state = AppState::new(Some(MAIL));
    let mut tx = Tx::default();
    let first = state.browser.active_space();
    state.browser.rename_space(first, "Personal");
    for name in ["Reading", "University", "Client"] {
        state.switch_space(first, &mut tx);
        state.open_space_editor(None, &mut tx);
        let editor = state.spaces_ui.editor.as_mut().unwrap();
        assert_eq!(editor.profile, Some(home));
        editor.name = elaris_ui::TextEdit::new(name);
        editor.icon = Some("planet".into());
        if name == "Client" {
            state.pick_space_profile(None);
        } else if name == "University" {
            state.pick_space_container(lease.create_container("School", "blue").unwrap());
            let editor = state.spaces_ui.editor.as_ref().unwrap();
            assert_eq!(editor.name.text, name);
            assert_eq!(editor.icon.as_deref(), Some("planet"));
            assert_eq!(editor.container, lease.containers().unwrap()[0].id);
        }
        state.save_space_editor(&mut tx);
        let id = state.browser.active_space();
        let key = state.browser.space_container_key(id).unwrap();
        match name {
            "Reading" => assert_eq!(key, (home, ContainerId::DEFAULT)),
            "University" => {
                let entries = lease.containers().unwrap();
                assert_eq!(entries[0].name, "School");
                assert_eq!(key, (home, entries[0].id));
            }
            _ => {
                assert_ne!(key.0, home);
                assert_eq!(key.1, ContainerId::DEFAULT);
            }
        }
        let page = state.browser.open_tab(MAIL).unwrap();
        state.open_space_editor(Some(id), &mut tx);
        state.pick_space_profile(None);
        let editor = state.spaces_ui.editor.as_ref().unwrap();
        assert_eq!(editor.profile, Some(key.0));
        assert_eq!(editor.container, key.1);
        state.save_space_editor(&mut tx);
        assert!(state.spaces_ui.editor.is_none());
        assert_eq!(state.browser.tab(page).unwrap().site().key(), key);
    }
    assert_eq!(lease.containers().unwrap().len(), 1);
    assert_eq!(host.list().unwrap().len(), 2);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn make_a_space_reuses_named_and_whole_containers_without_creating_storage() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let lease = host.services(home).unwrap().lease();
    let mail = lease.create_container("Old Gmail", "blue").unwrap();
    let client = host.create("Client").unwrap();
    let mut state = AppState::new(None);
    for (profile, container, name) in [
        (home, mail, "Old Gmail"),
        (client, ContainerId::DEFAULT, "Client"),
    ] {
        state.make_space(profile, container, &mut Tx::default());
        let space = state.browser.active_space();
        assert_eq!(state.browser.spaces().get(space).unwrap().name, name);
        assert_eq!(
            state.browser.space_container_key(space),
            Some((profile, container))
        );
        assert_eq!(
            state.container_info(profile, container).unwrap().space,
            Some(space)
        );
        let window = state.window_for_space(space).unwrap();
        assert_eq!(
            window.browser.active_tab().unwrap().site().key(),
            (profile, container)
        );
        crate::app::unregister_window(window.window_id);
    }
    assert_eq!(host.list().unwrap().len(), 2);
    assert_eq!(lease.containers().unwrap().len(), 1);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn failed_container_creation_leaves_no_partial_space_or_storage() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let mut state = AppState::new(Some(MAIL));
    let mut tx = Tx::default();
    for separate in [false, true] {
        state.open_space_editor(None, &mut tx);
        if separate {
            state.pick_space_profile(None);
            state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("bad\nname");
            state.save_space_editor(&mut tx);
            assert!(state.spaces_ui.editor.as_ref().unwrap().error.is_some());
        } else {
            state.close_space_editor();
            state.edit_container(ProfileId::DEFAULT, None);
            state.container_editor.as_mut().unwrap().copy_extensions = false;
            state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("bad\nname");
            state.save_container(&mut tx);
            assert!(state.profile_error.is_some());
            state.close_container_editor();
        }
        assert_eq!(state.browser.spaces().len(), 1);
        assert!(lease.containers().unwrap().is_empty());
        assert_eq!(host.list().unwrap().len(), 1);
    }
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_space_default_applies_to_new_tabs_only_and_survives_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let [personal, work] =
        ["Personal", "Work"].map(|name| lease.create_container(name, "blue").unwrap());
    let mut state = AppState::new(None);
    let mut tx = Tx::default();
    let first = state.browser.active_space();
    state.open_space_editor(None, &mut tx);
    state.spaces_ui.editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Projects");
    state.pick_space_profile(Some(profile));
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    let projects = state.browser.active_space();
    assert_ne!(first, projects);
    assert_eq!(state.browser.space_container(), Some(work));
    state.container_delete = Some((profile, work));
    state.delete_container(&mut tx);
    assert!(state.profile_error.is_some());
    assert!(lease.in_container(work).is_ok());
    state.open_in_container(profile, personal, MAIL, &mut tx);
    let original = state.browser.active_tab().unwrap().id();
    crate::app::new_tab(&mut state, &mut tx);
    let new = state.browser.active_tab().unwrap();
    assert_eq!(new.container_id(), work);
    assert!(state.tab_container(new).is_none());
    assert!(
        state
            .tab_container(state.browser.tab(original).unwrap())
            .is_some()
    );
    assert_eq!(
        state.browser.tab(original).unwrap().container_id(),
        personal
    );
    let explicit = state.browser.open_tab_as(MAIL, profile).unwrap();
    assert_eq!(
        state.browser.tab(explicit).unwrap().container_id(),
        ContainerId::DEFAULT
    );
    let session = state.session_snapshot();
    let encoded = elaris_session::encode(&[session], true).unwrap();
    let session = elaris_session::decode(&encoded).unwrap().unwrap();
    let mut restored = AppState::new(None);
    restored.restore_session(&session[0]);
    assert_eq!(restored.browser.active_space(), projects);
    assert_eq!(restored.browser.space_container(), Some(work));
    let tab = restored.browser.open_tab(MAIL).unwrap();
    assert_eq!(restored.browser.tab(tab).unwrap().container_id(), work);
    restored.switch_space(first, &mut tx);
    assert_eq!(restored.browser.space_container(), None);
    for window in [restored, state] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn assigning_a_new_container_reloads_only_on_request() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let lease = host.services(home).unwrap().lease();
    let mut state = AppState::new(Some(MAIL));
    state.settings.containers_enabled = true;
    state
        .browser
        .create_space("Personal", None, None, home)
        .unwrap();
    let tab = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(tab, TabSection::Pinned, 0)
        .unwrap();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1080.0, 720.0),
        elaris_ui::Env::default(),
    );
    window.set_system_reduced_motion(true);
    window.update(|state, tx| state.open_space_editor(Some(state.browser.active_space()), tx));
    window.frame(1.0);
    let click = |window: &mut elaris_ui::Runtime<AppState>, key| {
        let (x, y) = window.find(key).unwrap_or_else(|| panic!("missing {key}"));
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        window.frame(1.0);
    };
    assert!(window.presented("space-container-field").is_none());
    window.update(|state, _| {
        state.close_space_editor();
        state.edit_container(home, None);
    });
    window.frame(1.0);
    window.state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Work");
    assert!(window.presented("space-icon-folder").is_none());
    window.update(|_, tx| tx.focus("space-icon-planet", true));
    window.frame(1.0);
    for key in [elaris_ui::Key::Right, elaris_ui::Key::Enter] {
        window.key(elaris_ui::KeyEvent {
            key,
            mods: Default::default(),
        });
        super::settle(&mut window);
    }
    assert!(window.state.open_dropdown.is_none());
    window.update(|_, tx| assert_eq!(tx.focused(), Some("space-icon-flask")));
    assert!(lease.containers().unwrap().is_empty());
    click(&mut window, "container-copy-extensions");
    assert!(
        !window
            .state
            .container_editor
            .as_ref()
            .unwrap()
            .copy_extensions
    );
    click(&mut window, "container-save");
    assert!(window.state.container_editor.is_none());
    assert_eq!(
        lease.containers().unwrap()[0].icon.as_deref(),
        Some("flask")
    );
    assert_eq!(lease.containers().unwrap().len(), 1);
    window.update(|state, tx| {
        state.open_space_editor(Some(state.browser.active_space()), tx);
        state.pick_space_container(lease.containers().unwrap()[0].id);
        state.save_space_editor(tx);
    });
    window.frame(1.0);
    assert!(window.presented("space-reload-question").is_some());
    assert_eq!(lease.containers().unwrap().len(), 1);
    click(&mut window, "space-reload");
    let work = lease.containers().unwrap()[0].id;
    let page = window.state.browser.active_tab().unwrap();
    assert_eq!(
        (page.section(), page.container_id()),
        (TabSection::Pinned, work)
    );
    assert_eq!(window.state.browser.space_container(), Some(work));

    window.update(|state, tx| {
        state.set_containers_enabled(false);
        state.open_space_editor(Some(state.browser.active_space()), tx);
    });
    window.frame(1.0);
    assert!(window.presented("space-separate-profile").is_some());
    assert!(window.presented("space-container-field").is_none());
    assert_eq!(window.state.browser.space_container(), Some(work));
    assert_eq!(
        window.state.browser.active_tab().unwrap().container_id(),
        work
    );
    crate::app::unregister_window(window.state.window_id);
}

#[test]
fn a_space_never_reuses_another_profiles_container_number() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let [personal, office] = [home, work].map(|profile| {
        host.services(profile)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap()
    });
    assert_eq!(personal, office);
    let mut state = AppState::new(Some(MAIL));
    let mut tx = Tx::default();
    let space = state.browser.active_space();
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(home));
    state.pick_space_container(personal);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(false, &mut tx);
    assert!(state.browser.active_tab().unwrap().container().is_none());
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.save_space_editor(&mut tx);
    state.answer_space_reload(false, &mut tx);
    assert_eq!(state.browser.space_container(), None);
    assert_eq!(state.browser.active_profile(), work);
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.pick_space_container(office);
    host.services(work)
        .unwrap()
        .lease()
        .delete_container(office)
        .unwrap();
    state.save_space_editor(&mut tx);
    assert!(state.spaces_ui.editor.as_ref().unwrap().error.is_some());
    assert_eq!(state.browser.space_container(), None);
    state.browser.set_space_container(space, Some(office.raw()));
    assert!(state.browser.open_tab(MAIL).is_err());
    assert_eq!(state.browser.tabs().len(), 1);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn applying_a_container_reopens_web_tabs_in_place_and_keeps_pin_folders_and_splits() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let [personal, work] =
        ["Personal", "Work"].map(|name| lease.create_container(name, "blue").unwrap());
    let mut state = AppState::new(Some(MAIL));
    let mut tx = Tx::default();
    let space = state.browser.active_space();
    let pin = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let folder = state.browser.create_folder(&[pin], "Inbox").unwrap();
    let settings = state.browser.open_tab("elaris://settings").unwrap();
    let favourite = state.browser.open_tab("https://fav.example/").unwrap();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    state.open_in_container(profile, work, "https://work.example/", &mut tx);
    let matching = state.browser.active_tab().unwrap().id();
    state.open_in_container(profile, personal, "https://other.example/", &mut tx);
    let active = state.browser.active_tab().unwrap().id();
    state.browser.begin_split(matching, 0);
    state.browser.place_split(active, 1);
    state.browser.activate_tab(active);
    let before: Vec<_> = state
        .browser
        .tabs()
        .iter()
        .map(|tab| (tab.url.clone(), tab.section()))
        .collect();
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(profile));
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(false, &mut tx);
    assert_eq!(state.browser.space_container(), Some(work));
    assert!(state.browser.tab(pin).is_some());
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    let browser = &state.browser;
    assert_eq!(browser.space_container(), Some(work));
    assert_eq!(
        before,
        browser
            .tabs()
            .iter()
            .map(|tab| (tab.url.clone(), tab.section()))
            .collect::<Vec<_>>()
    );
    assert!(browser.tab(pin).is_none() && browser.tab(active).is_none());
    let replacement = browser.folder_tabs(folder).next().unwrap();
    assert_eq!(replacement.pinned_page().unwrap().url, MAIL);
    assert_eq!(replacement.container_id(), work);
    let fresh = browser.active_tab().unwrap();
    assert_eq!(fresh.container_id(), work);
    assert_eq!(
        browser.displayed_split().unwrap().panes(),
        &[Some(matching), Some(fresh.id())]
    );
    for id in [favourite, settings] {
        assert_eq!(
            browser.tab(id).unwrap().container_id(),
            ContainerId::DEFAULT
        );
    }
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_container(ContainerId::DEFAULT);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    assert!(
        state
            .browser
            .tabs()
            .iter()
            .all(|tab| tab.container().is_none())
    );
    assert_eq!(
        state.browser.folder_tabs(folder).next().unwrap().section(),
        TabSection::Pinned
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_cancelled_container_change_keeps_the_default_and_every_tab() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let work = host
        .services(profile)
        .unwrap()
        .lease()
        .create_container("Office", "blue")
        .unwrap();
    let mut state = AppState::new(Some(MAIL));
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    let mut tx = Tx::default();
    state.open_space_editor(Some(state.browser.active_space()), &mut tx);
    state.pick_space_profile(Some(profile));
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::PreflightClose(tab))
    );
    fake.updates
        .send(crate::engine::Update::CloseDecision(tab, false))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut tx);
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert_eq!(state.browser.space_container(), None);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn moving_spaces_back_reloads_each_profiles_tabs_and_keeps_the_containers() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let school = host.create("School").unwrap();
    let mut state = AppState::new(Some("elaris://settings"));
    state.represent_profile(school.raw()).unwrap();
    let first = state.browser.active_space();
    let second = state
        .browser
        .create_space("School", None, None, school)
        .unwrap();
    let pages = [(first, home), (second, school)].map(|(space, profile)| {
        let lease = host.services(profile).unwrap().lease();
        let named = lease.create_container("Work", "blue").unwrap();
        state.browser.set_space_container(space, Some(named.raw()));
        state.browser.focus_space(space);
        let tab = state.browser.open_tab(MAIL).unwrap();
        (space, profile, named, tab)
    });
    state.browser.focus_space(first);
    state.publish_spaces();
    state.set_containers_enabled(true);
    assert_eq!(state.container_space_count(), 0);
    state.set_containers_enabled(false);
    assert_eq!(state.container_space_count(), 2);
    for (_, _, named, tab) in pages {
        assert_eq!(state.browser.tab(tab).unwrap().container_id(), named);
    }
    state.ask_move_spaces();
    state.move_spaces_back(&mut Tx::default());
    assert_eq!(state.container_space_count(), 0);
    for (space, profile, named, tab) in pages {
        assert!(state.browser.tab(tab).is_none());
        let page = state
            .browser
            .tabs()
            .iter()
            .find(|t| t.space() == space && t.url == MAIL)
            .unwrap();
        assert_eq!(
            (page.profile(), page.container_id()),
            (profile, ContainerId::DEFAULT)
        );
        assert!(
            host.services(profile)
                .unwrap()
                .lease()
                .in_container(named)
                .is_ok()
        );
    }
    crate::app::unregister_window(state.window_id);
}

#[test]
fn moving_spaces_back_includes_saved_spaces_beyond_the_window_limit() {
    use elaris_session::spaces::Spaces;
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let named = host
        .services(home)
        .unwrap()
        .lease()
        .create_container("Work", "blue")
        .unwrap();
    let mut state = AppState::new(Some("elaris://settings"));
    while state.browser.spaces().can_create() {
        state
            .browser
            .create_space("Local", None, None, home)
            .unwrap();
    }
    state.publish_spaces();
    let mut closed = Spaces::starting_in(home.raw());
    let id = closed.first();
    closed.rename(id, "Closed");
    closed.set_default_container(id, Some(named.raw()));
    let shared = state.session_shared();
    std::sync::Arc::make_mut(&mut shared.sessions().catalog).publish(&mut closed, None, id);
    state.sync_space_catalog();
    assert!(
        !state
            .browser
            .spaces()
            .all()
            .iter()
            .any(|s| s.name == "Closed")
    );
    assert_eq!(state.container_space_count(), 1);
    state.ask_move_spaces();
    state.move_spaces_back(&mut Tx::default());
    let sessions = shared.sessions();
    let saved = sessions
        .catalog
        .entries()
        .iter()
        .find(|s| s.name == "Closed")
        .unwrap();
    assert_eq!(saved.default_container, None);
    drop(sessions);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn declining_a_reload_keeps_this_windows_tabs_and_explains_why() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let named = host
        .services(home)
        .unwrap()
        .lease()
        .create_container("Work", "blue")
        .unwrap();
    let mut state = AppState::new(Some("elaris://settings"));
    let second = state
        .browser
        .create_space("Work", None, None, home)
        .unwrap();
    for space in [state.browser.active_space(), second] {
        state.browser.set_space_container(space, Some(named.raw()));
    }
    state.publish_spaces();
    let tab = state.browser.open_tab(MAIL).unwrap();
    state.browser.activate_tab(tab);
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    let mut tx = Tx::default();
    state.ask_move_spaces();
    state.move_spaces_back(&mut tx);
    assert!(
        fake.commands
            .try_iter()
            .any(|c| c == Command::PreflightClose(tab))
    );
    assert_eq!(state.container_space_count(), 2);
    fake.updates
        .send(crate::engine::Update::CloseDecision(tab, false))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut tx);
    assert!(state.poll_container_move(&mut tx));
    assert_eq!(state.container_space_count(), 2);
    assert_eq!(state.browser.tab(tab).unwrap().container_id(), named);
    assert!(
        state
            .toasts
            .shown
            .last()
            .unwrap()
            .toast
            .message
            .contains("stayed open")
    );
    crate::app::unregister_window(state.window_id);
}

fn accept_leave_prompt(state: &mut AppState, fake: &FakeEngine, tab: TabId) {
    let page = state.browser.tab_mut(tab).unwrap();
    let dialog = page.page_dialog.take().unwrap();
    state.page_prompt_answered(tab, false);
    state.browser.send(
        tab,
        ViewCommand::ReplyToDialog {
            request_id: dialog.request_id,
            response: Some(String::new()),
        },
    );
    approve_close(state, fake, tab);
}

fn move_back_pages(
    host: &crate::profiles::Profiles,
) -> (AppState, FakeEngine, ContainerId, [TabId; 2]) {
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let named = lease.create_container("Work", "blue").unwrap();
    let mut state = AppState::new(Some("elaris://settings"));
    let space = state.browser.active_space();
    state.browser.set_space_container(space, Some(named.raw()));
    let first = state.browser.open_tab(MAIL).unwrap();
    let second = state.browser.open_tab("https://other.example/").unwrap();
    state.publish_spaces();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    for id in [first, second] {
        let tab = state.browser.tab_mut(id).unwrap();
        assert!(tab.engine.opened);
        tab.engine.pending_load = None;
    }
    (state, fake, named, [first, second])
}

#[test]
fn moving_spaces_back_preserves_an_ordinary_page_prompt() {
    use crate::engine::{TabUpdate, Update};
    use elaris::engine_api::{PageDialog, PageDialogKind};

    for already_moving in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let (mut state, fake, named, [first, second]) = move_back_pages(&host);
        let mut tx = Tx::default();
        if already_moving {
            state.ask_move_spaces();
            state.move_spaces_back(&mut tx);
            show_leave_prompt(&mut state, &fake, first);
        }
        let prompt = PageDialog {
            request_id: 42,
            kind: PageDialogKind::Prompt,
            message: "Subject".into(),
            default_text: String::new(),
        };
        fake.updates
            .send(Update::Tab(second, TabUpdate::PageDialog(Some(prompt))))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut tx);
        let page = state.browser.tab_mut(second).unwrap();
        let dialog = page.page_dialog.as_mut().unwrap();
        dialog.response.replace_text("draft");
        if already_moving {
            accept_leave_prompt(&mut state, &fake, first);
            state.poll_container_move(&mut tx);
        } else {
            state.ask_move_spaces();
            state.move_spaces_back(&mut tx);
        }
        // Native preflight can dismiss an ordinary prompt before asking the page to leave.
        let mut commands = fake.commands.try_iter();
        assert!(!commands.any(|c| matches!(c, Command::PreflightClose(_))));
        assert!(!state.moving_spaces());
        assert_eq!(state.container_space_count(), 1);
        let page = state.browser.tab(second).unwrap();
        assert_eq!(page.container_id(), named);
        let dialog = page.page_dialog.as_ref().unwrap();
        assert_eq!(dialog.request_id, 42);
        assert_eq!(dialog.response.text, "draft");
        crate::app::unregister_window(state.window_id);
    }
}

#[test]
fn moving_spaces_back_keeps_a_page_edited_while_another_prompts() {
    use elaris::engine_api::devtools::{Command as DevTools, Event};

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let (mut state, fake, named, [first, second]) = move_back_pages(&host);

    let mut tx = Tx::default();
    for (asking, edited) in [(first, second), (second, first)] {
        state.ask_move_spaces();
        state.move_spaces_back(&mut tx);
        if asking == second {
            approve_close(&mut state, &fake, first);
        }
        assert!(state.browser.tab(asking).unwrap().awaiting_close);
        assert!(!state.browser.tab(edited).unwrap().awaiting_close);
        show_leave_prompt(&mut state, &fake, asking);
        assert_eq!(state.browser.active_tab().unwrap().id(), asking);
        state.activate(edited);
        let key = KeyEvent {
            key: Key::Text("x".into()),
            mods: Default::default(),
        };
        assert!(state.browser.key(&key, true, false, None));
        state.activate(asking);
        accept_leave_prompt(&mut state, &fake, asking);
        assert!(fake.commands.try_iter().any(
            |command| matches!(command, Command::View(id, ViewCommand::Key(_)) if id == edited)
        ));
        assert!(state.poll_container_move(&mut tx));
        assert_eq!(state.container_space_count(), 1);
        for id in [first, second] {
            assert_eq!(state.browser.tab(id).unwrap().container_id(), named);
        }
    }

    // A Favourite stays in the container, but its extension can still edit either target.
    let favourite = state.browser.open_tab("https://fav.example/").unwrap();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    let page = state.browser.tab_mut(favourite).unwrap();
    assert!(page.engine.opened);
    page.engine.pending_load = None;
    for source in [first, favourite] {
        for command in [
            ViewCommand::ExtensionShortcut("Alt+Shift+Y".into()),
            ViewCommand::ExtensionMenuItem(41),
            ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(7)),
        ] {
            state.ask_move_spaces();
            state.move_spaces_back(&mut tx);
            approve_close(&mut state, &fake, first);
            show_leave_prompt(&mut state, &fake, second);
            state.activate(source);
            state.browser.send(source, command);
            state.activate(second);
            accept_leave_prompt(&mut state, &fake, second);
            assert!(state.poll_container_move(&mut tx));
            assert_eq!(state.container_space_count(), 1);
            for id in [first, second] {
                assert_eq!(state.browser.tab(id).unwrap().container_id(), named);
            }
        }
    }

    state.browser.toggle_devtools(first, false);
    state
        .browser
        .devtools_mut(first)
        .unwrap()
        .receive(9, Event::Reset);
    for edit in [
        DevTools::Evaluate {
            text: "document.title = 'draft'".into(),
        },
        DevTools::Attribute {
            node: 1,
            name: "title".into(),
            text: "draft".into(),
        },
        DevTools::Text {
            node: 2,
            text: "draft".into(),
        },
    ] {
        state.ask_move_spaces();
        state.move_spaces_back(&mut tx);
        approve_close(&mut state, &fake, first);
        show_leave_prompt(&mut state, &fake, second);
        state.browser.inspect(first, edit);
        accept_leave_prompt(&mut state, &fake, second);
        assert!(state.poll_container_move(&mut tx));
        assert_eq!(state.container_space_count(), 1);
        assert_eq!(state.browser.tab(first).unwrap().container_id(), named);
    }

    state.ask_move_spaces();
    state.move_spaces_back(&mut tx);
    approve_close(&mut state, &fake, first);
    show_leave_prompt(&mut state, &fake, second);
    state.browser.inspect(first, DevTools::Inspect { node: 1 });
    accept_leave_prompt(&mut state, &fake, second);
    assert!(state.poll_container_move(&mut tx));
    assert_eq!(state.container_space_count(), 0);
    for id in [first, second] {
        assert!(state.browser.tab(id).is_none());
    }
    assert_eq!(state.browser.tab(favourite).unwrap().container_id(), named);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn moving_spaces_back_cancels_on_input_in_another_windows_extension_views() {
    use crate::engine::Update;
    use elaris::engine_api::Edit;

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let (mut state, fake, named, [first, second]) = move_back_pages(&host);
    let mut other = crate::browser::Browser::default();
    let ordinary = other.open_tab(MAIL).unwrap();
    let options = other.insert_tab(
        "moz-extension://00000000-0000-4000-8000-000000000001/options.html".into(),
        ProfileId::DEFAULT,
    );
    let (engine, views) = Engine::fake();
    other.connect(engine);
    views
        .updates
        .send(Update::ExtensionSidebarOpen(ordinary, 1, "Notes".into()))
        .unwrap();
    views
        .updates
        .send(Update::ExtensionPopup(ordinary, 2, "Notes".into()))
        .unwrap();
    other.poll();
    let sidebar = other.shown_sidebar().unwrap().page.id();
    let popup = other.peek.as_ref().unwrap().page.id();

    let mut tx = Tx::default();
    for source in [sidebar, popup, options, ordinary] {
        state.ask_move_spaces();
        state.move_spaces_back(&mut tx);
        approve_close(&mut state, &fake, first);
        show_leave_prompt(&mut state, &fake, second);
        other.send(sidebar, ViewCommand::Focus(true));
        other.send(source, ViewCommand::Edit(Edit::Commit("draft".into())));
        accept_leave_prompt(&mut state, &fake, second);
        assert!(state.poll_container_move(&mut tx));
        if source != ordinary {
            assert_eq!(state.browser.tab(first).unwrap().container_id(), named);
            assert_eq!(state.browser.tab(second).unwrap().container_id(), named);
        }
    }
    assert_eq!(state.container_space_count(), 0);
    assert!(state.browser.tab(first).is_none());
    assert!(state.browser.tab(second).is_none());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn moving_spaces_back_checks_the_initiating_profiles_current_setting_after_a_prompt() {
    for reenabled in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let home = ProfileId::DEFAULT;
        let school = host.create("School").unwrap();
        let lease = host.services(home).unwrap().lease();
        let named = lease.create_container("Work", "blue").unwrap();
        let mut state = AppState::new(None);
        state.set_containers_enabled(!reenabled);
        let first = state.browser.active_space();
        state.browser.set_space_container(first, Some(named.raw()));
        let asking = state.browser.open_tab(MAIL).unwrap();
        state.represent_profile(school.raw()).unwrap();
        let second = state
            .browser
            .create_space("School", None, None, school)
            .unwrap();
        let mut tx = Tx::default();
        state.switch_space(second, &mut tx);
        state.follow_space_profile();
        assert_eq!(state.window_profile(), school);
        state.browser.open_tab("elaris://settings").unwrap();
        state.publish_spaces();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(asking).unwrap().engine.pending_load = None;

        state.ask_move_spaces();
        state.move_spaces_back(&mut tx);
        show_leave_prompt(&mut state, &fake, asking);
        state.follow_space_profile();
        assert_eq!(state.window_profile(), home);
        assert_eq!(state.settings.containers_enabled, !reenabled);
        if reenabled {
            state.change_profile_settings(school, |settings| {
                settings.containers_enabled = true;
                Some(elaris_core::settings::SettingsChange::Containers(true))
            });
        }
        accept_leave_prompt(&mut state, &fake, asking);
        assert!(state.poll_container_move(&mut tx));
        assert!(state.browser.tab(asking).is_none());
        assert_eq!(state.browser.space_container(), reenabled.then_some(named));
        crate::app::unregister_window(state.window_id);
    }
}

#[test]
fn an_unfinished_move_keeps_the_shared_containers_so_it_can_be_repeated() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let lease = host.services(home).unwrap().lease();
    let named = Some(lease.create_container("Work", "blue").unwrap().raw());
    let mut state = AppState::new(Some("elaris://settings"));
    let space = state.browser.active_space();
    state.browser.set_space_container(space, named);
    let tab = state.browser.open_tab(MAIL).unwrap();
    state.publish_spaces();
    // This window never runs, so it never answers.
    let mut silent = AppState::new_window();
    let other = silent.window_id;
    let app = elaris_ui::App::new(crate::app_spec(AppState::new_window, false))
        .init(AppState::new_window);
    crate::app::register_app_handle(other, app.handle());

    let mut tx = Tx::default();
    state.ask_move_spaces();
    silent.ask_move_spaces();
    state.move_spaces_back(&mut tx);
    // Only one window can run the move. Closing a window that had started one would end it.
    silent.move_spaces_back(&mut tx);
    assert!(silent.moving_spaces());
    drop(silent);
    assert!(state.moving_spaces());
    assert!(state.browser.tab(tab).is_none());
    let page = state.browser.open_tab(MAIL).unwrap();
    assert!(state.browser.tab(page).unwrap().default_context());
    state.publish_spaces();
    let shared = state.session_shared();
    let saved = || shared.sessions().catalog.entries()[0].default_container;
    assert_eq!(saved(), named);
    assert!(!state.poll_container_move(&mut tx));

    crate::app::unregister_window(other);
    drop(app);
    assert!(state.poll_container_move(&mut tx));
    let toast = &state.toasts.shown.last().unwrap().toast.message;
    assert!(toast.contains("Try again"));
    assert_eq!(saved(), named);
    let current = state.browser.spaces().get(space).unwrap();
    assert_eq!(current.default_container, named);

    state.ask_move_spaces();
    state.move_spaces_back(&mut tx);
    assert_eq!((state.container_space_count(), saved()), (0, None));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn links_open_in_the_preferred_space_but_keep_their_source_login() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let personal = lease.create_container("Personal", "green").unwrap();
    let work = lease.create_container("Work", "blue").unwrap();
    let mut state = AppState::new(Some(MAIL));
    let plain = state.browser.active_tab().unwrap().id();
    state.open_in_container(profile, personal, MAIL, &mut Tx::default());
    let named = state.browser.active_tab().unwrap().id();
    let id = state
        .browser
        .create_space("Office", None, None, profile)
        .unwrap();
    state.browser.set_space_container(id, Some(work.raw()));
    state.switch_space(id, &mut Tx::default());
    state.persist_session_if_changed();
    for (source, expected) in [(plain, ContainerId::DEFAULT), (named, personal)] {
        let mut window = state.link_window(source, MAIL, false).unwrap();
        assert_eq!(
            window.browser.active_tab().unwrap().container_id(),
            expected
        );
        assert_eq!(window.browser.space_container(), Some(work));
        crate::app::new_tab(&mut window, &mut Tx::default());
        assert_eq!(window.browser.active_tab().unwrap().container_id(), work);
        crate::app::unregister_window(window.window_id);
    }
    crate::app::unregister_window(state.window_id);
}

#[test]
fn opening_here_or_in_another_space_preserves_the_source_and_uses_the_requested_site() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let mut state = AppState::new(Some(MAIL));
    let mut tx = Tx::default();
    let home = state.browser.active_space();
    let source = state.browser.active_tab().unwrap().id();
    let university = state
        .browser
        .create_space("University", None, None, profile)
        .unwrap();
    let id = lease.create_container("Campus", "pink").unwrap();
    state
        .browser
        .set_space_container(university, Some(id.raw()));
    state.open_in_container(profile, id, MAIL, &mut tx);
    let here = state.browser.active_tab().unwrap();
    assert_eq!((here.space(), here.container_id()), (home, id));
    let mut other = state.window_for_space(university).unwrap();
    assert_eq!(other.browser.active_tab().unwrap().container_id(), id);
    assert_eq!(other.browser.tabs().len(), 1);
    state.open_in_space(university, MAIL, &mut tx);
    let there = state.browser.active_tab().unwrap();
    assert_eq!((there.space(), there.container_id()), (university, id));
    assert_eq!(
        state.browser.tab(source).unwrap().container_id(),
        ContainerId::DEFAULT
    );
    other.sync_space_catalog();
    for window in [other, state] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn moving_a_tab_only_changes_its_mark_and_reload_as_replaces_just_that_tab() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let university = lease.create_container("Campus", "green").unwrap();
    let mut state = AppState::new(Some(MAIL));
    state.sync_profile_directory();
    let home = state.browser.active_space();
    state.browser.rename_space(home, "Personal");
    let campus = state
        .browser
        .create_space("University", None, None, profile)
        .unwrap();
    state
        .browser
        .set_space_container(campus, Some(university.raw()));
    let untouched = state.browser.active_tab().unwrap().id();
    state.browser.focus_space(campus);
    let page = state.browser.open_tab(MAIL).unwrap();
    let marked = |state: &AppState| {
        state
            .tab_container(state.browser.tab(page).unwrap())
            .map(|s| s.label.to_owned())
    };
    assert_eq!(marked(&state), None);
    assert!(state.browser.move_tab_to_space(page, home));
    assert_eq!(marked(&state).as_deref(), Some("Campus"));
    assert!(state.browser.move_tab_to_space(page, campus));
    assert_eq!(marked(&state), None);
    assert_eq!(state.browser.tab(page).unwrap().container_id(), university);
    state.browser.move_tab_to_space(page, home);
    state.browser.focus_space(home);
    state.browser.activate_tab(page);
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(page).unwrap().engine.pending_load = None;
    for allow in [false, true] {
        state.reload_as_space(page, home);
        assert!(
            fake.commands
                .try_iter()
                .any(|command| command == Command::PreflightClose(page))
        );
        fake.updates
            .send(crate::engine::Update::CloseDecision(page, allow))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut Tx::default());
        assert_eq!(state.browser.tab(page).is_none(), allow);
    }
    assert!(state.browser.tab(untouched).is_some());
    let copy = state.browser.active_tab().unwrap();
    assert_eq!(copy.url, MAIL);
    assert_eq!(copy.container_id(), ContainerId::DEFAULT);
    assert!(state.tab_container(copy).is_none());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn editing_containers_keeps_their_identity_and_updates_open_windows() {
    use elaris_core::appearance::AccentColor;
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let named = lease
        .create_styled_container("Old name", "blue", Some("folder"))
        .unwrap();
    let mut state = AppState::new(Some(MAIL));
    let mut other = AppState::new(Some(MAIL));
    state.sync_profile_directory();
    assert_eq!(state.container_info(profile, named).unwrap().icon, None);
    for (id, name) in [(ContainerId::DEFAULT, "Personal"), (named, "School")] {
        state.edit_existing_container(profile, id);
        let draft = state.container_editor.as_mut().unwrap();
        assert_eq!(draft.icon.as_deref(), Some("person"));
        draft.name = elaris_ui::TextEdit::new(name);
        draft.icon = Some("graduation".into());
        draft.color = AccentColor::Orange;
        state.save_container(&mut Tx::default());
        assert!(state.profile_error.is_none(), "{:?}", state.profile_error);
        other.sync_profile_directory();
        let info = other.container_info(profile, id).unwrap();
        assert_eq!(
            (info.label, info.icon, info.color),
            (name, Some("graduation"), AccentColor::Orange)
        );
    }
    assert_eq!(lease.containers().unwrap().len(), 1);
    for window in [state, other] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn a_new_container_opens_the_address_and_remains_available_as_an_extra() {
    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some(MAIL));
    let original = state.browser.active_tab().unwrap().id();
    state.new_container(MAIL);
    state.container_editor.as_mut().unwrap().copy_extensions = false;
    state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Old Gmail");
    state.save_container(&mut Tx::default());
    let tab = state.browser.active_tab().unwrap();
    assert_ne!(tab.id(), original);
    assert_eq!(tab.url, MAIL);
    let entries = state.containers();
    let extra = entries.iter().find(|s| s.label == "Old Gmail").unwrap();
    assert_eq!(extra.space, None);
    assert_eq!(extra.container, tab.container_id());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn container_tabs_keep_their_owner_through_navigation_popups_and_transfer() {
    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some(MAIL));
    let profile = ProfileId::DEFAULT;
    let ordinary = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine.clone());
    state.edit_container(profile, None);
    state.container_editor.as_mut().unwrap().copy_extensions = false;
    state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Office");
    let mut tx = Tx::default();
    state.save_container(&mut tx);
    assert!(
        state.container_editor.is_none(),
        "{:?}",
        state.profile_error
    );
    let id = state.containers_of(profile).unwrap()[0].id;
    let key = ContextKey::Persistent(profile, id);
    state.open_in_container(profile, id, MAIL, &mut tx);
    let tab = state.browser.active_tab().unwrap().id();
    assert_ne!(tab, ordinary);
    assert_eq!(state.browser.tab(ordinary).unwrap().container(), None);
    assert!(!state.extensions_manageable());
    assert!(!state.extension_actions_allowed());
    assert!(state.extension_source_tab().is_none());
    // Once an extension is turned on for this container, its button shows, but nothing there
    // manages the installed extensions.
    let access = &mut state.browser.extension_access;
    assert!(access.set("notes@example.org", profile, id, true));
    assert!(state.extension_actions_allowed());
    assert_eq!(state.extension_source_tab().unwrap().id(), tab);
    assert!(!state.extensions_manageable());
    assert!(!state.extension_controls_allowed());
    state.browser.extension_access = Default::default();
    let blank = state.browser.open_tab("elaris://newtab").unwrap();
    state.browser.navigate(blank, MAIL).unwrap();
    assert_eq!(
        state.browser.tab_engine(blank).unwrap().context(),
        ContextKey::Persistent(profile, ContainerId::DEFAULT)
    );
    state
        .browser
        .navigate_internal(
            blank,
            elaris_session::internal::InternalRoute::parse("elaris://history").unwrap(),
        )
        .unwrap();
    state.browser.navigate(blank, MAIL).unwrap();
    let copy = state.browser.duplicate_tab(tab).unwrap();
    let link = state
        .browser
        .insert_prepared(tab, MAIL.into(), 7, true)
        .unwrap();
    state.browser.insert_popup(tab, 9, true);
    let popup = state.browser.active_tab().unwrap().id();
    for page in [tab, copy, link, popup] {
        assert_eq!(state.browser.tab_engine(page).unwrap().context(), key);
    }
    state.browser.reload_clearing_cache(tab);
    let commands: Vec<_> = fake.commands.try_iter().collect();
    assert!(commands.contains(&Command::ClearCacheAndReload(tab)));
    assert!(commands.iter().any(|cmd| matches!(cmd, Command::Open(page, _, context, ..) if *page == tab && context.key == key && context.lease.as_ref().unwrap().container_id() == id)));
    assert!(commands.iter().any(|cmd| matches!(cmd, Command::AdoptPopup { source, tab: target, .. } if *source == tab && *target == popup)));
    assert!(commands.iter().any(|cmd| matches!(cmd, Command::View(page, ViewCommand::LoadPrepared { source, .. }) if *page == link && *source == tab)));
    assert!(!engine.try_send(Command::View(tab, ViewCommand::Reload)));
    engine.fake_restart();
    assert!(state.browser.poll().engine_restarted);
    assert!(fake.commands.try_iter().any(|command| {
        matches!(command, Command::Open(page, _, context, ..) if page == popup && context.key == key)
    }));
    let mut other = AppState::new(None);
    other.browser.connect(engine);
    state
        .browser
        .transfer_tab(&mut other.browser, tab, TabSection::Regular, 0)
        .unwrap();
    assert_eq!(other.browser.tab_engine(tab).unwrap().context(), key);
    let private = other.link_window(tab, MAIL, true).unwrap();
    assert!(private.browser.private);
    assert!(private.browser.site(profile, id).is_none());
    assert!(private.browser.active_tab().unwrap().container().is_none());
    for window in [private, other, state] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn moving_to_a_space_with_the_same_container_number_keeps_the_original_login() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let [personal, business] = [home, work].map(|profile| {
        host.services(profile)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap()
    });
    assert_eq!(personal, business);
    let mut state = AppState::new(Some(MAIL));
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let mut tx = Tx::default();
    state.open_in_container(home, personal, MAIL, &mut tx);
    let tab = state.browser.active_tab().unwrap().id();
    assert!(state.browser.move_tab_to_space(tab, office));
    state.switch_space(office, &mut tx);
    state.follow_space_profile();
    state.activate(tab);
    crate::app::new_tab(&mut state, &mut tx);
    let child = state.browser.active_tab().unwrap();
    assert_ne!(child.id(), tab);
    assert_eq!(
        (child.profile(), child.container_id()),
        (work, ContainerId::DEFAULT)
    );
    assert_eq!(state.browser.tab(tab).unwrap().container_id(), personal);
    let saved = state.session_snapshot();
    assert!(saved.is_supported());
    let mut restored = AppState::new(None);
    restored.restore_session(&saved);
    assert!(restored.browser.tabs().iter().any(|page| {
        page.space() == office
            && page.url == MAIL
            && page.profile() == home
            && page.container_id() == personal
    }));
    for window in [state, restored] {
        crate::app::unregister_window(window.window_id);
    }
}

/// Both profiles number their "Mail" container alike, so a copy that kept the number would land in
/// the wrong session. The source's own profile stays a choice, for its default container.
#[test]
fn opening_a_container_tab_in_a_profile_uses_the_default_container() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let [personal, business] = [home, work].map(|profile| {
        host.services(profile)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap()
    });
    assert_eq!(personal, business);
    let mut state = AppState::new(Some("https://news.example.test/"));
    state.settings.containers_enabled = true;
    state.sync_profile_directory();
    let mut tx = Tx::default();
    state.open_in_container(home, personal, MAIL, &mut tx);
    let source = state.browser.active_tab().unwrap().id();

    let point = elaris_ui::PointerPress { x: 120.0, y: 160.0 };
    state.open_context_menu(Some(source), point);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(true, 1.0),
    );
    runtime.frame(0.0);
    let rows =
        crate::ui::components::menu::open_submenu(&mut runtime, "sidebar-context-menu", "Open in");
    runtime.frame(0.1);
    let choices: Vec<_> = runtime
        .elements()
        .into_iter()
        .filter(|element| {
            element.role.starts_with("menuitem")
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with(&rows))
        })
        .collect();
    assert_eq!(choices.len(), 4);
    assert!(choices.iter().all(|choice| choice.focusable));

    for profile in [home, work] {
        runtime
            .update(|state, tx| state.open_in_container(profile, ContainerId::DEFAULT, MAIL, tx));
        let browser = &runtime.state.browser;
        let copy = browser.active_tab().unwrap();
        assert_ne!(copy.id(), source);
        assert_eq!(copy.url, MAIL);
        assert_eq!(
            (copy.profile(), copy.container_id()),
            (profile, ContainerId::DEFAULT)
        );
        let original = browser.tab(source).unwrap();
        assert_eq!(
            (original.profile(), original.container_id()),
            (home, personal)
        );
    }
    crate::app::unregister_window(runtime.state.window_id);
}

#[test]
fn changing_a_space_profile_leaves_container_tabs_with_their_owner() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let [id, same_number] = [home, work].map(|profile| {
        host.services(profile)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap()
    });
    assert_eq!(id, same_number);
    let mut state = AppState::new(Some("https://news.example.test/"));
    state.represent_profile(work.raw()).unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut tx = Tx::default();
    let space = state.browser.active_space();
    let ordinary = state.browser.active_tab().unwrap().id();
    let pinned = state
        .browser
        .open_tab("https://docs.example.test/")
        .unwrap();
    state
        .browser
        .move_tab_to(pinned, TabSection::Pinned, 0)
        .unwrap();
    let existing = state
        .browser
        .open_tab_as("https://work.example.test/", work)
        .unwrap();
    let [regular_mail, pinned_mail] = [TabSection::Regular, TabSection::Pinned].map(|section| {
        state.open_in_container(home, id, MAIL, &mut tx);
        let tab = state.browser.active_tab().unwrap().id();
        state.browser.move_tab_to(tab, section, 0).unwrap();
        // A loaded page would be asked before it unloads.
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        tab
    });
    fake.commands.try_iter().for_each(drop);

    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.save_space_editor(&mut tx);
    state.answer_space_reload(false, &mut tx);

    let browser = &state.browser;
    assert_eq!(browser.space_profile(space), work);
    assert_eq!(browser.active_tab().unwrap().id(), pinned_mail);
    assert!(browser.tab(ordinary).is_some() && browser.tab(pinned).is_some());
    assert_eq!(browser.tab(existing).unwrap().profile(), work);
    for (tab, section) in [
        (regular_mail, TabSection::Regular),
        (pinned_mail, TabSection::Pinned),
    ] {
        let page = browser.tab(tab).unwrap();
        assert_eq!((page.url.as_str(), page.section()), (MAIL, section));
        assert_eq!((page.profile(), page.container_id()), (home, id));
        assert_eq!(
            browser.tab_engine(tab).unwrap().context(),
            ContextKey::Persistent(home, id)
        );
    }
    assert_eq!(browser.tab(ordinary).unwrap().profile(), home);
    for command in fake.commands.try_iter() {
        assert!(
            !matches!(command, Command::PreflightClose(tab) | Command::Close(tab)
                if tab == regular_mail || tab == pinned_mail)
        );
        assert!(!matches!(command, Command::Open(_, _, context, ..)
            if context.key == ContextKey::Persistent(work, id)));
    }

    let saved = state.session_snapshot();
    assert!(saved.is_supported());
    let mut restored = AppState::new(None);
    restored.restore_session(&saved);
    let owners: Vec<_> = restored
        .browser
        .tabs()
        .iter()
        .filter(|tab| tab.url == MAIL)
        .map(|tab| (tab.space(), tab.profile(), tab.container_id()))
        .collect();
    assert_eq!(owners, [(space, home, id); 2]);
    for window in [state, restored] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn container_download_retries_in_its_session_or_fails_if_deleted() {
    use crate::engine::Update;
    use elaris_core::downloads::Request;

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let id = lease.create_container("Work", "blue").unwrap();
    let key = ContextKey::Persistent(profile, id);
    let mut state = AppState::new(None);
    // Test windows opt in to the profile's shared list.
    state
        .browser
        .share_downloads(profile, state.shared.downloads());
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let site = state.browser.site(profile, id).unwrap();
    let first = state
        .browser
        .start_download(Request::new(MAIL), site)
        .unwrap();
    let fail = |state: &mut AppState, download, destination| {
        assert!(fake.commands.try_iter().any(|command| {
            matches!(command, Command::InSession(scope, SessionCommand::Start(started, request))
                if scope.key == key && started == download && request.destination == destination)
        }));
        fake.updates
            .send(Update::DownloadStartFailed(download, "offline".into(), key))
            .unwrap();
        state.browser.poll();
    };
    fail(&mut state, first, None);
    let path = root.path().join("chosen.txt");
    let second = state
        .browser
        .retry_download_to(first, Some(path.clone()))
        .unwrap();
    fail(&mut state, second, Some(path));
    lease.delete_container(id).unwrap();
    assert!(state.browser.retry_download(second).is_err());
    assert!(
        fake.commands
            .try_iter()
            .all(|cmd| !matches!(cmd, Command::StartDownload(..)))
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn container_session_restores_favourites_and_refuses_deleted_owners() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let id = lease.create_container("Personal", "green").unwrap();
    let mut state = AppState::new(Some(MAIL));
    state.open_in_container(profile, id, MAIL, &mut Tx::default());
    let tab = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(tab, TabSection::Favourite, 0)
        .unwrap();
    let saved = state.session_snapshot();
    assert!(saved.is_supported());
    assert_eq!(saved.tab_container(0), Some(id.raw()));
    let mut restored = AppState::new(None);
    restored.restore_session(&saved);
    assert!(
        restored
            .browser
            .tabs()
            .iter()
            .any(|tab| tab.section() == TabSection::Favourite && tab.container_id() == id)
    );
    state.container_delete = Some((profile, id));
    state.delete_container(&mut Tx::default());
    assert!(state.profile_error.is_some());
    for window in [state, restored] {
        crate::app::unregister_window(window.window_id);
    }
    lease.delete_container(id).unwrap();
    let mut missing = AppState::new(None);
    missing.restore_session(&saved);
    assert_eq!(missing.browser.tabs().len(), 1);
    assert_eq!(
        missing.browser.tabs()[0].container_id(),
        ContainerId::DEFAULT
    );
    assert!(missing.address_error.is_some());
    crate::app::unregister_window(missing.window_id);
}

#[test]
fn deleting_a_container_waits_for_the_last_tab_close_to_reach_disk() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let id = lease.create_container("Mail", "blue").unwrap();
    let mut state = AppState::new(Some(MAIL));
    state.open_in_container(profile, id, MAIL, &mut Tx::default());
    let tab = state.browser.active_tab().unwrap().id();
    let disk = || {
        elaris_session::decode(&std::fs::read(&paths.session_file).unwrap())
            .unwrap()
            .unwrap()
            .remove(0)
    };
    state.persist_session();
    state.session_storage().unwrap().flush_on_close().unwrap();
    let saved = disk();
    assert!((0..saved.tabs.len()).any(|i| saved.tab_container(i) == Some(id.raw())));
    state.browser.close_tab(tab);
    state.container_delete = Some((profile, id));
    state.delete_container(&mut Tx::default());
    assert_eq!(state.profile_error, None);
    assert!(lease.in_container(id).is_err());
    let saved = disk();
    assert_eq!(saved.tabs.len(), 1);
    assert_eq!(saved.tab_container(0), Some(ContainerId::DEFAULT.raw()));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn container_clear_includes_dormant_sessions_only_in_the_selected_profile() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let other = host.create("Other").unwrap();
    let id = host
        .services(profile)
        .unwrap()
        .lease()
        .create_container("Work", "blue")
        .unwrap();
    assert_eq!(
        host.services(other)
            .unwrap()
            .lease()
            .create_container("Work", "blue")
            .unwrap(),
        id
    );
    let mut state = AppState::new(Some(MAIL));
    state.represent_profile(other.raw()).unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.open_clear_data();
    state.update_clear_data(|dialog| dialog.engine.site_data = true);
    state.confirm_clear_data(&mut Tx::default());
    let mut cleared = Vec::new();
    for command in fake.commands.try_iter() {
        match command {
            Command::InSession(scope, SessionCommand::ClearBrowsingData(_, _, reply)) => {
                cleared.push(scope.key);
                reply.answer(Ok(()));
            }
            Command::ClearBrowsingData(_, _, reply) => {
                cleared.push(ContextKey::DEFAULT);
                reply.answer(Ok(()));
            }
            _ => {}
        }
    }
    assert_eq!(
        cleared,
        [ContextKey::DEFAULT, ContextKey::Persistent(profile, id)]
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn moving_selected_tabs_to_a_space_of_another_profile_keeps_their_owners() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let mail = host
        .services(home)
        .unwrap()
        .lease()
        .create_container("Mail", "blue")
        .unwrap();
    let mut state = AppState::new(Some("https://favourite.example/"));
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let favourite = state.browser.active_tab().unwrap().id();
    let [pinned, foldered, plain, last] = ["pinned", "foldered", "plain", "last"].map(|name| {
        state
            .browser
            .open_tab(&format!("https://{name}.example/"))
            .unwrap()
    });
    state.open_in_container(home, mail, MAIL, &mut Tx::default());
    let contained = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    state
        .browser
        .move_tab_to(pinned, TabSection::Pinned, 0)
        .unwrap();
    state.browser.create_folder(&[foldered], "Later").unwrap();
    state.activate(favourite);
    state.tab_selection = vec![favourite, contained, plain, last, foldered, pinned];
    let moving: Vec<_> = state
        .browser
        .space_tabs()
        .map(Tab::id)
        .filter(|tab| *tab != favourite)
        .collect();
    assert_eq!(moving.len(), 5);

    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1040.0, 760.0),
        elaris_ui::Env::new(true, 1.0),
    );
    runtime.frame(0.0);
    super::tabs::pick_tab_submenu_item(&mut runtime, plain, "Move to Space", "Office");

    let browser = &runtime.state.browser;
    let arrived: Vec<_> = browser
        .tabs()
        .iter()
        .filter(|tab| tab.section() != TabSection::Favourite && tab.space() == office)
        .collect();
    assert_eq!(
        arrived.iter().map(|tab| tab.id()).collect::<Vec<_>>(),
        moving
    );
    for tab in arrived {
        let owner = if tab.id() == contained {
            mail
        } else {
            ContainerId::DEFAULT
        };
        assert_eq!((tab.profile(), tab.container_id()), (home, owner));
        assert_eq!(tab.section() == TabSection::Pinned, tab.id() == pinned);
        assert_eq!(tab.folder(), None);
    }
    let favourite_tab = browser.tab(favourite).unwrap();
    assert_eq!(favourite_tab.section(), TabSection::Favourite);
    assert_eq!(browser.active_tab().map(Tab::id), Some(favourite));
    crate::app::unregister_window(runtime.state.window_id);
}

#[test]
fn clearing_data_reaches_healthy_containers_beside_a_damaged_one() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let [damaged, healthy] =
        ["Clients", "Mail"].map(|name| lease.create_container(name, "blue").unwrap());
    super::damage_container(&lease, damaged);
    let mut state = AppState::new(Some(MAIL));
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.open_clear_data();
    state.update_clear_data(|dialog| dialog.engine.site_data = true);
    state.confirm_clear_data(&mut Tx::default());
    let cleared: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|command| match command {
            Command::InSession(scope, SessionCommand::ClearBrowsingData(..)) => Some(scope.key),
            _ => None,
        })
        .collect();
    assert_eq!(cleared, [ContextKey::Persistent(profile, healthy)]);
    assert!(state.clear_data_failure().is_some());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_closed_window_that_blocks_a_container_deletion_can_be_reopened() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let [id, other] = ["Clients", "Mail"].map(|name| lease.create_container(name, "blue").unwrap());
    let mut state = AppState::new(Some(MAIL));
    let delete = |state: &mut AppState| {
        state.container_delete = Some((profile, id));
        state.delete_container(&mut Tx::default());
    };
    state.open_in_container(profile, id, MAIL, &mut Tx::default());
    let tab = state.browser.active_tab().unwrap().id();
    delete(&mut state);
    assert!(state.profile_error.is_some());
    assert!(
        state.toasts.shown.is_empty(),
        "an open window needs no offer"
    );

    let saved = [id, other].map(|container| {
        let mut window = AppState::new(None);
        window.open_in_container(profile, container, MAIL, &mut Tx::default());
        let session = window.session_snapshot();
        crate::app::unregister_window(window.window_id);
        session
    });
    state.session_shared().sessions().guard_skipped(saved);
    state.browser.close_tab(tab);
    delete(&mut state);
    assert!(state.profile_error.is_some());
    assert!(lease.in_container(id).is_ok());
    let offer = &state.toasts.shown.last().unwrap().toast;
    assert_eq!(offer.action.as_ref().unwrap().label, "Restore");

    let mut windows =
        state.reopen_skipped_windows(|session| session.uses_container(profile.raw(), id.raw()));
    assert_eq!(windows.len(), 1, "only the windows holding this container");
    let mut window = windows.remove(0);
    let tab = window.browser.active_tab().unwrap();
    assert_eq!((tab.profile(), tab.container_id()), (profile, id));
    let tab = tab.id();
    window.browser.close_tab(tab);
    window.persist_session();
    delete(&mut state);
    assert_eq!(state.profile_error, None);
    assert!(lease.in_container(id).is_err());
    for window in [state, window] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn a_favourite_shown_in_another_space_says_where_it_went() {
    for separate in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let home = ProfileId::DEFAULT;
        let work = host.create("Work").unwrap();
        let mail = host
            .services(home)
            .unwrap()
            .lease()
            .create_container("Mail", "blue")
            .unwrap();
        let mut state = AppState::new(Some("https://home.example/"));
        state.represent_profile(work.raw()).unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.set_separate_favourites(separate);
        let personal = state.browser.active_space();
        let mut tx = Tx::default();
        let office = state
            .browser
            .create_space("Office", None, None, work)
            .unwrap();
        state.switch_space(office, &mut tx);
        state.follow_space_profile();
        state.open_in_container(home, mail, MAIL, &mut tx);
        let tab = state.browser.active_tab().unwrap().id();
        let below = state
            .browser
            .open_tab_as("https://work.example/", work)
            .unwrap();
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1040.0, 760.0),
            elaris_ui::Env::new(false, 1.0),
        );
        super::settle(&mut runtime);
        assert!(runtime.state.tab_drag.tab_rect(tab).is_some());
        fake.commands.try_iter().for_each(drop);

        runtime
            .update(|state, tx| state.move_tab_to_section_animated(tab, TabSection::Favourite, tx));
        assert!(runtime.state.tab_drag.visual().is_none());
        for _ in 0..60 {
            runtime.frame(1.0 / 60.0);
        }
        let covered = runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some("tab-drag-visual"));
        assert!(!covered, "no card is left over the next tab");
        let state = &runtime.state;
        assert_eq!(state.browser.active_space(), office);
        assert_eq!(state.browser.active_tab().map(Tab::id), Some(below));
        assert_eq!(state.toasts.shown.len(), 1);
        let name = &state.browser.spaces().get(personal).unwrap().name;
        assert_eq!(
            state.toasts.shown[0].toast.message,
            format!("Added to Favourites in {name}")
        );
        let page = state.browser.tab(tab).unwrap();
        assert_eq!((page.profile(), page.container_id()), (home, mail));
        assert_eq!(page.favourite_space(), separate.then_some(personal));

        let toast = state.toasts.shown[0].id;
        runtime.update(|state, tx| crate::toast::Toasts::run_action(state, toast, tx));
        runtime.frame(1.0 / 60.0);
        let state = &runtime.state;
        assert_eq!(state.browser.active_space(), personal);
        assert_eq!(state.browser.active_tab().map(Tab::id), Some(tab));
        assert_eq!(
            state.browser.tab_engine(tab).unwrap().context(),
            ContextKey::Persistent(home, mail)
        );
        assert!(
            !fake.commands.try_iter().any(|command| matches!(
                command,
                Command::Open(page, ..) | Command::Close(page) if page == tab
            )),
            "the page keeps running"
        );
        crate::app::unregister_window(runtime.state.window_id);
    }
}

#[test]
fn container_tabs_keep_their_title_width_and_accessible_name() {
    use elaris_core::settings::{AddressBarPosition, TabLayout};
    const TITLE: &str = "Quarterly";
    const HOST: &str = "inbox.accounts.mail.example.test";
    type Setup = fn(&mut AppState);
    type Window = elaris_ui::Runtime<AppState>;
    let layouts: [Setup; 4] = [
        |state| state.set_tab_layout(TabLayout::Horizontal),
        |state| state.set_address_bar(AddressBarPosition::Sidebar),
        |state| state.set_address_bar(AddressBarPosition::Toolbar),
        |state| state.set_address_bar(AddressBarPosition::CompactToolbar),
    ];
    let find = |window: &Window, key: &str| {
        window
            .elements()
            .into_iter()
            .find(|element| !element.exiting && element.key.as_deref() == Some(key))
    };
    let inside = |outer: [f32; 4], inner: [f32; 4]| {
        inner[0] >= outer[0] - 0.5
            && inner[1] >= outer[1] - 0.5
            && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
            && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
    };
    for (layout, setup) in layouts.into_iter().enumerate() {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let home = ProfileId::DEFAULT;
        let lease = host.services(home).unwrap().lease();
        let mail = lease.create_container("Mail", "pink").unwrap();
        let mut state = AppState::new(Some(MAIL));
        setup(&mut state);
        let ordinary = state.browser.active_tab().unwrap().id();
        state.open_in_container(home, mail, MAIL, &mut Tx::default());
        let contained = state.browser.active_tab().unwrap().id();
        for id in [ordinary, contained] {
            state.browser.tab_mut(id).unwrap().title = TITLE.into();
        }
        state.open_in_container(home, mail, &format!("https://{HOST}/"), &mut Tx::default());
        let shown = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(shown).unwrap().title = "Shown".into();
        let mut window = Window::new(
            state,
            crate::ui::view,
            (1040.0, 760.0),
            elaris_ui::Env::new(true, 1.0),
        );
        super::settle(&mut window);

        let prefix = if layout == 0 { "horizontal-tab" } else { "tab" };
        // The tab's width, and its title's place and width in it.
        let look = |id: TabId| {
            let tab = find(&window, &format!("{prefix}-{}", id.raw())).unwrap();
            let title = window
                .elements()
                .into_iter()
                .find(|element| {
                    element.text.as_deref() == Some(TITLE) && inside(tab.rect, element.rect)
                })
                .unwrap()
                .rect;
            (
                tab.label.unwrap(),
                [tab.rect[2], title[0] - tab.rect[0], title[2]],
            )
        };
        let (name, room) = look(contained);
        assert_eq!(name, format!("{TITLE}, Mail container"));
        assert!(find(&window, &format!("tab-container-{}", contained.raw())).is_some());
        assert!(find(&window, &format!("tab-container-{}", ordinary.raw())).is_none());
        let plain = look(ordinary).1;
        assert_eq!(room[..2], plain[..2]);
        assert_eq!(room[2], plain[2]);
        assert!(find(&window, &format!("tab-container-{}", shown.raw())).is_none());

        crate::app::unregister_window(window.state.window_id);
    }
}

#[test]
fn pending_space_container_changes_guard_deletion_before_the_next_save() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let lease = host.services(profile).unwrap().lease();
    let mut one = AppState::new(Some(MAIL));
    one.browser
        .create_space("Reading", None, None, profile)
        .unwrap();
    let mut two = AppState::new_window();
    let mut tx = Tx::default();
    let space = one.browser.active_space();
    one.open_space_editor(Some(space), &mut tx);
    one.pick_space_container(lease.create_container("Work", "blue").unwrap());
    one.save_space_editor(&mut tx);
    one.answer_space_reload(false, &mut tx);
    let work = lease.containers().unwrap()[0].id;
    two.container_delete = Some((profile, work));
    two.delete_container(&mut tx);
    assert!(two.profile_error.is_some());
    assert!(lease.in_container(work).is_ok());

    one.browser.set_space_container(space, None);
    one.container_delete = Some((profile, work));
    one.delete_container(&mut tx);
    assert_eq!(one.profile_error, None);
    assert!(lease.in_container(work).is_err());
    for window in [one, two] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn reselecting_the_container_ignores_an_unrelated_pending_close() {
    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some(MAIL));
    let (engine, _fake) = Engine::fake();
    state.browser.connect(engine);
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.open_tab("https://other.example/").unwrap();
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    state.close_now(tab);
    assert!(!state.closing_tabs.is_empty());
    let mut tx = Tx::default();
    state.open_space_editor(Some(state.browser.active_space()), &mut tx);
    state.pick_space_container(ContainerId::DEFAULT);
    state.save_space_editor(&mut tx);
    assert!(state.spaces_ui.editor.is_none());
    assert!(!state.closing_tabs.is_empty());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn reselecting_the_container_keeps_another_profiles_settings_tab() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some(MAIL));
    state.represent_profile(work.raw()).unwrap();
    let settings = state
        .browser
        .open_tab_as("elaris://settings", work)
        .unwrap();
    let web = state.browser.open_tab_as(MAIL, work).unwrap();
    let mut tx = Tx::default();
    state.open_space_editor(Some(state.browser.active_space()), &mut tx);
    state.pick_space_container(ContainerId::DEFAULT);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    assert!(state.browser.tab(web).is_none());
    assert_eq!(state.browser.tab(settings).map(|t| t.profile()), Some(work));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn reselecting_the_container_updates_the_login_of_an_existing_new_tab() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let work = lease.create_container("Work", "blue").unwrap();
    let mut state = AppState::new(None);
    let blank = state.browser.open_tab("elaris://newtab").unwrap();
    let mut tx = Tx::default();
    for reload in [false, true] {
        state.open_space_editor(Some(state.browser.active_space()), &mut tx);
        state.pick_space_container(work);
        state.save_space_editor(&mut tx);
        state.answer_space_reload(reload, &mut tx);
        assert_eq!(state.browser.space_container(), Some(work));
        assert_eq!(state.browser.tab(blank).is_some(), !reload);
    }
    let tab = state.browser.active_tab().unwrap().id();
    state.browser.navigate(tab, MAIL).unwrap();
    assert_eq!(state.browser.tab(tab).unwrap().container_id(), work);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn reselecting_no_container_keeps_local_and_extension_pages_in_their_profile() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some(MAIL));
    state.represent_profile(work.raw()).unwrap();
    let [file, options, pin] = [
        "file:///document.html",
        "moz-extension://00000000-0000-4000-8000-000000000001/options.html",
        "file:///pinned.html",
    ]
    .map(|url| state.browser.insert_tab(url.into(), work));
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    state.browser.navigate(pin, MAIL).unwrap();
    let web = state.browser.open_tab_as(MAIL, work).unwrap();
    let mut tx = Tx::default();
    state.open_space_editor(Some(state.browser.active_space()), &mut tx);
    state.pick_space_container(ContainerId::DEFAULT);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    assert!(state.browser.tab(web).is_none());
    for id in [file, options, pin] {
        assert_eq!(state.browser.tab(id).map(|t| t.profile()), Some(work));
    }
    crate::app::unregister_window(state.window_id);
}

fn tabs_to_reload(work: ContainerId) -> (AppState, crate::engine::FakeEngine, TabId, TabId) {
    let mut state = AppState::new(Some(MAIL));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("https://other.example/").unwrap();
    let space = state.browser.active_space();
    state.browser.set_space_container(space, Some(work.raw()));
    state.publish_spaces();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    for id in [first, second] {
        state.browser.tab_mut(id).unwrap().engine.pending_load = None;
    }

    (state, fake, first, second)
}

fn reselect_container(state: &mut AppState, work: ContainerId) {
    let mut tx = Tx::default();
    state.open_space_editor(Some(state.browser.active_space()), &mut tx);
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
}

fn accept_page_dialog(state: &mut AppState, tab: TabId) {
    let mut dialog = state
        .browser
        .tab_mut(tab)
        .unwrap()
        .page_dialog
        .take()
        .unwrap();
    state.page_prompt_answered(tab, false);
    state.browser.send(
        tab,
        ViewCommand::ReplyToDialog {
            request_id: dialog.request_id,
            response: Some(std::mem::take(&mut dialog.response.text)),
        },
    );
}

#[test]
fn reselecting_the_container_preserves_open_page_dialogs() {
    use super::pinned_tabs::{approve_close, show_leave_prompt};
    use crate::engine::TabUpdate;
    use elaris::engine_api::{PageDialog, PageDialogKind};

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let personal = lease.create_container("Personal", "green").unwrap();
    let work = lease.create_container("Work", "blue").unwrap();
    let (mut state, fake, first, second) = tabs_to_reload(personal);
    let prompt = |state: &mut AppState, tab| {
        state
            .browser
            .tab_mut(tab)
            .unwrap()
            .update(TabUpdate::PageDialog(Some(PageDialog {
                request_id: 7,
                kind: PageDialogKind::Prompt,
                message: "Name".into(),
                default_text: String::new(),
            })));
    };
    prompt(&mut state, second);
    let tab = state.browser.tab_mut(second).unwrap();
    let dialog = tab.page_dialog.as_mut().unwrap();
    dialog.response.replace_text("Draft");
    let mut tx = Tx::default();
    let space = state.browser.active_space();
    state.open_space_editor(Some(space), &mut tx);
    let editor = state.spaces_ui.editor.as_mut().unwrap();
    editor.name.replace_text("Office");
    state.pick_space_icon(Some("folder"));
    state.pick_space_container(work);
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    let editor = state.spaces_ui.editor.as_ref().unwrap();
    assert_eq!(
        editor.error.as_deref(),
        Some("Could not reload the tabs in this Space.")
    );
    assert!(editor.confirm.is_none());
    assert_eq!(editor.name.text, "Office");
    assert_eq!(editor.icon.as_deref(), Some("folder"));
    assert_eq!(editor.container, work);
    assert_eq!(state.browser.space_container(), Some(personal));
    assert_ne!(state.browser.spaces().get(space).unwrap().name, "Office");
    assert!(state.closing_tabs.is_empty());

    state.save_space_editor(&mut tx);
    assert!(state.spaces_ui.editor.as_ref().unwrap().error.is_none());
    state.answer_space_reload(false, &mut tx);
    assert!(state.spaces_ui.editor.is_none());
    assert_eq!(state.browser.space_container(), Some(work));
    let saved = state.browser.spaces().get(space).unwrap();
    assert_eq!(saved.name, "Office");
    assert_eq!(saved.icon.as_deref(), Some("folder"));
    let tab = state.browser.tab(second).unwrap();
    let dialog = tab.page_dialog.as_ref().unwrap();
    assert_eq!(dialog.response.text, "Draft");
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|cmd| matches!(cmd, Command::PreflightClose(_)))
    );
    accept_page_dialog(&mut state, second);

    reselect_container(&mut state, work);
    prompt(&mut state, first);
    accept_page_dialog(&mut state, first);
    approve_close(&mut state, &fake, first);
    assert!(state.closing_tabs.is_empty());
    assert!(state.browser.tab(first).is_some());

    reselect_container(&mut state, work);
    approve_close(&mut state, &fake, first);
    prompt(&mut state, first);
    approve_close(&mut state, &fake, second);
    assert!(state.closing_tabs.is_empty());
    accept_page_dialog(&mut state, first);

    reselect_container(&mut state, work);
    approve_close(&mut state, &fake, first);
    show_leave_prompt(&mut state, &fake, second);
    accept_page_dialog(&mut state, second);
    approve_close(&mut state, &fake, second);
    assert_eq!(state.browser.active_tab().unwrap().container_id(), work);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn reselecting_the_container_cancels_after_another_windows_extension_action() {
    use super::pinned_tabs::{approve_close, show_leave_prompt};
    use elaris::ladybird::ExtensionCommand;

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let work = lease.create_container("Work", "blue").unwrap();
    let (mut state, fake, first, second) = tabs_to_reload(work);
    let mut other = crate::browser::Browser::default();
    let source = other.open_tab(MAIL).unwrap();
    let (engine, _other_fake) = Engine::fake();
    other.connect(engine);
    for action in [
        ViewCommand::ExtensionShortcut("Alt+Shift+Y".into()),
        ViewCommand::ExtensionMenuItem(41),
        ViewCommand::Extension(ExtensionCommand::Click(7)),
    ] {
        reselect_container(&mut state, work);
        approve_close(&mut state, &fake, first);
        show_leave_prompt(&mut state, &fake, second);
        other.send(source, action);
        accept_page_dialog(&mut state, second);
        approve_close(&mut state, &fake, second);
        assert!(state.closing_tabs.is_empty());
        assert!(state.browser.tab(first).is_some());
        assert!(state.browser.tab(second).is_some());
    }
    reselect_container(&mut state, work);
    approve_close(&mut state, &fake, first);
    other.send(
        source,
        ViewCommand::Extension(ExtensionCommand::Answer(42, true)),
    );
    approve_close(&mut state, &fake, second);
    assert_eq!(state.browser.active_tab().unwrap().container_id(), work);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn reselecting_the_container_keeps_a_page_edited_while_another_prompts() {
    use super::pinned_tabs::{approve_close, show_leave_prompt};
    use elaris::engine_api::devtools::{Command as DevTools, Event};

    enum Edit {
        Key,
        DevTools,
        Shortcut,
    }

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let work = lease.create_container("Work", "blue").unwrap();
    let (mut state, fake, first, second) = tabs_to_reload(work);
    state.browser.toggle_devtools(first, false);
    state
        .browser
        .devtools_mut(first)
        .unwrap()
        .receive(9, Event::Reset);
    for (asking, edited, edit) in [
        (second, first, Edit::Key),
        (first, second, Edit::Key),
        (second, first, Edit::DevTools),
        (second, first, Edit::Shortcut),
    ] {
        reselect_container(&mut state, work);
        if asking == second {
            approve_close(&mut state, &fake, first);
        }
        show_leave_prompt(&mut state, &fake, asking);
        state.activate(edited);
        match edit {
            Edit::Key => {
                let key = KeyEvent {
                    key: Key::Text("x".into()),
                    mods: Default::default(),
                };
                assert!(state.browser.key(&key, true, false, None));
            }
            Edit::DevTools => state.browser.inspect(
                edited,
                DevTools::Text {
                    node: 5,
                    text: "edited".into(),
                },
            ),
            Edit::Shortcut => state
                .browser
                .send(edited, ViewCommand::ExtensionShortcut("Alt+Shift+Y".into())),
        }
        state.activate(asking);
        accept_page_dialog(&mut state, asking);
        approve_close(&mut state, &fake, asking);
        assert!(state.closing_tabs.is_empty());
        for id in [first, second] {
            assert_eq!(
                state.browser.tab(id).unwrap().container_id(),
                ContainerId::DEFAULT
            );
        }
    }
    reselect_container(&mut state, work);
    approve_close(&mut state, &fake, first);
    state.browser.inspect(first, DevTools::Inspect { node: 5 });
    approve_close(&mut state, &fake, second);
    assert_eq!(state.browser.active_tab().unwrap().container_id(), work);
    crate::app::unregister_window(state.window_id);
}
