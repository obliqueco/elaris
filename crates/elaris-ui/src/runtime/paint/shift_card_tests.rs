//! Scrolling rounded cards and rows with hidden hover buttons: both copy, and copy exactly.

use crate::{Color, Cx, El, Env, GesturePhase, Runtime, ScrollSpec, TextStyle, WheelEvent, col, el, row, text};

const SIZE: (f32, f32) = (400.0, 500.0);
const NESTED: usize = 20;

#[derive(Clone, Copy, Default)]
struct Page {
    /// A hover group around the scroll area, which stays put.
    grouped: bool,
    /// Rows aren't hover groups, so what cuts their hidden ones is further out.
    plain_rows: bool,
    /// Cards beside each other, scrolled sideways.
    sideways: bool,
    /// Soft edges on the scroll area.
    faded: bool,
    /// The scroll area reaches past the bottom of the window.
    tall: bool,
    /// Rows with tooltips, drop targets and native input regions, and one of the last outside.
    noted: bool,
    /// Bare cards whose rounded clip cuts a press area, a tooltip or a drop target, in place
    /// of the cards.
    overhang: bool,
    /// Cards that paint nothing themselves, so that a soft edge gives them no layer.
    unfilled: bool,
    /// Cut labels along the edge of a still rounded clip, in place of the cards.
    edge_labels: bool,
    /// Cut labels about a pixel from their cards' corners, in place of the cards.
    corner_labels: bool,
    /// Lists that scroll inside the scroll area, in place of the cards.
    nested: bool,
    /// Rows with a square clip each, many of them out of sight, in place of the cards.
    clipped_rows: bool,
    /// Rows that fade as one: two that keep a layer, and one whose draws keep clear.
    faded_rows: bool,
}

fn grey(v: f32) -> Color {
    Color { r: v, g: v, b: v, a: 1.0 }
}

fn label(content: String) -> El {
    text(content).font(TextStyle::new(12.0, 400.0)).color(Color::WHITE)
}

/// Rounded cards that hold nothing but what their clip cuts: a press area and a tooltip reach
/// out of the top of a card, or a drop target out of the bottom.
fn cut_cards() -> El {
    let cards = (0..24).fold(col().w_full().px(12.0).py(8.0).gap(9.5), |cards, at| {
        let out = |x: f32, y: f32| el().absolute(x, y).size(20.0, 12.0).fill(grey(0.8));
        // What no hit holds back still copies, as its card repaints.
        let inside = el().absolute(20.0, 30.0).size(60.0, 12.0).fill(grey(0.5));
        let card = el().w_full().h(80.0).fill(grey(0.2)).clip_rounded(10.0).child(inside);
        cards.child(match at % 3 {
            0 => card.child(out(150.0, -6.0).on_press(|_: &mut Page| {})),
            1 => card.child(out(180.0, -6.0).help("cut by the card")),
            _ => card.child(out(210.0, 74.0).on_drop_files(|_: &mut Page, _, _| {})),
        })
    });
    let scroll = col().key("scroll").size(SIZE.0, SIZE.1).scroll(ScrollSpec { stick_bottom: false }).child(cards);
    el().size(SIZE.0, SIZE.1).clip_rounded(14.0).child(scroll)
}

/// A rounded clip that stays still, with corners taller than the rows whose cut labels scroll
/// into them.
fn edge_labels() -> El {
    let rows = (0..90).fold(col().w_full(), |rows, at| {
        let cut = label(format!("row {at} of a list too long to fit")).truncate_fade().w(60.0);
        rows.child(row().w_full().h(20.0).child(cut))
    });
    let scroll = col().key("scroll").size(SIZE.0, SIZE.1).scroll(ScrollSpec { stick_bottom: false }).child(rows);
    el().size(SIZE.0, SIZE.1).clip_rounded(64.0).child(scroll)
}

