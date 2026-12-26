// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Sessions of independent profiles are saved by real windows, the application is started
/// again over the same directories, and each profile restores its own tabs into its own native
/// session with its own website storage. Sessions of identities that cannot be restored are
/// refused whole and kept, a session from before profiles restores as the default profile's,
/// and a private window leaves nothing to restore.
pub(super) fn session_restoration(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
) {
    use crate::app::AppState;
    use crate::profiles::host;
    use elaris_session::{Session, SessionIdentity, SessionTab};

    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let default_paths = Paths::for_profile_root(&base.join("app"));
    let server = CacheServer::start();
    // Views other scenarios left open are not this one's.
    let before: std::collections::HashSet<TabId> = runtime.views.keys().copied().collect();
    let fresh = |runtime: &Runtime| -> Vec<TabId> {
        runtime
            .views
            .keys()
            .filter(|tab| !before.contains(tab))
            .copied()
            .collect()
    };
    let context = |profile| BrowsingContextId::Persistent(profile, ContainerId::DEFAULT);
    let urls =
        |name: &str| [format!("r{name}1"), format!("r{name}2")].map(|page| server.url(&page));

    // The application's first run: two profiles with a window each, and a third that is deleted
    // afterwards. Each stores a value of its own in its native session.
    let (x, y, gone, named, saved) = {
        let profiles = host(default_paths.clone()).unwrap();
        let [x, y, gone] = ["Restore X", "Restore Y", "Restore Gone"]
            .map(|name| profiles.registry().create(name).unwrap());
        let named = profiles
            .registry()
            .acquire(x)
            .unwrap()
            .create_container("Mail", "blue")
            .unwrap();
        for (profile, name, value) in [(x, "x", 1), (y, "y", 2)] {
            let mut window = AppState::for_profile(profile);
            let [first, second] = urls(name);
            window.browser.open_tab(&first).unwrap();
            let container = if profile == x {
                named
            } else {
                ContainerId::DEFAULT
            };
            let site = window.browser.site(profile, container).unwrap();
            window
                .browser
                .restore_tab_into(
                    &second,
                    "",
                    false,
                    crate::tab::TabSection::Regular,
                    window.browser.active_space(),
                    site,
                )
                .unwrap();
            window.browser.connect(window.engine_handle(engine));
            assert!(deliver(runtime, fake).is_empty());
            let tabs = window.page_tabs();
            assert_eq!(tabs.len(), 2);
            assert_eq!(runtime.views[&tabs[0].0].view.context(), context(profile));
            let second = &runtime.views[&tabs[1].0].view;
            assert_eq!(
                second.context(),
                BrowsingContextId::Persistent(profile, container)
            );
            assert!(runtime.views[&tabs[0].0].view.session_stores(value, true));
            if profile == x {
                assert!(second.session_stores(0, false));
                assert!(second.session_stores(2, true));
            }
            window.save_session_now().unwrap();
            for (tab, _) in tabs {
                window
                    .browser
                    .tab_engine(tab)
                    .unwrap()
                    .send(Command::Close(tab));
            }
            assert!(deliver(runtime, fake).is_empty());
            runtime.handle_events();
        }
        // A private window saves nothing, whatever it shows.
        let before = std::fs::read(&default_paths.session_file).unwrap();
        let mut private = AppState::new_private_window_with_url(&server.url("private-only"));
        let handle = private.engine_handle(engine);
        private.browser.connect(handle.clone());
        assert!(deliver(runtime, fake).is_empty());
        assert!(runtime.views.values().any(|view| view.view.is_private()));
        private.persist_session_if_changed();
        profiles
            .services(ProfileId::DEFAULT)
            .unwrap()
            .storage()
            .flush_on_close()
            .unwrap();
        assert_eq!(std::fs::read(&default_paths.session_file).unwrap(), before);
        for (tab, _) in private.page_tabs() {
            handle.send(Command::Close(tab));
        }
        assert!(deliver(runtime, fake).is_empty());
        runtime.handle_events();
        drop(private);
        profiles.registry().delete(gone).unwrap();
        (x, y, gone, named, before)
    };
    assert!(fresh(runtime).is_empty());

    // The application starts again. A session from before profiles is the default profile's.
    let legacy = format!(
        r#"{{"version":5,"tabs":[{{"url":"{}","title":""}}],"active_tab":0}}"#,
        server.url("legacy")
    );
    Paths::for_profile_root(&base.join("app"))
        .create_directories()
        .unwrap();
    std::fs::write(&default_paths.session_file, legacy).unwrap();
    let profiles = host(default_paths.clone()).unwrap();
    let mut window = AppState::new(None);
    window.browser.connect(window.engine_handle(engine));
    assert!(deliver(runtime, fake).is_empty());
    let tabs = window.page_tabs();
    assert_eq!(
        tabs.len(),
        1,
        "the legacy session restores into the default profile"
    );
    assert_eq!(
        runtime.views[&tabs[0].0].view.context(),
        context(ProfileId::DEFAULT)
    );
    let handle = window.engine_handle(engine);
    handle.send(Command::Close(tabs[0].0));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    drop((window, profiles));

    // One file restores both windows into their own native contexts.
    std::fs::write(&default_paths.session_file, &saved).unwrap();
    let profiles = host(default_paths.clone()).unwrap();
    let mut first = AppState::new(None);
    let mut rest = first.take_restored_windows();
    assert_eq!(rest.len(), 1);
    let second = first.new_window_from_session(rest.remove(0)).unwrap();
    let mut windows = [first, second].into_iter();
    for (profile, name, value, other) in [(x, "x", 1, 2), (y, "y", 2, 1)] {
        let mut window = windows.next().unwrap();
        window.browser.connect(window.engine_handle(engine));
        window.wake_tabs();
        assert!(deliver(runtime, fake).is_empty());
        let tabs = window.page_tabs();
        let expected = urls(name).to_vec();
        assert_eq!(
            tabs.iter().map(|(_, url)| url.clone()).collect::<Vec<_>>(),
            expected,
            "{name} restores exactly its own tabs"
        );
        for (index, (tab, _)) in tabs.iter().enumerate() {
            let view = &runtime.views[tab].view;
            let (owner, value, other) = if profile == x && index == 1 {
                (BrowsingContextId::Persistent(x, named), other, value)
            } else {
                (context(profile), value, other)
            };
            assert_eq!(view.context(), owner);
            assert!(view.session_stores(value, false));
            assert!(
                !view.session_stores(other, false),
                "{name} sees the other's storage"
            );
        }
        assert!(
            fresh(runtime)
                .iter()
                .all(|tab| !runtime.views[tab].view.is_private())
        );
        for (tab, _) in tabs {
            window
                .browser
                .tab_engine(tab)
                .unwrap()
                .send(Command::Close(tab));
        }
        assert!(deliver(runtime, fake).is_empty());
        runtime.handle_events();
        drop(window);
    }
    drop(profiles);

    // Unavailable profiles and other containers must never fall back to Default.
    let foreign = |identity: SessionIdentity| {
        let mut session = Session::new(
            vec![SessionTab {
                url: server.url("foreign"),
                title: String::new(),
                favicon: None,
                pinned_page: None,
                custom_title: None,
            }],
            0,
        );
        session.set_identity(identity);
        elaris_session::encode(&[session], true).unwrap()
    };
    let refused = [
        foreign(SessionIdentity {
            profile: gone.raw(),
            container: 1,
        }),
        foreign(SessionIdentity {
            profile: 9_999,
            container: 1,
        }),
        foreign(SessionIdentity {
            profile: x.raw(),
            container: 2,
        }),
    ];
    for bytes in refused {
        std::fs::write(&default_paths.session_file, &bytes).unwrap();
        // A fresh storage reads the planted file, as a restarted application would.
        let _profiles = host(default_paths.clone()).unwrap();
        let mut window = AppState::new(None);
        window.browser.connect(window.engine_handle(engine));
        assert!(deliver(runtime, fake).is_empty());
        assert!(
            window.page_tabs().is_empty(),
            "a refused session opens nothing"
        );
        assert!(fresh(runtime).is_empty());
        window
            .browser
            .open_tab(&server.url("after-refusal"))
            .unwrap();
        // Whatever the window saves from here on, the refused file stays as it was written.
        let _ = window.save_session_now();
        assert_eq!(std::fs::read(&default_paths.session_file).unwrap(), bytes);
        // Put away what the window opened, so the next one starts from nothing.
        window.browser.poll();
        let handle = window.engine_handle(engine);
        assert!(deliver(runtime, fake).is_empty());
        for (tab, _) in window.page_tabs() {
            handle.send(Command::Close(tab));
        }
        assert!(deliver(runtime, fake).is_empty());
        runtime.handle_events();
    }
    // Negative control: with its own file back, the same window restores.
    std::fs::write(&default_paths.session_file, &saved).unwrap();
    let profiles = host(default_paths).unwrap();
    let window = AppState::new(None);
    assert_eq!(window.page_tabs().len(), 2);
    drop(window);

    for profile in [x, y] {
        profiles.registry().delete(profile).ok();
    }
}
