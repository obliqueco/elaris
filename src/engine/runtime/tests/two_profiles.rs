// SPDX-License-Identifier: GPL-3.0-only

mod cache_reload;
mod downloads;
mod host_downloads;
mod lifecycle;
mod policies;
mod processes;
mod restoration;
mod settings;
mod site_containers;
mod suggestions;
use cache_reload::{session_cache_reload, session_dormant_cache_clear};
use downloads::{page_downloads, session_downloads};
use host_downloads::session_host_downloads;
use lifecycle::session_lifecycle;
use policies::session_policies;
use processes::session_processes;
use restoration::session_restoration;
use settings::session_settings;
use suggestions::session_suggestions;

use super::*;
use crate::engine::{Engine, Owner, SessionScope};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::paths::Paths;
use elaris_core::profiles::{ProfileRegistry, ProfileState};

/// Ladybird's application is one per process, so tests that start a runtime take turns.
fn one_engine_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ENGINE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ENGINE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn open_tab(engine: &Engine, tab: TabId) {
    engine.open(tab, Surface::default(), false, 60.0.into());
}

fn deliver(runtime: &mut Runtime, fake: &crate::engine::FakeEngine) -> Vec<Update> {
    fake.commands
        .try_iter()
        .filter_map(|command| runtime.apply(command))
        .collect()
}

/// A profile whose session cannot open gets an error and no view, and never the default session.
fn a_profile_whose_session_cannot_open_gets_an_error_and_no_view(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    let other = registry.create("Other").unwrap();
    let lease = registry.acquire(other).unwrap();
    let owner = Owner {
        profile: other,
        container: ContainerId::DEFAULT,
        private: false,
    };
    // No directories were given, so the engine has nowhere to open the session.
    let tab = TabId::next();
    open_tab(&engine.owned_by(owner), tab);
    let updates = deliver(runtime, fake);
    assert!(matches!(updates.as_slice(), [Update::Tab(id, TabUpdate::Error(_))] if *id == tab));
    assert!(!runtime.views.contains_key(&tab));

    // A lease of another profile never reaches the engine, so it cannot name this context.
    let foreign = Arc::new(registry.acquire(ProfileId::DEFAULT).unwrap());
    open_tab(
        &engine.owned_by(owner).leased_by(Some(foreign)),
        TabId::next(),
    );
    assert_eq!(fake.commands.try_iter().count(), 0);
    // A working profile still opens afterwards.
    let tab = TabId::next();
    open_tab(
        &engine.owned_by(owner).leased_by(Some(Arc::new(lease))),
        tab,
    );
    assert!(deliver(runtime, fake).is_empty());
    assert!(runtime.views.contains_key(&tab));

    // The view it has is in its own session, so an open naming another is refused.
    let refused = runtime.apply(Command::Open(
        tab,
        Surface::default(),
        ViewContext::DEFAULT,
        60.0.into(),
        0,
    ));
    assert!(matches!(refused, Some(Update::Tab(id, TabUpdate::Error(_))) if id == tab));
    assert_eq!(
        runtime.views[&tab].view.context().key(),
        ContextKey::Persistent(other, ContainerId::DEFAULT)
    );
}

#[test]
fn views_open_in_their_own_profiles_session_and_never_the_default() {
    // Ladybird binds to the first thread that starts it, so one test runs every scenario.
    let _turn = one_engine_at_a_time();
    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let registry = ProfileRegistry::open(Paths::for_profile_root(&base.join("app"))).unwrap();
    let [first, second] = ["First", "Second"].map(|name| registry.create(name).unwrap());
    let leases = [first, second].map(|id| Arc::new(registry.acquire(id).unwrap()));
    let owner = |profile| Owner {
        profile,
        container: ContainerId::DEFAULT,
        private: false,
    };

    let engine_profile = base.join("engine");
    std::fs::create_dir_all(&engine_profile).unwrap();
    let (mut runtime, _) = Runtime::start(engine_profile, None).unwrap();
    let (engine, fake) = Engine::fake();
    let [one, two] = [0, 1].map(|index| {
        let owner = owner([first, second][index]);
        engine
            .owned_by(owner)
            .leased_by(Some(Arc::clone(&leases[index])))
    });
    let (a, b, ordinary) = (TabId::next(), TabId::next(), TabId::next());

    // Interleaved: both profiles open views and the default profile opens its own.
    open_tab(&one, a);
    open_tab(&two, b);
    engine
        .owned_by(Owner::DEFAULT)
        .open(ordinary, Surface::default(), false, 60.0.into());
    assert!(deliver(&mut runtime, &fake).is_empty());

    let key = |tab| runtime.views[&tab].view.context();
    assert_ne!(key(a), key(b));
    assert_ne!(key(a), key(ordinary));
    assert_ne!(key(b), key(ordinary));
    for (tab, value) in [(a, 1), (b, 2)] {
        assert!(runtime.views[&tab].view.session_stores(value, true));
    }
    assert!(runtime.views[&a].view.session_stores(1, false));
    assert!(!runtime.views[&a].view.session_stores(2, false));
    assert!(runtime.views[&b].view.session_stores(2, false));
    assert!(!runtime.views[&b].view.session_stores(1, false));
    // The default session holds neither value.
    assert!(!runtime.views[&ordinary].view.session_stores(1, false));
    assert!(!runtime.views[&ordinary].view.session_stores(2, false));

    // A profile cannot command the other's view, and the refusal never reaches the runtime.
    two.send(Command::View(a, ViewCommand::Reload));
    assert_eq!(fake.commands.try_iter().count(), 0);

    // Closing one profile's view leaves the other's session working.
    one.send(Command::Close(a));
    assert!(deliver(&mut runtime, &fake).is_empty());
    assert!(runtime.views[&b].view.session_stores(2, false));
    a_profile_whose_session_cannot_open_gets_an_error_and_no_view(
        &mut runtime,
        &engine,
        &fake,
        &registry,
    );
    session_lifecycle(&mut runtime, &engine, &fake, &registry);
    session_suggestions(&mut runtime, &engine, &fake, &registry);
    session_downloads(&mut runtime, &engine, &fake, &registry, &base);
    session_settings(&mut runtime, &engine, &fake, &registry);
    session_policies(&mut runtime, &engine, &fake, &registry);
    session_cache_reload(&mut runtime, &engine, &fake, &registry);
    session_dormant_cache_clear(&mut runtime, &engine, &fake, &registry);
    session_processes(&mut runtime, &engine, &fake, &registry);
    session_restoration(&mut runtime, &engine, &fake);
    session_host_downloads(&mut runtime, &engine, &fake, &registry);
    page_downloads(&mut runtime, &engine, &fake, &registry, &base);
    session_quit_cleanup(&mut runtime, &engine, &fake, &registry);
    runtime.close();
}