/// Small cards whose faded labels sit a shade inside or outside what their corners leave clear,
/// each a fraction of a point from the next.
fn corner_labels() -> El {
    let card = |at: usize| {
        let cut = label("a faded label longer than its card".into()).truncate_fade().w(60.0);
        let cut = cut.absolute(3.0 + (at % 8) as f32 * 0.375, 6.0 + (at / 8) as f32 * 0.25);
        el().size(133.0, 33.0).fill(grey(0.2)).clip_corners([10.0, 4.0, 10.0, 4.0]).child(cut)
    };
    let rows = (0..48).fold(col().w_full().py(8.3).gap(2.3), |rows, at| {
        rows.child(row().gap(5.7).child(card(2 * at)).child(card(2 * at + 1)))
    });
    col().key("scroll").size(SIZE.0, SIZE.1).scroll(ScrollSpec { stick_bottom: false }).child(rows)
}

/// A small rounded scroll area of clipped rows, each with a filled box that holds another.
fn clipped_rows() -> El {
    let rows = (0..60).fold(col().w_full(), |rows, _| {
        let filled = el().size(20.0, 8.0).fill(grey(0.4)).child(el().size(4.0, 4.0).fill(grey(0.8)));
        rows.child(el().w_full().h(24.0).clip_soft(0.0).child(filled))
    });
    let scroll = col().key("scroll").size(200.0, 200.0).scroll(ScrollSpec { stick_bottom: false }).child(rows);
    el().size(200.0, 200.0).clip_rounded(8.0).child(scroll)
}

/// Lists that scroll inside one that scrolls: a row moves by both, and what cuts it by one.
fn nested_lists() -> El {
    let list = |at: usize| {
        let rows = (0..30).fold(col().w_full(), |rows, line| {
            let button = el().size(40.0, 14.0).fill(grey(0.6)).on_press(|_: &mut Page| {});
            let cut = label(format!("row {line} of a list inside a list")).truncate().w(90.0);
            rows.child(row().w_full().h(20.0).gap(6.0).center_y().child(button).child(cut))
        });
        col().key(format!("inner-{at}")).size(300.0, 110.0).scroll(ScrollSpec { stick_bottom: false }).child(rows)
    };
    let lists = (0..NESTED).fold(col().w_full().gap(8.0), |lists, at| lists.child(list(at)));
    col().key("scroll").size(SIZE.0, SIZE.1).scroll(ScrollSpec { stick_bottom: false }).child(lists)
}

