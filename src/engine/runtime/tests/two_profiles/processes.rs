// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// The Task Manager is the application's: it lists every process with the contexts it works
/// for, ends one only by the pair it listed, and the profile's next tab after its renderer is
/// ended opens in the profile's own session.
pub(super) fn session_processes(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    let profile = registry.create("Process X").unwrap();
    let handle = engine
        .owned_by(Owner {
            profile,
            container: ContainerId::DEFAULT,
            private: false,
        })
        .leased_by(Some(Arc::new(registry.acquire(profile).unwrap())));
    let ordinary = engine.owned_by(Owner::DEFAULT);
    let server = CacheServer::start();
    let (tx, td) = (TabId::next(), TabId::next());
    open_tab(&handle, tx);
    open_tab(&ordinary, td);
    assert!(deliver(runtime, fake).is_empty());
    assert!(runtime.views[&tx].view.session_stores(1, true));
    for (page_owner, tab, page) in [(&handle, tx, "px"), (&ordinary, td, "pd")] {
        page_owner.send(Command::View(
            tab,
            ViewCommand::Resize {
                width: 320,
                height: 240,
                scale: 1.0,
            },
        ));
        page_owner.send(Command::View(tab, ViewCommand::Load(server.url(page))));
    }
    assert!(deliver(runtime, fake).is_empty());
    // A request reaching the server does not mean the renderer has committed it.
    let mut pending = std::collections::HashSet::from([tx, td]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !pending.is_empty() {
        assert!(Instant::now() < deadline, "pages did not finish loading");
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        for update in runtime.handle_events() {
            if let Update::Tab(tab, TabUpdate::Loading(false)) = update {
                pending.remove(&tab);
            }
        }
    }
    assert_eq!((server.hits("px"), server.hits("pd")), (1, 1));

    let list = |runtime: &mut Runtime| {
        let app = handle.application();
        app.send(Command::Processes(tx));
        let mut updates = deliver(runtime, fake);
        match updates.pop() {
            Some(Update::Processes(tab, Ok(list))) if tab == tx => list,
            other => panic!("expected the process list, got {other:?}"),
        }
    };
    let hosting = |list: &[elaris_core::processes::Process], tab: TabId| {
        list.iter()
            .find(|process| process.tabs.iter().any(|t| t.view == tab.raw()))
            .cloned()
            .expect("a process hosts the tab")
    };
    let mut processes = list(runtime);
    let (mut x, mut d) = (hosting(&processes, tx), hosting(&processes, td));
    // Whom each process works for is identifiable, and no process serves both profiles.
    assert_eq!(
        x.contexts,
        [BrowsingContextId::Persistent(profile, ContainerId::DEFAULT)]
    );
    assert_eq!(
        d.contexts,
        [BrowsingContextId::Persistent(
            ProfileId::DEFAULT,
            ContainerId::DEFAULT
        )]
    );
    assert_ne!(x.id, d.id);

    // An ordinary handle cannot read or end processes: nothing reaches the engine.
    for window in [&handle, &ordinary] {
        window.send(Command::Processes(tx));
        window.send(Command::EndProcess(tx, x.id, x.pid));
    }
    assert_eq!(fake.commands.try_iter().count(), 0);

    // A pair that no longer names the process, such as a replacement under a recycled process
    // ID, ends nothing, and neither does one for the browser's own process.
    handle
        .application()
        .send(Command::EndProcess(tx, x.id, x.pid + 1));
    assert!(matches!(
        deliver(runtime, fake).as_slice(),
        [Update::EndProcessFailed(tab, _)] if *tab == tx
    ));
    let browser = processes.iter().find(|p| p.is_browser()).cloned();
    if let Some(browser) = browser {
        handle
            .application()
            .send(Command::EndProcess(tx, browser.id, browser.pid));
        assert!(matches!(
            deliver(runtime, fake).as_slice(),
            [Update::EndProcessFailed(..)]
        ));
    }
    processes = list(runtime);
    assert_eq!(hosting(&processes, tx).id, x.id);
    assert_eq!(hosting(&processes, td).id, d.id);

    // Ending the renderer reaches only it. The tab's view stays, in its own session with its
    // own storage, and the other profile's renderer carries on.
    handle
        .application()
        .send(Command::EndProcess(tx, x.id, x.pid));
    assert!(deliver(runtime, fake).is_empty());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the process to end"
        );
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
        processes = list(runtime);
        if !processes.iter().any(|process| process.id == x.id) {
            break;
        }
    }
    assert_eq!(hosting(&processes, td).id, d.id);
    // A page loaded before the replacement renderer exists is lost, so wait for it.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !list(runtime)
        .iter()
        .any(|p| p.id != x.id && p.tabs.iter().any(|t| t.view == tx.raw()))
    {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for a replacement renderer"
        );
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
    }
    assert_eq!(
        runtime.views[&tx].view.context(),
        BrowsingContextId::Persistent(profile, ContainerId::DEFAULT)
    );
    // Ending it again, by the pair it was listed under, finds it gone and is not an error, and
    // does not reach whatever the engine started in its place.
    handle
        .application()
        .send(Command::EndProcess(tx, x.id, x.pid));
    assert!(deliver(runtime, fake).is_empty());
    // The tab shows Ladybird's crash page and waits for the user. Closing it and opening
    // another tab of the profile lands in the same session, with the storage the first tab
    // wrote, and the other profile's value still absent.
    handle.send(Command::Close(tx));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    let tx = TabId::next();
    open_tab(&handle, tx);
    assert!(deliver(runtime, fake).is_empty());
    handle.send(Command::View(
        tx,
        ViewCommand::Resize {
            width: 320,
            height: 240,
            scale: 1.0,
        },
    ));
    handle.send(Command::View(tx, ViewCommand::Load(server.url("px2"))));
    assert!(deliver(runtime, fake).is_empty());
    pump_until(runtime, "the new tab to load", || server.hits("px2") == 1);
    assert!(runtime.views[&tx].view.session_stores(1, false));
    assert!(!runtime.views[&tx].view.session_stores(2, false));
    x = hosting(&list(runtime), tx);
    assert_eq!(
        x.contexts,
        [BrowsingContextId::Persistent(profile, ContainerId::DEFAULT)]
    );
    d = hosting(&list(runtime), td);
    assert_eq!(
        runtime.views[&td].view.context(),
        BrowsingContextId::Persistent(ProfileId::DEFAULT, ContainerId::DEFAULT)
    );
    let _ = d;

    for (window, tab) in [(&handle, tx), (&ordinary, td)] {
        window.send(Command::Close(tab));
    }
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    drop(handle);
    registry.delete(profile).unwrap();
}
