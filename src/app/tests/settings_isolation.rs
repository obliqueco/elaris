// SPDX-License-Identifier: GPL-3.0-only

//! Settings, shortcuts and startup choices in windows that show spaces of more than one profile.

use super::*;
use crate::profiles::Profiles;
use crate::storage::Paths;
use crate::tab::TabSection;
use elaris_core::address::{CustomSearchEngine, SearchEngine};
use elaris_core::appearance::{Accent, AccentColor};
use elaris_core::context::ProfileId;
use elaris_core::keybindings::Chord;
use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_core::settings::{Settings, SettingsChange};
use elaris_core::shared_settings::SettingsGroup;
use elaris_memory_saver::{AwakeReason, MemorySaver};
use elaris_ui::Mods;
use std::sync::Arc;

/// Two profiles, and a window on a space of the default one that also has a space of the other.
struct Desk {
    root: tempfile::TempDir,
    host: Arc<Profiles>,
    state: AppState,
    work: ProfileId,
    personal: elaris_session::spaces::SpaceId,
    office: elaris_session::spaces::SpaceId,
}

impl Desk {
    /// The profiles share nothing, as after turning sharing off.
    fn new() -> Self {
        let mut desk = Self::sharing_by_default();
        desk.state.stop_sharing();
        desk
    }

    /// The profiles share what they do until the user chooses.
    fn sharing_by_default() -> Self {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let work = host.create("Work").unwrap();
        let mut state = AppState::new(None);
        state.represent_profile(work.raw()).unwrap();
        let personal = state.browser.active_space();
        let office = state
            .browser
            .create_space("Office", None, None, work)
            .unwrap();
        state.switch_space(personal, &mut Tx::default());
        state.follow_space_profile();
        assert_eq!(state.window_profile(), ProfileId::DEFAULT);
        Self {
            root,
            host,
            state,
            work,
            personal,
            office,
        }
    }

    fn show(&mut self, space: elaris_session::spaces::SpaceId) {
        self.state.switch_space(space, &mut Tx::default());
        self.state.follow_space_profile();
    }

    fn settings(&self, profile: ProfileId) -> Settings {
        let services = self.host.services(profile).unwrap();
        services.shared().settings(Settings::default()).0
    }

    fn change_settings(&self, profile: ProfileId, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings(profile);
        change(&mut settings);
        let services = self.host.services(profile).unwrap();
        services.shared().publish_settings(&settings);
    }

    /// What `profile`'s configuration file says once every change is written.
    fn config(&self, profile: ProfileId) -> String {
        let services = self.host.services(profile).unwrap();
        services.storage().flush_on_close().unwrap();
        std::fs::read_to_string(&services.paths().config_file).unwrap_or_default()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        crate::app::unregister_window(self.state.window_id);
    }
}

fn undo_last_toast(state: &mut AppState) {
    let toast = state.toasts.shown.last().unwrap().id;
    crate::toast::Toasts::run_action(state, toast, &mut Tx::default());
}

#[test]
fn undoing_a_removed_link_rule_restores_it_to_the_profile_it_came_from() {
    let mut desk = Desk::new();
    let rules = [
        ("reports.invalid".to_owned(), "Office".to_owned()),
        ("*".to_owned(), String::new()),
    ];
    desk.state.settings.link_routes = rules.to_vec();
    desk.state.persist_routes();
    desk.state
        .remove_route("reports.invalid", &mut Tx::default());
    desk.show(desk.office);

    undo_last_toast(&mut desk.state);

    assert!(desk.state.settings.link_routes.is_empty());
    assert!(desk.settings(desk.work).link_routes.is_empty());
    assert_eq!(desk.settings(ProfileId::DEFAULT).link_routes, rules);
    assert!(!desk.config(desk.work).contains("reports.invalid"));
    assert!(desk.config(ProfileId::DEFAULT).contains("reports.invalid"));
    desk.show(desk.personal);
    assert_eq!(desk.state.settings.link_routes, rules);
}

#[test]
fn drafts_and_filters_of_one_profiles_settings_stay_out_of_the_next() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    state.site_filter.replace_text("example.com");
    state.route_editor.open = true;
    state.route_editor.input.replace_text("reports.invalid");
    state.search_engine_form.name.replace_text("Intranet");
    state.keyword_form.input.replace_text("in");
    state.memory_saver.site_input.replace_text("not a site");
    state.add_keep_awake_site();
    assert!(state.memory_saver.site_error.is_some());
    state.toggle_recording(crate::shortcuts::Shortcut::DuplicateTab);
    state.settings_reset_confirm = true;

    desk.show(desk.office);

    let state = &desk.state;
    assert_eq!(state.window_profile(), desk.work);
    assert_eq!(state.site_filter.text, "");
    assert!(!state.route_editor.open);
    assert_eq!(state.route_editor.input.text, "");
    assert_eq!(state.search_engine_form.name.text, "");
    assert_eq!(state.keyword_form.input.text, "");
    assert_eq!(state.memory_saver.site_input.text, "");
    assert_eq!(state.memory_saver.site_error, None);
    assert_eq!(state.shortcut_recorder.recording, None);
    assert!(!state.settings_reset_confirm);
}

#[test]
fn the_startup_choice_is_one_setting_whichever_profile_is_on_screen() {
    let mut desk = Desk::new();
    desk.show(desk.office);

    desk.state.set_startup(StartupMode::BlankWindow);

    assert_eq!(
        desk.settings(ProfileId::DEFAULT).startup,
        StartupMode::BlankWindow
    );
    assert_eq!(
        desk.settings(desk.work).startup,
        StartupMode::RestoreSession
    );
    assert!(desk.config(ProfileId::DEFAULT).contains("mode = \"blank\""));
    assert!(!desk.config(desk.work).contains("mode = \"blank\""));
    desk.show(desk.personal);
    assert_eq!(desk.state.settings.startup, StartupMode::BlankWindow);
    // Choosing what another profile's own file happens to say still changes it.
    desk.show(desk.office);
    desk.state.set_startup(StartupMode::RestoreSession);
    assert_eq!(
        desk.settings(ProfileId::DEFAULT).startup,
        StartupMode::RestoreSession
    );
}

#[test]
fn extra_windows_restore_by_the_app_wide_startup_choice() {
    let mut desk = Desk::new();
    let mut saved = AppState::new(Some("https://page.example/"));
    let pin = saved.browser.open_tab("https://pin.example/").unwrap();
    saved
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let session = saved.session_snapshot();
    crate::app::unregister_window(saved.window_id);
    desk.show(desk.office);
    for (app, work, tabs) in [
        (StartupMode::RestoreSession, StartupMode::BlankWindow, 2),
        (StartupMode::BlankWindow, StartupMode::RestoreSession, 1),
    ] {
        desk.change_settings(ProfileId::DEFAULT, |settings| settings.startup = app);
        desk.change_settings(desk.work, |settings| settings.startup = work);
        let window = desk.state.new_window_from_session(session.clone()).unwrap();
        let sections: Vec<_> = window
            .browser
            .tabs()
            .iter()
            .map(|tab| tab.section())
            .collect();
        assert!(sections.contains(&TabSection::Pinned));
        assert_eq!(sections.len(), tabs, "{app:?}");
        crate::app::unregister_window(window.window_id);
    }
}

