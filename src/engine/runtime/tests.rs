// SPDX-License-Identifier: GPL-3.0-only

use std::path::Path;

use super::*;

mod frame_storage;
mod previews;
mod shields;

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn terminal_transfers_leave_no_native_records_or_session_mappings() {
    use elaris_core::downloads::{Status, Update as Snapshot};

    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    runtime.own_private_session(ProfileId::DEFAULT);
    let event = |native_id, private, status| Snapshot {
        filename: "file".into(),
        source_url: "https://example.invalid/file".into(),
        destination: None,
        status,
        bytes_downloaded: 25,
        total_bytes: Some(100),
        error: None,
        private,
        can_resume: status == Status::Paused,
        retrying: false,
        announced: status == Status::Downloading,
        native_id,
    };
    for native_id in 1..=96 {
        let private = native_id % 2 == 0;
        let terminal =
            [Status::Completed, Status::Failed, Status::Cancelled][native_id as usize % 3];
        let mut original = None;
        for status in [Status::Downloading, Status::Paused, terminal] {
            let update = event(native_id, private, status);
            runtime
                .events
                .borrow_mut()
                .push((0, Event::Download(update)));
            let mut transfers =
                runtime
                    .collect_updates()
                    .into_iter()
                    .filter_map(|item| match item {
                        Update::Download(id, snapshot, origin) => Some((id, snapshot, origin)),
                        _ => None,
                    });
            let (id, snapshot, origin) = transfers.next().unwrap();
            assert!(transfers.next().is_none());
            assert_eq!(id, *original.get_or_insert(id));
            let expected = if private {
                ContextKey::Private(ProfileId::DEFAULT)
            } else {
                ContextKey::DEFAULT
            };
            assert_eq!(origin, expected);
            assert_eq!(snapshot.status, status);
            assert_eq!(runtime.downloads.contains_key(&id), status.is_active());
            assert_eq!(
                runtime.native_download_ids.len(),
                usize::from(status.is_active())
            );
            assert_eq!(
                runtime.native_ids_by_download.len(),
                usize::from(status.is_active())
            );
        }
        let late = event(native_id, private, terminal);
        runtime.events.borrow_mut().push((0, Event::Download(late)));
        assert!(
            !runtime
                .collect_updates()
                .iter()
                .any(|item| matches!(item, Update::Download(..)))
        );
    }
    assert!(runtime.downloads.is_empty());
    assert!(runtime.private_transfers.is_empty());
    runtime.close();
}

