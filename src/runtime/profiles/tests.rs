// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::config::load_or_create;
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::{BrowsingDataKind, Settings, SettingsChange};
use elaris_core::shared_settings::SettingsGroup;
use std::time::Duration;

fn host_in(dir: &std::path::Path) -> Profiles {
    Profiles::open(Paths::for_profile_root(dir)).unwrap()
}

#[test]
fn first_launch_allows_a_ladybird_override_under_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let mut paths = Paths::for_profile_root(&dir.path().join("new"));
    paths.profile_dir = paths.application_dir.join("profiles/legacy");

    let profiles = Profiles::open(paths.clone()).unwrap();
    assert!(paths.profile_dir.is_dir());
    assert_eq!(profiles.registry().list().unwrap().len(), 1);
}

#[test]
fn a_ladybird_override_cannot_hide_existing_secondary_storage() {
    let dir = tempfile::tempdir().unwrap();
    let mut paths = Paths::for_profile_root(dir.path());
    let secondary = dir.path().join("profiles/2");
    std::fs::create_dir_all(&secondary).unwrap();
    paths.profile_dir = secondary.join("legacy");

    let result = Profiles::open(paths.clone());
    assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::InvalidData));
    assert!(!paths.profile_dir.try_exists().unwrap());
    assert!(
        !dir.path()
            .join("profiles/registry.json")
            .try_exists()
            .unwrap()
    );
}

#[test]
fn only_the_default_profile_sets_global_privacy_control() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let default = profiles.services(ProfileId::DEFAULT).unwrap();
    let id = profiles.registry().create("Other").unwrap();
    let other = profiles.services(id).unwrap();
    let save = |profile: &ProfileServices, enabled| {
        profile
            .storage()
            .save_setting(elaris_core::settings::SettingsChange::GlobalPrivacyControl(
                enabled,
            ))
            .unwrap();
        profile.storage().flush_on_close().unwrap();
    };
    save(&other, false);
    assert!(default.global_privacy_control());
    assert!(other.global_privacy_control());
    save(&default, false);
    save(&other, true);
    assert!(!default.global_privacy_control());
    assert!(!other.global_privacy_control());
}

#[test]
fn profiles_hold_their_own_settings_permissions_and_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let other = profiles.registry().create("Other").unwrap();
    let first = profiles.services(ProfileId::DEFAULT).unwrap();
    let second = profiles.services(other).unwrap();
    assert!(!Arc::ptr_eq(first.shared(), second.shared()));
    assert_ne!(first.paths(), second.paths());

    let (mut settings, revision) = first.shared().settings(Settings::default());
    settings.confirm_quit = !settings.confirm_quit;
    first.shared().publish_settings(&settings);
    assert!(first.shared().settings_since(revision).is_some());
    let (untouched, _) = second.shared().settings(Settings::default());
    assert_eq!(untouched, Settings::default());
    assert!(second.shared().settings_since(0).is_none());

    // The same origin carries opposite decisions in each profile.
    let origin = "https://example.test";
    let (mut blocked, _) = first.shared().permissions(Default::default());
    blocked.set(origin, PermissionKind::Camera, PermissionState::Block);
    first.shared().publish_permissions(&blocked, || true);
    let (allowed_store, _) = second.shared().permissions(Default::default());
    assert_eq!(
        allowed_store.state(origin, PermissionKind::Camera),
        PermissionState::Ask
    );
    assert!(!Arc::ptr_eq(
        &first.shared().downloads(),
        &second.shared().downloads()
    ));
}

#[test]
fn services_are_shared_while_held_and_released_afterwards() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let id = profiles.registry().create("Transient").unwrap();
    let first = profiles.services(id).unwrap();
    assert!(Arc::ptr_eq(&first, &profiles.services(id).unwrap()));
    assert_eq!(
        profiles.registry().delete(id).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(first);
    profiles.registry().delete(id).unwrap();
    assert!(
        profiles.services(id).is_err(),
        "no fallback to another profile"
    );
}

#[test]
fn a_deleted_profile_never_opens() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let gone = profiles.registry().create("Gone").unwrap();
    profiles.registry().delete(gone).unwrap();
    assert!(profiles.services(gone).is_err());
    assert!(profiles.slots().is_empty());
}