/// The key History has by default: macOS keeps Command-H for hiding the app.
const HISTORY_KEY: char = if cfg!(target_os = "macos") { 'y' } else { 'h' };

fn press_history_key(state: &mut AppState) {
    let event = KeyEvent {
        key: Key::Command(HISTORY_KEY),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    assert!(crate::shortcuts::on_key(state, &event, &mut Tx::default()));
}

fn urls(state: &AppState) -> Vec<&str> {
    state
        .browser
        .tabs()
        .iter()
        .map(|tab| tab.url.as_str())
        .collect()
}

#[test]
fn each_window_answers_to_the_shortcuts_of_the_profile_it_shows() {
    const HISTORY: &str = "elaris://history";
    let mut desk = Desk::new();
    desk.change_settings(desk.work, |settings| {
        settings.keybindings.insert(
            "duplicate_tab".into(),
            vec![Chord::new(HISTORY_KEY, false, false)],
        );
    });
    let mut tx = Tx::default();
    let mut other = AppState::new_window();
    crate::app::on_window_focus(&mut desk.state, true, &mut tx);
    desk.show(desk.office);
    desk.state
        .browser
        .open_tab("https://work.example/")
        .unwrap();

    press_history_key(&mut desk.state);
    let work_tabs = |state: &AppState| {
        let urls = urls(state).into_iter();
        urls.filter(|url| *url == "https://work.example/").count()
    };
    assert_eq!(work_tabs(&desk.state), 2);
    assert!(!urls(&desk.state).contains(&HISTORY));

    // Windows that open or move to another profile behind it leave its keys alone.
    let built = AppState::new_window();
    other.follow_keybindings();
    press_history_key(&mut desk.state);
    assert_eq!(work_tabs(&desk.state), 3);

    crate::app::on_window_focus(&mut desk.state, false, &mut tx);
    crate::app::on_window_focus(&mut other, true, &mut tx);
    // While the address field is open, macOS uses Command-Y to redo in it.
    other.omnibox.close();
    press_history_key(&mut other);
    assert!(urls(&other).contains(&HISTORY));
    desk.state.follow_keybindings();
    assert!(crate::shortcuts::installed().is_empty());

    // Back in the first window, its own keys return, and leave again with the space.
    crate::app::on_window_focus(&mut other, false, &mut tx);
    crate::app::on_window_focus(&mut desk.state, true, &mut tx);
    assert!(crate::shortcuts::installed().contains_key("duplicate_tab"));
    desk.show(desk.personal);
    press_history_key(&mut desk.state);
    assert!(urls(&desk.state).contains(&HISTORY));
    for window in [built.window_id, other.window_id] {
        crate::app::unregister_window(window);
    }
}

/// Any window of a launch may be the one that starts the engine, which happens after the others
/// have been taken from the first.
#[test]
fn every_window_of_a_launch_agrees_on_the_default_profiles_session_cookies() {
    let mut desk = Desk::new();
    let work = desk.work;
    let mut save = |profile: ProfileId, url: &str| {
        let space = if profile == work {
            desk.office
        } else {
            desk.personal
        };
        let state = &mut desk.state;
        state.switch_space(space, &mut Tx::default());
        let tab = state
            .browser
            .restore_tab_into(url, "", true, TabSection::Regular, space, profile)
            .unwrap();
        let session = state.session_snapshot();
        state.browser.close_tab(tab);
        session
    };
    let office = save(work, "https://work.example/");
    let home = save(ProfileId::DEFAULT, "https://home.example/");
    let paths = Paths::for_profile_root(desk.root.path());
    let root = std::mem::replace(&mut desk.root, tempfile::tempdir().unwrap());
    drop(desk);
    for (windows, mode, start, expected) in [
        (vec![&office, &home], "restore", None, true),
        (vec![&home, &office], "restore", None, true),
        (vec![&office], "restore", None, false),
        (vec![&office, &home], "blank", None, false),
        (
            vec![&office, &home],
            "restore",
            Some("https://link.example/"),
            false,
        ),
    ] {
        let windows: Vec<_> = windows.into_iter().cloned().collect();
        std::fs::write(
            &paths.session_file,
            elaris_session::encode(&windows, true).unwrap(),
        )
        .unwrap();
        std::fs::write(
            &paths.config_file,
            format!("[startup]\nmode = \"{mode}\"\n"),
        )
        .unwrap();
        let host = crate::profiles::host(paths.clone()).unwrap();
        let opened = AppState::launch(host.services(ProfileId::DEFAULT).unwrap(), start);
        // One the user opens before the engine is up asks for the same.
        let extra = AppState::new_window();
        for window in opened.iter().chain([&extra]) {
            assert_eq!(
                window.restores_default_cookies(),
                expected,
                "{mode} {start:?} {:?}",
                urls(window)
            );
        }
        for window in opened.into_iter().chain([extra]) {
            crate::app::unregister_window(window.window_id);
        }
    }
    drop(root);
}

#[test]
fn the_sidebar_stays_on_its_side_across_spaces_of_other_profiles() {
    use elaris_core::settings::{LayoutPresetId, SidebarSide};
    let mut desk = Desk::sharing_by_default();
    desk.state.set_sidebar_side(SidebarSide::Right);
    for space in [desk.office, desk.personal, desk.office] {
        desk.show(space);
        assert_eq!(desk.state.settings.sidebar_side, SidebarSide::Right);
    }
    // A layout or side chosen in a space of either profile is the one the others show.
    desk.state.set_layout_preset(LayoutPresetId::Horizontal);
    let layout = desk.state.settings.tab_layout;
    assert_eq!(desk.state.settings.sidebar_side, SidebarSide::Right);
    desk.state.set_sidebar_side(SidebarSide::Left);
    desk.show(desk.personal);
    assert_eq!(desk.state.settings.sidebar_side, SidebarSide::Left);
    assert_eq!(desk.state.settings.tab_layout, layout);

    // With sharing turned off, each profile has its own side.
    desk.state.stop_sharing();
    desk.state.set_sidebar_side(SidebarSide::Right);
    desk.show(desk.office);
    assert_eq!(desk.state.settings.sidebar_side, SidebarSide::Left);
    desk.show(desk.personal);
    assert_eq!(desk.state.settings.sidebar_side, SidebarSide::Right);
}

#[test]
fn profiles_share_the_browsers_controls_but_not_their_search_or_data_by_default() {
    let mut desk = Desk::sharing_by_default();
    assert_eq!(desk.state.shared_groups(), SettingsGroup::BY_DEFAULT.into());
    desk.state.set_force_dark(true);
    desk.state.set_compact_tabs(true);
    desk.state.set_memory_saver(MemorySaver::Maximum);
    desk.change_settings(ProfileId::DEFAULT, |own| {
        own.search_engine = SearchEngine::Brave;
        own.keep_awake_sites = vec!["kept.example".into()];
        own.page_zoom = 150;
    });

    let theirs = desk.settings(desk.work);
    assert!(theirs.force_dark && theirs.compact_tabs);
    assert_eq!(theirs.memory_saver, MemorySaver::Maximum);
    let defaults = Settings::default();
    assert_eq!(theirs.search_engine, defaults.search_engine);
    assert_eq!(theirs.keep_awake_sites, defaults.keep_awake_sites);
    assert_eq!(theirs.page_zoom, defaults.page_zoom);
}

fn edit_tab_settings_before_the_other_window_polls(mut desk: Desk) {
    let mut other = AppState::new_window();
    assert_eq!(other.window_profile(), ProfileId::DEFAULT);
    desk.state.set_switch_to_link_tabs(true);
    other.set_split_all_titles(false);
    for window in [&mut desk.state, &mut other] {
        window.sync_shared_settings();
        assert!(window.settings.switch_to_link_tabs);
        assert!(!window.settings.split_all_titles);
    }
    crate::app::unregister_window(other.window_id);
    drop(other);
    desk.config(ProfileId::DEFAULT);
    let root = std::mem::replace(&mut desk.root, tempfile::tempdir().unwrap());
    drop(desk);
    let _host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
    let reopened = AppState::new_window();
    assert!(reopened.settings.switch_to_link_tabs);
    assert!(!reopened.settings.split_all_titles);
    crate::app::unregister_window(reopened.window_id);
}

#[test]
fn unpolled_windows_keep_both_edits_to_their_own_tab_settings() {
    edit_tab_settings_before_the_other_window_polls(Desk::new());
}

#[test]
fn unpolled_windows_keep_both_edits_to_shared_tab_settings() {
    edit_tab_settings_before_the_other_window_polls(Desk::sharing_by_default());
}

#[test]
fn unpolled_windows_preserve_independent_shortcut_edits() {
    use crate::shortcuts::Shortcut::{DuplicateTab, Find, NewTab};

    for shared in [false, true] {
        let mut desk = if shared {
            Desk::sharing_by_default()
        } else {
            Desk::new()
        };
        desk.state.clear_shortcut(NewTab);
        let mut other = AppState::new_window();
        desk.state.clear_shortcut(Find);
        other.clear_shortcut(DuplicateTab);
        desk.state.reset_shortcut(NewTab);
        for window in [&mut desk.state, &mut other] {
            window.sync_shared_settings();
            assert!(!window.shortcut_customized(NewTab));
            assert!(window.shortcut_customized(Find));
            assert!(window.shortcut_customized(DuplicateTab));
        }
        crate::app::unregister_window(other.window_id);
    }
}

#[test]
fn unpolled_windows_never_restore_a_removed_shields_exception() {
    for toggle_site in [false, true] {
        let mut desk = Desk::new();
        desk.change_settings(ProfileId::DEFAULT, |settings| {
            let sites = &mut settings.content_blocking.disabled_sites;
            sites.insert("a.example".into());
            if !toggle_site {
                sites.insert("b.example".into());
            }
        });
        desk.state.sync_shared_settings();
        let mut other = AppState::new_window();
        let url = "https://b.example/";
        let tab = other.browser.open_tab(url).unwrap();
        other.browser.activate_tab(tab);
        other
            .browser
            .tab_mut(tab)
            .unwrap()
            .update(crate::engine::TabUpdate::NavigationCommitted(url.into()));
        desk.state.remove_shields_exception("a.example");
        if toggle_site {
            other.apply_shields(crate::shields::Action::ToggleSite, &mut Tx::default());
        } else {
            other.remove_shields_exception("b.example");
        }
        for window in [&mut desk.state, &mut other] {
            window.sync_shared_settings();
            let sites = &window.settings.content_blocking.disabled_sites;
            assert!(!sites.contains("a.example"));
            assert_eq!(sites.contains("b.example"), toggle_site);
        }
        assert!(!desk.config(ProfileId::DEFAULT).contains("a.example"));
        crate::app::unregister_window(other.window_id);
    }
}

#[test]
fn unpolled_windows_keep_tab_and_profile_edits_when_hiding_feedback() {
    let mut desk = Desk::new();
    let mut other = AppState::new_window();
    desk.state.set_switch_to_link_tabs(true);
    desk.state.set_confirm_quit(false);
    other.set_show_feedback_bar(false);
    for window in [&mut desk.state, &mut other] {
        window.sync_shared_settings();
        assert!(window.settings.switch_to_link_tabs);
        assert!(!window.settings.confirm_quit);
        assert!(!window.settings.show_feedback_bar);
    }
    crate::app::unregister_window(other.window_id);
}

#[test]
fn unpolled_windows_apply_the_last_layout_preset_in_full() {
    use elaris_core::settings::LayoutPresetId::{Dynamic, Horizontal};

    let mut desk = Desk::sharing_by_default();
    let mut other = AppState::new_window();
    desk.state.set_layout_preset(Horizontal);
    other.set_layout_preset(Dynamic);
    for window in [&mut desk.state, &mut other] {
        window.sync_shared_settings();
        assert_eq!(window.layout_preset(), Some(Dynamic));
    }
    crate::app::unregister_window(other.window_id);
}

#[test]
fn unpolled_windows_keep_the_new_provider_when_saving_a_keyword() {
    let mut desk = Desk::new();
    let mut other = AppState::new_window();
    other.edit_search_keyword(SearchEngine::Bing);
    other.keyword_form.input.replace_text("findhere");
    desk.state.set_search_engine(SearchEngine::DuckDuckGo);
    other.save_search_keyword(&mut Tx::default());
    for window in [&mut desk.state, &mut other] {
        window.sync_shared_settings();
        assert_eq!(window.settings.search_engine, SearchEngine::DuckDuckGo);
        assert_eq!(
            window.settings.engine_for_keyword("findhere"),
            Some(SearchEngine::Bing)
        );
    }
    crate::app::unregister_window(other.window_id);
}

#[test]
fn unpolled_windows_never_choose_or_remove_a_replacement_engine_by_index() {
    let mut desk = Desk::new();
    add_search_engine(&mut desk.state, "old", "https://old.example/?q=%s");
    let mut choosing = AppState::new_window();
    let mut removing = AppState::new_window();
    desk.state.remove_search_engine(0);
    add_search_engine(&mut desk.state, "new", "https://new.example/?q=%s");
    choosing.set_search_engine(SearchEngine::Custom(0));
    removing.remove_search_engine(0);
    desk.state.sync_shared_settings();
    assert_eq!(desk.state.settings.search_engine, SearchEngine::default());
    let engines = &desk.state.settings.custom_search_engines;
    assert_eq!(engines.len(), 1);
    assert_eq!(engines[0].key(), "new");
    crate::app::unregister_window(choosing.window_id);
    crate::app::unregister_window(removing.window_id);
}

#[test]
fn unpolled_windows_keep_a_completed_filter_save_on_an_unrelated_edit() {
    let shared = crate::profiles::ProfileShared::detached();
    let mut state = AppState::new_in(&shared, None);
    let (saved, reply) = std::sync::mpsc::channel();
    let filters = "||saved.example^";
    let applied = shared.await_filter_write(String::new(), filters.into(), reply);
    saved.send(Ok(())).unwrap();
    state.set_confirm_quit(false);
    state.sync_shared_settings();
    assert_eq!(applied.try_recv().unwrap(), Ok(true));
    assert_eq!(state.settings.content_blocking.custom_filters, filters);
    assert!(!state.settings.confirm_quit);
}

#[test]
fn unpolled_windows_keep_completed_filters_in_the_active_shields_policy() {
    use crate::shields::Job;
    use std::sync::mpsc;
    use std::time::Duration;

    let mut desk = Desk::new();
    let services = desk.host.services(ProfileId::DEFAULT).unwrap();
    let shared = services.shared();
    let state = &mut desk.state;
    state.settings.content_blocking.lists.clear();
    shared.publish_settings(&state.settings);
    shared
        .shields
        .configure(services.lease(), &state.settings.content_blocking, false);
    let (hold, release) = mpsc::sync_channel(0);
    assert!(shared.shields.submit(Job::Barrier(hold)));
    let (saved, reply) = mpsc::channel();
    let filters = "||saved.example^";
    let applied = shared.await_filter_write(String::new(), filters.into(), reply);
    saved.send(Ok(())).unwrap();
    state.set_aggressive_shields(true);
    state.sync_shared_settings();
    let (done, ready) = mpsc::sync_channel(0);
    assert!(shared.shields.submit(Job::Barrier(done)));
    release.recv_timeout(Duration::from_secs(10)).unwrap();
    ready.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(applied.try_recv().unwrap(), Ok(true));
    let config = &state.settings.content_blocking;
    assert_eq!(config.custom_filters, filters);
    assert!(config.aggressive);
    let policy = shared.shields.policy(config, false);
    assert!(policy.enabled);
    let active = policy.filters().unwrap().to_str().unwrap();
    assert!(active.contains(filters));
}

/// Shares `groups` from the window's profile, as the dialog does.
fn share<const N: usize>(state: &mut AppState, groups: [SettingsGroup; N]) {
    state.edit_sharing();
    state.sharing_editor = Some(groups.into());
    state.save_sharing();
    assert_eq!(state.sharing_editor, None);
}

#[test]
fn sharing_starts_from_the_profile_on_screen_and_turning_it_off_restores_each() {
    let mut desk = Desk::new();
    desk.state.set_font("Green Sans");
    desk.state.set_page_zoom(120);
    desk.show(desk.office);
    desk.state.set_font("Purple Sans");
    desk.state.set_compact_tabs(true);
    let before = [desk.config(ProfileId::DEFAULT), desk.config(desk.work)];
    let mut other = AppState::new_window();
    assert_eq!(other.window_profile(), ProfileId::DEFAULT);

    share(
        &mut desk.state,
        [SettingsGroup::Appearance, SettingsGroup::Tabs],
    );
    assert!(other.sync_shared_settings());
    assert_eq!(other.settings.font, "Purple Sans");
    assert!(other.settings.compact_tabs);
    assert_eq!(other.settings.page_zoom, 120);

    // A change in either profile reaches both, and a setting of its own stays in its own.
    other.set_font("Orange Sans");
    other.set_page_zoom(150);
    assert!(desk.state.sync_shared_settings());
    assert_eq!(desk.state.settings.font, "Orange Sans");
    assert_eq!(desk.state.settings.page_zoom, 100);
    desk.state.set_archive_hours(12);
    desk.show(desk.personal);
    assert_eq!(desk.state.settings.font, "Orange Sans");
    assert_eq!(desk.state.settings.archive_hours, 0);

    // One made while sharing is on sees the shared settings over its own defaults.
    let late = desk.host.create("Study").unwrap();
    assert_eq!(desk.settings(late).font, "Orange Sans");
    assert!(!desk.config(late).contains("Orange Sans"));
    for profile in [ProfileId::DEFAULT, desk.work] {
        assert!(!desk.config(profile).contains("Orange Sans"));
    }

    desk.state.stop_sharing();
    other.sync_shared_settings();
    assert_eq!(other.settings.font, "Green Sans");
    assert!(!other.settings.compact_tabs);
    assert_eq!(other.settings.page_zoom, 150);
    desk.show(desk.office);
    assert_eq!(desk.state.settings.font, "Purple Sans");
    assert!(desk.state.settings.compact_tabs);
    assert_eq!(desk.settings(late), Settings::default());
    let after = [desk.config(ProfileId::DEFAULT), desk.config(desk.work)];
    let font = |config: &String| {
        config
            .lines()
            .find(|line| line.starts_with("font"))
            .map(str::to_owned)
    };
    assert!(font(&before[1]).is_some());
    assert_eq!(before.each_ref().map(font), after.each_ref().map(font));
    crate::app::unregister_window(other.window_id);
}

#[test]
fn editing_what_is_shared_keeps_shared_values_and_starts_new_groups_here() {
    let mut desk = Desk::new();
    desk.state.set_font("Green Sans");
    desk.state.set_compact_tabs(true);
    share(&mut desk.state, [SettingsGroup::Appearance]);
    desk.show(desk.office);
    desk.state.set_force_dark(true);

    share(
        &mut desk.state,
        [SettingsGroup::Appearance, SettingsGroup::Tabs],
    );
    desk.show(desk.personal);
    let settings = &desk.state.settings;
    assert_eq!(settings.font, "Green Sans");
    assert!(settings.force_dark && !settings.compact_tabs);

    share(&mut desk.state, [SettingsGroup::Tabs]);
    assert!(!desk.state.settings.force_dark);
    assert!(!desk.state.settings.compact_tabs);
    desk.state.stop_sharing();
    assert!(desk.state.settings.compact_tabs);
}

#[test]
fn shared_settings_outlive_a_restart_with_each_profiles_own_beneath() {
    let mut desk = Desk::new();
    desk.state.set_font("Green Sans");
    desk.show(desk.office);
    desk.state.set_font("Purple Sans");
    share(&mut desk.state, SettingsGroup::ALL);
    desk.config(desk.work);
    let work = desk.work;
    let paths = Paths::for_profile_root(desk.root.path());
    let root = std::mem::replace(&mut desk.root, tempfile::tempdir().unwrap());
    drop(desk);

    let host = crate::profiles::host(paths).unwrap();
    let mut state = AppState::new_window();
    assert_eq!(state.window_profile(), ProfileId::DEFAULT);
    assert_eq!(state.shared_groups(), SettingsGroup::ALL.into());
    assert_eq!(state.settings.font, "Purple Sans");
    state.stop_sharing();
    assert_eq!(state.settings.font, "Green Sans");
    let work = host.services(work).unwrap();
    let own = super::super::space_profiles::preferences(&work).0;
    assert_eq!(own.font, "Purple Sans");
    crate::app::unregister_window(state.window_id);
    drop(root);
}

/// Loads the configuration file again, as Reload and Reset do once their job is done.
fn finish_config_load(state: &mut AppState) {
    let storage = state.storage.clone().unwrap();
    storage.flush_on_close().unwrap();
    let loaded = storage
        .take_config_updates()
        .reloads
        .into_iter()
        .find_map(|(load, writes)| Some((load.ok()?, writes)));
    let (load, writes) = loaded.expect("a loaded configuration");
    state.apply_config_load(load, writes, &mut Tx::default());
}

#[test]
fn reloading_and_resetting_leave_shared_and_own_settings_apart() {
    let mut desk = Desk::new();
    desk.state.set_font("Green Sans");
    share(&mut desk.state, [SettingsGroup::Appearance]);
    desk.state.set_font("Orange Sans");

    let services = desk.host.services(ProfileId::DEFAULT).unwrap();
    let file = services.paths().config_file.clone();
    let config = desk.config(ProfileId::DEFAULT);
    assert!(config.contains("Green Sans"), "{config}");
    std::fs::write(&file, config.replace("Green Sans", "Pink Sans")).unwrap();
    desk.state.reload_configuration();
    finish_config_load(&mut desk.state);
    assert_eq!(desk.state.settings.font, "Orange Sans");
    desk.state.stop_sharing();
    assert_eq!(desk.state.settings.font, "Pink Sans");

    share(&mut desk.state, [SettingsGroup::Appearance]);
    desk.state.set_force_dark(true);
    desk.state.reset_settings();
    finish_config_load(&mut desk.state);
    assert!(!desk.state.settings.force_dark);
    assert!(!desk.settings(desk.work).force_dark);
    assert!(!desk.state.shared_groups().is_empty());
}

/// Resetting before there is anything to share must not count as choosing to share nothing, while
/// that choice itself outlives a reset.
#[test]
fn a_reset_leaves_the_choice_of_what_profiles_share_as_it_was() {
    for opted_out in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::for_profile_root(root.path());
        let file = paths.config_file.with_file_name("shared-settings.toml");
        let host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(None);
        if opted_out {
            state.stop_sharing();
            state.storage.as_ref().unwrap().flush_on_close().unwrap();
        }
        assert_eq!(file.exists(), opted_out);

        state.reset_settings();
        finish_config_load(&mut state);

        assert_eq!(file.exists(), opted_out);
        crate::app::unregister_window(state.window_id);
        drop(state);
        drop(host);
        let host = crate::profiles::host(paths).unwrap();
        let work = host.create("Work").unwrap();
        let shared = host.services(work).unwrap().shared().sharing().groups();
        if opted_out {
            assert!(shared.is_empty(), "{shared:?}");
        } else {
            assert_eq!(shared, SettingsGroup::BY_DEFAULT.into());
        }
    }
}

