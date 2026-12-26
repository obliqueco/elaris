use super::*;
use crate::{Color, Cx, El, Env, Runtime, WindowBackdrop, el, text};

fn render_with_damage(
    gpu: &Gpu,
    renderer: &mut Renderer,
    rt: &mut Runtime<String>,
    size: (u32, u32),
    arm: bool,
) -> (Vec<u8>, Drawn) {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("damaged-test-target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OFFSCREEN_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let readback = elaris_ui_staging::Readback::new(&gpu.device, "damaged-test-readback", size.0, size.1, 4);
    let clear = rt.clear_color();
    renderer.set_fade_stops(rt.fade_stops());
    renderer.prepare_ui(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
    if arm {
        renderer.arm_damage(&gpu.device, &gpu.queue, &[[0, 0, size.0, size.1]], clear, size, OFFSCREEN_FORMAT, true);
    }
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if !(renderer.armed() && renderer.draw_armed(&mut encoder, &view)) {
        renderer.draw_timed(&mut encoder, &view, clear, None);
    }
    let drawn = renderer.damage_drawn();
    readback.copy_from(&mut encoder, &texture);
    renderer.submit(&gpu.queue, encoder);
    (readback.read(&gpu.device), drawn)
}

#[test]
fn transparent_window_with_active_backdrop_does_not_ghost_previous_text_under_damage() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (240u32, 80u32);
    #[allow(clippy::ptr_arg, reason = "the view's state type is the signature's, by reference")]
    fn view(label: &String, cx: &mut Cx<String>) -> El {
        let bg = if cx.window_backdrop().is_active() {
            Color::TRANSPARENT
        } else {
            Color { r: 0.1, g: 0.1, b: 0.1, a: 1.0 }
        };
        el().w_full()
            .h_full()
            .fill(bg)
            .child(text(label.as_str()).color(Color::WHITE))
    }

    let mut rt = Runtime::new("MicaAlt".to_owned(), view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    rt.core_mut().transparent = true;
    rt.set_window_backdrop(WindowBackdrop::Mica);
    rt.frame(0.0);
    assert_eq!(rt.clear_color(), [0.0; 4]);

    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    // Frame 1 draws "MicaAlt" over the transparent root, catching up the retained texture whole.
    let (frame1, drawn1) = render_with_damage(&gpu, &mut renderer, &mut rt, size, true);
    assert_eq!(drawn1, Ok(KeptDraw::Whole), "first transparent damage frame catches up whole");
    assert!(frame1.as_chunks::<4>().0.iter().any(|px| px[3] > 0), "frame 1 must draw visible glyphs");

    // Frame 2 replaces the text with shorter "Mica" over the transparent root: the non-blending
    // transparent clear pipeline must erase the old glyphs completely with zero ghosting.
    rt.update(|s, tx| {
        *s = "Mica".to_owned();
        tx.instant();
    });
    rt.frame(0.0);
    let (frame2, drawn2) = render_with_damage(&gpu, &mut renderer, &mut rt, size, true);
    assert_eq!(drawn2, Ok(KeptDraw::Partial), "transparent [0; 4] partial damage succeeds via non-blending clear");

    // Non-zero translucent clears (0 < alpha < 1) still decline partial damage.
    renderer.arm_damage(&gpu.device, &gpu.queue, &[[0, 0, size.0, size.1]], [0.0, 0.0, 0.0, 0.5], size, OFFSCREEN_FORMAT, true);
    assert_eq!(renderer.damage_drawn(), Err("clear"), "non-zero translucent clear must still decline partial damage");

    // Compare against a fresh render of the same "Mica" tree into a clean transparent target.
    let mut fresh_rt = Runtime::new("Mica".to_owned(), view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    fresh_rt.core_mut().transparent = true;
    fresh_rt.set_window_backdrop(WindowBackdrop::Mica);
    fresh_rt.frame(0.0);
    let mut fresh_renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (fresh, _) = render_with_damage(&gpu, &mut fresh_renderer, &mut fresh_rt, size, false);
    assert!(fresh.as_chunks::<4>().0.iter().any(|px| px[3] > 0), "fresh render must draw visible glyphs");
    assert_ne!(frame1, fresh, "MicaAlt and Mica must differ in rendered pixels");

    assert_eq!(
        frame2, fresh,
        "transparent window with active backdrop must not retain previous frame's text pixels",
    );

    // Opaque window (clear[3] == 1.0) still takes partial damage cleanly and matches a fresh render.
    let mut opaque_rt = Runtime::new("MicaAlt".to_owned(), view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    opaque_rt.frame(0.0);
    assert_eq!(opaque_rt.clear_color()[3], 1.0);
    let mut opaque_renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (_, op1) = render_with_damage(&gpu, &mut opaque_renderer, &mut opaque_rt, size, true);
    assert_eq!(op1, Ok(KeptDraw::Whole), "first kept frame draws whole and must present whole");
    opaque_rt.update(|s, tx| {
        *s = "Mica".to_owned();
        tx.instant();
    });
    opaque_rt.frame(0.0);
    let (opaque_frame2, op2) = render_with_damage(&gpu, &mut opaque_renderer, &mut opaque_rt, size, true);
    assert_eq!(op2, Ok(KeptDraw::Partial), "opaque partial damage must succeed on frame 2");
    let mut opaque_fresh_rt = Runtime::new("Mica".to_owned(), view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    opaque_fresh_rt.frame(0.0);
    let mut opaque_fresh_renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (opaque_fresh, _) = render_with_damage(&gpu, &mut opaque_fresh_renderer, &mut opaque_fresh_rt, size, false);
    assert_eq!(opaque_frame2, opaque_fresh, "opaque partial damage must match fresh render");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn surface_to_empty_surface_catchup_requests_whole_present() {
    use crate::native_surface::{ByteFrame, ColorInfo, Format, NativeSurface, SurfaceFit};

    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (120u32, 80u32);
    fn view(surface: &NativeSurface, _: &mut Cx<NativeSurface>) -> El {
        el().w_full()
            .h_full()
            .fill(Color { r: 0.1, g: 0.1, b: 0.1, a: 1.0 })
            .child(el().w_full().h_full().native_surface(surface, SurfaceFit::Fill))
    }

    let loaded = NativeSurface::new();
    let mut bgra = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for _ in 0..(size.0 * size.1) {
        bgra.extend_from_slice(&[0, 0, 255, 255]); // opaque red in BGRA
    }
    loaded
        .push_bytes(ByteFrame { width: size.0, height: size.1, format: Format::Bgra, color: ColorInfo::default(), planes: [bgra, vec![]] }, 1)
        .unwrap();
    let empty = NativeSurface::new();

    let mut rt = Runtime::new(loaded, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    let mut step = |rt: &mut Runtime<NativeSurface>, rect: [u32; 4]| -> Drawn {
        rt.frame(0.0);
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("damaged-surface-test-target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let clear = rt.clear_color();
        renderer.set_fade_stops(rt.fade_stops());
        renderer.prepare_ui(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
        renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, size);
        renderer.arm_damage(&gpu.device, &gpu.queue, &[rect], clear, size, OFFSCREEN_FORMAT, true);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if !(renderer.armed() && renderer.draw_armed(&mut encoder, &view)) {
            renderer.draw_timed(&mut encoder, &view, clear, None);
        }
        let drawn = renderer.damage_drawn();
        renderer.submit(&gpu.queue, encoder);
        drawn
    };

    // Frame 1: active NativeSurface draws whole and leaves the kept frame behind.
    assert_eq!(step(&mut rt, [0, 0, 16, 16]), Err("surface"));

    // Frame 2: switching to a new tab whose NativeSurface has no frame yet catches up the kept
    // frame by drawing whole; Windows must present the whole window, not just the 16x16 rect.
    rt.update(|s, tx| {
        *s = empty;
        tx.instant();
    });
    assert_eq!(step(&mut rt, [0, 0, 16, 16]), Ok(KeptDraw::Whole));

    // Frame 3: kept frame is now current and synced with the last whole present, so partial
    // redraw and partial present resume.
    assert_eq!(step(&mut rt, [0, 0, 16, 16]), Ok(KeptDraw::Partial));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_drawable_surface_releases_the_retained_window_but_an_empty_one_does_not() {
    use crate::native_surface::{ByteFrame, ColorInfo, Format, NativeSurface, SurfaceFit};

    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (16, 8);
    let surface = NativeSurface::new();
    let mut rt = Runtime::new(surface.clone(), |s, _| el().w_full().h_full().native_surface(s, SurfaceFit::Fill),
        (16.0, 8.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, size);
    renderer.arm_damage(&gpu.device, &gpu.queue, &[[0, 0, 4, 4]], rt.clear_color(), size, OFFSCREEN_FORMAT, true);
    assert!(!renderer.release_damage_for_surfaces());
    assert!(renderer.has_retained_damage());

    surface.push_bytes(ByteFrame {
        width: 16, height: 8, format: Format::Bgra, color: ColorInfo::default(), planes: [vec![255; 16 * 8 * 4], vec![]],
    }, 1).unwrap();
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, size);
    assert!(renderer.release_damage_for_surfaces());
    assert!(!renderer.has_retained_damage());
    assert!(!renderer.armed());
}

fn render_target_with_usage<S: 'static>(
    gpu: &Gpu,
    renderer: &mut Renderer,
    rt: &mut Runtime<S>,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    rects: Option<&[[u32; 4]]>,
    copy_dst: bool,
) -> (Vec<u8>, Drawn) {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
        | wgpu::TextureUsages::COPY_SRC
        | if copy_dst { wgpu::TextureUsages::COPY_DST } else { wgpu::TextureUsages::empty() };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("damaged-mode-test-target"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let readback = elaris_ui_staging::Readback::new(&gpu.device, "damaged-mode-test-readback", size.0, size.1, 4);
    let clear = rt.clear_color();
    renderer.set_fade_stops(rt.fade_stops());
    renderer.prepare_ui(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
    if let Some(rects) = rects {
        renderer.arm_damage(&gpu.device, &gpu.queue, rects, clear, size, format, copy_dst);
    }
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &view, clear);
    let drawn = renderer.damage_drawn();
    readback.copy_from(&mut encoder, &texture);
    renderer.submit(&gpu.queue, encoder);
    (readback.read(&gpu.device), drawn)
}

#[test]
fn non_copy_dst_blit_fallback_and_copy_path_match_fresh_and_clip_to_damage_rect() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (160u32, 80u32);
    fn view(phase: &u8, _: &mut Cx<u8>) -> El {
        let left = if *phase == 0 {
            Color { r: 0.9, g: 0.1, b: 0.1, a: 1.0 }
        } else {
            Color { r: 0.1, g: 0.9, b: 0.1, a: 1.0 }
        };
        let right = if *phase == 0 {
            Color { r: 0.1, g: 0.2, b: 0.9, a: 1.0 }
        } else {
            Color { r: 0.95, g: 0.85, b: 0.1, a: 1.0 }
        };
        el().w_full()
            .h_full()
            .fill(Color { r: 0.1, g: 0.1, b: 0.12, a: 1.0 })
            .child(el().absolute(10.0, 16.0).size(40.0, 40.0).fill(left))
            .child(el().absolute(100.0, 16.0).size(40.0, 40.0).fill(right))
    }

    for (format, srgb_blend) in [(OFFSCREEN_FORMAT, true), (OFFSCREEN_FORMAT_LINEAR, false)] {
        for copy_dst in [true, false] {
            let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
            rt.core_mut().set_srgb_blend(srgb_blend);
            rt.frame(0.0);

            let mut renderer = Renderer::new(&gpu.device, format);
            // Frame 1: first armed frame catches up whole and copies or blits to target.
            let (frame1, d1) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, format, Some(&[[100, 16, 40, 40]]), copy_dst);
            assert_eq!(d1, Ok(KeptDraw::Whole), "first frame must catch up whole ({format:?}, copy_dst={copy_dst})");

            let mut fresh1_rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
            fresh1_rt.core_mut().set_srgb_blend(srgb_blend);
            fresh1_rt.frame(0.0);
            let mut fresh_renderer = Renderer::new(&gpu.device, format);
            let (fresh1, _) = render_target_with_usage(&gpu, &mut fresh_renderer, &mut fresh1_rt, size, format, None, copy_dst);
            assert_eq!(frame1, fresh1, "frame 1 must match fresh render ({format:?}, copy_dst={copy_dst})");

            // Frame 2: change both boxes in the scene, but arm only the right box.
            // Scissor clipping must update the right box and keep the left box from frame 1.
            rt.update(|p, tx| {
                *p = 1;
                tx.instant();
            });
            rt.frame(0.0);
            let (clipped, d2) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, format, Some(&[[96, 12, 48, 48]]), copy_dst);
            assert_eq!(d2, Ok(KeptDraw::Partial), "frame 2 must redraw partially ({format:?}, copy_dst={copy_dst})");

            let px = |buf: &[u8], x: u32, y: u32| -> [u8; 4] {
                let at = ((y * size.0 + x) * 4) as usize;
                [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]
            };
            assert_eq!(
                px(&clipped, 30, 36),
                px(&frame1, 30, 36),
                "pixels outside the armed rect must keep frame 1 content ({format:?}, copy_dst={copy_dst})",
            );
            assert_ne!(
                px(&clipped, 120, 36),
                px(&frame1, 120, 36),
                "pixels inside the armed rect must update to frame 2 content ({format:?}, copy_dst={copy_dst})",
            );

            // Frame 3: arm both boxes so retained matches a fresh phase-1 render byte-for-byte.
            let (frame3, d3) = render_target_with_usage(
                &gpu,
                &mut renderer,
                &mut rt,
                size,
                format,
                Some(&[[8, 12, 48, 48], [96, 12, 48, 48]]),
                copy_dst,
            );
            assert_eq!(d3, Ok(KeptDraw::Partial));
            let mut fresh2_rt = Runtime::new(1u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
            fresh2_rt.core_mut().set_srgb_blend(srgb_blend);
            fresh2_rt.frame(0.0);
            let (fresh2, _) = render_target_with_usage(&gpu, &mut fresh_renderer, &mut fresh2_rt, size, format, None, copy_dst);
            assert_eq!(frame3, fresh2, "full damage update must match fresh render ({format:?}, copy_dst={copy_dst})");
        }
    }
}

#[test]
fn format_switch_and_resize_invalidate_retained_damage_on_blit_path() {
    let Some(gpu) = Gpu::test_headless() else { return };
    fn view(phase: &u8, _: &mut Cx<u8>) -> El {
        let color = if *phase == 0 {
            Color { r: 0.2, g: 0.6, b: 0.9, a: 1.0 }
        } else {
            Color { r: 0.9, g: 0.3, b: 0.2, a: 1.0 }
        };
        el().w_full()
            .h_full()
            .fill(Color { r: 0.12, g: 0.12, b: 0.14, a: 1.0 })
            .child(el().absolute(12.0, 12.0).size(48.0, 32.0).fill(color))
    }

    let size1 = (120u32, 64u32);
    let mut rt = Runtime::new(0u8, view, (size1.0 as f32, size1.1 as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    // Frame 1 & 2 on Rgba8Unorm without COPY_DST: catch-up whole, then partial.
    let (_, d1) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size1, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d1, Ok(KeptDraw::Whole));
    let (_, d2) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size1, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d2, Ok(KeptDraw::Partial));

    // Blend/format switch invalidates retained texture and blit pipeline -> must catch up whole.
    renderer.set_format(&gpu.device, OFFSCREEN_FORMAT_LINEAR);
    rt.core_mut().set_srgb_blend(false);
    rt.frame(0.0);
    let (after_fmt, d3) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size1, OFFSCREEN_FORMAT_LINEAR, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d3, Ok(KeptDraw::Whole), "format switch must invalidate retained damage texture");
    let (_, d4) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size1, OFFSCREEN_FORMAT_LINEAR, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d4, Ok(KeptDraw::Partial), "partial redraw resumes after format-switch catch-up");

    let mut fresh_rt = Runtime::new(0u8, view, (size1.0 as f32, size1.1 as f32), Env::new(true, 1.0));
    fresh_rt.core_mut().set_srgb_blend(false);
    fresh_rt.frame(0.0);
    let mut fresh_renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT_LINEAR);
    let (fresh_fmt, _) = render_target_with_usage(&gpu, &mut fresh_renderer, &mut fresh_rt, size1, OFFSCREEN_FORMAT_LINEAR, None, false);
    assert_eq!(after_fmt, fresh_fmt, "format-switch catch-up must match fresh render");

    // Resize invalidates retained texture -> must catch up whole, then resume partial.
    let size2 = (160u32, 96u32);
    rt.set_viewport((size2.0 as f32, size2.1 as f32), 1.0);
    rt.update(|p, tx| {
        *p = 1;
        tx.instant();
    });
    rt.frame(0.0);
    let (after_resize, d5) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size2, OFFSCREEN_FORMAT_LINEAR, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d5, Ok(KeptDraw::Whole), "resize must invalidate retained damage texture");
    let (_, d6) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size2, OFFSCREEN_FORMAT_LINEAR, Some(&[[10, 10, 52, 36]]), false);
    assert_eq!(d6, Ok(KeptDraw::Partial), "partial redraw resumes at new size");

    let mut fresh_resized = Runtime::new(1u8, view, (size2.0 as f32, size2.1 as f32), Env::new(true, 1.0));
    fresh_resized.core_mut().set_srgb_blend(false);
    fresh_resized.frame(0.0);
    let (fresh_r, _) = render_target_with_usage(&gpu, &mut fresh_renderer, &mut fresh_resized, size2, OFFSCREEN_FORMAT_LINEAR, None, false);
    assert_eq!(after_resize, fresh_r, "resized catch-up must match fresh render");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn give_back_unseen_drops_retained_damage_texture_and_wakes_cleanly() {
    let Some(gpu) = Gpu::test_headless() else { return };
    fn view(phase: &u8, _: &mut Cx<u8>) -> El {
        let color = if *phase == 0 {
            Color { r: 0.2, g: 0.6, b: 0.9, a: 1.0 }
        } else {
            Color { r: 0.9, g: 0.3, b: 0.2, a: 1.0 }
        };
        el().w_full()
            .h_full()
            .fill(Color { r: 0.12, g: 0.12, b: 0.14, a: 1.0 })
            .child(el().absolute(12.0, 12.0).size(48.0, 32.0).fill(color))
    }

    let size = (120u32, 64u32);
    let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("baseline poll");

    #[cfg(feature = "test-gpu-counters")]
    let base_textures = gpu.device.get_internal_counters().hal.textures.read();

    // Two armed frames populate and reuse the retained full-window damage texture.
    let (_, d1) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), true);
    assert_eq!(d1, Ok(KeptDraw::Whole));
    let (before_hide, d2) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), true);
    assert_eq!(d2, Ok(KeptDraw::Partial));
    assert!(renderer.has_retained_damage());
    #[cfg(feature = "test-gpu-counters")]
    assert_eq!(gpu.device.get_internal_counters().hal.textures.read(), base_textures + 1);

    // Visible idle rest (give_back(false)) keeps the retained damage texture warm.
    {
        let core = rt.core_mut();
        renderer.give_back(false, &mut core.text.atlas.resident_caches, &core.images);
    }
    assert!(renderer.has_retained_damage(), "visible idle rest keeps retained damage texture");

    // Out-of-sight rest (give_back(true)) drops the retained full-window damage texture.
    {
        let core = rt.core_mut();
        renderer.give_back(true, &mut core.text.atlas.resident_caches, &core.images);
    }
    gpu.queue.submit(std::iter::empty());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("unseen retire poll");
    assert!(!renderer.has_retained_damage(), "give_back(true) drops retained damage texture");
    #[cfg(feature = "test-gpu-counters")]
    assert_eq!(
        gpu.device.get_internal_counters().hal.textures.read(),
        base_textures,
        "give_back(true) frees the retained damage HAL texture"
    );

    // Wake without rebuilding rt: first armed frame catches up whole and matches before_hide,
    // and the following armed frame resumes partial redraws cleanly.
    let (after_wake, d3) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), true);
    assert_eq!(d3, Ok(KeptDraw::Whole), "first armed frame after unseen give_back redraws whole");
    assert_eq!(after_wake, before_hide, "wake catch-up matches pre-hide pixels");
    assert!(renderer.has_retained_damage());

    rt.update(|p, tx| {
        *p = 1;
        tx.instant();
    });
    rt.frame(0.0);
    let (partial_after_wake, d4) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(&[[10, 10, 52, 36]]), true);
    assert_eq!(d4, Ok(KeptDraw::Partial), "partial redraw resumes cleanly after wake catch-up");

    let mut fresh_rt = Runtime::new(1u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    fresh_rt.frame(0.0);
    let mut fresh_renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (fresh, _) = render_target_with_usage(&gpu, &mut fresh_renderer, &mut fresh_rt, size, OFFSCREEN_FORMAT, None, true);
    assert_eq!(partial_after_wake, fresh, "partial redraw after wake matches fresh render");
}

