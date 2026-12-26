// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Serves two pages on loopback, one per profile, each with two scripts a content blocker rule
/// matches, and records every path requested. Insert the scripts dynamically: parser-inserted
/// scripts can be requested twice by speculative loading, and Shields counts attempts, not URLs.
fn policy_fixture() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let recorded = Arc::clone(&recorded);
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut request = [0; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
                recorded.lock().unwrap().push(path.clone());
                let (kind, body) = if path.ends_with(".js") {
                    ("application/javascript", String::new())
                } else {
                    let who = path.trim_start_matches('/');
                    (
                        "text/html",
                        format!(
                            "<title>start</title><script>\
                             for (const path of ['/{who}.js', '/{who}-another.js']) {{\
                                 const script = document.createElement('script');\
                                 script.src = path; document.head.appendChild(script);\
                             }}</script>\
                             <audio id=a src=\"data:audio/wav;base64,UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YQAAAAA=\"></audio>\
                             <script>a.play().then(() => document.title = 'play:allowed',\
                             e => document.title = 'play:' + e.name)</script>"
                        ),
                    )
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    (port, seen)
}

/// Two profiles chose opposite autoplay and content blocking. Each session follows only its
/// own filter rules, and clearing one profile's data leaves the other's.
pub(super) fn session_policies(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    use crate::engine::{SessionCommand, Update};
    use elaris_core::permissions::AutoplayPolicy;

    let [x, y] = ["Policy X", "Policy Y"].map(|name| registry.create(name).unwrap());
    let handle = |profile| {
        engine
            .owned_by(Owner {
                profile,
                container: ContainerId::DEFAULT,
                private: false,
            })
            .leased_by(Some(Arc::new(registry.acquire(profile).unwrap())))
    };
    let [hx, hy] = [handle(x), handle(y)];
    let policy = |handle: &Engine, enabled, rules: &str| {
        Command::Shields(
            handle.owner.key(),
            crate::shields::Policy {
                enabled,
                rules: Arc::new(std::ffi::CString::new(rules).unwrap()),
                ..Default::default()
            },
        )
    };
    hx.send(policy(&hx, true, "||127.0.0.1^$script"));
    hx.send(Command::SetAutoplay(AutoplayPolicy::Block, Vec::new()));
    hy.send(policy(&hy, false, "||unrelated.test^"));
    hy.send(Command::SetAutoplay(AutoplayPolicy::Allow, Vec::new()));
    assert!(deliver(runtime, fake).is_empty());

    let (tx, ty) = (TabId::next(), TabId::next());
    open_tab(&hx, tx);
    open_tab(&hy, ty);
    assert!(deliver(runtime, fake).is_empty());
    let blocking =
        |runtime: &Runtime, tab| runtime.views[&tab].view.session_content_blocking().unwrap();
    assert_eq!(blocking(runtime, tx), (true, 0));
    assert_eq!(blocking(runtime, ty), (false, 0));

    // A profile that chose nothing gets Elaris's defaults, not what another profile chose.
    let z = registry.create("Policy Z").unwrap();
    let hz = handle(z);
    let tz = TabId::next();
    open_tab(&hz, tz);
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(blocking(runtime, tz), (true, 0));
    hz.send(Command::Close(tz));
    assert!(deliver(runtime, fake).is_empty());

    let (port, seen) = policy_fixture();
    hy.send(policy(&hy, true, "||unrelated.test^"));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(blocking(runtime, ty), (true, 0));
    let titles = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let pump = |runtime: &mut Runtime| {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out: {:?} {:?}",
            seen.lock().unwrap(),
            titles.lock().unwrap()
        );
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(4)))
            .unwrap();
        for update in runtime.handle_events() {
            if let Update::Tab(tab, TabUpdate::Title(title)) = update {
                titles.lock().unwrap().insert(tab, title);
            }
        }
    };
    for (tab, who) in [(tx, "x"), (ty, "y")] {
        runtime
            .views
            .get_mut(&tab)
            .unwrap()
            .view
            .load(&format!("http://127.0.0.1:{port}/{who}"))
            .unwrap();
    }
    let requested = |path: &str| seen.lock().unwrap().iter().any(|seen| seen == path);
    let title = |tab| titles.lock().unwrap().get(&tab).cloned();
    let played = |tab| title(tab).is_some_and(|title| title.starts_with("play:"));
    while !(requested("/y.js") && requested("/y-another.js") && played(tx) && played(ty)) {
        pump(runtime);
    }
    // Settle, so a blocked request that was merely late would have arrived.
    let settled = std::time::Instant::now() + Duration::from_millis(750);
    while std::time::Instant::now() < settled {
        pump(runtime);
    }
    assert!(requested("/x") && requested("/y"));
    assert!(!requested("/x.js"), "X blocks scripts and Y does not");
    assert!(!requested("/x-another.js"));
    assert_eq!(
        runtime.views[&tx]
            .view
            .shields_snapshot(None)
            .unwrap()
            .blocked,
        2
    );
    assert_eq!(
        runtime.views[&ty]
            .view
            .shields_snapshot(None)
            .unwrap()
            .blocked,
        0
    );
    hy.send(policy(&hy, false, "||unrelated.test^"));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(title(tx).as_deref(), Some("play:NotAllowedError"));
    assert_ne!(title(ty).as_deref(), Some("play:NotAllowedError"));

    let mut exempt = runtime.session_settings[&hx.owner.key()]
        .shields
        .clone()
        .unwrap();
    exempt.exceptions.push("127.0.0.1".into());
    hx.send(Command::Shields(hx.owner.key(), exempt.clone()));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(blocking(runtime, tx), (true, 1));
    runtime.views[&tx]
        .view
        .shields_snapshot(Some(true))
        .unwrap();
    runtime
        .views
        .get_mut(&tx)
        .unwrap()
        .view
        .load(&format!("http://127.0.0.1:{port}/exempt"))
        .unwrap();
    while !requested("/exempt-another.js") {
        pump(runtime);
    }
    let snapshot = runtime.views[&tx].view.shields_snapshot(None).unwrap();
    assert_eq!(snapshot.blocked, 0);
    assert!(!snapshot.logging && snapshot.log.is_empty());
    exempt.exceptions.clear();
    hx.send(Command::Shields(hx.owner.key(), exempt));
    assert!(deliver(runtime, fake).is_empty());

    // Clearing X's site data leaves Y's, and leaves both views open.
    assert!(runtime.views[&tx].view.session_stores(1, true));
    assert!(runtime.views[&ty].view.session_stores(2, true));
    let (reply, cleared) = ClearReply::new();
    hx.send(Command::ClearBrowsingData(
        None,
        elaris::engine_api::BrowsingData {
            cache: true,
            site_data: true,
            download_history: false,
        },
        reply,
    ));
    assert!(deliver(runtime, fake).is_empty());
    let settled = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < settled {
        pump(runtime);
    }
    assert_eq!(cleared.try_recv(), Ok(Ok(())));
    assert!(runtime.views[&tx].view.session_stores(0, false));
    assert!(runtime.views[&ty].view.session_stores(2, false));
    assert!(is_open(
        runtime,
        ContextKey::Persistent(x, ContainerId::DEFAULT)
    ));
    // Y's own policies survived X's clear, and X kept its own.
    assert_eq!(blocking(runtime, tx), (true, 0));
    assert_eq!(blocking(runtime, ty), (false, 0));
    // A profile cannot clear another's data by naming its scope.
    hy.send(Command::InSession(
        hx.session_scope().unwrap(),
        SessionCommand::ClearBrowsingData(None, Default::default(), ClearReply::new().0),
    ));
    assert_eq!(fake.commands.try_iter().count(), 0);

    for (handle, tab) in [(&hx, tx), (&hy, ty)] {
        handle.send(Command::Close(tab));
    }
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    drop((hx, hy, hz));
    for profile in [x, y, z] {
        registry.delete(profile).unwrap();
    }
    assert!(deliver(runtime, fake).is_empty());
}
