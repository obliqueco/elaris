// SPDX-License-Identifier: GPL-3.0-only

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::SystemTime;

use super::*;

#[test]
fn bundled_privacy_rules_follow_trackers_without_downloads() {
    let home = tempfile::tempdir().unwrap();
    let mut manager = Manager::read_only(home.path()).unwrap();
    let trackers = BTreeSet::from([ContentBlockList::EasyPrivacy]);
    assert_eq!(
        manager.cached(&trackers, false),
        elaris_core::shields::PRIVACY_RULES
    );
    assert!(
        manager
            .cached(&BTreeSet::from([ContentBlockList::EasyList]), false)
            .is_empty()
    );
}

#[test]
fn aggressive_mode_keeps_the_full_tracker_list_without_payment_exceptions() {
    let home = tempfile::tempdir().unwrap();
    let mut manager = Manager::read_only(home.path()).unwrap();
    let trackers = BTreeSet::from([ContentBlockList::EasyPrivacy]);
    let list = builtin(ContentBlockList::EasyPrivacy);
    let rule = "||m.stripe.com^$third-party,domain=~stripe.network\n";
    store::save(home.path(), &list, rule, 0, None).unwrap();

    assert_eq!(
        manager.cached(&trackers, true),
        format!("{}{rule}", elaris_core::shields::AGGRESSIVE_PRIVACY_RULES)
    );
    assert_eq!(
        manager.cached(&trackers, false),
        format!("{}{rule}", elaris_core::shields::PRIVACY_RULES)
    );
}

#[test]
fn custom_lists_are_profile_local_and_private_access_is_read_only() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("first");
    let other = home.path().join("second");
    let none = BTreeSet::new();
    let mut writer = Manager::open(&root, None).unwrap();
    writer.import("My filters", "||local.example^").unwrap();
    let id = writer.lists()[0].identifier.clone();
    assert!(writer.remove("../first").is_err());
    assert!(writer.remove("easyList").is_err());
    let mut private = Manager::read_only(&root).unwrap();
    assert_eq!(private.cached(&none, false), "||local.example^\n");
    assert!(private.import("Other", "||other.example^").is_err());
    assert!(private.remove(&id).is_err());
    assert!(private.subscribe("https://example.org/").is_err());
    private.refresh(&none, true, true, || panic!("private refresh"));
    assert!(Manager::read_only(&other).unwrap().lists().is_empty());
    assert!(!other.exists());
    let mut second = Manager::open(&other, None).unwrap();
    assert!(second.cached(&none, false).is_empty());
    assert!(second.remove(&id).is_err());
    writer.remove(&id).unwrap();
    assert!(Manager::open(&root, None).unwrap().lists().is_empty());
}

#[test]
fn custom_rule_order_is_stable_across_restarts() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    manager.import("First", "||first.example^").unwrap();
    manager.import("Second", "||second.example^").unwrap();
    manager
        .custom
        .sort_by(|a, b| b.identifier.cmp(&a.identifier));
    let mut reopened = Manager::read_only(root.path()).unwrap();
    assert_eq!(
        manager.cached(&BTreeSet::new(), false),
        reopened.cached(&BTreeSet::new(), false)
    );
}

#[test]
fn shields_ad_sources_limit_the_rules_published_from_a_warm_cache() {
    use crate::shields::{Job, Service, Window};
    use elaris_core::{context::ProfileId, paths::Paths, profiles::ProfileRegistry};
    let home = tempfile::tempdir().unwrap();
    let registry = ProfileRegistry::open(Paths::for_profile_root(home.path())).unwrap();
    let lease = registry.acquire(ProfileId::DEFAULT).unwrap();
    let root = lease.paths().application_dir.join("Shields");
    let manager = Manager::open(&root, None).unwrap();
    let ads = BTreeSet::from([ContentBlockList::EasyList]);
    for list in manager.sources(&ads, false) {
        let rule = format!("||{}.example^", list.identifier);
        store::save(&root, &list, &rule, 0, None).unwrap();
    }
    let mut config = elaris_core::config::parse(
        "[content_blocking]\neasyprivacy = false\nad_sources = ['brave']",
    )
    .unwrap()
    .settings
    .content_blocking;
    let service = Service::default();
    let lease = std::sync::Arc::new(lease);
    let load = |config: &elaris_core::settings::ContentBlocking, private| {
        service.configure(lease.clone(), config, private);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        assert!(service.submit(Job::Barrier(tx)));
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    };
    load(&config, true);
    let policy = service.policy(&config, true);
    let rules = policy.filters().unwrap().to_str().unwrap();
    assert!(rules.contains("||braveFirstParty.example^"), "{rules}");
    assert!(
        rules.lines().all(|rule| rule.starts_with("||brave")),
        "{rules}"
    );
    let mut window = Window::default();
    assert!(service.poll(&mut window, &mut Vec::new()));
    assert_eq!(window.loaded_ads, BTreeMap::from([(AdSource::Brave, 5)]));

    config.ad_sources = AdSource::ALL.into();
    load(&config, false);
    let combined = service.policy(&config, false);
    let rules = combined.filters().unwrap().to_str().unwrap();
    assert_eq!(rules.lines().count(), 11);
    config.ad_sources = [AdSource::UBlockOrigin].into();
    load(&config, false);
    for private in [false, true] {
        let policy = service.policy(&config, private);
        let rules = policy.filters().unwrap().to_str().unwrap();
        assert_eq!(rules.lines().count(), 4);
        assert!(rules.lines().all(|rule| rule.starts_with("||uBlock")));
    }
    assert!(service.poll(&mut window, &mut Vec::new()));
    assert_eq!(
        window.loaded_ads,
        BTreeMap::from([(AdSource::UBlockOrigin, 4)])
    );
}

