// SPDX-License-Identifier: GPL-3.0-only

//! Windows follow the settings and permissions of their own profile and no other.

use super::*;
use crate::profiles::ProfileShared;
use elaris_core::context::ProfileId;
use elaris_core::paths::Paths;
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_session::{Session, SessionTab};
use std::path::PathBuf;

const ORIGIN: &str = "https://example.test";

#[test]
fn start_in_opens_the_chosen_space_without_reassigning_tabs() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some(ORIGIN));
    state.represent_profile(work.raw()).unwrap();
    let space = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let other = state.browser.create_space("Lab", None, None, work).unwrap();
    state.switch_space(other, &mut Tx::default());
    state.persist_session();
    state.switch_space(state.browser.spaces().first(), &mut Tx::default());
    state.set_start_space(Some(space));
    assert_eq!(state.window_profile(), home);
    assert_eq!(state.preferred_space(work), Some(other));
    let saved = state.session_snapshot();
    let mut launch = AppState::new(None);
    launch.open_start_page(None, Some(&saved));
    assert_eq!(launch.browser.active_space(), space);
    assert_eq!(launch.window_profile(), work);
    assert_eq!(launch.browser.tabs().len(), 1);
    assert_eq!(launch.browser.tabs()[0].profile(), home);
    let fresh = state.related_window(None, false).unwrap();
    assert_eq!(fresh.browser.active_tab().unwrap().profile(), work);
    assert_eq!(fresh.browser.active_space(), space);
    let link = state.related_window(Some(ORIGIN), false).unwrap();
    assert_eq!(link.browser.active_tab().unwrap().profile(), home);
    let explicit = AppState::new_window_for_profile(home).unwrap();
    assert_eq!(explicit.browser.active_tab().unwrap().profile(), home);
    let private = state.related_window(None, true).unwrap();
    assert_eq!(private.browser.active_profile(), home);
    assert!(private.browser.private);
    launch.set_start_space(None);
    assert!(state.sync_space_catalog());
    assert_eq!(state.start_space(), None);
    for window in [&private, &link, &explicit, &fresh, &launch, &state] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn start_in_ignores_an_unknown_catalog_id_at_launch_and_in_new_windows() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(Some(ORIGIN));
    let last = state
        .browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.switch_space(last, &mut Tx::default());
    state.persist_session();
    host.services(ProfileId::DEFAULT)
        .unwrap()
        .storage()
        .flush_on_close()
        .unwrap();
    crate::app::unregister_window(state.window_id);
    drop((state, host));

    let file = &paths.session_file;
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    saved["catalog"]["start_in"] = 999.into();
    std::fs::write(file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let _host = crate::profiles::host(paths).unwrap();
    let launch = AppState::new(None);
    assert_eq!(launch.start_space(), None);
    assert_eq!(launch.browser.active_space(), last);
    let fresh = launch.related_window(None, false).unwrap();
    assert_eq!(fresh.browser.active_space(), last);
    crate::app::unregister_window(fresh.window_id);
    crate::app::unregister_window(launch.window_id);
}

#[test]
fn deleting_the_start_space_in_another_window_clears_it_for_every_window() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut one = AppState::new(Some(ORIGIN));
    let home = one.browser.active_space();
    let office = one
        .browser
        .create_space("Office", None, None, ProfileId::DEFAULT)
        .unwrap();
    one.set_start_space(Some(office));
    let mut two = AppState::new_window();
    assert_eq!(two.browser.active_space(), office);
    two.browser.delete_space(office).unwrap();
    two.persist_session_if_changed();
    assert!(one.sync_space_catalog());
    assert_eq!(one.start_space(), None);
    // A stale local copy and a late save cannot reinstate the choice.
    one.set_start_space(Some(office));
    let fresh = one.related_window(None, false).unwrap();
    assert_eq!(fresh.browser.active_space(), home);
    assert_eq!(fresh.browser.spaces().len(), 1);
    host.services(ProfileId::DEFAULT)
        .unwrap()
        .storage()
        .flush_on_close()
        .unwrap();
    let saved = elaris_session::read(&std::fs::read(paths.session_file).unwrap()).unwrap();
    assert_eq!(saved.catalog.start_in(), None);
    for window in [one, two, fresh] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn start_in_migrates_before_catalogs_without_dropping_a_second_window() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut spaces = elaris_session::spaces::Spaces::default();
    spaces.create("First", None, None, work.raw()).unwrap();
    let office = spaces.create("Office", None, None, work.raw()).unwrap();
    let mut first = Session::new(vec![saved_tab(ORIGIN)], 0);
    first.set_spaces(&spaces, office, |_| Some(office), |_| work.raw());
    let second = Session::new(vec![saved_tab("https://other.example/")], 0);
    let released = serde_json::json!({"format":1, "windows":[first, second]});
    std::fs::write(&paths.session_file, serde_json::to_vec(&released).unwrap()).unwrap();
    std::fs::write(
        &paths.config_file,
        format!(
            "[startup]\nmode = \"restore\"\n[profiles]\ndefault = {}\n",
            work.raw()
        ),
    )
    .unwrap();
    let mut state = AppState::new(None);
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert_eq!(saved.catalog.start_in().unwrap().name, "Office");
    assert_eq!(saved_urls(&paths), [ORIGIN, "https://other.example/"]);
    assert_eq!(state.take_restored_windows().len(), 1);
    state.session_storage().unwrap().flush_on_close().unwrap();
    assert!(
        !std::fs::read_to_string(&paths.config_file)
            .unwrap()
            .contains("default")
    );
    crate::app::unregister_window(state.window_id);
    drop((state, host));

    let _host = crate::profiles::host(paths).unwrap();
    let next = AppState::new(None);
    assert_eq!(next.browser.spaces().len(), spaces.len());
    assert_eq!(next.start_space(), Some(office));
    assert_eq!(next.browser.active_space(), office);
    crate::app::unregister_window(next.window_id);
}

#[test]
fn start_in_finds_a_later_windows_space_even_when_local_ids_collide() {
    use elaris_session::spaces::Spaces;

    for start in [None, Some("https://launch.example/")] {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_profile_root(root.path());
        let host = crate::profiles::host(paths.clone()).unwrap();
        let work = host.create("Work").unwrap();
        let home = ProfileId::DEFAULT.raw();
        let mut personal = Spaces::starting_in(home);
        let reading = personal.create("Reading", None, None, home).unwrap();
        let mut first = Session::new(vec![saved_tab(ORIGIN)], 0);
        first.set_spaces(&personal, reading, |_| Some(reading), |_| home);
        let mut business = Spaces::starting_in(work.raw());
        business.rename(business.first(), "Meetings");
        let office = business.create("Office", None, None, work.raw()).unwrap();
        assert_eq!(reading, office);
        let mut second = Session::new(vec![saved_tab("https://office.example/")], 0);
        second.set_spaces(&business, office, |_| Some(office), |_| work.raw());
        let released = serde_json::json!({"format":1, "windows":[first, second]});
        std::fs::write(&paths.session_file, serde_json::to_vec(&released).unwrap()).unwrap();
        std::fs::write(
            &paths.config_file,
            format!(
                "[startup]\nmode = \"restore\"\n[profiles]\ndefault = {}\n",
                work.raw()
            ),
        )
        .unwrap();

        let state = AppState::new(start);
        let selected = state.browser.active_space();
        assert_ne!(selected, reading);
        assert_eq!(state.browser.spaces().get(selected).unwrap().name, "Office");
        assert_eq!(state.browser.active_profile(), work);
        let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
        let key = saved.catalog.start_in().unwrap().catalog_id;
        let [.., first, second] = &saved.windows[..] else {
            panic!("missing a saved window")
        };
        assert_eq!(first.tabs[0].url, ORIGIN);
        assert_eq!(second.tabs[0].url, "https://office.example/");
        assert_ne!(first.spaces[1].catalog_id, key);
        assert!(first.spaces[1].catalog_id.is_some());
        assert_eq!(second.spaces[1].catalog_id, key);
        assert_eq!(saved.catalog.entries().len(), 4);
        crate::app::unregister_window(state.window_id);
    }
}

#[test]
fn start_in_refuses_to_open_with_other_containers_when_the_chosen_site_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    let office = state
        .browser
        .create_space("Office", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.set_start_space(Some(office));
    state.session_storage().unwrap().flush_on_close().unwrap();
    crate::app::unregister_window(state.window_id);
    drop((state, host));
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    saved["catalog"]["entries"][1]["profile"] = 4321.into();
    saved["catalog"]["last_used"] = serde_json::json!({});
    saved["windows"] = serde_json::json!([]);
    std::fs::write(&paths.session_file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let host = crate::profiles::host(paths.clone()).unwrap();
    let state = AppState::new(Some(ORIGIN));
    let new = AppState::new_window();
    for window in [&state, &new] {
        assert!(window.browser.tabs().is_empty());
        assert!(
            window
                .address_error
                .as_deref()
                .is_some_and(|message| message.contains("starting Space is unavailable")),
            "{:?}",
            window.address_error
        );
        crate::app::unregister_window(window.window_id);
    }
    drop((state, new, host));

    std::fs::write(
        &paths.config_file,
        r#"[tabs]
link_routes = [{ host = "elsewhere.test", space = "Office" }]"#,
    )
    .unwrap();
    let _host = crate::profiles::host(paths).unwrap();
    let mut routed = AppState::new(Some(ORIGIN));
    assert!(!routed.settings.link_routes.is_empty());
    assert!(routed.address_error.is_some());
    assert!(routed.launch_link.is_none());
    assert!(routed.route_external("https://elsewhere.test/", &mut Tx::default()));
    assert!(routed.browser.tabs().is_empty());
    assert!(!routed.toasts.shown.is_empty());
    crate::app::unregister_window(routed.window_id);
}

#[test]
fn an_external_link_to_an_unavailable_container_cannot_retry_in_a_mini_window() {
    let mut state = AppState::new(Some("https://existing.test/"));
    let home = state.browser.active_space();
    let office = state
        .browser
        .create_space("Office", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.browser.set_space_container(office, Some(4321));
    state.settings.link_routes = vec![("example.test".into(), "Office".into())];
    assert!(state.route_external(ORIGIN, &mut Tx::default()));
    assert_eq!(state.browser.active_space(), home);
    assert_eq!(state.browser.tabs().len(), 1);
    assert!(!state.toasts.shown.is_empty());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn start_in_keeps_the_old_choice_through_a_failed_session_write_and_an_unrelated_save() {
    use elaris_core::config::load_or_create;
    use elaris_core::settings::SettingsChange;

    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    std::fs::write(
        &paths.config_file,
        format!("[profiles]\ndefault = {}\n", work.raw()),
    )
    .unwrap();
    std::fs::write(
        &paths.session_file,
        elaris_session::encode(&[], true).unwrap(),
    )
    .unwrap();
    let home = host.services(ProfileId::DEFAULT).unwrap();
    let storage = home.storage();
    // Block atomic replacement after storage has read the session.
    std::fs::remove_file(&paths.session_file).unwrap();
    std::fs::create_dir(&paths.session_file).unwrap();
    let mut state = AppState::new(None);
    assert!(
        state
            .configuration_issue
            .as_deref()
            .unwrap()
            .contains("Cannot save the starting Space")
    );
    assert_eq!(storage.legacy_default_profile(), Some(work));
    storage
        .save_setting(SettingsChange::ConfirmQuit(false))
        .unwrap();
    storage.flush_on_close().unwrap();
    let config = load_or_create(&paths.config_file).unwrap();
    assert!(!config.settings.confirm_quit);
    assert_eq!(config.legacy_default_profile, Some(work));

    std::fs::remove_dir(&paths.session_file).unwrap();
    state.retire_default_profile();
    storage.flush_on_close().unwrap();
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert_eq!(saved.catalog.start_in().unwrap().profile, work.raw());
    assert_eq!(storage.legacy_default_profile(), None);
    assert_eq!(
        load_or_create(&paths.config_file)
            .unwrap()
            .legacy_default_profile,
        None
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn start_in_migrates_the_old_default_profiles_last_space_only_once() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some(ORIGIN));
    let home = state.browser.active_space();
    state.represent_profile(work.raw()).unwrap();
    state
        .browser
        .create_space("First", None, None, work)
        .unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    state.switch_space(office, &mut Tx::default());
    state.persist_session();
    state.switch_space(home, &mut Tx::default());
    state.persist_session();
    host.services(ProfileId::DEFAULT)
        .unwrap()
        .storage()
        .flush_on_close()
        .unwrap();
    crate::app::unregister_window(state.window_id);
    drop((state, host));

    std::fs::write(
        &paths.config_file,
        format!(
            "# keep\n[startup]\nmode = \"restore\"\n[profiles]\ndefault = {}\n",
            work.raw()
        ),
    )
    .unwrap();
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut launch = AppState::new(None);
    assert_eq!(launch.browser.active_space(), office);
    assert_eq!(launch.start_space(), Some(office));
    launch.session_storage().unwrap().flush_on_close().unwrap();
    let config = std::fs::read_to_string(&paths.config_file).unwrap();
    assert!(
        config.contains("# keep") && !config.contains("default"),
        "{config}"
    );
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert_eq!(saved.catalog.start_in().unwrap().name, "Office");
    launch.set_start_space(None);
    launch.switch_space(home, &mut Tx::default());
    launch.persist_session();
    host.services(ProfileId::DEFAULT)
        .unwrap()
        .storage()
        .flush_on_close()
        .unwrap();
    crate::app::unregister_window(launch.window_id);
    drop((launch, host));

    let _host = crate::profiles::host(paths).unwrap();
    let next = AppState::new(None);
    assert_eq!(next.start_space(), None);
    assert_eq!(next.browser.active_space(), home);
    crate::app::unregister_window(next.window_id);
}

fn profile_window(services: std::sync::Arc<crate::profiles::ProfileServices>) -> AppState {
    AppState::launch(services, None).swap_remove(0)
}

fn privacy_page(
    services: std::sync::Arc<crate::profiles::ProfileServices>,
) -> elaris_ui::Runtime<AppState> {
    let mut state = profile_window(services);
    state.settings.content_blocking.enabled = false;
    state
        .open_tab_in_front("elaris://settings/privacy")
        .unwrap();
    state.omnibox.close();
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        elaris_ui::Env::new(false, 1.0),
    );
    settle(&mut ui);
    ui
}

fn click_gpc(ui: &mut elaris_ui::Runtime<AppState>) {
    let [x, y, w, h] = ui
        .presented("page-switch-0-global-privacy-control")
        .unwrap()
        .0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.016);
}

#[test]
fn global_privacy_control_keeps_the_last_click_during_a_save() {
    let _guard = session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::Profiles::open(paths.clone()).unwrap();
    let profile = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let mut ui = privacy_page(profile.clone());
    // Hold the worker at the reload notification until both clicks are queued.
    let caller = std::thread::current().id();
    let (pause, release) = std::sync::mpsc::sync_channel(0);
    profile.storage().set_notify(std::sync::Arc::new(move || {
        if std::thread::current().id() != caller {
            let _ = pause.send(());
        }
    }));
    profile.storage().reload_configuration().unwrap();
    click_gpc(&mut ui);
    assert!(!ui.state.gpc_switch_value());
    assert!(
        ui.state.global_privacy_control(),
        "the saved choice is still on"
    );
    click_gpc(&mut ui);
    assert!(ui.state.gpc_switch_value());
    drop(release);
    profile.storage().flush_on_close().unwrap();
    assert!(
        elaris_core::config::load_or_create(&paths.config_file)
            .unwrap()
            .settings
            .global_privacy_control
    );
}

#[test]
fn global_privacy_control_refreshes_an_inactive_other_profile() {
    let _guard = session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::Profiles::open(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
    let profile = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let mut ui = privacy_page(profile.clone());
    let mut other = privacy_page(host.services(host.create("Work").unwrap()).unwrap());
    let settings = other.state.browser.active_tab().unwrap().id();
    let web = other.state.browser.open_tab("example.org").unwrap();
    other.state.begin_split_picker(settings, 0);
    other.state.place_split_tab(web, 1);
    assert_eq!(other.state.browser.active_tab().unwrap().id(), web);
    assert_eq!(
        other.state.browser.visible_tabs(),
        [Some(settings), Some(web)]
    );
    other.set_live_visible(false);
    other.update(|state, tx| {
        lifecycle::poll(state, 0.0, tx);
        assert_eq!(state.window_active, Some(false));
        assert!(!lifecycle::poll(state, 0.1, tx));
    });
    assert!(
        other
            .presented("page-switch-0-global-privacy-control")
            .is_none()
    );
    for enabled in [false, true] {
        click_gpc(&mut ui);
        profile.storage().flush_on_close().unwrap();
        assert_eq!(ui.state.global_privacy_control(), enabled);
        other.update(|state, tx| {
            assert!(lifecycle::poll(state, 0.2, tx));
            assert_eq!(state.global_privacy_control(), enabled);
            assert!(!lifecycle::poll(state, 0.3, tx));
        });
        ui.update(|state, tx| {
            lifecycle::poll(state, 0.4, tx);
        });
        settle(&mut ui);
    }
}

#[test]
fn global_privacy_control_only_reports_successful_writes_and_can_retry() {
    let _guard = session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::Profiles::open(paths.clone()).unwrap();
    let config = &paths.config_file;
    std::fs::write(config, "[privacy]\nglobal_privacy_control = false\n[").unwrap();
    let profile = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let mut window = profile_window(profile.clone());
    let load_issue = window.configuration_issue.clone().unwrap();
    assert!(
        !window.global_privacy_control(),
        "cannot read the saved choice"
    );
    window.set_global_privacy_control(true);
    profile.storage().flush_on_close().unwrap();
    lifecycle::poll(&mut window, 0.0, &mut Tx::default());
    assert!(window.configuration_save_issue.is_some());
    assert!(!window.gpc_switch_value());
    assert!(!window.global_privacy_control(), "the write failed");

    std::fs::write(config, "[privacy]\nglobal_privacy_control = false\n").unwrap();
    window.set_global_privacy_control(true);
    profile.storage().flush_on_close().unwrap();
    lifecycle::poll(&mut window, 0.1, &mut Tx::default());
    assert!(window.configuration_save_issue.is_none());
    assert_eq!(window.configuration_issue, Some(load_issue));
    assert!(window.global_privacy_control());
    assert!(
        elaris_core::config::load_or_create(config)
            .unwrap()
            .settings
            .global_privacy_control
    );
}

#[test]
fn global_privacy_control_resets_in_write_order_only_from_a_regular_window() {
    let _guard = session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::Profiles::open(paths.clone()).unwrap();
    let profile = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let mut window = profile_window(profile.clone());
    let mut private = window
        .related_window(Some("elaris://settings/privacy"), true)
        .unwrap();
    let saved = || {
        profile.storage().flush_on_close().unwrap();
        elaris_core::config::load_or_create(&paths.config_file)
            .unwrap()
            .settings
            .global_privacy_control
    };
    window.set_global_privacy_control(false);
    assert!(!saved());
    private.set_global_privacy_control(true);
    private.reset_settings();
    assert!(!saved(), "private reset must preserve the opt-out");
    assert!(!private.global_privacy_control());
    window.set_global_privacy_control(true);
    assert!(saved());
    window.set_global_privacy_control(false);
    window.reset_settings();
    assert!(saved(), "reset must run after the queued opt-out");
    assert!(private.global_privacy_control());
}

#[test]
fn switching_visits_the_profiles_space_and_keeps_permissions_and_dialogs_apart() {
    use elaris_core::context::ProfileId;
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let default = ProfileId::DEFAULT;
    let mut state = AppState::new(None);
    let id = state.window_id;
    let personal = state
        .browser
        .create_space("Personal", None, None, default)
        .unwrap();
    state.browser.focus_space(personal);
    let tab = state.browser.open_tab("https://personal.example/").unwrap();
    state.activate(tab);
    state.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    assert_eq!(state.represent_profile(work.raw()), Some(work));
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let office_tab = state
        .browser
        .restore_tab_into(
            "https://office.example/",
            "",
            true,
            crate::tab::TabSection::Regular,
            office,
            work,
        )
        .unwrap();
    let late = state.profile_dialog(|_, _, _| panic!("old profile dialog was accepted"));
    let mut tx = Tx::default();

    state.switch_space(office, &mut tx);
    state.follow_space_profile();
    late(&mut state, Ok(None), &mut tx);
    assert_eq!(state.window_id, id);
    assert_eq!(state.window_profile(), work);
    assert_eq!(state.browser.active_space(), office);
    assert_eq!(state.browser.tab(tab).unwrap().profile(), default);
    assert_eq!(active_url(&state), "https://office.example/");
    assert_eq!(state.browser.active_tab().unwrap().profile(), work);
    assert_eq!(state.browser.space_profile(office), work);
    assert!(state.browser.tab(office_tab).is_some());
    for private in [false, true] {
        let related = state
            .related_window(Some("https://link.example/"), private)
            .unwrap();
        assert_eq!(related.window_profile(), work);
        assert_eq!(related.browser.private, private);
        assert!(std::sync::Arc::ptr_eq(&state.shared, &related.shared));
        assert_eq!(active_url(&related), "https://link.example/");
        crate::app::unregister_window(related.window_id);
    }
    let work_tab = state.browser.open_tab("https://work.example/").unwrap();
    state.activate(work_tab);
    assert_eq!(state.browser.tab(work_tab).unwrap().profile(), work);
    assert!(!state.extensions_manageable());
    assert!(
        crate::site_controls::SiteControlPresentation::from_state(&state)
            .extensions
            .is_none()
    );
    assert_ne!(
        state.permission_store.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Allow
    );

    state.switch_space(personal, &mut tx);
    state.follow_space_profile();
    assert_eq!(state.window_id, id);
    assert_eq!(state.window_profile(), default);
    assert_eq!(state.browser.active_space(), personal);
    assert_eq!(state.browser.tab(work_tab).unwrap().profile(), work);
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert_eq!(active_url(&state), "https://personal.example/");
    assert_eq!(state.browser.active_tab().unwrap().profile(), default);
    assert_eq!(state.browser.space_profile(office), work);
    assert_eq!(state.browser.tab(office_tab).unwrap().profile(), work);
    assert_eq!(
        state.permission_store.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Allow
    );
    crate::app::unregister_window(id);
}

#[test]
fn clearing_data_stays_with_the_profile_the_dialog_opened_for() {
    use crate::engine::Command;
    use elaris_core::context::ProfileId;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    let personal = state.browser.active_space();
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut tx = Tx::default();
    let storage = state.storage.clone().unwrap();
    let cleared = || {
        fake.commands.try_iter().any(|command| {
            matches!(
                command,
                Command::ClearBrowsingData(..) | Command::InSession(..)
            )
        })
    };

    // The space on screen is already Work's, but the window has not followed it yet.
    state.browser.focus_space(personal);
    state.open_clear_data();
    state.browser.focus_space(office);
    cleared();
    state.confirm_clear_data(&mut tx);
    assert!(state.clear_data.is_none());
    assert!(state.clear_data_answers.is_empty());
    assert!(!cleared());

    state.browser.focus_space(personal);
    state.open_clear_data();
    state.confirm_clear_data(&mut tx);
    let reply = fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::ClearBrowsingData(_, _, reply) => Some(reply),
            _ => None,
        })
        .unwrap();

    // Following it closes the dialog. How the last request goes stays its own profile's.
    state.open_clear_data();
    state.browser.focus_space(office);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    assert!(state.clear_data.is_none());
    storage.flush_on_close().unwrap();
    reply.answer(Err("the site data is locked".into()));
    let toasts = state.toasts.shown.len();
    assert!(state.poll_clear_data(&mut tx));
    assert_eq!(state.toasts.shown.len(), toasts + 1);
    assert!(state.clear_data_failure().is_none());

    state.browser.focus_space(personal);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), ProfileId::DEFAULT);
    assert!(state.clear_data_failure().is_some());
    // Another request starts over.
    state.open_clear_data();
    assert!(state.clear_data_failure().is_none());
    cleared();
    state.confirm_clear_data(&mut tx);
    assert!(cleared());
    crate::app::unregister_window(state.window_id);
}

