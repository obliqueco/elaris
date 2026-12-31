// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use elaris_core::address::SearchEngine;
use elaris_core::settings::{BrowsingDataKind, ContentBlockList, DownloadDirectory};
use elaris_ui::Mods;
use std::collections::BTreeSet;

#[test]
fn the_settings_shortcut_reuses_its_existing_native_tab() {
    let mut state = AppState::new(Some("example.com"));
    let website = state.browser.active_tab().unwrap().id();
    let mut tx = Tx::default();
    let event = KeyEvent {
        key: Key::Command(','),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    assert!(crate::shortcuts::on_key(&mut state, &event, &mut tx));
    let settings = state.browser.active_tab().unwrap().id();
    assert!(state.browser.active_tab().unwrap().is_internal());
    assert_eq!(state.browser.tabs().len(), 2);

    state.activate(website);
    assert!(crate::shortcuts::on_key(&mut state, &event, &mut tx));
    assert_eq!(state.browser.tabs().len(), 2);
    assert_eq!(state.browser.active_tab().unwrap().id(), settings);
}

#[test]
fn switching_to_keyboard_settings_builds_its_section_index_in_one_view() {
    use elaris_ui::{Cx, El, Env, Runtime};
    use std::cell::Cell;

    thread_local! {
        static BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn counted(state: &AppState, cx: &mut Cx<AppState>) -> El {
        BUILDS.set(BUILDS.get() + 1);
        crate::ui::view(state, cx)
    }

    let state = super::screen_costs::screen("pages-switch");
    let mut ui = Runtime::new(state, counted, (1280.0, 860.0), Env::new(true, 2.0));
    ui.poll = Some(crate::app::poll);
    ui.frame(0.0);
    ui.frame(1.0);
    BUILDS.set(0);
    ui.update(|state, _| super::screen_costs::act("pages-switch", state, 0));
    ui.frame(1.0 / 120.0);
    assert_eq!(BUILDS.get(), 1);
    let selected = ui
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.fill.a > 0.0)
        .filter_map(|e| Some(e.key?.strip_prefix("jump-settings-section-")?.to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(selected, ["Windows and tabs"]);
}

#[test]
fn settings_navigation_shows_one_category_in_narrow_and_wide_windows() {
    // The narrow window folds the navigation under the title; the wide one keeps it beside.
    for size in [(700.0, 640.0), (1280.0, 800.0)] {
        let state = AppState::new(Some("elaris://settings"));
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            size,
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);

        let find = |runtime: &elaris_ui::Runtime<AppState>, key: &str| {
            runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        };
        assert!(find(&runtime, "settings-general").is_some());
        assert!(find(&runtime, "settings-privacy").is_none());

        let [x, y, width, height] = find(&runtime, "settings-privacy-nav")
            .expect("privacy navigation")
            .rect;
        runtime.pointer_down(x + width / 2.0, y + height / 2.0);
        runtime.pointer_up(x + width / 2.0, y + height / 2.0);
        runtime.frame(0.0);

        assert_eq!(runtime.state.settings_category(), "settings-privacy");
        assert!(find(&runtime, "settings-general").is_none(), "{size:?}");
        let heading = find(&runtime, "settings-privacy").expect("privacy category");
        let scroll = find(&runtime, "settings-scroll").expect("scroll region");
        assert!(
            (0.0..=32.0).contains(&(heading.rect[1] - scroll.rect[1])),
            "heading {:?}, scroll region {:?}",
            heading.rect,
            scroll.rect,
        );
    }
}

#[test]
fn settings_navigation_hover_stays_in_place_while_selection_is_instant() {
    let state = AppState::new(Some("elaris://settings"));
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let rect = |runtime: &elaris_ui::Runtime<AppState>, key: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
            .map(|element| element.rect)
    };
    let centre = |[x, y, width, height]: [f32; 4]| (x + width / 2.0, y + height / 2.0);
    let first = rect(&runtime, "settings-general-nav").unwrap();
    let privacy = rect(&runtime, "settings-privacy-nav").unwrap();
    let setup = rect(&runtime, "settings-advanced-nav").unwrap();
    let setup_icon = rect(&runtime, "settings-advanced-nav-icon").unwrap();
    let setup_title = rect(&runtime, "settings-advanced-nav-title").unwrap();
    assert!(rect(&runtime, "page-nav-hover").is_none());
    assert_eq!(rect(&runtime, "page-nav-selection").unwrap()[1], first[1]);

    // Hover paints on the row itself instead of using a moving overlay.
    let (x, y) = centre(privacy);
    runtime.pointer_move(x, y);
    runtime.frame(0.0);
    assert!(rect(&runtime, "page-nav-hover").is_none());
    let (x, y) = centre(setup);
    runtime.pointer_move(x, y);
    runtime.frame(0.016);
    assert!(rect(&runtime, "page-nav-hover").is_none());

    // Choosing an item moves the selected-category indicator immediately.
    runtime.pointer_down(x, y);
    runtime.frame(0.016);
    assert_eq!(runtime.state.press_ripples.len(), 1);
    let ripple_started = runtime.state.press_ripples[0].started;
    let initial_scale = runtime.state.press_ripples[0].scale.get();
    runtime.update(|state, tx| {
        crate::ui::press_ripple::advance(
            state,
            ripple_started + crate::ui::theme::PRESS_RIPPLE_FADE_START_SECONDS + 0.1,
            tx,
        );
    });
    let ripple = &runtime.state.press_ripples[0];
    assert!(ripple.scale.get() > initial_scale, "ripple radius expands");
    assert!(ripple.opacity.get() < 1.0, "ripple fades as it expands");
    assert_eq!(
        rect(&runtime, "settings-advanced-nav-icon").unwrap(),
        setup_icon
    );
    assert_eq!(
        rect(&runtime, "settings-advanced-nav-title").unwrap(),
        setup_title
    );
    runtime.pointer_up(x, y);
    runtime.frame(0.016);
    assert_eq!(rect(&runtime, "page-nav-selection").unwrap()[1], setup[1]);
    assert_eq!(
        rect(&runtime, "settings-advanced-nav-icon").unwrap(),
        setup_icon
    );
    assert_eq!(
        rect(&runtime, "settings-advanced-nav-title").unwrap(),
        setup_title
    );
    let ripple = runtime
        .state
        .press_ripples
        .iter()
        .find(|ripple| ripple.key == "settings-advanced")
        .unwrap();
    let ripple_key = format!("press-ripple-{}", ripple.id);
    let ripple_rect = rect(&runtime, &ripple_key).unwrap();
    let far_x = ripple.x.max(setup[2] - ripple.x);
    let far_y = ripple.y.max(setup[3] - ripple.y);
    assert!(ripple.radius >= far_x.hypot(far_y));
    assert!(
        (ripple_rect[0] + ripple_rect[2] / 2.0 - (setup[0] + ripple.x)).abs() < 0.1,
        "rect {ripple_rect:?}, setup {setup:?}, point ({}, {})",
        ripple.x,
        ripple.y
    );
    assert!((ripple_rect[1] + ripple_rect[3] / 2.0 - (setup[1] + ripple.y)).abs() < 0.1);

    // Hover continues to use the row surface after selection changes.
    let (x, y) = centre(privacy);
    runtime.pointer_move(x, y);
    runtime.frame(0.016);
    assert!(rect(&runtime, "page-nav-hover").is_none());

    // Leaving the list does not leave a separate hover overlay behind.
    runtime.pointer_move(1.0, 790.0);
    settle(&mut runtime);
    assert!(rect(&runtime, "page-nav-hover").is_none());
}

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
fn settings_press_feedback_requests_each_refresh_until_it_fades() {
    for hz in [60, 120, 144] {
        let mut runtime = ripple_window(AppState::new(Some("elaris://settings")));
        click_category(&mut runtime, "settings-general-nav");
        let dt = 1.0 / f64::from(hz);
        let frames = (crate::ui::theme::PRESS_RIPPLE_SECONDS / dt).ceil() as u32;
        for _ in 0..frames {
            assert!(
                runtime
                    .wake_deadline()
                    .is_some_and(|at| at <= runtime.clock),
                "{hz} Hz"
            );
            runtime.frame(dt);
        }
        assert!(runtime.state.press_ripples.is_empty());
        assert!(runtime.wake_deadline().is_none_or(|at| at > runtime.clock));
    }
}

#[test]
fn settings_press_ripple_animates_without_rebuilding_the_window() {
    let mut runtime = ripple_window(AppState::new(Some("elaris://settings")));
    click_category(&mut runtime, "settings-privacy-nav");
    assert_eq!(runtime.state.settings_category(), "settings-privacy");
    let key = format!("press-ripple-{}", runtime.state.press_ripples[0].id);
    let ripple = |runtime: &elaris_ui::Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(&key) && !element.exiting)
            .unwrap()
    };
    let initial = ripple(&runtime);
    assert!((initial.scale - crate::ui::theme::PRESS_RIPPLE_START_SCALE).abs() < 0.001);
    let commits = runtime.stats.commits;
    runtime.frame(0.12);
    let early = ripple(&runtime);
    runtime.frame(0.24);
    let late = ripple(&runtime);
    assert!(initial.scale < early.scale && early.scale < late.scale && late.scale >= 0.99);
    assert!(late.opacity > 0.0 && late.opacity < early.opacity);
    assert!(late.inert && !late.focusable);
    assert_eq!(runtime.stats.commits, commits);
    runtime.frame(0.08);
    assert!(runtime.state.press_ripples.is_empty());
    assert_eq!(runtime.stats.commits, commits + 1);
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

