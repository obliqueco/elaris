// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::omnibox;
use crate::storage::Paths;
use elaris_ui::Mods;

#[test]
fn release_notes_open_in_front_without_replacing_or_duplicating_restored_tabs() {
    let saved = AppState::new(Some("https://example.test/")).session_snapshot();
    let mut state = AppState::new(None);
    state.settings.set_startup(StartupMode::RestoreSession);
    state.open_start_page(None, Some(&saved));
    let restored = state.browser.active_tab().unwrap().id();
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.open_release_notes(&mut Tx::default());
    assert_eq!(
        active_url(&state),
        format!(
            "https://www.elarisbrowser.com/changelog#v{}",
            env!("ELARIS_BUILD_VERSION")
        )
    );
    let notes = state.browser.active_tab().unwrap().id();
    state.activate(restored);
    assert_eq!(active_url(&state), "https://example.test/");
    state.open_release_notes(&mut Tx::default());
    assert_eq!(state.browser.active_tab().unwrap().id(), notes);
    assert_eq!(state.browser.tabs().len(), 2);
}

#[test]
fn starts_with_an_empty_window_without_an_about_blank_tab() {
    let state = AppState::new(None);
    assert!(state.browser.tabs().is_empty());
    assert!(!state.omnibox.open);
    assert_eq!(state.omnibox.input.text, "");
    assert_eq!(state.address_error, None);
}

#[test]
fn a_new_browser_window_starts_on_the_native_new_tab_page() {
    let first = AppState::new(Some("first.example"));
    let second = AppState::new_window();
    assert_ne!(first.window_id, second.window_id);
    assert!(first.browser.active_tab().is_some());
    assert_eq!(
        second.browser.active_tab().unwrap().url,
        elaris_session::internal::InternalPage::NewTab.address()
    );
    assert_eq!(second.browser.tabs().len(), 1);
    assert!(second.omnibox.open);
}
#[test]
fn blank_window_startup_does_not_create_a_web_tab() {
    let mut state = AppState::new(None);
    state.settings.set_startup(StartupMode::BlankWindow);
    state.open_start_page(None, None);
    assert!(state.browser.tabs().is_empty());
    assert!(!state.omnibox.open);
}

#[test]
fn url_windows_drop_the_startup_blank_tab() {
    let mut state = AppState::new_window();
    assert_eq!(state.browser.tabs().len(), 1);

    state.discard_startup_tab();
    assert!(state.browser.tabs().is_empty());

    state.make_private();
    state.browser.open_tab("https://private.example/").unwrap();
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(
        state.browser.active_tab().unwrap().url,
        "https://private.example/"
    );
    assert!(state.browser.private);
}

#[test]
fn reduced_motion_anchors_the_resized_omnibox_immediately() {
    let mut state = AppState::new(None);
    state.open_omnibox(omnibox::Mode::New);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.set_system_reduced_motion(true);
    runtime.frame(0.0);
    runtime.key(KeyEvent {
        key: Key::Text("x".into()),
        mods: Mods::default(),
    });
    runtime.frame(1.0 / 60.0);
    let panel = runtime
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("omnibox-panel"))
        .unwrap();
    assert_eq!(panel.rect, panel.target);
    let [x, y, width, _] = panel.rect;
    assert_eq!(
        (x + width / 2.0, y),
        (480.0, crate::ui::theme::OMNIBOX_TOP_OFFSET)
    );
}

#[test]
fn blank_window_startup_keeps_pinned_splits_parked() {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let two = state.browser.open_tab("two.example").unwrap();
    state.browser.open_tab("three.example").unwrap();
    for (index, tab) in [one, two].into_iter().enumerate() {
        state
            .browser
            .move_tab_to(tab, TabSection::Pinned, index)
            .unwrap();
    }
    state.browser.place_split(one, 0);
    state.browser.place_split(two, 1);
    let session = state.session_snapshot();
    assert!(session.split.is_some());

    let mut restored = AppState::new(None);
    restored.settings.set_startup(StartupMode::BlankWindow);
    restored.open_start_page(None, Some(&session));
    assert!(restored.browser.active_tab().is_none());
    assert!(restored.browser.split.is_none());
    let tab = restored.browser.tabs()[0].id();
    restored.activate(tab);
    let shown: Vec<_> = restored
        .browser
        .visible_tabs()
        .into_iter()
        .flatten()
        .map(|id| restored.browser.tab(id).unwrap().url.clone())
        .collect();
    assert_eq!(shown, ["https://one.example", "https://two.example"]);
}