/// Rounded cards of rows in a rounded scroll area, as in Settings. Each row holds a rounded key
/// cap and a button only its hover shows, as a tab does.
fn cards(page: &Page, _: &mut Cx<Page>) -> El {
    let page = *page;
    if page.overhang {
        return cut_cards();
    }
    if page.edge_labels {
        return edge_labels();
    }
    if page.corner_labels {
        return corner_labels();
    }
    if page.nested {
        return nested_lists();
    }
    if page.clipped_rows {
        return clipped_rows();
    }
    let line = |card: usize, line: usize| {
        let hidden = el().key("close").size(16.0, 16.0).fill(grey(0.6)).on_press(|_: &mut Page| {});
        // The cap overhangs the tile that rounds it, and has square and rounded clips of its own.
        let cap = el().absolute(-5.0, 0.0).size(34.0, 16.0).clip_rounded(8.0).child(el().size(12.0, 12.0).clip_rounded(0.0).child(label("K".into())));
        let tools = row().key("tools").hover_group().group_opacity(0.0, 1.0).child(hidden);
        let row = row()
            .key(format!("row-{line}"))
            .w_full()
            .h(30.0)
            .px(8.0)
            .gap(6.0)
            .center_y()
            .child(label(format!("a longer row {card}.{line}")).truncate().w(90.0));
        if page.faded_rows && line == 2 {
            return row.opacity(0.5).child(el().size(24.0, 16.0).fill(grey(0.4)));
        }
        let row = row
            .child(el().size(24.0, 16.0).radius(4.0).clip_rounded(4.0).fill(grey(0.4)).child(cap))
            .child(tools);
        let row = match (page.faded_rows, line) {
            (true, 0) => row.opacity(0.5),
            (true, _) => row.layer_opacity(0.6).fill(grey(0.3)),
            _ => row,
        };
        let row = match (page.noted, line) {
            (true, 0) => row.on_drop_files(|_: &mut Page, _, _| {}),
            (true, 1) => row.help("a row"),
            (true, _) if card.is_multiple_of(4) => row.child(el().key("native").size(8.0, 8.0).hit()),
            _ => row,
        };
        if page.plain_rows { row } else { row.hover_group() }
    };
    let mut content = if page.sideways { row() } else { col().w_full() }.px(12.0).py(8.0).gap(9.5);
    for index in 0..24 {
        let card = col().key(format!("card-{index}")).radius(10.0);
        let card = if page.unfilled { card } else { card.fill(grey(0.2)).border(1.0, grey(0.5)) };
        let card = if page.sideways { card.w(170.0) } else { card.w_full() };
        let card = match index % 3 {
            0 => card.clip_rounded(10.0),
            1 => card.clip_rounded(10.0).continuous_corners(),
            _ => card.clip_corners([10.0, 4.0, 10.0, 4.0]),
        };
        content = content.child((0..3).fold(card, |rows, at| rows.child(line(index, at))));
        if index % 6 == 2 {
            // A closed section: what it hides starts a point below its edge.
            let hidden = el().key("under").absolute(10.0, 41.0).size(50.0, 10.0).fill(grey(0.7));
            content = content.child(el().key(format!("shut-{index}")).size(150.0, 40.0).fill(grey(0.3)).clip_rounded(10.0).child(hidden));
        }
        if index == 14 {
            // Nothing of its own to draw, and taller than the window.
            let rows = (0..30).map(|at| el().h(20.0).child(label(format!("plain {at}"))));
            content = content.child(rows.fold(col().key("bare").w(150.0).clip_rounded(10.0), |bare, row| bare.child(row)));
        }
    }
    let height = if page.tall { SIZE.1 + 400.0 } else { SIZE.1 };
    let scroll = if page.sideways { row() } else { col() }.key("scroll").size(SIZE.0, height);
    let scroll = if page.sideways { scroll.scroll_x() } else { scroll.scroll(ScrollSpec { stick_bottom: false }) };
    let scroll = if page.faded { scroll.scroll_edge_fade(24.0) } else { scroll }.child(content);
    let outer = if page.grouped { col().hover_group() } else { col() };
    let outer = outer.child(if page.tall {
        el().absolute(0.0, 0.0).child(scroll)
    } else {
        el().size(SIZE.0, SIZE.1).clip_rounded(14.0).child(scroll)
    });
    if page.noted { outer.child(el().key("still").absolute(2.0, 2.0).size(12.0, 12.0).hit()) } else { outer }
}

fn assert_same(copy: &Runtime<Page>, fresh: &Runtime<Page>, at: &str) {
    // A page that can't scroll would compare a still frame with itself.
    assert!(fresh.scroll.scrolls.values().any(|s| s.max.max(s.x.max) > 1000.0), "{at}: nothing to scroll");
    assert_eq!(fresh.core().differs_from(&copy.core().painted()), None, "{at}");
}

/// A runtime that copies what it can and one that paints everything, at rest.
fn both(page: Page, scale: f32) -> [Runtime<Page>; 2] {
    let mut both = [(); 2].map(|_| {
        let mut rt = Runtime::new(page, cards, SIZE, Env::new(true, scale));
        rt.set_trackpad_momentum(true);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        rt
    });
    both[0].paint.keep.force_copy = true;
    both
}

/// Does `input` to both runtimes, paints a frame of each and compares them.
fn step_both(rts: &mut [Runtime<Page>; 2], input: impl Fn(&mut Runtime<Page>), at: &str) {
    rts.iter_mut().for_each(&input);
    let [copy, fresh] = rts;
    copy.frame(1.0 / 60.0);
    fresh.paint.keep.off_once = true;
    fresh.frame(1.0 / 60.0);
    assert_same(copy, fresh, at);
}

/// Scrolls a copying and a repainting runtime alike, and returns how many nodes each frame after
/// the first copied, in tenths of them all. Some of them must have been drawn from a copy.
fn scroll_both(page: Page, scale: f32, steps: impl Iterator<Item = f32>) -> Vec<usize> {
    let (copied, scrolled) = scroll_and_count(page, scale, steps);
    assert!(scrolled > 0, "scale {scale}: no scroll was drawn from a copy");
    copied
}

