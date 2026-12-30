use elaris_ui::{Cx, El, Env, Runtime};
use elaris_ui_kit::{Kit, SegmentedControl, Select, SelectAppearance};

/// A kit that sizes segments to their labels (`Kit::segments_fit_labels`).
fn fitting() -> Kit {
    let mut k = Kit::neutral(true);
    k.segments_fit_labels = true;
    k
}

fn rect(rt: &Runtime<usize>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no {key}")).rect
}

fn fitted(selected: &usize, _: &mut Cx<usize>) -> El {
    elaris_ui::row().child(
        SegmentedControl::new(&["A", "Much longer label", "日本語"], Some(*selected))
            .fit()
            .build(&Kit::neutral(true))
            .key("seg"),
    )
}

#[test]
fn fitted_segments_share_the_widest_labels_width_and_the_indicator_slides_between_them() {
    let mut rt = Runtime::new(0usize, fitted, (600.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let widths: Vec<f32> = (0..3).map(|i| rect(&rt, &format!("segment{i}"))[2]).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01), "equal segments: {widths:?}");
    let label = rt
        .elements()
        .into_iter()
        .filter(|e| e.text.as_deref() == Some("Much longer label"))
        .map(|e| e.rect[2])
        .next()
        .unwrap();
    assert!(widths[1] >= label + 24.0 - 0.01, "the widest label fits with its padding: {widths:?} vs {label}");
    assert!((rect(&rt, "seg")[2] - widths.iter().sum::<f32>()).abs() < 0.01);
    assert_eq!(rect(&rt, "indicator")[0], rect(&rt, "segment0")[0]);
    rt.state = 2;
    rt.invalidate();
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
    let (indicator, target) = (rect(&rt, "indicator"), rect(&rt, "segment2"));
    assert!((indicator[0] - target[0]).abs() < 0.01 && (indicator[2] - target[2]).abs() < 0.01);
}

fn translated(selected: &usize, _: &mut Cx<usize>) -> El {
    // One long word beside short ones, as a translation makes them: "Balanced" in Russian.
    elaris_ui::row().child(
        SegmentedControl::new(&["Без потерь", "Сбалансированное", "Максимум"], Some(*selected))
            .width(Some(392.0))
            .build(&fitting())
            .key("seg"),
    )
}

#[test]
fn a_long_label_takes_the_room_short_ones_leave_and_the_indicator_follows() {
    let k = fitting();
    let labels = ["Без потерь", "Сбалансированное", "Максимум"];
    assert!(SegmentedControl::new(&labels, None).width(Some(392.0)).labels_fit(&k));
    assert!(!SegmentedControl::new(&labels, None).width(Some(240.0)).labels_fit(&k), "too narrow for all three");
    let mut rt = Runtime::new(1usize, translated, (600.0, 100.0), Env::new(true, 1.0));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let els = rt.elements();
    for l in labels {
        let label = els.iter().find(|e| e.text.as_deref() == Some(l)).unwrap();
        assert!(!label.text_cut, "{l} reads whole: {:?}", label.rect);
    }
    let widths: Vec<f32> = (0..3).map(|i| rect(&rt, &format!("segment{i}"))[2]).collect();
    assert!(widths[1] > widths[0] && widths[1] > widths[2], "the long label's segment is the widest: {widths:?}");
    assert!((widths.iter().sum::<f32>() - 392.0).abs() < 0.05, "they fill the width: {widths:?}");
    let (indicator, target) = (rect(&rt, "indicator"), rect(&rt, "segment1"));
    assert!(
        (indicator[0] - target[0]).abs() < 0.05 && (indicator[2] - target[2]).abs() < 0.05,
        "{indicator:?} vs {target:?}"
    );
}

