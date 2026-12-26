// SPDX-License-Identifier: GPL-3.0-only

use super::*;

/// Each profile's permissions and force dark live in its own session, outlive its retirement,
/// and never leak from the engine's own session or from another profile.
pub(super) fn session_settings(
    runtime: &mut Runtime,
    engine: &Engine,
    fake: &crate::engine::FakeEngine,
    registry: &ProfileRegistry,
) {
    use elaris_core::permissions::{PermissionKind, PermissionState};

    let [chosen, unchosen] =
        ["Settings P", "Settings Q"].map(|name| registry.create(name).unwrap());
    let handle = |profile| {
        engine
            .owned_by(Owner {
                profile,
                container: ContainerId::DEFAULT,
                private: false,
            })
            .leased_by(Some(Arc::new(registry.acquire(profile).unwrap())))
    };
    let [p, q] = [handle(chosen), handle(unchosen)];
    let lease = registry.acquire(chosen).unwrap();
    let named = lease.create_container("Mail", "orange").unwrap();
    let mail = p
        .in_container(&Arc::new(lease.in_container(named).unwrap()))
        .unwrap();
    let mail_tab = TabId::next();
    let key = ContextKey::Persistent(chosen, ContainerId::DEFAULT);
    let site = "https://example.com";

    // The engine's own session is dark; a profile's settings are about its own session.
    let ordinary = engine.owned_by(Owner::DEFAULT);
    ordinary.send(Command::ColorScheme(true));
    ordinary.send(Command::SetForceDark(true, Vec::new()));
    ordinary.send(Command::SetPermissionDefault(
        PermissionKind::Microphone,
        true,
    ));
    p.send(Command::SetForceDark(
        true,
        vec![("kept.example".into(), false)],
    ));
    p.send(Command::SetPermissionDefault(PermissionKind::Camera, true));
    p.send(Command::SetPermission(
        site.into(),
        PermissionKind::Camera,
        PermissionState::Allow,
    ));
    assert!(deliver(runtime, fake).is_empty());
    // Choosing a setting opens nothing.
    assert!(!is_open(runtime, key));

    let tabs = [TabId::next(), TabId::next()];
    open_tab(&p, tabs[0]);
    open_tab(&mail, mail_tab);
    open_tab(&q, tabs[1]);
    assert!(deliver(runtime, fake).is_empty());
    let view = |runtime: &Runtime, tab| runtime.views[&tab].view.session_permission(site, "camera");
    let ready = |runtime: &Runtime, tab| {
        let view = &runtime.views[&tab].view;
        (
            view.session_permission(site, "camera").unwrap(),
            view.session_permission(site, "microphone").unwrap(),
            view.session_force_dark().unwrap(),
        )
    };
    // The profile's own choices, as soon as its session opened: camera blocked by default
    // with this site allowed, microphone (blocked only for the engine) left to prompt, and
    // force dark on with its one host override.
    assert_eq!(
        ready(runtime, tabs[0]),
        ((true, Some(true)), (false, None), (true, 1))
    );
    assert_eq!(ready(runtime, mail_tab), ready(runtime, tabs[0]));
    assert_ne!(
        runtime.views[&mail_tab].view.context(),
        runtime.views[&tabs[0]].view.context()
    );
    // A profile that chose nothing fails closed, and never takes the engine's force dark.
    assert_eq!(
        ready(runtime, tabs[1]),
        ((true, None), (true, None), (false, 0))
    );

    // Both sessions of the chosen profile follow the edit.
    p.send(Command::SetPermissionDefault(PermissionKind::Camera, false));
    p.send(Command::SetPermission(
        site.into(),
        PermissionKind::Camera,
        PermissionState::Block,
    ));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(view(runtime, tabs[0]).unwrap(), (false, Some(false)));
    assert_eq!(view(runtime, mail_tab).unwrap(), (false, Some(false)));
    mail.send(Command::Close(mail_tab));
    assert_eq!(view(runtime, tabs[1]).unwrap(), (true, None));
    // Force dark only applies while pages see a dark scheme.
    ordinary.send(Command::ColorScheme(false));
    assert!(deliver(runtime, fake).is_empty());
    assert!(!runtime.views[&tabs[0]].view.session_force_dark().unwrap().0);
    ordinary.send(Command::ColorScheme(true));
    assert!(deliver(runtime, fake).is_empty());
    assert!(runtime.views[&tabs[0]].view.session_force_dark().unwrap().0);

    // Retire the profile's session, and reopening brings every choice back.
    p.send(Command::Close(tabs[0]));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    assert!(!is_open(runtime, key));
    let again = TabId::next();
    open_tab(&p, again);
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(
        ready(runtime, again),
        ((false, Some(false)), (false, None), (true, 1))
    );

    // The profile's list replaces what the session's own file kept: a decision reset while the
    // session was closed is gone when it opens, and everything in the list is there.
    let mut store = elaris_core::permissions::PermissionStore::default();
    store.set(site, PermissionKind::Camera, PermissionState::Allow);
    store.set(site, PermissionKind::Microphone, PermissionState::Allow);
    p.send(Command::SetPermissions(store.clone()));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(view(runtime, again).unwrap(), (false, Some(true)));
    p.send(Command::Close(again));
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    assert!(!is_open(runtime, key));
    p.send(Command::SetPermission(
        site.into(),
        PermissionKind::Microphone,
        PermissionState::Ask,
    ));
    let again = TabId::next();
    open_tab(&p, again);
    assert!(deliver(runtime, fake).is_empty());
    let decided = |runtime: &Runtime, kind: &str| {
        let view = &runtime.views[&again].view;
        view.session_permission(site, kind).unwrap().1
    };
    assert_eq!(decided(runtime, "camera"), Some(true));
    assert_eq!(decided(runtime, "microphone"), None);
    // A decision made one at a time gives way to a later list without it.
    p.send(Command::SetPermission(
        site.into(),
        PermissionKind::Notifications,
        PermissionState::Allow,
    ));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(decided(runtime, "notifications"), Some(true));
    p.send(Command::SetPermissions(store.clone()));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(decided(runtime, "notifications"), None);

    // A private window of the profile blocks what the profile blocks, takes none of its grants
    // and nothing of what the engine's own session decided for the site.
    p.send(Command::SetPermissionDefault(PermissionKind::Camera, true));
    let default_blocks = |state| {
        ordinary.send(Command::SetPermission(
            site.into(),
            PermissionKind::Camera,
            state,
        ));
    };
    default_blocks(PermissionState::Block);
    let private = p.in_mode(true);
    let hidden = TabId::next();
    private.open(hidden, Surface::default(), true, 60.0.into());
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(view(runtime, hidden).unwrap(), (true, None));
    p.send(Command::SetPermissionDefault(PermissionKind::Camera, false));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(view(runtime, hidden).unwrap(), (false, None));
    for (state, decision) in [
        (PermissionState::Block, Some(false)),
        (PermissionState::Allow, None),
    ] {
        p.send(Command::SetPermission(
            site.into(),
            PermissionKind::Camera,
            state,
        ));
        assert!(deliver(runtime, fake).is_empty());
        assert_eq!(view(runtime, hidden).unwrap(), (false, decision));
    }

    // An answer the page took is the profile's decision: its private session has the block at
    // once, and a list a window sent before the answer does not undo it.
    let shared = crate::profiles::ProfileShared::detached();
    shared.publish_permissions(&store, || true);
    let answer = crate::profiles::PermissionAnswer::new(
        chosen,
        (site.into(), PermissionKind::Notifications),
        PermissionState::Block,
        shared,
        None,
        None,
    );
    assert!(runtime.keep_permission_answer(&answer).is_none());
    let blocked = |runtime: &Runtime| {
        let view = &runtime.views[&hidden].view;
        view.session_permission(site, "notifications").unwrap().1
    };
    assert_eq!(decided(runtime, "notifications"), Some(false));
    assert_eq!(blocked(runtime), Some(false));
    p.send(Command::SetPermissions(store));
    assert!(deliver(runtime, fake).is_empty());
    assert_eq!(decided(runtime, "notifications"), Some(false));
    assert_eq!(blocked(runtime), Some(false));

    default_blocks(PermissionState::Ask);
    private.send(Command::Close(hidden));
    assert!(deliver(runtime, fake).is_empty());

    // A profile's autoplay and content blocking commands become its own session's, never the
    // engine's: each reaches the runtime as a session command for that profile's context.
    let before = ready(runtime, tabs[1]);
    q.send(Command::SetAutoplay(Default::default(), Vec::new()));
    q.send(Command::Shields(
        q.owner.key(),
        crate::shields::Policy {
            enabled: true,
            ..Default::default()
        },
    ));
    let queued: Vec<_> = fake.commands.try_iter().collect();
    assert_eq!(queued.len(), 2);
    assert!(queued.iter().all(|command| matches!(
        command,
        Command::InSession(scope, _) if scope.key == ContextKey::Persistent(unchosen, ContainerId::DEFAULT)
    )));
    drop(queued);
    assert_eq!(ready(runtime, tabs[1]), before);

    for (handle, tab) in [(&p, again), (&q, tabs[1])] {
        handle.send(Command::Close(tab));
    }
    assert!(deliver(runtime, fake).is_empty());
    runtime.handle_events();
    drop((p, q, private, mail, lease));
    for profile in [chosen, unchosen] {
        registry.delete(profile).unwrap();
    }
    // The engine's own session kept its settings throughout.
    ordinary.send(Command::SetForceDark(false, Vec::new()));
    assert!(deliver(runtime, fake).is_empty());
}
