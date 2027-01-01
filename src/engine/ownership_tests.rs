// SPDX-License-Identifier: GPL-3.0-only

use super::updates::{MAX_HELD_DOWNLOADS, MAX_HELD_NOTICES};
use super::*;
use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_core::downloads::{DownloadId, Request as DownloadRequest, Update as DownloadUpdate};
use elaris_core::paths::Paths;
use elaris_core::permissions::PermissionKind;
use elaris_core::profiles::ProfileRegistry;

/// Two windows of different profiles on one engine, as their own handles would be.
fn two_profiles() -> (tempfile::TempDir, Engine, Engine, FakeEngine) {
    let dir = tempfile::tempdir().unwrap();
    let registry = ProfileRegistry::open(Paths::for_profile_root(dir.path())).unwrap();
    let other = registry.create("Other").unwrap();
    let (engine, fake) = Engine::fake();
    let first = engine.owned_by(Owner {
        profile: ProfileId::DEFAULT,
        container: ContainerId::DEFAULT,
        private: false,
    });
    let second = engine.owned_by(Owner {
        profile: other,
        container: ContainerId::DEFAULT,
        private: false,
    });
    (dir, first, second, fake)
}

fn open(engine: &Engine, tab: TabId, private: bool) {
    engine.open(tab, Surface::default(), private, 60.0.into());
}

fn reload(tab: TabId) -> Command {
    Command::View(tab, ViewCommand::Reload)
}

fn clear() -> Command {
    Command::ClearBrowsingData(None, Default::default(), ClearReply::new().0)
}

