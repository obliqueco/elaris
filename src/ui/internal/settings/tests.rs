// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::permissions::{PermissionKind, PermissionState};
use elaris_ui::{Env, Runtime};

use super::search::search;
use super::{CATEGORIES, KEYBOARD_CATEGORY, SCROLL};
use crate::app::AppState;

fn runtime(state: AppState) -> Runtime<AppState> {
    runtime_sized(state, (1280.0, 860.0))
}

fn runtime_sized(state: AppState, size: (f32, f32)) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, size, Env::new(false, 1.0));
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    runtime
}

fn settings_state(category: &'static str) -> AppState {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category(category);
    state
}

#[test]
fn containers_are_opt_in_and_searchable_without_exposing_management() {
    let mut state = settings_state("settings-experimental");
    state.profile_directory = two_profiles().1;
    let mut ui = runtime(state);
    let hits = search("containers", &ui.state, CATEGORIES);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].category, "settings-experimental");
    assert!(!ui.state.settings.containers_enabled);
    for enabled in [true, false] {
        click(&mut ui, "page-switch-0-enable-containers");
        assert_eq!(ui.state.settings.containers_enabled, enabled);
        assert_eq!((super::profiles::CONTAINERS.visible)(&ui.state), enabled);
    }
}

#[test]
fn spacing_aligns_switches_and_dialog_actions() {
    let dir = tempfile::tempdir().unwrap();
    let _host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    use crate::ui::theme;
    use elaris_ui::tok::space;

    for width in [640.0, 1280.0] {
        let mut ui = runtime_sized(settings_state("settings-general"), (width, 1200.0));
        let mut trailing = None;
        for key in [
            "setting-confirm-quit",
            "setting-ask-download-location",
            "setting-hide-idle-downloads",
        ] {
            let [x, y, w, h] = rect(&ui, key).unwrap();
            let [sx, sy, sw, sh] = ui
                .elements()
                .into_iter()
                .find(|e| {
                    e.key.as_deref() == Some("control")
                        && !e.exiting
                        && (y..y + h).contains(&e.rect[1])
                })
                .unwrap_or_else(|| panic!("no switch in {key}"))
                .rect;
            assert!((sx + sw - x - w).abs() <= 1.0, "{key}");
            assert!((sy + sh / 2.0 - y - h / 2.0).abs() <= 1.0, "{key}");
            assert!((sx - *trailing.get_or_insert(sx)).abs() <= 1.0, "{key}");
        }
        ui.update(|state, _| state.edit_container(state.window_profile(), None));
        for _ in 0..30 {
            ui.frame(0.016);
        }
        let [x, y, w, h] = rect(&ui, "container-cancel").unwrap();
        let [sx, sy, sw, sh] = rect(&ui, "container-save").unwrap();
        let [left, _, width, _] = rect(&ui, "container-editor").unwrap();
        assert!(x >= left && sx + sw <= left + width + 1.0);
        assert_eq!((y, h, sh), (sy, theme::FIELD_HEIGHT, theme::FIELD_HEIGHT));
        assert!((sx - x - w - space::S2).abs() <= 1.0);
    }
}

fn keys(runtime: &Runtime<AppState>) -> Vec<String> {
    runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting)
        .filter_map(|element| element.key)
        .collect()
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .map(|element| element.rect)
}

fn click(runtime: &mut Runtime<AppState>, key: &str) {
    let [x, y, width, height] = rect(runtime, key).unwrap_or_else(|| panic!("no {key}"));
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    for _ in 0..10 {
        runtime.frame(0.016);
    }
}

/// The key of the row labelled `label` among the menu rows whose keys start with `rows`.
fn menu_row(runtime: &Runtime<AppState>, rows: &str, label: &str) -> String {
    runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting && element.label.as_deref() == Some(label))
        .find_map(|element| element.key.filter(|key| key.starts_with(rows)))
        .unwrap_or_else(|| panic!("no {label} in {rows}"))
}