#[test]
fn a_new_profile_is_made_even_when_the_settings_it_shares_cannot_be_saved() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    let file = paths.config_file.with_file_name("shared-settings.toml");
    let host = crate::profiles::host(paths).unwrap();
    let mut state = AppState::new(None);
    std::fs::create_dir_all(&file).unwrap();

    let create = |state: &mut AppState, name: &str| {
        let tx = &mut Tx::default();
        state.open_space_editor(None, tx);
        state.pick_space_profile(None);
        state.spaces_ui.editor.as_mut().unwrap().name.text = name.into();
        state.save_space_editor(tx);
        assert!(
            state.spaces_ui.editor.is_none(),
            "nothing is left to submit again"
        );
    };
    let home = state.browser.active_space();
    create(&mut state, "Work");
    assert!(state.configuration_issue.is_some());
    let toast = &state.toasts.shown.last().unwrap().toast;
    assert_eq!(toast.detail, state.configuration_issue);
    let profiles = host.list().unwrap();
    assert_eq!(profiles.len(), 2);
    let work = profiles[1].clone();
    state.switch_space(home, &mut Tx::default());

    // The controls still change the profile they belong to.
    let dark = |id| {
        let services = host.services(id).unwrap();
        let (settings, _) = services.shared().settings(Settings::default());
        settings.force_dark
    };
    assert!(state.shared_groups().is_empty());
    state.set_force_dark(true);
    assert!(dark(ProfileId::DEFAULT));
    assert!(!dark(work.id));

    // Creating another separate Space retries sharing.
    std::fs::remove_dir(&file).unwrap();
    state.configuration_issue = None;
    create(&mut state, "Studio");
    assert_eq!(state.configuration_issue, None);
    assert_eq!(state.shared_groups(), SettingsGroup::BY_DEFAULT.into());
    assert!(dark(work.id));
    assert!(file.is_file());
    assert_eq!(host.list().unwrap().len(), 3);
    crate::app::unregister_window(state.window_id);
}