#[test]
fn settings_updates_drive_search_download_and_startup_preferences() {
    let mut state = AppState::new(Some("example.com"));
    state.set_search_engine(SearchEngine::Brave);
    state.set_startup(StartupMode::BlankWindow);
    let download_path = std::env::temp_dir().join("elaris-test-downloads");
    state.set_download_directory(DownloadDirectory::Custom(download_path.clone()));

    assert_eq!(state.settings.search_engine, SearchEngine::Brave);
    assert_eq!(state.settings.startup, StartupMode::BlankWindow);
    assert_eq!(state.download_directory(), download_path);

    state.open_omnibox(omnibox::Mode::Current);
    state
        .omnibox
        .input
        .replace_text("browser settings".to_owned());
    state.submit_omnibox();
    assert_eq!(
        active_url(&state),
        "https://search.brave.com/search?q=browser%20settings"
    );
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
fn a_page_download_waits_for_an_unrelated_file_picker() {
    let (mut ui, fake) = page_undo::window();
    ui.poll = Some(crate::app::poll);
    ui.update(|_, tx| {
        tx.open_file(Default::default(), |_: &mut AppState, _, _| {});
    });
    let tab = ui.state.browser.active_tab().unwrap().id();
    fake.updates
        .send(crate::engine::Update::DownloadPrompt(
            tab,
            1,
            "report.pdf".into(),
        ))
        .unwrap();
    settle(&mut ui);
    assert_eq!(ui.file_dialog().unwrap().0, elaris_ui::FileDialogKind::Open);
    assert!(download_replies(&fake).is_empty());
    ui.resolve_file_dialog(None).unwrap();
    settle(&mut ui);
    assert_eq!(ui.file_dialog().unwrap().0, elaris_ui::FileDialogKind::Save);
    assert!(download_replies(&fake).is_empty());
    ui.resolve_file_dialog(None).unwrap();
    settle(&mut ui);
    assert_eq!(download_replies(&fake), [(tab, 1, None)]);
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
fn content_blocking_settings_keep_the_enabled_lists() {
    let mut state = AppState::new(Some("example.com"));
    assert!(state.settings.content_blocking.enabled);

    state.set_content_blocking(false);
    state.set_content_blocking(true);
    state.set_content_blocking_list(ContentBlockList::CookieNotices, true);
    state.set_content_blocking_list(ContentBlockList::EasyPrivacy, false);

    assert!(state.settings.content_blocking.enabled);
    assert_eq!(
        state.settings.content_blocking.lists,
        BTreeSet::from([ContentBlockList::EasyList, ContentBlockList::CookieNotices])
    );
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

#[test]
fn copy_page_address_keeps_an_internal_pages_section_and_filter() {
    for address in [
        "elaris://settings/privacy",
        "elaris://downloads?q=report",
        "elaris://settings",
    ] {
        let mut runtime = elaris_ui::Runtime::new(
            AppState::new(Some(address)),
            crate::ui::view,
            (1280.0, 800.0),
            elaris_ui::Env::new(false, 1.0),
        );
        let clipboard = elaris_ui::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        runtime.frame(0.0);
        let rect = |runtime: &elaris_ui::Runtime<AppState>,
                    key: Option<&str>,
                    label: Option<&str>| {
            runtime
                .elements()
                .into_iter()
                .find(|element| {
                    !element.exiting
                        && key.is_none_or(|key| element.key.as_deref() == Some(key))
                        && label.is_none_or(|label| {
                            element.role == "menuitem" && element.label.as_deref() == Some(label)
                        })
                })
                .map(|element| element.rect)
        };

        let [x, y, ..] = rect(&runtime, Some("viewport"), None).expect("internal page viewport");
        runtime.secondary_down(x + 12.0, y + 2.0);
        runtime.secondary_up(x + 12.0, y + 2.0);
        // Let the menu finish opening before pressing an item, as a person would.
        for step in 0..20 {
            runtime.frame(f64::from(step) * 0.016);
        }
        let [x, y, w, h] = rect(&runtime, None, Some("Copy Page Address"))
            .unwrap_or_else(|| panic!("no Copy Page Address on {address}"));
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(1.0);

        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some(address),
            "copying the address of {address}"
        );
    }
}

#[test]
fn menu_highlights_follow_rapid_reversals_without_a_delayed_view() {
    use elaris_ui::{Cx, El, Env, Runtime};
    use std::cell::Cell;

    thread_local! {
        static VIEWS: Cell<usize> = const { Cell::new(0) };
    }
    fn counted(state: &AppState, cx: &mut Cx<AppState>) -> El {
        VIEWS.set(VIEWS.get() + 1);
        crate::ui::view(state, cx)
    }

    let first = "sidebar-context-menu-item1";
    let next = "sidebar-context-menu-item2";
    for hz in [60.0, 120.0, 144.0, 165.0, 240.0] {
        let dt = 1.0 / hz;
        let state = AppState::new(Some("elaris://settings"));
        let tab = state.browser.active_tab().unwrap().id();
        let mut ui = Runtime::new(state, counted, (1280.0, 800.0), Env::new(false, 1.25));
        ui.poll = Some(crate::app::poll);
        ui.check_live_only(false);
        ui.frame(0.0);
        ui.update(|state, _| {
            state.open_context_menu(Some(tab), elaris_ui::PointerPress { x: 120.0, y: 160.0 })
        });
        ui.frame(dt);
        ui.frame(1.0);
        ui.frame(1.0);
        for row in [first, next, first] {
            let (x, y) = ui.find(row).unwrap();
            ui.pointer_move(x, y);
            ui.frame(dt);
            assert_eq!(
                ui.state.context_menu_highlight.as_deref(),
                Some(row),
                "{row} at {hz} Hz"
            );
        }
        VIEWS.set(0);
        for _ in 0..8 {
            ui.frame(dt);
            assert_eq!(ui.state.context_menu_highlight.as_deref(), Some(first));
        }
        assert_eq!(
            VIEWS.get(),
            0,
            "a second view lit a stationary row at {hz} Hz"
        );
        ui.pointer_move(1000.0, 700.0);
        ui.frame(dt);
        assert_eq!(ui.state.context_menu_highlight, None);
        ui.update(|_, tx| tx.focus("sidebar-context-menu-item0", true));
        ui.frame(dt);
        ui.frame(dt);
        assert_eq!(
            ui.state.context_menu_highlight.as_deref(),
            Some("sidebar-context-menu-item0")
        );
        ui.key(KeyEvent {
            key: Key::Down,
            mods: Mods::default(),
        });
        ui.frame(dt);
        ui.frame(dt);
        assert_eq!(ui.presented_focus_key(), Some(next));
        assert_eq!(ui.state.context_menu_highlight.as_deref(), Some(next));
        ui.update(|state, _| state.dismiss_context_menu());
        ui.frame(dt);
        assert_eq!(ui.state.context_menu_highlight, None);
    }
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
fn spare_renderer_changes_reach_the_engine_only_from_regular_windows() {
    use crate::engine::{Command, Engine};

    let mut state = AppState::new(None);
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    fake.commands.try_iter().for_each(drop);

    state.sync_engine_spare_renderer();
    state.set_keep_spare_renderer(true);
    state.set_keep_spare_renderer(true);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [
            Command::SetSpareRenderer(false),
            Command::SetSpareRenderer(true)
        ]
    );
    state.browser.private = true;
    state.set_keep_spare_renderer(false);
    state.sync_engine_spare_renderer();
    assert!(state.settings.keep_spare_renderer);
    assert!(fake.commands.try_recv().is_err());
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
fn the_interface_font_is_applied_once_per_change() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(Some("example.com")),
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    assert!(runtime.update_if(|state, tx| state.sync_font(tx)));
    assert!(!runtime.update_if(|state, tx| state.sync_font(tx)));
    runtime.update(|state, _| state.settings.font = "IBM Plex Sans".to_owned());
    assert!(runtime.update_if(|state, tx| state.sync_font(tx)));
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
fn the_font_picker_lists_the_current_font_then_matching_families() {
    let mut state = AppState::new(Some("example.com"));
    state.settings.font = "Geist".to_owned();
    state.installed_fonts = ["Adwaita Sans", "Geist", "IBM Plex Sans", "Inter"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        state.font_choices(),
        ["Geist", "Inter", "Adwaita Sans", "IBM Plex Sans"]
    );
    state.font_search = elaris_ui::TextEdit::new("plex");
    assert_eq!(state.font_choices(), ["Geist", "IBM Plex Sans"]);
}

#[test]
fn the_font_picker_can_browse_past_eighty_families() {
    let mut state = AppState::new(Some("example.com"));
    state.installed_fonts = (0..100).map(|index| format!("Family {index:03}")).collect();

    let choices = state.font_choices();
    assert_eq!(choices.len(), 101);
    assert_eq!(choices.last().map(String::as_str), Some("Family 099"));
}

#[cfg(elaris_ui = "linux")]
#[test]
fn linux_toolbar_keeps_the_full_top_edge_hover_range() {
    // A collapsed sidebar watches its own edge from the same window-wide pointer handler.
    for collapsed in [false, true] {
        let mut state = AppState::new(Some("elaris://settings"));
        state.titlebar = crate::app::LinuxTitlebar::hover_for_tests();
        state.sidebar.collapsed = collapsed;
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(!runtime.state.titlebar.is_visible());

        // Below the old ten-point strip and clear of the resize edge.
        runtime.pointer_move(800.0, 22.0);
        runtime.frame(0.0);
        assert!(runtime.state.titlebar.is_visible());

        runtime.pointer_move(800.0, 300.0);
        runtime.frame(0.0);
        assert!(!runtime.state.titlebar.is_visible());

        runtime.pointer_move(800.0, 8.0);
        runtime.frame(0.0);
        assert!(runtime.state.titlebar.is_visible());
        runtime.pointer_leave();
        runtime.frame(0.0);
        assert!(!runtime.state.titlebar.is_visible());
    }
}

#[test]
fn escape_closes_the_active_settings_dropdown_once() {
    let mut state = AppState::new(None);
    state.open_dropdown = Some(AppState::FONT_PICKER);
    assert!(crate::ui::components::menu::escape(&mut state));
    assert_eq!(state.open_dropdown, None);
    assert!(!crate::ui::components::menu::escape(&mut state));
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

/// Polls until the default browser job answers, as the window's waker would have it do.
fn await_default_browser(state: &mut AppState) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !state.poll_default_browser() {
        assert!(std::time::Instant::now() < deadline, "no answer");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn a_default_browser_query_keeps_the_previous_answer_until_it_returns() {
    let mut state = AppState::new(None);
    state.default_browser = Some(true);
    let (release, held) = std::sync::mpsc::channel::<()>();
    state.query_default_browser(move || {
        held.recv().unwrap();
        Some(false)
    });
    assert!(!state.poll_default_browser());
    assert_eq!(state.default_browser, Some(true));
    // Setup does not rely on an answer that is still out.
    assert!(!state.is_known_default_browser());

    release.send(()).unwrap();
    await_default_browser(&mut state);
    assert_eq!(state.default_browser, Some(false));
}

#[test]
fn a_default_browser_change_replaces_a_query_that_is_still_running() {
    let mut state = AppState::new(None);
    let timeout = std::time::Duration::from_secs(10);
    let (progress, reached) = std::sync::mpsc::channel::<()>();
    let (release, held) = std::sync::mpsc::channel::<()>();
    state.query_default_browser(move || {
        progress.send(()).unwrap();
        held.recv().unwrap();
        progress.send(()).unwrap();
        Some(false)
    });
    reached.recv_timeout(timeout).unwrap();
    state.change_default_browser(|| Ok(()), || Some(true));
    await_default_browser(&mut state);
    assert!(state.is_known_default_browser());

    // The query answers last, and its answer is dropped.
    release.send(()).unwrap();
    reached.recv_timeout(timeout).unwrap();
    assert!(!state.poll_default_browser());
    assert!(state.is_known_default_browser());
}

#[test]
fn a_default_browser_change_is_not_replaced_by_later_requests() {
    let mut state = AppState::new(None);
    let (release, held) = std::sync::mpsc::channel::<()>();
    state.change_default_browser(
        move || {
            held.recv().unwrap();
            Err("refused".to_owned())
        },
        || unreachable!("a failed change is not followed by a query"),
    );
    state.query_default_browser(|| Some(true));
    state.change_default_browser(|| Ok(()), || Some(true));
    release.send(()).unwrap();
    await_default_browser(&mut state);
    assert_eq!(state.default_browser, None);
    assert_eq!(state.default_browser_error.as_deref(), Some("refused"));

    // A later query leaves the error on show; the next change clears it.
    state.query_default_browser(|| Some(false));
    await_default_browser(&mut state);
    assert_eq!(state.default_browser_error.as_deref(), Some("refused"));
    state.change_default_browser(|| Ok(()), || Some(true));
    await_default_browser(&mut state);
    assert_eq!(state.default_browser_error, None);
    assert!(state.is_known_default_browser());
}