#[test]
fn profiles_are_created_renamed_and_deleted_while_another_stays_live() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let home = profiles.create("Home").unwrap();
    profiles
        .save_details(Some(work), "Office", None, None)
        .unwrap();
    let names: Vec<_> = profiles
        .list()
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert!(names.contains(&"Office".to_owned()) && names.contains(&"Home".to_owned()));

    let live = profiles.services(home).unwrap();
    let held = profiles.services(work).unwrap();
    // A profile someone holds cannot be deleted from under them.
    assert!(profiles.delete(work).is_err());
    drop(held);
    profiles.delete(work).unwrap();
    assert!(
        profiles.services(work).is_err(),
        "a deleted profile never loads again"
    );
    assert_eq!(live.id(), home, "the other profile kept running");
    assert!(profiles.delete(ProfileId::DEFAULT).is_err());
}

fn visit(services: &ProfileServices, url: &str) {
    services.storage().history().record_visit(url, url).unwrap();
    services.storage().flush_on_close().unwrap();
}

#[test]
fn history_and_saved_tabs_belong_to_the_profile_that_made_them_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let work_url = "https://work.example/";
    let home_url = "https://home.example/";
    let (work, home) = {
        let profiles = host_in(dir.path());
        let work = profiles.create("Work").unwrap();
        let home = profiles.create("Home").unwrap();
        for (id, url) in [(work, work_url), (home, home_url)] {
            let services = profiles.services(id).unwrap();
            visit(&services, url);
            let tab = elaris_session::SessionTab {
                url: url.into(),
                title: String::new(),
                favicon: None,
                pinned_page: None,
                custom_title: None,
            };
            services
                .storage()
                .save_session(elaris_session::Session::new(vec![tab], 0))
                .unwrap();
            services.storage().flush_on_close().unwrap();
        }
        // Renaming shows at once, to anything that lists, and moves no data.
        profiles
            .save_details(Some(work), "Office", None, None)
            .unwrap();
        assert!(profiles.list().unwrap().iter().any(|p| p.name == "Office"));
        (work, home)
    };

    // A new process: each profile reopens its own history and its own saved tabs only.
    let profiles = host_in(dir.path());
    for (id, mine, theirs) in [(work, work_url, home_url), (home, home_url, work_url)] {
        let services = profiles.services(id).unwrap();
        let history = services.storage().history();
        history.request_search("example").unwrap();
        services.storage().flush_on_close().unwrap();
        let recent: Vec<_> = history
            .search("example", 10)
            .into_iter()
            .map(|entry| entry.url)
            .collect();
        assert!(recent.iter().any(|url| url == mine), "{id:?} lost its own");
        assert!(
            !recent.iter().any(|url| url == theirs),
            "{id:?} saw another's"
        );
        let restored = services.storage().take_sessions().unwrap_or_default();
        let urls: Vec<_> = restored
            .iter()
            .flat_map(|session| session.tabs.iter().map(|tab| tab.url.clone()))
            .collect();
        assert_eq!(urls, [mine.to_owned()], "{id:?} restores only its own tabs");
    }
}

#[test]
fn deleting_a_profile_waits_for_its_open_window_and_leaves_the_others_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let home = profiles.create("Home").unwrap();
    let home_services = profiles.services(home).unwrap();
    visit(&home_services, "https://home.example/");
    let window_of_work = profiles.services(work).unwrap();
    let work_paths = window_of_work.paths().clone();

    assert!(
        profiles.delete(work).is_err(),
        "an open window holds its profile"
    );
    assert!(
        work_paths.profile_dir.exists(),
        "a refused delete removes nothing"
    );
    drop(window_of_work);
    profiles.delete(work).unwrap();
    assert!(
        !work_paths.profile_dir.exists(),
        "the profile's data is gone"
    );
    assert!(
        !home_services.storage().history().frequent(10).is_empty(),
        "another profile keeps its data"
    );
}

#[test]
fn profile_details_are_saved_together_and_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    profiles
        .save_details(None, " Work ", Some("green"), Some("star"))
        .unwrap();
    let work = profiles.list().unwrap().pop().unwrap();
    assert_eq!(work.name, "Work");
    assert_eq!(work.color.as_deref(), Some("green"));
    assert_eq!(work.icon.as_deref(), Some("star"));
    assert!(
        profiles
            .save_details(Some(work.id), " ", Some("blue"), Some("camera"))
            .is_err()
    );
    assert_eq!(profiles.list().unwrap().last(), Some(&work));
    profiles
        .save_details(Some(work.id), "Studio", Some("blue"), Some("camera"))
        .unwrap();
    drop(profiles);
    let saved = host_in(dir.path()).list().unwrap().pop().unwrap();
    assert_eq!(saved.id, work.id);
    assert_eq!(saved.name, "Studio");
    assert_eq!(saved.color.as_deref(), Some("blue"));
    assert_eq!(saved.icon.as_deref(), Some("camera"));
}