/// `scroll_both`, with how many nodes in sight a scroll drew from copies.
fn scroll_and_count(page: Page, scale: f32, steps: impl Iterator<Item = f32>) -> (Vec<usize>, usize) {
    let mut rts = both(page, scale);
    let (mut copied, mut scrolled) = (Vec::new(), 0);
    for (step, to) in steps.enumerate() {
        let (x, y) = if page.sideways { (to, 0.0) } else { (0.0, to) };
        step_both(&mut rts, |rt| scroll_to(rt, x, y), &format!("scale {scale}, step {step} to {to}"));
        copied.push(rts[0].paint.keep.last_kept * 10 / rts[0].tree.nodes.len());
        scrolled += rts[0].paint.keep.last_shifted;
    }
    (copied.split_off(1), scrolled)
}

fn scroll_to(rt: &mut Runtime<Page>, x: f32, y: f32) {
    rt.update_if(|_, tx| {
        tx.scroll_to_instant("scroll", x, y);
        false
    });
}

/// Down and back up again, `by` points a frame.
fn there_and_back(from: f32, by: f32) -> impl Iterator<Item = f32> {
    (0..60).map(move |step| from + by * (if step < 30 { step } else { 60 - step }) as f32)
}

fn assert_copies(copied: &[usize], tenths: usize, what: &str) {
    assert!(copied.iter().all(|&least| least >= tenths), "{what}: copied only {copied:?} tenths");
}

#[test]
fn rounded_cards_copy_as_they_scroll() {
    // A trackpad scrolls by parts of a pixel. Cards at the edges repaint; so do the boxes of
    // those between when hits and clips round apart, but not what they hold.
    for (scale, by) in [(1.0, 9.0), (2.0, 9.0), (2.0, 3.640625)] {
        let copied = scroll_both(Page::default(), scale, there_and_back(700.0, by));
        assert_copies(&copied, 8, &format!("scale {scale} by {by}"));
    }
}

#[test]
fn cards_match_at_fractional_display_scales() {
    for scale in [1.25, 4.0 / 3.0, 1.5] {
        for by in [9.0, 3.640625] {
            let copied = scroll_both(Page::default(), scale, (0..40).map(|step| 700.0 + by * step as f32));
            assert_copies(&copied, 5, &format!("scale {scale} by {by}"));
        }
    }
}

#[test]
fn faded_rows_match_as_their_cards_scroll() {
    let page = Page { faded_rows: true, ..Page::default() };
    for (scale, by, least) in [(1.0, 9.0, 8), (2.0, 9.0, 8), (2.0, 3.640625, 8), (1.25, 9.0, 5), (1.5, 3.640625, 5)] {
        let copied = scroll_both(page, scale, there_and_back(700.0, by));
        assert_copies(&copied, least, &format!("scale {scale} by {by}"));
    }
    for page in [Page { faded: true, ..page }, Page { grouped: true, plain_rows: true, ..page }, Page { sideways: true, ..page }] {
        scroll_both(page, 2.0, there_and_back(700.0, 9.0));
    }
}

#[test]
fn a_jump_past_the_cards_repaints_them_right() {
    let jumps = [0.0, 1200.0, 40.0, 41.0, 1600.0, 1590.0, 300.0, 1100.0, 0.0];
    let copied = scroll_both(Page::default(), 2.0, jumps.into_iter());
    assert!(copied[2] >= 8 && copied[4] >= 8, "small steps between jumps copy: {copied:?}");
}

#[test]
fn a_still_hover_group_outside_cuts_hidden_ones_right() {
    let steps = || (0..40).map(|step| 11.0 * step as f32);
    let copied = scroll_both(Page { grouped: true, ..Page::default() }, 2.0, steps());
    assert_copies(&copied, 8, "each row cuts its own");
    let copied = scroll_both(Page { grouped: true, plain_rows: true, ..Page::default() }, 2.0, steps());
    assert_copies(&copied, 2, "the page cuts them");
}

#[test]
fn rounded_cards_copy_as_they_scroll_sideways() {
    for by in [9.0, 3.640625] {
        let copied = scroll_both(Page { sideways: true, ..Page::default() }, 2.0, there_and_back(700.0, by));
        assert_copies(&copied, 8, &format!("by {by}"));
    }
}