/// The accent and focus colours a window on the space on screen is drawn with.
fn drawn(state: &AppState) -> [elaris_ui::Color; 2] {
    let theme = crate::ui::theme::for_window(state, false);
    [theme.accent, theme.focus]
}

/// An accent saved before Customize replaced the choice.
fn set_accent(state: &mut AppState, accent: AccentColor) {
    let space = state.browser.active_space();
    state
        .browser
        .set_space_color(space, Some(accent.config_key().into()));
}

#[test]
fn spaces_of_one_profile_have_their_own_accents() {
    let mut desk = Desk::new();
    let reading = desk
        .state
        .browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    let plain = desk.state.accent();
    set_accent(&mut desk.state, AccentColor::Green);
    let green = drawn(&desk.state);
    desk.show(reading);
    assert_eq!(desk.state.accent(), plain, "an uncoloured space keeps it");
    set_accent(&mut desk.state, AccentColor::Pink);
    assert_eq!(desk.state.accent(), Accent::Named(AccentColor::Pink));
    assert_ne!(drawn(&desk.state), green);
    assert_eq!(
        desk.state.drawn_settings().accent(),
        Accent::Named(AccentColor::Pink)
    );

    desk.show(desk.office);
    assert_eq!(desk.state.accent(), plain);
    desk.show(desk.personal);
    assert_eq!(desk.state.accent(), Accent::Named(AccentColor::Green));
    assert_eq!(drawn(&desk.state), green);

    // A space's accent is no profile's setting.
    for profile in [ProfileId::DEFAULT, desk.work] {
        assert_eq!(desk.settings(profile).accent(), plain);
        assert!(!desk.config(profile).contains("green"));
    }

    let session = desk.state.session_snapshot();
    let bytes = elaris_session::encode(&[session], true).unwrap();
    let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.accent(), Accent::Named(AccentColor::Green));
    restored.browser.focus_space(reading);
    assert_eq!(restored.accent(), Accent::Named(AccentColor::Pink));
}

