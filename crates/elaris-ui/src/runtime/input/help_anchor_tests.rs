//! Tests for `El::help_anchor`: placing a tooltip against another element's drawn rect
//! while keeping hover hit-testing, wait timing and dismissal on the element with `.help(...)`.

use crate::el::{El, Side, el};
use crate::{Cx, Env, HelpLook, Key, KeyEvent, Mods, Runtime};

fn node_idx<S: 'static>(rt: &Runtime<S>, key: &str) -> usize {
    rt.tree.nodes.iter().position(|n| n.named(key)).unwrap_or_else(|| panic!("missing node {key:?}"))
}

#[test]
fn el_help_anchor_places_tooltip_against_face_while_hovering_larger_hit_box() {
    fn view(side: &Side, cx: &mut Cx<Side>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        // 24x24 hit box at (100, 100)..(124, 124) with a centred 20x20 face at (102, 102)..(122, 122).
        el().w_full().h_full().child(
            el().key("hit").size(24.0, 24.0).pin(Some(100.0), Some(100.0), None, None)
                .items_center().justify_center()
                .help("More actions")
                .help_anchor("face")
                .help_side(*side)
                .child(el().key("face").size(20.0, 20.0)),
        )
    }

    for side in [Side::Bottom, Side::Top, Side::Left, Side::Right] {
        let mut rt = Runtime::new(side, view, (320.0, 240.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let hit = rt.drawn_box(node_idx(&rt, "hit"));
        let face = rt.drawn_box(node_idx(&rt, "face"));
        assert_eq!(hit, [100.0, 100.0, 124.0, 124.0]);
        assert_eq!(face, [102.0, 102.0, 122.0, 122.0]);

        // Rest the pointer in the 2 pt hit-box margin OUTSIDE the 20x20 face.
        rt.pointer_move(101.0, 112.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.help_tooltip().is_none(), "wait delay still applies on hit box");
        rt.frame(rt.help_delay + 0.1);
        let (text, tip) = rt.help_tooltip().expect("tooltip opens from hit box margin");
        assert_eq!(text, "More actions");

        match side {
            Side::Bottom => {
                assert!((tip[1] - (face[3] + 6.0)).abs() < 0.01,
                    "Bottom tooltip anchors to face bottom ({}) + 6, not hit ({}): tip {tip:?}", face[3], hit[3]);
            }
            Side::Top => {
                assert!(((tip[1] + tip[3]) - (face[1] - 6.0)).abs() < 0.01,
                    "Top tooltip anchors to face top ({}) - 6, not hit ({}): tip {tip:?}", face[1], hit[1]);
            }
            Side::Left => {
                assert!(((tip[0] + tip[2]) - (face[0] - 6.0)).abs() < 0.01,
                    "Left tooltip anchors to face left ({}) - 6, not hit ({}): tip {tip:?}", face[0], hit[0]);
            }
            Side::Right => {
                assert!((tip[0] - (face[2] + 6.0)).abs() < 0.01,
                    "Right tooltip anchors to face right ({}) + 6, not hit ({}): tip {tip:?}", face[2], hit[2]);
            }
        }

        // Moving inside the hit box onto the face keeps the same tooltip open without flicker.
        rt.pointer_move(112.0, 112.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.help_tooltip().map(|(t, _)| t), Some("More actions"));

        // Moving outside the 24x24 hit box dismisses the tooltip.
        rt.pointer_move(99.0, 112.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.help_tooltip().is_none(), "leaving the 24x24 hit box hides the tooltip");
    }
}

#[test]
fn el_help_anchor_applies_to_keyboard_focus_and_a11y_bounds() {
    fn view(_: &(), cx: &mut Cx<()>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).on_focus(true));
        el().w_full().h_full().child(
            el().key("hit").role("button").label("More actions")
                .size(24.0, 24.0).pin(Some(120.0), Some(120.0), None, None)
                .items_center().justify_center()
                .focusable(true)
                .on_press(|_: &mut ()| {})
                .help("More actions")
                .help_anchor("face")
                .help_side(Side::Top)
                .child(el().key("face").size(20.0, 20.0)),
        )
    }

    let mut rt = Runtime::new((), view, (320.0, 240.0), Env::new(true, 1.0));
    rt.a11y_activate("test");
    rt.frame(0.0);
    let _ = rt.a11y_update();
    let hit = rt.drawn_box(node_idx(&rt, "hit"));
    let face = rt.drawn_box(node_idx(&rt, "face"));
    assert_eq!(hit, [120.0, 120.0, 144.0, 144.0]);
    assert_eq!(face, [122.0, 122.0, 142.0, 142.0]);

    rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
    let (text, tip) = rt.help_tooltip().expect("keyboard focus opens tooltip");
    assert_eq!(text, "More actions");
    assert!(((tip[1] + tip[3]) - (face[1] - 6.0)).abs() < 0.01,
        "keyboard tooltip sits 6 pt above face ({}), not hit ({}): tip {tip:?}", face[1], hit[1]);

    let update = rt.a11y_update().expect("a11y update emitted");
    let tip_node = update.nodes.iter().find(|(_, n)| n.role() == accesskit::Role::Tooltip).expect("Tooltip a11y node");
    let bounds = tip_node.1.bounds().expect("Tooltip bounds");
    assert!((bounds.y1 - (face[1] - 6.0) as f64).abs() < 0.5,
        "a11y tooltip bounds match face anchor: {bounds:?}, face {face:?}");
}