/// A frame that panicked while it held the damage state poisons its lock; the frames after it still
/// arm, redraw the kept frame and report how, as a fresh renderer's do.
#[test]
fn a_poisoned_damage_lock_still_arms_draws_and_reports() {
    let Some(gpu) = Gpu::test_headless() else { return };
    fn view(_: &u8, _: &mut Cx<u8>) -> El {
        el().w_full().h_full().fill(Color { r: 0.12, g: 0.12, b: 0.14, a: 1.0 })
            .child(el().absolute(12.0, 12.0).size(48.0, 32.0).fill(Color { r: 0.2, g: 0.6, b: 0.9, a: 1.0 }))
    }
    let size = (120u32, 64u32);
    let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _held = renderer.damage.lock();
        panic!("a frame panicked holding the damage state");
    }));
    assert!(poisoned.is_err() && renderer.damage.is_poisoned());
    assert!(!renderer.armed(), "nothing is armed");
    assert!(!renderer.damage.is_poisoned(), "and the lock is whole again");
    assert_eq!(renderer.damage_drawn(), Err("not armed"));
    let rects: &[[u32; 4]] = &[[10, 10, 52, 36]];
    let (_, first) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(rects), true);
    assert_eq!(first, Ok(KeptDraw::Whole));
    let (partial, second) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, Some(rects), true);
    assert_eq!(second, Ok(KeptDraw::Partial));
    assert!(renderer.has_retained_damage());
    let mut fresh = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (whole, _) = render_target_with_usage(&gpu, &mut fresh, &mut rt, size, OFFSCREEN_FORMAT, None, true);
    assert_eq!(partial, whole, "the partial redraw matches a fresh whole frame");
}

