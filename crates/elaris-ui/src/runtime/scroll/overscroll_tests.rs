use crate::{
    Cx, El, Env, GesturePhase, OverscrollBehavior, Runtime, ScrollSpec,
    WheelEvent, col, el, row,
};

const DT: f64 = 1.0 / 60.0;

fn host_event(dy: f32, phase: GesturePhase) -> WheelEvent {
    WheelEvent::new(0.0, dy).at(150.0, 150.0).phase(phase).precise(true)
}

#[test]
fn host_trackpad_stretches_only_past_threshold_and_discards_momentum_tail() {
    let mut rt = Runtime::new(OverscrollBehavior::Contain, nested_vertical_view, (300.0, 300.0), Env::new(true, 1.0));
    rt.core_mut().enable_host_trackpad();
    rt.frame(0.0);
    rt.wheel_event(host_event(8.0, GesturePhase::Began));
    assert_eq!(scroll_offset(&rt, "inner").0, 0.0);
    rt.wheel_event(host_event(92.0, GesturePhase::Moved));
    assert_eq!(scroll_offset(&rt, "inner").0, -5.0);
    rt.frame(DT);
    assert_eq!(scroll_offset(&rt, "inner").0, -5.0);
    rt.wheel_event(host_event(0.0, GesturePhase::Ended));
    rt.wheel_event(host_event(100.0, GesturePhase::Began).momentum(true));
    rt.frame(DT);
    let returning = scroll_offset(&rt, "inner").0;
    assert!(returning > -5.0 && returning < 0.0, "{returning}");
    settle(&mut rt, 180);
    rt.wheel_event(host_event(80.0, GesturePhase::Moved).momentum(true));
    assert_eq!(scroll_offset(&rt, "inner").0, 0.0);
    rt.wheel_event(host_event(0.0, GesturePhase::Ended).momentum(true));
    rt.wheel_event(host_event(-45.0, GesturePhase::Began));
    assert_eq!(scroll_offset(&rt, "inner").0, 45.0);
    rt.wheel_event(host_event(0.0, GesturePhase::Ended));
    rt.wheel_event(host_event(-35.0, GesturePhase::Began).momentum(true));
    assert_eq!(scroll_offset(&rt, "inner").0, 80.0);
    assert_eq!(scroll_offset(&rt, "outer").0, 0.0);
}

#[test]
fn host_trackpad_stretches_a_list_that_fits_only_when_it_always_bounces() {
    fn view(always: &bool, _: &mut Cx<bool>) -> El {
        let list = col().key("list").size(300.0, 300.0).scroll(ScrollSpec::default());
        let list = if *always { list.always_bounce_y() } else { list };
        col().size(300.0, 300.0).child(list.child(el().w_full().h(40.0)))
    }
    for (always, dy, reduced, stretched) in [
        (true, 100.0, false, -5.0),
        (true, -100.0, false, 5.0),
        (true, 100.0, true, 0.0),
        (false, 100.0, false, 0.0),
    ] {
        let mut rt = Runtime::new(always, view, (300.0, 300.0), Env::new(true, 1.0));
        rt.core_mut().enable_host_trackpad();
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.0);
        rt.wheel_event(host_event(dy, GesturePhase::Began));
        rt.frame(DT);
        let case = format!("always {always}, dy {dy}, reduced {reduced}");
        assert_eq!(scroll_offset(&rt, "list").0, stretched, "{case}");
        rt.wheel_event(host_event(0.0, GesturePhase::Ended));
        rt.frame(DT);
        let returning = scroll_offset(&rt, "list").0;
        assert!(returning.abs() < stretched.abs() || stretched == 0.0, "{case}: {returning}");
        settle(&mut rt, 180);
        assert_eq!(scroll_offset(&rt, "list").0, 0.0, "{case}");
    }
}

