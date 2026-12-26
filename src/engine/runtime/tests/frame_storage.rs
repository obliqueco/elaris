// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn idle_engine_releases_the_spare_without_another_paint() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let wake = runtime.ladybird.waker().unwrap();
    let guard = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        wake.wake();
    });
    runtime.bitmap_spare.recycle(vec![0; 4096], 4096);
    let start = Instant::now();
    while runtime.bitmap_spare.retained_bytes() != 0 && start.elapsed() < Duration::from_millis(800)
    {
        runtime.wait().unwrap();
        runtime.handle_events();
    }
    guard.join().unwrap();
    assert_eq!(runtime.bitmap_spare.retained_bytes(), 0);
    runtime.close();
}

#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn bitmap_frames_reuse_storage_across_paints_but_not_hiding_or_closing() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    let tab = TabId::from_raw(1);
    let surface = Surface {
        gpu: None,
        ..Surface::default()
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("bridge/tests/smoke.html");
    for command in [
        Command::Open(tab, surface.clone(), ViewContext::DEFAULT, 60.0.into(), 0),
        Command::View(tab, ViewCommand::Load(format!("file://{}", path.display()))),
    ] {
        assert!(runtime.apply(command).is_none());
    }
    let replay = |runtime: &mut Runtime| {
        let view = runtime.views.get_mut(&tab).unwrap();
        view.gate.forget_frame();
        show_frame(view, false, &mut runtime.bitmap_spare).unwrap();
    };
    for (width, height) in [(320, 240), (900, 650), (400, 300)] {
        let resize = ViewCommand::Resize {
            width,
            height,
            scale: 1.0,
        };
        assert!(runtime.apply(Command::View(tab, resize)).is_none());
        let until = Instant::now() + Duration::from_secs(10);
        while surface.pixels.with_rgba(|w, h, bytes| {
            (w, h) == (width as u32, height as u32)
                && bytes[bytes.len() - 4..] == [0, 128, 255, 255]
        }) != Some(true)
        {
            assert!(Instant::now() < until, "no {width}x{height} bitmap");
            runtime
                .ladybird
                .wait(Some(Duration::from_millis(10)))
                .unwrap();
            runtime.handle_events();
        }
        let address = surface.pixels.with_rgba(|_, _, bytes| bytes.as_ptr());
        replay(&mut runtime);
        assert_ne!(
            surface.pixels.with_rgba(|_, _, bytes| bytes.as_ptr()),
            address
        );
        replay(&mut runtime);
        assert_eq!(
            surface.pixels.with_rgba(|_, _, bytes| bytes.as_ptr()),
            address
        );
        let frame = runtime.views[&tab].view.frame().unwrap().unwrap();
        let expected = runtime
            .views
            .get_mut(&tab)
            .unwrap()
            .view
            .copy_frame(&frame)
            .unwrap();
        surface
            .pixels
            .with_rgba(|_, _, bytes| assert_eq!(bytes, expected.as_slice()))
            .unwrap();
    }
    assert_eq!(runtime.bitmap_spare.retained_bytes(), 400 * 300 * 4);
    assert!(
        runtime
            .apply(Command::View(tab, ViewCommand::Visible(false)))
            .is_none()
    );
    assert_eq!(runtime.bitmap_spare.retained_bytes(), 0);
    assert!(
        runtime
            .apply(Command::View(tab, ViewCommand::Visible(true)))
            .is_none()
    );
    replay(&mut runtime);
    assert_eq!(runtime.bitmap_spare.retained_bytes(), 400 * 300 * 4);
    runtime.close_view(tab);
    assert_eq!(runtime.bitmap_spare.retained_bytes(), 0);
    runtime.close();
}

