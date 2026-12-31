// SPDX-License-Identifier: GPL-3.0-only

use std::sync::mpsc::channel;

use super::*;

#[test]
fn tab_wakes_follow_the_page_but_shared_and_unknown_wakes_reach_every_window() {
    struct Registered(u64);
    impl Drop for Registered {
        fn drop(&mut self) {
            unregister_window_waker(self.0);
        }
    }

    let mut source = crate::app::AppState::new(None);
    let mut target = crate::app::AppState::new(None);
    let (from, to) = (source.window_id, target.window_id);
    let (source, target) = (&mut source.browser, &mut target.browser);
    let (engine, fake) = Engine::fake();
    source.connect(engine.clone());
    target.connect(engine);
    let left = source.open_tab("left.example").unwrap();
    let right = source.open_tab("right.example").unwrap();
    source.begin_split(left, 0);
    source.place_split(right, 1);
    assert_eq!(source.visible_tabs(), [Some(left), Some(right)]);

    // Dispatch is synchronous. Ignore broadcasts from tests running on other threads.
    let caller = std::thread::current().id();
    let (sender, receiver) = channel();
    let wakers = [from, to].map(|id| {
        let sender = sender.clone();
        let wake: elaris_ui::Waker = Arc::new(move || {
            if std::thread::current().id() == caller {
                sender.send(id).unwrap();
            }
        });
        (id, wake)
    });
    let wakers = HashMap::from(wakers);
    let received = || {
        let mut ids: Vec<_> = receiver.try_iter().collect();
        ids.sort_unstable();
        ids
    };
    let recipients = |update| {
        notify_windows(&wakers, update_tab(&update));
        received()
    };
    let wheel = |id| {
        Update::Tab(
            id,
            TabUpdate::WheelResult {
                cancelled: true,
                scrolled_horizontally: false,
            },
        )
    };
    assert_eq!(recipients(wheel(left)), [from]);
    assert_eq!(recipients(wheel(right)), [from]);
    assert_eq!(recipients(Update::Restarted(1)), [from, to]);

    let mut transit = source.transfer_buffer();
    let section = crate::tab::TabSection::Regular;
    fake.updates
        .send(Update::Tab(right, TabUpdate::Title("Queued".into())))
        .unwrap();
    source
        .hand_over_tab(&mut transit, right, section, 0)
        .unwrap();
    assert_eq!(recipients(wheel(right)), [from, to]);
    source.poll();
    target.poll();
    {
        // Only the handoff uses the global dispatcher. Keep test broadcasts local.
        let _registered = [from, to].map(|id| {
            register_window_waker(id, Arc::clone(&wakers[&id]));
            Registered(id)
        });
        transit.hand_over_tab(target, right, section, 0).unwrap();
        assert_eq!(received(), [to]);
    }
    assert_eq!(recipients(wheel(right)), [to]);
    assert_eq!(recipients(wheel(left)), [from]);
    target.poll();
    assert_eq!(target.tab(right).unwrap().title, "Queued");
    target.close_tab(right);
    assert_eq!(recipients(wheel(right)), [from, to]);
    source.close_tab(left);
}

#[test]
fn an_idle_engine_does_not_collect_window_tab_ids() {
    let (engine, fake) = Engine::fake();
    assert!(
        engine
            .updates_for(|| panic!("idle poll collected tabs"), false)
            .is_empty()
    );
    fake.updates.send(Update::Failed("gone".into())).unwrap();
    let collected = std::cell::Cell::new(false);
    engine.updates_for(
        || {
            collected.set(true);
            Vec::new()
        },
        false,
    );
    assert!(collected.get());
    assert_eq!(engine.failure_after(0), Some((1, "gone".into())));
}

