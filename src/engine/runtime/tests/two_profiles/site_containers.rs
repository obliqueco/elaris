// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::path::Path;

const TEST: &str = "engine::runtime::tests::two_profiles::site_containers::\
                    site_containers_keep_one_origins_sign_ins_storage_and_workers_apart";
const PHASE: &str = "ELARIS_SITE_CONTAINER_PHASE";
const HOME: &str = "ELARIS_SITE_CONTAINER_HOME";
const ORIGIN: &str = "ELARIS_SITE_CONTAINER_ORIGIN";

/// What a session that never signed in must report. `network` is the server's own answer, which
/// only a service worker replaces.
const EMPTY: &str =
    "sent= local=null database=null workers=0 controller=none cache=none token=network";

/// What a session signed in as `who` must report.
fn signed_in(who: &str) -> String {
    format!(
        "sent=who={who} local={who} database={who} workers=1 controller={who}.js cache={who} token={who}"
    )
}

/// What the ordinary session reports after a restart. Elaris runs Ladybird headless, and a headless
/// Ladybird keeps the ordinary session's IndexedDB, service workers and Cache Storage in memory
/// only, because another process may share its profile.
const ORDINARY_RESTARTED: &str = "sent=who=ordinary local=ordinary database=null workers=0 \
                                  controller=none cache=none token=network";

