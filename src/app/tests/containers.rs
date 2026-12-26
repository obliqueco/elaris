// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Engine, SessionCommand, ViewCommand};
use crate::tab::TabSection;
use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_core::paths::Paths;

const MAIL: &str = "https://mail.example.test/";

#[test]
fn container_tabs_keep_their_owner_through_navigation_popups_and_transfer() {
    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some(MAIL));
    let profile = ProfileId::DEFAULT;
    let ordinary = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine.clone());
    state.edit_container(profile);
    state.profile_name = elaris_ui::TextEdit::new("Office");
    state.save_profile();
    assert!(!state.profile_editor, "{:?}", state.profile_error);
    let id = state.containers_of(profile).unwrap()[0].id;
    let key = ContextKey::Persistent(profile, id);
    let mut tx = Tx::default();
    state.open_in_container(profile, id, MAIL, &mut tx);
    let tab = state.browser.active_tab().unwrap().id();
    assert_ne!(tab, ordinary);
    assert_eq!(state.browser.tab(ordinary).unwrap().container(), None);
    assert!(!state.extensions_manageable());
    assert!(!state.extension_actions_allowed());
    assert!(state.extension_source_tab().is_none());
    let blank = state.browser.open_tab("elaris://newtab").unwrap();
    state.browser.navigate(blank, MAIL).unwrap();
    assert_eq!(state.browser.tab_engine(blank).unwrap().context(), key);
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
    for page in [tab, blank, copy, link, popup] {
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
    assert_eq!((child.profile(), child.container_id()), (home, personal));
    state.new_tab_in_profile(work, &mut tx);
    let explicit = state.browser.active_tab().unwrap();
    assert_eq!(
        (explicit.profile(), explicit.container_id()),
        (work, ContainerId::DEFAULT)
    );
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
    state.pick_space_profile(work);
    state.save_space_editor(&mut tx);

    let browser = &state.browser;
    assert_eq!(browser.space_profile(space), work);
    assert_eq!(browser.active_tab().unwrap().id(), pinned_mail);
    assert!(browser.tab(ordinary).is_none() && browser.tab(pinned).is_none());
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
    assert!(
        browser
            .tabs()
            .iter()
            .all(|tab| { tab.container().is_some() || (tab.profile() == work && tab.url != MAIL) })
    );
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
    let fail = |state: &mut AppState, download| {
        assert!(fake.commands.try_iter().any(|command| {
            matches!(command, Command::InSession(scope, SessionCommand::Start(started, _))
                if scope.key == key && started == download)
        }));
        fake.updates
            .send(Update::DownloadStartFailed(download, "offline".into(), key))
            .unwrap();
        state.browser.poll();
    };
    fail(&mut state, first);
    let second = state.browser.retry_download(first).unwrap();
    fail(&mut state, second);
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
    state.delete_container(profile, id, &mut Tx::default());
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
    state.delete_container(profile, id, &mut Tx::default());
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
        state.delete_container(profile, id, &mut Tx::default());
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
fn the_address_field_ends_with_its_tabs_container() {
    use crate::ui::theme;
    use elaris_core::settings::{AddressBarPosition, TabLayout};
    type Setup = fn(&mut AppState);
    let layouts: [(Setup, &str, &str); 3] = [
        (
            |state| state.set_tab_layout(TabLayout::Horizontal),
            "site-controls",
            "bookmark-star",
        ),
        (
            |state| state.set_address_bar(AddressBarPosition::Toolbar),
            "site-controls",
            "copy-link",
        ),
        (
            |state| state.set_address_bar(AddressBarPosition::CompactToolbar),
            "toolbar-navigation",
            "toolbar-actions",
        ),
    ];
    for (setup, leading, trailing) in layouts {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let home = ProfileId::DEFAULT;
        let lease = host.services(home).unwrap().lease();
        let mail = lease.create_container("Mail", "blue").unwrap();
        let mut state = AppState::new(Some(MAIL));
        let ordinary = state.browser.active_tab().unwrap().id();
        setup(&mut state);
        state.open_in_container(home, mail, MAIL, &mut Tx::default());
        let mut window = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1040.0, 760.0),
            elaris_ui::Env::new(true, 1.0),
        );
        super::settle(&mut window);
        let find = |window: &elaris_ui::Runtime<AppState>, key: &str| {
            window
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(key))
                .map(|element| element.rect)
        };
        let field = find(&window, "toolbar-address-bar").unwrap();
        let chip = find(&window, "address-container").unwrap();
        let first = find(&window, leading).unwrap();
        let last = find(&window, trailing).unwrap();
        let launcher = find(&window, "omnibox-launcher").unwrap();
        assert!(first[0] - field[0] <= theme::ROW_PADDING, "{leading} leads");
        assert!(launcher[0] >= first[0] + first[2]);
        assert!(chip[0] >= last[0] + last[2], "the chip follows {trailing}");
        let inset = field[0] + field[2] - chip[0] - chip[2];
        assert!((inset - theme::NAV_GAP).abs() < 0.5, "{inset}");
        assert!((chip[1] + chip[3] / 2.0 - field[1] - field[3] / 2.0).abs() <= 0.5);

        if window.state.inline_omnibox() {
            window.update(crate::app::open_from_launcher);
            super::settle(&mut window);
            let input = find(&window, "omnibox-input").unwrap();
            assert_eq!(find(&window, "address-container").unwrap(), chip);
            assert!(input[0] + input[2] <= chip[0]);
            window.update(|state, _| state.omnibox.close());
        }
        window.update(|state, _| state.activate(ordinary));
        super::settle(&mut window);
        assert!(find(&window, "address-container").is_none());
        crate::app::unregister_window(window.state.window_id);
    }
}