#[test]
fn compact_categories_have_readable_labels_and_reachable_targets() {
    for width in [640.0, 720.0, 980.0] {
        let ui = runtime_sized(settings_state("settings-general"), (width, 860.0));
        let [x, _, w, _] = rect(&ui, "settings-strip").unwrap();
        let elements = ui.elements();
        for category in CATEGORIES {
            let key = format!("{}-nav", category.nav.key);
            let [left, _, width, _] = rect(&ui, &key).unwrap();
            let title = format!("{key}-title");
            let label = elements
                .iter()
                .find(|e| e.key.as_deref() == Some(&title))
                .unwrap();
            assert_eq!(label.text.as_deref(), Some(category.nav.short));
            assert!(left >= x && left + width <= x + w + 1.0, "{key}");
            assert!(
                !label.text_cut && label.text_size.unwrap()[0] <= width,
                "{key}"
            );
        }
    }
}

#[test]
fn global_privacy_control_is_searchable_independent_of_shields_and_read_only_in_private() {
    let mut state = settings_state("settings-privacy");
    state.settings.content_blocking.enabled = false;
    let ui = runtime(state);
    let key = "page-switch-0-global-privacy-control";
    let hit = search("gpc", &ui.state, CATEGORIES).remove(0);
    assert_eq!(hit.target, "setting-global-privacy-control");
    assert!(ui.state.global_privacy_control());
    assert!(rect(&ui, key).is_some());
    let private = runtime(AppState::new_private_window_with_url(
        "elaris://settings/privacy",
    ));
    assert!(rect(&private, &hit.target).is_some());
    assert!(rect(&private, key).is_none());
    assert!(private.state.global_privacy_control());
}

#[test]
fn shields_ad_sources_are_individually_selectable_in_settings() {
    use elaris_core::context::ProfileId;
    use elaris_core::paths::Paths;
    use elaris_core::settings::{AdSource, ContentBlockList};
    use std::collections::BTreeSet;

    let home = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(Paths::for_profile_root(home.path())).unwrap();
    let services = host.services(ProfileId::DEFAULT).unwrap();
    let mut ui = runtime(settings_state("settings-privacy"));
    let press = |ui: &mut Runtime<AppState>, key: &str| {
        ui.update(|_, tx| tx.scroll_center_in_instant(SCROLL, key));
        ui.frame(0.016);
        click(ui, key);
    };
    let sources = "setting-ad-sources";
    assert_eq!(search("ublock", &ui.state, CATEGORIES)[0].target, sources);
    assert!(rect(&ui, "jump-settings-section-What to block").is_some());
    assert!(rect(&ui, "jump-settings-section-Filter lists").is_some());
    let count = |ui: &Runtime<AppState>, status: &str| {
        ui.elements()
            .iter()
            .filter(|e| !e.exiting && e.text.as_deref() == Some(status))
            .count()
    };
    assert_eq!(count(&ui, "Selected · Not loaded"), 4);
    ui.update(|state, _| {
        state.shields.loaded_ads.insert(AdSource::Brave, 5);
    });
    for source in ["easylist", "ublock", "urlhaus"] {
        press(&mut ui, &format!("ad-{source}"));
    }
    let brave = BTreeSet::from([AdSource::Brave]);
    assert_eq!(ui.state.settings.content_blocking.ad_sources, brave);
    assert_eq!(count(&ui, "5 lists loaded"), 1);
    assert_eq!(count(&ui, "Off for Ads"), 3);
    let ads = "page-switch-0-easyList";
    press(&mut ui, ads);
    assert!(rect(&ui, sources).is_none());
    press(&mut ui, ads);
    assert!(rect(&ui, sources).is_some());
    services.storage().flush_on_close().unwrap();
    let saved = elaris_core::config::load_or_create(&services.paths().config_file).unwrap();
    let saved = saved.settings.content_blocking;
    assert_eq!(saved.ad_sources, brave);
    assert!(saved.lists.contains(&ContentBlockList::EasyPrivacy));
    crate::app::unregister_window(ui.state.window_id);
    drop((ui, services, host));

    let _restart = crate::profiles::host(Paths::for_profile_root(home.path())).unwrap();
    let mut ui = runtime(settings_state("settings-privacy"));
    assert_eq!(ui.state.settings.content_blocking.ad_sources, brave);
    let mut private = AppState::new_private_window_with_url("elaris://settings/privacy");
    private.restore_ad_sources();
    private.set_ad_source(AdSource::Brave, false);
    assert_eq!(private.settings.content_blocking.ad_sources, brave);
    assert!(search("ublock", &private, CATEGORIES).is_empty());
    let private = runtime(private);
    assert!(rect(&private, sources).is_none());
    press(&mut ui, "ad-brave");
    assert!(ui.state.settings.content_blocking.ad_sources.is_empty());
    press(&mut ui, "restore-ad-sources");
    assert_eq!(
        ui.state.settings.content_blocking.ad_sources,
        AdSource::ALL.into()
    );
    crate::app::unregister_window(private.state.window_id);
    crate::app::unregister_window(ui.state.window_id);
}

