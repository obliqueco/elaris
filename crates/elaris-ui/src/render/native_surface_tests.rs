use std::sync::Arc;

use crate::el::{Align, El, el, row};
use crate::native_surface::place::SurfacePlace;
use crate::native_surface::{ByteFrame, ColorInfo, Format, ImageFilter, NativeSurface, SurfaceFit};
use crate::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use crate::runtime::{Cx, Env, Runtime};

const TOP_LEFT_1X: SurfacePlace = SurfacePlace { anchor: [Align::Start; 2], unscaled: true };

macro_rules! on_each_backend {
    ($wgpu:ident, $metal:ident, $body:ident) => {
        #[test]
        fn $wgpu() {
            let Some(gpu) = Gpu::test_headless_wgpu() else { return };
            $body(gpu);
        }
        #[cfg(all(target_vendor = "apple", feature = "metal-backend"))]
        #[test]
        fn $metal() {
            let Some(gpu) = Gpu::test_on(crate::gpu::metal::instance()) else { return };
            $body(gpu);
        }
    };
}

on_each_backend!(
    previews_fill_both_frame_paths_without_stretching_real_frames,
    previews_fill_both_frame_paths_without_stretching_real_frames_on_metal,
    preview_placement_on
);
fn preview_placement_on(gpu: Gpu) {
    type State = (NativeSurface, crate::Pixels);
    fn view(s: &State, _: &mut Cx<State>) -> El {
        let pane = || el().size(16.0, 8.0).surface_anchor(Align::Start, Align::Start).surface_unscaled(true);
        row().size(32.0, 8.0).fill(crate::Color::BLACK)
            .child(pane().native_surface(&s.0, SurfaceFit::Fill))
            .child(pane().pixels_fit(&s.1, SurfaceFit::Fill))
    }
    let surface = NativeSurface::new();
    let pixels = crate::Pixels::new();
    let mut rt = Runtime::new((surface.clone(), pixels.clone()), view, (32.0, 8.0), Env::new(true, 2.0));
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 64, 16);
    for preview in [false, true, false] {
        let bytes = || vec![255; 8 * 4 * 4];
        let frame = ByteFrame {
            width: 8, height: 4, format: Format::Bgra, color: ColorInfo::default(),
            planes: [bytes(), vec![]],
        };
        if preview {
            pixels.set_preview(8, 4, bytes());
        } else {
            pixels.set(8, 4, bytes());
        }
        rt.frame(0.016);
        if preview {
            surface.push_preview(frame, 0).unwrap();
        } else {
            surface.push_bytes(frame, 0).unwrap();
        }
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        let rgba = target.read(&gpu.device);
        let red = |x: usize, y: usize| rgba[(y * 64 + x) * 4];
        assert_eq!([red(2, 2), red(34, 2)], [255; 2]);
        assert_eq!([red(30, 14), red(62, 14)], [if preview { 255 } else { 0 }; 2], "preview={preview}");
    }
}