#[test]
fn progress_held_for_absent_windows_keeps_the_announcement_and_the_newest_report() {
    let (engine, fake) = Engine::fake();
    let id = elaris_core::downloads::DownloadId::next().unwrap();
    for (status, bytes) in [
        (elaris_core::downloads::Status::Downloading, 0),
        (elaris_core::downloads::Status::Downloading, 1),
        (elaris_core::downloads::Status::Downloading, 2),
        (elaris_core::downloads::Status::Completed, 3),
    ] {
        fake.updates
            .send(Update::Download(
                id,
                elaris_core::downloads::Update {
                    filename: "file.zip".into(),
                    source_url: "https://example.com/file.zip".into(),
                    destination: None,
                    status,
                    bytes_downloaded: bytes,
                    total_bytes: None,
                    error: None,
                    private: false,
                    can_resume: false,
                    retrying: false,
                    announced: bytes == 0,
                    native_id: 1,
                },
                elaris_core::context::ContextKey::DEFAULT,
            ))
            .unwrap();
        // Only a private window polls.
        assert!(engine.updates_for(Vec::new, true).is_empty());
    }
    let held: Vec<_> = engine
        .updates_for(Vec::new, false)
        .into_iter()
        .map(|update| match update {
            Update::Download(_, download, _) => download.bytes_downloaded,
            _ => panic!("only downloads were sent"),
        })
        .collect();
    assert_eq!(held, [0, 3]);
}

fn resize(tab: u64, width: i32) -> Command {
    Command::View(
        TabId::from_raw(tab),
        ViewCommand::Resize {
            width,
            height: 10,
            scale: 2.0,
        },
    )
}

fn focus(tab: u64) -> Command {
    Command::View(TabId::from_raw(tab), ViewCommand::Focus(true))
}

fn drained(queue: impl IntoIterator<Item = Command>) -> (Vec<Command>, bool) {
    let (sender, receiver) = channel();
    queue.into_iter().for_each(|c| sender.send(c).unwrap());
    let mut applied = Vec::new();
    let open = drain(&receiver, |c| applied.push(c));
    (applied, open)
}

#[test]
fn applies_only_each_tabs_newest_resize_after_the_rest() {
    let (applied, open) = drained([
        resize(1, 1),
        focus(1),
        resize(2, 5),
        resize(1, 2),
        Command::ColorScheme(true),
        resize(1, 3),
    ]);
    assert!(open);
    assert_eq!(
        applied,
        [
            focus(1),
            Command::ColorScheme(true),
            resize(2, 5),
            resize(1, 3)
        ]
    );
}

#[test]
fn stops_at_shutdown_without_applying_what_follows() {
    let (applied, open) = drained([focus(1), resize(1, 1), Command::Shutdown, focus(2)]);
    assert!(!open);
    assert_eq!(applied, [focus(1)]);
}

#[test]
fn stops_once_the_browser_drops_its_engine() {
    let (sender, receiver) = channel::<Command>();
    drop(sender);
    assert!(!drain(&receiver, |_| unreachable!()));
}

#[test]
fn sending_wakes_the_engine_once_it_can_be_woken() {
    let (engine, fake) = Engine::fake();
    engine.send(focus(1));
    let woken = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&woken);
    let _ = engine.wake.set(Box::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    engine.shut_down();
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    let queued: Vec<_> = fake.commands.try_iter().collect();
    assert_eq!(queued, [focus(1), Command::Shutdown]);
}

#[test]
fn command_batches_wake_only_after_queuing_and_on_early_exit() {
    let (engine, fake) = Engine::fake();
    let woken = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&woken);
    let _ = engine.wake.set(Box::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));

    drop(engine.batch());
    assert_eq!(woken.load(Ordering::Relaxed), 0);
    {
        let batch = engine.batch();
        batch.send(focus(1));
        batch.send(resize(1, 100));
        assert_eq!(woken.load(Ordering::Relaxed), 0);
    }
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [focus(1), resize(1, 100)]
    );

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let batch = engine.batch();
        batch.send(focus(2));
        panic!("exit before the batch's end");
    }));
    assert!(result.is_err());
    assert_eq!(woken.load(Ordering::Relaxed), 2);
    assert_eq!(fake.commands.try_iter().collect::<Vec<_>>(), [focus(2)]);

    engine.send(focus(3));
    engine.send(focus(4));
    assert_eq!(woken.load(Ordering::Relaxed), 4);

    let owner = engine.for_browser();
    let batch = engine.batch();
    batch.through(&owner).send(focus(5));
    batch.through(&owner).send(resize(5, 120));
    assert_eq!(woken.load(Ordering::Relaxed), 4);
    drop(batch);
    assert_eq!(woken.load(Ordering::Relaxed), 5);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [focus(3), focus(4), focus(5), resize(5, 120)]
    );
}