fn session_of(url: &str) -> elaris_session::Session {
    let tab = elaris_session::SessionTab {
        url: url.into(),
        title: String::new(),
        favicon: None,
        pinned_page: None,
        custom_title: None,
    };
    elaris_session::Session::new(vec![tab], 0)
}

/// Drops the last services of a profile as the application does, without joining the storage
/// worker. The worker is paused with `session` still queued until the sender is used or dropped.
pub(crate) fn close_with_queued_session(
    services: Arc<ProfileServices>,
    session: elaris_session::Session,
) -> (mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let storage = services.storage();
    let (paused, reached) = mpsc::channel();
    let (resume, resumed) = mpsc::channel::<()>();
    // The second launch is an upgrade, whose callback runs on the storage worker. Both versions are
    // newer than this build's, which an application window may already have recorded.
    storage.record_launch("9998.0.0", || {});
    storage.record_launch("9999.0.0", move || {
        paused.send(()).unwrap();
        let _ = resumed.recv();
    });
    reached.recv_timeout(Duration::from_secs(10)).unwrap();
    storage.save_session(session).unwrap();
    let worker = storage.detach_worker();
    assert_eq!(Arc::strong_count(&services), 1);
    drop(services);
    (resume, worker)
}

#[test]
fn a_profile_reopens_on_its_own_storage_while_that_is_still_writing() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let home = profiles.create("Home").unwrap();
    let services = profiles.services(work).unwrap();
    services
        .storage()
        .save_session(session_of("https://stale.example/"))
        .unwrap();
    services.storage().flush_on_close().unwrap();
    let last = session_of("https://last.example/");
    let storage = Arc::downgrade(services.storage());
    let (resume, worker) = close_with_queued_session(services, last.clone());

    assert!(profiles.saving(work));
    let reopened = profiles.services(work).unwrap();
    assert!(Arc::ptr_eq(reopened.storage(), &storage.upgrade().unwrap()));
    assert!(Arc::ptr_eq(&reopened, &profiles.services(work).unwrap()));
    assert!(!profiles.saving(work), "a window holds it again");
    drop(reopened);
    // Refused before the registry fences it, or the profile could not open below.
    let refused = profiles.delete(work).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::WouldBlock);
    assert!(refused.to_string().contains("Try again"));
    profiles.services(home).unwrap();
    assert!(!worker.is_finished());

    resume.send(()).unwrap();
    worker.join().unwrap();
    assert!(storage.upgrade().is_none());
    assert!(!profiles.saving(work));
    let reopened = profiles.services(work).unwrap();
    assert_eq!(reopened.storage().take_sessions(), Some(vec![last]));
    let newer = session_of("https://newer.example/");
    reopened.storage().save_session(newer.clone()).unwrap();
    drop(reopened);
    assert_eq!(
        profiles.services(work).unwrap().storage().take_sessions(),
        Some(vec![newer])
    );
}

#[test]
fn a_closed_profile_keeps_its_lease_until_its_writes_finish() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let services = profiles.services(work).unwrap();
    let paths = services.paths().clone();
    let (resume, worker) = close_with_queued_session(services, session_of("https://last.example/"));

    assert_eq!(
        profiles.registry().delete(work).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(paths.profile_dir.exists());
    resume.send(()).unwrap();
    worker.join().unwrap();
    profiles.delete(work).unwrap();
    assert!(!paths.profile_dir.exists());
}