#[test]
fn shields_ad_sources_control_cached_rules_and_both_update_queues() {
    use AdSource::{Brave, EasyList, UBlockOrigin, UrlHaus};
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    let ads = BTreeSet::from([ContentBlockList::EasyList]);
    let combined = manager.sources(&ads, false);
    for list in &combined {
        let rule = format!("||{}.example^", list.identifier);
        store::save(root.path(), list, &rule, 0, Some(SystemTime::UNIX_EPOCH)).unwrap();
    }
    for (sources, prefixes, count) in [
        (BTreeSet::from([EasyList]), &["easyList"][..], 1),
        (BTreeSet::from([UrlHaus]), &["urlHaus"], 1),
        (BTreeSet::from([UBlockOrigin]), &["uBlock"], 4),
        (BTreeSet::from([Brave]), &["brave"], 5),
        (
            BTreeSet::from([UBlockOrigin, Brave]),
            &["uBlock", "brave"],
            9,
        ),
        (BTreeSet::new(), &[], 0),
        (AdSource::ALL.into(), &[""], 11),
    ] {
        manager.ad_sources = sources;
        let expected: Vec<_> = combined
            .iter()
            .filter(|list| {
                prefixes
                    .iter()
                    .any(|prefix| list.identifier.starts_with(prefix))
            })
            .collect();
        assert_eq!(expected.len(), count);
        for force in [false, true] {
            let pending = manager.pending(&ads, false, force);
            assert_eq!(pending.iter().collect::<Vec<_>>(), expected);
        }
        let rules = manager.cached(&ads, false);
        let expected: String = expected
            .iter()
            .map(|list| format!("||{}.example^\n", list.identifier))
            .collect();
        assert_eq!(rules, expected);
    }
    manager.ad_sources = [Brave].into();
    for list in manager.pending(&ads, false, true) {
        store::save(root.path(), &list, "||updated.example^", 0, None).unwrap();
    }
    assert!(manager.pending(&ads, false, false).is_empty());
    assert_eq!(manager.pending(&ads, false, true).len(), 5);
    assert_eq!(
        manager.cached(&ads, false),
        "||updated.example^\n".repeat(5)
    );
    manager.ad_sources.clear();
    manager.import("Custom", "||custom.example^").unwrap();
    let groups = BTreeSet::from([ContentBlockList::EasyList, ContentBlockList::EasyPrivacy]);
    let rules = manager.cached(&groups, true);
    assert!(rules.starts_with(elaris_core::shields::AGGRESSIVE_PRIVACY_RULES));
    assert!(rules.ends_with("||custom.example^\n"));
    assert_eq!(rules.matches("||uBlockQuickFixes.example^").count(), 1);
    assert_eq!(rules.matches("||uBlockUnbreak.example^").count(), 1);
    assert!(!rules.contains("||uBlockFilters.example^"));
    let ids: Vec<_> = manager
        .pending(&groups, true, true)
        .into_iter()
        .map(|list| list.identifier)
        .collect();
    assert_eq!(
        ids,
        [
            "easyPrivacy",
            "uBlockPrivacy",
            "uBlockQuickFixes",
            "uBlockUnbreak",
            "peterLowe",
            "fanboySocial",
            "adguardTracking"
        ]
    );
}