#[test]
fn changing_profiles_saves_a_grain_preview_to_its_original_profile() {
    use crate::ui::customize::Change;

    let mut desk = Desk::new();
    let office_config = desk.config(desk.work);
    let office = desk.settings(desk.work);
    desk.state.open_customize();
    desk.state.apply_customize(Change::PreviewNoise(72));

    // A foreground link can focus a space without going through switch_space.
    assert!(desk.state.browser.focus_space(desk.office));
    desk.state.follow_space_profile();
    desk.state.apply_customize(Change::FinishNoise);

    assert!(desk.state.customize.is_none());
    assert_eq!(desk.state.window_profile(), desk.work);
    assert_eq!(desk.state.settings.grain, office.grain);
    assert_eq!(desk.state.settings.grain_enabled, office.grain_enabled);
    assert_eq!(desk.config(desk.work), office_config);
    let personal = desk.settings(ProfileId::DEFAULT);
    assert!(personal.grain_enabled);
    assert_eq!(personal.grain, 72);
    assert!(desk.config(ProfileId::DEFAULT).contains("grain = 72"));
}

#[test]
fn switching_and_restoring_spaces_of_one_profile_keeps_distinct_mixes() {
    use crate::ui::customize::Change;
    use elaris_session::spaces::ThemeMode;

    let mut desk = Desk::new();
    let reading = desk
        .state
        .browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    desk.state.open_customize();
    desk.state.apply_customize(Change::Preset(3));
    desk.state.apply_customize(Change::Noise(0));
    let green = desk.state.space_theme().unwrap();
    desk.show(reading);
    assert!(desk.state.customize.is_none());
    assert_eq!(desk.state.space_theme(), None);
    desk.state.open_customize();
    desk.state.apply_customize(Change::Preset(6));
    desk.state.apply_customize(Change::Mode(ThemeMode::Dark));
    desk.state.apply_customize(Change::Intensity(85));
    let night = desk.state.space_theme().unwrap();
    assert_ne!(green, night);
    desk.show(desk.personal);
    assert_eq!(desk.state.space_theme(), Some(green));
    let bytes = elaris_session::encode(&[desk.state.session_snapshot()], true).unwrap();
    let session = elaris_session::decode(&bytes).unwrap().unwrap().remove(0);
    let mut restored = AppState::new(None);
    restored.restore_session(&session);
    assert_eq!(restored.space_theme(), Some(green));
    restored.switch_space(reading, &mut Tx::default());
    assert_eq!(restored.space_theme(), Some(night));
}