/// Ladybird does not say whose a private transfer is, and one can end after its last view closed.
#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn a_private_transfer_stays_with_the_profile_that_ran_it() {
    use elaris_core::downloads::{Status, Update as Snapshot};

    let dir = tempfile::tempdir().unwrap();
    let work = elaris_core::profiles::ProfileRegistry::open(
        elaris_core::paths::Paths::for_profile_root(dir.path()),
    )
    .unwrap()
    .create("Work")
    .unwrap();
    let engine_root = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(engine_root.path().to_owned(), None).unwrap();
    let raise = |runtime: &Runtime, native_id, status, announced| {
        let update = Snapshot {
            filename: "file".into(),
            source_url: "https://example.invalid/file".into(),
            destination: None,
            status,
            bytes_downloaded: 25,
            total_bytes: Some(100),
            error: None,
            private: true,
            can_resume: false,
            retrying: false,
            announced,
            native_id,
        };
        let mut events = runtime.events.borrow_mut();
        events.push((0, Event::Download(update)));
    };
    let origins = |runtime: &mut Runtime| -> Vec<ContextKey> {
        let updates = runtime.collect_updates();
        updates.iter().filter_map(Update::origin).collect()
    };

    runtime.own_private_session(work);
    raise(&runtime, 1, Status::Downloading, true);
    assert_eq!(origins(&mut runtime), [ContextKey::Private(work)]);
    // Both end, one never reported before, as another profile's private session takes over.
    raise(&runtime, 1, Status::Cancelled, false);
    raise(&runtime, 2, Status::Cancelled, true);
    runtime.own_private_session(ProfileId::DEFAULT);
    raise(&runtime, 3, Status::Downloading, true);
    assert_eq!(
        origins(&mut runtime),
        [
            ContextKey::Private(work),
            ContextKey::Private(work),
            ContextKey::Private(ProfileId::DEFAULT),
        ]
    );

    // Forgetting another profile's leaves these alone.
    runtime.forget_private_downloads(work);
    raise(&runtime, 3, Status::Downloading, false);
    assert_eq!(
        origins(&mut runtime),
        [ContextKey::Private(ProfileId::DEFAULT)]
    );
    // Their own profile's silences them, the ones not seen yet included, until it opens another.
    runtime.forget_private_downloads(ProfileId::DEFAULT);
    raise(&runtime, 3, Status::Cancelled, false);
    raise(&runtime, 4, Status::Downloading, true);
    assert!(origins(&mut runtime).is_empty());
    raise(&runtime, 4, Status::Cancelled, false);
    raise(&runtime, 5, Status::Cancelled, true);
    runtime.own_private_session(ProfileId::DEFAULT);
    raise(&runtime, 6, Status::Downloading, true);
    assert_eq!(
        origins(&mut runtime),
        [ContextKey::Private(ProfileId::DEFAULT)]
    );
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn resetting_a_view_discards_only_its_reloads_and_buffered_updates() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let reset = TabId::from_raw(1);
    let other = TabId::from_raw(2);
    for tab in [reset, other] {
        assert!(
            runtime
                .apply(Command::Open(
                    tab,
                    Surface::default(),
                    ViewContext::DEFAULT,
                    60.0.into(),
                    0
                ))
                .is_none()
        );
    }
    runtime
        .cache_reloads
        .extend([(2, reset), (3, other), (4, reset)]);
    runtime.handle_events();
    let commit = || Event::NavigationCommitted("https://example.com/".into());
    runtime.events.borrow_mut().extend([
        (reset.raw(), commit()),
        (reset.raw(), Event::Activate),
        (0, Event::Extension(None)),
        (other.raw(), commit()),
    ]);
    runtime.queue_extension_install(1, "Reader".into());

    assert!(matches!(
        runtime.apply(Command::CloseForReset(reset, 1)),
        Some(Update::ViewReset(id, 1)) if id == reset
    ));
    assert_eq!(runtime.cache_reloads, HashMap::from([(3, other)]));
    let updates = runtime.handle_events();
    assert!(matches!(
        updates.as_slice(),
        [
            Update::ExtensionIcon(None),
            Update::Tab(id, TabUpdate::NavigationCommitted(_)),
            Update::ExtensionInstalled(_, _, tabs),
        ] if *id == other && tabs.as_slice() == [other]
    ));
    runtime.close();
}