#[test]
fn cards_match_under_soft_edges_and_past_the_window() {
    for by in [9.0, 3.640625] {
        for page in [Page { faded: true, ..Page::default() }, Page { tall: true, ..Page::default() }] {
            let (copied, scrolled) = scroll_and_count(page, 2.0, there_and_back(700.0, by));
            assert_copies(&copied, 6, &format!("faded {}, by {by}", page.faded));
            // Under a soft edge a card's rows repaint once its clip moves, and by parts of a
            // pixel only cards out of sight copy.
            assert!(scrolled > 0 || (page.faded && by.fract() != 0.0), "faded {}, by {by}", page.faded);
        }
    }
}

#[test]
fn what_a_cards_clip_cuts_keeps_its_rect_through_parts_of_a_pixel() {
    for scale in [1.0, 2.0] {
        scroll_both(Page { overhang: true, ..Page::default() }, scale, there_and_back(700.0, 3.640625));
    }
}

#[test]
fn a_card_that_moves_under_a_soft_edge_packs_its_rows_fades_again() {
    for by in [3.0, 9.0] {
        scroll_both(Page { faded: true, unfilled: true, ..Page::default() }, 2.0, there_and_back(700.0, by));
    }
}

#[test]
fn rows_whose_clip_moves_less_than_they_do_are_painted_again() {
    for scale in [1.0, 2.0] {
        let mut rts = both(Page { nested: true, ..Page::default() }, scale);
        let mut copied = [0; 2];
        for step in 1..40u8 {
            // Every frame scrolls the inner lists, and every other the outer one with them.
            let (outer, inner) = (300.0 + 3.0 * f32::from(step / 2), 40.0 + 2.0 * f32::from(step));
            let scroll = |rt: &mut Runtime<Page>| {
                rt.update_if(|_, tx| {
                    tx.scroll_to_instant("scroll", 0.0, outer);
                    (0..NESTED).for_each(|at| tx.scroll_to_instant(format!("inner-{at}"), 0.0, inner));
                    false
                });
            };
            step_both(&mut rts, scroll, &format!("scale {scale}, step {step}"));
            copied[usize::from(step % 2 == 0)] += rts[0].paint.keep.last_shifted;
        }
        let [alone, together] = copied;
        assert!(alone > 0 && together == 0, "scale {scale}: {alone} copied as the inner lists scroll, {together} as both do");
    }
}

#[test]
fn a_cut_label_that_scrolls_into_a_still_corner_gets_its_layer() {
    for scale in [1.0, 2.0] {
        scroll_both(Page { edge_labels: true, ..Page::default() }, scale, there_and_back(200.0, 3.0));
    }
}

#[test]
fn a_cut_label_close_to_its_cards_corner_matches_through_parts_of_a_pixel() {
    for scale in [1.0, 1.25, 2.0] {
        scroll_both(Page { corner_labels: true, ..Page::default() }, scale, (0..120).map(|step| 100.0 + 0.265625 * step as f32));
    }
}

#[test]
fn a_node_out_of_sight_may_hand_down_what_only_a_paint_resets() {
    for scale in [1.0, 1.25, 2.0] {
        let mut rt = Runtime::new(Page { clipped_rows: true, ..Page::default() }, cards, SIZE, Env::new(true, scale));
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        // A test build panics on a copy that the check says differs.
        for step in 1..60 {
            rt.update_if(|_, tx| {
                tx.scroll_to_instant("scroll", 0.0, 2.0 * step as f32);
                false
            });
            rt.frame(1.0 / 60.0);
            assert!(rt.paint.keep.last_kept > 0, "scale {scale}, step {step}: nothing was checked");
        }
        assert_eq!(rt.paint.keep.verify_mismatches, 0, "scale {scale}");
    }
}