#[test]
fn only_the_address_field_shows_a_tabs_container() {
    use crate::ui::theme;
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
    // The container's name and dot show once each, in the chip of a contained active tab.
    let assert_marks = |window: &Window, case: &str| {
        let dot = theme::accent_color(elaris_core::appearance::AccentColor::Pink);
        let marks: Vec<_> = window
            .elements()
            .into_iter()
            .filter(|element| {
                !element.exiting
                    && (element.text.as_deref() == Some("Mail")
                        || element.fill == dot && element.rect[2] <= theme::ICON)
            })
            .map(|element| element.rect)
            .collect();
        let chip = find(window, "address-container").map(|chip| chip.rect);
        let contained = window.state.browser.active_tab().unwrap().container();
        assert_eq!(chip.is_some(), contained.is_some(), "{case}");
        assert_eq!(marks.len(), if chip.is_some() { 2 } else { 0 }, "{case}");
        assert!(
            marks.iter().all(|mark| inside(chip.unwrap(), *mark)),
            "{case}"
        );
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
        assert_marks(&window, &format!("layout {layout}, regular"));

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
        assert_eq!(name, format!("Mail container, {TITLE}"));
        let plain = look(ordinary).1;
        for (room, plain) in room.into_iter().zip(plain) {
            assert!((room - plain).abs() < 0.5, "layout {layout}");
        }

        if layout == 1 {
            let chip = find(&window, "address-container").unwrap();
            assert_eq!(chip.label.as_deref(), Some("Mail container"));
            let [x, y, width, height] = find(&window, "omnibox-launcher").unwrap().rect;
            window.pointer_move(x + width / 2.0, y + height / 2.0);
            super::settle(&mut window);
            assert_eq!(find(&window, "address-container").unwrap().rect, chip.rect);
            let field = find(&window, "omnibox-launcher").unwrap().rect;
            let inset = field[0] + field[2] - chip.rect[0] - chip.rect[2];
            assert!((inset - theme::NAV_GAP).abs() < 0.5, "{inset}");
            let actions = find(&window, "omnibox-buttons").unwrap().rect;
            assert!(actions[0] + actions[2] <= chip.rect[0]);
            let address = window
                .elements()
                .into_iter()
                .find(|element| element.text.as_deref() == Some(HOST))
                .unwrap()
                .rect;
            assert!(address[2] > 0.0 && address[0] + address[2] <= actions[0]);
        }

        for section in [
            TabSection::Pinned,
            TabSection::Favourite,
            TabSection::Regular,
        ] {
            window.update(|state, _| state.browser.move_tab_to(contained, section, 0).unwrap());
            super::settle(&mut window);
            assert_marks(&window, &format!("layout {layout}, {section:?}"));
        }
        window.update(|state, _| state.place_split_tab(contained, 1));
        super::settle(&mut window);
        assert_marks(&window, &format!("layout {layout}, split"));
        window.update(|state, _| state.activate(ordinary));
        super::settle(&mut window);
        assert_marks(&window, &format!("layout {layout}, split at rest"));
        crate::app::unregister_window(window.state.window_id);
    }
}

