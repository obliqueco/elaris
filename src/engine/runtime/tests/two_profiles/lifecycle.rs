// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Opens, retires and reopens independent profiles in one runtime, and checks that deletion
/// waits for native resources without disabling the profile.
pub(super) fn session_lifecycle(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    let [a, b] = ["Lifecycle A", "Lifecycle B"].map(|name| registry.create(name).unwrap());
    let owner = |profile| Owner {
        profile,
        container: ContainerId::DEFAULT,
        private: false,
    };
    let handle = |profile| {
        let lease = Arc::new(registry.acquire(profile).unwrap());
        engine.owned_by(owner(profile)).leased_by(Some(lease))
    };
    let key = |profile| ContextKey::Persistent(profile, ContainerId::DEFAULT);
    let (mut handle_a, handle_b) = (Some(handle(a)), handle(b));
    let (tab_a, tab_b) = (TabId::next(), TabId::next());

    // Each profile lost a transfer with an earlier engine, and neither session restores it.
    let lost = elaris_core::downloads::Update {
        filename: "lost.bin".into(),
        source_url: "http://127.0.0.1/lost".into(),
        destination: None,
        status: elaris_core::downloads::Status::Paused,
        bytes_downloaded: 1,
        total_bytes: None,
        error: None,
        private: false,
        can_resume: true,
        retrying: false,
        announced: false,
        native_id: 1,
    };
    let lost_id = elaris_core::downloads::DownloadId::next().unwrap();
    for profile in [a, b] {
        runtime.interrupted.insert(key(profile), lost_id, &lost);
    }

    // 1. Two independent profiles open lazily and both operate.
    assert!(!is_open(runtime, key(a)) && !is_open(runtime, key(b)));
    open_tab(handle_a.as_ref().unwrap(), tab_a);
    assert!(deliver(runtime, fake).is_empty());
    // A has reported what it restored, so only the session still closed is waited for.
    runtime.handle_events();
    assert_eq!(runtime.interrupted.take(key(a), &lost), None);
    assert_eq!(runtime.interrupted.take(key(b), &lost), Some(lost_id));
    open_tab(&handle_b, tab_b);
    assert!(deliver(runtime, fake).is_empty());
    assert!(is_open(runtime, key(a)) && is_open(runtime, key(b)));
    assert!(runtime.views[&tab_a].view.session_stores(1, true));
    assert!(runtime.views[&tab_b].view.session_stores(2, true));

    // 10. A session in use is not retired.
    runtime.handle_events();
    assert!(is_open(runtime, key(a)) && is_open(runtime, key(b)));

    // 2. Closing profile A retires its session and releases its lease.
    handle_a.as_ref().unwrap().send(Command::Close(tab_a));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    assert!(!is_open(runtime, key(a)));
    // 8. Nothing can create a view in the retired session, by engine call or by command.
    assert!(runtime.ladybird.create_view_in(900, 60.0, key(a)).is_err());
    handle_a
        .as_ref()
        .unwrap()
        .send(Command::View(tab_a, ViewCommand::Reload));
    assert!(deliver(runtime, fake).is_empty());
    assert!(!runtime.views.contains_key(&tab_a));

    // 3. Profile B carried on throughout.
    assert!(is_open(runtime, key(b)));
    assert!(runtime.views[&tab_b].view.session_stores(2, false));

    // 4. Reopening A on first use brings back what it stored, and none of B's.
    let again = TabId::next();
    open_tab(handle_a.as_ref().unwrap(), again);
    assert!(deliver(runtime, fake).is_empty());
    assert!(is_open(runtime, key(a)));
    assert!(runtime.views[&again].view.session_stores(1, false));
    assert!(!runtime.views[&again].view.session_stores(2, false));

    // 5. A failed deletion leaves the profile usable.
    let stale = handle_a.take().unwrap();
    assert_eq!(
        registry.delete(a).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(registry.get(a).unwrap().state, ProfileState::Active);
    assert!(registry.acquire(a).is_ok());
    let late = TabId::next();
    open_tab(&stale, late);
    assert!(deliver(runtime, fake).is_empty());
    assert!(runtime.views.contains_key(&late));
    stale.send(Command::Close(late));

    // 6. Deletion completes only once native retirement has.
    stale.send(Command::Close(again));
    drop(stale);
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(
        registry.delete(a).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the runtime still holds the session until its next pass"
    );
    runtime.handle_events();
    assert!(!is_open(runtime, key(a)));
    registry.delete(a).unwrap();
    assert!(registry.get(a).is_err());
    // Retiring A never touched B.
    assert!(runtime.views[&tab_b].view.session_stores(2, false));

    // 7. A retirement that fails keeps the session and its lease.
    let held = runtime.ladybird.hold_context(key(b)).unwrap();
    handle_b.send(Command::Close(tab_b));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    assert!(is_open(runtime, key(b)), "close failed, so it stays open");
    drop(handle_b);
    assert_eq!(
        registry.delete(b).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(registry.acquire(b).is_ok());
    // Once whatever held it lets go, the next pass retires it and deletion finishes.
    drop(held);
    runtime.handle_events();
    assert!(!is_open(runtime, key(b)));
    registry.delete(b).unwrap();
    assert!(registry.get(b).is_err());
    // Nothing of either profile is left in the runtime.
    assert!(
        !runtime
            .sessions
            .keys()
            .any(|key| [a, b].contains(&key.profile()))
    );
}
