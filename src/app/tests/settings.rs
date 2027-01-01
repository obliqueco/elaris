// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::settings::{BrowsingDataKind, ContentBlockList, DownloadDirectory};
use std::collections::BTreeSet;

fn ripple_window(state: AppState) -> elaris_ui::Runtime<AppState> {
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::ui::press_ripple::advance);
    settle(&mut runtime);
    runtime
}

fn click_category(runtime: &mut elaris_ui::Runtime<AppState>, key: &str) {
    let [x, y, w, h] = runtime.presented(key).unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

#[test]
fn settings_press_ripples_restart_independently_and_expire_off_page() {
    let mut state = AppState::new(Some("elaris://settings"));
    let settings = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("elaris://history").unwrap();
    let mut runtime = ripple_window(state);
    click_category(&mut runtime, "settings-privacy-nav");
    runtime.frame(0.18);
    click_category(&mut runtime, "settings-privacy-nav");
    assert_eq!(runtime.state.press_ripples.len(), 2);
    let first = runtime.state.press_ripples[0].id;
    let second = runtime.state.press_ripples[1].id;
    let scale = |id| {
        runtime
            .presented_pose(&format!("press-ripple-{id}"))
            .unwrap()
            .scale()
    };
    assert!(scale(first) > scale(second));
    runtime.update(|state, _| state.activate(other));
    runtime.frame(0.26);
    assert_eq!(runtime.state.press_ripples.len(), 1);
    assert_eq!(runtime.state.press_ripples[0].id, second);
    runtime.frame(0.18);
    assert!(runtime.state.press_ripples.is_empty());

    runtime.set_system_reduced_motion(true);
    runtime.update(|state, _| state.activate(settings));
    runtime.frame(0.0);
    click_category(&mut runtime, "settings-general-nav");
    assert_eq!(runtime.state.settings_category(), "settings-general");
    assert!(runtime.state.press_ripples.is_empty());
}

fn download_replies(fake: &crate::engine::FakeEngine) -> Vec<(TabId, u64, Option<PathBuf>)> {
    use crate::engine::{Command, ViewCommand};

    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(
                tab,
                ViewCommand::ReplyToDownload {
                    request_id,
                    destination,
                    ..
                },
            ) => Some((tab, request_id, destination)),
            _ => None,
        })
        .collect()
}

#[test]
fn page_downloads_ask_one_at_a_time_and_keep_the_profile_folder() {
    use crate::engine::Update;

    let (mut ui, fake) = page_undo::window();
    ui.poll = Some(crate::app::poll);
    let folder = std::env::temp_dir().join("profile-downloads");
    ui.update(|state, _| {
        state.set_download_directory(DownloadDirectory::Custom(folder.clone()));
        state.set_ask_download_location(true);
    });
    let tab = ui.state.browser.active_tab().unwrap().id();
    for (request, name) in [(1, "../paper.pdf"), (2, "notes.txt")] {
        fake.updates
            .send(Update::DownloadPrompt(tab, request, name.into()))
            .unwrap();
    }
    settle(&mut ui);
    let (kind, options) = ui.file_dialog().unwrap();
    assert_eq!(kind, elaris_ui::FileDialogKind::Save);
    assert_eq!(options.file_name.as_deref(), Some("paper.pdf"));
    assert_eq!(options.directory.as_ref(), Some(&folder));
    assert!(download_replies(&fake).is_empty());
    ui.resolve_file_dialog(None).unwrap();
    settle(&mut ui);
    assert_eq!(download_replies(&fake), [(tab, 1, None)]);
    assert_eq!(
        ui.file_dialog().unwrap().1.file_name.as_deref(),
        Some("notes.txt")
    );
    let file = PathBuf::from("/tmp/elsewhere/renamed.txt");
    ui.resolve_file_dialog(Some(file.clone())).unwrap();
    settle(&mut ui);
    assert_eq!(download_replies(&fake), [(tab, 2, Some(file))]);
    assert!(ui.file_dialog().is_none());
    assert_eq!(ui.state.download_directory(), folder);
}