/// A layer under the window shows only through a punched frame, so the window must hear when the
/// punch compiles and must not rest on the frame it drew before.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
#[test]
fn a_window_waits_for_the_punch_and_is_woken_for_it() {
    let Some(gpu) = Gpu::test_headless_wgpu() else { return };
    let surface = NativeSurface::new();
    let mut rt = Runtime::new(surface, |s, _| el().size(8.0, 8.0).native_surface(s, SurfaceFit::Fill), (8.0, 8.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let (woken, wakes) = std::sync::mpsc::channel();
    let (resume, resumed) = std::sync::mpsc::channel::<()>();
    // The first wake holds the compiling thread, so the punch can't be ready in the frame after it.
    renderer.build_surfaces(&gpu.device, &rt.surfaces, move || {
        woken.send(()).ok();
        resumed.recv().ok();
    });
    let wait = std::time::Duration::from_secs(60);
    wakes.recv_timeout(wait).expect("woken for the surfaces");
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (8, 8));
    assert!(!renderer.surface_punch_ready());
    assert!(renderer.surfaces_pending(), "a frame drawn without the punch doesn't rest");
    drop(resume);
    wakes.recv_timeout(wait).expect("woken for the punch");
    assert!(renderer.surface_punch_ready());
    assert!(!renderer.surfaces_pending());
}

#[test]
fn the_element_carries_its_placement_to_the_draw() {
    type State = (NativeSurface, bool);
    fn view(s: &State, _: &mut Cx<State>) -> El {
        let e = el().size(80.0, 60.0).native_surface(&s.0, SurfaceFit::Fill);
        if s.1 { e.surface_anchor(Align::Start, Align::Start).surface_unscaled(true) } else { e }
    }
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame { width: 4, height: 2, format: Format::Bgra, color: ColorInfo::default(), planes: [vec![0; 32], vec![]] },
            1,
        )
        .unwrap();
    for (anchored, want) in [(false, SurfacePlace::CENTRED), (true, TOP_LEFT_1X)] {
        let mut rt = Runtime::new((surface.clone(), anchored), view, (80.0, 60.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(rt.surfaces.len(), 1);
        assert_eq!(rt.surfaces[0].surface.place(), want);
        assert_eq!(rt.surfaces[0].surface.key(), surface.key(), "same frames");
    }
}

#[test]
fn subtree_capture_does_not_replay_parent_surfaces() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let surface = NativeSurface::new();
    surface.push_bytes(ByteFrame {
        width: 2, height: 2, format: Format::Bgra, color: ColorInfo::default(),
        planes: [vec![255; 16], vec![]],
    }, 1).unwrap();
    let mut rt = Runtime::new(surface, |s, _| {
        el().size(32.0, 16.0).fill(crate::Color::BLACK)
            .child(el().absolute(8.0, 0.0).size(24.0, 16.0).native_surface(s, SurfaceFit::Fill))
            .child(el().key("panel").absolute(4.0, 4.0).size(24.0, 8.0).fill(crate::Color::BLACK)
                .child(el().size(4.0, 4.0).fill(crate::Color::BLACK)))
    }, (32.0, 16.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 64, 32);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
    let pixels = renderer.capture_subtree_pixels(&gpu.device, &gpu.queue, &mut rt, "panel").unwrap();
    pixels.with_rgba(|w, h, rgba| {
        let at = ((h / 2 * w + w * 3 / 4) * 4) as usize;
        assert_eq!(&rgba[at..at + 4], &[0, 0, 0, 255]);
    });
}

on_each_backend!(
    video_interleaves_with_renderer_springs_and_external_timing,
    video_interleaves_with_renderer_springs_and_external_timing_on_metal,
    video_interleaves_with_renderer_springs_and_external_timing_on
);
fn video_interleaves_with_renderer_springs_and_external_timing_on(gpu: Gpu) {
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame {
                width: 16,
                height: 8,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [vec![255; 16 * 8 * 4], vec![]],
            },
            1001,
        )
        .unwrap();

    fn view(s: &NativeSurface, _: &mut Cx<NativeSurface>) -> El {
        el()
            .w(8.0)
            .h(4.0)
            .fill(crate::Color::BLACK)
            .native_surface(s, SurfaceFit::Fit)
            .border(1.0, crate::Color::BLACK)
            // 3x3 pt (6x6 px at 2x) puts the probed pixel (3, 3) clear of both the 2 px border
            // and the child's outer anti-aliasing boundary.
            .child(el().w(3.0).h(3.0).fill(crate::Color::BLACK))
    }
    let mut rt = Runtime::new(surface.clone(), view, (8.0, 4.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert_eq!(rt.surfaces[0].rect, [0.0, 0.0, 16.0, 8.0]);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (16, 8));
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (16, 8));
    let target = Offscreen::new(&gpu.device, 16, 8);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, [0.0; 4]);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    let p = target.read(&gpu.device);
    assert_eq!(&p[0..4], &[0, 0, 0, 255], "border must paint over video");
    assert_eq!(&p[(3 * 16 + 3) * 4..(3 * 16 + 3) * 4 + 4], &[0, 0, 0, 255], "child must paint over video");
    assert_eq!(&p[(4 * 16 + 10) * 4..(4 * 16 + 10) * 4 + 4], &[255; 4], "video must paint over background");

    // A video pipeline switch must also restore the retained-springs bind group before
    // painting the border and child. Identity tracks should exactly match ordinary rendering.
    let zero = crate::gpu::springs::Track::constant(0.0);
    let node = crate::gpu::springs::Node { x: zero, y: zero, opacity: crate::gpu::springs::Track::constant(1.0) };
    let mut sprung = Renderer::with_springs(&gpu.device, OFFSCREEN_FORMAT, &[node], &vec![0; rt.instances.len()]);
    sprung.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (16, 8));
    sprung.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (16, 8));
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    sprung.draw(&mut encoder, &target.view, [0.0; 4]);
    target.copy(&mut encoder);
    sprung.submit(&gpu.queue, encoder);
    assert_eq!(target.read(&gpu.device), p, "retained-springs binding must survive the video draw");

    // A custom compositor can omit video. Preparing it alone must not report a submission.
    let submitted = surface.counts().0;
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (16, 8));
    renderer.submit(&gpu.queue, gpu.device.create_command_encoder(&Default::default()));
    assert_eq!(surface.counts().0, submitted, "undrawn video must not report submission");

    // External pass timing takes precedence without resolving NativeSurface's unwritten
    // query set. Frame completion still arrives, with no native GPU timestamps.
    if gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        let external = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("external UI timing"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let (done, completion) = std::sync::mpsc::channel();
        surface.set_observer(Arc::new(move |t| {
            if t.completed_at.is_some() {
                done.send(t).ok();
            }
        }));
        renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (16, 8));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.draw_timed(
            &mut encoder,
            &target.view,
            [0.0; 4],
            Some(wgpu::RenderPassTimestampWrites {
                query_set: &external,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            }),
        );
        renderer.submit(&gpu.queue, encoder);
        // The preceding render's callback may still arrive; consume until this submission.
        let submission = surface.timing().unwrap().submitted_at;
        loop {
            let t = completion.recv_timeout(std::time::Duration::from_secs(10)).expect("externally timed frame completion");
            if t.submitted_at != submission {
                continue;
            }
            assert_eq!(t.gpu_start_seconds, None);
            assert_eq!(t.gpu_end_seconds, None);
            break;
        }
    }
}