#[test]
fn blank_window_startup_keeps_the_splits_of_pinned_tabs_parked() {
    let mut state = AppState::new(Some("one.example"));
    let one = state.browser.active_tab().unwrap().id();
    let others: Vec<_> = ["two.example", "three.example", "four.example"]
        .into_iter()
        .map(|url| state.browser.open_tab(url).unwrap())
        .collect();
    let [two, three, four] = others[..] else {
        unreachable!()
    };
    let regular = state.browser.open_tab("five.example").unwrap();
    for tab in [one, two, three, four] {
        state
            .browser
            .move_tab_to(tab, crate::tab::TabSection::Pinned, 0)
            .unwrap();
    }
    state.browser.begin_split(one, 0);
    state.browser.place_split(two, 1);
    state.browser.begin_split(three, 0);
    state.browser.place_split(four, 1);
    state.activate(regular);
    let session = state.session_snapshot();
    assert!(session.split.is_some());
    assert_eq!(session.parked_splits.len(), 1);

    let mut restored = AppState::new(None);
    restored.settings.set_startup(StartupMode::BlankWindow);
    restored.open_start_page(None, Some(&session));
    assert_eq!(restored.browser.tabs().len(), 4);
    assert!(restored.browser.active_tab().is_none());
    assert!(restored.browser.split.is_none());
    assert_eq!(restored.browser.parked_splits.len(), 2);
    for tab in restored
        .browser
        .tabs()
        .iter()
        .map(|tab| tab.id())
        .collect::<Vec<_>>()
    {
        restored.activate(tab);
        assert_eq!(restored.browser.visible_tabs().iter().flatten().count(), 2);
    }
}

/// A window saved with a page on `{name}.example` and, when `pinned`, a pin that has since moved
/// on from its pinned page.
fn saved_window(name: &str, pinned: bool) -> Session {
    let mut state = AppState::new(Some(&format!("https://{name}.example/")));
    if pinned {
        let home = format!("https://{name}-pin.example/");
        let pin = state.browser.open_tab(&home).unwrap();
        state
            .browser
            .move_tab_to(pin, TabSection::Pinned, 0)
            .unwrap();
        state.browser.navigate(pin, &format!("{home}last")).unwrap();
    }
    state.session_snapshot()
}

/// A profile that last saved `windows`, set to start in `mode` with pins on their pinned page
/// when `home`.
fn saved_profile(windows: &[Session], mode: &str, home: bool) -> (tempfile::TempDir, Paths) {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(root.path());
    paths.create_directories().unwrap();
    let sessions = elaris_session::encode(windows, true).unwrap();
    std::fs::write(&paths.session_file, sessions).unwrap();
    let config =
        format!("[startup]\nmode = \"{mode}\"\n[pinned_tabs]\nrestore_pinned_page = {home}\n");
    std::fs::write(&paths.config_file, config).unwrap();
    (root, paths)
}

/// Starts Elaris on the profile at `paths` and quits again, returning the tabs each window
/// opened with.
fn launch_and_quit(paths: &Paths, start: Option<&str>) -> Vec<Vec<String>> {
    let profiles = crate::profiles::Profiles::open(paths.clone()).unwrap();
    let services = profiles
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let mut windows = AppState::launch(services, start);
    let opened = windows
        .iter()
        .map(|window| {
            let tabs = window.browser.tabs().iter();
            tabs.map(|tab| format!("{:?} {}", tab.section(), tab.url))
                .collect()
        })
        .collect();
    for window in &mut windows {
        crate::app::shut_down(window, &mut Tx::default());
    }
    opened
}

fn page(name: &str) -> String {
    format!("Regular https://{name}.example/")
}

#[test]
fn every_windows_pins_return_with_either_startup_setting() {
    let [a, b, plain] = [("a", true), ("b", true), ("plain", false)]
        .map(|(name, pinned)| saved_window(name, pinned));
    for home in [false, true] {
        let pin = |name: &str| {
            let path = if home { "" } else { "last" };
            format!("Pinned https://{name}-pin.example/{path}")
        };
        for (mode, saved, expected) in [
            (
                "restore",
                [&a, &b, &plain],
                vec![
                    vec![pin("a"), page("a")],
                    vec![pin("b"), page("b")],
                    vec![page("plain")],
                ],
            ),
            (
                "blank",
                [&a, &b, &plain],
                vec![vec![pin("a")], vec![pin("b")]],
            ),
            // The first window opens whatever it holds.
            (
                "blank",
                [&plain, &a, &b],
                vec![vec![], vec![pin("a")], vec![pin("b")]],
            ),
        ] {
            let (_root, paths) = saved_profile(&saved.map(Clone::clone), mode, home);
            assert_eq!(launch_and_quit(&paths, None), expected, "{mode}");
            // That launch saved its own windows, so the next one finds the same.
            assert_eq!(launch_and_quit(&paths, None), expected, "{mode} again");
        }
    }
}

#[test]
fn a_launch_with_a_page_leaves_the_other_windows_for_the_next_one() {
    let saved = ["a", "b"].map(|name| saved_window(name, true));
    let pin = |name: &str| format!("Pinned https://{name}-pin.example/last");
    for (mode, next) in [
        (
            "restore",
            vec![
                vec![pin("a"), page("link")],
                vec![page("a")],
                vec![pin("b"), page("b")],
            ],
        ),
        ("blank", vec![vec![pin("a")], vec![pin("b")]]),
    ] {
        let (_root, paths) = saved_profile(&saved, mode, false);
        assert_eq!(
            launch_and_quit(&paths, Some("https://link.example/")),
            [[pin("a"), page("link")]],
            "{mode}"
        );
        assert_eq!(launch_and_quit(&paths, None), next, "{mode}");
    }
}