/// A window with a "Work" profile open beside its own and nothing on disk.
fn window_beside_work() -> (AppState, elaris_core::context::ProfileId) {
    let mut state = AppState::new(Some("https://first.example/"));
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    (state, work)
}

#[test]
fn switching_keeps_mixed_tabs_and_space_owners_intact() {
    use crate::tab::TabSection;
    let (mut state, work) = window_beside_work();
    let mut tx = Tx::default();
    let others: Vec<_> = ["Office", "Desk"]
        .into_iter()
        .map(|name| state.browser.create_space(name, None, None, work).unwrap())
        .collect();
    let home = state
        .browser
        .create_space(
            "Reading",
            Some("blue".into()),
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state.switch_space(home, &mut tx);
    let first = state.browser.open_tab("https://reading.example/").unwrap();
    let matching = state
        .browser
        .restore_tab_into(
            "https://matching.example/",
            "",
            true,
            TabSection::Regular,
            home,
            work,
        )
        .unwrap();
    let before = state.browser.spaces().clone();

    state.switch_space(others[0], &mut tx);
    assert_eq!(state.browser.active_space(), others[0]);
    assert_eq!(state.browser.spaces(), &before);
    assert_eq!(state.browser.tab(first).unwrap().space(), home);
    assert_eq!(state.browser.tab(matching).unwrap().space(), home);
    state.switch_space(others[1], &mut tx);
    state.switch_space(home, &mut tx);
    assert_eq!(state.preferred_space(work), Some(others[1]));
}

#[test]
fn editing_the_profile_waits_for_pages_and_reports_why_it_cannot_start() {
    use crate::engine::{Command, Engine, Update};
    use elaris_core::context::ProfileId;
    let (mut state, work) = window_beside_work();
    let first = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut tx = Tx::default();
    for stays in [true, false] {
        state.browser.add_profile(work, None);
        state.browser.tab_mut(first).unwrap().engine.pending_load = None;
        state.open_space_editor(Some(state.browser.active_space()), &mut tx);
        state.pick_space_profile(Some(work));
        state.save_space_editor(&mut tx);
        state.answer_space_reload(true, &mut tx);
        assert!(state.profile_error.is_none());
        assert_eq!(state.browser.active_profile(), ProfileId::DEFAULT);
        assert!(
            fake.commands
                .try_iter()
                .any(|command| command == Command::PreflightClose(first))
        );

        state.open_space_editor(Some(state.browser.active_space()), &mut tx);
        state.pick_space_profile(Some(work));
        state.save_space_editor(&mut tx);
        state.answer_space_reload(true, &mut tx);
        assert_eq!(
            state.spaces_ui.editor.as_ref().unwrap().error.as_deref(),
            Some("Wait for the Space update to finish.")
        );
        state.close_space_editor();

        fake.updates
            .send(Update::CloseDecision(first, !stays))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut tx);
        assert_eq!(state.browser.tab(first).is_some(), stays);
        let profile = if stays { ProfileId::DEFAULT } else { work };
        assert_eq!(state.browser.active_profile(), profile);
    }
}

#[test]
fn windows_of_one_profile_follow_its_settings() {
    let profile = ProfileShared::detached();
    let mut first = AppState::new_in(&profile, None);
    let mut second = AppState::new_in(&profile, None);
    assert!(!second.sync_shared_settings());
    let confirm = !first.settings.confirm_quit;
    first.set_confirm_quit(confirm);
    assert!(second.sync_shared_settings());
    assert_eq!(second.settings.confirm_quit, confirm);
}

#[test]
fn tabs_of_a_profile_off_screen_follow_its_zoom_but_the_window_keeps_its_settings() {
    use crate::tab::TabSection;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let space = state.browser.active_space();
    let mut open = |profile| {
        state
            .browser
            .restore_tab_into(
                "https://example.com/",
                "",
                true,
                TabSection::Regular,
                space,
                profile,
            )
            .unwrap()
    };
    let mine = open(elaris_core::context::ProfileId::DEFAULT);
    let theirs = open(work);
    state.sync_shared_settings();
    let zoom = |state: &AppState, tab| state.browser.page_zoom(state.browser.tab(tab).unwrap());
    let before = (zoom(&state, mine), state.settings.clone());

    // Another window of Work changes its default zoom.
    let services = host.services(work).unwrap();
    let mut settings = services.shared().settings(Default::default()).0;
    settings.page_zoom = 150;
    services.shared().publish_settings(&settings);

    assert!(
        !state.sync_shared_settings(),
        "the window's own settings did not change"
    );
    assert_eq!(zoom(&state, theirs), 150);
    assert_eq!((zoom(&state, mine), state.settings.clone()), before);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn windows_of_another_profile_do_not_follow_them() {
    let mut first = AppState::new_in(&ProfileShared::detached(), None);
    let mut other = AppState::new_in(&ProfileShared::detached(), None);
    let original = other.settings.confirm_quit;
    first.set_confirm_quit(!first.settings.confirm_quit);
    assert!(!other.sync_shared_settings());
    assert_eq!(other.settings.confirm_quit, original);
}

#[test]
fn quitting_clears_history_once_for_each_opted_in_profile() {
    use elaris_core::context::ProfileId;
    use elaris_core::history::History;
    use elaris_core::settings::BrowsingDataKind;

    let _guard = session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::Profiles::open(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
    let window = |id| {
        let services = host.services(id).unwrap();
        let history = History::open(&services.paths().history_file).unwrap();
        history.record_visit(ORIGIN, "Example").unwrap();
        (profile_window(services), history)
    };
    let (mut personal, personal_history) = window(ProfileId::DEFAULT);
    let mut other = profile_window(host.services(ProfileId::DEFAULT).unwrap());
    let (mut work, work_history) = window(host.create("Work").unwrap());
    let (mut keep, kept_history) = window(host.create("Keep").unwrap());
    let (mut closed, closed_history) = window(host.create("Closed").unwrap());
    personal.toggle_clear_on_quit(BrowsingDataKind::History);
    work.toggle_clear_on_quit(BrowsingDataKind::History);
    closed.toggle_clear_on_quit(BrowsingDataKind::History);
    let mut tx = Tx::default();
    window_closed(&mut closed, &mut tx);
    drop(closed);
    assert_eq!(closed_history.recent(10).unwrap().len(), 1);
    for state in [&mut other, &mut work, &mut personal, &mut keep] {
        shut_down(state, &mut tx);
    }
    clear_browsing_data_on_quit(&host);
    assert!(personal_history.recent(10).unwrap().is_empty());
    assert!(work_history.recent(10).unwrap().is_empty());
    assert!(closed_history.recent(10).unwrap().is_empty());
    assert_eq!(kept_history.recent(10).unwrap().len(), 1);
    personal_history.record_visit(ORIGIN, "After").unwrap();
    clear_browsing_data_on_quit(&host);
    assert_eq!(personal_history.recent(10).unwrap().len(), 1);
}

#[test]
fn quitting_one_window_does_not_stop_the_shared_engine() {
    let _guard = session_registry_guard();
    let (engine, fake) = crate::engine::Engine::fake();
    let mut first = AppState::new(None);
    let mut second = AppState::new(None);
    first.browser.connect(engine.clone());
    second.browser.connect(engine);
    shut_down(&mut first, &mut Tx::default());
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, crate::engine::Command::Shutdown))
    );
    shut_down(&mut second, &mut Tx::default());
}

#[test]
fn permission_decisions_stay_inside_their_profile() {
    let profile = ProfileShared::detached();
    let mut first = AppState::new_in(&profile, None);
    let mut same = AppState::new_in(&profile, None);
    let mut other = AppState::new_in(&ProfileShared::detached(), None);

    first.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Block,
    );
    other.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );

    assert!(same.sync_shared_permissions());
    assert_eq!(
        same.permission_store.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Block
    );
    assert!(!first.sync_shared_permissions());
    assert_eq!(
        first.permission_store.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Block
    );
    assert_eq!(
        other.permission_store.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Allow
    );
}