#[cfg(all(feature = "frame-profile", not(target_arch = "wasm32")))]
#[test]
fn an_ordinary_renderer_frame_gets_bounded_async_gpu_timing() {
    let Some(gpu) = Gpu::test_headless() else { return };
    if !gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return;
    }

    let timer = crate::native_surface::GpuTimestampTimer::new(&gpu.device).expect("timestamp feature checked");
    let mut slots: Vec<_> = (0..8).map(|_| timer.begin_frame().expect("bounded timestamp slot")).collect();
    assert!(timer.begin_frame().is_none(), "pending measurements use a bounded slot pool");
    drop(slots.pop());
    assert!(timer.begin_frame().is_some(), "completed or abandoned slots can be reused");

    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 16, 16);
    renderer.request_gpu_timing(&gpu.device, true);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.write_gpu_command_buffer_start(&mut encoder);
    renderer.draw(&mut encoder, &target.view, [0.0; 4]);
    let (sent, received) = std::sync::mpsc::channel();
    let capabilities = timer.capabilities();
    renderer.submit_profiled(&gpu.queue, encoder, move |timing| {
        sent.send(timing).ok();
    });
    let measured = received.recv_timeout(std::time::Duration::from_secs(10)).expect("async timestamp completion");
    assert!(measured.render_pass.is_some(), "the regular UI render pass is timed without native media surfaces");
    assert_eq!(measured.command_buffer.is_some(), capabilities.command_buffer);
    if let (Some(command_buffer), Some(render_pass)) = (measured.command_buffer, measured.render_pass) {
        assert!(command_buffer >= render_pass, "the enclosing command-buffer span must include the render pass");
    }
}