#[test]
fn a_wrong_clip_handed_down_by_a_copy_is_caught() {
    for scale in [2.0, 1.25] {
        let mut rt = Runtime::new(Page::default(), cards, SIZE, Env::new(true, scale));
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        rt.paint.keep.allow_check_mismatch = true;
        let scroll = |rt: &mut Runtime<Page>, to: f32| {
            rt.update_if(|_, tx| {
                tx.scroll_to_instant("scroll", 0.0, to);
                false
            });
            rt.frame(1.0 / 60.0);
        };
        scroll(&mut rt, 9.0);
        scroll(&mut rt, 18.0);
        assert_eq!(rt.paint.keep.verify_mismatches, 0, "scale {scale}: an honest copy");
        // The next paint copies from what each node last inherited: spoil that for every leaf.
        let count = rt.tree.nodes.len();
        for i in 0..count {
            if rt.tree.nodes.get(i + 1).is_none_or(|next| next.parent != Some(i)) {
                rt.paint.inh_scratch[i].clip[0] += 1.0;
            }
        }
        scroll(&mut rt, 27.0);
        assert!(rt.paint.keep.verify_mismatches > 0, "scale {scale}: the wrong clip went unnoticed");
    }
}

/// Part of a two-finger swipe on a trackpad, where the pointer rests.
fn swipe(rt: &mut Runtime<Page>, dy: f32, phase: GesturePhase) {
    rt.wheel_event(WheelEvent::new(0.0, dy).at(150.0, 200.0).phase(phase).precise(true));
}

/// Where the element `key` is drawn, as `[x, y, w, h]` in points.
fn rect_of(rt: &Runtime<Page>, key: &str) -> [f32; 4] {
    let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
    [r[0], r[1], r[2], r[3]]
}

#[test]
fn copies_match_while_a_wheel_and_a_trackpad_pull_past_both_ends() {
    for (scale, faded_rows) in [(1.0, false), (1.25, false), (2.0, false), (1.25, true), (2.0, true)] {
        let mut rts = both(Page { noted: true, faded_rows, ..Page::default() }, scale);
        for rt in &mut rts {
            rt.core_mut().scroll.trackpad_elastic = true;
        }
        step_both(&mut rts, |rt| rt.pointer_move(150.0, 200.0), "the pointer comes to rest");
        let (mut over_top, mut under_end, mut scrolled) = (false, false, 0);
        for (end, pull) in [(0.0, 1.0), (100_000.0, -1.0)] {
            step_both(&mut rts, |rt| scroll_to(rt, 0.0, end), &format!("scale {scale}, to {end}"));
            for round in 0..2 {
                for step in 0..90 {
                    let at = format!("scale {scale}, pull {pull}, round {round}, step {step}");
                    step_both(&mut rts, |rt| match (round, step) {
                        // Notches of a mouse wheel, past the end and back.
                        (0, 0..6) => rt.wheel(150.0, 200.0, 60.0 * pull),
                        (0, 30..34) => rt.wheel(150.0, 200.0, -40.0 * pull),
                        // A swipe that stretches the edge and lets go.
                        (1, 0..16) => swipe(rt, 17.3 * pull, if step == 0 { GesturePhase::Began } else { GesturePhase::Moved }),
                        (1, 16) => swipe(rt, 0.0, GesturePhase::Ended),
                        _ => {}
                    }, &at);
                    scrolled += rts[0].paint.keep.last_shifted;
                    over_top |= pull > 0.0 && rect_of(&rts[0], "card-0")[1] > 9.0;
                    let last = rect_of(&rts[0], "card-23");
                    under_end |= pull < 0.0 && last[1] + last[3] < SIZE.1 - 9.0;
                }
            }
        }
        assert!(over_top && under_end, "scale {scale}: pulled past the top {over_top}, past the end {under_end}");
        assert!(scrolled > 0, "scale {scale}: no scroll was drawn from a copy");
    }
}

