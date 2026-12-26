// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Save Link As and Retry start in the session of the window that asked, for each of two
/// profiles: the bytes come from that profile's own address, land where it chose, and a private
/// window starts nothing.
pub(super) fn session_host_downloads(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    use crate::browser::Browser;
    use crate::engine::SessionCommand;
    use elaris_core::downloads::Status;
    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let profiles = ["Host X", "Host Y"].map(|name| registry.create(name).unwrap());
    let handles = profiles.map(|profile| {
        engine
            .owned_by(Owner {
                profile,
                container: ContainerId::DEFAULT,
                private: false,
            })
            .leased_by(Some(Arc::new(registry.acquire(profile).unwrap())))
    });
    let dirs = ["x", "y"].map(|name| base.join(format!("host-{name}")));
    for dir in &dirs {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut browsers = [0, 1].map(|index| {
        let mut browser = Browser::default();
        let profile = profiles[index];
        browser.start_in_profile(profile, Some(Arc::new(registry.acquire(profile).unwrap())));
        let downloads = Arc::default();
        browser.share_downloads(profile, Arc::clone(&downloads));
        browser.share_profile_downloads(profile, downloads);
        browser.connect(handles[index].clone());
        browser
    });
    for (handle, dir) in handles.iter().zip(&dirs) {
        handle.send(Command::InSession(
            handle.session_scope().unwrap(),
            SessionCommand::Directory(Some(dir.clone())),
        ));
    }
    let servers = [CacheServer::start(), CacheServer::start()];

    let run_until = |runtime: &mut Runtime,
                     browsers: &mut [Browser; 2],
                     what: &str,
                     done: &dyn Fn(&[Browser; 2]) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            for update in deliver(runtime, fake) {
                fake.updates.send(update).unwrap();
            }
            runtime
                .ladybird
                .wait(Some(Duration::from_millis(5)))
                .unwrap();
            for update in runtime.handle_events() {
                fake.updates.send(update).unwrap();
            }
            for browser in browsers.iter_mut() {
                browser.poll();
            }
            if done(browsers) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?}",
                browsers.each_ref().map(Browser::downloads)
            );
        }
    };
    let status = |browser: &Browser, id| {
        browser
            .downloads()
            .iter()
            .find(|download| download.id == id)
            .map(|download| download.status)
    };

    // Save Link As: the destination is the window's choice, the address its own profile's.
    let saved = [0, 1].map(|index| {
        let request =
            elaris_core::downloads::Request::new(servers[index].url(&format!("file-{index}")))
                .destination(dirs[index].join("saved.txt"));
        browsers[index]
            .start_download(request, profiles[index])
            .unwrap()
    });
    run_until(runtime, &mut browsers, "both saves", &|browsers| {
        (0..2).all(|i| status(&browsers[i], saved[i]) == Some(Status::Completed))
    });
    for index in 0..2 {
        let text = std::fs::read_to_string(dirs[index].join("saved.txt")).unwrap();
        assert!(
            text.contains(&format!("/file-{index}")),
            "the bytes came from its own server"
        );
        assert_eq!(servers[index].hits(&format!("file-{index}")), 1);
        assert_eq!(servers[1 - index].hits(&format!("file-{index}")), 0);
        let other = 1 - index;
        assert!(status(&browsers[other], saved[index]).is_none());
        assert!(!dirs[other].join("saved.txt").exists() || other != index);
    }
    assert_ne!(
        std::fs::read_to_string(dirs[0].join("saved.txt")).unwrap(),
        std::fs::read_to_string(dirs[1].join("saved.txt")).unwrap(),
        "each profile saved what its own server sent"
    );

    // Retry: an address that refused the first time, served by the time the retry runs. It is
    // the same profile's session that asks again, and the other profile never sees it.
    let reserved = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = reserved.local_addr().unwrap();
    drop(reserved);
    let failed = browsers[0]
        .start_download(
            elaris_core::downloads::Request::new(format!("http://{address}/retry")),
            profiles[0],
        )
        .unwrap();
    run_until(
        runtime,
        &mut browsers,
        "the refused download",
        &|browsers| status(&browsers[0], failed) == Some(Status::Failed),
    );
    let retry_server = CacheServer::start_on(address);
    let retried = browsers[0].retry_download(failed).unwrap();
    assert!(
        status(&browsers[0], failed).is_none(),
        "in place of the old record"
    );
    run_until(runtime, &mut browsers, "the retry", &|browsers| {
        status(&browsers[0], retried) == Some(Status::Completed)
    });
    assert_eq!(retry_server.hits("retry"), 1);
    assert!(servers.iter().all(|server| server.hits("retry") == 0));
    assert!(
        browsers[1]
            .downloads()
            .iter()
            .all(|download| download.id == saved[1])
    );

    // A private window starts nothing, whatever it asks.
    let mut private = Browser::default();
    private.private = true;
    private.connect(handles[0].clone());
    assert!(
        private
            .start_download(
                elaris_core::downloads::Request::new(servers[0].url("private")),
                elaris_core::context::ProfileId::DEFAULT
            )
            .is_err()
    );
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(servers[0].hits("private"), 0);

    drop((browsers, private, handles));
    for profile in profiles {
        registry.delete(profile).ok();
    }
}