#[test]
fn selected_sources_and_aggressive_extras_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    let all = ContentBlockList::ALL.into_iter().collect();
    let sources = manager.sources(&all, true);
    let urls: BTreeSet<_> = sources
        .iter()
        .map(|list| list.url.as_deref().unwrap())
        .collect();
    assert_eq!(urls.len(), ContentBlockList::ALL.len() + 14 + 2);
    for list in sources {
        let rules = format!("||{}.example^", list.identifier);
        store::save(root.path(), &list, &rules, 2, None).unwrap();
    }
    let selected = BTreeSet::from([ContentBlockList::French]);
    assert_eq!(manager.cached(&selected, false), "||listeFR.example^\n");
    assert_eq!(manager.skipped(), 2);
    let aggressive = manager.cached(&selected, true);
    assert!(aggressive.contains("||fanboySocial.example^"));
    assert!(aggressive.contains("||adguardTracking.example^"));
    assert!(!aggressive.contains("||easyList.example^"));
    assert_eq!(manager.skipped(), 6);
    assert!(manager.cached(&BTreeSet::new(), false).is_empty());
    assert_eq!(manager.skipped(), 0);
    let mut duplicate = builtin(ContentBlockList::French);
    duplicate.identifier = "list-duplicate".into();
    manager.custom.push(duplicate);
    assert_eq!(manager.sources(&selected, false).len(), 1);
    assert_eq!(manager.sources(&BTreeSet::new(), false).len(), 1);
}

#[test]
fn legacy_lists_are_copied_once_and_removals_stick() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("shields");
    let settings = home.path().join("Settings.json");
    let old = home.path().join("Lists");
    fs::create_dir(&old).unwrap();
    fs::write(
        &settings,
        r#"{"contentBlockers":{
        "customSubscriptions":[
            {"identifier":"list-1","enabled":true,"url":"https://example.org/filters"},
            {"identifier":"list-2","enabled":true,"url":"file:///bad"}
        ],
        "localLists":[
            {"identifier":"list-3","enabled":true,"name":"Imported"},
            {"identifier":"list-4","enabled":false,"name":"Disabled"},
            {"identifier":"../secret","enabled":true,"name":"Invalid"}
        ]}}"#,
    )
    .unwrap();
    fs::write(old.join("easyList.txt"), "||ad.example^").unwrap();
    fs::write(
        old.join("list-3.txt"),
        "||local.example^\n||bad.example^$unknownoption",
    )
    .unwrap();
    fs::write(old.join("list-4.txt"), "||disabled.example^").unwrap();
    fs::write(home.path().join("secret.txt"), "||secret.example^").unwrap();
    let legacy = Some((settings.as_path(), old.as_path()));
    let mut manager = Manager::open(&root, legacy).unwrap();
    let selected = BTreeSet::from([ContentBlockList::EasyList]);
    assert_eq!(manager.lists().len(), 2);
    let subscription = manager
        .lists()
        .into_iter()
        .find(|list| list.url.is_some())
        .unwrap();
    assert!(!store::fresh(&root, &subscription));
    assert_eq!(
        manager.cached(&selected, false),
        "||ad.example^\n||local.example^\n"
    );
    assert_eq!(manager.skipped(), 1);
    manager.remove("list-3").unwrap();
    assert!(old.join("list-3.txt").exists());
    let mut reopened = Manager::open(&root, legacy).unwrap();
    assert_eq!(reopened.cached(&selected, false), "||ad.example^\n");
    assert_eq!(reopened.lists(), vec![subscription]);
}

fn serve(replies: Vec<String>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/filters", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&socket).lines();
            while !lines.next().unwrap().unwrap().is_empty() {}
            socket.write_all(reply.as_bytes()).unwrap();
        }
    });
    (url, server)
}

fn response(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn subscriptions_refresh_when_stale_and_keep_the_last_good_copy_on_failure() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    let none = BTreeSet::new();
    let (url, server) = serve(vec![
        response("||old.example^\n||bad.example^$unknownoption"),
        response("<html>Not a list</html>"),
        "HTTP/1.1 200 OK\r\nContent-Length: 67108865\r\n\r\n".into(),
        "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n||partial.example^".into(),
        response("||new.example^"),
    ]);
    manager.subscribe(&url).unwrap();
    assert!(manager.subscribe(&format!("{url}#dup")).is_err());
    let mut manager = Manager::open(root.path(), None).unwrap();
    assert_eq!(manager.cached(&none, false), "||old.example^\n");
    assert_eq!(manager.skipped(), 1);
    manager.refresh(&none, false, false, || panic!("fresh source"));
    let file = store::path(root.path(), &manager.lists()[0]);
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let initial = fs::read(&file).unwrap();
    for _ in 0..3 {
        let result = manager.refresh(&none, false, false, || false);
        assert_eq!(result.failed, 1);
        assert!(!result.changed);
        assert_eq!(fs::read(&file).unwrap(), initial);
    }
    assert!(manager.refresh(&none, false, false, || false).changed);
    assert_eq!(manager.cached(&none, false), "||new.example^\n");
    assert_eq!(manager.skipped(), 0);
    server.join().unwrap();
}