#[test]
fn copies_match_through_a_seeded_walk() {
    const SEED: u64 = 0x5ca1_ab1e_0dd5;
    for (scale, faded_rows) in [(1.0, false), (1.25, false), (2.0, false), (1.0, true), (1.25, true), (2.0, true)] {
        let mut rts = both(Page { noted: true, faded_rows, ..Page::default() }, scale);
        let mut state = SEED;
        let mut random = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let (mut scrolled, mut swiping) = (0, false);
        for step in 0..320 {
            let at = format!("seed {SEED:#x}, scale {scale}, faded {faded_rows}, step {step}");
            let kind = random(16);
            let by = random(1200) as f32 / 8.0 - 75.0;
            let (x, y) = (random(SIZE.0 as u64) as f32, random(SIZE.1 as u64) as f32);
            let began = kind == 9 && !swiping;
            let ended = kind == 10 && swiping;
            swiping = (swiping || began) && !ended;
            let jump = random(1800) as f32 + random(4) as f32 * 0.25;
            step_both(&mut rts, |rt| match kind {
                0 => rt.pointer_move(x, y),
                1 => rt.pointer_leave(),
                2..=4 => rt.wheel(150.0, 200.0, by),
                5 => scroll_to(rt, 0.0, jump),
                9 if began => rt.wheel_began(),
                10 if ended => rt.wheel_ended(),
                11..=14 => rt.wheel_xy(150.0, 200.0, 0.0, by / 4.0),
                _ => {}
            }, &at);
            scrolled += rts[0].paint.keep.last_shifted;
        }
        assert!(scrolled > 0, "seed {SEED:#x}, scale {scale}: no scroll was drawn from a copy");
    }
}

#[test]
fn a_frame_drawn_from_copies_is_checked_against_a_full_paint() {
    let mut rt = Runtime::new(Page::default(), cards, SIZE, Env::new(true, 1.25));
    rt.set_paint_copies(true);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    scroll_to(&mut rt, 0.0, 700.0);
    rt.frame(1.0 / 60.0);
    scroll_to(&mut rt, 0.0, 709.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.painted_scrolled_copies() > 0, "no scroll was drawn from a copy");
    assert_eq!(rt.check_painted_copies(), None);
    scroll_to(&mut rt, 0.0, 718.0);
    rt.frame(1.0 / 60.0);
    rt.instances[0].rect[0] += 1.0;
    let found = rt.check_painted_copies().expect("a moved instance went unnoticed");
    assert!(found.starts_with("an instance"), "{found}");
    // The full paint the check made holds back nothing from the next frame.
    scroll_to(&mut rt, 0.0, 727.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.painted_scrolled_copies() > 0, "the frame after a check copied nothing");
    // A hit is named by its node, not by the node at its place in the list.
    let (id, _) = rt.hit.hits[0];
    rt.hit.hits[0].1[0] += 1.0;
    let found = rt.check_painted_copies().expect("a moved hit went unnoticed");
    let path = &rt.tree.nodes[rt.tree.node_index[&id]].path;
    assert!(found.starts_with(&format!("hits 0 ({path})")), "{found}, not {path}");
}

#[test]
fn a_paint_with_a_raised_element_says_it_copied_nothing() {
    fn view(raised: &bool, _: &mut Cx<bool>) -> El {
        let rows = (0..80).fold(col().w_full(), |rows, at| rows.child(el().h(20.0).child(label(format!("row {at}")))));
        let scroll = col().key("scroll").size(SIZE.0, 300.0).scroll(ScrollSpec { stick_bottom: false }).child(rows);
        let over = el().size(10.0, 10.0).fill(grey(0.5));
        col().child(scroll).child(if *raised { over.raise() } else { over })
    }
    let mut rt = Runtime::new(false, view, SIZE, Env::new(true, 2.0));
    rt.set_paint_copies(true);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let scroll = |rt: &mut Runtime<bool>, to: f32| {
        rt.update_if(|_, tx| {
            tx.scroll_to_instant("scroll", 0.0, to);
            false
        });
        rt.frame(1.0 / 60.0);
    };
    scroll(&mut rt, 9.0);
    assert!(rt.painted_scrolled_copies() > 0, "no scroll was drawn from a copy");
    rt.update_if(|raised, _| {
        *raised = true;
        true
    });
    scroll(&mut rt, 18.0);
    assert_eq!(rt.painted_scrolled_copies(), 0);
}

#[test]
fn a_copy_of_rows_out_of_sight_passes_the_full_paint_check() {
    for scale in [1.0, 1.25, 2.0] {
        scroll_both(Page { clipped_rows: true, ..Page::default() }, scale, (0..60).map(|step| 2.0 * step as f32));
    }
}