#[test]
fn the_first_native_frame_mounts_the_surface_without_rebuilding_for_every_paint() {
    let (engine, _fake) = Engine::fake();
    let mut browser = crate::browser::Browser::default();
    let tab = browser.open_tab("example.com").unwrap();
    browser.connect(engine);
    browser.tab_mut(tab).unwrap().surface.gpu = Some(gpu::GpuSurface::new());
    let surface = browser.tab(tab).unwrap().surface.clone();
    browser.poll();
    assert!(!browser.poll().changed);
    surface.fake_frame();
    let first = browser.poll();
    assert!(first.animating && first.changed);
    surface.fake_frame();
    let next = browser.poll();
    assert!(next.animating && !next.changed);
    #[cfg(target_os = "linux")]
    for bitmap in [true, false] {
        surface.gpu.as_ref().unwrap().set_bitmap(bitmap);
        assert!(browser.poll().changed);
        surface.fake_frame();
        let next = browser.poll();
        assert!(next.animating && !next.changed);
    }
}

#[test]
fn an_idle_window_presents_the_first_page_frame_and_tracks_renderer_handoffs() {
    let (engine, _fake) = Engine::fake();
    let mut state = crate::app::AppState::new(Some("example.com"));
    state.browser.connect(engine);
    let tab = state.browser.active_tab().unwrap().id();
    let surface = &mut state.browser.tab_mut(tab).unwrap().surface;
    surface.gpu = Some(gpu::GpuSurface::new());
    let surface = surface.clone();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    window.poll = Some(crate::app::poll);
    window.frame(0.0);
    window.frame(1.0);
    window.frame(0.0);
    assert!(window.surfaces.is_empty());
    for _ in 0..2 {
        surface.fake_frame();
        window.frame(0.016);
        assert_eq!(window.surfaces.len(), 1);
        assert!(window.presented("page-pixels-surface").is_none());
    }
    #[cfg(target_os = "linux")]
    {
        surface.pixels.set(2, 2, vec![255; 16]);
        for bitmap in [true, false] {
            surface.gpu.as_ref().unwrap().set_bitmap(bitmap);
            window.frame(0.016);
            assert_eq!(window.surfaces.len(), usize::from(!bitmap));
            let pixels = window.presented("page-pixels-surface");
            assert_eq!(
                pixels.map(|(_, opacity)| opacity),
                bitmap.then_some(1.0),
                "the outgoing frame must not fade over its replacement: {pixels:?}"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn missing_vulkan_shows_driver_guidance_only_on_web_pages() {
    for (url, web) in [("example.com", true), ("elaris://settings", false)] {
        let (engine, _fake) = Engine::fake();
        let mut state = crate::app::AppState::new(Some(url));
        state.browser.connect(engine);
        let id = state.browser.active_tab().unwrap().id();
        let surface = &mut state.browser.tab_mut(id).unwrap().surface;
        surface.gpu = None;
        surface.gpu_unavailable = true;
        let mut window = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (960.0, 640.0),
            elaris_ui::Env::default(),
        );
        window.poll = Some(crate::app::poll);
        window.set_system_reduced_motion(true);
        window.frame(0.0);
        window.frame(1.0);
        assert_eq!(
            window
                .presented(&format!("page-error-{}", id.raw()))
                .is_some(),
            web
        );
        assert!(window.presented("page-pixels-surface").is_none());
        let elements = window.elements();
        assert_eq!(
            elements.iter().any(|item| item
                .text
                .as_deref()
                .is_some_and(|text| text.contains("Vulkan driver"))),
            web
        );
        assert!(
            !elements
                .iter()
                .any(|item| item.text.as_deref() == Some("Try Again"))
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_graphics_failure_replaces_the_page_and_recovers_without_mounting_pixels() {
    let (engine, fake) = Engine::fake();
    let mut state = crate::app::AppState::new(Some("example.com"));
    state.browser.connect(engine);
    let id = state.browser.active_tab().unwrap().id();
    let surface = &mut state.browser.tab_mut(id).unwrap().surface;
    let gpu = gpu::GpuSurface::new();
    surface.gpu = Some(gpu.clone());
    let surface = surface.clone();
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::default(),
    );
    window.poll = Some(crate::app::poll);
    window.set_system_reduced_motion(true);
    let error_key = format!("page-error-{}", id.raw());
    window.frame(0.0);
    surface.fake_frame();
    window.frame(1.0);
    assert_eq!(window.surfaces.len(), 1);
    let tab = window.state.browser.tab_mut(id).unwrap();
    tab.engine.pending_load = None;
    tab.update(TabUpdate::NavigationCommitted(tab.url.clone()));
    tab.update(TabUpdate::Loading(false));
    assert!(window.state.browser.can_check_reader(id));
    window.update(crate::app::AppState::start_shields_picker);
    window.frame(0.016);
    assert!(window.state.picking_element(id));
    gpu.fail_presentation(1);
    window.frame(0.016);
    assert!(!window.state.browser.can_check_reader(id));
    assert_eq!(window.presented(&error_key).unwrap().1, 1.0);
    window.update(|state, tx| {
        let survived = state.dismiss_element_picker(tx);
        let available = state.can_start_shields_picker();
        assert!(
            !survived && !available,
            "picker survived={survived}, available={available}"
        );
    });
    assert!(window.surfaces.is_empty());
    assert!(window.presented("page-pixels-surface").is_none());
    assert!(
        window
            .elements()
            .iter()
            .any(|item| item.text.as_deref() == Some("GPU rendering unavailable"))
    );
    window.frame(1.0);
    let [x, y, width, height] = window
        .elements()
        .into_iter()
        .find(|item| item.text.as_deref() == Some("Try Again"))
        .unwrap()
        .rect;
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    fake.commands.try_iter().for_each(drop);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.0);
    assert!(
        fake.commands
            .try_iter()
            .any(|sent| sent == Command::View(id, ViewCommand::Reload))
    );
    gpu.retry_presentation(false);
    fake.updates
        .send(Update::Tab(id, TabUpdate::Loading(false)))
        .unwrap();
    surface.fake_frame();
    window.frame(0.016);
    assert!(window.state.can_start_shields_picker());
    assert!(window.presented(&error_key).is_none());
    assert_eq!(window.surfaces.len(), 1);
    assert!(window.presented("page-pixels-surface").is_none());
}

#[test]
fn switching_tabs_wakes_once_and_preserves_command_order() {
    let (engine, fake) = Engine::fake();
    let mut browser = crate::browser::Browser::default();
    browser.note_scale(1.0, 1.0);
    browser.note_dark(false);
    browser.set_viewport([100.0, 50.0]);
    browser.set_window_focus(true);
    browser.set_viewport_focus(true);
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.connect(engine.clone());
    browser.poll();
    browser.set_viewport([120.0, 50.0]);
    browser.poll();
    fake.commands.try_iter().for_each(drop);

    let woken = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&woken);
    let _ = engine.wake.set(Box::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    browser.activate_tab(second);
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [
            Command::View(first, ViewCommand::Focus(false)),
            Command::View(first, ViewCommand::Visible(false)),
            Command::View(second, ViewCommand::Visible(true)),
            Command::View(
                second,
                ViewCommand::Resize {
                    width: 120,
                    height: 50,
                    scale: 1.0
                }
            ),
            Command::View(second, ViewCommand::Focus(true)),
        ]
    );
    browser.activate_tab(first);
    assert_eq!(woken.load(Ordering::Relaxed), 2);
    assert_eq!(
        fake.commands.try_iter().collect::<Vec<_>>(),
        [
            Command::View(second, ViewCommand::Focus(false)),
            Command::View(first, ViewCommand::Visible(true)),
            Command::View(first, ViewCommand::Focus(true)),
            Command::View(second, ViewCommand::Visible(false)),
        ]
    );
    browser.poll();
    assert_eq!(woken.load(Ordering::Relaxed), 2);
    assert!(fake.commands.try_recv().is_err());
}

#[test]
fn switching_between_profiles_and_containers_wakes_once() {
    let root = tempfile::tempdir().unwrap();
    let registry = elaris_core::profiles::ProfileRegistry::open(
        elaris_core::paths::Paths::for_profile_root(root.path()),
    )
    .unwrap();
    let work = registry.create("Work").unwrap();
    let lease = Arc::new(registry.acquire(work).unwrap());
    let container = lease.create_container("Mail", "orange").unwrap();

    let (engine, fake) = Engine::fake();
    let mut browser = crate::browser::Browser::default();
    browser.note_scale(1.0, 1.0);
    browser.note_dark(false);
    browser.set_viewport([100.0, 50.0]);
    browser.set_window_focus(true);
    browser.set_viewport_focus(true);
    let home = browser.open_tab("example.com").unwrap();
    browser.add_profile(work, Some(lease));
    let space = browser.create_space("Work", None, None, work).unwrap();
    let mail = browser.site(work, container).unwrap();
    let [plain, mail] = [work.into(), mail].map(|site| {
        browser
            .restore_tab_into(
                "https://example.org/",
                "",
                false,
                crate::tab::TabSection::Regular,
                space,
                site,
            )
            .unwrap()
    });
    browser.connect(engine.clone());
    browser.activate_tab(home);
    browser.poll();
    fake.commands.try_iter().for_each(drop);

    let woken = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&woken);
    let _ = engine.wake.set(Box::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    for (from, to) in [(home, mail), (mail, plain), (plain, home)] {
        browser.activate_tab(to);
        assert_eq!(woken.swap(0, Ordering::Relaxed), 1);
        let sent: Vec<_> = fake.commands.try_iter().collect();
        let release = Command::View(from, ViewCommand::Focus(false));
        assert_eq!(sent[0], release, "the old page lets go of focus first");
        let (left, shown): (Vec<_>, Vec<_>) = sent
            .into_iter()
            .partition(|command| matches!(command, Command::View(tab, _) if *tab == from));
        assert_eq!(
            left,
            [release, Command::View(from, ViewCommand::Visible(false))]
        );
        assert_eq!(
            shown,
            [
                Command::View(to, ViewCommand::Visible(true)),
                Command::View(to, ViewCommand::Focus(true)),
            ]
        );
    }

    // A new accent reaches every open page, whoever owns it, in one wake too.
    let colored = |browser: &crate::browser::Browser| {
        browser.note_selection_colors(1, 10);
        fake.commands
            .try_iter()
            .map(|command| match command {
                Command::View(tab, ViewCommand::SelectionColors { .. }) => tab,
                other => panic!("unexpected {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let told = colored(&browser);
    assert_eq!(told.len(), 3);
    assert!([home, plain, mail].iter().all(|tab| told.contains(tab)));
    assert_eq!(woken.swap(0, Ordering::Relaxed), 1);
    assert!(colored(&browser).is_empty());
    assert_eq!(woken.load(Ordering::Relaxed), 0);
}

#[test]
fn surfaces_are_equal_only_to_themselves() {
    let surface = Surface::default();
    assert_eq!(surface, surface.clone());
    assert_ne!(surface, Surface::default());
}

#[test]
fn reopened_views_capture_preview_revision_before_later_navigation() {
    let (engine, fake) = Engine::fake();
    let surface = Surface::default();
    let tab = TabId::next();
    for _ in 0..3 {
        surface.request_preview_invalidation();
    }
    engine.open(tab, surface.clone(), false, 60.0.into());
    let restore = ViewCommand::Restore("https://example.com".into());
    assert!(restore.invalidates_preview());
    surface.request_preview_invalidation();
    engine.send(Command::View(tab, restore));
    let queued: Vec<_> = fake.commands.try_iter().collect();
    assert!(matches!(&queued[0], Command::Open(_, _, _, _, 3)));
    assert_eq!(surface.preview_source.revision(), 4);
}

#[test]
fn a_stopped_backend_cannot_restore_queued_extension_grants() {
    let (engine, fake) = Engine::fake();
    let bindings = || {
        Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
            enabled: Some(vec!["notes".into()]),
            normal: vec!["Alt+Shift+Y".into()],
            ..Default::default()
        })
    };
    fake.updates.send(bindings()).unwrap();
    engine.updates_for(Vec::new, false);
    assert_eq!(engine.enabled_extensions(), Some(vec!["notes".into()]));
    fake.updates.send(bindings()).unwrap();
    engine.updates.backend_stopped();
    assert_eq!(engine.enabled_extensions(), None);
    engine.updates_for(Vec::new, false);
    assert_eq!(engine.enabled_extensions(), None);
    assert!(engine.has_extension_shortcut("Alt+Shift+Y"));
    fake.updates.send(bindings()).unwrap();
    assert_eq!(engine.enabled_extensions(), Some(vec!["notes".into()]));
}