fn saved_urls(paths: &elaris_core::paths::Paths) -> Vec<String> {
    let raw = std::fs::read_to_string(&paths.session_file).unwrap_or_default();
    let file: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    file["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|window| window["tabs"].as_array().into_iter().flatten())
        .filter_map(|tab| tab["url"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn migrated_windows_share_the_default_store_across_launches_and_close() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (work, _) = legacy_work_session(&paths);

    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut first = AppState::new(None);
    assert_eq!(first.browser.tabs()[0].profile(), work);
    let mut second = AppState::build_inner(None, false, work);
    second.browser.open_tab("https://second.example/").unwrap();
    first.persist_session();
    second.persist_session();
    second.session_storage().unwrap().flush_on_close().unwrap();
    assert_eq!(
        saved_urls(&paths),
        ["https://a.example/", "https://second.example/"]
    );
    drop((first, second, host));

    let _host = crate::profiles::host(paths.clone()).unwrap();
    let mut first = AppState::new(None);
    let mut rest = first.take_restored_windows();
    assert_eq!(rest.len(), 1);
    let second = first.new_window_from_session(rest.remove(0)).unwrap();
    assert_eq!(second.browser.tabs()[0].profile(), work);
    let storage = first.session_storage().unwrap();
    super::super::remove_window_session(&second.session_shared(), second.window_id, &storage);
    storage.flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), ["https://a.example/"]);
}

/// Data from before profiles shared one session file: a Work profile whose own file holds
/// `https://a.example/`. Returns that profile and its session file.
fn legacy_work_session(paths: &Paths) -> (ProfileId, PathBuf) {
    let window = Session::new(vec![saved_tab("https://a.example/")], 0);
    write_legacy_session(paths, "Work", window)
}

fn legacy_play_session(paths: &Paths) -> (ProfileId, PathBuf) {
    let window = Session::new(vec![saved_tab("https://play.example/")], 0);
    write_legacy_session(paths, "Play", window)
}

fn write_legacy_session(paths: &Paths, name: &str, mut window: Session) -> (ProfileId, PathBuf) {
    let host = crate::profiles::host(paths.clone()).unwrap();
    let profile = host.create(name).unwrap();
    let file = host.registry().paths(profile).session_file;
    window.set_identity(elaris_session::SessionIdentity {
        profile: profile.raw(),
        ..elaris_session::SessionIdentity::DEFAULT
    });
    std::fs::write(&file, serde_json::to_vec(&window).unwrap()).unwrap();
    (profile, file)
}

fn legacy_work_and_closed_play(paths: &Paths) -> (ProfileId, ProfileId) {
    let (work, _) = legacy_work_session(paths);
    let (play, play_file) = legacy_play_session(paths);
    close_at_launch(&play_file);
    (work, play)
}

/// Rewrites a single-window session file as one its launch leaves closed.
fn close_at_launch(file: &std::path::Path) {
    let window: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let closed = serde_json::json!({
        "format": 1, "restore_on_launch": false, "windows": [window],
    });
    std::fs::write(file, serde_json::to_vec(&closed).unwrap()).unwrap();
}

fn tab_urls(state: &AppState) -> Vec<&str> {
    state
        .browser
        .tabs()
        .iter()
        .map(|tab| tab.url.as_str())
        .collect()
}

#[test]
fn a_missing_merged_session_offers_the_old_windows_instead_of_reopening_them() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (work, _) = legacy_work_session(&paths);

    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    assert_eq!(tab_urls(&state), ["https://a.example/"]);
    assert_eq!(saved_urls(&paths), ["https://a.example/"]);
    let old = state.browser.tabs()[0].id();
    state.browser.open_tab("https://b.example/").unwrap();
    state.browser.close_tab(old);
    state.persist_session();
    state.session_storage().unwrap().flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), ["https://b.example/"]);
    drop((state, host));

    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    assert_eq!(tab_urls(&state), ["https://b.example/"]);
    assert!(state.take_restored_windows().is_empty());
    assert!(state.recoverable_windows.is_empty());
    drop((state, host));

    std::fs::remove_file(&paths.session_file).unwrap();
    // Recovery reopens every tab even when launches start blank.
    std::fs::write(&paths.config_file, "[startup]\nmode = \"blank\"\n").unwrap();
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    assert!(!tab_urls(&state).contains(&"https://a.example/"));
    assert!(state.take_restored_windows().is_empty());
    assert!(!paths.session_file.exists());

    let sessions = state.recoverable_windows.clone();
    state.offer_session_recovery(&mut Tx::default());
    let offer = &state.toasts.shown.last().unwrap().toast;
    assert!(offer.persistent);
    assert_eq!(offer.action.as_ref().unwrap().label, "Restore");
    assert!(state.recoverable_windows.is_empty());

    let recovered = state.recover_windows(sessions);
    assert_eq!(recovered.len(), 1);
    assert_eq!(tab_urls(&recovered[0]), ["https://a.example/"]);
    assert_eq!(recovered[0].browser.tabs()[0].profile(), work);
    state.session_storage().unwrap().flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), ["https://a.example/"]);
    drop((recovered, state, host));
}

#[test]
fn an_interrupted_session_migration_is_retried() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let marker = paths.application_dir.join("session-migrated");
    let (_, work_file) = legacy_work_session(&paths);
    let legacy = std::fs::read(&work_file).unwrap();

    // One profile's file cannot be read.
    std::fs::write(&work_file, "{").unwrap();
    let host = crate::profiles::host(paths.clone()).unwrap();
    drop((AppState::new(None), host));
    assert!(!marker.exists() && !paths.session_file.exists());
    std::fs::write(&work_file, &legacy).unwrap();

    // The merged file cannot be saved: a directory takes its place once storage is open.
    let host = crate::profiles::host(paths.clone()).unwrap();
    let services = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    std::fs::create_dir(&paths.session_file).unwrap();
    drop((AppState::new(None), services, host));
    assert!(!marker.exists());
    std::fs::remove_dir(&paths.session_file).unwrap();

    let host = crate::profiles::host(paths.clone()).unwrap();
    let state = AppState::new(None);
    assert_eq!(tab_urls(&state), ["https://a.example/"]);
    assert!(marker.exists());
    assert_eq!(std::fs::read(&work_file).unwrap(), legacy);
    drop((state, host));
}

#[test]
fn a_window_of_another_profile_in_the_default_file_keeps_that_file_unmerged() {
    for closed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = elaris_core::paths::Paths::for_profile_root(root.path());
        let home = Session::new(vec![saved_tab("https://home.example/")], 0);
        let mut foreign = Session::new(vec![saved_tab("https://foreign.example/")], 0);
        foreign.set_identity(elaris_session::SessionIdentity {
            profile: crate::profiles::other_profile_id().raw(),
            ..elaris_session::SessionIdentity::DEFAULT
        });
        let host = crate::profiles::host(paths.clone()).unwrap();
        let file = serde_json::json!({
            "format": 1, "restore_on_launch": !closed, "windows": [home, foreign],
        });
        let original = serde_json::to_vec(&file).unwrap();
        std::fs::write(&paths.session_file, &original).unwrap();

        let mut state = AppState::new(None);
        assert_eq!(tab_urls(&state).contains(&"https://home.example/"), !closed);
        assert!(!tab_urls(&state).contains(&"https://foreign.example/"));
        assert!(state.take_restored_windows().is_empty());
        state.browser.open_tab("https://later.example/").unwrap();
        state.persist_session();
        state.session_storage().unwrap().flush_on_close().unwrap();
        drop((state, host));
        assert_eq!(std::fs::read(&paths.session_file).unwrap(), original);
        assert!(!paths.application_dir.join("session-migrated").exists());
    }
}

#[test]
fn a_session_migration_stopped_before_its_marker_is_recorded_without_importing_again() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let marker = paths.application_dir.join("session-migrated");
    legacy_work_session(&paths);
    let host = crate::profiles::host(paths.clone()).unwrap();
    drop((AppState::new(None), host));
    std::fs::remove_file(&marker).unwrap();

    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    assert_eq!(tab_urls(&state), ["https://a.example/"]);
    assert!(state.take_restored_windows().is_empty());
    assert!(marker.exists());
    drop((state, host));

    std::fs::remove_file(&paths.session_file).unwrap();
    let _host = crate::profiles::host(paths.clone()).unwrap();
    let state = AppState::new(None);
    assert!(!tab_urls(&state).contains(&"https://a.example/"));
    assert_eq!(state.recoverable_windows.len(), 1);
}

#[test]
fn the_first_merged_save_keeps_windows_that_stay_closed() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (_, play) = legacy_work_and_closed_play(&paths);
    let home = Session::new(vec![saved_tab("https://home.example/")], 0);
    std::fs::write(&paths.session_file, serde_json::to_vec(&home).unwrap()).unwrap();
    close_at_launch(&paths.session_file);

    // Neither launch saves anything after the migration, as when Elaris crashes.
    for _ in 0..2 {
        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(None);
        assert_eq!(tab_urls(&state), ["https://a.example/"]);
        assert!(state.take_restored_windows().is_empty());
        let kept: Vec<_> = state
            .session_shared()
            .sessions()
            .skipped()
            .cloned()
            .collect();
        let urls: Vec<_> = kept.iter().map(|window| &window.tabs[0].url).collect();
        assert_eq!(urls, ["https://home.example/", "https://play.example/"]);
        assert_eq!(kept[1].profile_of(0), play.raw());
        assert!(paths.application_dir.join("session-migrated").exists());

        let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
        assert_eq!(saved.skipped, kept);
        assert_eq!(saved_urls(&paths), ["https://a.example/"]);
        drop((state, host));
    }
}

/// The first page of every saved window that stays closed.
fn skipped_urls(paths: &elaris_core::paths::Paths) -> Vec<String> {
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    let first = |window: Session| window.tabs[0].url.clone();
    saved.skipped.into_iter().map(first).collect()
}

#[test]
fn ordinary_saves_keep_closed_windows_apart_across_launches() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (_, play) = legacy_work_and_closed_play(&paths);

    for launch in 0..3 {
        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(None);
        assert!(!tab_urls(&state).contains(&"https://play.example/"));
        assert!(state.take_restored_windows().is_empty(), "launch {launch}");
        let storage = state.session_storage().unwrap();

        state.browser.open_tab("https://new.example/").unwrap();
        state.persist_session();
        storage.flush_on_close().unwrap();
        assert_eq!(skipped_urls(&paths), ["https://play.example/"]);

        let mut other =
            AppState::build_inner(None, false, elaris_core::context::ProfileId::DEFAULT);
        other.browser.open_tab("https://other.example/").unwrap();
        let source = state.session_snapshot();
        other
            .persist_transfer(state.window_id, &source, std::time::Instant::now())
            .unwrap();
        assert_eq!(skipped_urls(&paths), ["https://play.example/"]);
        super::super::remove_window_session(&other.session_shared(), other.window_id, &storage);

        state
            .clear_saved_history(elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
        assert_eq!(skipped_urls(&paths), ["https://play.example/"]);

        let error = state.remove_profile(play).unwrap_err().to_string();
        assert!(error.contains("Saved windows not open now:"), "{error}");
        assert!(error.contains("https://play.example/"), "{error}");
        assert!(host.registry().get(play).is_ok());

        super::super::window_sessions::save_closed_final_session(
            &state.session_shared(),
            state.window_id,
            &storage,
        );
        storage.flush_on_close().unwrap();
        assert_eq!(skipped_urls(&paths), ["https://play.example/"]);
        drop((state, other, storage, host));
    }
}

#[test]
fn a_closed_window_that_blocks_a_profile_deletion_can_be_reopened() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (work, play) = legacy_work_and_closed_play(&paths);
    let _host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);

    let mut tx = Tx::default();
    state.container_delete = Some((work, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    assert!(
        state.toasts.shown.is_empty(),
        "an open window needs no offer"
    );
    state.container_delete = Some((play, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    let offer = &state.toasts.shown.last().unwrap().toast;
    assert_eq!(offer.action.as_ref().unwrap().label, "Restore");
    assert_eq!(skipped_urls(&paths), ["https://play.example/"]);

    let windows = state.reopen_skipped_windows(|session| session.uses_profile(play.raw()));
    assert_eq!(windows.len(), 1);
    assert_eq!(tab_urls(&windows[0]), ["https://play.example/"]);
    assert_eq!(windows[0].browser.tabs()[0].profile(), play);
    state.session_storage().unwrap().flush_on_close().unwrap();
    assert!(skipped_urls(&paths).is_empty());
    let mut saved = saved_urls(&paths);
    saved.sort();
    assert_eq!(saved, ["https://a.example/", "https://play.example/"]);

    let error = state.remove_profile(play).unwrap_err().to_string();
    assert!(!error.contains("Saved windows"), "{error}");
}

#[test]
fn a_confirmed_deletion_waits_for_the_profiles_last_writes() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    let (resume, worker) = crate::profiles::tests::close_with_queued_session(
        host.services(work).unwrap(),
        Session::new(vec![saved_tab("https://last.example/")], 0),
    );

    let mut tx = Tx::default();
    state.container_delete = Some((work, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    assert!(!state.poll_site_erase(&mut tx));
    assert!(state.profile_error.is_none());
    assert!(host.registry().get(work).is_ok());

    // Confirming another meanwhile neither deletes it nor drops the first.
    let play = host.create("Play").unwrap();
    state.container_delete = Some((play, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    assert!(state.profile_error.take().unwrap().contains("Try again"));

    resume.send(()).unwrap();
    worker.join().unwrap();
    std::thread::sleep(crate::app::space_delete::ERASE_RETRY);
    assert!(state.poll_site_erase(&mut tx));
    assert!(state.profile_error.is_none());
    assert!(host.registry().get(work).is_err());
    assert!(host.registry().get(play).is_ok());
    assert!(!state.poll_site_erase(&mut tx), "tried once");
    state.container_delete = Some((play, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    assert!(host.registry().get(play).is_err());
}

/// Restore reads the closed windows as they are then, so a clear made while it was on offer counts.
/// A window that cannot open stays saved.
#[test]
fn restoring_closed_windows_leaves_out_history_cleared_since_the_offer() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let play = host.create("Play").unwrap();
    let mut state = AppState::new(None);
    let owner = elaris_session::SessionIdentity {
        profile: play.raw(),
        ..elaris_session::SessionIdentity::DEFAULT
    };
    let mut pinned = session_with_pin(
        "https://pin.example/",
        "https://pin.example/seen",
        &["https://old.example/"],
    );
    pinned.set_identity(owner);
    let shared = state.session_shared();
    shared.sessions().guard_skipped([pinned]);

    let mut tx = Tx::default();
    state.container_delete = Some((play, elaris_core::context::ContainerId::DEFAULT));
    state.delete_container(&mut tx);
    let offer = &state.toasts.shown.last().unwrap().toast;
    assert_eq!(offer.action.as_ref().unwrap().label, "Restore");
    state.clear_saved_history(play).unwrap();
    let mut foreign = Session::new(vec![saved_tab("https://foreign.example/")], 0);
    foreign.set_identity(elaris_session::SessionIdentity {
        container: owner.container + 1,
        ..owner
    });
    shared.sessions().guard_skipped([foreign.clone()]);

    let windows = state.reopen_skipped_windows(|session| session.uses_profile(play.raw()));
    let urls: Vec<_> = windows.iter().map(tab_urls).collect();
    assert_eq!(urls, [["https://pin.example/"]]);
    let left: Vec<_> = shared.sessions().skipped().cloned().collect();
    assert_eq!(left, [foreign]);
}

#[test]
fn session_recovery_offers_readable_profiles_and_reports_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (_, work_file) = legacy_work_session(&paths);
    let (_, play_file) = legacy_play_session(&paths);
    let host = crate::profiles::host(paths.clone()).unwrap();
    drop((AppState::new(None), host));
    std::fs::remove_file(&paths.session_file).unwrap();

    std::fs::write(&work_file, "{").unwrap();
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    assert_eq!(state.recoverable_windows.len(), 1);
    assert_eq!(
        state.recoverable_windows[0].tabs[0].url,
        "https://play.example/"
    );
    state.offer_session_recovery(&mut Tx::default());
    let offer = &state.toasts.shown.last().unwrap().toast;
    assert!(offer.detail.as_ref().unwrap().contains("could not be read"));
    assert_eq!(offer.action.as_ref().unwrap().label, "Restore");
    drop((state, host));

    std::fs::write(&play_file, "{").unwrap();
    let _host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(None);
    state.offer_session_recovery(&mut Tx::default());
    let notice = &state.toasts.shown.last().unwrap().toast;
    assert!(notice.persistent && notice.action.is_none());
    assert!(
        notice
            .detail
            .as_ref()
            .unwrap()
            .contains("could not be read")
    );
}

#[test]
fn skipped_windows_still_name_the_tab_blocking_profile_deletion() {
    for restore in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = elaris_core::paths::Paths::for_profile_root(root.path());
        let host = crate::profiles::host(paths.clone()).unwrap();
        let work = host.create("Work").unwrap();
        let saved = session_of(elaris_session::SessionIdentity {
            profile: work.raw(),
            ..elaris_session::SessionIdentity::DEFAULT
        });
        std::fs::write(&paths.config_file, "[startup]\nmode = \"blank\"\n").unwrap();
        std::fs::write(
            &paths.session_file,
            elaris_session::encode(&[Session::new(vec![], 0), saved], restore).unwrap(),
        )
        .unwrap();
        let mut state = AppState::new(None);
        assert!(state.take_restored_windows().is_empty());
        state.persist_session();
        let error = state.remove_profile(work).unwrap_err().to_string();
        assert!(
            error.contains("Saved windows not open now: https://a.example/"),
            "{error}"
        );
        assert!(host.registry().get(work).is_ok());
    }
}

/// A window with one pinned tab that went from `home` to `away`, then the `regular` tabs.
fn session_with_pin(home: &str, away: &str, regular: &[&str]) -> Session {
    let mut pin = saved_tab(away);
    pin.pinned_page = Some(elaris_session::PinnedPage {
        url: home.into(),
        title: String::new(),
        favicon: None,
        landing: None,
    });
    let tabs = std::iter::once(pin)
        .chain(regular.iter().map(|url| saved_tab(url)))
        .map(std::sync::Arc::new)
        .collect();
    Session::new_with_sections(tabs, 0, Vec::new(), vec![0])
}

fn session_urls(windows: &[Session]) -> Vec<&str> {
    windows
        .iter()
        .flat_map(|window| window.tabs.iter().map(|tab| tab.url.as_str()))
        .collect()
}

#[test]
fn recovery_leaves_out_history_cleared_before_or_after_the_offer() {
    for offered_first in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = elaris_core::paths::Paths::for_profile_root(root.path());
        let legacy = session_with_pin(
            "https://pin.example/",
            "https://away.example/",
            &["https://old.example/"],
        );
        let (work, _) = write_legacy_session(&paths, "Work", legacy);
        legacy_play_session(&paths);
        let clear = |state: &AppState| {
            // A clear that cannot be recorded fails.
            let marker = paths
                .application_dir
                .join(format!("session-cleared-{}", work.raw()));
            std::fs::create_dir(&marker).unwrap();
            assert!(state.clear_saved_history(work).is_err());
            std::fs::remove_dir(&marker).unwrap();
            state.clear_saved_history(work).unwrap();
        };

        let host = crate::profiles::host(paths.clone()).unwrap();
        let state = AppState::new(None);
        if !offered_first {
            clear(&state);
        }
        drop((state, host));
        std::fs::remove_file(&paths.session_file).unwrap();

        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(None);
        let offered = std::mem::take(&mut state.recoverable_windows);
        if offered_first {
            assert!(session_urls(&offered).contains(&"https://old.example/"));
            let other = AppState::build_inner(None, false, work);
            clear(&other);
        } else {
            assert_eq!(
                session_urls(&offered),
                ["https://pin.example/", "https://play.example/"]
            );
        }
        let recovered = state.recover_windows(offered);
        let mut urls: Vec<_> = recovered.iter().flat_map(tab_urls).collect();
        urls.sort_unstable();
        assert_eq!(urls, ["https://pin.example/", "https://play.example/"]);
        drop((recovered, state, host));
    }
}

#[test]
fn an_unmerged_file_found_after_migration_is_only_offered() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let (work, _) = legacy_work_session(&paths);
    legacy_play_session(&paths);
    let host = crate::profiles::host(paths.clone()).unwrap();
    let state = AppState::new(None);
    state.clear_saved_history(work).unwrap();
    drop((state, host));

    let window = |url: &str, profile: u64| {
        let mut window = Session::new(vec![saved_tab(url)], 0);
        window.set_identity(elaris_session::SessionIdentity {
            profile,
            ..elaris_session::SessionIdentity::DEFAULT
        });
        window
    };
    let home = elaris_core::context::ProfileId::DEFAULT.raw();
    let unmerged = serde_json::to_vec(&serde_json::json!({
        "format": 1,
        "restore_on_launch": true,
        "windows": [
            window("https://home.example/", home),
            window("https://foreign.example/", work.raw()),
        ],
        "skipped": [
            window("https://closed.example/", home),
            window("https://foreign-closed.example/", work.raw()),
        ],
    }))
    .unwrap();
    std::fs::write(&paths.session_file, &unmerged).unwrap();
    let kept = || -> Vec<Vec<u8>> {
        std::fs::read_dir(paths.session_file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_str().unwrap();
                name.starts_with("session-unmerged-")
            })
            .map(|path| std::fs::read(path).unwrap())
            .collect()
    };

    // The first launch saves nothing, as when Elaris crashes.
    for launch in 0..2 {
        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(None);
        assert!(!tab_urls(&state).contains(&"https://home.example/"));
        assert!(state.take_restored_windows().is_empty());
        assert_eq!(state.session_shared().sessions().skipped().count(), 0);
        let mut offered = session_urls(&state.recoverable_windows);
        offered.sort_unstable();
        assert_eq!(
            offered,
            [
                "https://closed.example/",
                "https://home.example/",
                "https://play.example/"
            ]
        );
        if launch == 1 {
            state.browser.open_tab("https://new.example/").unwrap();
            state.persist_session();
            state.session_storage().unwrap().flush_on_close().unwrap();
            assert_eq!(saved_urls(&paths), ["https://new.example/"]);
        }
        assert_eq!(kept(), std::slice::from_ref(&unmerged));
        drop((state, host));
    }

    let _host = crate::profiles::host(paths.clone()).unwrap();
    let state = AppState::new(None);
    assert_eq!(tab_urls(&state), ["https://new.example/"]);
    assert!(state.recoverable_windows.is_empty());
}

#[test]
fn restored_pins_follow_the_setting_of_their_own_profile() {
    use elaris_core::context::ProfileId;
    let page = |name: &str, home: bool| {
        let path = if home { "" } else { "away" };
        format!("https://{name}.example/{path}")
    };
    for persistent in [false, true] {
        for window_home in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let paths = elaris_core::paths::Paths::for_profile_root(root.path());
            let host = crate::profiles::host(paths).unwrap();
            let work = host.create("Work").unwrap();
            // Each profile picks for itself only while they don't share it.
            let home = host.services(ProfileId::DEFAULT).unwrap();
            home.shared()
                .sharing()
                .choose(Default::default(), &Default::default());
            let services = [(ProfileId::DEFAULT, window_home), (work, !window_home)].map(
                |(profile, pinned_restore_home)| {
                    let services = host.services(profile).unwrap();
                    services
                        .shared()
                        .publish_settings(&elaris_core::settings::Settings {
                            pinned_restore_home,
                            ..Default::default()
                        });
                    services
                },
            );
            let pinned = |name| session_with_pin(&page(name, true), &page(name, false), &[]);
            let mut session = pinned("personal");
            assert!(session.absorb(&pinned("work"), work.raw(), "Work"));

            let mut state = AppState::new(None);
            if persistent {
                state.restore_persistent_tabs(&session);
            } else {
                state.restore_session(&session);
            }
            for (name, profile, home) in [
                ("personal", ProfileId::DEFAULT, window_home),
                ("work", work, !window_home),
            ] {
                let tab = state
                    .browser
                    .tabs()
                    .iter()
                    .find(|tab| tab.profile() == profile && tab.pinned_page().is_some())
                    .unwrap();
                assert_eq!(tab.url, page(name, home), "persistent {persistent}");
            }
            drop((state, services, host));
        }
    }
}

#[test]
fn clearing_work_history_excludes_old_pages_in_every_window_until_navigation() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut home = AppState::new(Some("https://home.example/"));
    let mut other = AppState::build_inner(None, false, work);
    let tab = other.browser.open_tab("https://old.example/").unwrap();
    home.persist_session();
    other.persist_session();
    home.clear_saved_history(work).unwrap();
    other.persist_session();
    let storage = home.session_storage().unwrap();
    storage.flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), ["https://home.example/"]);
    other.browser.navigate(tab, "https://new.example/").unwrap();
    other.persist_session();
    storage.flush_on_close().unwrap();
    assert_eq!(
        saved_urls(&paths),
        ["https://home.example/", "https://new.example/"]
    );
}