#[cfg(all(feature = "frame-profile", not(target_arch = "wasm32")))]
#[test]
fn command_buffer_timing_stays_available_without_a_render_pass() {
    let Some(gpu) = Gpu::test_headless() else { return };
    let Some(timer) = crate::native_surface::GpuTimestampTimer::new(&gpu.device) else { return };
    if !timer.capabilities().command_buffer {
        return;
    }

    let frame = timer.begin_frame().expect("available timestamp slot");
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    timer.write_command_buffer_start(&mut encoder, &frame);
    let (sent, received) = std::sync::mpsc::channel();
    timer.submit_profiled(&gpu.queue, encoder, frame, move |timing| {
        sent.send(timing).ok();
    });
    let measured = received.recv_timeout(std::time::Duration::from_secs(10)).expect("asynchronous command-buffer timestamps");
    assert!(measured.command_buffer.is_some());
    assert_eq!(measured.render_pass, None);
}

#[test]
fn video_continuous_corners_match_uber_shader() {
    use crate::render::{Instance, KIND_RECT, NO_CLIP, pack_clip_radii};

    let Some(gpu) = Gpu::test_headless() else { return };
    let (w, h) = (96u32, 80u32);
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame {
                width: 80,
                height: 64,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [vec![255; 80 * 64 * 4], vec![]],
            },
            1,
        )
        .unwrap();

    #[allow(clippy::type_complexity)]
    let cases: [(&str, [f32; 4], [f32; 4], [f32; 4], Option<[f32; 4]>); 3] = [
        ("uniform-continuous", [8.0, 8.0, 80.0, 64.0], [-20.0; 4], NO_CLIP, None),
        ("mixed-continuous", [8.0, 8.0, 80.0, 64.0], [-20.0, 12.0, -10.0, 0.0], NO_CLIP, None),
        (
            "continuous-clip",
            [8.0, 8.0, 80.0, 64.0],
            [0.0; 4],
            [12.0, 12.0, 84.0, 68.0],
            Some([-16.0, -10.0, -16.0, 0.0]),
        ),
    ];

    for (name, box_rect, radii, clip, clip_radii) in cases {
        let mut fade = [0u32; 4];
        if let Some(cr) = clip_radii {
            fade[3] = pack_clip_radii(clip, cr);
        }

        // Reference: uber shader (`shader.wgsl`) solid white KIND_RECT with the same geometry.
        let inst = Instance {
            rect: box_rect,
            radii,
            fill: [1.0; 4],
            border: [0.0; 4],
            params: [0.0, KIND_RECT, 0.0, 1.0],
            uv: [0.0; 4],
            clip,
            fade,
        };
        let mut atlas = crate::text::Atlas::new();
        let mut uber = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        uber.prepare(&gpu.device, &gpu.queue, &mut atlas, &[inst], (w, h));
        let uber_target = Offscreen::new(&gpu.device, w, h);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        uber.draw(&mut enc, &uber_target.view, [0.0; 4]);
        uber_target.copy(&mut enc);
        uber.submit(&gpu.queue, enc);
        let uber_px = uber_target.read(&gpu.device);

        // Video shader (`video.wgsl`) with a solid white frame and the exact same rect/radii/clip/fade.
        let draw = crate::native_surface::SurfaceDraw {
            surface: surface.clone(),
            fit: SurfaceFit::Fill,
            before_instance: 0,
            rect: box_rect,
            radii,
            clip,
            fade,
            opacity: 1.0,
        };
        let mut video = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        video.prepare(&gpu.device, &gpu.queue, &mut atlas, &[], (w, h));
        video.prepare_surfaces(&gpu.device, &gpu.queue, &[draw], (w, h));
        let video_target = Offscreen::new(&gpu.device, w, h);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        video.draw(&mut enc, &video_target.view, [0.0; 4]);
        video_target.copy(&mut enc);
        video.submit(&gpu.queue, enc);
        let video_px = video_target.read(&gpu.device);

        let mut max_diff = 0u8;
        let mut worst = None;
        let (x0, y0, x1, y1) = (
            box_rect[0] as u32,
            box_rect[1] as u32,
            (box_rect[0] + box_rect[2]) as u32,
            (box_rect[1] + box_rect[3]) as u32,
        );
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let u = [uber_px[i], uber_px[i + 1], uber_px[i + 2], uber_px[i + 3]];
                let v = [video_px[i], video_px[i + 1], video_px[i + 2], video_px[i + 3]];
                if x < x0 || x >= x1 || y < y0 || y >= y1 {
                    assert_eq!(v, [0, 0, 0, 0], "{name}: video drew outside its rect at ({x},{y}): {v:?}");
                    continue;
                }
                let d = (0..4).map(|k| u[k].abs_diff(v[k])).max().unwrap();
                if d > max_diff {
                    max_diff = d;
                    worst = Some((x, y, u, v));
                }
            }
        }
        assert!(
            max_diff <= 1,
            "{name}: video.wgsl drifted from shader.wgsl: max_diff={max_diff} worst={worst:?}"
        );
    }
}

