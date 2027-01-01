use crate::el::ScrollSpec;
use crate::pixels::Pixels;
use crate::render::{Gpu, Instance, Kind, LayerSpec, NO_CLIP, OFFSCREEN_FORMAT, OFFSCREEN_FORMAT_LINEAR, Offscreen, Renderer};
use crate::{Anim, Color, Cx, El, Env, FontSmoothing, Icon, Runtime, TextStyle, col, el, icon, row, text};

static MOON: Icon = Icon {
    name: "test-faded-moon",
    view: 16.0,
    body: r#"<path d="M3 8h10M8 3l5 5-5 5" stroke="currentColor" stroke-width="1.5" fill="none"/>"#,
};

const LABEL: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0);
const DT: f64 = 1.0 / 60.0;

fn layers(instances: &[Instance]) -> usize {
    instances.iter().filter(|draw| draw.kind() == Some(Kind::Layer)).count()
}

fn picture() -> Pixels {
    let px = Pixels::new();
    let rgba = (0..16 * 16).flat_map(|k| [(k % 16 * 16) as u8, (k / 16 * 16) as u8, 90, 255]).collect();
    px.set(16, 16, rgba);
    px
}

/// A window with one row that has nothing of its own to paint: a picture, an icon and a label.
struct Window {
    picture: Pixels,
    opacity: f32,
    /// Where the row sits in a list whose top and bottom edges are soft.
    top: f32,
    label: TextStyle,
    words: &'static str,
}

fn window(s: &Window, _: &mut Cx<Window>) -> El {
    let faded = row()
        .key("row")
        .absolute(6.0, s.top)
        .size(170.0, 34.0)
        .gap(8.0)
        .center_y()
        .opacity(s.opacity)
        .opacity_motion(Anim::INSTANT)
        .child(el().size(16.0, 16.0).pixels(&s.picture))
        .child(icon(&MOON, 16.0).color(Color::WHITE))
        .child(text(s.words).font(s.label).color(Color::WHITE));
    el().size(200.0, 100.0).fill(Color { r: 0.05, g: 0.08, b: 0.2, a: 1.0 })
        .child(el().absolute(8.0, 8.0).size(184.0, 84.0).clip_fade(0.0, 12.0, 0.0, 12.0).child(faded))
}

/// `list` as `renderer` draws it, and how many layers that took.
fn drawn(gpu: &Gpu, renderer: &mut Renderer, rt: &mut Runtime<Window>, list: &[Instance], size: (u32, u32)) -> (Vec<u8>, usize) {
    renderer.upload_images(&gpu.device, &gpu.queue, &mut rt.images);
    renderer.prepare(&gpu.device, &gpu.queue, &mut rt.text.atlas, list, size);
    let target = Offscreen::with_format(&gpu.device, size.0, size.1, renderer.format());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, [0.0; 4]);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    (target.read(&gpu.device), renderer.layer_stats().extra_passes)
}