#[test]
fn labels_that_fit_equal_shares_keep_equal_segments() {
    fn view(_: &usize, _: &mut Cx<usize>) -> El {
        elaris_ui::row().child(
            SegmentedControl::new(&["A", "Longer", "C"], Some(0))
                .width(Some(300.0))
                .build(&Kit::neutral(true))
                .key("seg"),
        )
    }
    let mut rt = Runtime::new(0usize, view, (600.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let widths: Vec<f32> = (0..3).map(|i| rect(&rt, &format!("segment{i}"))[2]).collect();
    assert!(widths.iter().all(|w| (w - 100.0).abs() < 0.01), "equal: {widths:?}");
}

fn pickable(selected: &usize, _: &mut Cx<usize>) -> El {
    elaris_ui::row().child(
        SegmentedControl::new(&["Left", "Either", "Right"], Some(*selected))
            .fit()
            .on_pick(|s: &mut usize, i, _: &mut elaris_ui::Tx| *s = i)
            .build(&Kit::neutral(true))
            .key("seg"),
    )
}

fn hover(rt: &Runtime<usize>, key: &str) -> f32 {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap().hover
}

#[test]
fn an_unselected_segment_hovers_on_the_first_frame_and_fades_as_the_pointer_leaves() {
    let mut rt = Runtime::new(1usize, pickable, (600.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("segment0").unwrap();
    rt.pointer_move(x, y);
    rt.frame(1.0 / 120.0);
    assert_eq!(hover(&rt, "segment0"), 1.0, "the first frame under the pointer is fully hovered");
    let (x, y) = rt.find("segment1").unwrap();
    rt.pointer_move(x, y);
    rt.frame(1.0 / 120.0);
    let leaving = hover(&rt, "segment0");
    assert!(leaving > 0.0 && leaving < 1.0, "leaving fades: {leaving}");
    assert_eq!(hover(&rt, "segment1"), 0.0, "the selected segment stays as it is");
    rt.frame(0.5);
    assert_eq!(hover(&rt, "segment0"), 0.0);
}

fn field(_: &usize, _: &mut Cx<usize>) -> El {
    elaris_ui::row().child(
        Select::new::<&str>("model", &[])
            .appearance(SelectAppearance::Field)
            .width(200.0)
            .current(Some("Parakeet"))
            .open(true)
            .trigger(&Kit::neutral(true)),
    )
}

#[test]
fn a_select_trigger_is_the_closed_field_without_a_listbox() {
    let mut rt = Runtime::new(0usize, field, (400.0, 300.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(rect(&rt, "model-trigger")[2], 200.0);
    assert!(rt.elements().iter().all(|e| e.role != "listbox"), "open turns the chevron but builds no listbox");
}

#[test]
fn segments_render_icons_trailing_elements_and_tooltips_with_shortcuts() {
    use elaris_ui::el;
    use elaris_ui_kit::{Badge, glyphs};

    fn view(selected: &usize, _: &mut Cx<usize>) -> El {
        let k = Kit::neutral(true);
        elaris_ui::col()
            .gap(8.0)
            .child(
                SegmentedControl::new(&["Comments", "Checks", ""], Some(*selected))
                    .icons(&[Some(&glyphs::CHECK), None, Some(&glyphs::STAR)])
                    .icon(1, &glyphs::SPARKLE)
                    .trailing(0, Badge::new("3").build(&k).key("count"))
                    .trailing(1, el().key("dot").size(6.0, 6.0).radius(3.0).fill(k.c.danger.fg))
                    .help(0, "Review comments")
                    .shortcut(0, "cmd+1")
                    .shortcut(1, "F2")
                    .help(2, "Starred")
                    .shortcut(2, "cmd+3")
                    .fit()
                    .on_pick(|s: &mut usize, i, _| *s = i)
                    .build(&k)
                    .key("rich"),
            )
            .child(SegmentedControl::new(&["Plain", "Default"], Some(0)).build(&k).key("plain"))
    }

    let mut rt = Runtime::new(0usize, view, (640.0, 160.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    let find = |suffix: &str| els.iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
    let has = |suffix: &str| els.iter().any(|e| e.path.ends_with(suffix));

    // Icons rendered at 14pt on all three segments (via icons() and icon() override).
    for seg in ["rich/segment0/icon", "rich/segment1/icon", "rich/segment2/icon"] {
        let ic = find(seg);
        assert!((ic.rect[2] - 14.0).abs() < 0.01 && (ic.rect[3] - 14.0).abs() < 0.01, "{seg}: {:?}", ic.rect);
    }
    // Labels present for non-empty segments and omitted for icon-only segment.
    assert_eq!(find("rich/segment0/label").text.as_deref(), Some("Comments"));
    assert_eq!(find("rich/segment1/label").text.as_deref(), Some("Checks"));
    assert!(!has("rich/segment2/label"), "empty label omits text child for icon-only segment");
    // LTR child order inside segment 0: icon -> label -> trailing badge.
    let icon0 = find("rich/segment0/icon").rect;
    let label0 = find("rich/segment0/label").rect;
    let count0 = find("rich/segment0/count").rect;
    assert!(icon0[0] + icon0[2] < label0[0], "icon before label: {icon0:?} {label0:?}");
    assert!(label0[0] + label0[2] < count0[0], "label before trailing: {label0:?} {count0:?}");
    assert!((label0[0] - (icon0[0] + icon0[2]) - 6.0).abs() < 0.5, "6pt gap after icon");
    assert!((count0[0] - (label0[0] + label0[2]) - 6.0).abs() < 0.5, "6pt gap before trailing");
    assert!(has("rich/segment1/dot"), "trailing dot rendered on segment 1");

    // Tooltip text uses Button/IconButton compose_help formatting.
    let cmd1 = if cfg!(target_os = "macos") { "⌘1" } else { "Super+1" };
    let cmd3 = if cfg!(target_os = "macos") { "⌘3" } else { "Super+3" };
    assert_eq!(find("rich/segment0").help.as_deref(), Some(format!("Review comments  {cmd1}").as_str()));
    assert_eq!(find("rich/segment1").help.as_deref(), Some("Checks  F2"));
    assert_eq!(find("rich/segment2").help.as_deref(), Some(format!("Starred  {cmd3}").as_str()));

    // Default SegmentedControl without new builders stays unchanged.
    assert!(!has("plain/segment0/icon"));
    assert_eq!(find("plain/segment0").help, None);
    assert_eq!(find("plain/segment0").role, "radio");
    assert_eq!(find("plain").role, "radiogroup");
}

#[test]
fn fitted_segments_size_to_widest_icon_label_and_trailing_and_follow_rtl() {
    use elaris_ui::{Direction, el};
    use elaris_ui_kit::glyphs;

    fn view(rtl: &bool, _: &mut Cx<bool>) -> El {
        let k = Kit::neutral(true);
        elaris_ui::row().dir(if *rtl { Direction::Rtl } else { Direction::Ltr }).child(
            SegmentedControl::new(&["A", "Comments", ""], Some(0))
                .icons(&[None, Some(&glyphs::CHECK), Some(&glyphs::STAR)])
                .trailing(1, el().key("badge").size(22.0, 16.0).fill(k.c.layer_02))
                .fit()
                .build(&k)
                .key("seg"),
        )
    }

    let mut rt = Runtime::new(false, view, (640.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    let find = |suffix: &str| els.iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
    let widths: Vec<f32> = (0..3).map(|i| find(&format!("seg/segment{i}")).rect[2]).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01), "equal fit widths: {widths:?}");
    let icon1 = find("seg/segment1/icon").rect;
    let label1 = find("seg/segment1/label").rect;
    let badge1 = find("seg/segment1/badge").rect;
    let needed = 24.0 + icon1[2] + 6.0 + label1[2] + 6.0 + badge1[2];
    assert!(
        widths[1] >= needed - 0.5,
        "widest segment fits icon + label + trailing + gaps + padding: {widths:?} vs {needed}"
    );

    // RTL flips inline order: trailing on the left, label in the middle, icon on the right.
    let mut rtl_rt = Runtime::new(true, view, (640.0, 100.0), Env::new(true, 1.0));
    rtl_rt.frame(0.0);
    let rtl_els = rtl_rt.elements();
    let rtl_find =
        |suffix: &str| rtl_els.iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
    let r_icon = rtl_find("seg/segment1/icon").rect;
    let r_label = rtl_find("seg/segment1/label").rect;
    let r_badge = rtl_find("seg/segment1/badge").rect;
    assert!(r_badge[0] + r_badge[2] < r_label[0], "RTL: trailing before label: {r_badge:?} {r_label:?}");
    assert!(r_label[0] + r_label[2] < r_icon[0], "RTL: label before icon: {r_label:?} {r_icon:?}");
}

#[test]
fn segmented_control_handles_empty_out_of_bounds_disabled_and_huge_labels() {
    use elaris_ui::el;
    use elaris_ui_kit::{State, glyphs};

    #[derive(Default)]
    struct PickState {
        picked: usize,
        disabled_hits: usize,
    }

    fn view(s: &PickState, _: &mut Cx<PickState>) -> El {
        let k = Kit::neutral(true);
        let huge = "Very long segment label that must truncate cleanly inside a fixed control ".repeat(6);
        elaris_ui::col()
            .gap(8.0)
            .child(
                SegmentedControl::new::<&str>(&[], None)
                    .icons(&[Some(&glyphs::CHECK)])
                    .icon(0, &glyphs::STAR)
                    .trailing(0, el().size(6.0, 6.0))
                    .help(0, "Empty")
                    .shortcut(0, "F1")
                    .description(0, "Ignored")
                    .controls(0, "panel")
                    .as_tabs()
                    .build(&k)
                    .key("empty"),
            )
            .child(
                SegmentedControl::new(&[huge.as_str(), "Disabled"], Some(s.picked))
                    .width(Some(220.0))
                    .icons(&[Some(&glyphs::CHECK), Some(&glyphs::STAR), Some(&glyphs::SPARKLE)])
                    .icon(usize::MAX, &glyphs::STAR)
                    .trailing(0, el().key("dot").size(6.0, 6.0).fill(k.c.danger.fg))
                    .trailing(usize::MAX, el().size(6.0, 6.0))
                    .help(1, "Unavailable")
                    .help(usize::MAX, "Ignored")
                    .shortcut(usize::MAX, "F9")
                    .description(usize::MAX, "Ignored")
                    .controls(usize::MAX, "missing")
                    .segment_state(1, State::Disabled)
                    .on_pick(|s: &mut PickState, i, _| {
                        if i == 1 {
                            s.disabled_hits += 1;
                        }
                        s.picked = i;
                    })
                    .build(&k)
                    .key("bounded"),
            )
    }

    let mut rt = Runtime::new(PickState::default(), view, (400.0, 140.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let els = rt.elements();
    let find = |suffix: &str| els.iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
    assert_eq!(find("empty").role, "tablist");
    let seg0 = find("bounded/segment0").rect;
    let lbl0 = find("bounded/segment0/label").rect;
    assert!(lbl0[2] <= seg0[2], "huge label truncates within fixed segment: {lbl0:?} in {seg0:?}");
    assert_eq!(find("bounded/segment1").help.as_deref(), Some("Unavailable"));

    // Clicking a disabled segment fires no pick handler.
    let seg1 = find("bounded/segment1").rect;
    let (x, y) = (seg1[0] + seg1[2] * 0.5, seg1[1] + seg1[3] * 0.5);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert_eq!(rt.state.disabled_hits, 0);
    assert_eq!(rt.state.picked, 0);
}

fn grooved(selected: &usize, _: &mut Cx<usize>) -> El {
    let mut k = Kit::neutral(true);
    k.metrics.segmented = Some(elaris_ui_kit::SegmentedMetrics {
        height: 24.0,
        inset: 2.0,
        gap: 2.0,
        ..elaris_ui_kit::SegmentedMetrics::kit(&k)
    });
    let labels = ["Edit", "Color", "Export"];
    elaris_ui::col()
        .child(elaris_ui::row().child(SegmentedControl::new(&labels, Some(*selected)).fit().build(&k).key("fit")))
        .child(
            elaris_ui::row()
                .child(SegmentedControl::new(&labels, Some(*selected)).width(Some(300.0)).build(&k).key("points")),
        )
}

#[test]
fn an_inset_leaves_a_groove_around_the_pill_and_a_gap_between_segments() {
    let mut rt = Runtime::new(0usize, grooved, (600.0, 200.0), Env::new(true, 1.0));
    let by_path = |rt: &Runtime<usize>, suffix: &str| {
        let e = rt.elements().into_iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
        (e.rect, e.radius)
    };
    for sel in [0usize, 2] {
        rt.state = sel;
        rt.invalidate();
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        for ctl in ["fit", "points"] {
            let (root, _) = by_path(&rt, &format!("/{ctl}"));
            let (pill, pill_r) = by_path(&rt, &format!("/{ctl}/indicator"));
            let (s0, _) = by_path(&rt, &format!("/{ctl}/segment0"));
            let (s1, _) = by_path(&rt, &format!("/{ctl}/segment1"));
            let (s2, _) = by_path(&rt, &format!("/{ctl}/segment2"));
            let target = [s0, s1, s2][sel];
            assert_eq!(root[3], 24.0, "{ctl}");
            assert_eq!((pill[3], pill_r), (20.0, 4.0), "{ctl}: 20pt pill with radius.md - inset corners");
            assert!((pill[1] - root[1] - 2.0).abs() < 0.01, "{ctl}: 2pt groove above the pill");
            assert!((s0[0] - root[0] - 2.0).abs() < 0.01, "{ctl}: 2pt groove before the first segment");
            assert!((root[0] + root[2] - s2[0] - s2[2] - 2.0).abs() < 0.01, "{ctl}: 2pt groove after the last");
            assert!((s1[0] - s0[0] - s0[2] - 2.0).abs() < 0.01, "{ctl}: 2pt gap between segments");
            assert!(
                (0..4).all(|i| (pill[i] - target[i]).abs() < 0.01),
                "{ctl}: pill {pill:?} sits on segment {target:?}"
            );
        }
    }
}
fn out_of_range(_: &usize, _: &mut Cx<usize>) -> El {
    // A selection past the last segment (a list that shrank before its selection did).
    elaris_ui::row().child(
        SegmentedControl::new(&["Без потерь", "Сбалансированное", "Максимум"], Some(3))
            .width(Some(392.0))
            .build(&fitting())
            .key("seg"),
    )
}

#[test]
fn a_selection_past_the_last_label_sized_segment_builds() {
    let mut rt = Runtime::new(0usize, out_of_range, (600.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rect(&rt, "segment1")[2] > rect(&rt, "segment0")[2], "label-sized segments still");
}

fn translated_default(selected: &usize, _: &mut Cx<usize>) -> El {
    elaris_ui::row().child(
        SegmentedControl::new(&["Без потерь", "Сбалансированное", "Максимум"], Some(*selected))
            .width(Some(392.0))
            .build(&Kit::neutral(true))
            .key("seg"),
    )
}

/// By default a long label takes no room from the others: the segments stay equal, as they
/// always were, and `labels_fit` says the long one is cut.
#[test]
fn by_default_segments_stay_equal_and_a_long_label_is_cut() {
    let labels = ["Без потерь", "Сбалансированное", "Максимум"];
    assert!(!SegmentedControl::new(&labels, None).width(Some(392.0)).labels_fit(&Kit::neutral(true)));
    let mut rt = Runtime::new(1usize, translated_default, (600.0, 100.0), Env::new(true, 1.0));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let widths: Vec<f32> = (0..3).map(|i| rect(&rt, &format!("segment{i}"))[2]).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01), "equal segments: {widths:?}");
}

fn assert_fitted_bounds(elements: &[elaris_ui::ElementInfo], count: usize) {
    let find =
        |suffix: &str| elements.iter().find(|e| e.path.ends_with(suffix)).unwrap_or_else(|| panic!("no {suffix}"));
    let inside = |child: &elaris_ui::ElementInfo| {
        let parent = &elements[child.parent.unwrap()];
        let [x, _, w, _] = child.rect;
        let [left, _, width, _] = parent.rect;
        assert!(
            x >= left + parent.inset[0] - 0.01 && x + w <= left + width - parent.inset[2] + 0.01,
            "{} {:?} outside {:?}",
            child.path,
            child.rect,
            parent.rect
        );
    };
    inside(find("switch"));
    for i in 0..count {
        inside(find(&format!("switch/segment{i}")));
        let label = find(&format!("switch/segment{i}/label"));
        inside(label);
        assert!(label.text_size.unwrap()[0] <= label.rect[2] + 0.5, "{}", label.path);
    }
}

#[test]
fn a_minimum_width_grows_with_the_labels_and_keeps_them_whole_when_tight() {
    const MIN: f32 = 210.0;
    type Case = ([&'static str; 2], f32);
    fn view((labels, room): &Case, _: &mut Cx<Case>) -> El {
        let k = Kit::neutral(true);
        let switch = SegmentedControl::new(labels, Some(1)).min_width(MIN).build(&k).shrink().key("switch");
        // The outermost element always fills the window.
        elaris_ui::row().child(elaris_ui::row().w(*room).child(switch))
    }
    let measure = |labels: [&'static str; 2], room: f32| {
        let mut rt = Runtime::new((labels, room), view, (800.0, 100.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let elements = rt.elements();
        assert_fitted_bounds(&elements, labels.len());
        let cut = elements.iter().any(|e| e.text_cut);
        let width = |key: &str| rt.presented(key).unwrap().0[2];
        (width("switch"), width("switch/segment0"), width("switch/segment1"), cut)
    };

    let (whole, first, second, cut) = measure(["Visits", "Archive"], 600.0);
    assert_eq!((whole, cut), (MIN, false), "labels that fit leave the control at its minimum");
    assert!((first - second).abs() < 0.01);

    let long = ["Visits", "An archive of every closed tab"];
    let (whole, first, second, cut) = measure(long, 600.0);
    assert!(whole > MIN && !cut, "{whole}");
    assert!((first - second).abs() < 0.01, "equal while there is room");

    let (_, first, second, cut) = measure(long, 260.0);
    assert!(!cut && second > first, "the short label's cell gives way: {first} {second}");
}

const PLEX: &[u8] = include_bytes!("../../../elaris-ui/assets/IBMPlexMono-Regular.ttf");
const FAMILY: &str = "IBM Plex Mono";

#[test]
fn fitted_segments_keep_their_intrinsic_widths_when_only_the_labels_fit() {
    fn view(minimum: &bool, _: &mut Cx<bool>) -> El {
        let control = SegmentedControl::new(&["Allow", "Block all audio"], Some(1));
        let control = if *minimum { control.min_width(120.0) } else { control.fit() };
        elaris_ui::row().child(control.build(&Kit::neutral(true)).key("switch"))
    }

    let _scope = elaris_ui::text::with_fonts(&[PLEX], (FAMILY, FAMILY));
    for minimum in [false, true] {
        let fonts = elaris_ui::text::TextSystem::new(&[PLEX], (FAMILY, FAMILY));
        let mut rt = Runtime::with_text(minimum, view, (500.0, 100.0), Env::new(true, 1.0), fonts);
        rt.frame(0.0);
        let widths = [0, 1].map(|i| rt.presented(&format!("switch/segment{i}/label")).unwrap().0[2]);
        assert!(widths[1] > widths[0]);
        rt.set_viewport((widths[0] + widths[1], 100.0), 1.0);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let elements = rt.elements();
        assert_fitted_bounds(&elements, 2);
        assert!(!elements.iter().any(|e| e.text_cut));
        for (i, width) in widths.into_iter().enumerate() {
            let segment = rt.presented(&format!("switch/segment{i}")).unwrap().0;
            assert!((segment[2] - width).abs() < 0.01, "{segment:?} vs {width}, minimum={minimum}");
        }
    }
}

#[test]
fn autoplay_gives_up_padding_before_cutting_labels_in_a_narrow_pane() {
    fn view(minimum: &bool, _: &mut Cx<bool>) -> El {
        let mut k = Kit::neutral(true);
        k.metrics.segmented =
            Some(elaris_ui_kit::SegmentedMetrics { height: 32.0, padding_x: 9.0, radius: 10.0, inset: 3.0, gap: 2.0 });
        let control = SegmentedControl::new(&["Allow", "Block audio", "Block all"], Some(1));
        let control = if *minimum { control.min_width(160.0) } else { control.fit() };
        elaris_ui::row().child(control.build(&k).shrink().key("switch"))
    }
    let _scope = elaris_ui::text::with_fonts(&[PLEX], (FAMILY, FAMILY));
    for minimum in [false, true] {
        let fonts = elaris_ui::text::TextSystem::new(&[PLEX], (FAMILY, FAMILY));
        let mut rt = Runtime::with_text(minimum, view, (244.0, 100.0), Env::new(true, 1.0), fonts);
        for width in [244.0, 160.0, 500.0] {
            rt.set_viewport((width, 100.0), 1.0);
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(0.0);
            let elements = rt.elements();
            assert_fitted_bounds(&elements, 3);
            let find = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
            let middle = find("segment1");
            let pill = find("indicator").rect;
            assert!((0..4).all(|i| (pill[i] - middle.rect[i]).abs() < 0.01), "{pill:?} vs {:?}", middle.rect);
            assert_eq!(elements.iter().any(|e| e.text_cut), width == 160.0, "at {width}");
            if width == 244.0 {
                let label = elements.iter().find(|e| e.text.as_deref() == Some("Block audio")).unwrap();
                let style = label.text_style.as_ref().unwrap();
                assert_eq!((style.family.as_deref(), style.size), (Some(FAMILY), 13.0));
                assert!(label.rect[2] > (width - 10.0) / 3.0);
                assert!(middle.inset[0] > 0.0 && middle.inset[0] < 9.0);
            } else if width == 500.0 {
                assert_eq!(middle.inset[0], 9.0);
                assert!((middle.rect[2] - find("segment0").rect[2]).abs() < 0.01);
            }
        }
    }
}