/// Loop-only frames (`Runtime::loop_step` + `Damage::can_patch_loop` + `Renderer::arm_loop`)
/// update only the loop rect in the retained texture and copy or blit the full kept image into
/// fresh swapchain drawables without leaving stale pixels, on both `COPY_DST` and blit-fallback
/// surfaces, and fall back to full damage after a swapchain reset.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn arm_loop_partial_redraw_presents_full_drawable_across_copy_and_blit_paths() {
    use crate::window::damage::{Damage, GlyphAtlas, Plan};
    use crate::Cycle;

    let Some(gpu) = Gpu::test_headless() else { return };
    const STOPS: &[(f32, f32)] = &[(0.0, 0.2), (0.5, 1.0), (1.0, 0.2)];
    fn view(_: &u8, _: &mut Cx<u8>) -> El {
        el().w_full()
            .h_full()
            .fill(Color { r: 0.08, g: 0.1, b: 0.14, a: 1.0 })
            .child(
                el().absolute(10.0, 10.0)
                    .size(40.0, 20.0)
                    .fill(Color { r: 0.2, g: 0.5, b: 0.8, a: 1.0 }),
            )
            .child(
                el().key("spin")
                    .absolute(70.0, 14.0)
                    .size(20.0, 20.0)
                    .fill(Color { r: 0.95, g: 0.85, b: 0.2, a: 1.0 })
                    .a11y_hidden()
                    .cycle(Cycle { period: 1.0, phase: 0.0, stops: STOPS, still: 0.5, fps: Cycle::DISPLAY_RATE }),
            )
    }

    let size = (128u32, 64u32);
    for copy_dst in [true, false] {
        let start = crate::time::now();
        let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
        rt.wall_start = Some(start);
        rt.frame(0.0);

        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut damage = Damage::default();
        let swap = 1u64;

        let draw_once = |renderer: &mut Renderer, damage: &mut Damage, rt: &mut Runtime<u8>, looped: Option<&Vec<u32>>, swap: u64| -> (Vec<u8>, Drawn, bool) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | if copy_dst { wgpu::TextureUsages::COPY_DST } else { wgpu::TextureUsages::empty() };
            // Fresh texture each frame models an uninitialized swapchain backbuffer (Metal/Vulkan).
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("arm-loop-drawable"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: OFFSCREEN_FORMAT,
                usage,
                view_formats: &[],
            });
            let tex_view = texture.create_view(&Default::default());
            let readback = elaris_ui_staging::Readback::new(&gpu.device, "arm-loop-readback", size.0, size.1, 4);
            let clear = rt.clear_color();
            renderer.set_fade_stops(rt.fade_stops());
            renderer.next_instances(rt.core().paint_count(), looped.cloned());
            let atlas = GlyphAtlas::of(&rt.text.atlas);
            let mut used_arm_loop = false;
            if let Some(p) = looped
                && damage.can_patch_loop(&rt.instances, p, size, clear, swap, atlas).is_ok()
                && renderer.arm_loop(&gpu.device, &gpu.queue, rt.core().paint_count(), &rt.instances, p, clear, size, OFFSCREEN_FORMAT, copy_dst).is_ok()
            {
                damage.patched(&rt.instances, p);
                used_arm_loop = true;
            } else if let Plan::Part { draw, .. } = damage.plan(&rt.instances, size, clear, swap, atlas, true) {
                renderer.arm_damage(&gpu.device, &gpu.queue, &draw, clear, size, OFFSCREEN_FORMAT, copy_dst);
            }
            renderer.prepare_ui(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            if !(renderer.armed() && renderer.draw_armed(&mut encoder, &tex_view)) {
                renderer.draw_timed(&mut encoder, &tex_view, clear, None);
            }
            let drawn = renderer.damage_drawn();
            readback.copy_from(&mut encoder, &texture);
            renderer.submit(&gpu.queue, encoder);
            (readback.read(&gpu.device), drawn, used_arm_loop)
        };

        // Frame 1: ordinary frame seeds held_instances and Damage::last.
        let (_, d1, used1) = draw_once(&mut renderer, &mut damage, &mut rt, None, swap);
        assert!(!used1);
        assert!(d1.is_err(), "first ordinary frame draws whole");

        // Frame 2: loop-only step catches up the retained texture (KeptDraw::Whole).
        rt.wall_start = Some(start - std::time::Duration::from_millis(250));
        let p2 = rt.core_mut().loop_step(1.0 / 60.0).expect("frame 2 loop_step");
        let (_, d2, used2) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p2), swap);
        assert!(used2, "frame 2 uses arm_loop (copy_dst={copy_dst})");
        assert_eq!(d2, Ok(KeptDraw::Whole), "first kept loop frame catches up whole");

        // Frame 3: steady loop-only step draws only the spinner rect into kept and copies/blits
        // the full image into a fresh drawable (KeptDraw::Partial).
        rt.wall_start = Some(start - std::time::Duration::from_millis(500));
        let p3 = rt.core_mut().loop_step(1.0 / 60.0).expect("frame 3 loop_step");
        let (px3, d3, used3) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p3), swap);
        assert!(used3, "frame 3 uses arm_loop (copy_dst={copy_dst})");
        assert_eq!(d3, Ok(KeptDraw::Partial), "steady loop frame takes KeptDraw::Partial");

        // Pixel-for-pixel match against a fresh whole render of the exact same instances.
        let mut fresh = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let (whole3, _) = render_target_with_usage(&gpu, &mut fresh, &mut rt, size, OFFSCREEN_FORMAT, None, copy_dst);
        assert_eq!(px3, whole3, "arm_loop partial frame must match fresh whole frame (copy_dst={copy_dst})");

        // New swapchain generation forces can_patch_loop to decline and fall back to whole draw.
        damage.reset();
        rt.wall_start = Some(start - std::time::Duration::from_millis(750));
        let p4 = rt.core_mut().loop_step(1.0 / 60.0).expect("frame 4 loop_step");
        let (px4, d4, used4) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p4), swap + 1);
        assert!(!used4, "new swapchain must decline arm_loop");
        assert!(d4.is_err(), "new swapchain falls back to whole draw");
        let mut fresh4 = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let (whole4, _) = render_target_with_usage(&gpu, &mut fresh4, &mut rt, size, OFFSCREEN_FORMAT, None, copy_dst);
        assert_eq!(px4, whole4, "fallback whole frame after swapchain reset must match fresh render");
    }
}