#[test]
fn a_queued_save_dialog_follows_the_tab_after_a_move_or_rollback() {
    use crate::engine::{Engine, Update};

    for rollback in [false, true] {
        let (engine, fake) = Engine::fake();
        let [mut source, mut destination] = ["one.example", "two.example"].map(|url| {
            let mut state = AppState::new(Some(url));
            state.browser.connect(engine.clone());
            let mut ui = elaris_ui::Runtime::new(
                state,
                crate::ui::view,
                (960.0, 640.0),
                elaris_ui::Env::new(false, 1.0),
            );
            // Drive the handoff explicitly, independent of native drag focus.
            ui.poll = Some(|state, _, tx| {
                let mut polled = state.browser.poll();
                state.poll_download_prompts(&mut polled, tx);
                polled.changed
            });
            ui
        });
        let moved = source.state.browser.active_tab().unwrap().id();
        let stays = source.state.browser.open_tab("stays.example").unwrap();
        for (tab, request, name) in [(stays, 1, "first.txt"), (moved, 2, "second.pdf")] {
            fake.updates
                .send(Update::DownloadPrompt(tab, request, name.into()))
                .unwrap();
        }
        settle(&mut source);
        assert_eq!(
            source.file_dialog().unwrap().1.file_name.as_deref(),
            Some("first.txt")
        );

        destination.state.workers_started = true;
        crate::app::transfer::tests::request(&source.state, &destination.state, &[moved], 0);
        let tx = &mut Tx::default();
        assert!(destination.state.advance_tab_transfer(tx));
        assert!(source.state.advance_tab_transfer(tx));
        // The first dialog closes while neither window owns the moving tab.
        source.resolve_file_dialog(None).unwrap();
        settle(&mut source);
        assert!(source.file_dialog().is_none());
        assert_eq!(download_replies(&fake), [(stays, 1, None)]);

        if rollback {
            assert!(source.state.cancel_tab_transfer());
        } else {
            assert!(destination.state.advance_tab_transfer(tx));
            assert!(source.state.advance_tab_transfer(tx));
        }
        settle(&mut source);
        settle(&mut destination);
        let (owner, other) = if rollback {
            (&mut source, &mut destination)
        } else {
            (&mut destination, &mut source)
        };
        assert!(other.file_dialog().is_none());
        assert_eq!(
            owner.file_dialog().unwrap().1.file_name.as_deref(),
            Some("second.pdf")
        );
        let path = PathBuf::from("/tmp/moved.pdf");
        owner.resolve_file_dialog(Some(path.clone())).unwrap();
        settle(owner);
        assert_eq!(download_replies(&fake), [(moved, 2, Some(path))]);
        assert!(owner.file_dialog().is_none());
    }
}

#[test]
fn a_private_save_dialog_cannot_answer_a_restarted_engine() {
    use crate::engine::{Engine, Update};

    let mut state = AppState::new_private_window_with_url("https://example.com/");
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    ui.poll = Some(crate::app::poll);
    fake.updates
        .send(Update::DownloadPrompt(tab, 1, "private.pdf".into()))
        .unwrap();
    fake.updates
        .send(Update::DownloadPrompt(tab, 2, "queued.pdf".into()))
        .unwrap();
    settle(&mut ui);
    assert!(!ui.file_dialog().unwrap().1.add_to_recent);
    ui.state.browser.engine().unwrap().fake_restart();
    settle(&mut ui);
    ui.resolve_file_dialog(Some("/tmp/private.pdf".into()))
        .unwrap();
    settle(&mut ui);
    assert!(ui.file_dialog().is_none());
    assert!(download_replies(&fake).is_empty());
    crate::app::unregister_window(ui.state.window_id);
}

#[test]
fn shields_ad_sources_edits_include_unpolled_changes_from_other_windows() {
    use elaris_core::settings::AdSource::{self, Brave, EasyList, UBlockOrigin, UrlHaus};

    let after = |edit: fn(&mut AppState)| {
        let shared = crate::profiles::ProfileShared::detached();
        let mut first = AppState::new_in(&shared, None);
        let mut second = AppState::new_in(&shared, None);
        first.set_ad_source(Brave, false);
        edit(&mut second);
        first.sync_shared_settings();
        first.settings.content_blocking.ad_sources.clone()
    };
    assert_eq!(
        after(|state| state.set_ad_source(UrlHaus, false)),
        BTreeSet::from([EasyList, UBlockOrigin])
    );
    assert_eq!(after(AppState::restore_ad_sources), AdSource::ALL.into());
    let without_brave = BTreeSet::from([EasyList, UBlockOrigin, UrlHaus]);
    assert_eq!(
        after(|state| state.set_split_all_titles(false)),
        without_brave
    );
    assert_eq!(
        after(|state| state.set_show_feedback_bar(false)),
        without_brave
    );
    assert_eq!(
        after(|state| {
            state.set_content_blocking_list(ContentBlockList::EasyList, false);
            state.set_content_blocking_list(ContentBlockList::EasyList, true);
        }),
        without_brave
    );
    assert_eq!(
        after(|state| {
            state.set_content_blocking(false);
            state.set_content_blocking(true);
        }),
        without_brave
    );
    assert_eq!(
        after(|state| state.set_aggressive_shields(true)),
        without_brave
    );
}