/// A move whose source snapshot predates a history clear saves none of the cleared pages.
#[test]
fn a_transfer_snapshot_taken_before_a_clear_keeps_cleared_pages_out() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut home = AppState::new(Some("https://home.example/"));
    let mut other = AppState::build_inner(None, false, work);
    other.browser.open_tab("https://old.example/").unwrap();
    home.persist_session();
    other.persist_session();
    let stale = other.session_snapshot();
    let taken = std::time::Instant::now();
    home.clear_saved_history(work).unwrap();
    home.persist_transfer(other.window_id, &stale, taken)
        .unwrap();
    home.session_storage().unwrap().flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), ["https://home.example/"]);
}

/// Opens `home` pinned in `section`, then leaves the tab on `away`.
fn pin_and_leave(
    state: &mut AppState,
    section: crate::tab::TabSection,
    home: &str,
    away: &str,
) -> crate::tab::TabId {
    let tab = state.browser.open_tab(home).unwrap();
    state.browser.move_tab_to(tab, section, 0).unwrap();
    let page = state.browser.tab_mut(tab).unwrap();
    page.url = away.into();
    page.title = "Secret".into();
    tab
}

#[test]
fn clearing_history_saves_pins_on_their_pinned_pages() {
    use crate::tab::TabSection;
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut home = AppState::new(Some("https://home.example/"));
    let mut other = AppState::build_inner(None, false, work);
    other.browser.open_tab("https://old.example/").unwrap();
    let away = "https://away.example/secret";
    pin_and_leave(&mut other, TabSection::Pinned, "https://pin.example/", away);
    pin_and_leave(
        &mut other,
        TabSection::Favourite,
        "https://favourite.example/",
        away,
    );
    home.persist_session();
    other.persist_session();
    let stale = other.session_snapshot();
    let taken = std::time::Instant::now();
    home.clear_saved_history(work).unwrap();
    let expected = [
        "https://home.example/",
        "https://favourite.example/",
        "https://pin.example/",
    ];
    let storage = home.session_storage().unwrap();
    assert_eq!(saved_urls(&paths), expected);
    other.persist_session();
    storage.flush_on_close().unwrap();
    assert_eq!(saved_urls(&paths), expected);
    home.persist_transfer(other.window_id, &stale, taken)
        .unwrap();
    assert_eq!(saved_urls(&paths), expected);
    let raw = std::fs::read_to_string(&paths.session_file).unwrap();
    assert!(!raw.contains("away.example") && !raw.contains("Secret"));
}

#[test]
fn a_clear_that_cannot_be_saved_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let _host = crate::profiles::host(paths.clone()).unwrap();
    let mut state = AppState::new(Some("https://home.example/"));
    state.persist_session();
    state.session_storage().unwrap().flush_on_close().unwrap();
    let shared = state.session_shared();
    let windows = shared.sessions().snapshot();
    let session = state.session_snapshot();
    let default = elaris_core::context::ProfileId::DEFAULT;

    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::remove_file(&paths.session_file).unwrap();
    std::fs::create_dir(&paths.session_file).unwrap();
    assert!(state.clear_saved_history(default).is_err());
    assert!(shared.history_cleared.read().unwrap().is_empty());
    assert_eq!(shared.sessions().snapshot(), windows);
    assert_eq!(state.session_snapshot(), session);

    std::fs::remove_dir(&paths.session_file).unwrap();
    state.clear_saved_history(default).unwrap();
    assert!(state.session_snapshot().tabs.is_empty());
    assert!(saved_urls(&paths).is_empty());
}

fn saved_tab(url: &str) -> SessionTab {
    SessionTab {
        url: url.into(),
        title: String::new(),
        favicon: None,
        pinned_page: None,
        custom_title: None,
    }
}

fn session_of(owner: elaris_session::SessionIdentity) -> Session {
    let mut session = Session::new(vec![saved_tab("https://a.example/")], 0);
    session.set_identity(owner);
    session
}

#[test]
fn a_session_restores_only_into_the_identity_that_saved_it() {
    let default = elaris_session::SessionIdentity::DEFAULT;
    let mut own = AppState::new_in(&ProfileShared::detached(), None);
    own.restore_session(&session_of(default));
    assert_eq!(own.browser.tabs().len(), 1);

    // A deleted or unknown profile or container never falls back to this window's identity.
    for other in [
        elaris_session::SessionIdentity {
            profile: 2,
            ..default
        },
        elaris_session::SessionIdentity {
            container: 2,
            ..default
        },
    ] {
        let mut window = AppState::new_in(&ProfileShared::detached(), None);
        window.restore_session(&session_of(other));
        assert!(window.browser.tabs().is_empty(), "{other:?}");
        window.restore_persistent_tabs(&session_of(other));
        assert!(window.browser.tabs().is_empty(), "{other:?}");
        assert!(
            window.new_window_from_session(session_of(other)).is_none(),
            "{other:?}"
        );
    }
}

#[test]
fn a_session_saved_before_profiles_belongs_to_the_default_identity() {
    let legacy =
        br#"{"version":5,"tabs":[{"url":"https://a.example/","title":""}],"active_tab":0}"#;
    let session = elaris_session::decode(legacy).unwrap().unwrap().remove(0);
    let mut window = AppState::new_in(&ProfileShared::detached(), None);
    window.restore_session(&session);
    assert_eq!(window.browser.tabs().len(), 1);
    assert_eq!(
        window.session_snapshot().identity(),
        window.session_identity()
    );
}

#[test]
fn private_windows_never_save_a_session() {
    let mut window = AppState::new_in(&ProfileShared::detached(), None);
    window.make_private();
    window.browser.open_tab("https://private.example/").unwrap();
    assert!(window.session_persistence_blocked());
}

#[test]
fn a_refused_session_file_survives_every_later_save() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    let foreign = session_of(elaris_session::SessionIdentity {
        profile: 2,
        container: 1,
    });
    let saved = elaris_session::encode(std::slice::from_ref(&foreign), true).unwrap();
    std::fs::write(&paths.session_file, &saved).unwrap();
    let storage = std::sync::Arc::new(crate::storage::Storage::open(paths.clone()).unwrap());

    let mut window = AppState::new_in(&ProfileShared::detached(), None);
    window.storage = Some(std::sync::Arc::clone(&storage));
    window.restore_session(&foreign);
    assert!(window.browser.tabs().is_empty());

    // The window now saves, the way closing or any change would.
    window.browser.open_tab("https://other.example/").unwrap();
    window.persist_session();
    window.persist_session_if_changed();
    assert!(
        storage
            .save_sessions_for_launch(&std::iter::once(window.session_snapshot()).collect())
            .is_err()
    );
    storage.flush_on_close().unwrap();
    assert_eq!(std::fs::read(&paths.session_file).unwrap(), saved);
}

/// A window with one page, asking to use the camera on [`ORIGIN`], and the engine it talks to.
fn asking_for_the_camera(
    shared: &std::sync::Arc<ProfileShared>,
    private: bool,
) -> (AppState, crate::tab::TabId, crate::engine::FakeEngine) {
    let mut state = AppState::new_in(shared, None);
    if private {
        state.make_private();
    }
    let tab = state.browser.open_tab(ORIGIN).unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().permission_prompt = Some(camera_prompt().into());
    fake.commands.try_iter().for_each(drop);
    (state, tab, fake)
}

fn camera_prompt() -> elaris::engine_api::PermissionPrompt {
    elaris::engine_api::PermissionPrompt {
        request_id: 1,
        origin: ORIGIN.into(),
        requesting_origin: ORIGIN.into(),
        key: "camera".into(),
        os_denied: false,
    }
}

/// The answers sent with the replies to a page's permission prompts, in order. The engine keeps
/// one when the page takes the reply and otherwise drops it.
fn sent_answers(
    fake: &crate::engine::FakeEngine,
) -> Vec<Option<crate::profiles::PermissionAnswer>> {
    use crate::engine::{Command, ViewCommand};
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::ReplyToPermission { answer, .. }) => Some(answer),
            Command::SetPermission(..) => panic!("only the engine decides that an answer counts"),
            _ => None,
        })
        .collect()
}

fn sent_answer(fake: &crate::engine::FakeEngine) -> crate::profiles::PermissionAnswer {
    let mut answers = sent_answers(fake);
    assert_eq!(answers.len(), 1);
    answers.remove(0).expect("a lasting answer")
}

fn camera(state: &mut AppState) -> PermissionState {
    state.sync_shared_permissions();
    state.permission_store.state(ORIGIN, PermissionKind::Camera)
}

#[test]
fn a_private_window_stores_no_permission_choice() {
    let (mut private, tab, fake) = asking_for_the_camera(&ProfileShared::detached(), true);
    private.answer_permission(tab, 1, Some(true));
    assert!(matches!(sent_answers(&fake)[..], [None]));
    assert_eq!(camera(&mut private), PermissionState::Ask);
}

/// The page can navigate or lose the frame that asked while the prompt is still on screen. The
/// engine then refuses the reply, and the click decides nothing.
#[test]
fn a_prompt_answer_the_page_no_longer_takes_is_not_saved() {
    let shared = ProfileShared::detached();
    let (mut asked, tab, fake) = asking_for_the_camera(&shared, false);
    asked.answer_permission(tab, 1, Some(true));
    let refused = sent_answer(&fake);
    assert_eq!(camera(&mut asked), PermissionState::Ask);
    drop(refused);
    assert_eq!(camera(&mut asked), PermissionState::Ask);
}

/// No window has to stay open for an accepted answer to count, and whatever another window decides
/// next stands.
#[test]
fn a_prompt_answer_outlives_its_window_and_yields_to_a_later_reset() {
    let shared = ProfileShared::detached();
    let (mut asked, tab, fake) = asking_for_the_camera(&shared, false);
    let mut other = AppState::new_in(&shared, None);
    asked.answer_permission(tab, 1, Some(true));
    drop(asked);

    assert_eq!(sent_answer(&fake).keep(), PermissionState::Allow);
    assert_eq!(camera(&mut other), PermissionState::Allow);
    other.reset_origin_permissions(ORIGIN.into());
    assert_eq!(camera(&mut other), PermissionState::Ask);
}

/// A reset made before the engine reached the answer stands too, though the site was undecided
/// before it and is after.
#[test]
fn a_prompt_answer_yields_to_a_reset_made_before_the_page_took_it() {
    let shared = ProfileShared::detached();
    let (mut asked, tab, fake) = asking_for_the_camera(&shared, false);
    let mut other = AppState::new_in(&shared, None);
    asked.answer_permission(tab, 1, Some(true));
    other.reset_origin_permissions(ORIGIN.into());
    assert_eq!(sent_answer(&fake).keep(), PermissionState::Ask);
    assert_eq!(camera(&mut asked), PermissionState::Ask);

    // An answer given after the reset counts.
    asked.answer_permission(tab, 1, Some(true));
    assert_eq!(sent_answer(&fake).keep(), PermissionState::Allow);
}