#[test]
fn a_faded_row_looks_as_it_does_in_a_layer_of_its_own() {
    let Some(gpu) = Gpu::test_headless() else { return };
    // Letters as Linux and a Mac draw them: a Mac's are fatter.
    let (thin, fat) = (FontSmoothing::WindfoilChromium, FontSmoothing::On);
    // How far off a pixel may be, how many may be further, and how far those. The bars of "ff"
    // meet in a few, which depend on the system's font: a layer holds those once, and at half
    // strength two letters over each other come out at most a quarter of 255 apart from that.
    for (words, label, format, smoothing, (close, further, most)) in [
        ("Sleeping tab", LABEL.tracking(3.0), OFFSCREEN_FORMAT, thin, (1, 0, 1)),
        ("Sleeping tab", LABEL.tracking(3.0), OFFSCREEN_FORMAT_LINEAR, thin, (1, 0, 1)),
        ("Weekly planning", LABEL, OFFSCREEN_FORMAT, thin, (1, 0, 1)),
        // With dilation the 1× folded and layered paths can round one pixel two levels apart.
        ("Weekly planning", LABEL, OFFSCREEN_FORMAT, fat, (1, 1, 2)),
        ("Fjord, ff fi 1471", LABEL, OFFSCREEN_FORMAT, thin, (2, 8, 64)),
        ("Fjord, ff fi 1471", LABEL, OFFSCREEN_FORMAT, fat, (2, 8, 64)),
    ] {
        let mut renderer = Renderer::new(&gpu.device, format);
        // Clear of the list's soft edges, then cut by each.
        for (scale, top) in [1.0f32, 1.5, 2.0].into_iter().flat_map(|scale| [24.0f32, -10.0, 62.0].map(|top| (scale, top))) {
            let what = format!("{words:?} {format:?} {smoothing:?} scale={scale} top={top}");
            let size = ((200.0 * scale) as u32, (100.0 * scale) as u32);
            let state = Window { picture: picture(), opacity: 1.0, top, label, words };
            let mut rt = Runtime::new(state, window, (200.0, 100.0), Env::new(true, scale));
            rt.core_mut().set_respect_user_font_smoothing(false);
            rt.set_font_smoothing(smoothing);
            rt.frame(0.0);
            let plain = rt.instances.clone();
            rt.update(|s, _| s.opacity = 0.5);
            rt.frame(DT);
            let folded = rt.instances.clone();

            assert_eq!(layers(&folded), 0, "{what}");
            let letters = words.chars().filter(|&c| c != ' ').count();
            assert_eq!(plain.len(), 1 + 2 + letters, "{what}: the window, a picture, an icon and letters");
            assert_eq!(folded.len(), plain.len(), "{what}: the fade adds no record");
            assert!(folded.iter().zip(&plain).all(|(a, b)| a.rect == b.rect), "{what}: nor moves one");
            let row = &plain[1..];
            assert!(row.iter().all(|draw| draw.clip == row[0].clip && draw.fade == row[0].fade), "{what}");
            assert!(top == 24.0 || row[0].fade != [0; 4], "{what}: a soft edge crosses the row");

            // The same draws unfaded, composited once.
            let whole = [0.0, 0.0, size.0 as f32, size.1 as f32];
            let mut marker = Instance::begin_layer(whole, row[0].clip, LayerSpec { opacity: 0.5, ..Default::default() });
            marker.fade = row[0].fade;
            let mut layered = vec![plain[0], marker];
            layered.extend(row.iter().map(|draw| Instance { clip: NO_CLIP, fade: [0; 4], ..*draw }));
            layered.push(Instance::end_layer());

            let (awake, _) = drawn(&gpu, &mut renderer, &mut rt, &plain, size);
            let (asleep, passes) = drawn(&gpu, &mut renderer, &mut rt, &folded, size);
            let (wanted, layer_passes) = drawn(&gpu, &mut renderer, &mut rt, &layered, size);
            assert_eq!((passes, layer_passes), (0, 1), "{what}");
            // How many pixels differ by more than `by` levels.
            let apart = |a: &[u8], b: &[u8], by: u8| {
                a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > by)).count()
            };
            let off = apart(&asleep, &wanted, close);
            assert!(off <= further, "{what}: {off} pixels differ");
            assert_eq!(apart(&asleep, &wanted, most), 0, "{what}: and by little");
            assert!(apart(&asleep, &awake, 40) > 0, "{what}: the row is there, and faded");
        }
    }
}

#[test]
fn letters_of_a_faded_row_fade_as_a_faded_text_does() {
    fn view(whole: &bool, _: &mut Cx<bool>) -> El {
        let label = text("Wavy AVATAR, Ty").font(LABEL).color(Color::WHITE);
        let label = if *whole { label } else { label.opacity(0.5) };
        let line = row().gap(8.0).center_y().child(icon(&MOON, 16.0).color(Color::WHITE)).child(label);
        el().padding(8.0).child(if *whole { line.opacity(0.5) } else { line })
    }
    let letters = |whole: bool| {
        let mut rt = Runtime::new(whole, view, (200.0, 60.0), Env::new(true, 1.5));
        rt.frame(0.0);
        assert_eq!(layers(&rt.instances), 0, "whole={whole}");
        // The icon comes first.
        rt.instances.iter().filter(|draw| draw.kind() == Some(Kind::Glyph)).skip(1).copied().collect::<Vec<_>>()
    };
    let (whole, alone) = (letters(true), letters(false));
    assert_eq!((whole.len(), alone.len()), ("WavyAVATAR,Ty".len(), "WavyAVATAR,Ty".len()));
    for (a, b) in whole.iter().zip(&alone) {
        assert!(a.fill.iter().zip(&b.fill).all(|(a, b)| (a - b).abs() < 1e-6), "{:?} {:?}", a.fill, b.fill);
        assert_eq!(bytemuck::bytes_of(&Instance { fill: b.fill, ..*a }), bytemuck::bytes_of(b));
    }
}