/// `SENT` is the Cookie header this page's own request carried. The sign-in cookie is HttpOnly,
/// so the network is the only place it can be seen.
const PAGE: &str = r#"<!doctype html><script>
const sent = SENT;
const [path, visit] = [location.pathname, location.search.slice(1)];
const finished = request => new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
});
async function database(who) {
    const opening = indexedDB.open('site', 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore('values');
    const db = await finished(opening);
    try {
        const transaction = db.transaction('values', who ? 'readwrite' : 'readonly');
        const values = transaction.objectStore('values');
        if (!who)
            return await finished(values.get('who')) ?? null;
        await new Promise((resolve, reject) => {
            transaction.oncomplete = resolve;
            transaction.onabort = () => reject(transaction.error);
            values.put(who, 'who');
        });
    } finally {
        db.close();
    }
}
async function run() {
    const service = navigator.serviceWorker;
    if (!service)
        throw new Error('this engine has no service workers');
    if (path.startsWith('/site/sign-in/')) {
        const who = path.split('/').pop();
        localStorage.setItem('who', who);
        await database(who);
        await service.register(`/site/${who}.js`, {scope: '/site/'});
        const active = (await service.ready).active.scriptURL.split('/').pop();
        return `signed in with ${active}`;
    }
    const cached = await caches.match('/site/token');
    return [
        `sent=${sent}`,
        `local=${localStorage.getItem('who')}`,
        `database=${await database()}`,
        `workers=${(await service.getRegistrations()).length}`,
        `controller=${service.controller?.scriptURL.split('/').pop() ?? 'none'}`,
        `cache=${cached ? await cached.text() : 'none'}`,
        `token=${await (await fetch('/site/token', {cache: 'no-store'})).text()}`,
    ].join(' ');
}
run().then(
    report => document.title = `${visit}|${report}`,
    error => document.title = `${visit}|failed: ${error.name}: ${error.message}`);
</script>"#;

/// Each session registers a script of its own at the one scope they share.
const WORKER: &str = r#"
self.addEventListener('install', event => event.waitUntil(
    caches.open('site').then(cache => cache.put('/site/token', new Response('WHO')))));
self.addEventListener('fetch', event => {
    if (new URL(event.request.url).pathname === '/site/token')
        event.respondWith(caches.match('/site/token'));
});
"#;

fn answer(request: &str) -> String {
    let target = request_target(request);
    let path = target.split('?').next().unwrap_or("");
    let sent = request
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("cookie"))
        .map_or("", |(_, value)| value.trim());
    let mut sign_in = String::new();
    let (kind, body) = if path == "/site/token" {
        ("text/plain", "network".to_owned())
    } else if let Some(who) = path
        .strip_prefix("/site/")
        .and_then(|name| name.strip_suffix(".js"))
    {
        ("text/javascript", WORKER.replace("WHO", who))
    } else {
        if let Some(who) = path.strip_prefix("/site/sign-in/") {
            sign_in = format!("Set-Cookie: who={who}; Path=/; Max-Age=86400; HttpOnly\r\n");
        }
        ("text/html", PAGE.replace("SENT", &format!("{sent:?}")))
    };
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\n{sign_in}Cache-Control: no-store\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// One of the sessions under test, through the handle its window would hold.
struct Session {
    name: &'static str,
    key: ContextKey,
    handle: Engine,
}

struct Browser {
    runtime: Runtime,
    fake: crate::engine::FakeEngine,
    origin: String,
    visits: usize,
}

impl Browser {
    fn open(&mut self, session: &Session) -> TabId {
        let tab = TabId::next();
        open_tab(&session.handle, tab);
        session.handle.send(Command::View(
            tab,
            ViewCommand::Resize {
                width: 320,
                height: 240,
                scale: 1.0,
            },
        ));
        let errors = deliver(&mut self.runtime, &self.fake);
        assert!(errors.is_empty(), "{} could not open", session.name);
        let ContextKey::Persistent(profile, container) = session.key else {
            unreachable!("every session here is persistent");
        };
        assert_eq!(
            self.runtime.views[&tab].view.context(),
            BrowsingContextId::Persistent(profile, container),
            "{} opened in another session",
            session.name
        );
        tab
    }

    /// Loads `path` and returns what that visit's page reported.
    fn visit(&mut self, session: &Session, tab: TabId, path: &str) -> String {
        self.visits += 1;
        let visit = format!("{}|", self.visits);
        let url = format!("{}/site/{path}?{}", self.origin, self.visits);
        session
            .handle
            .send(Command::View(tab, ViewCommand::Load(url)));
        assert!(deliver(&mut self.runtime, &self.fake).is_empty());
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut last = String::new();
        loop {
            assert!(
                Instant::now() < deadline,
                "{} never reported from {path}, last title {last:?}",
                session.name
            );
            self.runtime
                .ladybird
                .wait(Some(Duration::from_millis(10)))
                .unwrap();
            for update in self.runtime.handle_events() {
                if let Update::Tab(id, TabUpdate::Title(title)) = update
                    && id == tab
                {
                    if let Some(report) = title.strip_prefix(&visit) {
                        return report.to_owned();
                    }
                    last = title;
                }
            }
        }
    }

    fn expect(&mut self, session: &Session, tab: TabId, report: &str) {
        assert_eq!(
            self.visit(session, tab, "check"),
            report,
            "{}",
            session.name
        );
    }

    fn sign_in(&mut self, session: &Session, tab: TabId) {
        assert_eq!(
            self.visit(session, tab, &format!("sign-in/{}", session.name)),
            format!("signed in with {}.js", session.name)
        );
    }

    /// Closes a container's views and waits for its native session to go with them.
    fn close(&mut self, session: &Session, tabs: &[TabId]) {
        for tab in tabs {
            session.handle.send(Command::Close(*tab));
        }
        assert!(deliver(&mut self.runtime, &self.fake).is_empty());
        // An idle service worker may take ten seconds to stop.
        let deadline = Instant::now() + Duration::from_secs(40);
        while is_open(&self.runtime, session.key) {
            assert!(Instant::now() < deadline, "{} never closed", session.name);
            self.runtime
                .ladybird
                .wait(Some(Duration::from_millis(10)))
                .unwrap();
            self.runtime.handle_events();
        }
    }
}

fn run_phase(phase: &str, base: &Path, origin: String) {
    let paths = Paths::for_profile_root(&base.join("app"));
    let engine_profile = paths.profile_dir.clone();
    let registry = ProfileRegistry::open(paths).unwrap();
    let profile = registry.acquire(ProfileId::DEFAULT).unwrap();
    if phase == "seed" {
        assert!(profile.containers().unwrap().is_empty());
        for (name, color) in [("work", "blue"), ("personal", "green")] {
            profile.create_container(name, color).unwrap();
        }
    }
    let containers = profile.containers().unwrap();
    assert_eq!(containers.len(), 2);
    assert!(
        profile
            .native_roots(ContainerId::DEFAULT)
            .unwrap()
            .is_none(),
        "the ordinary session is the engine's own"
    );

    let (runtime, _) = Runtime::start(engine_profile, None).unwrap();
    let (engine, fake) = Engine::fake();
    let mut browser = Browser {
        runtime,
        fake,
        origin,
        visits: 0,
    };
    let ordinary = Session {
        name: "ordinary",
        key: ContextKey::DEFAULT,
        handle: engine.owned_by(Owner::DEFAULT),
    };
    let [(work, work_roots), (personal, personal_roots)] = ["work", "personal"].map(|name| {
        let container = containers.iter().find(|info| info.name == name).unwrap().id;
        assert_ne!(container, ContainerId::DEFAULT);
        let lease = Arc::new(profile.in_container(container).unwrap());
        let roots = lease.native_roots(container).unwrap().unwrap();
        let session = Session {
            name,
            key: ContextKey::Persistent(ProfileId::DEFAULT, container),
            handle: ordinary.handle.in_container(&lease).unwrap(),
        };
        (session, roots)
    });
    assert_ne!(work.key, personal.key);
    assert_ne!(work_roots.data, personal_roots.data);
    assert_ne!(work_roots.cache, personal_roots.cache);

    let ordinary_tab = browser.open(&ordinary);
    let work_tab = browser.open(&work);
    let personal_tab = browser.open(&personal);
    let sessions = [
        (&ordinary, ordinary_tab),
        (&work, work_tab),
        (&personal, personal_tab),
    ];
    if phase == "seed" {
        for (session, tab) in sessions {
            browser.expect(session, tab, EMPTY);
        }
        // After each sign-in, those still to come see nothing and those before keep their own.
        for signed in 0..sessions.len() {
            let (session, tab) = sessions[signed];
            browser.sign_in(session, tab);
            for (index, (session, tab)) in sessions.into_iter().enumerate() {
                let report = if index <= signed {
                    signed_in(session.name)
                } else {
                    EMPTY.to_owned()
                };
                browser.expect(session, tab, &report);
            }
        }
        // A second tab shares its container's session, so the separation is by container.
        let peer = browser.open(&work);
        browser.expect(&work, peer, &signed_in("work"));

        // Closing and reopening one container disturbs neither it nor the sessions left open.
        browser.close(&work, &[work_tab, peer]);
        browser.expect(&ordinary, ordinary_tab, &signed_in("ordinary"));
        browser.expect(&personal, personal_tab, &signed_in("personal"));
        let work_tab = browser.open(&work);
        browser.expect(&work, work_tab, &signed_in("work"));
        browser.close(&work, &[work_tab]);
    } else {
        // Compared together, so a failure shows what every session kept.
        let reports = sessions.map(|(session, tab)| browser.visit(session, tab, "check"));
        assert_eq!(
            reports,
            [
                ORDINARY_RESTARTED.to_owned(),
                signed_in("work"),
                signed_in("personal"),
            ]
        );
        browser.close(&work, &[work_tab]);
    }
    browser.close(&personal, &[personal_tab]);
    browser.runtime.close();
}

/// Two containers of one profile and the ordinary session visit one origin, sign in as different
/// people, and keep their own cookies, storage and service worker. After a restart both containers
/// still have all of it, and the ordinary session has its cookies and local storage. Every phase
/// is a fresh process, because the ordinary session closes only with its engine. An engine without
/// service workers fails the test rather than skipping them.
#[test]
fn site_containers_keep_one_origins_sign_ins_storage_and_workers_apart() {
    if let Ok(phase) = std::env::var(PHASE) {
        let base = PathBuf::from(std::env::var_os(HOME).unwrap());
        run_phase(&phase, &base, std::env::var(ORIGIN).unwrap());
        std::fs::write(base.join(phase), "").unwrap();
        return;
    }
    let _turn = one_engine_at_a_time();
    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let server = CacheServer::serve(std::net::SocketAddr::from(([127, 0, 0, 1], 0)), answer);
    let origin = format!("http://{}", server.address);
    for phase in ["seed", "reopen"] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(PHASE, phase)
            .env(HOME, &base)
            .env(ORIGIN, &origin)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(180);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("{phase} did not finish");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "{phase} failed");
        // A filter that matches no test also exits successfully.
        assert!(base.join(phase).exists(), "{phase} never ran");
    }
}