#[test]
fn arm_cycle_shares_arc_runs_and_clear_retained_resets_state() {
    let Some(gpu) = Gpu::test_headless_or_noop() else { return };
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let insts = [
        Instance {
            rect: [4.0, 4.0, 16.0, 16.0],
            radii: [0.0; 4],
            fill: [1.0, 0.0, 0.0, 1.0],
            border: [0.0; 4],
            params: [0.0, KIND_RECT, 0.0, 1.0],
            uv: [0.0; 4],
            clip: NO_CLIP,
            fade: [0; 4],
        },
        Instance {
            rect: [40.0, 20.0, 12.0, 12.0],
            radii: [0.0; 4],
            fill: [0.0, 1.0, 0.0, 1.0],
            border: [0.0; 4],
            params: [0.0, KIND_RECT, 0.0, 1.0],
            uv: [0.0; 4],
            clip: NO_CLIP,
            fade: [0; 4],
        },
    ];
    let clear = [0.1, 0.1, 0.1, 1.0];
    let size = (80, 48);
    renderer.arm_cycle(&gpu.device, &gpu.queue, 7, &insts, &[0], clear, size, OFFSCREEN_FORMAT, false).expect("first arm_cycle");
    let first_runs = lock(&renderer.damage).runs.clone().expect("runs populated");
    assert!(lock(&renderer.damage).blit.is_some(), "non-copy_dst prepares blit pipeline");

    renderer.arm_cycle(&gpu.device, &gpu.queue, 7, &insts, &[0], clear, size, OFFSCREEN_FORMAT, false).expect("cached arm_cycle");
    let second_runs = lock(&renderer.damage).runs.clone().expect("runs populated on cache hit");
    assert!(std::sync::Arc::ptr_eq(&first_runs, &second_runs), "cached arm_cycle shares Arc<Vec<Vec<Range<u32>>>> without deep cloning");

    #[cfg(not(target_arch = "wasm32"))]
    {
        renderer.release_damage_retained();
        let d = lock(&renderer.damage);
        assert!(d.retained.is_none() && d.armed.is_empty() && d.runs.is_none() && d.drawn.is_none());
        assert!(d.blit.is_some(), "release_damage_retained preserves blit pipeline");
    }

    renderer.arm_cycle(&gpu.device, &gpu.queue, 8, &insts, &[1], clear, size, OFFSCREEN_FORMAT, false).expect("new paint arm_cycle");
    let third_runs = lock(&renderer.damage).runs.clone().expect("runs populated on new paint");
    assert!(!std::sync::Arc::ptr_eq(&first_runs, &third_runs), "new paint key computes fresh Cull");

    renderer.invalidate_damage();
    let d = lock(&renderer.damage);
    assert!(d.retained.is_none() && d.blit.is_none() && d.armed.is_empty() && d.runs.is_none() && d.drawn.is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn changed_group_partial_redraw_updates_shadow_overflowing_child_nested_and_lifecycle() {
    use crate::window::damage::{Damage, GlyphAtlas, Plan};

    let Some(gpu) = Gpu::test_headless() else { return };
    #[derive(Clone, Copy)]
    struct Case {
        label: &'static str,
        opacity: f32,
        overflow_child: bool,
        nested_opacity: Option<f32>,
    }
    const CASES: &[Case] = &[
        Case { label: "initial", opacity: 0.5, overflow_child: false, nested_opacity: None },
        Case { label: "opacity 0.5 -> 0.6 with shadow", opacity: 0.6, overflow_child: false, nested_opacity: None },
        Case { label: "group disappears (0.6 -> 1.0)", opacity: 1.0, overflow_child: false, nested_opacity: None },
        Case { label: "group appears (1.0 -> 0.5)", opacity: 0.5, overflow_child: false, nested_opacity: None },
        Case { label: "add overflowing child", opacity: 0.5, overflow_child: true, nested_opacity: None },
        Case { label: "opacity 0.5 -> 0.6 with overflowing child", opacity: 0.6, overflow_child: true, nested_opacity: None },
        Case { label: "add nested opacity group", opacity: 0.6, overflow_child: true, nested_opacity: Some(0.5) },
        Case { label: "outer opacity 0.6 -> 0.4 over nested group", opacity: 0.4, overflow_child: true, nested_opacity: Some(0.5) },
        Case { label: "nested opacity 0.5 -> 0.8 inside unchanged outer", opacity: 0.4, overflow_child: true, nested_opacity: Some(0.8) },
        Case { label: "outer group disappears over nested group", opacity: 1.0, overflow_child: true, nested_opacity: Some(0.8) },
    ];
    fn view(idx: &u8, _: &mut Cx<u8>) -> El {
        let s = CASES[*idx as usize];
        let grey = |v: f32| Color { r: v, g: v, b: v, a: 1.0 };
        let mut inner = el()
            .size(80.0, 30.0)
            .radius(8.0)
            .fill(grey(0.9))
            .shadow(0.0, 24.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.8 })
            .opacity(s.opacity)
            .child(el().size(20.0, 20.0).fill(Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }))
            .child(el().size(20.0, 20.0).fill(Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 }));
        if s.overflow_child {
            inner = inner.child(
                el().absolute(110.0, 10.0)
                    .size(24.0, 24.0)
                    .fill(Color { r: 0.0, g: 0.85, b: 0.25, a: 1.0 }),
            );
        }
        if let Some(nested) = s.nested_opacity {
            inner = inner.child(
                el().absolute(95.0, 45.0)
                    .size(28.0, 20.0)
                    .fill(Color { r: 0.95, g: 0.6, b: 0.1, a: 1.0 })
                    .shadow(0.0, 10.0, Color { r: 0.1, g: 0.0, b: 0.2, a: 0.7 })
                    .opacity(nested)
                    .child(el().size(10.0, 10.0).fill(Color { r: 1.0, g: 1.0, b: 0.0, a: 1.0 }))
                    .child(el().size(10.0, 10.0).fill(Color { r: 0.0, g: 1.0, b: 1.0, a: 1.0 })),
            );
        }
        el().w_full().h_full().fill(grey(0.5)).padding(40.0).child(inner)
    }

    let size = (240u32, 160u32);
    let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut damage = Damage::default();
    let mut draw_step = |rt: &mut Runtime<u8>| {
        rt.frame(0.0);
        let plan = damage.plan(&rt.instances, size, rt.clear_color(), 1, GlyphAtlas::of(&rt.text.atlas), true);
        let rects = match &plan {
            Plan::Part { draw, .. } => Some(&draw[..]),
            Plan::All(_) => None,
        };
        render_target_with_usage(&gpu, &mut renderer, rt, size, OFFSCREEN_FORMAT, rects, true)
    };

    assert!(draw_step(&mut rt).1.is_err(), "first frame draws whole");
    assert_eq!(draw_step(&mut rt).1, Ok(KeptDraw::Whole), "kept frame catches up");

    for next in 1..CASES.len() as u8 {
        let label = CASES[next as usize].label;
        rt.update(|s, tx| {
            *s = next;
            tx.instant();
        });
        let (kept, drawn) = draw_step(&mut rt);
        assert_eq!(drawn, Ok(KeptDraw::Partial), "{label}: expected partial redraw");

        let mut fresh = Runtime::new(next, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
        fresh.frame(0.0);
        let (whole, _) = render_target_with_usage(
            &gpu,
            &mut Renderer::new(&gpu.device, OFFSCREEN_FORMAT),
            &mut fresh,
            size,
            OFFSCREEN_FORMAT,
            None,
            true,
        );
        let stale = kept.as_chunks::<4>().0.iter().zip(whole.as_chunks::<4>().0).filter(|(a, b)| a != b).count();
        assert_eq!(stale, 0, "{label}: partial redraw left {stale} stale pixels");
    }
}