fn session_quit_cleanup(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    let profiles = ["Quit X", "Quit Y"].map(|name| registry.create(name).unwrap());
    let leases = profiles.map(|id| Arc::new(registry.acquire(id).unwrap()));
    let handles = leases.each_ref().map(|lease| {
        engine
            .owned_by(Owner {
                profile: lease.id(),
                container: ContainerId::DEFAULT,
                private: false,
            })
            .leased_by(Some(Arc::clone(lease)))
    });
    let stores = |runtime: &mut Runtime, handle: &Engine, value, seed| {
        let tab = TabId::next();
        open_tab(handle, tab);
        assert!(deliver(runtime, fake).is_empty());
        assert!(runtime.views[&tab].view.session_stores(value, seed));
    };
    stores(runtime, &handles[0], 1, true);
    stores(runtime, &handles[1], 2, true);
    let data = elaris::engine_api::BrowsingData {
        site_data: true,
        ..Default::default()
    };
    let scope = |lease: &Arc<ProfileLease>| {
        Some(SessionScope {
            key: ContextKey::Persistent(lease.id(), ContainerId::DEFAULT),
            lease: Arc::clone(lease),
        })
    };
    let first_request = runtime.next_clear_request;
    runtime
        .clear_on_quit(vec![(scope(&leases[0]), data)])
        .unwrap();
    assert!(runtime.views.is_empty());
    stores(runtime, &handles[0], 0, false);
    stores(runtime, &handles[1], 2, false);

    runtime.events.borrow_mut().push((
        0,
        Event::BrowsingDataCleared {
            request: first_request,
            cleared: false,
        },
    ));
    runtime
        .clear_on_quit(vec![(scope(&leases[1]), data)])
        .unwrap();
    stores(runtime, &handles[1], 0, false);
}

/// Whether `key`'s native session is open in the runtime, and so holds its profile's lease.
fn is_open(runtime: &Runtime, key: ContextKey) -> bool {
    runtime.sessions.contains_key(&key)
}

fn request_target(request: &str) -> &str {
    request.split_whitespace().nth(1).unwrap_or("")
}

/// Serves pages on loopback until dropped and records each request. The pages are cacheable
/// unless said otherwise, so a test can tell which session went back to the network.
struct CacheServer {
    address: std::net::SocketAddr,
    hits: Arc<std::sync::Mutex<Vec<String>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl CacheServer {
    fn start() -> Self {
        Self::start_on(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    fn start_on(address: std::net::SocketAddr) -> Self {
        Self::serve(address, |request| {
            let path = request_target(request);
            let body = format!("<title>{path}</title>cached");
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: max-age=3600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        })
    }

    /// Answers every request with a small file to save.
    fn attachments() -> Self {
        Self::serve(std::net::SocketAddr::from(([127, 0, 0, 1], 0)), |_| {
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
             Content-Disposition: attachment\r\nContent-Length: 5\r\n\
             Connection: close\r\n\r\nsaved"
                .to_owned()
        })
    }

    /// Answers each request with what `respond` makes of its request line and headers.
    fn serve(address: std::net::SocketAddr, respond: fn(&str) -> String) -> Self {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind(address).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, done) = (Arc::clone(&hits), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut bytes = [0; 1024];
                    match stream.read(&mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&bytes[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&request);
                let response = respond(&request);
                seen.lock()
                    .unwrap()
                    .push(request_target(&request).to_owned());
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            address,
            hits,
            stop,
            thread: Some(thread),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{path}", self.address)
    }

    fn hits(&self, path: &str) -> usize {
        let path = format!("/{path}");
        self.hits
            .lock()
            .unwrap()
            .iter()
            .filter(|hit| **hit == path)
            .count()
    }
}

impl Drop for CacheServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Runs the engine until `done`, failing the test if it takes too long.
fn pump_until(runtime: &mut Runtime, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
    }
}

#[test]
fn a_tab_of_a_profile_the_engine_does_not_serve_cannot_open_in_the_default_session() {
    let (engine, fake) = Engine::fake();
    let owner = Owner {
        profile: {
            let home = tempfile::tempdir().unwrap();
            let registry = ProfileRegistry::open(Paths::for_profile_root(home.path())).unwrap();
            registry.create("Other").unwrap()
        },
        container: ContainerId::DEFAULT,
        private: false,
    };
    let handle = engine.owned_by(owner);
    // Sent by hand, bypassing the context the handle gives it: refused at the host.
    handle.send(Command::Open(
        TabId::next(),
        Surface::default(),
        ViewContext::DEFAULT,
        60.0.into(),
        0,
    ));
    assert_eq!(fake.commands.try_iter().count(), 0);
    assert_ne!(owner.profile, ProfileId::DEFAULT);
}