#[test]
fn space_themes_are_session_changes_not_shared_profile_settings() {
    let mut desk = Desk::sharing_by_default();
    let config = desk.config(ProfileId::DEFAULT);
    let theme = Some(elaris_session::spaces::SpaceTheme::default());
    let before = desk.state.browser.session_revision();
    desk.state.set_space_theme(theme);
    let changed = desk.state.browser.session_revision();
    assert_ne!(before, changed);
    desk.state.set_space_theme(theme);
    assert_eq!(changed, desk.state.browser.session_revision());
    assert_eq!(desk.config(ProfileId::DEFAULT), config);
    desk.show(desk.office);
    assert_eq!(desk.state.space_theme(), None);
    desk.state.set_space_theme(theme);
    desk.show(desk.personal);
    assert_eq!(desk.state.space_theme(), theme);
    desk.state.reset_settings();
    finish_config_load(&mut desk.state);
    assert_eq!(desk.state.space_theme(), None);
    desk.show(desk.office);
    assert_eq!(desk.state.space_theme(), theme);
    set_accent(&mut desk.state, AccentColor::Pink);
    assert_eq!(desk.state.space_theme(), None);
    assert_eq!(desk.state.accent(), Accent::Named(AccentColor::Pink));
}

#[test]
fn removing_a_space_accent_keeps_its_grain_in_both_windows() {
    let profile = crate::profiles::ProfileShared::detached();
    let mut settings = Settings::default();
    settings.set_accent_color(AccentColor::Orange);
    profile.publish_settings(&settings);
    let mut one = AppState::new_in(&profile, None);
    set_accent(&mut one, AccentColor::Green);
    let grain = Some(elaris_session::spaces::SpaceTheme {
        noise_only: true,
        noise: 37,
        glass: false,
        ..Default::default()
    });
    one.set_space_theme(grain);
    one.persist_session_if_changed();

    let mut two = AppState::new_in(&profile, None);
    assert!(two.has_removable_accent());
    two.remove_space_accent();
    two.persist_session_if_changed();
    one.sync_space_catalog();

    for window in [&one, &two] {
        assert_eq!(window.accent(), Accent::Named(AccentColor::Orange));
        assert_eq!(window.space_theme(), grain);
        assert!(!window.has_removable_accent());
    }
}

#[test]
fn an_accent_a_space_cannot_use_falls_back_to_the_profiles() {
    let mut desk = Desk::new();
    desk.state.settings.set_accent_color(AccentColor::Orange);
    let space = desk.personal;
    desk.state
        .browser
        .set_space_color(space, Some("#ff0000".into()));
    assert_eq!(desk.state.accent(), Accent::Named(AccentColor::Orange));
}

#[test]
fn resetting_settings_uncolours_the_profiles_spaces_only() {
    let mut desk = Desk::new();
    set_accent(&mut desk.state, AccentColor::Green);
    desk.show(desk.office);
    set_accent(&mut desk.state, AccentColor::Pink);
    desk.show(desk.personal);
    desk.state.reset_settings();
    finish_config_load(&mut desk.state);
    assert_eq!(desk.state.accent(), desk.state.settings.accent());
    desk.show(desk.office);
    assert_eq!(desk.state.accent(), Accent::Named(AccentColor::Pink));
}

#[test]
fn a_private_window_cannot_choose_what_profiles_share() {
    let mut desk = Desk::new();
    let mut private = AppState::new_private_window();
    private.edit_sharing();
    assert_eq!(private.sharing_editor, None);
    share(&mut desk.state, [SettingsGroup::Appearance]);
    private.stop_sharing();
    private.sharing_editor = Some(SettingsGroup::ALL.into());
    private.save_sharing();
    assert_eq!(
        desk.state.shared_groups(),
        [SettingsGroup::Appearance].into()
    );
    assert!(!private.can_set_spare_renderer());
    crate::app::unregister_window(private.window_id);
}

#[test]
fn a_shared_change_reaches_the_engine_from_another_profiles_window() {
    use crate::engine::{Command, Engine};
    let mut desk = Desk::new();
    let mut other = AppState::new_window();
    share(
        &mut desk.state,
        [SettingsGroup::Appearance, SettingsGroup::Performance],
    );
    other.sync_shared_settings();
    let (engine, fake) = Engine::fake();
    other.browser.connect(engine);
    desk.show(desk.office);
    fake.commands.try_iter().for_each(drop);

    assert!(desk.state.can_set_spare_renderer());
    desk.state.set_keep_spare_renderer(true);
    desk.state.set_force_dark(true);
    other.sync_shared_settings();
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(sent.contains(&Command::SetSpareRenderer(true)), "{sent:?}");
    assert!(
        sent.iter()
            .any(|command| matches!(command, Command::SetForceDark(true, _))),
        "{sent:?}"
    );

    other.stop_sharing();
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(sent.contains(&Command::SetSpareRenderer(false)), "{sent:?}");
    crate::app::unregister_window(other.window_id);
}

fn add_search_engine(state: &mut AppState, key: &str, url: &str) {
    let engine = CustomSearchEngine::new(key, key, url).unwrap();
    state.settings.custom_search_engines.push(engine);
    let change = SettingsChange::SearchEngines(state.settings.custom_search_engines.clone());
    state.save_setting(change);
}

/// Where a plain search for "cats" typed in the window goes.
fn searched(state: &mut AppState) -> String {
    state.open_omnibox(crate::omnibox::Mode::New);
    state.omnibox.input.replace_text("cats");
    state.submit_omnibox();
    assert_eq!(state.address_error, None);
    state.browser.active_tab().unwrap().url.clone()
}