/// A decision the file could not take before the profile closed still counts when it reopens.
#[test]
fn a_reopened_profile_keeps_the_site_decisions_its_file_could_not_take() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let origin = "https://example.com";
    let camera = PermissionKind::Camera;
    let allowed = "[permissions.\"https://example.com\"]\ncamera = \"allow\"\n";
    let services = profiles.services(work).unwrap();
    let config = services.paths().config_file.clone();
    drop(services);
    std::fs::write(&config, allowed).unwrap();

    let services = profiles.services(work).unwrap();
    let load = services.storage().take_config_load().unwrap().unwrap();
    let (store, _) = services.shared().permissions(load.permissions);
    assert_eq!(store.state(origin, camera), PermissionState::Allow);
    std::fs::write(&config, "malformed = [").unwrap();
    services
        .shared()
        .decide_permissions(origin, &[camera], |store| {
            store.set(origin, camera, PermissionState::Ask);
        });
    services
        .storage()
        .save_permission(origin.into(), camera, PermissionState::Ask)
        .unwrap();
    drop(services);

    let services = profiles.services(work).unwrap();
    assert!(matches!(
        services.storage().take_config_load(),
        Some(Err(_))
    ));
    let (reopened, _) = services.shared().permissions(store);
    assert_eq!(reopened.state(origin, camera), PermissionState::Ask);
    drop(services);

    std::fs::write(&config, allowed).unwrap();
    let services = profiles.services(work).unwrap();
    let load = services.storage().take_config_load().unwrap().unwrap();
    assert_eq!(load.permissions.state(origin, camera), PermissionState::Ask);
    assert!(!std::fs::read_to_string(&config).unwrap().contains("camera"));

    std::fs::write(&config, "malformed = [").unwrap();
    services
        .storage()
        .save_permission(origin.into(), camera, PermissionState::Block)
        .unwrap();
    drop(services);
    profiles.delete(work).unwrap();
}

/// What the file says about anything else counts once it can be read, even edited meanwhile.
#[test]
fn a_reopened_profile_puts_only_its_outstanding_changes_over_an_edited_file() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let work = profiles.create("Work").unwrap();
    let (first, second) = ("https://a.example", "https://b.example");
    let camera = PermissionKind::Camera;
    let services = profiles.services(work).unwrap();
    let config = services.paths().config_file.clone();
    drop(services);
    let file = |second: &str| {
        format!(
            "privacy = false\n[permissions]\n\"https://A.example\" = false\n\
             [permissions.\"https://a.example\"]\ncamera = \"allow\"\n\
             [permissions.\"https://b.example\"]\ncamera = \"{second}\"\n"
        )
    };
    std::fs::write(&config, file("allow")).unwrap();

    let services = profiles.services(work).unwrap();
    let load = services.storage().take_config_load().unwrap().unwrap();
    services.shared().settings(load.settings);
    services.shared().permissions(load.permissions);
    let clear = SettingsChange::ClearOnQuit([BrowsingDataKind::History].into());
    services.storage().save_setting(clear).unwrap();
    services
        .storage()
        .save_permission(first.into(), camera, PermissionState::Ask)
        .unwrap();
    drop(services);

    // Closing already saved what the file has a place for. The user blocks the other site.
    let closed = || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while profiles.saving(work) {
            assert!(std::time::Instant::now() < deadline, "the profile closes");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    closed();
    assert_eq!(
        std::fs::read_to_string(&config)
            .unwrap()
            .matches("allow")
            .count(),
        1
    );
    std::fs::write(&config, file("block")).unwrap();

    let services = profiles.services(work).unwrap();
    let load = services.storage().take_config_load().unwrap().unwrap();
    let (settings, _) = services.shared().settings(load.settings);
    let (store, _) = services.shared().permissions(load.permissions);
    assert_eq!(settings.clear_on_quit, [BrowsingDataKind::History].into());
    assert_eq!(store.state(first, camera), PermissionState::Ask);
    assert_eq!(store.state(second, camera), PermissionState::Block);
    drop(services);
    closed();

    // Once the tables are mended, the file takes both.
    std::fs::write(&config, "").unwrap();
    drop(profiles.services(work).unwrap());
    closed();
    let load = elaris_core::config::load_or_create(&config).unwrap();
    assert_eq!(
        load.settings.clear_on_quit,
        [BrowsingDataKind::History].into()
    );
}

fn shared_file(dir: &std::path::Path) -> std::path::PathBuf {
    let config = Paths::for_profile_root(dir).config_file;
    config.with_file_name("shared-settings.toml")
}

/// The settings a window of `id` starts with.
fn seen_by(profiles: &Profiles, id: ProfileId) -> Settings {
    let services = profiles.services(id).unwrap();
    let config = &services.paths().config_file;
    let own = load_or_create(config).unwrap().settings;
    services.shared().settings(own).0
}