#[test]
fn shields_exceptions_are_visible_when_disabled_but_not_in_private_windows() {
    for private in [false, true] {
        let mut state = AppState::new(Some("elaris://settings/privacy"));
        state.settings.content_blocking.enabled = false;
        state
            .settings
            .content_blocking
            .disabled_sites
            .insert("example.com".into());
        state.browser.private = private;
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 1200.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let elements = runtime.elements();
        let has_section = |key: &str| {
            elements
                .iter()
                .any(|element| element.key.as_deref() == Some(key))
        };
        assert_eq!(
            has_section("settings-section-Sites without protection"),
            !private
        );
        assert!(!has_section("settings-section-What to block"));
    }
}

#[test]
fn imported_filter_lists_do_not_offer_an_update_button() {
    use elaris::engine_api::CustomContentBlockerList;

    for url in [None, Some("https://example.com/filters.txt".to_owned())] {
        let mut state = AppState::new(Some("elaris://settings/privacy"));
        let subscription = url.is_some();
        state
            .custom_content_blocker_lists
            .push(CustomContentBlockerList {
                identifier: "test-list".into(),
                name: "Test list".into(),
                url,
            });
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 2000.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        let buttons = runtime.elements();
        assert!(
            buttons
                .iter()
                .any(|e| e.role == "button" && e.label.as_deref() == Some("Remove"))
        );
        assert_eq!(
            buttons
                .iter()
                .any(|e| e.role == "button" && e.label.as_deref() == Some("Update")),
            subscription
        );
    }
}

#[test]
fn internal_pages_open_a_context_menu_with_page_actions() {
    let state = AppState::new(Some("elaris://settings"));
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let labels = |runtime: &elaris_ui::Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .filter(|element| {
                element.role == "menuitem"
                    && !element.exiting
                    && element
                        .key
                        .as_deref()
                        .is_some_and(|key| key.starts_with("page-context-menu"))
            })
            .filter_map(|element| element.label)
            .collect::<Vec<_>>()
    };
    // A fixed screen point can land on an editable field as internal pages change size.
    let context_point = |runtime: &elaris_ui::Runtime<AppState>| {
        let [x, y, _, _] = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("viewport"))
            .expect("internal page viewport")
            .rect;
        (x + 12.0, y + 2.0)
    };

    let (x, y) = context_point(&runtime);
    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    runtime.frame(0.0);
    assert!(runtime.state.page_menu.open());
    assert_eq!(
        labels(&runtime),
        [
            "Edit config.toml",
            "Reload config.toml",
            "Copy Page Address",
            "History",
            "Bookmarks",
            "Task Manager",
            "Page Style",
        ]
    );

    runtime.update(crate::app::open_history);
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    assert!(!runtime.state.page_menu.open());
    let (x, y) = context_point(&runtime);
    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    runtime.frame(0.0);
    let history = labels(&runtime);
    assert_eq!(history[0], "Refresh");
    assert!(history.contains(&"Settings".to_owned()));
    assert!(!history.contains(&"History".to_owned()));
    assert!(history.contains(&"Task Manager".to_owned()));

    runtime.update(crate::app::open_bookmarks);
    for _ in 0..30 {
        runtime.frame(0.016);
    }
    let (x, y) = context_point(&runtime);
    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    runtime.frame(0.0);
    let bookmarks = labels(&runtime);
    assert_eq!(
        &bookmarks[..2],
        ["Edit bookmarks.toml", "Reload bookmarks.toml"]
    );
}