#[test]
fn the_element_carries_image_filter_to_the_draw() {
    type State = (NativeSurface, ImageFilter);
    fn view(s: &State, _: &mut Cx<State>) -> El {
        el().size(80.0, 60.0).native_surface(&s.0, SurfaceFit::Fill).image_filter(s.1)
    }
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame { width: 2, height: 2, format: Format::Bgra, color: ColorInfo::default(), planes: [vec![0; 16], vec![]] },
            1,
        )
        .unwrap();
    for want in [ImageFilter::Linear, ImageFilter::Nearest] {
        let mut rt = Runtime::new((surface.clone(), want), view, (80.0, 60.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(rt.surfaces.len(), 1);
        assert_eq!(rt.surfaces[0].image_filter(), want);
        assert_eq!(rt.surfaces[0].surface.filter(), want);
        assert_eq!(rt.surfaces[0].surface.key(), surface.key(), "same frames");
    }
}

on_each_backend!(
    native_surface_image_filter_nearest_keeps_crisp_blocks_at_8x,
    native_surface_image_filter_nearest_keeps_crisp_blocks_at_8x_on_metal,
    native_surface_image_filter_nearest_keeps_crisp_blocks_at_8x_on
);
fn native_surface_image_filter_nearest_keeps_crisp_blocks_at_8x_on(gpu: Gpu) {
    // 2x2 black/white checkerboard drawn at 16x16 (8x): same NativeSurface rendered both with
    // default Linear (left) and ImageFilter::Nearest (right), matching a pixel-magnifier loupe.
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame {
                width: 2,
                height: 2,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [
                    vec![
                        0, 0, 0, 255, 255, 255, 255, 255,
                        255, 255, 255, 255, 0, 0, 0, 255,
                    ],
                    vec![],
                ],
            },
            1,
        )
        .unwrap();

    fn view(s: &NativeSurface, _: &mut Cx<NativeSurface>) -> El {
        row()
            .size(32.0, 16.0)
            .child(el().size(16.0, 16.0).native_surface(s, SurfaceFit::Fill))
            .child(el().size(16.0, 16.0).native_surface(s, SurfaceFit::Fill).image_filter(ImageFilter::Nearest))
    }

    let mut rt = Runtime::new(surface, view, (32.0, 16.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.surfaces.len(), 2);
    assert_eq!(rt.surfaces[0].image_filter(), ImageFilter::Linear);
    assert_eq!(rt.surfaces[1].image_filter(), ImageFilter::Nearest);

    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (32, 16));
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (32, 16));
    let target = Offscreen::new(&gpu.device, 32, 16);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, [0.0; 4]);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    let px = target.read(&gpu.device);

    // Left 16x16 (default Linear): bilinear smoothing yields intermediate grey levels.
    let mut lin_levels = std::collections::BTreeSet::new();
    for y in 0..16usize {
        for x in 0..16usize {
            lin_levels.insert(px[(y * 32 + x) * 4]);
        }
    }
    assert!(lin_levels.len() > 2, "default Linear must stay bilinear-smoothed, got {lin_levels:?}");

    // Right 16x16 (Nearest): crisp 8x8 solid blocks with exact 2 levels.
    let mut near_levels = std::collections::BTreeSet::new();
    for y in 0..16usize {
        for x in 0..16usize {
            let i = (y * 32 + (16 + x)) * 4;
            let got = [px[i], px[i + 1], px[i + 2], px[i + 3]];
            let expected = if ((x / 8) + (y / 8)) % 2 == 0 { 0u8 } else { 255u8 };
            assert_eq!(got, [expected, expected, expected, 255], "Nearest mismatch at ({x}, {y})");
            near_levels.insert(got[0]);
        }
    }
    assert_eq!(near_levels.len(), 2, "Nearest must produce exactly 2 grey levels");
}