#[test]
fn a_long_container_name_leaves_the_sidebar_address_room() {
    use crate::ui::theme;
    const HOST: &str = "inbox.accounts.mail.example.test";
    const LONG: &str = "Corporate email account";
    for (name, sidebar, zoom) in [
        ("Mail", theme::SIDEBAR_WIDTH, None),
        ("Mail", theme::SIDEBAR_MIN_WIDTH, None),
        (LONG, theme::SIDEBAR_MIN_WIDTH, None),
        ("Mail", theme::SIDEBAR_WIDTH, Some(110)),
        ("Mail", theme::SIDEBAR_MIN_WIDTH, Some(110)),
        (LONG, theme::SIDEBAR_MIN_WIDTH, Some(110)),
        (LONG, theme::SIDEBAR_MIN_WIDTH, Some(400)),
    ] {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let home = ProfileId::DEFAULT;
        let lease = host.services(home).unwrap().lease();
        let container = lease.create_container(name, "pink").unwrap();
        let mut state = AppState::new(Some(MAIL));
        state.sidebar.width = sidebar;
        let url = format!("https://{HOST}/");
        state.open_in_container(home, container, &url, &mut Tx::default());
        if let Some(zoom) = zoom {
            let tab = state.browser.active_tab().unwrap().id();
            state.change_page_zoom(tab, zoom);
        }
        let mut window = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1040.0, 760.0),
            elaris_ui::Env::new(true, 1.0),
        );
        super::settle(&mut window);
        let find = |window: &elaris_ui::Runtime<AppState>, key: &str| {
            window
                .elements()
                .into_iter()
                .find(|element| !element.exiting && element.key.as_deref() == Some(key))
                .map(|element| element.rect)
        };
        let resting = find(&window, "address-container").unwrap();
        let resting_zoom = find(&window, "zoom-indicator");
        assert_eq!(resting_zoom.is_some(), zoom.is_some());
        let field = find(&window, "omnibox-launcher").unwrap();
        window.pointer_move(field[0] + field[2] / 2.0, field[1] + field[3] / 2.0);
        super::settle(&mut window);

        let chip = find(&window, "address-container").unwrap();
        let actions = find(&window, "omnibox-buttons").unwrap();
        let dot = theme::accent_color(elaris_core::appearance::AccentColor::Pink);
        let elements = window.elements();
        let dot = elements
            .iter()
            .find(|element| element.fill == dot && element.rect[2] <= theme::ICON)
            .unwrap()
            .rect;
        // The page's title is its address too, so look inside the field.
        let address = elements
            .iter()
            .find(|element| {
                element.text.as_deref() == Some(HOST)
                    && element.rect[1] >= field[1]
                    && element.rect[1] < field[1] + field[3]
            })
            .unwrap()
            .rect;
        let indicator = find(&window, "zoom-indicator");
        let case = format!(
            "{name} at {sidebar}, zoom {zoom:?}: {address:?} {indicator:?} {actions:?} {chip:?} \
             {dot:?} in {field:?}"
        );
        let readable = theme::ICON_BUTTON * if zoom.is_some() { 1.0 } else { 1.5 };
        assert!(address[2] >= readable - 0.5, "{case}");
        let before_actions = indicator.unwrap_or(address);
        if let Some(indicator) = indicator {
            assert!(address[0] + address[2] <= indicator[0], "{case}");
            assert_eq!(indicator[2], resting_zoom.unwrap()[2], "{case}");
        }
        assert!(
            before_actions[0] + before_actions[2] <= actions[0],
            "{case}"
        );
        for key in ["bookmark-star", "copy-link", "site-controls"] {
            assert_eq!(find(&window, key).unwrap()[2], theme::ICON_BUTTON, "{case}");
        }
        assert!(actions[0] + actions[2] <= chip[0], "{case}");
        assert!(chip[0] + chip[2] <= field[0] + field[2], "{case}");
        assert_eq!(dot[2], elaris_ui::tok::space::S2, "{case}");
        assert!(
            dot[0] >= chip[0] && dot[0] + dot[2] <= chip[0] + chip[2],
            "{case}"
        );
        if name == "Mail" && (zoom.is_none() || sidebar == theme::SIDEBAR_WIDTH) {
            assert_eq!(chip, resting, "{case}");
        }
        crate::app::unregister_window(window.state.window_id);
    }
}