/// The menu highlight lives inside the panel's rows, not in a window overlay placed from last
/// frame's layout, which a native page such as Settings left hidden while a row was hovered.
#[test]
fn menu_highlight_stays_inside_the_panel_over_settings() {
    let state = AppState::new(Some("elaris://settings"));
    let tab = state.browser.active_tab().unwrap().id();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime
        .state
        .open_context_menu(Some(tab), elaris_ui::PointerPress { x: 120.0, y: 160.0 });
    let settle = |runtime: &mut elaris_ui::Runtime<AppState>| {
        for _ in 0..35 {
            runtime.frame(1.0 / 60.0);
        }
    };
    settle(&mut runtime);
    let element = |runtime: &elaris_ui::Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let row = element(&runtime, "sidebar-context-menu-item1").rect;
    runtime.pointer_move(row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
    // Long enough for any poll that reads focus to have taken the highlight away.
    for _ in 0..4 {
        settle(&mut runtime);
    }
    assert!(
        runtime
            .elements()
            .iter()
            .all(|element| element.key.as_deref() != Some("sidebar-context-menu-highlight")),
        "menu hover should paint on its row without a moving overlay"
    );
    assert_eq!(
        runtime.state.context_menu_highlight.as_deref(),
        Some("sidebar-context-menu-item1")
    );
}

#[test]
fn private_site_controls_use_the_view_without_changing_saved_site_settings() {
    use crate::engine::{
        Command, Engine, PrivateForceDarkChange, PrivatePermissionChange, TabUpdate,
    };
    use crate::site_controls::SiteControlPresentation;
    use elaris_core::permissions::{AutoplayPolicy, PermissionKind, PermissionState};
    use elaris_core::settings::SiteForceDark;

    let mut state = AppState::new(Some("https://example.com"));
    state.browser.private = true;
    let origin = "https://example.com";
    let tab = state.browser.active_tab().unwrap().id();
    state
        .browser
        .tab_mut(tab)
        .unwrap()
        .update(TabUpdate::NavigationCommitted(origin.into()));
    let kind = PermissionKind::Microphone;
    state
        .permission_store
        .set(origin, kind, PermissionState::Block);
    state
        .permission_store
        .set_autoplay(origin, Some(AutoplayPolicy::Block));
    state
        .settings
        .site_force_dark
        .insert("example.com".into(), SiteForceDark::ForceOn);
    let saved = state.permission_store.clone();
    let saved_force_dark = state.settings.site_force_dark.clone();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    fake.commands.try_iter().for_each(drop);

    state.refresh_private_site_permissions();
    let before = SiteControlPresentation::from_state(&state);
    assert!(before.private);
    assert!(!before.permissions_ready);
    assert_eq!(before.autoplay, None);
    assert_eq!(before.force_dark, SiteForceDark::FollowGlobal);

    state.set_site_permission(kind, PermissionState::Allow);
    state.set_site_permission(PermissionKind::Camera, PermissionState::Allow);
    state.set_site_force_dark(SiteForceDark::ForceOff);
    state.set_site_autoplay(Some(AutoplayPolicy::Allow));
    state.reset_site_permissions();
    assert_eq!(state.permission_store, saved);
    assert_eq!(state.settings.site_force_dark, saved_force_dark);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [
            Command::PrivateSitePermissions(tab, origin.into(), PrivatePermissionChange::Read),
            Command::PrivateSiteForceDark(tab, origin.into(), PrivateForceDarkChange::Read),
            Command::PrivateSitePermissions(
                tab,
                origin.into(),
                PrivatePermissionChange::Set(kind, PermissionState::Allow),
            ),
            Command::PrivateSitePermissions(
                tab,
                origin.into(),
                PrivatePermissionChange::Set(PermissionKind::Camera, PermissionState::Allow),
            ),
            Command::PrivateSiteForceDark(
                tab,
                origin.into(),
                PrivateForceDarkChange::Set(SiteForceDark::ForceOff),
            ),
            Command::PrivateSitePermissions(tab, origin.into(), PrivatePermissionChange::Reset),
            Command::PrivateSiteForceDark(
                tab,
                origin.into(),
                PrivateForceDarkChange::Set(SiteForceDark::FollowGlobal),
            ),
        ]
    );

    let mut permissions = [PermissionState::Ask; PermissionKind::ALL.len()];
    permissions[kind.index()] = PermissionState::Allow;
    let view = state.browser.tab_mut(tab).unwrap();
    assert!(!view.update(TabUpdate::PrivateSitePermissions(
        "https://another.example".into(),
        permissions,
    )));
    assert!(view.update(TabUpdate::PrivateSitePermissions(
        origin.into(),
        permissions
    )));
    assert!(!view.update(TabUpdate::PrivateSiteForceDark(
        "https://another.example".into(),
        SiteForceDark::ForceOff,
    )));
    assert!(view.update(TabUpdate::PrivateSiteForceDark(
        origin.into(),
        SiteForceDark::ForceOff,
    )));
    let after = SiteControlPresentation::from_state(&state);
    assert!(after.permissions_ready);
    assert_eq!(after.permissions[kind.index()].1, PermissionState::Allow);
    assert_eq!(after.force_dark, SiteForceDark::ForceOff);

    state.browser.private = false;
    let regular = SiteControlPresentation::from_state(&state);
    assert_eq!(regular.permissions[kind.index()].1, PermissionState::Block);
    assert_eq!(regular.autoplay, Some(AutoplayPolicy::Block));
    assert_eq!(regular.force_dark, SiteForceDark::ForceOn);
}