/// Transparent overlay loop-only frames (`clear == [0.0; 4]`) with a `LoopSpec::rotation` icon
/// clear only the icon's rect with the non-blending transparent clear pipeline and redraw the new
/// angle with zero ghosting of prior rotation angles, across both `COPY_DST` and blit-fallback
/// swapchain paths.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn arm_loop_transparent_overlay_rotating_icon_matches_fresh_across_copy_and_blit_paths() {
    use crate::window::damage::{Damage, GlyphAtlas};
    use crate::LoopSpec;

    const SPINNER_ICON: crate::Icon = crate::Icon {
        name: "overlay-spinner",
        view: 16.0,
        body: r#"<path d="M8 2 A6 6 0 1 1 2 8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
    };

    let Some(gpu) = Gpu::test_headless() else { return };
    fn view(_: &u8, _: &mut Cx<u8>) -> El {
        el().w_full()
            .h_full()
            .child(
                el().absolute(8.0, 8.0)
                    .size(44.0, 44.0)
                    .radius(10.0)
                    .fill(Color { r: 0.12, g: 0.16, b: 0.22, a: 0.85 }),
            )
            .child(
                crate::icon(&SPINNER_ICON, 24.0)
                    .key("spin")
                    .absolute(72.0, 16.0)
                    .color(Color::WHITE)
                    .looping(LoopSpec::rotation(1.0)),
            )
    }

    let size = (128u32, 64u32);
    for copy_dst in [true, false] {
        let start = crate::time::now();
        let mut rt = Runtime::new(0u8, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
        rt.core_mut().transparent = true;
        rt.set_system_reduced_motion(false);
        rt.wall_start = Some(start);
        assert!(rt.frame(0.0), "rotating icon animates");
        assert_eq!(rt.clear_color(), [0.0; 4]);

        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let mut damage = Damage::default();
        let swap = 1u64;

        let draw_once = |renderer: &mut Renderer, damage: &mut Damage, rt: &mut Runtime<u8>, looped: Option<&Vec<u32>>, swap: u64| -> (Vec<u8>, Drawn, bool) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | if copy_dst { wgpu::TextureUsages::COPY_DST } else { wgpu::TextureUsages::empty() };
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("overlay-arm-loop-drawable"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: OFFSCREEN_FORMAT,
                usage,
                view_formats: &[],
            });
            let tex_view = texture.create_view(&Default::default());
            let readback = elaris_ui_staging::Readback::new(&gpu.device, "overlay-arm-loop-readback", size.0, size.1, 4);
            let clear = [0.0; 4];
            renderer.set_fade_stops(rt.fade_stops());
            renderer.next_instances(rt.core().paint_count(), looped.cloned());
            let atlas = GlyphAtlas::of(&rt.text.atlas);
            let mut used_arm_loop = false;
            if let Some(p) = looped
                && damage.can_patch_loop(&rt.instances, p, size, clear, swap, atlas).is_ok()
                && renderer.arm_loop(&gpu.device, &gpu.queue, rt.core().paint_count(), &rt.instances, p, clear, size, OFFSCREEN_FORMAT, copy_dst).is_ok()
            {
                damage.patched(&rt.instances, p);
                used_arm_loop = true;
            } else {
                let _ = damage.plan(&rt.instances, size, clear, swap, atlas, true);
            }
            renderer.prepare_ui(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, size);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            renderer.draw(&mut encoder, &tex_view, clear);
            let drawn = renderer.damage_drawn();
            readback.copy_from(&mut encoder, &texture);
            renderer.submit(&gpu.queue, encoder);
            (readback.read(&gpu.device), drawn, used_arm_loop)
        };

        // Frame 1: ordinary frame seeds held_instances and Damage baseline with clear == [0; 4].
        let (_, d1, used1) = draw_once(&mut renderer, &mut damage, &mut rt, None, swap);
        assert!(!used1);
        assert!(d1.is_err(), "first ordinary overlay frame draws whole");

        // Frame 2: loop-only step catches up the retained transparent texture whole.
        let p2 = rt.core_mut().loop_step(0.15).expect("frame 2 loop_step");
        let (px2, d2, used2) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p2), swap);
        assert!(used2, "frame 2 uses arm_loop on transparent overlay (copy_dst={copy_dst})");
        assert_eq!(d2, Ok(KeptDraw::Whole));

        // Frame 3 & 4: steady loop-only steps rotate further; non-blending transparent clear must
        // erase the previous angle's pixels inside the icon rect with zero ghosting.
        let p3 = rt.core_mut().loop_step(0.15).expect("frame 3 loop_step");
        let (px3, d3, used3) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p3), swap);
        assert!(used3, "frame 3 uses arm_loop (copy_dst={copy_dst})");
        assert_eq!(d3, Ok(KeptDraw::Partial), "steady transparent overlay loop frame takes KeptDraw::Partial");
        assert_ne!(px3, px2, "rotating icon pixels must advance between frames");

        let mut fresh3 = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        rt.text.atlas.resend_rows();
        let (whole3, _) = render_target_with_usage(&gpu, &mut fresh3, &mut rt, size, OFFSCREEN_FORMAT, None, copy_dst);
        assert_eq!(px3, whole3, "transparent overlay arm_loop partial frame must match fresh whole render byte-for-byte (copy_dst={copy_dst})");

        // New swapchain generation forces fallback to whole draw.
        damage.reset();
        let p4 = rt.core_mut().loop_step(0.15).expect("frame 4 loop_step");
        let (px4, d4, used4) = draw_once(&mut renderer, &mut damage, &mut rt, Some(&p4), swap + 1);
        assert!(!used4, "new swapchain must decline arm_loop");
        assert!(d4.is_err(), "new swapchain falls back to whole draw");
        let mut fresh4 = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        rt.text.atlas.resend_rows();
        let (whole4, _) = render_target_with_usage(&gpu, &mut fresh4, &mut rt, size, OFFSCREEN_FORMAT, None, copy_dst);
        assert_eq!(px4, whole4, "transparent overlay whole fallback after swapchain reset matches fresh render");
    }
}