fn offered(state: &mut AppState, space: elaris_session::spaces::SpaceId) -> Vec<String> {
    state.open_space_editor(Some(space), &mut Tx::default());
    let options = crate::ui::spaces::engine_options(state);
    state.close_space_editor();
    let options = options.into_iter();
    options
        .map(|(key, name)| format!("{}={name}", key.unwrap_or_default()))
        .collect()
}

#[test]
fn a_space_keeps_its_engine_when_the_shared_ones_have_the_same_key() {
    keeps_home_engine("localdocs");
}

#[test]
fn a_space_keeps_its_engine_when_the_shared_ones_lack_it() {
    keeps_home_engine("wiki");
}

/// Shares search from Work, whose one engine has `work_key`, while a space of Home searches with
/// Home's own "localdocs".
fn keeps_home_engine(work_key: &str) {
    const HOME: &str = "https://home.invalid/?q=cats";
    const WORK: &str = "https://work.invalid/?q=cats";
    let mut desk = Desk::new();
    add_search_engine(&mut desk.state, "localdocs", "https://home.invalid/?q=%s");
    let home = desk.state.browser.active_space();
    let plain = desk
        .state
        .browser
        .create_space("Plain", None, None, ProfileId::DEFAULT)
        .unwrap();
    desk.state
        .browser
        .set_space_search_engine(home, Some("localdocs".into()));
    desk.show(desk.office);
    add_search_engine(&mut desk.state, work_key, "https://work.invalid/?q=%s");
    desk.state.set_search_engine(SearchEngine::Custom(0));

    share(&mut desk.state, [SettingsGroup::Search]);

    assert_eq!(searched(&mut desk.state), WORK);
    let work_offers = offered(&mut desk.state, desk.office);
    assert_eq!(work_offers[0], format!("=Default ({work_key})"));
    assert!(work_offers.contains(&format!("{work_key}={work_key}")));
    if work_key == "wiki" {
        assert!(!work_offers.iter().any(|offer| offer.contains("localdocs")));
    }
    desk.show(home);
    assert_eq!(searched(&mut desk.state), HOME);
    // The space's own choice is edited from Work, whose settings the window has now.
    for shown in [desk.office, home] {
        desk.show(shown);
        let offers = offered(&mut desk.state, home);
        assert_eq!(offers[0], format!("=Default ({work_key})"));
        let same = offers.iter().filter(|offer| offer.contains("localdocs="));
        assert_eq!(same.count(), 1, "{offers:?}");
    }
    assert_eq!(desk.state.omnibox_engine_name(), "localdocs");
    let page = desk.state.browser.active_tab().unwrap().id();
    assert_eq!(desk.state.page_search_label(page), "localdocs");
    let found = desk.state.search_from_page(page, "cats").unwrap();
    assert_eq!(desk.state.browser.page(found).unwrap().url, HOME);
    // Saving the editor unchanged leaves the choice.
    desk.state.open_space_editor(Some(home), &mut Tx::default());
    desk.state.save_space_editor(&mut Tx::default());
    assert_eq!(searched(&mut desk.state), HOME);

    // A space of Home that chose nothing follows the shared default.
    desk.show(plain);
    assert_eq!(searched(&mut desk.state), WORK);
    desk.show(home);

    let session = desk.state.session_snapshot();
    desk.config(ProfileId::DEFAULT);
    desk.config(desk.work);
    let paths = Paths::for_profile_root(desk.root.path());
    let root = std::mem::replace(&mut desk.root, tempfile::tempdir().unwrap());
    drop(desk);
    std::fs::write(
        &paths.session_file,
        elaris_session::encode(&[session], true).unwrap(),
    )
    .unwrap();
    let host = crate::profiles::host(paths).unwrap();
    let mut opened = AppState::launch(host.services(ProfileId::DEFAULT).unwrap(), None);
    let state = &mut opened[0];
    assert!(state.shares_settings(SettingsGroup::Search));
    assert_eq!(searched(state), HOME);
    state.switch_space(plain, &mut Tx::default());
    assert_eq!(searched(state), WORK);
    for window in opened {
        crate::app::unregister_window(window.window_id);
    }
    drop(root);
}