/// A reload read before a newer decision, a reset to Ask included, is read again rather than
/// applied over it.
#[test]
fn a_configuration_reload_never_undoes_a_decision_made_since_it_was_asked_for() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    let storage = std::sync::Arc::new(crate::storage::Storage::open(paths).unwrap());
    let reloaded = || {
        storage.flush_on_close().unwrap();
        let mut reloads = storage.take_config_updates().reloads.into_iter();
        reloads.next().map(|(load, writes)| (load.unwrap(), writes))
    };
    let shared = ProfileShared::detached();
    let (mut state, tab, fake) = asking_for_the_camera(&shared, false);
    state.storage = Some(std::sync::Arc::clone(&storage));
    let mut tx = Tx::default();
    let allow = PermissionState::Allow;

    state.save_permission_choice(ORIGIN.into(), PermissionKind::Camera, allow);
    state.reload_configuration();
    let (load, writes) = reloaded().unwrap();
    assert_eq!(
        load.permissions.state(ORIGIN, PermissionKind::Camera),
        allow
    );
    state.reset_origin_permissions(ORIGIN.into());
    state.apply_config_load(load, writes, &mut tx);
    assert_eq!(camera(&mut state), PermissionState::Ask);
    let (load, writes) = reloaded().expect("the stale reload is read again");
    state.apply_config_load(load, writes, &mut tx);
    assert_eq!(camera(&mut state), PermissionState::Ask);
    assert!(reloaded().is_none(), "a current reload is read once");

    // An answer the page took after the reload was asked for stands as well.
    state.reload_configuration();
    let (load, writes) = reloaded().unwrap();
    fake.commands.try_iter().for_each(drop);
    state.answer_permission(tab, 1, Some(true));
    assert_eq!(sent_answer(&fake).keep(), allow);
    state.apply_config_load(load, writes, &mut tx);
    assert_eq!(camera(&mut state), allow);
    let (load, writes) = reloaded().unwrap();
    state.apply_config_load(load, writes, &mut tx);
    assert_eq!(camera(&mut state), allow);
}

/// A reset the file could not take still beats the older decision there: a reload waits until the
/// reset is saved.
#[test]
fn a_configuration_reload_never_undoes_a_decision_that_failed_to_save() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    let config = paths.config_file.clone();
    let storage = std::sync::Arc::new(crate::storage::Storage::open(paths).unwrap());
    let shared = ProfileShared::detached();
    let (mut state, _tab, _fake) = asking_for_the_camera(&shared, false);
    state.storage = Some(std::sync::Arc::clone(&storage));
    let mut tx = Tx::default();
    let mut poll = |state: &mut AppState| {
        storage.flush_on_close().unwrap();
        crate::app::lifecycle::update_configuration(state, &Default::default(), &mut tx);
    };

    state.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    poll(&mut state);
    let allowed = std::fs::read_to_string(&config).unwrap();
    state.reload_configuration();
    storage.flush_on_close().unwrap();

    // Nothing can replace a directory with a file.
    std::fs::remove_file(&config).unwrap();
    std::fs::create_dir(&config).unwrap();
    state.reset_origin_permissions(ORIGIN.into());
    poll(&mut state);
    assert_eq!(camera(&mut state), PermissionState::Ask);
    assert!(state.configuration_save_issue.is_some());
    // The stale reload was asked for again, and so is one by hand.
    poll(&mut state);
    state.reload_configuration();
    poll(&mut state);
    assert_eq!(camera(&mut state), PermissionState::Ask);
    assert!(state.configuration_save_issue.is_some());

    std::fs::remove_dir(&config).unwrap();
    std::fs::write(&config, allowed).unwrap();
    state.reload_configuration();
    poll(&mut state);
    assert_eq!(camera(&mut state), PermissionState::Ask);
    assert_eq!(state.configuration_issue, None);
    assert_eq!(state.configuration_save_issue, None);
    let saved = std::fs::read_to_string(&config).unwrap();
    assert!(!saved.contains("camera = \"allow\""), "{saved}");
}

/// An answer to a prompt that another window's decision, or a block by default, has settled
/// changes nothing, and nor does one to a prompt the page no longer shows.
#[test]
fn a_prompt_answer_does_not_replace_a_decision_made_since_the_page_asked() {
    let shared = ProfileShared::detached();
    let (mut asked, tab, fake) = asking_for_the_camera(&shared, false);
    let mut other = AppState::new_in(&shared, None);
    asked.answer_permission(tab, 2, Some(true));
    asked.answer_permission(tab, 1, None);
    assert!(matches!(sent_answers(&fake)[..], [None, None]));

    other.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Block,
    );
    asked.answer_permission(tab, 1, Some(true));
    assert_eq!(sent_answer(&fake).keep(), PermissionState::Block);
    assert_eq!(camera(&mut asked), PermissionState::Block);

    other.save_permission_choice(ORIGIN.into(), PermissionKind::Camera, PermissionState::Ask);
    other
        .permission_store
        .block_by_default(PermissionKind::Camera);
    other
        .shared
        .publish_permissions(&other.permission_store, || true);
    asked.answer_permission(tab, 1, Some(true));
    assert_eq!(sent_answer(&fake).keep(), PermissionState::Ask);
    assert_eq!(camera(&mut asked), PermissionState::Ask);
}

#[test]

fn a_failed_space_creation_keeps_the_name_for_retry() {
    let mut state = AppState::new_in(&ProfileShared::detached(), None);
    let tx = &mut Tx::default();
    state.open_space_editor(None, tx);
    state.pick_space_profile(None);
    state.spaces_ui.editor.as_mut().unwrap().name.text = "Work".into();
    state.save_space_editor(tx);
    let editor = state.spaces_ui.editor.as_ref().unwrap();
    assert!(editor.error.is_some());
    assert_eq!(editor.name.text, "Work");
}

#[test]
fn a_profile_that_a_space_uses_is_not_deleted_and_the_space_is_named() {
    let mut state = AppState::new(None);
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    state
        .browser
        .create_space("Errands", None, None, other)
        .unwrap();
    let error = state.remove_profile(other).unwrap_err().to_string();
    assert!(error.contains("Errands"), "{error}");
}

#[test]
fn a_tab_of_another_profile_comes_back_in_its_own_profile_and_space() {
    use crate::tab::TabSection;
    use elaris_core::context::ProfileId;
    let other = crate::profiles::other_profile_id();
    let mut window = AppState::new(None);
    window.browser.add_profile(other, None);
    let space = window.browser.active_space();
    for profile in [ProfileId::DEFAULT, other] {
        window
            .browser
            .restore_tab_into("a.example", "", true, TabSection::Regular, space, profile)
            .unwrap();
    }
    let saved = window.session_snapshot();

    let mut restored = AppState::new(None);
    restored.browser.add_profile(other, None);
    restored.restore_session(&saved);
    let owners: Vec<_> = restored
        .browser
        .tabs()
        .iter()
        .map(|tab| (tab.space(), tab.profile()))
        .collect();
    assert_eq!(owners, [(space, ProfileId::DEFAULT), (space, other)]);
}

#[test]
fn a_profile_that_only_a_tab_uses_is_not_deleted_and_the_tab_is_named() {
    let mut state = AppState::new(None);
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let space = state.browser.active_space();
    state
        .browser
        .restore_tab_into(
            "https://mail.example/",
            "Inbox",
            true,
            crate::tab::TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    let error = state.remove_profile(other).unwrap_err().to_string();
    assert!(error.contains("Tabs: Inbox."), "{error}");
    assert!(!error.contains("Spaces"), "{error}");
}

#[test]
fn a_tab_in_another_window_keeps_its_profile_from_deletion() {
    let shared = ProfileShared::detached();
    let other = crate::profiles::other_profile_id();
    let mut elsewhere = AppState::new_in(&shared, None);
    elsewhere.browser.add_profile(other, None);
    let space = elsewhere.browser.active_space();
    elsewhere
        .browser
        .restore_tab_into(
            "https://mail.example/",
            "Inbox",
            true,
            crate::tab::TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    shared
        .sessions()
        .seed(elsewhere.window_id, elsewhere.session_snapshot());

    let mut window = AppState::new_in(&shared, None);
    let error = window.remove_profile(other).unwrap_err().to_string();
    assert!(error.contains("Tabs: Inbox."), "{error}");
}

#[test]
fn a_profile_stays_while_its_history_write_waits_for_launch_data() {
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.browser.add_profile(other, None);
    let work = profiles.services(other).unwrap();
    state.represented.insert(other, work.clone());
    work.shared()
        .persist_download_history(work.storage(), Vec::new);

    state.retire_unused_profiles();
    assert!(state.represented.contains_key(&other));

    work.shared().apply_startup_download_history(Vec::new());
    state.retire_unused_profiles();
    assert!(!state.represented.contains_key(&other));
}

#[test]
fn a_profile_may_retire_with_its_downloads_cleared_before_its_launch_data_is_applied() {
    use elaris_core::downloads::{Download, DownloadId};

    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let work = profiles.services(other).unwrap();
    let path = work.paths().download_history_file.clone();
    // The launch data is read before the file changes, so the file is what the clear has to empty.
    work.storage().flush_on_close().unwrap();
    let saved = Download::saved(
        DownloadId::next().unwrap(),
        String::new(),
        Ok("saved.bin".into()),
        false,
    );
    work.storage().save_download_history(vec![saved]).unwrap();
    work.storage().flush_on_close().unwrap();
    assert_ne!(std::fs::read(&path).unwrap(), b"[]");
    let mut state = AppState::new(None);
    state.browser.add_profile(other, None);
    state.represented.insert(other, work.clone());
    let answer = work.storage().clear_download_history(Default::default());

    state.retire_unused_profiles();
    assert!(!state.represented.contains_key(&other));
    answer.recv().unwrap().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"[]");
}

/// A clear another window asked for reaches the rows of a profile this window only represents, and
/// neither another profile's downloads nor private ones.
#[test]
fn a_download_clear_reaches_only_its_own_profiles_list_and_file() {
    use crate::storage::DownloadClear;
    use elaris_core::context::ProfileId;
    use elaris_core::downloads::{Download, DownloadId};

    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let services = host.services(work).unwrap();
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let mut storages = vec![
        (ProfileId::DEFAULT, state.storage.clone().unwrap(), paths),
        (work, services.storage().clone(), services.paths().clone()),
    ];
    for (profile, storage, _) in &storages {
        state
            .browser
            .add_saved_file(TabId::next(), *profile, Ok("saved.bin".into()));
        // Every launch file is read before this returns.
        storage.flush_on_close().unwrap();
    }
    state.browser.seed_download(Download::saved(
        DownloadId::next().unwrap(),
        String::new(),
        Ok("secret.bin".into()),
        true,
    ));
    assert!(state.apply_startup_data());
    for (profile, storage, _) in &storages {
        state.persist_download_history(*profile);
        storage.flush_on_close().unwrap();
    }
    let kept = |state: &AppState, profile, paths: &elaris_core::paths::Paths| {
        (
            state.browser.ordinary_downloads_of(profile).len(),
            elaris_core::download_history::load(&paths.download_history_file)
                .unwrap()
                .len(),
        )
    };

    while let Some((profile, storage, paths)) = storages.pop() {
        assert_eq!(kept(&state, profile, &paths), (1, 1));
        let answer = storage.clear_download_history(DownloadClear {
            downloads: state.browser.ordinary_downloads_of(profile),
            since: None,
        });
        answer.recv().unwrap().unwrap();
        assert!(state.poll_history_page(&mut Tx::default()));
        assert_eq!(kept(&state, profile, &paths), (0, 0));
        // The next save has nothing to bring back either.
        state.persist_download_history(profile);
        storage.flush_on_close().unwrap();
        assert_eq!(kept(&state, profile, &paths), (0, 0));
        for (other, _, paths) in &storages {
            assert_eq!(kept(&state, *other, paths), (1, 1));
        }
    }
    state.browser.private = true;
    assert_eq!(state.browser.downloads().len(), 1);
}

/// A window of Default, with a page of Work, which searches with Brave, in its own space.
fn with_a_work_page(host: &crate::profiles::Profiles) -> (AppState, crate::tab::TabId) {
    let work = host.create("Work").unwrap();
    let services = host.services(work).unwrap();
    services.shared().settings(elaris_core::settings::Settings {
        search_engine: elaris_core::address::SearchEngine::Brave,
        ..Default::default()
    });
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let space = state.browser.active_space();
    let tab = state
        .browser
        .restore_tab_into(
            "https://work.example/",
            "",
            false,
            crate::tab::TabSection::Regular,
            space,
            work,
        )
        .unwrap();
    state.activate(tab);
    (state, tab)
}

/// The answer to a page of a profile the window is not showing is saved in that profile, also once
/// the window has closed, and the profile on screen has none of it.
#[test]
fn a_prompt_answer_goes_to_its_pages_profile() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab) = with_a_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().permission_prompt = Some(camera_prompt().into());
    fake.commands.try_iter().for_each(drop);
    state.answer_permission(tab, 1, Some(false));
    let own = std::sync::Arc::clone(&state.shared);
    crate::app::unregister_window(state.window_id);
    drop(state);

    let answer = sent_answer(&fake);
    assert_eq!(answer.keep(), PermissionState::Block);
    let services = host.services(work).unwrap();
    let (kept, _) = services.shared().permissions_since(0).unwrap();
    assert_eq!(
        kept.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Block
    );
    services.storage().flush_on_close().unwrap();
    let saved = std::fs::read_to_string(&services.paths().config_file).unwrap();
    assert!(saved.contains(ORIGIN));
    assert!(own.permissions_since(0).is_none());
}

/// [`with_a_work_page`] with the page loaded and an engine to receive commands.
fn with_a_loaded_work_page(
    host: &crate::profiles::Profiles,
) -> (AppState, crate::tab::TabId, crate::engine::FakeEngine) {
    use crate::engine::TabUpdate;
    let (mut state, tab) = with_a_work_page(host);
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let page = state.browser.tab_mut(tab).unwrap();
    page.engine.pending_load = None;
    page.update(TabUpdate::NavigationCommitted(
        "https://work.example/".into(),
    ));
    page.update(TabUpdate::Loading(false));
    fake.commands.try_iter().for_each(drop);
    (state, tab, fake)
}