fn pop_last_two_area(mut rects: Vec<[i32; 4]>, max: usize) -> u128 {
    while rects.len() > max {
        let (Some(a), Some(b)) = (rects.pop(), rects.pop()) else { break };
        rects.push(rect_union(a, b));
    }
    rects.iter().map(|r| u128::from(rect_area(r))).sum()
}

fn assert_all_covered(inputs: &[[i32; 4]], outputs: &[[i32; 4]], size: (u32, u32)) {
    let w = size.0.min(i32::MAX as u32) as i32;
    let h = size.1.min(i32::MAX as u32) as i32;
    assert!(outputs.len() <= MAX_RECTS, "expected <= {MAX_RECTS} rects, got {}", outputs.len());
    for &o in outputs {
        assert!(!rect_empty(&o), "output rect must be non-empty: {o:?}");
        assert!(o[0] >= 0 && o[1] >= 0 && o[2] <= w && o[3] <= h, "output rect out of bounds {size:?}: {o:?}");
    }
    for &b in inputs {
        if rect_empty(&b) || w == 0 || h == 0 {
            continue;
        }
        let padded = [
            b[0].saturating_sub(2).max(0),
            b[1].saturating_sub(2).max(0),
            b[2].saturating_add(2).min(w),
            b[3].saturating_add(2).min(h),
        ];
        if rect_empty(&padded) {
            continue;
        }
        assert!(
            outputs.iter().any(|o| rect_contains(o, &padded)),
            "padded input rect {padded:?} (from {b:?}) not covered by outputs {outputs:?}",
        );
    }
}

#[test]
fn gather_bounds_keeps_up_to_max_rects_disjoint_indicators_separate() {
    assert_eq!(MAX_RECTS, 8);
    let size = (3840, 2160);
    let indicators = [
        [20, 20, 40, 40],       // sidebar spinner
        [600, 20, 620, 40],     // tab spinner
        [1800, 20, 1840, 40],   // titlebar status
        [3760, 20, 3820, 40],   // clock
        [400, 1000, 404, 1020], // caret
        [1900, 900, 2100, 940], // streaming pane line
        [20, 2100, 120, 2140],  // statusbar left
        [3700, 2100, 3820, 2140], // statusbar right
    ];
    for count in 1..=MAX_RECTS {
        let slice = &indicators[..count];
        let out = gather_bounds(slice.iter().copied(), size);
        assert_eq!(out.len(), count, "expected {count} disjoint rects without merging: {out:?}");
        assert_all_covered(slice, &out, size);
    }
}

#[test]
fn gather_bounds_min_waste_merges_adjacent_pairs_over_opposite_corners() {
    let size = (3840, 2160);
    // 10 disjoint 20x20 rects: two nearby horizontal pairs (16 px padded gap > 8 px near threshold),
    // four mid-screen indicators, and opposite 4K corners placed LAST to trigger worst-case pop-last-two.
    let inputs = [
        [100, 100, 120, 120],
        [140, 100, 160, 120],
        [100, 500, 120, 520],
        [140, 500, 160, 520],
        [900, 300, 920, 320],
        [1900, 700, 1920, 720],
        [2800, 1200, 2820, 1220],
        [1200, 1800, 1220, 1820],
        [10, 10, 30, 30],
        [3800, 2120, 3820, 2140],
    ];
    let padded: Vec<[i32; 4]> = inputs.iter().map(|b| [b[0] - 2, b[1] - 2, b[2] + 2, b[3] + 2]).collect();
    let naive_area = pop_last_two_area(padded, MAX_RECTS);

    let out = gather_bounds(inputs.iter().copied(), size);
    assert_eq!(out.len(), MAX_RECTS);
    assert_all_covered(&inputs, &out, size);

    // Both adjacent pairs merged tightly; opposite 4K corners stayed untouched.
    assert!(out.contains(&[98, 98, 162, 122]), "first adjacent pair must merge: {out:?}");
    assert!(out.contains(&[98, 498, 162, 522]), "second adjacent pair must merge: {out:?}");
    assert!(out.contains(&[8, 8, 32, 32]), "top-left corner must stay separate: {out:?}");
    assert!(out.contains(&[3798, 2118, 3822, 2142]), "bottom-right corner must stay separate: {out:?}");

    let merged_area: u128 = out.iter().map(|r| u128::from(rect_area(r))).sum();
    assert_eq!(merged_area, 6 * (24 * 24) + 2 * (64 * 24));
    assert!(
        merged_area * 1000 < naive_area,
        "min-waste area ({merged_area}) must be orders of magnitude smaller than pop-last-two ({naive_area})",
    );

    // Same merge result regardless of whether opposite corners appear first instead of last.
    let mut reversed = inputs;
    reversed.reverse();
    let out_rev = gather_bounds(reversed.iter().copied(), size);
    let rev_area: u128 = out_rev.iter().map(|r| u128::from(rect_area(r))).sum();
    assert_eq!(rev_area, merged_area);
    assert_all_covered(&reversed, &out_rev, size);
}