#[test]
fn a_window_redraws_when_only_what_is_shared_changes() {
    let mut desk = Desk::new();
    desk.show(desk.office);
    let mut other = AppState::new_window();
    desk.show(desk.personal);
    let settings = other.settings.clone();

    share(&mut desk.state, [SettingsGroup::Performance]);
    assert!(other.sync_shared_settings());
    assert!(!other.sync_shared_settings());
    share(
        &mut desk.state,
        [SettingsGroup::Performance, SettingsGroup::Keyboard],
    );
    assert!(other.sync_shared_settings());
    desk.state.stop_sharing();
    assert!(other.sync_shared_settings());
    assert!(!other.sync_shared_settings());

    assert_eq!(other.settings, settings);
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_lone_window_of_another_profile_decides_on_the_spare_renderer_while_performance_is_shared() {
    use crate::engine::{Command, Engine};
    let mut desk = Desk::new();
    desk.show(desk.office);
    let (engine, fake) = Engine::fake();
    let owner = desk.state.engine_owner();
    desk.state.browser.connect(engine.owned_by(owner));
    let state = &mut desk.state;
    let sent = || {
        let commands = fake.commands.try_iter();
        commands
            .filter_map(|command| match command {
                Command::SetSpareRenderer(keep) => Some(keep),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    state.set_keep_spare_renderer(true);
    assert!(sent().is_empty(), "Work's own setting is not the app's");
    share(state, [SettingsGroup::Search]);
    assert!(sent().is_empty());
    share(state, [SettingsGroup::Search, SettingsGroup::Performance]);
    assert_eq!(sent(), [false]);
    state.set_keep_spare_renderer(true);
    assert_eq!(sent(), [true]);
    state.sync_engine_spare_renderer();
    assert_eq!(sent(), [true], "as when the engine starts");
    share(state, [SettingsGroup::Performance]);
    assert!(sent().is_empty());
    state.stop_sharing();
    assert_eq!(sent(), [false]);
}

/// A tab sent to the space of its profile goes where that profile puts new tabs, whatever the
/// profile the window leaves does.
#[test]
fn a_tab_sent_to_its_profiles_space_is_placed_by_that_profile() {
    use elaris_core::settings::{NewTabPosition, TabLayout};
    const URL: &str = "https://shop.example/";
    for copied in [false, true] {
        for (home, layout, first) in [
            (NewTabPosition::Bottom, TabLayout::Vertical, true),
            (NewTabPosition::Top, TabLayout::Horizontal, false),
        ] {
            let mut desk = Desk::new();
            let (work, office) = (desk.work, desk.office);
            desk.change_settings(ProfileId::DEFAULT, |own| own.new_tab_position = home);
            desk.change_settings(work, |own| {
                own.new_tab_position = NewTabPosition::Top;
                own.tab_layout = layout;
            });
            desk.state.sync_shared_settings();
            let browser = &mut desk.state.browser;
            browser.open_tab(URL).unwrap();
            let regular = TabSection::Regular;
            for url in ["https://one.example/", "https://two.example/"] {
                browser
                    .restore_tab_into(url, "", true, regular, office, work)
                    .unwrap();
            }

            let mut tx = Tx::default();
            desk.state.open_in_space(
                office,
                if copied { URL } else { "elaris://newtab" },
                &mut tx,
            );

            assert_eq!(desk.state.window_profile(), work);
            let opened = desk.state.browser.active_tab().unwrap();
            assert_eq!((opened.space(), opened.profile()), (office, work));
            let tabs = desk.state.browser.section_tabs(regular);
            let tabs: Vec<_> = tabs.map(crate::tab::Tab::id).collect();
            assert_eq!(tabs.len(), 3);
            let place = if first { 0 } else { 2 };
            assert_eq!(tabs[place], opened.id(), "{layout:?}, copied: {copied}");
        }
    }
}

/// A loaded tab of `profile` in the default profile's space, behind the others and unseen for
/// twenty minutes: past the idle limit of Maximum, but not of Balanced.
fn idle_tab(desk: &mut Desk, url: &str, profile: ProfileId, section: TabSection) -> TabId {
    let browser = &mut desk.state.browser;
    let tab = browser
        .restore_tab_into(url, "", true, section, desk.personal, profile)
        .unwrap();
    let page = browser.tab_mut(tab).unwrap();
    page.engine.pending_load = None;
    page.loading = false;
    page.last_seen = std::time::Instant::now() - std::time::Duration::from_secs(20 * 60);
    tab
}

fn sleeps(state: &AppState, tab: TabId) -> bool {
    let tab = state.browser.tab(tab).unwrap();
    tab.asleep || tab.engine.sleep_requested
}

#[test]
fn memory_saver_sleeps_each_tab_by_the_mode_of_its_own_profile() {
    for shown_office in [false, true] {
        for work_sleeps in [false, true] {
            let mut desk = Desk::new();
            let (engine, _fake) = crate::engine::Engine::fake();
            desk.state.browser.connect(engine);
            let front = desk.state.browser.open_tab("https://front.example/");
            let front = front.unwrap();
            let work = desk.work;
            let home_tab = idle_tab(
                &mut desk,
                "https://home.example/",
                ProfileId::DEFAULT,
                TabSection::Regular,
            );
            let work_tab = idle_tab(
                &mut desk,
                "https://work.example/",
                work,
                TabSection::Regular,
            );
            assert_eq!(desk.state.browser.active_tab().unwrap().id(), front);
            let (maximum, off) = if work_sleeps {
                (work, ProfileId::DEFAULT)
            } else {
                (ProfileId::DEFAULT, work)
            };
            desk.change_settings(maximum, |own| own.memory_saver = MemorySaver::Maximum);
            desk.change_settings(off, |own| own.memory_saver = MemorySaver::Off);
            if shown_office {
                desk.show(desk.office);
            }
            desk.state.sync_shared_settings();

            desk.state.poll_memory_saver(&mut Tx::default());
            assert_eq!(sleeps(&desk.state, work_tab), work_sleeps);
            assert_eq!(sleeps(&desk.state, home_tab), !work_sleeps);
        }
    }
}

#[test]
fn a_shared_memory_saver_mode_decides_for_the_tabs_of_every_profile() {
    let mut desk = Desk::new();
    let (engine, _fake) = crate::engine::Engine::fake();
    desk.state.browser.connect(engine);
    let front = desk.state.browser.open_tab("https://front.example/");
    let front = front.unwrap();
    let work = desk.work;
    let tab = idle_tab(
        &mut desk,
        "https://work.example/",
        work,
        TabSection::Regular,
    );
    assert_eq!(desk.state.browser.active_tab().unwrap().id(), front);
    desk.change_settings(work, |own| own.memory_saver = MemorySaver::Maximum);
    desk.state.set_memory_saver(MemorySaver::Off);
    share(&mut desk.state, [SettingsGroup::Performance]);
    assert_eq!(desk.state.memory_saver_of(work), MemorySaver::Off);
    desk.state.poll_memory_saver(&mut Tx::default());
    assert!(!sleeps(&desk.state, tab));

    // Its own mode is back at the next check.
    desk.state.stop_sharing();
    assert_eq!(desk.state.memory_saver_of(work), MemorySaver::Maximum);
    desk.state.poll_memory_saver(&mut Tx::default());
    assert!(sleeps(&desk.state, tab));
}

#[test]
fn a_tab_is_kept_awake_by_the_choices_of_its_own_profile() {
    const KEPT: &str = "https://kept.example/";
    const CHAT: &str = "https://chat.example/";
    // Past the idle limit of Balanced too, so only the choices below keep a tab awake.
    let idle = std::time::Duration::from_secs(40 * 60);
    for shown_office in [false, true] {
        let mut desk = Desk::new();
        let (engine, _fake) = crate::engine::Engine::fake();
        desk.state.browser.connect(engine);
        let front = desk.state.browser.open_tab("https://front.example/");
        let front = front.unwrap();
        let work = desk.work;
        let mut open = |url, section| {
            [ProfileId::DEFAULT, work].map(|profile| {
                let tab = idle_tab(&mut desk, url, profile, section);
                let page = desk.state.browser.tab_mut(tab).unwrap();
                page.last_seen = std::time::Instant::now() - idle;
                tab
            })
        };
        let kept = open(KEPT, TabSection::Regular);
        let chat = open(CHAT, TabSection::Regular);
        let plain = open("https://plain.example/", TabSection::Regular);
        let favourite = open("https://mail.example/", TabSection::Favourite);
        assert_eq!(desk.state.browser.active_tab().unwrap().id(), front);
        desk.change_settings(ProfileId::DEFAULT, |own| {
            own.memory_saver = MemorySaver::Maximum;
        });
        desk.change_settings(work, |own| {
            own.keep_awake_sites = vec!["kept.example".into()];
            own.memory_saver = MemorySaver::Balanced;
        });
        let services = desk.host.services(work).unwrap();
        services.shared().decide_permissions(
            "https://chat.example",
            &[PermissionKind::Notifications],
            |store| {
                store.set(
                    "https://chat.example",
                    PermissionKind::Notifications,
                    PermissionState::Allow,
                );
            },
        );
        if shown_office {
            desk.show(desk.office);
        }
        desk.state.sync_shared_settings();
        desk.state.sync_shared_permissions();

        for (tabs, reason) in [
            (kept, AwakeReason::KeepAwakeSite),
            (chat, AwakeReason::Notifications),
            (favourite, AwakeReason::Favourite),
        ] {
            let awake = tabs.map(|tab| {
                let tab = desk.state.browser.tab(tab).unwrap();
                desk.state.awake_reasons(tab).contains(&reason)
            });
            assert_eq!(awake, [false, true], "{reason:?}");
        }

        desk.state.poll_memory_saver(&mut Tx::default());
        let asleep = |tabs: [TabId; 2]| tabs.map(|tab| sleeps(&desk.state, tab));
        assert_eq!(asleep(plain), [true, true]);
        assert_eq!(asleep(kept), [true, false]);
        assert_eq!(asleep(chat), [true, false]);
    }
}