fn bitmap_surface() -> Surface {
    Surface {
        gpu: None,
        ..Surface::default()
    }
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn only_a_new_document_commit_supersedes_an_install_in_the_same_batch() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let tab = TabId::from_raw(1);
    runtime
        .open(tab, bitmap_surface(), ViewContext::DEFAULT, 60.0.into(), 0)
        .unwrap();
    runtime.handle_events();
    let original = "https://example.com/";
    let url = "https://example.com/#section";
    runtime.events.borrow_mut().extend([
        (tab.raw(), Event::NavigationCommitted(original.into())),
        (tab.raw(), Event::DocumentUrl(url.into())),
        (tab.raw(), Event::Navigation(url.into())),
    ]);
    runtime.queue_extension_install(1, "Reader".into());
    runtime.events.borrow_mut().extend([
        (tab.raw(), Event::DocumentUrl(original.into())),
        (tab.raw(), Event::Navigation(original.into())),
    ]);
    let mut updates = runtime.handle_events().into_iter().filter(|update| {
        matches!(
            update,
            Update::Tab(_, TabUpdate::NavigationCommitted(_)) | Update::ExtensionInstalled(..)
        )
    });
    assert!(matches!(updates.next(), Some(Update::Tab(..))));
    assert!(
        matches!(updates.next(), Some(Update::ExtensionInstalled(_, _, tabs)) if tabs == [tab])
    );

    runtime.queue_extension_install(1, "Translate".into());
    runtime
        .events
        .borrow_mut()
        .push((tab.raw(), Event::NavigationCommitted(original.into())));
    let updates = runtime.handle_events();
    assert!(matches!(
        updates.as_slice(),
        [Update::Tab(_, TabUpdate::NavigationCommitted(_))]
    ));
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn a_woken_view_needs_its_own_commit_before_an_install_can_target_it() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let tab = TabId::from_raw(1);
    let open = || Command::Open(tab, bitmap_surface(), ViewContext::DEFAULT, 60.0.into(), 0);
    assert!(runtime.apply(open()).is_none());
    let url = "https://example.com/";
    runtime
        .events
        .borrow_mut()
        .push((tab.raw(), Event::NavigationCommitted(url.into())));
    runtime.handle_events();
    assert!(matches!(
        runtime.apply(Command::CloseForSleep(tab)),
        Some(Update::SleepClosed(_, Some(_)))
    ));
    assert!(runtime.apply(open()).is_none());
    runtime.queue_extension_install(1, "Reader".into());
    assert!(
        !runtime
            .handle_events()
            .iter()
            .any(|update| matches!(update, Update::ExtensionInstalled(..)))
    );
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn canvas_updates_are_deduplicated_per_document() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let tab = TabId::from_raw(1);
    assert!(
        runtime
            .apply(Command::Open(
                tab,
                bitmap_surface(),
                ViewContext::DEFAULT,
                60.0.into(),
                0,
            ))
            .is_none()
    );
    let dark = Some([15; 3]);
    let light = Some([255; 3]);
    for event in [
        Event::BackgroundColor(dark),
        Event::BackgroundColor(dark),
        Event::NavigationCommitted("https://example.com/".into()),
        Event::BackgroundColor(dark),
        Event::BackgroundColor(light),
        Event::BackgroundColor(None),
        Event::BackgroundColor(None),
    ] {
        runtime.events.borrow_mut().push((1, event));
    }
    let colours: Vec<_> = runtime
        .collect_updates()
        .into_iter()
        .filter_map(|update| match update {
            Update::Tab(_, TabUpdate::BackgroundColor(color)) => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(colours, [dark, dark, light, None]);
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn hidden_frames_keep_two_recent_views_and_restore_idle_tabs() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    runtime.hidden_order = Some(Vec::new());
    let url = format!(
        "file://{}/benchmarks/pages/idle.html",
        env!("CARGO_MANIFEST_DIR")
    );
    let tabs: Vec<_> = (1..=5)
        .map(|id| (TabId::from_raw(id), bitmap_surface()))
        .collect();
    let size = (400, 300);
    let mut previews = HashMap::new();

    for (id, surface) in &tabs {
        surface.request_preview_invalidation();
        for command in [
            Command::Open(*id, surface.clone(), ViewContext::DEFAULT, 60.0.into(), 0),
            Command::View(
                *id,
                ViewCommand::Resize {
                    width: size.0 as i32,
                    height: size.1 as i32,
                    scale: 1.0,
                },
            ),
            Command::View(*id, ViewCommand::Load(url.clone())),
        ] {
            assert!(runtime.apply(command).is_none());
        }
    }
    let until = Instant::now() + Duration::from_secs(10);
    while previews.len() < tabs.len() && Instant::now() < until {
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(100)))
            .unwrap();
        for update in runtime.handle_events() {
            if let Update::Thumbnail(id, thumbnail) = update {
                previews.insert(id, thumbnail);
            }
        }
    }
    assert_eq!(previews.len(), tabs.len());
    for (id, _) in &tabs[..3] {
        assert!(
            runtime
                .apply(Command::View(*id, ViewCommand::Visible(false)))
                .is_none()
        );
    }
    runtime.trim_hidden_frames();

    let (evicted, surface) = &tabs[0];
    assert_eq!(surface.pixels.size(), (160, 120));
    assert!(previews[evicted].get(surface).is_some());
    for (_, surface) in &tabs[1..] {
        assert_eq!(surface.pixels.size(), size);
    }
    assert!(
        runtime
            .apply(Command::View(*evicted, ViewCommand::Visible(true)))
            .is_none()
    );
    assert_eq!(surface.pixels.size(), size);
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn visible_views_sample_their_own_ladybird_frames() {
    let profile = std::env::temp_dir().join(format!("elaris-thumbnails-{}", std::process::id()));
    let (mut runtime, _) = Runtime::start(profile.clone(), None).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("bridge/tests/smoke.html");
    let url = format!("file://{}", path.display());
    let left = TabId::from_raw(1);
    let right = TabId::from_raw(2);
    let hidden = TabId::from_raw(3);
    let left_surface = Surface::default();
    let right_surface = Surface::default();
    for (id, width, surface) in [
        (left, 640, left_surface.clone()),
        (right, 320, right_surface.clone()),
        (hidden, 480, Surface::default()),
    ] {
        assert!(
            runtime
                .apply(Command::Open(
                    id,
                    surface.clone(),
                    ViewContext::DEFAULT,
                    60.0.into(),
                    0,
                ))
                .is_none()
        );
        if id == hidden {
            assert!(
                runtime
                    .apply(Command::View(id, ViewCommand::Visible(false)))
                    .is_none()
            );
        }
        assert!(
            runtime
                .apply(Command::View(
                    id,
                    ViewCommand::Resize {
                        width,
                        height: 480,
                        scale: 1.0,
                    }
                ))
                .is_none()
        );
        surface.request_preview_invalidation();
        assert!(
            runtime
                .apply(Command::View(id, ViewCommand::Load(url.clone())))
                .is_none()
        );
    }
    let until = Instant::now() + Duration::from_secs(10);
    let mut samples = HashMap::new();
    while samples.len() < 2 && Instant::now() < until {
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(100)))
            .unwrap();
        for update in runtime.handle_events() {
            if let Update::Thumbnail(id, thumbnail) = update {
                samples.insert(id, thumbnail);
            }
        }
    }
    let dimensions = |id, surface| samples.get(&id)?.get(surface).map(|pixels| pixels.size());
    let left_size = dimensions(left, &left_surface);
    let right_size = dimensions(right, &right_surface);
    assert!(dimensions(left, &right_surface).is_none());
    assert!(dimensions(right, &left_surface).is_none());

    left_surface.request_preview_invalidation();
    assert!(dimensions(left, &left_surface).is_none());
    assert!(
        runtime
            .apply(Command::View(
                left,
                ViewCommand::Load(format!("{url}?next"))
            ))
            .is_none()
    );
    let until = Instant::now() + Duration::from_secs(10);
    let mut next = None;
    while next.is_none() && Instant::now() < until {
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(100)))
            .unwrap();
        for update in runtime.handle_events() {
            if let Update::Thumbnail(id, thumbnail) = update
                && id == left
            {
                next = thumbnail.get(&left_surface).map(|pixels| pixels.size());
            }
        }
    }
    runtime.close();
    std::fs::remove_dir_all(profile).unwrap();
    assert!(!samples.contains_key(&hidden));
    assert_eq!(left_size, Some((320, 180)));
    assert_eq!(right_size, Some((320, 180)));
    assert_eq!(next, left_size);
}