#[test]
fn gather_bounds_deterministic_fuzz_always_covers_every_pixel_and_beats_or_ties_pop_last_two() {
    let size = (2560, 1440);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        seed >> 33
    };
    let mut strictly_better = 0usize;
    for case in 0..40usize {
        let count = (case % 30) + 1;
        let mut inputs = Vec::with_capacity(count);
        for _ in 0..count {
            let x = (next() % (size.0 as u64 - 40)) as i32;
            let y = (next() % (size.1 as u64 - 40)) as i32;
            let w = (next() % 36 + 4) as i32;
            let h = (next() % 36 + 4) as i32;
            inputs.push([x, y, x + w, y + h]);
        }
        let mut pre = Vec::new();
        for &b in &inputs {
            let padded = [(b[0] - 2).max(0), (b[1] - 2).max(0), (b[2] + 2).min(size.0 as i32), (b[3] + 2).min(size.1 as i32)];
            push_near_rect(&mut pre, padded);
        }
        let out = gather_bounds(inputs.iter().copied(), size);
        assert_all_covered(&inputs, &out, size);
        if pre.len() > MAX_RECTS {
            let got: u128 = out.iter().map(|r| u128::from(rect_area(r))).sum();
            let naive = pop_last_two_area(pre, MAX_RECTS);
            if got < naive {
                strictly_better += 1;
            }
        }
    }
    assert!(strictly_better >= 15, "min-waste should beat pop-last-two on most overflow cases, got {strictly_better}");
}

#[test]
fn gather_bounds_and_merge_min_waste_handle_degenerate_overlapping_duplicate_and_contained_rects() {
    // Empty sizes and empty iterators produce no rects.
    assert!(gather_bounds(std::iter::empty(), (800, 600)).is_empty());
    assert!(gather_bounds([[10, 10, 20, 20]].into_iter(), (0, 600)).is_empty());
    assert!(gather_bounds([[10, 10, 20, 20]].into_iter(), (800, 0)).is_empty());

    // Zero-area, inverted, and fully off-screen rects are skipped; edge bleed inside 2 px pad is kept.
    let mixed = [
        [10, 10, 10, 20],     // zero width
        [10, 20, 30, 20],     // zero height
        [30, 10, 10, 20],     // inverted x
        [10, 30, 20, 10],     // inverted y
        [-100, -100, -50, -50], // fully left/above
        [120, 10, 150, 30],   // fully right of 100x100 viewport
        [10, 120, 30, 150],   // fully below 100x100 viewport
        [-5, 10, -1, 20],     // 1 px left of viewport -> +2 pad enters [0, 8, 1, 22]
        [40, 40, 60, 60],     // duplicate #1
        [40, 40, 60, 60],     // duplicate #2
        [45, 45, 55, 55],     // strictly contained
        [52, 42, 70, 58],     // overlapping
    ];
    let out = gather_bounds(mixed.iter().copied(), (100, 100));
    assert_eq!(out.len(), 2, "expected edge bleed + coalesced overlapping cluster: {out:?}");
    assert!(out.contains(&[0, 8, 1, 22]));
    assert!(out.contains(&[38, 38, 72, 62]));
    assert_all_covered(&mixed, &out, (100, 100));

    // Direct merge_min_waste: negative waste prefers duplicate/overlapping/contained pairs over disjoint ones,
    // and absorbs a 3rd identical rect at zero extra area so disjoint rects stay untouched.
    let mut rects = vec![
        [0, 0, 20, 20],
        [0, 0, 20, 20], // duplicate #1 (waste = -400)
        [0, 0, 20, 20], // duplicate #2 (absorbed for free by retain)
        [100, 0, 120, 20],
        [200, 0, 220, 20],
        [10, 10, 10, 10], // empty (dropped)
    ];
    merge_min_waste(&mut rects, 3);
    assert_eq!(rects.len(), 3);
    assert!(rects.contains(&[0, 0, 20, 20]));
    assert!(rects.contains(&[100, 0, 120, 20]));
    assert!(rects.contains(&[200, 0, 220, 20]));

    // Tie-breaking: equal zero waste prefers the smaller union box.
    let mut ties = vec![
        [0, 0, 100, 20],
        [100, 0, 200, 20], // touching, waste = 0, union area = 4000
        [0, 100, 10, 110],
        [10, 100, 20, 110], // touching, waste = 0, union area = 200 (wins tie)
    ];
    merge_min_waste(&mut ties, 3);
    assert_eq!(ties.len(), 3);
    assert!(ties.contains(&[0, 100, 20, 110]), "smaller zero-waste pair should merge first: {ties:?}");

    // max == 1 collapses to exact bounding box; max == 0 clears.
    let mut one = vec![[10, 20, 30, 40], [100, 5, 120, 80], [50, 50, 60, 60]];
    merge_min_waste(&mut one, 1);
    assert_eq!(one, vec![[10, 5, 120, 80]]);
    merge_min_waste(&mut one, 0);
    assert!(one.is_empty());
}

#[test]
fn gather_bounds_and_merge_min_waste_avoid_u32_and_i32_area_overflow() {
    // 100_000 x 100_000 union = 10_000_000_000 > u32::MAX (4_294_967_295).
    // With u32/i32 multiplication, the opposite-corner union wraps and could falsely beat nearby pairs.
    let big = (100_000u32, 100_000u32);
    let mut inputs = vec![
        [1_000, 1_000, 1_020, 1_020],
        [1_060, 1_000, 1_080, 1_020], // nearby pair: padded gap 36 px, waste = 36 * 24 = 864
        [20_000, 20_000, 20_020, 20_020],
        [40_000, 20_000, 40_020, 20_020],
        [60_000, 20_000, 60_020, 20_020],
        [20_000, 60_000, 20_020, 60_020],
        [40_000, 60_000, 40_020, 60_020],
        [0, 0, 20, 20],
        [99_980, 99_980, 100_000, 100_000],
    ];
    let out = gather_bounds(inputs.iter().copied(), big);
    assert_eq!(out.len(), MAX_RECTS);
    assert!(out.contains(&[998, 998, 1_082, 1_022]), "nearby pair must win on >u32::MAX canvas: {out:?}");
    assert!(out.contains(&[0, 0, 22, 22]));
    assert!(out.contains(&[99_978, 99_978, 100_000, 100_000]));
    assert_all_covered(&inputs, &out, big);

    // Full-range signed i32 rects: area = (u32::MAX)^2 fits in u64, and area(a) + area(b) > u64::MAX
    // is handled cleanly in i128 without panic or saturation bugs.
    let full = [i32::MIN, i32::MIN, i32::MAX, i32::MAX];
    assert_eq!(rect_area(&full), u64::from(u32::MAX) * u64::from(u32::MAX));
    let mut extreme = vec![full, full, [0, 0, 10, 10]];
    merge_min_waste(&mut extreme, 1);
    assert_eq!(extreme, vec![full]);

    // Coordinates near i32::MAX and u32::MAX size never wrap/panic on +2 pad or +8 proximity check.
    inputs.clear();
    inputs.push([i32::MAX - 20, 0, i32::MAX - 10, 10]);
    inputs.push([i32::MAX - 5, 0, i32::MAX, 10]);
    inputs.push([i32::MIN, i32::MIN, i32::MIN + 10, i32::MIN + 10]); // far off-screen
    let clamped = gather_bounds(inputs.iter().copied(), (u32::MAX, u32::MAX));
    assert_eq!(clamped, vec![[i32::MAX - 22, 0, i32::MAX, 12]]);
    assert_all_covered(&inputs, &clamped, (u32::MAX, u32::MAX));
}

