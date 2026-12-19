//! A requested deadline no clock can reach: it never arms a wake and never panics.

use crate::{Cx, El, Env, Runtime};

fn view(_: &(), _: &mut Cx<()>) -> El { crate::el() }

#[test]
fn an_unreachable_deadline_never_arms_a_wake() {
    let mut rt = Runtime::new((), view, (100.0, 100.0), Env::default());
    rt.core_mut().wake_at(f64::INFINITY);
    assert_eq!(rt.wake_deadline(), None, "an infinite deadline never wakes");
    rt.core_mut().wake_at(f64::MAX);
    assert_eq!(rt.wake_deadline(), Some(31_536_000.0), "a deadline past Duration's range waits a year");
    rt.core_mut().wake_at(1.5);
    assert_eq!(rt.wake_deadline(), Some(1.5), "reachable deadlines still arm");
}

#[test]
fn scale_purge_on_display_and_ui_zoom_repaints_like_fresh_scale() {
    const ICON: crate::Icon = crate::Icon { name: "scale-box", view: 16.0, body: r#"<rect width="16" height="16" fill="currentColor"/>"# };
    fn scaled_view(zoom: &f32, cx: &mut Cx<f32>) -> El {
        cx.zoom(*zoom);
        crate::col()
            .child(crate::col().key("card").size(260.0, 80.0).cache().child(crate::text("Scale check 123").key("label")))
            .child(crate::icon(&ICON, 16.0))
    }
    fn glyphs(rt: &Runtime<f32>) -> Vec<([f32; 4], [f32; 4], [f32; 4])> {
        rt.instances.iter()
            .filter(|i| i.params[1] == crate::render::KIND_GLYPH)
            .map(|i| (i.rect, i.uv, i.params))
            .collect()
    }

    let mut rt = Runtime::new(1.0, scaled_view, (320.0, 200.0), Env::new(true, 1.0));
    rt.core_mut().paint.set_paint_keep_strict(true);
    rt.set_viewport((420.0, 220.0), 1.5);
    assert_eq!(rt.core().text.atlas.resets(), 0);
    rt.set_viewport((420.0, 220.0), 1.0);
    rt.frame(0.0);
    assert!(!glyphs(&rt).is_empty());
    assert!(!rt.core().paint.node_caches.is_empty());
    let entries = rt.core().text.atlas.glyph_entries();

    rt.set_viewport((440.0, 220.0), 1.0);
    assert_eq!(rt.core().text.atlas.glyph_entries(), entries, "same-scale resize stays warm");
    assert_eq!(rt.core().text.atlas.resets(), 0);
    rt.set_viewport((440.0, 220.0), 1.75);
    rt.set_viewport((440.0, 220.0), 2.0);
    assert_eq!(rt.core().text.atlas.resets(), 1);
    assert_eq!(rt.core().text.atlas.glyph_entries(), 0);
    assert!(rt.core().paint.node_caches.is_empty());
    assert_eq!(rt.core().paint.text_quads.len(), 0);
    assert_eq!(rt.core().paint.gradient_glyphs.len(), 0);
    rt.frame(1.0 / 60.0);

    let mut fresh = Runtime::new(1.0, scaled_view, (440.0, 220.0), Env::new(true, 2.0));
    fresh.frame(0.0);
    assert_eq!(glyphs(&rt), glyphs(&fresh), "2x raster uses no stale UVs");

    rt.update(|zoom, _| *zoom = 1.5);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let mut fresh = Runtime::new(1.5, scaled_view, (440.0, 220.0), Env::new(true, 2.0));
    fresh.frame(0.0);
    assert_eq!(rt.core().text.atlas.resets(), 2, "UI zoom purges the old scale once");
    assert_eq!(glyphs(&rt), glyphs(&fresh), "zoomed glyphs match a fresh runtime");
    let before_roundtrip = rt.core().paint.node_caches.values().next().expect("cached card").signature;
    rt.set_viewport((440.0, 220.0), 1.0);
    rt.set_viewport((440.0, 220.0), 2.0);
    rt.frame(1.0 / 60.0);
    let after_roundtrip = rt.core().paint.node_caches.values().next().expect("recached card").signature;
    assert_ne!(before_roundtrip, after_roundtrip, "a retained raster must miss even if scale returns before paint");
    assert_eq!(glyphs(&rt), glyphs(&fresh));
    assert_eq!(rt.paint_keep_mismatches(), 0);
}