#[test]
fn a_second_profile_starts_with_the_default_ones_controls_as_they_are_now() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let default = profiles.services(ProfileId::DEFAULT).unwrap();
    let mut own = seen_by(&profiles, ProfileId::DEFAULT);
    own.compact_tabs = !own.compact_tabs;
    own.search_engine = elaris_core::address::SearchEngine::Brave;
    // Not in the file yet.
    default.shared().publish_settings(&own);
    assert!(!shared_file(dir.path()).exists(), "nothing to share");

    profiles.save_details(None, "Work", None, None).unwrap();
    let work = profiles.list().unwrap().pop().unwrap().id;
    let theirs = seen_by(&profiles, work);
    assert_eq!(theirs.compact_tabs, own.compact_tabs);
    assert_ne!(theirs.search_engine, own.search_engine);
    drop((default, profiles));

    let profiles = host_in(dir.path());
    let groups = profiles.sharing.groups();
    assert_eq!(groups, SettingsGroup::BY_DEFAULT.into());
    assert_eq!(seen_by(&profiles, work).compact_tabs, own.compact_tabs);
}

#[test]
fn profiles_from_before_sharing_share_the_default_ones_controls_once() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(dir.path());
    let profiles = host_in(dir.path());
    let work = profiles.registry().create("Work").unwrap();
    drop(profiles);
    std::fs::write(&paths.config_file, "malformed = [").unwrap();
    drop(host_in(dir.path()));
    assert!(!shared_file(dir.path()).exists(), "nothing to start from");

    std::fs::write(&paths.config_file, "[appearance]\ncompact_tabs = true\n").unwrap();
    assert!(seen_by(&host_in(dir.path()), work).compact_tabs);

    // What the default profile's file says later is no longer where the shared values come from.
    std::fs::write(&paths.config_file, "[appearance]\ncompact_tabs = false\n").unwrap();
    assert!(seen_by(&host_in(dir.path()), work).compact_tabs);
}

#[test]
fn a_profile_stuck_in_deletion_does_not_start_sharing() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    profiles.registry().create("Stuck").unwrap();
    drop(profiles);
    let owner = dir.path().join("profiles/2/.elaris-profile-owner");
    assert!(owner.exists());
    std::fs::write(owner, [0; 16]).unwrap();
    let registry = dir.path().join("profiles/registry.json");
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&registry).unwrap()).unwrap();
    saved["profiles"][1]["state"] = "deleting".into();
    std::fs::write(&registry, saved.to_string()).unwrap();

    let profiles = host_in(dir.path());
    assert_eq!(profiles.list().unwrap().len(), 2, "still stuck");
    assert!(!profiles.sharing.chosen());
    assert!(!shared_file(dir.path()).exists());

    profiles.create("Work").unwrap();
    assert!(profiles.sharing.chosen());
}

#[test]
fn a_choice_of_what_to_share_is_never_replaced_by_the_default_one() {
    for file in [
        "[sharing]\ngroups = []\n",
        "[sharing]\ngroups = [\"search\"]\n",
        "[sharing]\n",
        "malformed = [",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let profiles = host_in(dir.path());
        profiles.registry().create("Work").unwrap();
        drop(profiles);
        std::fs::write(shared_file(dir.path()), file).unwrap();

        let profiles = host_in(dir.path());
        profiles.create("Play").unwrap();
        assert!(!profiles.sharing.shares(SettingsGroup::Tabs), "{file}");
        let kept = std::fs::read_to_string(shared_file(dir.path())).unwrap();
        assert_eq!(kept, file);
    }

    // One made just now counts before it is saved.
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    profiles
        .sharing
        .choose(Default::default(), &Settings::default());
    profiles.create("Work").unwrap();
    assert!(profiles.sharing.groups().is_empty());
}

#[test]
fn profiles_share_by_default_only_once_that_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = host_in(dir.path());
    let file = shared_file(dir.path());
    std::fs::create_dir_all(&file).unwrap();
    let revision = profiles.sharing.revision();

    let work = profiles.create("Work").unwrap();
    assert!(profiles.sharing.take_issue().is_some());
    profiles
        .save_details(Some(work), "Studio", None, None)
        .unwrap();
    assert!(profiles.sharing.take_issue().is_some());
    assert!(profiles.save_details(Some(work), " ", None, None).is_err());
    assert_eq!(profiles.sharing.take_issue(), None, "not tried");
    assert!(!profiles.sharing.chosen());
    assert!(profiles.sharing.groups().is_empty());
    assert_eq!(profiles.sharing.revision(), revision);

    std::fs::remove_dir(&file).unwrap();
    profiles.create("Play").unwrap();
    assert_eq!(profiles.sharing.take_issue(), None);
    assert!(profiles.sharing.chosen());
    drop(profiles);
    let groups = host_in(dir.path()).sharing.groups();
    assert_eq!(groups, SettingsGroup::BY_DEFAULT.into());
}