#[test]
fn privacy_exposes_filter_matches_and_only_clears_on_quit_by_choice() {
    let mut ui = runtime(settings_state("settings-privacy"));
    let saved = ui.state.settings.clear_on_quit.clone();
    let hit = search("cookie banners", &ui.state, CATEGORIES).remove(0);
    assert_eq!(hit.target, "setting-easyListCookie");
    assert!(rect(&ui, &hit.target).is_some());
    assert!(saved.is_empty());
    let history = "clear-on-quit-history";
    assert!(rect(&ui, history).is_some());
    click(&mut ui, history);
    assert_eq!(
        ui.state.settings.clear_on_quit,
        [elaris_core::settings::BrowsingDataKind::History].into()
    );
    click(&mut ui, history);
    assert_eq!(ui.state.settings.clear_on_quit, saved);
}

#[test]
fn the_vertical_new_tab_choice_survives_layout_changes_and_a_restart() {
    use elaris_core::context::ProfileId;
    use elaris_core::settings::NewTabTarget;

    let dir = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(dir.path());
    let host = crate::profiles::host(paths.clone()).unwrap();
    let mut ui = runtime(settings_state("settings-layout"));
    let field = "setting-new-tab-opens";
    assert_eq!(ui.state.settings.new_tab_opens, NewTabTarget::CommandBar);
    assert_eq!(
        search("new tab page", &ui.state, CATEGORIES)[0].target,
        field
    );
    choose_segment(&mut ui, "new-tab-opens", 1);
    assert_eq!(ui.state.settings.new_tab_opens, NewTabTarget::Page);
    press_key(&mut ui, elaris_ui::Key::Left);
    assert_eq!(ui.state.settings.new_tab_opens, NewTabTarget::CommandBar);
    press_key(&mut ui, elaris_ui::Key::Right);
    assert_eq!(ui.state.settings.new_tab_opens, NewTabTarget::Page);
    choose_segment(&mut ui, "browser-layout", 1);
    assert!(rect(&ui, field).is_none());
    assert!(
        search("new tab page", &ui.state, CATEGORIES)
            .iter()
            .all(|hit| hit.target != field)
    );
    choose_segment(&mut ui, "browser-layout", 0);
    assert!(rect(&ui, field).is_some());
    assert_eq!(ui.state.settings.new_tab_opens, NewTabTarget::Page);
    host.services(ProfileId::DEFAULT)
        .unwrap()
        .storage()
        .flush_on_close()
        .unwrap();
    crate::app::unregister_window(ui.state.window_id);
    drop((ui, host));

    let _host = crate::profiles::host(paths).unwrap();
    let restored = AppState::new(None);
    assert_eq!(restored.settings.new_tab_opens, NewTabTarget::Page);
    crate::app::unregister_window(restored.window_id);
}