/// Two profiles through the real host path: engine handles, ownership checks, the runtime and
/// native sessions in roots each profile owns.
#[cfg(elaris_session_probes)]
mod two_profiles;

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn memory_saver_measures_real_views_without_a_task_manager_reply() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    let app = engine.application();
    let tab = TabId::next();
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("benchmarks/pages/idle.html");
    for command in [
        Command::Open(tab, bitmap_surface(), ViewContext::DEFAULT, 60.0.into(), 0),
        Command::View(tab, ViewCommand::Load(format!("file://{}", page.display()))),
    ] {
        assert!(runtime.apply(command).is_none());
    }
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until, "page failed to load");
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(50)))
            .unwrap();
        if runtime.handle_events().into_iter().any(|update| {
            matches!(update,
                Update::Tab(id, TabUpdate::Title(title)) if id == tab && title == "Idle"
            )
        }) {
            break;
        }
    }
    app.request_tab_memory(Instant::now(), Duration::from_secs(30));
    assert!(runtime.apply(fake.commands.try_recv().unwrap()).is_none());
    assert!(engine.tab_memory().snapshot().contains_key(&tab.raw()));
    assert!(app.request_processes(tab));
    assert!(
        matches!(runtime.apply(fake.commands.try_recv().unwrap()), Some(Update::Processes(id, Ok(list))) if id == tab && !list.is_empty())
    );
    runtime.close();
}