#[test]
fn private_edits_during_a_download_keep_the_refresh_and_the_overlay() {
    use crate::shields::Service;
    use elaris_core::{
        context::ProfileId, paths::Paths, profiles::ProfileRegistry, settings::ContentBlocking,
    };
    use std::time::{Duration, Instant};

    let home = tempfile::tempdir().unwrap();
    let registry = ProfileRegistry::open(Paths::for_profile_root(home.path())).unwrap();
    let lease = registry.acquire(ProfileId::DEFAULT).unwrap();
    let root = lease.paths().application_dir.join("Shields");
    fs::create_dir_all(&root).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let list = remote(
        "list-test",
        &format!("http://{}/filters", listener.local_addr().unwrap()),
    );
    store::save(
        &root,
        &list,
        "||old.example^",
        0,
        Some(SystemTime::UNIX_EPOCH),
    )
    .unwrap();
    let config = ContentBlocking {
        lists: BTreeSet::new(),
        ..Default::default()
    };
    let service = Service::default();
    service.configure(lease.into(), &config, false);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut socket = loop {
        if let Ok((socket, _)) = listener.accept() {
            break socket;
        }
        assert!(Instant::now() < deadline, "refresh did not start");
        thread::sleep(Duration::from_millis(5));
    };
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut lines = BufReader::new(&socket).lines();
    while !lines.next().unwrap().unwrap().is_empty() {}
    service
        .replace_private_filters("", "news.example###ad")
        .unwrap();
    socket
        .write_all(response("||new.example^").as_bytes())
        .unwrap();
    drop(socket);
    loop {
        let private = service.policy(&config, true);
        let rules = private.filters().unwrap().to_str().unwrap();
        if rules.contains("||new.example^") && rules.contains("news.example###ad") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "refresh lost after a picker edit"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let ordinary = service.policy(&config, false);
    assert_eq!(ordinary.filters().unwrap().to_bytes(), b"||new.example^\n");
}

#[test]
fn invalid_subscriptions_never_become_saved_sources() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    for bad in [
        "file:///etc/passwd",
        "https://user:pass@example.org/",
        "https://example.org/\n",
    ] {
        assert!(manager.subscribe(bad).is_err());
    }
    let (url, server) = serve(vec![response("")]);
    assert!(manager.subscribe(&url).is_err());
    server.join().unwrap();
    assert!(manager.lists().is_empty());
    assert!(fs::read_dir(root.path()).unwrap().next().is_none());
}

#[test]
fn cancellation_interrupts_a_stalled_subscription_without_losing_rules() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/filters", listener.local_addr().unwrap());
    let list = remote("list-1", &url);
    store::save(root.path(), &list, "||cached.example^", 0, None).unwrap();
    let mut manager = Manager::open(root.path(), None).unwrap();
    let result = manager.refresh(&BTreeSet::new(), false, true, || listener.accept().is_ok());
    assert!(!result.changed);
    assert_eq!(result.failed, 0);
    assert_eq!(
        manager.cached(&BTreeSet::new(), false),
        "||cached.example^\n"
    );
}

#[test]
fn shared_repairs_are_included_once_for_either_or_both_groups() {
    use ContentBlockList::{EasyList, EasyPrivacy};
    for selected in [
        BTreeSet::from([EasyList]),
        BTreeSet::from([EasyPrivacy]),
        BTreeSet::from([EasyList, EasyPrivacy]),
    ] {
        let ids: Vec<_> = supplements(&selected).map(|list| list.identifier).collect();
        for repair in ["uBlockQuickFixes", "uBlockUnbreak"] {
            assert_eq!(ids.iter().filter(|id| *id == repair).count(), 1);
        }
        for id in [
            "braveUnbreak",
            "braveFacebookEmbeds",
            "braveTwitterEmbeds",
            "urlHaus",
        ] {
            assert_eq!(
                ids.iter().any(|name| name == id),
                selected.contains(&EasyList)
            );
        }
        assert_eq!(
            ids.iter().any(|name| name == "peterLowe"),
            selected.contains(&EasyPrivacy)
        );
    }
}