#[test]
fn shields_waits_only_for_the_new_profiles_views() {
    use crate::engine::{Command, ViewCommand};
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.represent_profile(work.raw()).unwrap();
    state.browser.defer_profile_views(work, true);
    state.browser.note_scale(1.0, 1.0);
    state.browser.note_dark(false);
    state.browser.set_viewport([100.0, 50.0]);
    let tab = state
        .browser
        .restore_tab_into(
            "https://work.example/",
            "",
            false,
            crate::tab::TabSection::Regular,
            state.browser.active_space(),
            work,
        )
        .unwrap();
    state.activate(tab);
    assert!(state.browser.tab_engine(tab).is_none());
    assert!(
        state
            .browser
            .profile_engine(state.window_profile())
            .is_some()
    );
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|cmd| matches!(cmd, Command::Open(id, ..) if id == tab))
    );
    let services = host.services(work).unwrap();
    let shared = services.shared();
    let mut settings = state.settings.clone();
    settings.content_blocking.enabled = false;
    shared.publish_settings(&settings);
    crate::app::shields::configure(&services);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !shared.shields.ready() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    state.bind_profile(services.clone());
    assert!(!shared.shields.poll(&mut state.shields, &mut Vec::new()));
    // Reading preferences finishes a save just as this profile is about to open.
    let (saved, reply) = std::sync::mpsc::channel();
    let applied = shared.await_filter_write(String::new(), "||saved.example^".into(), reply);
    saved.send(Ok(())).unwrap();
    fake.commands.try_iter().for_each(drop);
    while state.browser.tab_engine(tab).is_none() {
        assert!(std::time::Instant::now() < deadline);
        state.poll_shields(&mut elaris_ui::Tx::default());
        std::thread::yield_now();
    }
    assert_eq!(applied.try_recv().unwrap(), Ok(true));
    let mut commands = fake.commands.try_iter();
    assert!(commands.by_ref().take_while(|cmd| !matches!(cmd, Command::Open(id, ..) if *id == tab))
        .any(|cmd| matches!(cmd, Command::InSession(_, crate::engine::SessionCommand::Shields(policy))
            if policy.filters().unwrap().to_str().unwrap().contains("||saved.example^"))));
    assert!(commands.any(|cmd| matches!(cmd, Command::Open(id, ..) if id == tab)));
    assert!(
        commands.any(|cmd| matches!(cmd, Command::View(id, ViewCommand::Load(_) | ViewCommand::Restore(_)) if id == tab))
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn shields_failed_startup_waits_for_disable_before_opening() {
    check_shields_recovery(false);
}

#[test]
fn shields_failed_deferred_profile_waits_for_repaired_rules_before_opening() {
    check_shields_recovery(true);
}

fn check_shields_recovery(deferred: bool) {
    use crate::engine::{Command, Engine, SessionCommand, ViewCommand};
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some("https://home.example/"));
    let profile = if deferred {
        host.create("Work").unwrap()
    } else {
        ProfileId::DEFAULT
    };
    let services = host.services(profile).unwrap();
    let shared = services.shared();
    let mut settings = shared.settings(Default::default()).0;
    settings.content_blocking.lists.clear();
    settings.content_blocking.custom_filters = "||blocked.example^".into();
    shared.publish_settings(&settings);
    let path = services.paths().application_dir.join("Shields");
    std::fs::write(&path, "not a directory").unwrap();
    let wait = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !shared.shields.ready() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    };
    crate::app::shields::configure(&services);
    wait();
    assert!(shared.shields.failure().is_some());
    let (engine, fake) = Engine::fake();
    state.browser.note_scale(1.0, 1.0);
    state.browser.note_dark(false);
    state.browser.set_viewport([100.0, 50.0]);
    let add_page = |state: &mut AppState| {
        state
            .browser
            .restore_tab_into(
                "https://work.example/",
                "",
                false,
                crate::tab::TabSection::Regular,
                state.browser.active_space(),
                profile,
            )
            .unwrap()
    };
    let tab = if deferred {
        state.browser.connect(engine);
        state.represent_profile(profile.raw()).unwrap();
        let tab = add_page(&mut state);
        state.activate(tab);
        tab
    } else {
        crate::app::lifecycle::connect_engine(&mut state, engine);
        state.browser.active_tab().unwrap().id()
    };
    let closed = add_page(&mut state);
    state.browser.close_tab(closed);
    let target = "https://latest.example/";
    state.browser.navigate(tab, target).unwrap();
    for _ in 0..2 {
        state.poll_shields(&mut Tx::default());
        state.browser.poll_noticed();
        assert!(
            !fake
                .commands
                .try_iter()
                .any(|cmd| matches!(cmd, Command::Open(id, ..) if id == tab || id == closed)),
            "opened before policy recovery"
        );
    }
    state.poll_extension_windows(false, &mut Tx::default());
    assert_eq!(
        fake.commands.try_iter().last(),
        Some(Command::ExtensionWindowsReady),
        "a failed filter load must not block startup"
    );
    if deferred {
        std::fs::remove_file(path).unwrap();
        crate::app::shields::configure(&services);
    } else {
        state.set_content_blocking(false);
    }
    wait();
    for _ in 0..2 {
        state.poll_shields(&mut Tx::default());
        state.browser.poll_noticed();
    }
    let mut ready = false;
    let mut opened = Vec::new();
    let mut loaded = Vec::new();
    for command in fake.commands.try_iter() {
        match command {
            Command::InSession(scope, SessionCommand::Shields(policy))
                if deferred && scope.key.profile() == profile =>
            {
                ready = policy.enabled
                    && policy
                        .filters()
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .contains("||blocked.example^");
            }
            Command::Shields(key, policy) if !deferred && key.profile() == profile => {
                ready = !policy.enabled && policy.filters().is_ok();
            }
            Command::Open(id, ..) => {
                assert!(ready);
                opened.push(id);
            }
            Command::View(id, ViewCommand::Load(url) | ViewCommand::Restore(url)) => {
                loaded.push((id, url))
            }
            _ => {}
        }
    }
    assert_eq!(opened, [tab]);
    assert_eq!(loaded, [(tab, target.to_owned())]);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn shields_cannot_be_enabled_when_the_profile_failed_to_load_its_filters() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let services = host.services(host.create("Work").unwrap()).unwrap();
    let mut state = profile_window(services.clone());
    let mut stale = profile_window(services.clone());
    state.set_content_blocking(false);
    let path = services.paths().application_dir.join("Shields");
    std::fs::write(&path, "not a directory").unwrap();
    state
        .shared
        .shields
        .configure(services.lease(), &state.settings.content_blocking, false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !state.shared.shields.ready() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine.owned_by(state.engine_owner()));
    state.set_content_blocking(true);
    assert!(!state.settings.content_blocking.enabled);
    assert!(state.configuration_issue.is_some());
    assert!(!fake.commands.try_iter().any(|command| matches!(command,
        crate::engine::Command::InSession(_, crate::engine::SessionCommand::Shields(policy)) if policy.enabled
    )));
    // The other window receives a reload before it sees the disable.
    assert!(stale.settings.content_blocking.enabled);
    stale.reload_configuration();
    services.storage().flush_on_close().unwrap();
    let (load, writes) = services
        .storage()
        .take_config_updates()
        .reloads
        .into_iter()
        .next()
        .unwrap();
    let mut load = load.unwrap();
    load.settings.content_blocking.enabled = true;
    stale.apply_config_load(load, writes, &mut Tx::default());
    assert!(!stale.settings.content_blocking.enabled);
    assert!(stale.configuration_issue.is_some());
    assert_eq!(
        services
            .shared()
            .read_settings(|settings| settings.content_blocking.enabled),
        Some(false)
    );
    crate::app::unregister_window(stale.window_id);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn shields_choices_go_to_the_pages_profile() {
    use crate::engine::{Command, SessionCommand};
    use crate::shields::Action;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab, fake) = with_a_loaded_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    let services = host.services(work).unwrap();
    let mut tx = elaris_ui::Tx::default();
    let sent = || {
        let mut exceptions = Vec::new();
        for command in fake.commands.try_iter() {
            match command {
                Command::Shields(..) => panic!("the window's own profile was sent a policy"),
                Command::InSession(scope, SessionCommand::Shields(policy)) => {
                    assert_eq!(scope.key.profile(), work);
                    exceptions.push(policy.exceptions);
                }
                _ => {}
            }
        }
        exceptions
    };
    let excepted = vec!["work.example".to_owned()];

    state.apply_shields(Action::TogglePause, &mut tx);
    assert!(services.shared().shields.paused(false, "work.example"));
    assert!(!state.shared.shields.paused(false, "work.example"));
    assert!(state.site_shields().unwrap().paused);
    assert_eq!(sent(), std::slice::from_ref(&excepted));

    state.apply_shields(Action::ToggleSite, &mut tx);
    assert!(!services.shared().shields.paused(false, "work.example"));
    assert!(state.site_shields().unwrap().excluded);
    assert_eq!(sent(), [excepted]);
    assert!(state.settings.content_blocking.disabled_sites.is_empty());
    services.storage().flush_on_close().unwrap();
    let saved = std::fs::read_to_string(&services.paths().config_file).unwrap();
    assert!(saved.contains("work.example"));
    crate::app::unregister_window(state.window_id);
}

/// Picks an element of a Work page and saves its filter while the Work storage is stalled.
fn with_a_stalled_filter_save(
    host: &crate::profiles::Profiles,
) -> (
    AppState,
    crate::tab::TabId,
    std::sync::Arc<crate::profiles::ProfileServices>,
    std::sync::mpsc::Sender<()>,
) {
    use crate::engine::{Command, ViewCommand};
    let (mut state, tab, fake) = with_a_loaded_work_page(host);
    let work = state.browser.tab(tab).unwrap().profile();
    let services = host.services(work).unwrap();
    crate::app::shields::configure(&services);
    let resume = services.storage().stall();
    let mut tx = elaris_ui::Tx::default();
    state.start_shields_picker(&mut tx);
    state.pick_shields_element(tab, [20., 30.]);
    let request = fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::View(_, ViewCommand::PickElement { request_id, .. }) => Some(request_id),
            _ => None,
        })
        .unwrap();
    let mut polled = crate::browser::Polled::default();
    let path = r#"{"path":[{"nth":1,"tag":"img","id":"ad"},{"nth":1,"tag":"body"},{"nth":1,"tag":"html"}]}"#;
    polled.picked_elements.push((tab, request, path.into()));
    assert!(state.poll_shields_picker(&polled, &mut tx));
    let filters = state.custom_content_blocker_filters.text.clone();
    state.commit_custom_content_blocker_rules(filters, &mut tx);
    assert!(state.filter_save.is_some());
    (state, tab, services, resume)
}

/// Waits until the other windows of the profile have the filter of [`with_a_stalled_filter_save`].
#[track_caller]
fn assert_profile_gets_the_filter(
    services: &crate::profiles::ProfileServices,
    resume: std::sync::mpsc::Sender<()>,
) {
    let shared = services.shared();
    let config = || {
        shared
            .settings(elaris_core::settings::Settings::default())
            .0
            .content_blocking
    };
    assert_eq!(config().custom_filters, "", "storage has not saved it yet");
    drop(resume);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while config().custom_filters != "work.example###ad" {
        assert!(
            std::time::Instant::now() < deadline,
            "the profile never got the filter"
        );
        std::thread::yield_now();
    }
    let config = config();
    while !shared
        .shields
        .policy(&config, false)
        .filters()
        .is_ok_and(|rules| rules.to_str().unwrap().contains("work.example###ad"))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the other windows never got the filter"
        );
        std::thread::yield_now();
    }
}

#[test]
fn a_window_closed_while_saving_an_element_filter_still_gives_it_to_the_profile() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, _, services, resume) = with_a_stalled_filter_save(&host);

    crate::app::window_closed(&mut state, &mut elaris_ui::Tx::default());

    assert_profile_gets_the_filter(&services, resume);
}

#[test]
fn a_profile_retired_while_saving_an_element_filter_still_gets_it() {
    for close_window in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
        let (mut state, tab, services, resume) = with_a_stalled_filter_save(&host);
        let mut tx = elaris_ui::Tx::default();
        state.browser.close_tab(tab);
        state.persist_session_if_changed();
        assert!(!state.represented.contains_key(&services.id()));

        if close_window {
            crate::app::window_closed(&mut state, &mut tx);
            assert_profile_gets_the_filter(&services, resume);
            continue;
        }
        drop(resume);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.filter_save.is_some() {
            assert!(std::time::Instant::now() < deadline, "the save never ended");
            state.poll_content_blocker_results(&crate::browser::Polled::default(), &mut tx);
        }
        let filters = |shared: &crate::profiles::ProfileShared| {
            shared.read_settings(|own| own.content_blocking.custom_filters.clone())
        };
        assert_eq!(
            filters(services.shared()).as_deref(),
            Some("work.example###ad")
        );
        assert_eq!(state.settings.content_blocking.custom_filters, "");
        let notice = &state.toasts.shown.last().unwrap().toast;
        assert_eq!(notice.message, "Element hidden");
        assert!(notice.action.is_none());
        assert!(state.filter_undo.is_none());
    }
}

#[test]
fn picking_and_restoring_elements_edits_only_the_pages_profile_in_place() {
    use crate::engine::{Command, ViewCommand};
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab, fake) = with_a_loaded_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    let services = host.services(work).unwrap();
    let mut settings = elaris_core::settings::Settings::default();
    settings.content_blocking.custom_filters = "! work".into();
    let publish = |settings: &elaris_core::settings::Settings| {
        services
            .storage()
            .save_setting(
                elaris_core::settings::SettingsChange::ContentBlockingCustomFilters(
                    settings.content_blocking.custom_filters.clone(),
                ),
            )
            .unwrap();
        services.shared().publish_settings(settings);
    };
    publish(&settings);
    state.settings.content_blocking.custom_filters = "! home".into();
    let home = state.browser.active_space();
    let mut tx = elaris_ui::Tx::default();
    state.start_shields_picker(&mut tx);
    state.pick_shields_element(tab, [20., 30.]);
    let request = fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::View(_, ViewCommand::PickElement { request_id, .. }) => Some(request_id),
            _ => None,
        })
        .unwrap();
    let mut polled = crate::browser::Polled::default();
    let path = r#"{"path":[{"nth":1,"tag":"img","id":"ad"},{"nth":1,"tag":"body"},{"nth":1,"tag":"html"}]}"#;
    polled.picked_elements.push((tab, request, path.into()));
    assert!(state.poll_shields_picker(&polled, &mut tx));

    assert_eq!(state.browser.active_space(), home);
    assert_ne!(state.window_profile(), work);
    assert_eq!(
        state.custom_content_blocker_filters.text,
        "! work\nwork.example###ad"
    );
    let confirm = |state: &mut AppState, tx: &mut elaris_ui::Tx| {
        state.save_custom_content_blocker_rules(tx);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.element_review().is_some() || state.filter_save.is_some() {
            state.poll_content_blocker_results(&crate::browser::Polled::default(), tx);
            for command in fake.commands.try_iter() {
                if let Command::View(id, ViewCommand::RecheckElement { request_id, depth }) =
                    command
                {
                    assert_eq!((id, depth), (tab, 0));
                    let mut reply = crate::browser::Polled::default();
                    reply.picked_elements.push((id, request_id, path.into()));
                    state.poll_shields_picker(&reply, tx);
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "filter validation timed out"
            );
            std::thread::yield_now();
        }
        assert_eq!(state.settings.content_blocking.custom_filters, "! home");
    };
    confirm(&mut state, &mut tx);
    assert!(state.dismiss_element_picker(&mut tx));
    assert!(state.site_shields().unwrap().hidden);
    state.apply_shields(crate::shields::Action::Restore, &mut tx);
    assert_eq!(state.custom_content_blocker_filters.text, "! work\n");
    assert!(!state.poll_shields_picker(&polled, &mut tx));

    // A second window changed Work's rules while the removal was being reviewed.
    settings.content_blocking.custom_filters = "! edited\nwork.example###ad".into();
    publish(&settings);
    assert!(state.poll_shields_picker(&polled, &mut tx));
    assert!(state.element_review().is_none());
    assert!(state.content_blocking_dialog.is_none());
    state.apply_shields(crate::shields::Action::Restore, &mut tx);
    assert_eq!(state.custom_content_blocker_filters.text, "! edited\n");
    confirm(&mut state, &mut tx);
    assert!(!state.site_shields().unwrap().hidden);
    assert_eq!(
        state.site_preferences().0.content_blocking.custom_filters,
        "! edited\n"
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_rules_draft_and_a_pick_do_not_follow_the_window_to_another_profile() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab, _fake) = with_a_loaded_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    state.start_shields_picker(&mut elaris_ui::Tx::default());
    assert!(state.shields_picker.is_some());
    state.open_custom_content_blocker_rules();

    state.browser.focus_space(office);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    assert!(state.shields_picker.is_none());
    assert!(state.content_blocking_dialog.is_none());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_link_opens_in_a_window_of_its_pages_profile() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab) = with_a_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    let own = state.browser.open_tab("https://home.example/").unwrap();
    for (source, profile) in [(tab, work), (own, state.window_profile())] {
        for private in [false, true] {
            let window = state
                .link_window(source, "https://link.example/", private)
                .unwrap();
            assert_eq!(window.window_profile(), profile);
            assert_eq!(window.browser.private, private);
            assert_eq!(active_url(&window), "https://link.example/");
            assert_eq!(window.browser.active_tab().unwrap().profile(), profile);
            crate::app::unregister_window(window.window_id);
        }
    }
    crate::app::unregister_window(state.window_id);
}

#[test]
fn selected_text_is_searched_with_its_pages_profile() {
    use elaris_core::address::SearchEngine;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let (mut state, tab) = with_a_work_page(&host);
    let work = state.browser.tab(tab).unwrap().profile();
    assert_ne!(state.settings.search_engine, SearchEngine::Brave);
    assert_eq!(state.page_search_label(tab), SearchEngine::Brave.label(&[]));

    let found = state.search_from_page(tab, "cats").unwrap();
    let found = state.browser.tab(found).unwrap();
    assert_eq!(found.profile(), work);
    assert!(found.url.contains("brave"), "{}", found.url);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn every_profile_a_window_browses_with_wakes_it() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let [early, late] = ["Work", "Side"].map(|name| host.create(name).unwrap());
    let mut state = AppState::new(None);
    state.represent_profile(early.raw()).unwrap();
    let notifies = |state: &AppState, profile| state.represented[&profile].storage().notifies();
    assert!(!notifies(&state, early));

    state.workers_started = true;
    state.wake_on_storage_results();
    assert!(notifies(&state, early));
    state.represent_profile(late.raw()).unwrap();
    assert!(notifies(&state, late));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn an_unfinished_quit_cleanup_is_noticed_from_a_space_of_another_profile() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    std::fs::write(
        paths.application_dir.join("quit-cleanup-pending"),
        "pending",
    )
    .unwrap();
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    state.browser.focus_space(office);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    assert!(state.previous_quit_cleanup_incomplete());
    crate::app::unregister_window(state.window_id);
}