/// Reopen the same roots immediately after the last view closes. Time the engine thread through
/// the retirement pass, after each renderer has reported the fixture's title.
#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn last_view_retires_its_session_before_reopen() {
    use elaris_core::{paths::Paths, profiles::ProfileRegistry};

    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_profile_root(&home.path().canonicalize().unwrap().join("app"));
    let engine = paths.profile_dir.clone();
    let private_downloads = engine.join("cache/PrivateDownloads");
    let registry = ProfileRegistry::open(paths).unwrap();
    let other = registry.create("Other").unwrap();
    let default = registry.acquire(ProfileId::DEFAULT).unwrap();
    let container = default.create_container("Work", "blue").unwrap();
    let persistent = |lease: ProfileLease| ViewContext {
        key: ContextKey::Persistent(lease.id(), lease.container_id()),
        lease: Some(Arc::new(lease)),
    };
    let private = ViewContext {
        key: ContextKey::Private(ProfileId::DEFAULT),
        lease: None,
    };
    let (mut runtime, _) = Runtime::start(engine, None).unwrap();
    let url = elaris_core::address::file_url(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("benchmarks/pages/idle.html"),
    );
    for (name, context) in [
        ("profile", persistent(registry.acquire(other).unwrap())),
        (
            "container",
            persistent(default.in_container(container).unwrap()),
        ),
        ("private", private),
    ] {
        for sample in 0..12 {
            let tab = TabId::next();
            let start = Instant::now();
            runtime
                .open(tab, bitmap_surface(), context.clone(), 60.0.into(), 0)
                .unwrap();
            let opened = start.elapsed();
            let view = &mut runtime.views.get_mut(&tab).unwrap().view;
            assert_eq!(view.context().key(), context.key);
            match context.key {
                ContextKey::Persistent(..) => assert!(runtime.sessions.contains_key(&context.key)),
                ContextKey::Private(_) => {
                    let mut entries = private_downloads.read_dir().unwrap();
                    let generation = entries.next().unwrap().unwrap();
                    assert!(generation.file_type().unwrap().is_dir());
                }
            }
            view.resize(320, 240, 1.0).unwrap();
            view.load(&url).unwrap();
            loop {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "{name} title timeout"
                );
                runtime
                    .ladybird
                    .wait(Some(Duration::from_millis(10)))
                    .unwrap();
                if runtime.handle_events().iter().any(|update| {
                    matches!(update, Update::Tab(id, TabUpdate::Title(title)) if *id == tab && title == "Idle")
                }) {
                    break;
                }
            }
            let title = start.elapsed();
            let close = Instant::now();
            runtime.apply(Command::Close(tab));
            runtime.handle_events();
            let closed = close.elapsed();
            match context.key {
                ContextKey::Persistent(..) => assert!(!runtime.sessions.contains_key(&context.key)),
                ContextKey::Private(_) => {
                    assert!(private_downloads.read_dir().unwrap().next().is_none());
                }
            }
            eprintln!(
                "{name} {sample} open_us={} title_us={} close_us={}",
                opened.as_micros(),
                title.as_micros(),
                closed.as_micros()
            );
        }
    }
    runtime.close();
}