#[test]
fn site_force_dark_persists_by_host_and_keeps_other_overrides() {
    use crate::engine::{Command, Engine, TabUpdate};
    use elaris_core::settings::SiteForceDark;

    let mut state = AppState::new(Some("https://example.com/path"));
    let origin = "https://example.com";
    let tab = state.browser.active_tab().unwrap().id();
    state
        .browser
        .tab_mut(tab)
        .unwrap()
        .update(TabUpdate::NavigationCommitted(origin.into()));
    state
        .settings
        .site_force_dark
        .insert("other.test".into(), SiteForceDark::ForceOff);
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    fake.commands.try_iter().for_each(drop);

    state.set_site_force_dark(SiteForceDark::ForceOn);
    assert_eq!(
        state.settings.site_force_dark["example.com"],
        SiteForceDark::ForceOn
    );
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [Command::SetForceDark(
            false,
            vec![("example.com".into(), true), ("other.test".into(), false)],
        )]
    );

    state.set_site_force_dark(SiteForceDark::FollowGlobal);
    assert!(!state.settings.site_force_dark.contains_key("example.com"));
    assert_eq!(
        state.settings.site_force_dark["other.test"],
        SiteForceDark::ForceOff
    );
}

#[test]
fn a_second_window_keeps_each_profiles_interface_font() {
    let new_window = || {
        elaris_ui::Runtime::new(
            AppState::new(Some("example.com")),
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        )
    };
    let mut first = new_window();
    first.update(|state, tx| {
        state.settings.font = "IBM Plex Sans".to_owned();
        state.sync_font(tx);
    });
    first.frame(0.0);

    let mut second = new_window();
    second.update(|state, tx| {
        state.settings.font = "Inter".to_owned();
        state.sync_font(tx);
    });
    second.frame(0.0);
    first.frame(0.0);

    assert_eq!(first.font_families(), ("IBM Plex Sans, Inter", "Inter"));
    assert_eq!(second.font_families(), ("Inter", "Inter"));

    second.update(|state, tx| {
        state.settings.font = "IBM Plex Mono".to_owned();
        state.sync_font(tx);
    });
    second.frame(0.0);
    first.frame(0.0);
    assert_eq!(second.font_families(), ("IBM Plex Mono, Inter", "Inter"));
    assert_eq!(first.font_families(), ("IBM Plex Sans, Inter", "Inter"));
}

#[test]
fn clear_data_shows_each_option_label_once() {
    let mut state = AppState::new(Some("elaris://history"));
    state.open_clear_data();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let elements = runtime.elements();
    for kind in [
        BrowsingDataKind::History,
        BrowsingDataKind::SiteData,
        BrowsingDataKind::Cache,
        BrowsingDataKind::DownloadHistory,
    ] {
        let label = kind.label();
        let shown = elements
            .iter()
            .filter(|element| !element.exiting && element.text.as_deref() == Some(label))
            .count();
        assert_eq!(shown, 1, "{label}");
    }
}

#[test]
fn dropdown_expands_around_the_choice_and_reverses_on_escape() {
    for reduced in [false, true] {
        let mut state = settings_shots::fixture("settings-preview-page");
        state.settings.reduce_motion = reduced;
        let mut ui = ripple_window(state);
        ui.update(|_, tx| tx.scroll_into_view("ui-scale-field"));
        settle(&mut ui);
        let (x, y) = ui.find("ui-scale-field").unwrap();
        let field_height = ui.presented("ui-scale-field").unwrap().0[3];
        let open = |ui: &mut elaris_ui::Runtime<AppState>| {
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.0);
            ui.frame(0.05);
        };
        open(&mut ui);
        let height =
            |ui: &elaris_ui::Runtime<AppState>| ui.presented("ui-scale-menu").unwrap().0[3];
        let opening = height(&ui);
        assert!(opening > field_height);
        ui.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        ui.frame(0.0);
        assert_eq!(ui.state.open_dropdown, None);
        if !reduced {
            ui.frame(0.06);
            assert!(height(&ui) < opening);
        }
        settle(&mut ui);
        assert!(ui.presented("ui-scale-menu").is_none());

        open(&mut ui);
        settle(&mut ui);
        let expanded = height(&ui);
        if reduced {
            assert_eq!(opening, expanded);
        } else {
            assert!(opening < expanded);
        }
        let (_, selected_y) = ui.find("ui-scale-item5").unwrap();
        assert!((selected_y - y).abs() <= 1.0);
        let (x, y) = ui.find("ui-scale-item6").unwrap();
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        settle(&mut ui);
        assert_eq!(ui.state.settings.ui_scale, 105);
        assert_eq!(ui.state.open_dropdown, None);
    }
}