fn choose_segment(ui: &mut Runtime<AppState>, row: &str, index: usize) {
    let key = format!("setting-{row}");
    ui.update(|_, tx| tx.scroll_center_in_instant(SCROLL, key.clone()));
    ui.frame(0.0);
    let [x, y, w, h] = ui.presented(&format!("{key}/segment{index}")).unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    for _ in 0..30 {
        ui.frame(0.016);
    }
}

#[test]
fn resetting_a_site_clears_its_permissions_zoom_and_dark_mode_only() {
    let mut state = AppState::new(None);
    state.save_permission_choice(
        "https://example.com".into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    state.save_permission_choice(
        "https://other.test".into(),
        PermissionKind::Camera,
        PermissionState::Block,
    );
    state
        .settings
        .site_zoom
        .insert("https://example.com".into(), 125);
    state.settings.site_force_dark.insert(
        "example.com".into(),
        elaris_core::settings::SiteForceDark::ForceOn,
    );

    state.reset_site_exceptions("example.com");

    let remaining: Vec<_> = state
        .site_exceptions()
        .into_iter()
        .map(|site| site.host)
        .collect();
    assert_eq!(remaining, ["other.test"]);
}

#[test]
fn a_zoom_saved_under_another_default_is_listed_only_while_it_differs() {
    let listed = |state: &AppState| -> Vec<_> {
        state
            .site_exceptions()
            .into_iter()
            .map(|site| (site.host, site.notes))
            .collect()
    };
    let mut state = AppState::new(None);
    let id = state.browser.open_tab("https://example.com/").unwrap();
    state.browser.tab_mut(id).unwrap().committed_url = "https://example.com/".into();
    state.set_page_zoom(110);
    state.change_page_zoom(id, -10);
    let zoomed = [("example.com".to_owned(), vec!["Zoom 100%".to_owned()])];
    assert_eq!(listed(&state), zoomed);

    state.set_page_zoom(100);
    assert_eq!(listed(&state), []);
    // The choice is kept for when the default moves away again.
    state.set_page_zoom(110);
    assert_eq!(listed(&state), zoomed);

    state.set_page_zoom(100);
    state.save_permission_choice(
        "https://example.com".into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    );
    assert_eq!(
        listed(&state),
        [("example.com".to_owned(), vec!["Camera allowed".to_owned()])]
    );
    state.reset_site_exceptions("example.com");
    assert!(listed(&state).is_empty());
    assert!(state.settings.site_zoom.is_empty());
}

#[test]
fn resetting_settings_closes_the_confirmation() {
    let mut state = AppState::new(None);
    state.settings_reset_confirm = true;
    state.reset_settings();
    assert!(!state.settings_reset_confirm);
}

#[test]
#[ignore = "manual settings search timing"]
fn settings_search_timing() {
    let state = settings_state("settings-general");
    let queries = [
        "z",
        "zoom",
        "clear data",
        "shortcut",
        "reopen closed tab",
        "zzzz",
    ];
    let start = std::time::Instant::now();
    for query in queries.into_iter().cycle().take(6000) {
        std::hint::black_box(search(query, &state, CATEGORIES));
    }
    eprintln!("Mean settings query time {:?}", start.elapsed() / 6000);
}

fn show_tab(ui: &mut Runtime<AppState>, tab: crate::tab::TabId) {
    ui.update(|state, _| state.activate(tab));
    ui.frame(0.016);
}

fn scroll_settings(ui: &mut Runtime<AppState>, key: &str) {
    ui.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, 280.0));
    ui.frame(0.016);
    assert!(rect(ui, key).unwrap()[1] < rect(ui, SCROLL).unwrap()[1]);
}