#[test]
fn el_help_anchor_prefers_own_subtree_and_supports_key_paths() {
    fn view(_: &(), cx: &mut Cx<()>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        el().w_full().h_full()
            .child(
                el().key("row-1").pin(Some(40.0), Some(20.0), None, None).child(
                    el().key("hit").size(24.0, 24.0).items_center().justify_center()
                        .help("Row 1").help_anchor("face")
                        .child(el().key("face").size(20.0, 20.0)),
                ),
            )
            .child(
                // Unkeyed hit box inside row-2: key path "row-2/face" skips the unkeyed wrapper.
                el().key("row-2").pin(Some(40.0), Some(120.0), None, None).child(
                    el().size(24.0, 24.0).items_center().justify_center()
                        .help("Row 2").help_anchor("face")
                        .child(el().key("face").size(20.0, 20.0)),
                ),
            )
            .child(
                // External trigger anchored to row-2's face via a key path.
                el().key("ext").size(30.0, 24.0).pin(Some(200.0), Some(40.0), None, None)
                    .help("External").help_anchor("row-2/face"),
            )
            .child(
                // External trigger anchored to row-1's face via full keyed path "row-1/hit/face".
                el().key("ext1").size(30.0, 24.0).pin(Some(200.0), Some(90.0), None, None)
                    .help("External 1").help_anchor("row-1/hit/face"),
            )
    }

    let mut rt = Runtime::new((), view, (320.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let face1 = rt.drawn_box(node_idx(&rt, "row-1/hit/face"));
    let face2 = rt.drawn_box(node_idx(&rt, "row-2/face"));
    assert_eq!(face1, [42.0, 22.0, 62.0, 42.0]);
    assert_eq!(face2, [42.0, 122.0, 62.0, 142.0]);

    // Hovering row-2's hit box anchors to row-2's local "face", not row-1's.
    rt.pointer_move(41.0, 132.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (text, tip) = rt.help_tooltip().expect("row-2 tooltip");
    assert_eq!(text, "Row 2");
    assert!((tip[1] - (face2[3] + 6.0)).abs() < 0.01,
        "row-2 anchors to its own face ({face2:?}), got {tip:?}");

    // Leave, then hover external trigger using key path "row-2/face".
    rt.pointer_move(0.0, 0.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(215.0, 52.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (text, tip) = rt.help_tooltip().expect("external key-path tooltip");
    assert_eq!(text, "External");
    assert!((tip[1] - (face2[3] + 6.0)).abs() < 0.01,
        "key path 'row-2/face' anchors to row-2/face ({face2:?}), got {tip:?}");

    // Leave, then hover external trigger using keyed path "row-1/hit/face".
    rt.pointer_move(0.0, 0.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(215.0, 102.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (text, tip) = rt.help_tooltip().expect("external row-1/hit/face tooltip");
    assert_eq!(text, "External 1");
    assert!((tip[1] - (face1[3] + 6.0)).abs() < 0.01,
        "key path 'row-1/hit/face' anchors to row-1/hit/face ({face1:?}), got {tip:?}");
}

#[test]
fn el_help_anchor_missing_empty_or_unrendered_falls_back_to_own_rect() {
    fn view(_: &(), cx: &mut Cx<()>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        el().w_full().h_full()
            .child(
                // Earlier row with a visible "face" — must NOT steal a hidden child's fallback.
                el().key("row-1").pin(Some(20.0), Some(20.0), None, None)
                    .child(el().key("face").size(20.0, 20.0)),
            )
            .child(
                el().key("missing").size(24.0, 24.0).pin(Some(60.0), Some(80.0), None, None)
                    .help("Missing").help_anchor("does-not-exist"),
            )
            .child(
                el().key("zero").size(24.0, 24.0).pin(Some(120.0), Some(80.0), None, None)
                    .help("Zero").help_anchor("face")
                    .child(el().key("face").size(0.0, 0.0)),
            )
            .child(
                el().key("cleared").size(24.0, 24.0).pin(Some(180.0), Some(80.0), None, None)
                    .help("Cleared").help_anchor("row-1/face").help_anchor(""),
            )
    }

    let mut rt = Runtime::new((), view, (320.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);

    for (key, expected_text) in [("missing", "Missing"), ("zero", "Zero"), ("cleared", "Cleared")] {
        let own = rt.drawn_box(node_idx(&rt, key));
        rt.pointer_move((own[0] + own[2]) * 0.5, (own[1] + own[3]) * 0.5);
        rt.frame(1.0 / 60.0);
        rt.frame(rt.help_delay + 0.1);
        let (text, tip) = rt.help_tooltip().unwrap_or_else(|| panic!("tooltip for {key}"));
        assert_eq!(text, expected_text);
        assert!((tip[1] - (own[3] + 6.0)).abs() < 0.01,
            "{key} must fall back to its own rect ({own:?}), got {tip:?}");
        rt.pointer_move(0.0, 0.0);
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn el_help_anchor_updates_cleanly_across_memo_reuse() {
    struct S { anchor: Option<&'static str>, unrelated: u32 }

    fn view(s: &S, cx: &mut Cx<S>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        // Memo inputs stay constant so changing .help_anchor(...) on the memo root exercises
        // same_el_cold in memo reuse.
        let mut item = crate::memo("trigger", (), || el().size(24.0, 24.0).help("Memo tip"));
        if let Some(a) = s.anchor { item = item.help_anchor(a); }
        el().w_full().h_full()
            .child(el().pin(Some(40.0), Some(40.0), None, None).child(item))
            .child(el().key("anchor-a").size(20.0, 20.0).pin(Some(40.0), Some(100.0), None, None))
            .child(el().key("anchor-b").size(20.0, 20.0).pin(Some(40.0), Some(150.0), None, None))
            .child(el().key("tick").size(10.0, 10.0).opacity(if s.unrelated.is_multiple_of(2) { 1.0 } else { 0.9 }))
    }

    let mut rt = Runtime::new(S { anchor: Some("anchor-a"), unrelated: 0 }, view, (280.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let own = rt.drawn_box(node_idx(&rt, "trigger"));
    let a = rt.drawn_box(node_idx(&rt, "anchor-a"));
    let b = rt.drawn_box(node_idx(&rt, "anchor-b"));

    // Unrelated commit reuses memo and preserves anchor-a.
    rt.state.unrelated += 1;
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    rt.pointer_move(52.0, 52.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (_, tip) = rt.help_tooltip().expect("memo tooltip opens");
    assert!((tip[1] - (a[3] + 6.0)).abs() < 0.01, "reused memo keeps anchor-a ({a:?}): {tip:?}");

    // Changing help_anchor from anchor-a to anchor-b invalidates memo reuse and moves tooltip.
    rt.state.anchor = Some("anchor-b");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (_, tip) = rt.help_tooltip().expect("tooltip stays open on anchor change");
    assert!((tip[1] - (b[3] + 6.0)).abs() < 0.01, "updated memo moves tooltip to anchor-b ({b:?}): {tip:?}");

    // Clearing help_anchor back to None restores own rect anchoring.
    rt.state.anchor = None;
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (_, tip) = rt.help_tooltip().expect("tooltip stays open on anchor clear");
    assert!((tip[1] - (own[3] + 6.0)).abs() < 0.01, "cleared help_anchor restores own rect ({own:?}): {tip:?}");
}

#[test]
fn unset_help_anchor_preserves_own_rect_and_link_help_anchor() {
    fn view(_: &(), cx: &mut Cx<()>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        el().w_full().h_full()
            .child(
                // Unset help_anchor: tooltip anchors to the 24x24 hit box itself, NOT its 20x20 child.
                el().key("plain").size(24.0, 24.0).pin(Some(40.0), Some(40.0), None, None)
                    .items_center().justify_center()
                    .help("Plain tip")
                    .child(el().key("face").size(20.0, 20.0)),
            )
            .child(
                el().key("other").size(20.0, 20.0).pin(Some(200.0), Some(150.0), None, None),
            )
            .child(
                // A link's own help keeps anchoring to the link box even if the text carries help_anchor.
                crate::text("read docs here")
                    .key("rich").pin(Some(40.0), Some(100.0), None, None)
                    .font(crate::TextStyle::new(16.0, 400.0))
                    .link(crate::Link::new(5..9, "docs").help("Open docs"))
                    .on_link(|_: &mut (), _, _| {})
                    .help("Paragraph tip")
                    .help_anchor("other"),
            )
    }

    let mut rt = Runtime::new((), view, (320.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let plain = rt.drawn_box(node_idx(&rt, "plain"));
    rt.pointer_move(52.0, 52.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (text, tip) = rt.help_tooltip().expect("plain tooltip");
    assert_eq!(text, "Plain tip");
    assert!((tip[1] - (plain[3] + 6.0)).abs() < 0.01,
        "without help_anchor, tooltip still anchors to element's own rect ({plain:?}), got {tip:?}");

    // Hover the link inside "rich": link tooltip anchors to the link box, not "other".
    let rich_i = node_idx(&rt, "rich");
    let link_box = rt.link_boxes(rich_i, rt.drawn_box(rich_i))[0].1;
    rt.pointer_move(0.0, 0.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_move((link_box[0] + link_box[2]) * 0.5, (link_box[1] + link_box[3]) * 0.5);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    let (text, tip) = rt.help_tooltip().expect("link tooltip");
    assert_eq!(text, "Open docs");
    assert!((tip[1] - (link_box[3] + 6.0)).abs() < 0.01,
        "link help still anchors to its link box ({link_box:?}), not parent help_anchor: {tip:?}");
}

#[test]
fn el_help_at_pointer_places_the_tooltip_where_the_pointer_rests() {
    fn view(text: &&'static str, cx: &mut Cx<&'static str>) -> El {
        cx.help_look(HelpLook::system(true).gap(6.0).arrow(0.0).fade(0.0, 0.0, 1.0));
        el().key("page").w_full().h_full().help(*text).help_at_pointer()
    }
    fn rest(rt: &mut Runtime<&'static str>, x: f32, y: f32) -> [f32; 4] {
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(rt.help_delay + 0.1);
        rt.help_tooltip().expect("the tooltip opens").1
    }

    let mut rt = Runtime::new("First", view, (320.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let tip = rest(&mut rt, 160.0, 40.0);
    assert!((tip[0] + tip[2] / 2.0 - 160.0).abs() < 1.0, "centred under the pointer: {tip:?}");
    assert!((tip[1] - 62.0).abs() < 1.0, "clear of the pointer: {tip:?}");

    // It stays put while the pointer moves over the same thing.
    rt.pointer_move(200.0, 50.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.help_tooltip().unwrap().1, tip);

    // Other text is another thing: that tooltip closes, and the next waits for the pointer to rest.
    rt.update(|text, _| *text = "Second");
    rt.frame(1.0 / 60.0);
    assert!(rt.help_tooltip().is_none());
    let tip = rest(&mut rt, 200.0, 90.0);
    assert_eq!(rt.help_tooltip().unwrap().0, "Second");
    assert!((tip[1] - 112.0).abs() < 1.0, "{tip:?}");

    // A key hides it, and new text shows again without the pointer leaving the element.
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(1.0);
    assert!(rt.help_tooltip().is_none());
    rt.update(|text, _| *text = "Third");

    // At the edges it stays inside the window, over the pointer where there is no room below.
    let tip = rest(&mut rt, 319.0, 235.0);
    assert!(tip[0] + tip[2] <= 316.0 && tip[1] + tip[3] <= 235.0, "{tip:?}");
}

#[test]
fn pointer_titles_wrap_and_draw_only_the_lines_that_fit_the_window() {
    for title in ["W".repeat(256), "word ".repeat(128)] {
        let mut rt = Runtime::new(
            title,
            |text, _| el().w_full().h_full().help(text.as_str()).help_at_pointer(),
            (140.0, 85.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        rt.pointer_move(139.0, 84.0);
        rt.frame(0.01);
        rt.frame(rt.help_delay + 0.1);
        let (_, [x, y, w, h]) = rt.help_tooltip().expect("the pointer title opens");
        assert!(x >= 4.0 && x + w <= 136.0 && y >= 4.0 && y + h <= 81.0);
        let mut glyphs = rt.instances.iter().filter(|i| i.params[1] == crate::render::KIND_GLYPH);
        let first = glyphs.next().expect("visible title text");
        let last = glyphs.next_back().expect("the rest of the visible title");
        assert!(last.rect[1] > first.rect[1] + 16.0, "the title wraps");
        assert!(last.rect[1] < (y + h) * 2.0, "hidden lines emit no glyphs");
    }
}

#[test]
fn returning_to_a_page_keeps_only_the_dismissed_pointer_title_hidden() {
    let mut rt = Runtime::new(
        "First",
        |text, _| el().w_full().h_full().help(*text).help_at_pointer(),
        (320.0, 240.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.pointer_move(100.0, 40.0);
    rt.frame(0.01);
    rt.frame(rt.help_delay + 0.1);
    assert_eq!(rt.help_tooltip().map(|(t, _)| t), Some("First"));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });

    for (title, expected) in [("First", None), ("Second", Some("Second"))] {
        rt.pointer_leave();
        rt.update(|text, _| *text = title);
        rt.frame(0.01);
        rt.pointer_move(100.0, 40.0);
        rt.frame(0.01);
        assert!(rt.help_tooltip().is_none());
        rt.frame(rt.help_delay + 0.1);
        assert_eq!(rt.help_tooltip().map(|(t, _)| t), expected);
    }
}

#[test]
fn a_drag_onto_other_help_at_pointer_text_opens_its_tooltip_only_once_it_ends() {
    fn view(text: &&'static str, _: &mut Cx<&'static str>) -> El {
        el().w_full().h_full().help(*text).help_at_pointer().on_drag(|_: &mut &'static str, _, _| {})
    }
    let mut rt = Runtime::new("First", view, (320.0, 240.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.pointer_move(100.0, 40.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(100.0, 40.0);
    rt.pointer_move(160.0, 40.0);
    rt.update(|text, _| *text = "Second");
    for _ in 0..3 {
        rt.frame(rt.help_delay + 0.1);
        assert!(rt.help_tooltip().is_none(), "no tooltip while dragging");
    }
    rt.pointer_up(160.0, 40.0);
    rt.frame(1.0 / 60.0);
    rt.frame(rt.help_delay + 0.1);
    assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some("Second"));
}