#[test]
fn shields_rejected_during_restart_keeps_views_pending_until_retry() {
    use crate::engine::{Command, Engine};

    let mut state = AppState::new(Some("https://home.example/"));
    let profile = state.window_profile();
    let (engine, fake) = Engine::fake();
    state.browser.note_scale(1.0, 1.0);
    state.browser.note_dark(false);
    state.browser.set_viewport([100.0, 50.0]);
    state
        .browser
        .connect_with_pending_profiles(engine.clone(), &[profile]);

    let mut tx = Tx::default();
    state.poll_extension_windows(false, &mut tx);
    // The engine restarted after this frame checked for restarts, before the policy arrived.
    engine.fake_restart();
    state.poll_shields(&mut tx);
    assert!(!state.browser.can_open_views(profile));
    let startup = || {
        fake.commands.try_iter().filter(|cmd| {
            matches!(
                cmd,
                Command::Shields(..) | Command::Open(..) | Command::ExtensionWindowsReady
            )
        })
    };
    assert_eq!(startup().next(), None);

    assert!(state.browser.notice_restart());
    state.poll_extension_windows(true, &mut tx);
    state.poll_shields(&mut tx);
    state.poll_extension_windows(false, &mut tx);
    assert!(state.browser.can_open_views(profile));
    let mut commands = startup();
    assert!(matches!(commands.next(), Some(Command::Shields(..))));
    assert!(matches!(commands.next(), Some(Command::Open(..))));
    assert_eq!(commands.next(), Some(Command::ExtensionWindowsReady));
    assert_eq!(commands.next(), None);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_restarted_engine_waits_for_shields_writes_discovered_during_replay() {
    use crate::engine::{Command, Engine};
    use crate::shields::Job;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let services = host.services(ProfileId::DEFAULT).unwrap();
    let shared = services.shared();
    let mut state =
        AppState::launch(services.clone(), Some("https://home.example/")).swap_remove(0);
    state.settings.content_blocking.lists.clear();
    shared.publish_settings(&state.settings);
    shared
        .shields
        .configure(services.lease(), &state.settings.content_blocking, false);
    let (done, ready) = mpsc::sync_channel(0);
    assert!(shared.shields.submit(Job::Barrier(done)));
    ready.recv_timeout(Duration::from_secs(10)).unwrap();
    let (engine, fake) = Engine::fake();
    state.browser.note_scale(1.0, 1.0);
    state.browser.note_dark(false);
    state.browser.set_viewport([100.0, 50.0]);
    state.browser.connect(engine.clone());
    let tab = state.browser.active_tab().unwrap().id();
    let mut tx = Tx::default();
    state.poll_extension_windows(false, &mut tx);
    assert_eq!(
        fake.commands.try_iter().last(),
        Some(Command::ExtensionWindowsReady)
    );

    // Hold compilation until the restarted engine has tried to reopen its views.
    let (wait, release) = mpsc::sync_channel(0);
    assert!(shared.shields.submit(Job::Barrier(wait)));
    let (saved, reply) = mpsc::channel();
    let applied = shared.await_filter_write(String::new(), "||saved.example^".into(), reply);
    saved.send(Ok(())).unwrap();
    engine.fake_restart();
    assert!(state.browser.notice_restart());
    state.set_up_restarted_engine();
    let polled = state.browser.poll_noticed();
    assert!(polled.engine_restarted);
    state.poll_extension_windows(true, &mut tx);
    state.poll_content_blocker_results(&polled, &mut tx);
    state.sync_shared_settings();
    assert_eq!(applied.try_recv().unwrap(), Ok(true));
    let pending: Vec<_> = fake.commands.try_iter().collect();
    assert!(
        pending
            .iter()
            .any(|cmd| matches!(cmd, Command::ReportWindow(r) if r.tabs == [0]))
    );
    assert!(
        !pending
            .iter()
            .any(|cmd| matches!(cmd, Command::Open(..) | Command::ExtensionWindowsReady))
    );

    release.recv_timeout(Duration::from_secs(10)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !shared.shields.ready() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    state.poll_extension_windows(false, &mut tx);
    state.poll_content_blocker_results(&Default::default(), &mut tx);
    state.poll_extension_windows(false, &mut tx);
    let commands: Vec<_> = fake.commands.try_iter().collect();
    let saved = commands.iter().position(|cmd| matches!(cmd, Command::Shields(_, policy)
        if policy.enabled && policy.filters().unwrap().to_str().unwrap().contains("||saved.example^")))
        .expect("the saved filters reach the engine");
    let first_open = commands
        .iter()
        .position(|cmd| matches!(cmd, Command::Open(id, ..) if *id == tab))
        .expect("the page reopens");
    let report = commands
        .iter()
        .position(|cmd| matches!(cmd, Command::ReportWindow(r) if r.tabs == [tab.raw()]))
        .expect("the report names the reopened page");
    let finish = commands
        .iter()
        .position(|cmd| *cmd == Command::ExtensionWindowsReady)
        .expect("startup finishes");
    assert!(
        saved < first_open && first_open < report && report < finish,
        "{commands:?}"
    );
    crate::app::unregister_window(state.window_id);
}

#[cfg(feature = "ladybird-bridge")]
#[test]
fn a_restarted_engine_takes_every_profiles_settings_before_its_pages_open() {
    use crate::engine::{Command, SessionCommand};
    use elaris_core::settings::{DownloadDirectory, Settings};
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let folder = root.path().join("work-downloads");
    let services = host.services(work).unwrap();
    services.shared().settings(Settings {
        download_directory: DownloadDirectory::Custom(folder.clone()),
        ..Default::default()
    });
    let mut state = AppState::new(None);
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine.clone());
    let sends_folder = |commands: &[Command]| {
        commands.iter().position(|command| {
            matches!(
                command,
                Command::InSession(scope, SessionCommand::Directory(Some(path)))
                    if scope.key.profile() == work && *path == folder
            )
        })
    };
    state.represent_profile(work.raw()).unwrap();
    let registered: Vec<_> = fake.commands.try_iter().collect();
    assert!(sends_folder(&registered).is_some());
    // A space keeps Work in this window.
    state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();

    state.browser.note_scale(1.0, 1.0);
    state.browser.note_dark(false);
    state.browser.set_viewport([100.0, 50.0]);
    let tab = state.browser.open_tab("https://home.example/").unwrap();
    state.activate(tab);
    crate::app::poll(&mut state, 0.0, &mut Tx::default());
    fake.commands.try_iter().for_each(drop);

    engine.fake_restart();
    crate::app::poll(&mut state, 0.0, &mut Tx::default());
    let commands: Vec<_> = fake.commands.try_iter().collect();
    let opened = commands
        .iter()
        .position(|command| matches!(command, Command::Open(..)))
        .expect("the page on screen opens again");
    let own = commands
        .iter()
        .position(|command| matches!(command, Command::SetPermissions(_)))
        .expect("the window's profile gets its permissions back");
    assert!(own < opened);
    assert!(sends_folder(&commands).unwrap() < opened);
    crate::app::unregister_window(state.window_id);
}

/// The error names the folder, which windows showing another profile must not learn.
#[test]
fn a_download_folder_error_shows_only_while_its_profile_is_on_screen() {
    use elaris_core::context::{ContainerId, ContextKey, ProfileId};
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.represent_profile(work.raw()).unwrap();
    for (profile, shown) in [(work, None), (ProfileId::DEFAULT, Some("read-only"))] {
        fake.updates
            .send(crate::engine::Update::DownloadDirectoryFailed(
                "read-only".into(),
                ContextKey::Persistent(profile, ContainerId::DEFAULT),
            ))
            .unwrap();
        crate::app::poll(&mut state, 0.0, &mut Tx::default());
        assert_eq!(state.configuration_issue.as_deref(), shown);
    }
    let services = host.services(work).unwrap();
    state.bind_profile(services);
    assert_eq!(state.window_profile(), work);
    assert_eq!(state.configuration_issue, None);
    crate::app::unregister_window(state.window_id);
}

#[cfg(feature = "ladybird-bridge")]
#[test]
fn a_private_window_gives_the_engine_its_profiles_folder_and_blocked_permissions() {
    use crate::engine::{Command, SessionCommand};
    use elaris_core::settings::{DownloadDirectory, Settings};
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let folder = root.path().join("work-downloads");
    let services = host.services(work).unwrap();
    services.shared().settings(Settings {
        download_directory: DownloadDirectory::Custom(folder.clone()),
        ..Default::default()
    });
    let mut state = AppState::new_window_for_profile(work).unwrap();
    state.discard_startup_tab();
    state.make_private();
    state.settings.download_directory = DownloadDirectory::Custom(folder.clone());
    state.settings.ask_download_location = true;
    let (engine, fake) = crate::engine::Engine::fake();
    let engine = engine
        .owned_by(state.engine_owner())
        .leased_by(Some(services.lease()));
    let folders = || -> Vec<_> {
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                Command::InSession(scope, SessionCommand::Directory(path)) => {
                    Some((scope.key.profile(), path))
                }
                Command::SetDownloadDirectory(_) => panic!("the default profile's folder changed"),
                _ => None,
            })
            .collect()
    };

    state
        .permission_store
        .block_by_default(PermissionKind::Camera);
    let blocked = || -> Vec<_> {
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                Command::InSession(scope, SessionCommand::PermissionDefault(kind, true)) => {
                    Some((scope.key.profile(), kind))
                }
                Command::SetPermissionDefault(..) => {
                    panic!("only the profile's own defaults are given")
                }
                _ => None,
            })
            .collect()
    };
    state.send_all_preferences(&engine);
    assert_eq!(blocked(), [(work, PermissionKind::Camera)]);
    // So do the sites the profile blocks, in its list and one at a time.
    state
        .permission_store
        .set(ORIGIN, PermissionKind::Microphone, PermissionState::Block);
    state.send_all_preferences(&engine);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::InSession(scope, SessionCommand::Permissions(store))
            if scope.key.profile() == work
                && store.state(ORIGIN, PermissionKind::Microphone) == PermissionState::Block
    )));
    state.send_all_preferences(&engine);
    assert_eq!(folders(), [(work, Some(folder))]);
    state.send_all_preferences(&engine);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::InSession(scope, SessionCommand::DownloadPrompt(true))
            if scope.key.profile() == work
    )));
    state.browser.connect(engine);
    folders();
    // A change made while private pages are open reaches them as well.
    state.browser.set_download_directory(None);
    assert_eq!(folders(), [(work, None)]);
    state.reset_origin_permissions(ORIGIN.into());
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::InSession(
            scope,
            SessionCommand::Permission(_, PermissionKind::Microphone, PermissionState::Ask),
        ) if scope.key.profile() == work
    )));
    crate::app::unregister_window(state.window_id);
}

#[cfg(feature = "ladybird-bridge")]
#[test]
fn a_window_replays_what_another_window_revoked_before_the_engine_restarted() {
    use crate::engine::{Command, Engine};
    let profile = ProfileShared::detached();
    let mut first = AppState::new_in(&profile, None);
    let mut second = AppState::new_in(&profile, None);
    first.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    assert!(second.sync_shared_permissions());
    let (engine, fake) = Engine::fake();
    second.browser.connect(engine);
    fake.commands.try_iter().for_each(drop);
    first.save_permission_choice(
        ORIGIN.into(),
        PermissionKind::Camera,
        PermissionState::Block,
    );
    first.set_keep_spare_renderer(true);
    first.set_ask_download_location(true);

    second.set_up_restarted_engine();

    let commands: Vec<_> = fake.commands.try_iter().collect();
    let replayed = commands
        .iter()
        .find_map(|command| match command {
            Command::SetPermissions(permissions) => Some(permissions),
            _ => None,
        })
        .expect("the window hands over its permissions");
    assert_eq!(
        replayed.state(ORIGIN, PermissionKind::Camera),
        PermissionState::Block
    );
    assert!(commands.contains(&Command::SetSpareRenderer(true)));
    assert!(commands.contains(&Command::SetDownloadPrompt(true)));
    // The window still takes the changes up itself, so its own controls redraw.
    assert!(second.sync_shared_permissions());
    assert!(second.sync_shared_settings());
    crate::app::unregister_window(first.window_id);
    crate::app::unregister_window(second.window_id);
}

#[cfg(feature = "ladybird-bridge")]
#[test]
fn only_profiles_with_restored_pages_get_their_session_cookies_back() {
    use crate::engine::{Command, Engine, SessionCommand};
    use crate::tab::TabSection;
    use elaris_core::context::ProfileId;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let play = host.create("Play").unwrap();
    let saved_with = |owner: ProfileId, url: &str| {
        let mut window = AppState::new(None);
        window.represent_profile(owner.raw()).unwrap();
        let space = window.browser.active_space();
        window
            .browser
            .restore_tab_into(url, "", true, TabSection::Regular, space, owner)
            .unwrap();
        let saved = window.session_snapshot();
        crate::app::unregister_window(window.window_id);
        saved
    };
    let cases = [
        (ProfileId::DEFAULT, "https://home.example/", true, vec![]),
        (work, "https://work.example/", false, vec![work]),
        (work, "elaris://downloads", false, vec![]),
    ];
    for (owner, url, default, others) in cases {
        let mut state = AppState::new(None);
        state.restore_session(&saved_with(owner, url));
        // Spaces added later never opened their profile's session.
        for profile in [work, play] {
            state.represent_profile(profile.raw()).unwrap();
            state
                .browser
                .create_space("Added", None, None, profile)
                .unwrap();
        }
        assert_eq!(state.restores_default_cookies(), default, "{url}");
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        fake.commands.try_iter().for_each(drop);
        state.set_up_restarted_engine();
        let asked: Vec<_> = fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::InSession(scope, SessionCommand::RestoreSessionCookies) => {
                    Some(scope.key.profile())
                }
                _ => None,
            })
            .collect();
        assert_eq!(asked, others, "{url}");
        crate::app::unregister_window(state.window_id);
    }

    // The engine starts with the first window, before the others reopen.
    let mut first = AppState::new(None);
    first.restored_windows = vec![saved_with(ProfileId::DEFAULT, "https://home.example/")];
    first.settings.startup = elaris_core::settings::StartupMode::RestoreSession;
    assert!(first.restores_default_cookies());
    first.settings.startup = elaris_core::settings::StartupMode::BlankWindow;
    assert!(!first.restores_default_cookies());

    // A pinned tab counts as the page it opens on, which its profile's setting picks.
    first.settings.startup = elaris_core::settings::StartupMode::RestoreSession;
    for (last, pinned, home, expected) in [
        ("elaris://downloads", "https://home.example/", true, true),
        ("elaris://downloads", "https://home.example/", false, false),
        ("https://home.example/", "elaris://downloads", true, false),
        ("https://home.example/", "elaris://downloads", false, true),
    ] {
        first.restored_windows = vec![session_with_pin(pinned, last, &[])];
        first.settings.pinned_restore_home = home;
        assert_eq!(first.restores_default_cookies(), expected, "{last} {home}");
    }
    crate::app::unregister_window(first.window_id);
}

#[test]
fn a_tab_left_out_of_the_save_after_a_clear_still_names_itself_on_deletion() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.browser.add_profile(work, None);
    let space = state.browser.active_space();
    state
        .browser
        .restore_tab_into(
            "https://mail.example/",
            "Inbox",
            true,
            crate::tab::TabSection::Regular,
            space,
            work,
        )
        .unwrap();
    state.clear_saved_history(work).unwrap();
    assert!(state.session_snapshot().tabs.is_empty());
    let error = state.remove_profile(work).unwrap_err().to_string();
    assert!(error.contains("Tabs: Inbox."), "{error}");
}

#[test]
fn separating_favourites_reaches_every_window() {
    let profile = ProfileShared::detached();
    let mut first = AppState::new_in(&profile, None);
    let mut second = AppState::new_in(&profile, None);
    assert!(!second.sync_separate_favourites());
    for separate in [true, false] {
        first.set_separate_favourites(separate);
        assert_eq!(first.browser.separate_favourites(), separate);
        second.sync_shared_settings();
        assert!(second.sync_separate_favourites());
        assert_eq!(second.browser.separate_favourites(), separate);
    }
    first.set_separate_favourites(true);
    let third = AppState::new_in(&profile, None);
    assert!(third.browser.separate_favourites());
}