on_each_backend!(
    native_surface_turns_with_el_rotate,
    native_surface_turns_with_el_rotate_on_metal,
    native_surface_turns_with_el_rotate_on
);
fn native_surface_turns_with_el_rotate_on(gpu: Gpu) {
    // 2x2 BGRA frame: left column red ([0, 0, 255, 255] BGRA -> [255, 0, 0, 255] RGBA),
    // right column blue ([255, 0, 0, 255] BGRA -> [0, 0, 255, 255] RGBA).
    let surface = NativeSurface::new();
    surface
        .push_bytes(
            ByteFrame {
                width: 2,
                height: 2,
                format: Format::Bgra,
                color: ColorInfo::default(),
                planes: [
                    vec![
                        0, 0, 255, 255, 255, 0, 0, 255,
                        0, 0, 255, 255, 255, 0, 0, 255,
                    ],
                    vec![],
                ],
            },
            1,
        )
        .unwrap();

    let render_case = |rt: &mut Runtime<(NativeSurface, f32)>| -> Vec<u8> {
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, &rt.instances, (24, 24));
        renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt.surfaces, (24, 24));
        let target = Offscreen::new(&gpu.device, 24, 24);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.draw(&mut encoder, &target.view, [0.0; 4]);
        target.copy(&mut encoder);
        renderer.submit(&gpu.queue, encoder);
        target.read(&gpu.device)
    };
    let px = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * 24 + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };

    fn view_rotate((s, angle): &(NativeSurface, f32), _: &mut Cx<(NativeSurface, f32)>) -> El {
        el().size(24.0, 24.0)
            .native_surface(s, SurfaceFit::Fill)
            .image_filter(ImageFilter::Nearest)
            .rotate(*angle)
    }

    // 1. Upright: left half red, right half blue.
    let mut rt = Runtime::new((surface.clone(), 0.0), view_rotate, (24.0, 24.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let upright = render_case(&mut rt);
    assert_eq!(px(&upright, 6, 12), [255, 0, 0, 255], "upright left must be red");
    assert_eq!(px(&upright, 18, 12), [0, 0, 255, 255], "upright right must be blue");

    // 2. El::rotate(FRAC_PI_2) (90 deg CW about centre): left turns to top, right turns to bottom.
    let mut rt = Runtime::new(
        (surface.clone(), std::f32::consts::FRAC_PI_2),
        view_rotate,
        (24.0, 24.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let turned = render_case(&mut rt);
    assert_eq!(px(&turned, 12, 6), [255, 0, 0, 255], "90 deg CW turned top must be red");
    assert_eq!(px(&turned, 12, 18), [0, 0, 255, 255], "90 deg CW turned bottom must be blue");

    // 3. Ancestor El::live_rotation also turns a child NativeSurface identically.
    type LiveState = (NativeSurface, crate::Live<f32>);
    fn view_live((s, angle): &LiveState, _: &mut Cx<LiveState>) -> El {
        el().size(24.0, 24.0)
            .live_rotation(angle)
            .child(el().size(24.0, 24.0).native_surface(s, SurfaceFit::Fill).image_filter(ImageFilter::Nearest))
    }
    let angle = crate::Live::new(std::f32::consts::FRAC_PI_2);
    let mut rt_live = Runtime::new((surface, angle), view_live, (24.0, 24.0), Env::new(true, 1.0));
    rt_live.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt_live.text.atlas, &rt_live.instances, (24, 24));
    renderer.prepare_surfaces(&gpu.device, &gpu.queue, &rt_live.surfaces, (24, 24));
    let target = Offscreen::new(&gpu.device, 24, 24);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, [0.0; 4]);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    let live_turned = target.read(&gpu.device);
    assert_eq!(px(&live_turned, 12, 6), [255, 0, 0, 255], "live_rotation 90 deg CW top must be red");
    assert_eq!(px(&live_turned, 12, 18), [0, 0, 255, 255], "live_rotation 90 deg CW bottom must be blue");
}