#[test]
fn switching_tabs_keeps_the_same_search_but_does_not_undo_clearing_it() {
    let mut state = settings_state(KEYBOARD_CATEGORY);
    let settings = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("elaris://history").unwrap();
    state.settings_search.replace_text("tab");
    let mut ui = runtime_sized(state, (700.0, 640.0));
    let top = rect(&ui, SCROLL).unwrap()[1];
    let results = "settings-search-results";
    scroll_settings(&mut ui, results);
    let scrolled = rect(&ui, results).unwrap()[1];
    show_tab(&mut ui, other);
    show_tab(&mut ui, settings);
    assert!((rect(&ui, results).unwrap()[1] - scrolled).abs() < 0.5);
    click(&mut ui, "settings-clear-search");
    show_tab(&mut ui, other);
    show_tab(&mut ui, settings);
    assert!(rect(&ui, KEYBOARD_CATEGORY).unwrap()[1] >= top);
}

#[test]
fn bookmark_import_returns_an_adjacent_settings_pane_to_the_top() {
    let mut state = settings_state("settings-bookmarks");
    let settings = state.browser.active_tab().unwrap().id();
    let bookmarks = state.browser.open_tab("elaris://bookmarks").unwrap();
    state.place_split_tab(bookmarks, 1);
    let mut ui = runtime_sized(state, (1440.0, 600.0));
    let top = rect(&ui, SCROLL).unwrap()[1];
    ui.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, 1.0e6));
    ui.frame(0.016);
    assert!(rect(&ui, "settings-bookmarks").unwrap()[1] < top);

    click(&mut ui, "bookmarks-import");
    assert_eq!(ui.state.browser.active_tab().unwrap().id(), settings);
    assert!(rect(&ui, "settings-bookmarks").unwrap()[1] >= top);
}

#[test]
fn clearing_search_returns_to_the_original_page() {
    let mut state = settings_state("settings-layout");
    state.settings_search.text = "zzz".into();
    let mut runtime = runtime(state);
    click(&mut runtime, "settings-clear-search");
    assert!(rect(&runtime, "settings-layout").is_some());
    assert!(rect(&runtime, "settings-clear-search").is_none());
}

/// The profiles a registry holds, as a window reads them: the default and one more.
fn two_profiles() -> (tempfile::TempDir, Vec<elaris_core::profiles::ProfileInfo>) {
    let dir = tempfile::tempdir().unwrap();
    let registry = elaris_core::profiles::ProfileRegistry::open(
        elaris_core::paths::Paths::for_profile_root(dir.path()),
    )
    .unwrap();
    registry.create("Work").unwrap();
    let listed = registry.list().unwrap();
    (dir, listed)
}

#[test]
fn a_space_can_change_its_container_from_general_settings() {
    let dir = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
    let lease = host
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap()
        .lease();
    let work = lease.create_container("Work", "blue").unwrap();
    let mut state = settings_state("settings-general");
    state.sync_profile_directory();
    state.settings.containers_enabled = true;
    let key = format!("space-row-{}-actions", state.browser.active_space().raw());
    let mut ui = runtime(state);
    ui.update(|_, tx| tx.scroll_into_view(key.clone()));
    ui.settle_all();
    click(&mut ui, &key);
    let rows =
        crate::ui::components::menu::open_submenu(&mut ui, &format!("{key}-menu"), "Container");
    ui.frame(1.0);
    let choice = menu_row(&ui, &rows, "Work");
    click(&mut ui, &choice);
    if ui.presented("space-reload-question").is_some() {
        click(&mut ui, "space-cancel");
    }
    assert_eq!(ui.state.browser.space_container(), Some(work));
    assert!(ui.state.spaces_ui.editor.is_none());
    crate::app::unregister_window(ui.state.window_id);
}

#[test]
fn other_containers_offer_a_space_and_require_confirmation_to_erase() {
    let (_dir, listed) = two_profiles();
    let other = listed[1].id.raw();
    let mut state = settings_state("settings-general");
    state.profile_directory = listed;
    state.settings.containers_enabled = true;
    let mut ui = runtime(state);
    let row = format!("container-{other}-1");
    let open = keys(&ui);
    assert!(open.contains(&format!("{row}-make-space")));
    assert!(!open.contains(&"container-delete-confirm".to_owned()));
    assert!(!open.contains(&"setting-share-settings".to_owned()));
    let delete = format!("{row}-delete");
    ui.update(|_, tx| tx.scroll_into_view(delete.clone()));
    for _ in 0..30 {
        ui.frame(0.016);
    }
    click(&mut ui, &delete);
    assert!(rect(&ui, "container-delete-confirm").is_some());
    assert_eq!(ui.state.container_delete.unwrap().0.raw(), other);
}