#[test]
fn host_trackpad_respects_reduced_motion_and_keeps_the_momentum_target() {
    let mut rt = Runtime::new(OverscrollBehavior::Auto, nested_vertical_view, (300.0, 300.0), Env::new(true, 1.0));
    rt.core_mut().enable_host_trackpad();
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.wheel_event(host_event(100.0, GesturePhase::Began));
    assert_eq!(scroll_offset(&rt, "inner").0, 0.0);
    rt.wheel_event(host_event(-30.0, GesturePhase::Moved));
    rt.wheel_event(host_event(0.0, GesturePhase::Ended));
    rt.wheel_event(host_event(-25.0, GesturePhase::Began).at(20.0, 20.0).momentum(true));
    assert_eq!(scroll_offset(&rt, "inner").0, 55.0);
    assert_eq!(scroll_offset(&rt, "outer").0, 0.0);
}

#[test]
fn host_trackpad_clamps_when_disabled_and_keeps_horizontal_policy_independent() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        col().key("xy").size(200.0, 200.0).scroll_xy()
            .overscroll_behavior_y(OverscrollBehavior::None)
            .child(el().size(500.0, 500.0).min_w(500.0).min_h(500.0))
    }
    let mut rt = Runtime::new((), view, (200.0, 200.0), Env::new(true, 1.0));
    rt.core_mut().enable_host_trackpad();
    rt.frame(0.0);
    rt.wheel_event(host_event(100.0, GesturePhase::Began));
    assert_eq!(scroll_offset(&rt, "xy"), (0.0, 0.0));
    rt.wheel_event(host_event(-20.0, GesturePhase::Moved));
    assert_eq!(scroll_offset(&rt, "xy"), (20.0, 0.0));
    rt.wheel_event(host_event(0.0, GesturePhase::Ended));
    rt.frame(0.5);
    rt.wheel_event(WheelEvent::new(100.0, 0.0).at(100.0, 100.0).phase(GesturePhase::Began).precise(true));
    assert_eq!(scroll_offset(&rt, "xy"), (20.0, -5.0));
    rt.wheel_ended();
    settle(&mut rt, 180);
    assert_eq!(scroll_offset(&rt, "xy"), (20.0, 0.0));
}

/// A list as tall as the window and ten times as long.
fn long_list(key: &str) -> El {
    col().key(key).grow(1.0).h(300.0).scroll(ScrollSpec::default()).child(el().w_full().h(3000.0))
}

#[test]
fn the_rest_of_a_host_flick_moves_no_list_that_takes_the_flicked_ones_place() {
    fn view(page: &usize, _: &mut Cx<usize>) -> El {
        row().size(300.0, 300.0).child(long_list(["first", "second"][*page]))
    }
    // The second list comes as the fingers have just lifted, or once the first one coasts.
    for coasts in [false, true] {
        let mut rt = Runtime::new(0, view, (300.0, 300.0), Env::new(true, 1.0));
        rt.core_mut().enable_host_trackpad();
        rt.frame(0.0);
        rt.wheel_event(host_event(-40.0, GesturePhase::Began));
        rt.wheel_event(host_event(-40.0, GesturePhase::Moved));
        rt.wheel_event(host_event(0.0, GesturePhase::Ended));
        let mut phase = GesturePhase::Began;
        if coasts {
            rt.wheel_event(host_event(-40.0, phase).momentum(true));
            phase = GesturePhase::Moved;
        }
        assert_eq!(scroll_offset(&rt, "first").0, if coasts { 120.0 } else { 80.0 });

        rt.update(|page, tx| {
            *page = 1;
            tx.instant();
        });
        rt.frame(DT);
        rt.wheel_event(host_event(-30.0, phase).momentum(true));
        rt.wheel_event(host_event(-20.0, GesturePhase::Moved).momentum(true));
        rt.wheel_event(host_event(0.0, GesturePhase::Ended).momentum(true));
        assert_eq!(scroll_offset(&rt, "second").0, 0.0, "coasts: {coasts}");

        // Fingers of its own scroll it, and so does what they leave.
        rt.wheel_event(host_event(-40.0, GesturePhase::Began));
        rt.wheel_event(host_event(0.0, GesturePhase::Ended));
        rt.wheel_event(host_event(-25.0, GesturePhase::Began).momentum(true));
        assert_eq!(scroll_offset(&rt, "second").0, 65.0, "coasts: {coasts}");
    }
}