#[test]
fn gather_bounds_and_merge_min_waste_prebin_1000_disjoint_rects_with_full_coverage() {
    // 40 x 25 = 1,000 disjoint 10x10 rects spaced 100 px apart (> 8 px near threshold after +2 pad).
    let size = (4000u32, 2500u32);
    let mut grid = Vec::with_capacity(1000);
    for row in 0..25i32 {
        for col in 0..40i32 {
            let x = col * 100 + 10;
            let y = row * 100 + 10;
            grid.push([x, y, x + 10, y + 10]);
        }
    }
    let out = gather_bounds(grid.iter().copied(), size);
    assert!(!out.is_empty() && out.len() <= MAX_RECTS, "expected 1..={MAX_RECTS} rects, got {}", out.len());
    assert_all_covered(&grid, &out, size);

    // Direct merge_min_waste with negative & full-range [i32::MIN, i32::MAX] coords (> 64 rects),
    // including a huge rect spanning all cells: zero overflow and 100% coverage.
    let mut extreme = Vec::with_capacity(81);
    for i in 0..80i64 {
        let x = (i64::from(i32::MIN) + i * 50_000_000) as i32;
        let y = (-1_000_000 + i * 25_000) as i32;
        extreme.push([x, y, x + 100, y + 100]);
    }
    extreme.push([i32::MIN, i32::MIN, i32::MAX, i32::MAX]);
    let extreme_inputs = extreme.clone();
    merge_min_waste(&mut extreme, MAX_RECTS);
    assert!(extreme.len() <= MAX_RECTS);
    for r in &extreme_inputs {
        assert!(extreme.iter().any(|o| rect_contains(o, r)), "missed extreme rect {r:?}");
    }

    // Collinear vertical column (1-px wide shared x span) + max >= 64 preservation check.
    let mut col_rects: Vec<[i32; 4]> = (0..80i32).map(|i| [42, i * 30, 43, i * 30 + 10]).collect();
    let col_inputs = col_rects.clone();
    merge_min_waste(&mut col_rects, 80);
    assert_eq!(col_rects.len(), 80, "must not pre-bin when len <= max");
    merge_min_waste(&mut col_rects, 64);
    assert!(col_rects.len() <= 64);
    for r in &col_inputs {
        assert!(col_rects.iter().any(|o| rect_contains(o, r)), "missed collinear rect {r:?}");
    }
    merge_min_waste(&mut col_rects, MAX_RECTS);
    assert!(col_rects.len() <= MAX_RECTS);
    for r in &col_inputs {
        assert!(col_rects.iter().any(|o| rect_contains(o, r)), "missed collinear rect after cap {r:?}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn partial_redraws_follow_a_row_in_and_out_of_its_layer() {
    use crate::window::damage::{Damage, GlyphAtlas, Plan};

    static MARK: crate::Icon = crate::Icon {
        name: "test-damaged-row",
        view: 16.0,
        body: r#"<path d="M3 8h10M8 3l5 5-5 5" stroke="currentColor" stroke-width="1.5" fill="none"/>"#,
    };
    /// A list of faded rows, of which one with a fill takes a layer.
    #[derive(Clone, Copy)]
    struct List {
        filled: Option<usize>,
        opacity: f32,
        shift: f32,
        swapped: bool,
    }
    fn view(list: &List, _: &mut Cx<List>) -> El {
        let List { filled, opacity, shift, swapped } = *list;
        let grey = Color { r: 0.15, g: 0.15, b: 0.15, a: 1.0 };
        el().size(200.0, 120.0).fill(grey).children((0..3usize).map(|at| {
            let k = if swapped { 2 - at } else { at };
            let label = text(["AVATAR, Tyrol", "Weekly planning", "raffle (3)"][k]).font(crate::TextStyle::new(13.0, 530.0).lh(20.0));
            let row = el()
                .key(format!("row-{k}"))
                .absolute(4.0, 6.0 + 30.0 * at as f32 + shift)
                .size(170.0, 26.0)
                .opacity(opacity)
                .opacity_motion(crate::Anim::INSTANT)
                .child(crate::icon(&MARK, 16.0).color(Color::WHITE).absolute(6.0, 5.0))
                .child(label.color(Color::WHITE).absolute(30.0, 3.0));
            if filled == Some(k) { row.fill(Color::WHITE.alpha(0.12)).radius(6.0) } else { row }
        }))
    }
    let list = |filled: Option<usize>, opacity: f32, shift: f32, swapped: bool| List { filled, opacity, shift, swapped };
    let steps = [
        list(None, 0.5, 0.0, false),
        list(None, 0.5, 0.0, false),
        list(None, 0.5, 0.0, false),
        list(Some(0), 0.5, 0.0, false),
        list(Some(1), 0.5, 0.0, false),
        list(None, 0.5, 0.0, false),
        list(None, 0.8, 0.0, false),
        list(Some(2), 0.8, 0.0, false),
        list(Some(2), 1.0, 0.0, false),
        list(Some(2), 0.5, 0.0, false),
        list(None, 0.5, 3.0, false),
        list(Some(1), 0.5, 7.5, false),
        list(Some(1), 0.5, 7.5, true),
        list(None, 0.5, 7.5, true),
        list(None, 1.0, 0.0, true),
        list(Some(0), 0.5, 0.0, false),
        list(None, 0.5, 0.0, true),
    ];

    let Some(gpu) = Gpu::test_headless() else { return };
    let size = (200u32, 120u32);
    let window = |list: List| Runtime::new(list, view, (size.0 as f32, size.1 as f32), Env::new(true, 1.0));
    let mut rt = window(steps[0]);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let mut damage = Damage::default();
    let (mut partial, mut layered) = (0, [0usize; 2]);
    for (step, &next) in steps.iter().enumerate() {
        rt.update(|list, tx| {
            *list = next;
            tx.instant();
        });
        rt.frame(0.0);
        layered[usize::from(rt.instances.iter().any(|draw| draw.kind() == Some(Kind::Layer)))] += 1;
        let plan = damage.plan(&rt.instances, size, rt.clear_color(), 1, GlyphAtlas::of(&rt.text.atlas), true);
        let rects = match &plan {
            Plan::Part { draw, .. } => Some(&draw[..]),
            Plan::All(_) => None,
        };
        let (kept, drawn) = render_target_with_usage(&gpu, &mut renderer, &mut rt, size, OFFSCREEN_FORMAT, rects, true);
        partial += usize::from(drawn == Ok(KeptDraw::Partial));

        let mut fresh = window(next);
        fresh.frame(0.0);
        let mut other = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let (whole, _) = render_target_with_usage(&gpu, &mut other, &mut fresh, size, OFFSCREEN_FORMAT, None, true);
        let stale = kept.iter().zip(&whole).filter(|(a, b)| a.abs_diff(**b) > 1).count();
        assert_eq!(stale, 0, "step {step}: {rects:?} left {stale} stale bytes");
    }
    assert!(partial >= 6, "only {partial} partial redraws");
    assert!(layered.iter().all(|&frames| frames > 0), "frames without and with a layer: {layered:?}");
}