#[test]
fn a_label_whose_letters_touch_keeps_its_layer() {
    type Label = (&'static str, TextStyle);
    fn view(&(words, label): &Label, _: &mut Cx<Label>) -> El {
        row().gap(8.0).center_y().opacity(0.5)
            .child(icon(&MOON, 16.0).color(Color::WHITE))
            .child(text(words).font(label).color(Color::WHITE))
    }
    // The layers a faded icon and label take, and which letters go on from the one before.
    let drawn = |words: &'static str, label: TextStyle| {
        let mut rt = Runtime::new((words, label), view, (200.0, 40.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let letters = rt.instances.iter().filter(|draw| draw.kind() == Some(Kind::Glyph)).skip(1);
        (layers(&rt.instances), letters.map(Instance::goes_on).collect::<Vec<_>>())
    };
    assert_eq!(drawn("Weekly", LABEL), (0, vec![false, true, true, true, true, true]));
    assert_eq!(drawn("Weekly", LABEL.tracking(-1.0)), (1, vec![false; 6]), "set too close");
    assert_eq!(drawn("Weekly", TextStyle::new(4.0, 530.0).lh(8.0)), (1, vec![false; 6]), "too small to keep apart");

    // Letters join in these scripts, whatever face draws them.
    for words in ["سلام", "नमस्ते", "New سلام"] {
        let (_, letters) = drawn(words, LABEL);
        assert!(!letters.contains(&true), "{words}: {letters:?}");
    }
    // Only what is shown counts.
    let long = "Weekly planning notes, everything there is to say about it, سلام";
    fn cut(words: &&'static str, _: &mut Cx<&'static str>) -> El {
        row().w(120.0).opacity(0.5).child(text(*words).font(LABEL).color(Color::WHITE).truncate().w_full())
    }
    let mut rt = Runtime::new(long, cut, (200.0, 40.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(layers(&rt.instances), 0);
    assert!(rt.instances.len() > 4 && rt.instances[1..].iter().all(Instance::goes_on));
}

#[test]
fn each_child_of_a_dissolve_comes_as_one_picture() {
    fn view(mix: &f32, _: &mut Cx<f32>) -> El {
        let label = |words: &'static str, opacity: f32, y: f32| {
            row().absolute(8.0, y).gap(8.0).center_y().opacity(opacity).opacity_motion(Anim::INSTANT)
                .child(icon(&MOON, 16.0).color(Color::WHITE))
                .child(text(words).font(LABEL).color(Color::WHITE))
        };
        el().size(200.0, 60.0).dissolve().child(label("Copy", 1.0 - mix, 4.0)).child(label("Copied", *mix, 32.0))
    }
    let mut rt = Runtime::new(0.4, view, (200.0, 60.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(layers(&rt.instances), 3, "the dissolve adds up what its two children draw");
}

#[test]
fn a_faded_row_takes_a_layer_only_while_something_is_under_its_label() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        col().children((0..4).map(|k| {
            row()
                .key(format!("row-{k}"))
                .size(200.0, 34.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .opacity(0.5)
                .hover(Color::WHITE.alpha(0.1))
                .child(icon(&MOON, 16.0).color(Color::WHITE))
                .child(text("Sleeping").font(LABEL).color(Color::WHITE))
        }))
    }
    let mut rt = Runtime::new((), view, (200.0, 140.0), Env::new(true, 2.0));
    let settle = |rt: &mut Runtime<()>| (0..60).for_each(|_| { rt.frame(DT); });
    rt.frame(0.0);
    assert_eq!(layers(&rt.instances), 0);
    rt.pointer_move(100.0, 17.0);
    settle(&mut rt);
    assert_eq!(layers(&rt.instances), 1, "the row under the pointer");
    rt.pointer_move(100.0, 51.0);
    settle(&mut rt);
    assert_eq!(layers(&rt.instances), 1, "and only that one");
    rt.pointer_leave();
    settle(&mut rt);
    assert_eq!(layers(&rt.instances), 0);
}

#[test]
fn labels_crossfading_in_one_place_keep_their_layer() {
    fn view(mix: &f32, _: &mut Cx<f32>) -> El {
        let label = |words: &'static str, opacity: f32| {
            text(words).font(LABEL).color(Color::WHITE).absolute(8.0, 8.0).opacity(opacity).opacity_motion(Anim::INSTANT)
        };
        el().opacity(0.5).child(label("Copy", 1.0 - mix)).child(label("Copied", *mix))
    }
    for (mix, want) in [(0.0, 0), (0.5, 1), (1.0, 0)] {
        let mut rt = Runtime::new(mix, view, (120.0, 40.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(layers(&rt.instances), want, "mix={mix}");
    }
}

#[test]
fn groups_inside_groups_fold_into_one_opacity() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let part = |x: f32| {
            row().absolute(x, 8.0).gap(6.0).center_y().opacity(0.8)
                .child(icon(&MOON, 16.0).color(Color::WHITE))
                .child(text("Part").font(LABEL).color(Color::WHITE))
        };
        el().opacity(0.5).child(part(8.0)).child(part(100.0))
    }
    let mut rt = Runtime::new((), view, (200.0, 40.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.instances.len(), 2 * (1 + "Part".len()));
    assert!(rt.instances.iter().all(|draw| (draw.fill[3] - 0.4).abs() < 1e-6));
}

#[test]
fn a_row_falling_asleep_takes_no_layer_on_the_way() {
    fn view(asleep: &bool, _: &mut Cx<bool>) -> El {
        row().size(200.0, 34.0).gap(8.0).center_y()
            .opacity(if *asleep { 0.5 } else { 1.0 })
            .opacity_motion(elaris_ui_motion::Curve::ease_in_out(0.2))
            .child(icon(&MOON, 16.0).color(Color::WHITE))
            .child(text("Sleeping").font(LABEL).color(Color::WHITE))
    }
    let mut rt = Runtime::new(false, view, (200.0, 34.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.update(|asleep, _| *asleep = true);
    let mut last = 1.0;
    let mut steps = 0;
    for _ in 0..30 {
        rt.frame(DT);
        assert_eq!(layers(&rt.instances), 0);
        let now = rt.instances[0].fill[3];
        assert!(now <= last);
        assert!(rt.instances.iter().all(|draw| (draw.fill[3] - now).abs() < 1e-6), "all of it fades together");
        steps += usize::from(now < last);
        last = now;
    }
    assert!(steps > 5 && (last - 0.5).abs() < 1e-3, "{steps} steps to {last}");
}

#[test]
fn copies_of_faded_rows_match_a_fresh_paint() {
    // Every other row sleeps. The pointer gives one a fill, and so a layer, as the list scrolls.
    fn view(tick: &u32, _: &mut Cx<u32>) -> El {
        let tick = *tick;
        col().key("list").size(300.0, 180.0).scroll(ScrollSpec { stick_bottom: false }).children((0..16).map(move |k| {
            let label = if k == 3 { format!("Row {tick}") } else { format!("Row {k}") };
            row()
                .key(format!("row-{k}"))
                .w_full()
                .h(34.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .hover(Color::WHITE.alpha(0.1))
                .opacity(if k % 2 == 0 { 0.5 } else { 1.0 })
                .child(icon(&MOON, 16.0).color(Color::WHITE))
                .child(text(label).font(LABEL).color(Color::WHITE))
        }))
    }
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let make = || {
            let mut rt = Runtime::new(0u32, view, (300.0, 180.0), Env::new(true, scale));
            rt.frame(0.0);
            rt.frame(DT);
            rt
        };
        let (mut strict, mut copy, mut fresh) = (make(), make(), make());
        #[cfg(debug_assertions)]
        strict.set_paint_keep_strict(true);
        copy.core_mut().paint.keep.force_copy = true;
        let (mut kept, mut seen) = (0, [0usize; 2]);
        for (step, &(y, wheel)) in [(-5.0f32, 0.0f32), (17.0, 0.0), (85.0, -40.0), (85.0, -13.0), (120.0, 26.0), (170.0, -120.0), (10.0, 160.0), (-5.0, 0.0)].iter().enumerate() {
            for rt in [&mut strict, &mut copy, &mut fresh] {
                rt.update(|tick, _| *tick = step as u32);
                rt.pointer_move(120.0, y);
                rt.wheel(120.0, y.max(1.0), wheel);
            }
            for sub in 0..12 {
                strict.frame(DT);
                copy.frame(DT);
                fresh.core_mut().paint.keep.off_once = true;
                fresh.frame(DT);
                let what = format!("scale={scale} step={step} sub={sub}");
                assert_eq!(
                    bytemuck::cast_slice::<Instance, u8>(&copy.core().instances),
                    bytemuck::cast_slice::<Instance, u8>(&fresh.core().instances),
                    "{what}: instances differ",
                );
                assert_eq!(copy.core().hit.hits, fresh.core().hit.hits, "{what}: hits differ");
                assert_eq!(copy.core().paint.drawn, fresh.core().paint.drawn, "{what}: drawn rects differ");
                kept += copy.core().paint.keep.last_kept;
                seen[layers(&fresh.core().instances).min(1)] += 1;
            }
        }
        assert_eq!(strict.paint_keep_mismatches(), 0, "scale={scale}");
        assert!(kept > 0, "scale={scale}: something was copied");
        assert!(seen.iter().all(|&frames| frames > 0), "scale={scale}: frames with and without a layer, {seen:?}");
    }
}

/// A window with room above and below its list of rows, scrolled by `to` points.
fn scrolled<S: 'static>(state: S, view: fn(&S, &mut Cx<S>) -> El, to: f32) -> Runtime<S> {
    let mut rt = Runtime::new(state, view, (200.0, 300.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update_if(|_, tx| {
        tx.scroll_to_instant("list", 0.0, to);
        false
    });
    rt.frame(DT);
    rt
}

fn list_between(rows: impl Iterator<Item = El>) -> El {
    let list = col().key("list").absolute(0.0, 100.0).size(200.0, 100.0).scroll(ScrollSpec { stick_bottom: false });
    el().size(200.0, 300.0).child(list.children(rows))
}

#[test]
fn a_faded_row_draws_only_where_its_list_shows() {
    // Every other row has a fill, and so a layer.
    fn view(opacity: &f32, _: &mut Cx<f32>) -> El {
        let opacity = *opacity;
        list_between((0..30).map(move |k| {
            let row = row().w_full().h(20.0).gap(8.0).center_y().opacity(opacity)
                .child(icon(&MOON, 16.0).color(Color::WHITE))
                .child(text("Sleeping").font(LABEL).color(Color::WHITE));
            if k % 2 == 0 { row } else { row.fill(Color::WHITE.alpha(0.1)) }
        }))
    }
    let rects = |draws: &[Instance]| {
        let shown = draws.iter().filter(|draw| !matches!(draw.kind(), Some(Kind::Layer | Kind::LayerEnd)));
        shown.map(|draw| draw.rect).collect::<Vec<_>>()
    };
    // What the window draws, which elements count as in sight, and what a picture of the list holds.
    let drawn = |opacity: f32| {
        // The list's ends cut a row in half, through all its letters: past them, one that draws
        // straight to the window leaves out each letter, and one in a layer only all of them.
        let mut rt = scrolled(opacity, view, 210.0);
        let (draws, seen) = (rects(&rt.instances), rt.core().paint.seen.clone());
        let picture = rt.core_mut().prepare_subtree_capture("list").unwrap();
        (draws, seen, rects(&picture.instances))
    };
    let awake = drawn(1.0);
    assert!(awake.0.len() > 5 * (1 + "Sleeping".len()), "four rows and two halves show: {}", awake.0.len());
    assert!(awake.0.iter().all(|r| r[1] + r[3] > 80.0 && r[1] < 220.0), "and no others: {:?}", awake.0);
    assert_eq!(drawn(0.5), awake);
}

#[test]
fn a_loop_in_a_faded_row_rests_once_its_list_scrolls_it_away() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let pulse = elaris_ui_motion::LoopSpec::opacity(1.0, 0.0, 0.4, 1.0);
        list_between((0..30).map(move |k| {
            let row = row().w_full().h(20.0).opacity(0.5);
            if k == 0 { row.child(el().size(12.0, 12.0).fill(Color::WHITE).looping(pulse)) } else { row }
        }))
    }
    // Both places are inside the window.
    for (to, moves) in [(0.0, true), (60.0, false)] {
        let mut rt = scrolled((), view, to);
        (0..120).for_each(|_| { rt.frame(DT); });
        assert_eq!(rt.frame(DT), moves, "scrolled by {to}");
    }
}