#[test]
#[ignore = "binds the process-wide profile host, run alone"]
fn space_editor_round_trip_from_settings() {
    for dark in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let host =
            crate::profiles::host(elaris_core::paths::Paths::for_profile_root(dir.path())).unwrap();
        let state = settings_state("settings-general");
        let mut ui = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::new(dark, 1.0));
        ui.frame(0.016);
        ui.update(|_, tx| tx.scroll_into_view("space-create"));
        for _ in 0..30 {
            ui.frame(0.016);
        }
        click(&mut ui, "space-create");
        click(&mut ui, "space-name");
        ui.paste("Work");
        click(&mut ui, "space-separate-profile");
        assert_eq!(host.list().unwrap().len(), 1);
        click(&mut ui, "space-save");
        let work = host.list().unwrap().pop().unwrap();
        assert_eq!(work.name, "Work");
        assert_eq!(ui.state.browser.active_profile(), work.id);
        assert!(ui.state.spaces_ui.editor.is_none());
        crate::app::unregister_window(ui.state.window_id);
    }
}

fn press_key(ui: &mut Runtime<AppState>, key: elaris_ui::Key) {
    ui.key(elaris_ui::KeyEvent {
        key,
        mods: Default::default(),
    });
    for _ in 0..30 {
        ui.frame(0.016);
    }
}

#[test]
fn page_blur_tracks_hidden_content_at_each_edge() {
    use elaris_ui::render::{Kind, unpack_fade};

    let mut ui = runtime_sized(settings_state("settings-general"), (1100.0, 700.0));
    let check = |ui: &mut Runtime<AppState>, offset, top, bottom| {
        ui.update(|_, tx| tx.scroll_to_instant(SCROLL, 0.0, offset));
        ui.frame(0.016);
        let [x, y, width, height] = rect(ui, SCROLL).unwrap();
        let mut edges = [0.0_f32; 2];
        for blur in ui
            .instances
            .iter()
            .filter(|i| i.kind() == Some(Kind::BackdropBlur))
        {
            let fade = unpack_fade(blur.fade).0;
            let radius = -(crate::ui::theme::PAGE_SECTION_RADIUS - 1.0);
            if fade[3] > fade[1] && blur.rect[1] == y + 1.0 {
                assert_eq!(blur.radii, [radius, radius, 0.0, 0.0]);
                edges[0] = edges[0].max(blur.fill[3]);
            }
            if fade[1] > fade[3] && (blur.rect[1] + blur.rect[3] - y - height + 1.0).abs() < 0.5 {
                assert_eq!(blur.radii, [0.0, 0.0, radius, radius]);
                assert_eq!([blur.rect[0], blur.rect[2]], [x + 1.0, width - 2.0]);
                edges[1] = edges[1].max(blur.fill[3]);
            }
        }
        assert_eq!(edges, [top, bottom], "at offset {offset}");
    };
    check(&mut ui, 0.0, 0.0, 1.0);
    check(&mut ui, 6.0, 0.5, 1.0);
    check(&mut ui, 80.0, 1.0, 1.0);
    check(&mut ui, 1.0e6, 1.0, 0.0);
    check(&mut ui, 0.0, 0.0, 1.0);

    ui.set_system_reduced_transparency(true);
    check(&mut ui, 80.0, 0.0, 0.0);
    ui.set_system_reduced_transparency(false);
    ui.set_viewport((1100.0, 1600.0), 1.0);
    ui.frame(1.0);
    check(&mut ui, 0.0, 0.0, 0.0);
}