fn scroll_offset<S: 'static>(rt: &Runtime<S>, key: &str) -> (f64, f64) {
    let id = rt
        .tree
        .nodes
        .iter()
        .find(|n| n.key.as_deref() == Some(key))
        .expect("missing scroll node")
        .id;
    let st = &rt.scroll.scrolls[&id];
    (st.offset, st.x.offset)
}

fn settle<S: 'static>(rt: &mut Runtime<S>, max_frames: usize) {
    for _ in 0..max_frames {
        if !rt.frame(DT) {
            return;
        }
    }
    panic!("scroll never settled within {max_frames} frames");
}

fn nested_vertical_view(behavior: &OverscrollBehavior, _: &mut Cx<OverscrollBehavior>) -> El {
    col().size(300.0, 300.0).child(
        col()
            .key("outer")
            .size(300.0, 300.0)
            .scroll(ScrollSpec::default())
            .child(el().w_full().h(100.0))
            .child(
                col()
                    .key("inner")
                    .size(300.0, 150.0)
                    .scroll(ScrollSpec::default())
                    .overscroll_behavior(*behavior)
                    .child(el().w_full().h(500.0)),
            )
            .child(el().w_full().h(1000.0)),
    )
}

#[test]
fn nested_vertical_scroll_auto_chains_while_contain_and_none_stop_chaining() {
    // Auto (default): inner chains to outer once it reaches its bottom or top.
    let mut rt_auto = Runtime::new(
        OverscrollBehavior::Auto,
        nested_vertical_view,
        (300.0, 300.0),
        Env::new(true, 1.0),
    );
    rt_auto.set_trackpad_momentum(false);
    rt_auto.frame(0.0);
    rt_auto.update(|_, tx| tx.scroll_to_instant("inner", 0.0, 350.0));
    rt_auto.frame(1.0);
    rt_auto.wheel_event(WheelEvent::new(0.0, -60.0).at(150.0, 150.0));
    assert_eq!(scroll_offset(&rt_auto, "inner").0, 350.0);
    assert!(
        (scroll_offset(&rt_auto, "outer").0 - 60.0).abs() < 0.1,
        "Auto must chain downward wheel at inner bottom to outer, got {}",
        scroll_offset(&rt_auto, "outer").0
    );

    // Glided mouse-wheel notch at inner bottom also chains under Auto.
    rt_auto.frame(1.0);
    rt_auto.wheel_event(WheelEvent::new(0.0, -40.0).at(150.0, 150.0).notch(true));
    settle(&mut rt_auto, 120);
    assert!(
        (scroll_offset(&rt_auto, "outer").0 - 100.0).abs() < 0.5,
        "Auto must chain notched wheel to outer, got {}",
        scroll_offset(&rt_auto, "outer").0
    );

    // Contain and None both stop chaining at bottom and top while inner still scrolls freely.
    for behavior in [OverscrollBehavior::Contain, OverscrollBehavior::None] {
        let mut rt = Runtime::new(behavior, nested_vertical_view, (300.0, 300.0), Env::new(true, 1.0));
        rt.set_trackpad_momentum(false);
        rt.frame(0.0);

        // Inner scrolls freely within [0, 350].
        rt.wheel_event(WheelEvent::new(0.0, -120.0).at(150.0, 150.0));
        assert!((scroll_offset(&rt, "inner").0 - 120.0).abs() < 0.1);
        assert_eq!(scroll_offset(&rt, "outer").0, 0.0);

        // Reach inner bottom, pause past RUN_IDLE, then keep wheeling down (direct + notched).
        rt.update(|_, tx| tx.scroll_to_instant("inner", 0.0, 350.0));
        rt.frame(1.0);
        rt.wheel_event(WheelEvent::new(0.0, -60.0).at(150.0, 150.0));
        assert_eq!(scroll_offset(&rt, "inner").0, 350.0);
        assert_eq!(
            scroll_offset(&rt, "outer").0,
            0.0,
            "{behavior:?} must stop direct downward wheel from chaining to outer"
        );

        rt.frame(1.0);
        rt.wheel_event(WheelEvent::new(0.0, -60.0).at(150.0, 150.0).notch(true));
        settle(&mut rt, 60);
        assert_eq!(scroll_offset(&rt, "inner").0, 350.0);
        assert_eq!(
            scroll_offset(&rt, "outer").0,
            0.0,
            "{behavior:?} must stop notched downward wheel from chaining to outer"
        );

        // Reversing direction immediately scrolls inner back up.
        rt.frame(1.0);
        rt.wheel_event(WheelEvent::new(0.0, 50.0).at(150.0, 150.0));
        assert!((scroll_offset(&rt, "inner").0 - 300.0).abs() < 0.1);
        assert_eq!(scroll_offset(&rt, "outer").0, 0.0);

        // At inner top with outer scrolled down to 80 pt (inner now spans y = 20..170):
        // upward wheel over inner must not chain to outer.
        rt.update(|_, tx| {
            tx.scroll_to_instant("inner", 0.0, 0.0);
            tx.scroll_to_instant("outer", 0.0, 80.0);
        });
        rt.frame(1.0);
        rt.wheel_event(WheelEvent::new(0.0, 60.0).at(150.0, 80.0));
        assert_eq!(scroll_offset(&rt, "inner").0, 0.0);
        assert_eq!(
            scroll_offset(&rt, "outer").0,
            80.0,
            "{behavior:?} must stop upward wheel at inner top from chaining to outer"
        );
    }
}