/// A runtime with one hidden tab that holds a full frame from a GPU surface.
#[cfg(target_os = "linux")]
fn hidden_gpu_page(profile: &Path) -> (Runtime, TabId) {
    let (mut runtime, _) = Runtime::start(profile.to_owned(), None).unwrap();
    runtime.hidden_order = Some(Vec::new());
    let tab = TabId::from_raw(1);
    let surface = Surface {
        gpu: Some(crate::engine::gpu::GpuSurface::new()),
        ..Surface::default()
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("bridge/tests/smoke.html");
    let resize = ViewCommand::Resize {
        width: 320,
        height: 240,
        scale: 1.0,
    };
    for command in [
        Command::Open(tab, surface, ViewContext::DEFAULT, 60.0.into(), 0),
        Command::View(tab, resize),
        Command::View(tab, ViewCommand::Load(format!("file://{}", path.display()))),
    ] {
        assert!(runtime.apply(command).is_none());
    }
    let until = Instant::now() + Duration::from_secs(10);
    while !runtime.views[&tab].holds_full_frame() {
        assert!(Instant::now() < until, "no first frame");
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
    }
    assert!(
        runtime
            .apply(Command::View(tab, ViewCommand::Visible(false)))
            .is_none()
    );
    runtime.trim_hidden_frames();
    assert!(runtime.views[&tab].holds_full_frame());
    assert!(!runtime.hidden_frames_dirty);
    (runtime, tab)
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn a_hidden_view_that_waited_for_a_buffer_is_trimmed_once_it_shows() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, tab) = hidden_gpu_page(profile.path());
    let view = runtime.views.get_mut(&tab).unwrap();
    view.gate.forget_frame();
    view.gpu_waiting = true;

    assert!(runtime.release_gpu_frames().is_empty());
    assert!(runtime.views[&tab].holds_full_frame());
    assert!(runtime.hidden_frames_dirty);
    runtime.close();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a built Ladybird bridge and helper processes"]
fn a_hidden_view_is_trimmed_after_a_renderer_handoff() {
    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, tab) = hidden_gpu_page(profile.path());
    let handoff = Command::View(tab, ViewCommand::HostLayer(false));
    assert!(runtime.apply(handoff).is_none());
    assert!(runtime.views[&tab].holds_full_frame());
    assert!(runtime.hidden_frames_dirty);
    runtime.close();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a built Ladybird bridge and Metal"]
fn hidden_gpu_pages_keep_two_copies_and_restore_without_a_new_paint() {
    use crate::engine::gpu::GpuSurface;

    let profile = tempfile::tempdir().unwrap();
    let (mut runtime, _) = Runtime::start(profile.path().to_owned(), None).unwrap();
    runtime.hidden_order = Some(Vec::new());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("bridge/tests/smoke.html");
    let tabs: Vec<_> = (1..=3)
        .map(|id| (TabId::from_raw(id), GpuSurface::new()))
        .collect();
    for (id, gpu) in &tabs {
        let surface = Surface {
            gpu: Some(gpu.clone()),
            ..Surface::default()
        };
        for command in [
            Command::Open(*id, surface, ViewContext::DEFAULT, 60.0.into(), 0),
            Command::View(
                *id,
                ViewCommand::Resize {
                    width: 800,
                    height: 600,
                    scale: 1.0,
                },
            ),
            Command::View(*id, ViewCommand::Load(format!("file://{}", path.display()))),
        ] {
            assert!(runtime.apply(command).is_none());
        }
    }
    let until = Instant::now() + Duration::from_secs(10);
    let current = |gpu: &GpuSurface| gpu.native().latest().map(|frame| frame.size);
    let blue = |frame: &elaris_ui::native_surface::Frame| {
        frame.with_bgra_rows(|row| {
            let last = row(frame.size[1] as usize - 1);
            last[last.len() - 4..] == [255, 128, 0, 255]
        }) == Some(true)
    };
    while !tabs.iter().all(|(_, gpu)| {
        gpu.native()
            .latest()
            .is_some_and(|frame| frame.size == [800, 600] && blue(&frame))
    }) {
        assert!(Instant::now() < until, "no full Metal frame");
        runtime
            .ladybird
            .wait(Some(Duration::from_millis(10)))
            .unwrap();
        runtime.handle_events();
    }
    let (first, gpu) = &tabs[0];
    let held = gpu.native().latest().unwrap();
    let previous = std::sync::Arc::downgrade(&held);
    for (id, _) in &tabs {
        assert!(
            runtime
                .apply(Command::View(*id, ViewCommand::Visible(false)))
                .is_none()
        );
    }
    let view = runtime.views.get_mut(first).unwrap();
    view.gpu_waiting = true;
    view.hosted = true;
    assert!(!view.holds_full_frame());
    view.hosted = false;
    runtime.trim_hidden_frames();
    assert_eq!(current(gpu), Some([160, 120]));
    assert!(blue(&gpu.native().latest().unwrap()));
    assert!(runtime.views[first].showing_fallback);
    assert!(!runtime.views[first].gpu_waiting);
    assert_eq!(held.size, [800, 600]);
    assert!(blue(&held));
    drop(held);
    assert!(previous.upgrade().is_none());
    for (_, other) in &tabs[1..] {
        assert_eq!(current(other), Some([800, 600]));
    }

    for index in 0..9 {
        let (id, gpu) = &tabs[index % tabs.len()];
        assert_eq!(current(gpu), Some([160, 120]));
        assert!(
            runtime
                .apply(Command::View(*id, ViewCommand::Visible(true)))
                .is_none()
        );
        assert_eq!(current(gpu), Some([800, 600]));
        assert!(blue(&gpu.native().latest().unwrap()));
        assert!(!runtime.views[id].showing_fallback);
        assert!(
            runtime
                .apply(Command::View(*id, ViewCommand::Visible(false)))
                .is_none()
        );
        runtime.trim_hidden_frames();
    }
    runtime.close();
}