#[test]
fn acting_as_the_page_owner_keeps_the_windows_settings_and_revisions() {
    use crate::tab::TabSection;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let services = host.services(work).unwrap();
    let mut theirs = services.shared().settings(Default::default()).0;
    theirs.confirm_quit = !state.settings.confirm_quit;
    theirs.page_zoom = 150;
    services.shared().publish_settings(&theirs);
    let space = state.browser.active_space();
    let mut open = |profile| {
        state
            .browser
            .restore_tab_into(
                "https://example.com/",
                "",
                true,
                TabSection::Regular,
                space,
                profile,
            )
            .unwrap()
    };
    let mine = open(elaris_core::context::ProfileId::DEFAULT);
    let foreign = open(work);
    state.activate(foreign);
    state.sync_shared_settings();
    state.sync_shared_permissions();
    let zoom = |state: &AppState| state.browser.page_zoom(state.browser.tab(mine).unwrap());
    let window = (
        state.settings.clone(),
        zoom(&state),
        state.shared_settings_revision,
        state.shared_permissions_revision,
    );

    state
        .as_page_owner(|state| {
            assert_eq!(state.settings, theirs);
            assert!(!state.sync_shared_settings(), "already current");
            theirs.page_zoom = 200;
            services.shared().publish_settings(&theirs);
            assert!(state.sync_shared_settings());
            assert_eq!(state.settings, theirs);
            state.set_site_permission(PermissionKind::Camera, PermissionState::Allow);
        })
        .unwrap();
    assert_eq!(
        (
            state.settings.clone(),
            zoom(&state),
            state.shared_settings_revision,
            state.shared_permissions_revision,
        ),
        window
    );
    assert!(!state.sync_shared_settings());
    assert!(!state.sync_shared_permissions());

    // A change to the window's own settings made meanwhile still reaches it afterwards.
    let mut own = state.settings.clone();
    own.confirm_quit = !own.confirm_quit;
    let shared = std::sync::Arc::clone(&state.shared);
    state
        .as_page_owner(|state| {
            shared.publish_settings(&own);
            state.sync_shared_settings();
        })
        .unwrap();
    assert!(state.sync_shared_settings());
    assert_eq!(state.settings, own);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn closing_a_profiles_last_private_window_forgets_only_its_own_private_downloads() {
    use elaris_core::downloads::{Download, DownloadId, Request};
    let _registry = super::session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    // Windows are counted for the whole process, so these numbers are ones no other test uses.
    let [.., home, work] =
        std::array::from_fn::<_, 8, _>(|n| host.create(&format!("Profile {n}")).unwrap());
    let (engine, _fake) = crate::engine::Engine::fake();
    let private = |profile| {
        let mut window = AppState::new_window_for_profile(profile).unwrap();
        window.discard_startup_tab();
        window.make_private();
        let owner = window.engine_owner();
        // Test windows keep a list of their own unless asked to list their profile's.
        let downloads = window.shared.downloads();
        window.browser.share_downloads(owner.profile, downloads);
        window.browser.connect(engine.owned_by(owner));
        window
    };
    let mut personal = private(home);
    let mut first = private(work);
    let mut second = private(work);
    let record = |window: &AppState| {
        let request = Request::new("https://example.test/file.zip");
        let id = DownloadId::next().unwrap();
        let downloads = window.shared.downloads();
        downloads.lock().unwrap().push(Download {
            private: true,
            ..Download::pending(id, &request, request.url.clone())
        });
    };
    record(&personal);
    record(&first);
    assert_eq!(second.browser.downloads().len(), 1);

    crate::app::window_closed(&mut first, &mut Tx::default());
    assert_eq!(
        second.browser.downloads().len(),
        1,
        "a parallel private window keeps them"
    );
    crate::app::window_closed(&mut second, &mut Tx::default());
    // The profile's list outlives its private windows while anything else holds the profile.
    assert!(second.browser.downloads().is_empty());
    assert_eq!(personal.browser.downloads().len(), 1);
    crate::app::window_closed(&mut personal, &mut Tx::default());
    assert!(personal.browser.downloads().is_empty());
}

/// Nothing joins the storage workers after a normal quit, so `shut_down` has to wait for the store
/// of a profile that is neither on screen nor the one the window's session is saved in.
#[test]
fn quitting_waits_for_the_writes_of_every_open_profile() {
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let other = host.create("Other").unwrap();
    let mut state = AppState::new(None);
    for profile in [work, other] {
        state.represent_profile(profile.raw()).unwrap();
    }
    state.bind_profile(host.services(work).unwrap());
    let third = host.services(other).unwrap();
    let is_third = |store: &std::sync::Arc<crate::storage::Storage>| {
        std::sync::Arc::ptr_eq(store, third.storage())
    };
    assert!(!state.storage.as_ref().is_some_and(is_third));
    assert!(!state.session_storage().as_ref().is_some_and(is_third));

    // Work is both on screen and among the open profiles, and is still listed once.
    let stores = crate::app::lifecycle::closing_stores(&state);
    assert_eq!(stores.len(), 3);
    assert_eq!(stores.iter().filter(|store| is_third(store)).count(), 1);
    drop(stores);

    // The second launch is an upgrade, whose callback holds the worker before the queued write.
    third.storage().record_launch("9998.0.0", || {});
    third.storage().record_launch("9999.0.0", || {
        std::thread::sleep(std::time::Duration::from_millis(500));
    });
    third.storage().save_download_history(Vec::new()).unwrap();
    let saved = &third.paths().download_history_file;
    assert!(!saved.exists());
    crate::app::shut_down(&mut state, &mut Tx::default());
    assert!(saved.exists());
}

#[test]
fn a_profile_is_deleted_only_once_no_saved_window_names_it() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some("https://home.example/"));
    state.represent_profile(work.raw()).unwrap();
    let tab = state
        .browser
        .open_tab_as("https://work.example/", work)
        .unwrap();
    state.persist_session();
    let storage = state.session_storage().unwrap();
    storage.flush_on_close().unwrap();
    let on_disk = std::fs::read(&paths.session_file).unwrap();
    state.browser.close_tab(tab);

    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::remove_file(&paths.session_file).unwrap();
    std::fs::create_dir(&paths.session_file).unwrap();
    assert!(state.remove_profile(work).is_err());
    assert!(host.registry().get(work).is_ok());

    std::fs::remove_dir(&paths.session_file).unwrap();
    std::fs::write(&paths.session_file, on_disk).unwrap();
    state.remove_profile(work).unwrap();
    assert!(host.registry().get(work).is_err());
    // Read with nothing flushed: the save came before the deletion.
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert!(
        saved
            .windows
            .iter()
            .all(|window| !window.uses_profile(work.raw()))
    );
    assert_eq!(saved_urls(&paths), ["https://home.example/"]);
    crate::app::unregister_window(state.window_id);
}

/// A window saved before spaces, with every tab closed, still names its profile.
#[test]
fn deleting_a_profile_takes_it_out_of_an_empty_saved_window() {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some("https://home.example/"));
    let mut empty = Session::new(Vec::new(), 0);
    empty.set_identity(elaris_session::SessionIdentity {
        profile: work.raw(),
        ..elaris_session::SessionIdentity::DEFAULT
    });
    assert!(empty.uses_profile(work.raw()));
    state.session_shared().sessions().guard_skipped([empty]);
    state.remove_profile(work).unwrap();
    state.session_storage().unwrap().flush_on_close().unwrap();
    let saved = elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert!(
        !saved
            .skipped
            .iter()
            .any(|window| window.uses_profile(work.raw()))
    );
    crate::app::unregister_window(state.window_id);
}

#[test]
fn shared_spaces_and_each_profiles_last_space_survive_new_windows_and_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let home = ProfileId::DEFAULT;
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(Some(ORIGIN));
    let mut tx = Tx::default();
    let personal = state.browser.active_space();
    state.browser.rename_space(personal, "Home");
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Projects", None, None, work)
        .unwrap();
    state.browser.set_space_icon(office, Some("folder".into()));
    let clients = state
        .browser
        .create_space("Clients", None, None, work)
        .unwrap();
    state.switch_space(clients, &mut tx);
    state.persist_session_if_changed();
    state.switch_space(personal, &mut tx);
    state.persist_session_if_changed();
    assert_eq!(state.preferred_space(work), Some(clients));
    state.set_start_space(Some(clients));
    let fresh = AppState::new_window();
    assert_eq!(fresh.browser.spaces(), state.browser.spaces());
    assert_eq!(fresh.browser.active_space(), clients);
    assert_eq!(fresh.browser.tabs().len(), 1);
    let private = AppState::new_private_window();
    assert_eq!(private.browser.spaces().len(), 1);
    state.persist_session();
    let storage = state.session_storage().unwrap();
    super::super::remove_window_session(&state.session_shared(), state.window_id, &storage);
    storage.flush_on_close().unwrap();
    drop(storage);
    assert!(saved_urls(&paths).is_empty());
    for window in [private, fresh, state] {
        crate::app::unregister_window(window.window_id);
    }
    drop(host);

    let _host = crate::profiles::host(paths).unwrap();
    let restored = AppState::new(None);
    assert_eq!(restored.browser.active_profile(), work);
    assert_eq!(restored.browser.active_space(), clients);
    assert_eq!(restored.browser.spaces().len(), 3);
    assert_eq!(
        restored
            .browser
            .spaces()
            .get(office)
            .unwrap()
            .icon
            .as_deref(),
        Some("folder")
    );
    let next = AppState::new_window_for_profile(home).unwrap();
    assert_eq!(next.browser.active_space(), personal);
    assert_eq!(next.browser.spaces(), restored.browser.spaces());
    crate::app::unregister_window(next.window_id);
    crate::app::unregister_window(restored.window_id);
}

#[test]
fn windows_share_space_edits_but_keep_their_own_tabs() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let home = ProfileId::DEFAULT;
    let mut one = AppState::new(Some(ORIGIN));
    let mut two = AppState::new_window();
    let tab = two.browser.active_tab().unwrap().id();
    let first = one.browser.active_space();
    let second = one
        .browser
        .create_space("Reading", None, None, home)
        .unwrap();
    one.browser.rename_space(first, "Home");
    one.persist_session_if_changed();

    assert!(two.sync_space_catalog());
    assert_eq!(two.browser.spaces().len(), 2);
    assert_eq!(two.browser.tabs().len(), 1);
    assert_ne!(two.browser.tab(tab).unwrap().url, ORIGIN);
    one.browser.rename_space(second, "Books");
    one.browser.move_space(second, 0);
    one.persist_session_if_changed();
    two.open_space_editor(Some(first), &mut Tx::default());
    assert!(!two.sync_space_catalog());
    two.close_space_editor();
    assert!(two.sync_space_catalog());
    let names = |s: &AppState| {
        s.browser
            .spaces()
            .all()
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&two), ["Books", "Home"]);
    assert_eq!(two.browser.active_tab().unwrap().id(), tab);
    assert_eq!(
        two.browser.tab(tab).unwrap().space(),
        two.browser.active_space()
    );
    assert_eq!(
        two.browser
            .spaces()
            .get(two.browser.active_space())
            .unwrap()
            .name,
        "Home"
    );
    two.persist_session();
    one.browser.delete_space(first).unwrap();
    one.persist_session_if_changed();
    two.persist_session();
    let fresh = AppState::new_window_for_profile(home).unwrap();
    assert_eq!(names(&fresh), ["Books"]);
    assert!(two.browser.tab(tab).is_some());
    for window in [one, two, fresh] {
        crate::app::unregister_window(window.window_id);
    }
    drop(host);
}

#[test]
fn an_unpublished_customization_cannot_overwrite_another_windows_glass_change() {
    use crate::ui::customize::Change;

    enum First {
        Poll,
        Save,
        Close,
        EditGrain,
    }
    for first in [First::Poll, First::Save, First::Close, First::EditGrain] {
        let profile = ProfileShared::detached();
        let mut one = AppState::new_in(&profile, None);
        one.set_space_theme(Some(Default::default()));
        one.persist_session_if_changed();
        let mut two = AppState::new_in(&profile, None);

        one.open_customize();
        one.apply_customize(Change::Intensity(42));
        one.browser.rename_space(one.browser.active_space(), "Home");
        two.glass_owner().set_glass(&mut two, false);
        two.persist_session_if_changed();
        let mut expected = two.space_theme().unwrap();
        assert!(!expected.glass);

        match first {
            First::Poll => assert!(one.sync_space_catalog()),
            First::Save => one.persist_session_if_changed(),
            First::Close => one.apply_customize(Change::Close),
            First::EditGrain => {
                one.grain_owner().set_grain(&mut one, 35);
                expected.noise = 35;
            }
        }
        assert!(one.customize.is_none());
        assert_eq!(one.space_theme(), Some(expected));
        one.apply_customize(Change::Cancel);
        one.persist_session_if_changed();
        two.sync_space_catalog();
        assert_eq!(two.space_theme(), Some(expected));
        assert_eq!(two.browser.spaces().all()[0].name, "Home");
    }
}

#[test]
fn another_windows_glass_change_survives_cancel_in_customize() {
    use crate::ui::customize::Change;
    use elaris_session::spaces::SpaceTheme;

    let profile = ProfileShared::detached();
    let mut one = AppState::new_in(&profile, None);
    one.set_space_theme(Some(SpaceTheme::default()));
    one.persist_session_if_changed();
    let mut two = AppState::new_in(&profile, None);
    one.open_customize();
    one.apply_customize(Change::Intensity(42));

    // Other catalog changes merge with the local edit without ending Customize.
    let other = two
        .browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    two.browser
        .set_space_theme(other, Some(SpaceTheme::default()));
    two.browser.rename_space(two.browser.active_space(), "Home");
    two.persist_session_if_changed();
    assert!(one.sync_space_catalog());
    assert!(one.customize.is_some());
    assert!(two.sync_space_catalog());
    assert_eq!(two.space_theme().unwrap().intensity, 42);

    two.glass_owner().set_glass(&mut two, false);
    two.persist_session_if_changed();
    assert!(one.sync_space_catalog());
    assert!(one.customize.is_none());
    one.apply_customize(Change::Cancel);
    one.persist_session_if_changed();
    two.sync_space_catalog();
    assert!(!two.space_theme().unwrap().glass);
    assert_eq!(one.space_theme(), two.space_theme());
}

#[test]
fn a_new_space_theme_discards_another_windows_pending_grain_preview() {
    use crate::ui::customize::Change;

    for change in [Change::FinishNoise, Change::Close, Change::Preset(1)] {
        let profile = ProfileShared::detached();
        let mut one = AppState::new_in(&profile, None);
        let mut two = AppState::new_in(&profile, None);
        one.open_customize();
        one.apply_customize(Change::PreviewNoise(72));
        two.set_grain(35);
        two.set_space_theme(Some(Default::default()));
        two.persist_session_if_changed();

        one.apply_customize(change);
        assert!(one.customize.is_none());
        assert_eq!(one.space_theme(), two.space_theme());
        two.sync_shared_settings();
        assert_eq!(two.settings.grain, 35, "{change:?}");
    }
}

#[test]
fn changing_a_shared_spaces_profile_reaches_other_windows_without_reloading_tabs() {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut one = AppState::new(Some(ORIGIN));
    let first = one.browser.active_space();
    one.browser.rename_space(first, "Personal");
    one.persist_session();
    let mut two = AppState::new_window();
    let local = two.browser.active_space();
    let page = two.browser.open_tab(ORIGIN).unwrap();
    let work = host.create("Client").unwrap();
    one.represent_profile(work.raw()).unwrap();
    one.browser.set_space_profile(first, work);
    one.persist_session_if_changed();
    two.browser.rename_space(local, "Invoices");
    assert!(two.sync_space_catalog());
    assert_eq!(two.browser.active_profile(), work);
    assert_eq!(two.browser.tab(page).unwrap().profile(), ProfileId::DEFAULT);
    assert_eq!(two.browser.tab(page).unwrap().url, ORIGIN);
    two.sync_profile_directory();
    let container = two.tab_container(two.browser.tab(page).unwrap()).unwrap();
    assert_eq!(container.profile, ProfileId::DEFAULT);
    assert_eq!(container.space, None);
    let new = two.browser.open_tab(ORIGIN).unwrap();
    assert_eq!(two.browser.tab(new).unwrap().profile(), work);
    assert!(two.tab_container(two.browser.tab(new).unwrap()).is_none());
    one.sync_space_catalog();
    assert_eq!(one.browser.spaces().get(first).unwrap().name, "Invoices");
    assert_eq!(one.browser.active_profile(), work);
    for window in [one, two] {
        crate::app::unregister_window(window.window_id);
    }
}

#[test]
fn pending_space_edits_merge_with_another_windows_changes() {
    for save_first in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let mut one = AppState::new(Some(ORIGIN));
        let first = one.browser.active_space();
        one.browser.rename_space(first, "Home");
        one.persist_session();
        let mut two = AppState::new_window();
        let local = two.browser.active_space();
        two.browser.set_space_icon(local, Some("folder".into()));
        one.browser.rename_space(first, "Personal");
        one.browser
            .create_space("Books", None, None, ProfileId::DEFAULT)
            .unwrap();
        one.persist_session_if_changed();

        if !save_first {
            two.sync_space_catalog();
        }
        two.persist_session_if_changed();
        two.sync_space_catalog();
        let space = two.browser.spaces().get(local).unwrap();
        assert_eq!(space.name, "Personal");
        assert_eq!(space.icon.as_deref(), Some("folder"));
        assert_eq!(two.browser.spaces().all()[1].name, "Books");
        one.sync_space_catalog();
        assert_eq!(one.browser.spaces().get(first).unwrap(), space);
        for window in [one, two] {
            crate::app::unregister_window(window.window_id);
        }
    }
}

#[test]
fn pending_space_deletion_moves_another_windows_tabs_without_recreating_the_space() {
    let root = tempfile::tempdir().unwrap();
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let mut one = AppState::new(Some(ORIGIN));
    let first = one.browser.active_space();
    one.browser.rename_space(first, "Home");
    one.persist_session();
    let mut two = AppState::new(Some("https://reading.example/"));
    let tab = two.browser.active_tab().unwrap().id();
    let stale = two.session_snapshot();
    one.browser
        .create_space("Books", None, None, ProfileId::DEFAULT)
        .unwrap();
    one.browser.delete_space(first).unwrap();
    one.persist_session_if_changed();

    two.browser.rename_space(first, "Late edit");
    two.sync_space_catalog();
    two.persist_session();
    two.sync_space_catalog();
    assert_eq!(two.browser.spaces().len(), 1);
    assert_eq!(two.browser.spaces().all()[0].name, "Books");
    assert_eq!(
        two.browser.tab(tab).unwrap().space(),
        two.browser.active_space()
    );
    let restored = one.new_window_from_session(stale).unwrap();
    assert_eq!(restored.browser.spaces().len(), 1);
    assert_eq!(restored.browser.spaces().all()[0].name, "Books");
    assert_eq!(restored.browser.tabs()[0].url, "https://reading.example/");
    let fresh = AppState::new_window();
    assert_eq!(fresh.browser.spaces().len(), 1);
    assert_eq!(fresh.browser.spaces().all()[0].name, "Books");
    for window in [one, two, restored, fresh] {
        crate::app::unregister_window(window.window_id);
    }
}