#[test]
fn phased_trackpad_contain_rubber_bands_locally_while_none_suppresses_both() {
    // Contain: stops chaining to outer, still rubber-bands inner locally and rebounds.
    let mut rt_contain = Runtime::new(
        OverscrollBehavior::Contain,
        nested_vertical_view,
        (300.0, 300.0),
        Env::new(true, 1.0),
    );
    rt_contain.set_trackpad_momentum(true);
    rt_contain.core_mut().scroll.trackpad_elastic = true;
    rt_contain.frame(0.0);
    rt_contain.update(|_, tx| tx.scroll_to_instant("outer", 0.0, 80.0));
    rt_contain.frame(DT);

    // Pull down at inner top (inner spans y = 20..170 when outer is at 80).
    rt_contain.wheel_event(
        WheelEvent::new(0.0, 100.0)
            .at(150.0, 80.0)
            .phase(GesturePhase::Began)
            .precise(true),
    );
    assert_eq!(
        scroll_offset(&rt_contain, "outer").0,
        80.0,
        "Contain must not chain phased trackpad pull to outer"
    );
    assert!(
        scroll_offset(&rt_contain, "inner").0 < -20.0,
        "Contain must still allow local rubber-band, got {}",
        scroll_offset(&rt_contain, "inner").0
    );
    rt_contain.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(150.0, 80.0)
            .phase(GesturePhase::Ended)
            .precise(true),
    );
    settle(&mut rt_contain, 180);
    assert_eq!(scroll_offset(&rt_contain, "inner").0, 0.0);
    assert_eq!(scroll_offset(&rt_contain, "outer").0, 80.0);

    // None: stops chaining to outer AND suppresses local rubber-banding and coast overshoot.
    let mut rt_none = Runtime::new(
        OverscrollBehavior::None,
        nested_vertical_view,
        (300.0, 300.0),
        Env::new(true, 1.0),
    );
    rt_none.set_trackpad_momentum(true);
    rt_none.core_mut().scroll.trackpad_elastic = true;
    rt_none.frame(0.0);
    rt_none.update(|_, tx| tx.scroll_to_instant("outer", 0.0, 80.0));
    rt_none.frame(DT);

    // Pulling past inner top stays strictly at 0.0 with zero outer movement.
    rt_none.wheel_event(
        WheelEvent::new(0.0, 100.0)
            .at(150.0, 80.0)
            .phase(GesturePhase::Began)
            .precise(true),
    );
    assert_eq!(scroll_offset(&rt_none, "outer").0, 80.0);
    assert_eq!(
        scroll_offset(&rt_none, "inner").0,
        0.0,
        "None must suppress local rubber-band past top"
    );
    // Reversing mid-gesture moves inner immediately with zero virtual-overscroll dead zone.
    rt_none.wheel_event(
        WheelEvent::new(0.0, -30.0)
            .at(150.0, 80.0)
            .phase(GesturePhase::Moved)
            .precise(true),
    );
    assert!(
        (scroll_offset(&rt_none, "inner").0 - 30.0).abs() < 1e-3,
        "reversing after clamped overscroll must move immediately, got {}",
        scroll_offset(&rt_none, "inner").0
    );
    rt_none.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(150.0, 80.0)
            .phase(GesturePhase::Ended)
            .precise(true),
    );
    rt_none.frame(DT);
    assert_eq!(scroll_offset(&rt_none, "outer").0, 80.0);

    // Fast flick into inner bottom coasts smoothly and stops flush at 350.0 with zero overshoot.
    rt_none.update(|_, tx| {
        tx.scroll_to_instant("outer", 0.0, 0.0);
        tx.scroll_to_instant("inner", 0.0, 250.0);
    });
    rt_none.frame(DT);
    rt_none.wheel_event(
        WheelEvent::new(0.0, -40.0)
            .at(150.0, 150.0)
            .phase(GesturePhase::Began)
            .precise(true),
    );
    rt_none.frame(DT);
    rt_none.wheel_event(
        WheelEvent::new(0.0, -40.0)
            .at(150.0, 150.0)
            .phase(GesturePhase::Moved)
            .precise(true),
    );
    rt_none.frame(DT);
    rt_none.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(150.0, 150.0)
            .phase(GesturePhase::Ended)
            .precise(true),
    );
    for _ in 0..120 {
        let moving = rt_none.frame(DT);
        let inner_y = scroll_offset(&rt_none, "inner").0;
        assert!(
            inner_y <= 350.0 + 1e-6,
            "None must clamp coast flush at max without overshooting, got {inner_y}"
        );
        assert_eq!(scroll_offset(&rt_none, "outer").0, 0.0);
        if !moving {
            break;
        }
    }
    assert!((scroll_offset(&rt_none, "inner").0 - 350.0).abs() < 1e-3);

    // Outer viewport keeps Auto rubber-banding independently when pulled directly (y = 50 is above inner).
    rt_none.wheel_event(
        WheelEvent::new(0.0, 100.0)
            .at(150.0, 50.0)
            .phase(GesturePhase::Began)
            .precise(true),
    );
    assert!(
        scroll_offset(&rt_none, "outer").0 < -20.0,
        "outer viewport with Auto must still rubber-band when inner has None"
    );
    rt_none.wheel_event(
        WheelEvent::new(0.0, 0.0)
            .at(150.0, 50.0)
            .phase(GesturePhase::Ended)
            .precise(true),
    );
    settle(&mut rt_none, 180);
    assert_eq!(scroll_offset(&rt_none, "outer").0, 0.0);
}