fn queued(fake: &FakeEngine) -> Vec<String> {
    fake.commands
        .try_iter()
        .map(|command| match command {
            Command::Open(tab, ..) => format!("open {}", tab.raw()),
            Command::Close(tab) => format!("close {}", tab.raw()),
            Command::View(tab, _) => format!("view {}", tab.raw()),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_profile_cannot_command_a_view_of_another() {
    let (_dir, first, second, fake) = two_profiles();
    let (a, b) = (TabId::next(), TabId::next());
    open(&first, a, false);
    open(&second, b, false);
    // Interleaved: each profile acts on its own tab and then reaches for the other's.
    first.send(reload(a));
    second.send(reload(a));
    second.send(reload(b));
    first.send(reload(b));
    second.send(Command::Close(a));
    first.send(Command::SetDisplay(vec![a, b], 60.0.into()));
    first.send(Command::Close(a));
    second.send(Command::PreflightClose(b));
    first.send(Command::PreflightClose(b));

    assert_eq!(
        queued(&fake),
        [
            format!("open {}", a.raw()),
            format!("open {}", b.raw()),
            format!("view {}", a.raw()),
            format!("view {}", b.raw()),
            format!("close {}", a.raw()),
            format!("PreflightClose(TabId({}))", b.raw()),
        ]
    );
}

/// Every answer to something a page asked for goes to the view that asked. A profile that
/// knows another's tab cannot answer its passkey ceremony, permission prompt, dialog, picker
/// or external-link question, whatever request number it names.
#[test]
fn prompt_replies_stay_with_the_profile_that_owns_the_view() {
    let (_dir, first, second, fake) = two_profiles();
    let (a, b) = (TabId::next(), TabId::next());
    open(&first, a, false);
    open(&second, b, false);
    let replies = |tab| {
        [
            ViewCommand::ReplyToPasskey {
                request_id: 1,
                answer: elaris::engine_api::PasskeyAnswer::Pin("1234".into()),
            },
            ViewCommand::ReplyToPasskey {
                request_id: 1,
                answer: elaris::engine_api::PasskeyAnswer::Choose(0),
            },
            ViewCommand::ReplyToPermission {
                request_id: 1,
                choice: Some(true),
                answer: None,
            },
            ViewCommand::AllowPermissionWhileVisiting { request_id: 1 },
            ViewCommand::ReplyToDownload {
                request_id: 1,
                destination: Some("/tmp/chosen.pdf".into()),
            },
            ViewCommand::ReplyToDialog {
                request_id: 1,
                response: Some("x".into()),
            },
            ViewCommand::ReplyToPicker {
                request_id: 1,
                response: None,
            },
            ViewCommand::ReplyToExternalUrl {
                request_id: 1,
                open: true,
            },
        ]
        .into_iter()
        .map(move |reply| Command::View(tab, reply))
    };
    let own = replies(a).count();
    for command in replies(a) {
        second.send(command);
    }
    for command in replies(b) {
        first.send(command);
    }
    // Only the two opens got through: nothing answered across profiles.
    assert_eq!(
        queued(&fake),
        [format!("open {}", a.raw()), format!("open {}", b.raw())]
    );
    // Positive control: the owner's own replies are admitted.
    for command in replies(a) {
        first.send(command);
    }
    assert_eq!(queued(&fake).len(), own);
}

#[test]
fn shields_commands_stay_in_their_own_context() {
    let (_dir, first, second, fake) = two_profiles();
    let private = first.in_mode(true);
    let a = TabId::next();
    let b = TabId::next();
    let p = TabId::next();
    open(&first, a, false);
    open(&second, b, false);
    open(&private, p, true);
    let _ = queued(&fake);
    for (sender, foreign, tab) in [
        (&private, &first, a),
        (&first, &private, p),
        (&second, &first, a),
        (&first, &second, b),
        (&second, &private, p),
        (&private, &second, b),
    ] {
        for engine in [sender, &sender.application()] {
            engine.send(Command::Shields(foreign.owner.key(), Default::default()));
            engine.send(Command::ShieldsSnapshot(tab, Some(true)));
            engine.send(Command::ShieldsSnapshot(tab, None));
        }
    }
    assert!(queued(&fake).is_empty());
    for (handle, tab) in [(&first, a), (&second, b), (&private, p)] {
        handle.send(Command::ShieldsSnapshot(tab, None));
    }
    first.send(Command::Shields(first.owner.key(), Default::default()));
    private.send(Command::Shields(private.owner.key(), Default::default()));
    assert_eq!(queued(&fake).len(), 5);
}

#[test]
fn only_the_engines_own_profile_changes_engine_wide_state() {
    let (_dir, first, second, fake) = two_profiles();
    // Conflicting settings from two profiles: the other profile's never reach the engine, so
    // they cannot change what the default profile browses with.
    for engine in [&second, &first, &second] {
        engine.send(Command::SetForceDark(true, Vec::new()));
        engine.send(Command::Shields(ContextKey::DEFAULT, Default::default()));
        engine.send(Command::SetDownloadDirectory(None));
        engine.send(Command::SetDownloadPrompt(true));
        engine.send(Command::SetPermissionDefault(PermissionKind::Camera, true));
        engine.send(clear());
    }
    assert_eq!(queued(&fake).len(), 6);
}

fn download(private: bool) -> DownloadUpdate {
    DownloadUpdate {
        filename: "file.zip".into(),
        source_url: "https://example.com/file.zip".into(),
        destination: None,
        status: elaris_core::downloads::Status::Downloading,
        bytes_downloaded: 1,
        total_bytes: None,
        error: None,
        private,
        can_resume: false,
        retrying: false,
        announced: true,
        native_id: 1,
    }
}

/// Actions on transfers name the sender's own context, whichever identifier they name, and a
/// profile's session transfers only with its own scope.
#[test]
fn download_actions_stay_with_their_own_kind_of_window() {
    let (_dir, first, second, fake) = two_profiles();
    let (private, other_private) = (first.in_mode(true), second.in_mode(true));
    let id = DownloadId::next().unwrap();
    let act =
        |engine: &Engine| Command::DownloadAction(id, DownloadAction::Cancel, engine.owner.key());
    let windows = [&first, &private, &second, &other_private];
    for (index, sender) in windows.iter().enumerate() {
        for (other, owner) in windows.iter().enumerate() {
            assert!(index == other || !sender.try_send(act(owner)));
        }
    }
    // An ordinary window of another profile acts in that profile's own session instead.
    assert!(!second.try_send(act(&second)));
    for private in [&private, &other_private] {
        assert!(!private.try_send(Command::StartDownload(
            id,
            DownloadRequest::new("https://example.com/"),
        )));
    }
    assert!(queued(&fake).is_empty());
    // Negative controls: each window's own.
    for sender in [&first, &private, &other_private] {
        assert!(sender.try_send(act(sender)));
    }
    assert_eq!(queued(&fake).len(), 3);
}

/// Forgetting a profile's private downloads drops what is queued of them and what the engine still
/// reports before it has read that, and nothing of another profile's.
#[test]
fn forgotten_private_downloads_stay_gone_until_the_engine_answers() {
    let (_dir, first, second, fake) = two_profiles();
    let (first, second) = (first.in_mode(true), second.in_mode(true));
    let profile = second.owner.profile;
    let report = |engine: &Engine| {
        let id = DownloadId::next().unwrap();
        fake.updates
            .send(Update::Download(id, download(true), engine.owner.key()))
            .unwrap();
    };
    let listed = |engine: &Engine| engine.updates_for(Vec::new, true).len();

    second.send(Command::ForgetPrivateDownloads(ProfileId::DEFAULT));
    assert!(queued(&fake).is_empty(), "another profile's are refused");

    report(&first);
    report(&second);
    second.forget_private_downloads();
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [Command::ForgetPrivateDownloads(profile)]
    );
    // A transfer first reported after the window closed, before the engine reads the command.
    report(&first);
    report(&second);
    assert_eq!(listed(&second), 0);
    assert_eq!(listed(&first), 2);

    fake.updates
        .send(Update::PrivateDownloadsForgotten(profile))
        .unwrap();
    report(&second);
    assert_eq!(listed(&second), 1, "a new private window lists its own");
}

/// A deleted profile has no window to read what was reported of its transfers, so nothing of them
/// is held, whether already looked at by another window, still unread or reported later.
#[test]
fn a_deleted_profiles_updates_are_dropped_and_later_ones_refused() {
    let (_dir, first, second, fake) = two_profiles();
    let deleted = second.owner.profile;
    let held = || first.updates.pending.lock().unwrap().queue.len();
    let report = |origin| {
        let id = DownloadId::next().unwrap();
        let mut failed = download(matches!(origin, ContextKey::Private(_)));
        failed.status = elaris_core::downloads::Status::Failed;
        for update in [
            Update::Download(id, failed, origin),
            Update::DownloadStartFailed(id, "lost".into(), origin),
        ] {
            fake.updates.send(update).unwrap();
        }
    };
    let kept = ContextKey::Private(ProfileId::DEFAULT);
    let report_all = || {
        report(second.owner.key());
        report(ContextKey::Private(deleted));
        report(kept);
    };

    report_all();
    assert!(first.updates_for(Vec::new, false).is_empty());
    assert_eq!(held(), 6);
    report_all();
    first.forget_profile(deleted);
    assert_eq!(held(), 4, "only the other owner's are kept");

    first.fake_restart();
    report_all();
    assert!(first.updates_for(Vec::new, false).is_empty());
    assert_eq!(held(), 6);
    assert_eq!(first.in_mode(true).updates_for(Vec::new, true).len(), 6);
    assert_eq!(held(), 0);
}

/// A download update goes only to the windows of the context its session belongs to. It
/// waits for them, and closing a window never hands it to another.
#[test]
fn download_updates_reach_only_their_own_contexts_windows() {
    let (_dir, first, second, fake) = two_profiles();
    let private = first.in_mode(true);
    let origin = second.owner.key();
    let id = DownloadId::next().unwrap();
    // The same identifier from two sessions does not collide: they are different updates.
    for (id, origin, private) in [
        (id, origin, false),
        (id, ContextKey::DEFAULT, false),
        (id, ContextKey::Private(ProfileId::DEFAULT), true),
    ] {
        fake.updates
            .send(Update::Download(id, download(private), origin))
            .unwrap();
    }
    fake.updates
        .send(Update::DownloadActionFailed(id, "no".into(), origin))
        .unwrap();
    let origins = |updates: Vec<Update>| -> Vec<ContextKey> {
        updates.iter().filter_map(Update::origin).collect()
    };
    assert_eq!(
        origins(first.updates_for(Vec::new, false)),
        [ContextKey::DEFAULT]
    );
    assert_eq!(
        origins(private.updates_for(Vec::new, true)),
        [ContextKey::Private(ProfileId::DEFAULT)]
    );
    // With every window of the profile closed, nothing is redirected to another's.
    assert!(first.updates_for(Vec::new, false).is_empty());
    assert!(private.updates_for(Vec::new, true).is_empty());
    assert_eq!(
        origins(second.updates_for(Vec::new, false)),
        [origin, origin]
    );
}

fn report(
    status: elaris_core::downloads::Status,
    bytes: u64,
    private: bool,
    announced: bool,
) -> elaris_core::downloads::Update {
    elaris_core::downloads::Update {
        filename: "file.zip".into(),
        source_url: "https://example.com/file.zip".into(),
        destination: None,
        status,
        bytes_downloaded: bytes,
        total_bytes: None,
        error: None,
        private,
        can_resume: false,
        retrying: false,
        announced,
        native_id: 1,
    }
}

/// A window that never polls holds a bounded amount, however much arrives: pausing and
/// resuming one download keeps its announcement and newest report, and many downloads across
/// profiles drop the finished ones first and never the running.
#[test]
fn what_is_held_for_a_window_that_never_polls_is_bounded() {
    use elaris_core::downloads::Status;
    let (_dir, first, second, fake) = two_profiles();
    let x = second.owner.key();
    let held = |engine: &Engine| engine.updates.pending.lock().unwrap().queue.len();
    let one = DownloadId::next().unwrap();
    for round in 0..1000 {
        let status = if round % 2 == 0 {
            Status::Paused
        } else {
            Status::Downloading
        };
        fake.updates
            .send(Update::Download(
                one,
                report(status, round, false, round == 0),
                x,
            ))
            .unwrap();
        // Only the default profile polls, so these wait for a window of the other.
        assert!(first.updates_for(Vec::new, false).is_empty());
    }
    assert_eq!(held(&first), 2, "the announcement and the newest report");
    // Simultaneous downloads: far more than may be held, some finished, some running.
    let running = DownloadId::next().unwrap();
    fake.updates
        .send(Update::Download(
            running,
            report(Status::Downloading, 0, false, true),
            x,
        ))
        .unwrap();
    for _ in 0..(MAX_HELD_DOWNLOADS * 2) {
        let id = DownloadId::next().unwrap();
        for (status, announced) in [(Status::Downloading, true), (Status::Completed, false)] {
            fake.updates
                .send(Update::Download(id, report(status, 1, false, announced), x))
                .unwrap();
        }
    }
    // Another profile's downloads are held beside them without displacing them.
    let own = DownloadId::next().unwrap();
    fake.updates
        .send(Update::Download(
            own,
            report(Status::Downloading, 0, false, true),
            ContextKey::DEFAULT,
        ))
        .unwrap();
    assert_eq!(first.updates_for(Vec::new, false).len(), 1);
    assert!(held(&first) <= MAX_HELD_DOWNLOADS * 2 + 2);
    let kept: Vec<_> = second
        .updates_for(Vec::new, false)
        .into_iter()
        .filter_map(|update| match update {
            Update::Download(id, _, _) => Some(id),
            _ => None,
        })
        .collect();
    assert!(
        kept.contains(&running),
        "a running download is never dropped"
    );
    assert!(kept.len() <= MAX_HELD_DOWNLOADS * 2 + 2);
    // Every report in the queue is the last of its download or its announcement.
    // Notices are bounded per context too, and the newest survive.
    for n in 0..(MAX_HELD_NOTICES * 3) {
        fake.updates
            .send(Update::DownloadStartFailed(
                DownloadId::next().unwrap(),
                n.to_string(),
                x,
            ))
            .unwrap();
        assert!(first.updates_for(Vec::new, false).is_empty());
    }
    let notices = second.updates_for(Vec::new, false);
    assert_eq!(notices.len(), MAX_HELD_NOTICES);
    assert!(matches!(
        notices.last(),
        Some(Update::DownloadStartFailed(_, error, _)) if *error == (MAX_HELD_NOTICES * 3 - 1).to_string()
    ));
}

/// A private session's cancellation leaves only itself held, so a window that polls late
/// never lists what the session took with it, and a closed window releases its lease.
#[test]
fn held_private_downloads_collapse_and_closed_windows_release_their_lease() {
    use elaris_core::downloads::Status;
    let (_dir, first, _second, fake) = two_profiles();
    let private = first.in_mode(true);
    let origin = ContextKey::Private(ProfileId::DEFAULT);
    let id = DownloadId::next().unwrap();
    for (status, announced) in [
        (Status::Downloading, true),
        (Status::Downloading, false),
        (Status::Cancelled, false),
    ] {
        fake.updates
            .send(Update::Download(
                id,
                report(status, 1, true, announced),
                origin,
            ))
            .unwrap();
        assert!(first.updates_for(Vec::new, false).is_empty());
    }
    let held = private.updates_for(Vec::new, true);
    assert!(matches!(
        held.as_slice(),
        [Update::Download(_, download, _)] if download.status == Status::Cancelled
    ));
    // Held updates name a context and hold no lease, so closing the window frees it.
    let dir = tempfile::tempdir().unwrap();
    let registry = ProfileRegistry::open(Paths::for_profile_root(dir.path())).unwrap();
    let profile = registry.create("Leased").unwrap();
    let lease = Arc::new(registry.acquire(profile).unwrap());
    let window = first
        .owned_by(Owner {
            profile,
            container: ContainerId::DEFAULT,
            private: false,
        })
        .leased_by(Some(Arc::clone(&lease)));
    let before = Arc::strong_count(&lease);
    fake.updates
        .send(Update::Download(
            DownloadId::next().unwrap(),
            report(Status::Downloading, 0, false, true),
            window.owner.key(),
        ))
        .unwrap();
    assert!(first.updates_for(Vec::new, false).is_empty());
    assert_eq!(Arc::strong_count(&lease), before);
    drop(window);
    assert_eq!(Arc::strong_count(&lease), before - 1);
}

/// A rejected ruleset goes only to the windows of the context it is about, so another profile
/// never hears another's error.
#[test]
fn rejected_rules_reach_only_their_own_contexts_windows() {
    let (_dir, first, second, fake) = two_profiles();
    let private = first.in_mode(true);
    let own = ContextKey::Private(ProfileId::DEFAULT);
    for (error, key) in [
        ("x", second.owner.key()),
        ("d", ContextKey::DEFAULT),
        ("p", own),
    ] {
        fake.updates
            .send(Update::ContentBlockerRulesRejected(error.into(), key))
            .unwrap();
    }
    let text = |updates: Vec<Update>| -> Vec<String> {
        updates
            .into_iter()
            .map(|update| match update {
                Update::ContentBlockerRulesRejected(error, _) => error,
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    };
    assert_eq!(text(first.updates_for(Vec::new, false)), ["d"]);
    assert_eq!(text(private.updates_for(Vec::new, true)), ["p"]);
    // Nothing is redirected to another window once the first ones have taken theirs.
    assert!(first.updates_for(Vec::new, false).is_empty());
    assert_eq!(text(second.updates_for(Vec::new, false)), ["x"]);
}

/// A private window of the default profile is not the default profile's ordinary session: it
/// cannot change or clear what persists, though its UI might offer to.
#[test]
fn a_private_window_cannot_change_the_default_sessions_state() {
    let (_dir, first, _second, fake) = two_profiles();
    let private = first.in_mode(true);
    let default_session = || {
        vec![
            Command::SetForceDark(true, Vec::new()),
            Command::Shields(ContextKey::DEFAULT, Default::default()),
            Command::SetDownloadDirectory(None),
            Command::SetDownloadPrompt(true),
            Command::SetPermissionDefault(PermissionKind::Camera, true),
            clear(),
            Command::SetAutoplay(elaris_core::permissions::AutoplayPolicy::Block, Vec::new()),
        ]
    };
    for command in default_session() {
        private.send(command);
        private.application().send(clear());
    }
    assert!(queued(&fake).is_empty());
    // Negative control: the same commands from the ordinary window are admitted.
    for command in default_session() {
        first.send(command);
    }
    assert_eq!(queued(&fake).len(), 7);
    // Appearance is shared by every window and stays open to a private one.
    private.send(Command::ColorScheme(true));
    assert_eq!(queued(&fake).len(), 1);
}

/// Reading processes, ending one and stopping the engine are the application's, sent through
/// its own handle for a tab the sender owns. An ordinary handle cannot, whoever it is.
#[test]
fn process_commands_need_the_applications_authority() {
    let (_dir, first, second, fake) = two_profiles();
    let private = first.in_mode(true);
    let (a, b, p) = (TabId::next(), TabId::next(), TabId::next());
    open(&first, a, false);
    open(&second, b, false);
    open(&private, p, true);
    let _ = queued(&fake);
    let commands = |tab| [Command::Processes(tab), Command::EndProcess(tab, 7, 1234)];
    for (handle, tab) in [(&first, a), (&second, b), (&private, p)] {
        for command in commands(tab) {
            handle.send(command);
        }
        handle.send(Command::MeasureMemory(Default::default()));
        handle.send(Command::Shutdown);
    }
    assert!(queued(&fake).is_empty(), "no ordinary handle may");
    // The Task Manager's tab must be the sender's own.
    second.application().send(Command::Processes(a));
    second.application().send(Command::EndProcess(a, 7, 1234));
    assert!(queued(&fake).is_empty());
    // Positive controls: the application's handle, for each kind of window.
    for (handle, tab) in [(&first, a), (&second, b), (&private, p)] {
        for command in commands(tab) {
            handle.application().send(command);
        }
    }
    assert_eq!(queued(&fake).len(), 6);
}

#[test]
fn only_the_default_sessions_application_handle_can_set_the_spare_renderer() {
    let (_dir, first, second, fake) = two_profiles();
    first.send(Command::SetSpareRenderer(true));
    first
        .in_mode(true)
        .application()
        .send(Command::SetSpareRenderer(true));
    second.application().send(Command::SetSpareRenderer(true));
    first.application().send(Command::SetSpareRenderer(false));
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [Command::SetSpareRenderer(false)]
    );
}

#[test]
fn only_the_default_profiles_application_handle_reports_and_answers_for_windows() {
    let (_dir, first, second, fake) = two_profiles();
    let report = |private| {
        Command::ReportWindow(Box::new(elaris::ladybird::WindowReport {
            private,
            ..Default::default()
        }))
    };
    let done = || Command::WindowRequestDone(1, Ok(None));
    for handle in [first.clone(), second.application()] {
        handle.send(report(false));
        handle.send(Command::ExtensionWindowsReady);
        handle.send(done());
    }
    // A window reports its own privacy mode only.
    first.application().send(report(true));
    first.in_mode(true).application().send(report(false));
    assert!(queued(&fake).is_empty());
    first.application().send(report(false));
    first.in_mode(true).application().send(report(true));
    first
        .in_mode(true)
        .application()
        .send(Command::ExtensionWindowsReady);
    first.in_mode(true).application().send(done());
    assert_eq!(queued(&fake).len(), 4);
}

/// Extensions of another container hear of windows only from its own handle, which speaks for no
/// other, so none of them can be told of tabs of a container they were not turned on for.
#[test]
fn a_window_report_reaches_only_the_extensions_of_the_sender() {
    let (_dir, first, second, fake) = two_profiles();
    let container = first.owned_by(Owner {
        container: ContainerId::from_raw(2).unwrap(),
        ..Owner::DEFAULT
    });
    let other = second.owner.key();
    let named = container.owner.key();
    let report = |container, private| {
        Command::ReportWindow(Box::new(elaris::ladybird::WindowReport {
            container,
            private,
            ..Default::default()
        }))
    };
    second.send(report(Some(other), false));
    second.application().send(report(Some(named), false));
    second.application().send(report(None, false));
    container.application().send(report(Some(other), false));
    container.application().send(report(None, false));
    first.application().send(report(Some(named), false));
    first
        .application()
        .send(report(Some(ContextKey::DEFAULT), false));
    let private = second.in_mode(true);
    private.application().send(report(Some(other), true));
    assert!(queued(&fake).is_empty());
    second.application().send(report(Some(other), false));
    container.application().send(report(Some(named), false));
    assert_eq!(queued(&fake).len(), 2);
}

#[test]
fn only_an_ordinary_windows_application_handle_sets_where_extensions_work() {
    let (_dir, first, second, fake) = two_profiles();
    let set = || Command::SetExtensionAccess(Default::default());
    first.send(set());
    first.in_mode(true).application().send(set());
    assert!(queued(&fake).is_empty());
    first.application().send(set());
    second.application().send(set());
    assert_eq!(queued(&fake).len(), 2);
}

/// The bridge decides which extensions a page of another container has. A private window of
/// another profile has none, and no handle reaches a tab that is not its own.
#[test]
fn extension_buttons_and_shortcuts_reach_the_senders_own_pages() {
    let (_dir, first, second, fake) = two_profiles();
    let private = second.in_mode(true);
    let (a, b, p) = (TabId::next(), TabId::next(), TabId::next());
    open(&first, a, false);
    open(&second, b, false);
    open(&private, p, true);
    let _ = queued(&fake);
    let commands = |tab| {
        [
            Command::View(tab, ViewCommand::ExtensionShortcut("Ctrl+Shift+Y".into())),
            Command::View(
                tab,
                ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(1)),
            ),
        ]
    };
    for (handle, tab) in [(&first, b), (&second, a), (&private, p)] {
        for command in commands(tab) {
            handle.send(command);
        }
    }
    second.send(Command::View(
        b,
        ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Remove(1)),
    ));
    assert!(queued(&fake).is_empty());
    for (handle, tab) in [(&first, a), (&second, b)] {
        for command in commands(tab) {
            handle.send(command);
        }
    }
    assert_eq!(queued(&fake).len(), 4);
}

/// Installing and removing extensions changes the default profile, so only the application's
/// own interface in that profile's ordinary window may, for a tab it owns.
#[test]
fn extension_commands_need_the_application_in_the_default_profiles_ordinary_window() {
    let (_dir, first, second, fake) = two_profiles();
    let private = first.in_mode(true);
    let (a, b, p) = (TabId::next(), TabId::next(), TabId::next());
    open(&first, a, false);
    open(&second, b, false);
    open(&private, p, true);
    let _ = queued(&fake);
    let list = |tab| {
        Command::Extensions(
            tab,
            0,
            ExtensionTarget::Visit(1),
            elaris::ladybird::ExtensionManagement::List,
        )
    };
    for (handle, tab) in [(&first, a), (&second, b), (&private, p)] {
        handle.send(list(tab));
    }
    assert!(queued(&fake).is_empty(), "no ordinary handle may");
    // Another window's tab is not the sender's own.
    first.application().send(list(b));
    assert!(queued(&fake).is_empty());
    // A private window, and a profile with its own session, hold the authority and still
    // have no extensions to manage.
    private.application().send(list(p));
    second.application().send(list(b));
    assert!(queued(&fake).is_empty());
    first.application().send(list(a));
    assert_eq!(queued(&fake).len(), 1);
}

#[test]
fn a_removal_reply_outlives_the_tab_only_in_the_default_ordinary_session() {
    let (_dir, first, second, fake) = two_profiles();
    let tab = TabId::next();
    tab.release();
    fake.updates
        .send(Update::Extensions(
            tab,
            0,
            ExtensionTarget::Removal {
                id: "example".into(),
                visit: Some(1),
            },
            Ok(elaris::ladybird::ExtensionList {
                options_url: None,
                extensions: vec![],
                prompt: None,
            }),
        ))
        .unwrap();
    assert!(second.updates_for(Vec::new, false).is_empty());
    assert!(first.in_mode(true).updates_for(Vec::new, true).is_empty());
    assert_eq!(first.updates_for(Vec::new, false).len(), 1);
}

#[test]
fn a_view_cannot_open_in_the_wrong_mode_or_take_a_tab_that_exists() {
    let (_dir, first, second, fake) = two_profiles();
    let (a, b) = (TabId::next(), TabId::next());
    // A non-private window cannot open a private view, whichever tab it names.
    open(&first, a, true);
    assert!(queued(&fake).is_empty());
    open(&first, a, false);
    open(&first, b, false);
    // A tab another profile already owns cannot be taken by opening it again.
    open(&second, a, false);
    open(&second, b, false);
    assert_eq!(
        queued(&fake),
        [format!("open {}", a.raw()), format!("open {}", b.raw())]
    );
}

#[test]
fn a_closed_tab_is_not_claimed_by_another_profile_and_a_reset_keeps_its_owner() {
    let (_dir, first, second, fake) = two_profiles();
    let a = TabId::next();
    open(&first, a, false);
    first.send(Command::CloseForReset(a, 1));
    assert!(!second.try_send(Command::CloseForSleep(a)));
    // The reset reuses the identity: only its owner can open it again.
    open(&second, a, false);
    open(&first, a, false);
    first.send(Command::Close(a));
    // A closed tab stays its owner's, so it can wake, and nobody else can take or command it.
    open(&second, a, false);
    second.send(reload(a));
    open(&first, a, false);
    assert_eq!(
        queued(&fake),
        [
            format!("open {}", a.raw()),
            format!("{:?}", Command::CloseForReset(a, 1)),
            format!("open {}", a.raw()),
            format!("close {}", a.raw()),
            format!("open {}", a.raw()),
        ]
    );
}

/// Every open names the context its view belongs to and holds that profile's lease, so nothing
/// sent before it has to arrive for the view to stay out of the default session.
#[test]
fn an_open_carries_its_own_context_and_lease() {
    let (dir, first, second, fake) = two_profiles();
    let registry = ProfileRegistry::open(Paths::for_profile_root(dir.path())).unwrap();
    let profile = second.owner.profile;
    let lease = Arc::new(registry.acquire(profile).unwrap());
    let second = second.leased_by(Some(Arc::clone(&lease)));
    let a = TabId::next();
    open(&second, a, false);
    let commands: Vec<_> = fake.commands.try_iter().collect();
    let [Command::Open(tab, _, context, ..)] = commands.as_slice() else {
        panic!("one open, whole: {commands:?}");
    };
    assert_eq!((*tab, context.key), (a, second.owner.key()));
    assert!(Arc::ptr_eq(context.lease.as_ref().unwrap(), &lease));

    // An open that names another context is refused, whether it asks for more or for less.
    assert!(!second.admit(&open_command(TabId::next())));
    let ask = |context| Command::Open(TabId::next(), Surface::default(), context, 60.0.into(), 0);
    assert!(!first.admit(&ask(context.clone())));
    // So is one holding another profile's lease.
    let foreign = Arc::new(registry.acquire(ProfileId::DEFAULT).unwrap());
    assert!(!second.admit(&ask(ViewContext {
        key: second.owner.key(),
        lease: Some(foreign),
    })));
}

/// Only identities the browser issued and has not released can be claimed.
#[test]
fn a_forged_or_released_tab_cannot_open() {
    let (_dir, first, _second, _fake) = two_profiles();
    assert!(!first.admit(&open_command(TabId::from_raw(u64::MAX - 7))));
    let released = TabId::next();
    released.release();
    assert!(!first.admit(&open_command(released)));
}

/// A tab keeps its owner until the browser releases it, however its view closed, and released
/// ones do not pile up in the registry.
#[test]
fn released_tabs_leave_the_registry_and_cannot_come_back() {
    let (_dir, first, second, _fake) = two_profiles();
    let (asleep, closed) = (TabId::next(), TabId::next());
    for tab in [asleep, closed] {
        assert!(first.admit(&open_command(tab)));
        assert!(first.admit(&Command::Close(tab)));
    }
    closed.release();
    assert!(first.admit(&Command::ForgetSleep(closed)));

    assert!(!first.admit(&open_command(closed)), "while still held");

    for _ in 0..500 {
        let fetched = TabId::next();
        assert!(first.admit(&open_command(fetched)));
        fetched.release();
    }
    let held = first.ownership.tabs();
    assert!(held.len() <= 64, "{} held", held.len());
    assert!(held.contains(&asleep) && !held.contains(&closed));

    assert!(!first.admit(&open_command(closed)));
    assert!(!second.admit(&reload(asleep)));
    assert!(first.admit(&open_command(asleep)), "a sleeping tab wakes");

    // The engine finds no view for this opener, and closes the popup it was asked to adopt.
    assert!(first.admit(&Command::AdoptPopup {
        source: closed,
        request: 1,
        tab: TabId::next(),
        surface: Surface::default(),
        display: 60.0.into(),
    }));
}

fn open_command(tab: TabId) -> Command {
    Command::Open(
        tab,
        Surface::default(),
        ViewContext::DEFAULT,
        60.0.into(),
        0,
    )
}

/// A popup keeps the context of the tab that opened it, and only its owner can adopt one.
#[test]
fn popups_join_only_their_openers_owner() {
    let (_dir, first, second, _fake) = two_profiles();
    let (opener, popup, other) = (TabId::next(), TabId::next(), TabId::next());
    assert!(first.admit(&open_command(opener)));
    let adopt = |source, tab| Command::AdoptPopup {
        source,
        request: 1,
        tab,
        surface: Surface::default(),
        display: 60.0.into(),
    };
    assert!(
        !second.admit(&adopt(opener, popup)),
        "another context's opener"
    );
    assert!(first.admit(&adopt(opener, popup)));
    assert!(!second.admit(&reload(popup)));
    assert!(
        !first.admit(&adopt(opener, popup)),
        "a popup is adopted once"
    );
    assert!(!first.admit(&adopt(opener, TabId::from_raw(u64::MAX - 9))));
    assert!(
        !first.admit(&adopt(other, TabId::next())),
        "an opener nobody opened"
    );
}