/// A viewport that keeps its gestures to itself, with a square of the state's side in it, inside
/// one scrolled part of the way.
fn contained_square(side: f32) -> Runtime<f32> {
    fn view(side: &f32, _: &mut Cx<f32>) -> El {
        let square = |side: f32| el().size(side, side).min_w(side).min_h(side);
        col()
            .key("outer")
            .size(300.0, 300.0)
            .scroll_xy()
            .child(
                col()
                    .key("inner")
                    .size(200.0, 200.0)
                    .scroll_xy()
                    .overscroll_behavior(OverscrollBehavior::Contain)
                    .child(square(*side)),
            )
            .child(square(1000.0))
    }
    let mut rt = Runtime::new(side, view, (300.0, 300.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.scroll_to_instant("outer", 40.0, 40.0));
    rt.frame(DT);
    rt
}

const PULLS: [(f32, f32); 4] = [(0.0, 60.0), (0.0, -60.0), (60.0, 0.0), (-60.0, 0.0)];

#[test]
fn a_phased_trackpad_does_not_stretch_a_viewport_whose_content_fits() {
    let event = |dx: f32, dy: f32, phase| {
        WheelEvent::new(dx, dy).at(80.0, 80.0).phase(phase).precise(true)
    };
    let mut rt = contained_square(100.0);
    rt.set_trackpad_momentum(true);
    for (dx, dy) in PULLS {
        for phase in [GesturePhase::Began, GesturePhase::Moved] {
            rt.wheel_event(event(dx, dy, phase));
            rt.frame(DT);
            assert_eq!(scroll_offset(&rt, "inner"), (0.0, 0.0), "pulled by ({dx}, {dy})");
        }
        rt.wheel_event(event(0.0, 0.0, GesturePhase::Ended));
        settle(&mut rt, 2);
        assert_eq!(scroll_offset(&rt, "outer"), (40.0, 40.0), "the gesture stays inside");
    }

    // More content arriving under the fingers scrolls with the rest of the gesture.
    rt.wheel_event(event(0.0, -30.0, GesturePhase::Began));
    rt.update(|side, _| *side = 500.0);
    rt.frame(DT);
    rt.wheel_event(event(0.0, -30.0, GesturePhase::Moved));
    assert_eq!(scroll_offset(&rt, "inner"), (30.0, 0.0));
    rt.wheel_event(event(0.0, 0.0, GesturePhase::Ended));
    settle(&mut rt, 180);
    assert_eq!(scroll_offset(&rt, "outer"), (40.0, 40.0));
}

#[test]
fn touch_pan_and_fling_respect_overscroll_behavior_contain_and_none() {
    fn single(behavior: &OverscrollBehavior, _: &mut Cx<OverscrollBehavior>) -> El {
        col()
            .key("list")
            .size(200.0, 200.0)
            .scroll(ScrollSpec::default())
            .overscroll_behavior(*behavior)
            .child(el().w_full().h(600.0))
    }

    // Contain keeps elastic touch rubber-banding and rebound.
    let mut rt_c = Runtime::new(
        OverscrollBehavior::Contain,
        single,
        (200.0, 200.0),
        Env::new(true, 1.0),
    );
    rt_c.frame(0.0);
    let v = rt_c.touch_scroll_start(100.0, 100.0).expect("touch start");
    assert_eq!(rt_c.touch_scroll_pan(100.0, 100.0, false, Some(v)), (Some(v), false));
    rt_c.touch_scroll_move(v, 100.0);
    assert!(scroll_offset(&rt_c, "list").0 < -20.0);
    rt_c.touch_scroll_end(Some(v), 0.0);
    settle(&mut rt_c, 180);
    assert_eq!(scroll_offset(&rt_c, "list").0, 0.0);

    // None clamps touch pan to [0, max], reverses with zero dead zone, and stops flings flush.
    let mut rt_n = Runtime::new(
        OverscrollBehavior::None,
        single,
        (200.0, 200.0),
        Env::new(true, 1.0),
    );
    rt_n.frame(0.0);
    let v = rt_n.touch_scroll_start(100.0, 100.0).expect("touch start");
    assert_eq!(rt_n.touch_scroll_pan(100.0, 100.0, false, Some(v)), (Some(v), false));
    rt_n.touch_scroll_move(v, 100.0);
    assert_eq!(scroll_offset(&rt_n, "list").0, 0.0);
    rt_n.touch_scroll_move(v, 70.0);
    assert!((scroll_offset(&rt_n, "list").0 - 30.0).abs() < 1e-3);
    rt_n.touch_scroll_end(Some(v), -2500.0);
    for _ in 0..180 {
        let moving = rt_n.frame(DT);
        let y = scroll_offset(&rt_n, "list").0;
        assert!((0.0..=400.0 + 1e-6).contains(&y), "None touch fling must never overshoot, got {y}");
        if !moving {
            break;
        }
    }
    assert!((scroll_offset(&rt_n, "list").0 - 400.0).abs() < 1e-3);
}
