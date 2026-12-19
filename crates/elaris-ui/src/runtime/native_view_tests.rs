use crate::{Cx, El, NativeButton, Runtime, el, text};
#[cfg(feature = "native-swiftui")]
use crate::SwiftButton;

#[derive(Default)]
struct State {
    mounted: bool,
    presses: u32,
    disabled: bool,
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let native = state.mounted.then(|| {
        let mut button = cx.native_view(
            "native",
            NativeButton::new(if state.presses == 0 { "Increment" } else { "Again" })
                .fallback(text("Increment")),
        ).on_press(|state: &mut State| state.presses += 1);
        button = button.disabled(state.disabled);
        button
    });
    crate::row().w_full().h_full().child(el().grow(1.0)).children(native)
}

#[test]
fn native_view_keeps_keyed_node_and_dispatches_press_to_runtime_state() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: false }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    let first = rt.tree.nodes.iter().find(|node| node.key.as_deref() == Some("native")).unwrap().id;
    let rect = rt.core().native_view_rect("native").unwrap();
    assert!(rect[2] > 0.0 && rect[3] > 0.0, "intrinsic fallback content gives the control a layout size");

    assert!(rt.core_mut().queue_native_press("native"));
    rt.frame(0.01);
    assert_eq!(rt.state.presses, 1);
    assert_eq!(rt.core().native_views()[0].label, "Again", "native properties follow the state rebuild");
    let after = rt.tree.nodes.iter().find(|node| node.key.as_deref() == Some("native")).unwrap().id;
    assert_eq!(first, after, "a state rerender reuses the keyed element identity");
}

#[test]
fn removing_native_view_releases_its_declaration_and_callback_target() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: false }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    rt.update(|state, _| state.mounted = false);
    rt.frame(0.01);

    assert!(rt.core().native_views().is_empty());
    assert!(rt.core().native_view_node("native").is_none());
    assert!(!rt.core_mut().queue_native_press("native"), "a removed native key cannot dispatch stale actions");
}

#[test]
fn native_view_lifecycle_returns_to_baseline_after_one_thousand_cycles() {
    let mut rt = Runtime::new(State::default(), view, (240.0, 120.0), crate::Env::default());

    for iteration in 0..1_000 {
        rt.update(|state, _| state.mounted = true);
        rt.frame(iteration as f64 * 0.02);
        assert_eq!(rt.core().native_views().len(), 1);
        assert!(rt.core_mut().queue_native_press("native"));

        rt.update(|state, _| state.mounted = false);
        rt.frame(iteration as f64 * 0.02 + 0.01);
        assert!(rt.core().native_views().is_empty());
        assert!(rt.core().native_view_node("native").is_none());
        assert!(!rt.core_mut().queue_native_press("native"));
    }
}

#[test]
fn native_view_geometry_tracks_responsive_layout_commits() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: false }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    let initial = rt.core().native_view_rect("native").unwrap();
    rt.set_viewport((360.0, 180.0), 2.0);
    rt.frame(0.01);
    let resized = rt.core().native_view_rect("native").unwrap();

    assert!(initial[2] > 0.0 && initial[3] > 0.0);
    assert!(resized[2] > 0.0 && resized[3] > 0.0);
    assert_ne!(initial, resized, "committed position follows the resized Elaris layout");
}

#[test]
fn native_view_fallback_remains_accessible_when_no_native_host_is_available() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: false }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);

    assert!(rt.accessibility_tree().nodes.iter().any(|(_, node)| node.author_id() == Some("native")));
}

#[test]
fn generated_native_button_fallback_has_button_semantics() {
    let view = |_: &(), cx: &mut Cx<()>| {
        cx.native_view("fallback-button", NativeButton::new("Fallback"))
            .on_press(|_: &mut ()| {})
    };
    let mut rt = Runtime::new((), view, (180.0, 48.0), crate::Env::default());
    rt.frame(0.0);
    let node = rt.accessibility_tree().nodes.into_iter()
        .find(|(_, node)| node.author_id() == Some("fallback-button"))
        .map(|(_, node)| node)
        .expect("fallback button remains in the accessibility tree");
    assert_eq!(node.role(), crate::accesskit::Role::Button);
}

#[cfg(target_os = "macos")]
#[test]
fn native_fallback_leaves_accessibility_tree_when_native_host_is_ready() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: false }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    let hosted = rt.core().native_view_subtree("native");
    rt.core_mut().repaint_hosted_native_views(hosted);
    assert!(rt.accessibility_tree().nodes.iter().all(|(_, node)| node.author_id() != Some("native")));
}

#[test]
fn disabled_native_button_cannot_queue_a_press() {
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: true }, view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    assert!(!rt.core_mut().queue_native_press("native"));
    rt.frame(0.01);
    assert_eq!(rt.state.presses, 0);
    assert!(!rt.core().native_view_enabled("native"));
}

#[test]
fn native_button_width_and_height_overrides_set_layout_geometry() {
    let view = |_: &State, cx: &mut Cx<State>| {
        crate::row().w_full().h_full()
            .child(cx.native_view("native", NativeButton::new("Sized").width(170.0).height(44.0)))
            .child(crate::el().grow(1.0))
    };
    let mut rt = Runtime::new(State::default(), view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    let rect = rt.core().native_view_rect("native").unwrap();
    assert_eq!(rect[2..], [170.0, 44.0]);
}

#[test]
fn native_button_declares_symbol_style_tooltip_accessibility_and_selected_state() {
    let view = |_: &State, cx: &mut Cx<State>| {
        cx.native_view("reload", NativeButton::symbol("arrow.clockwise")
            .style(crate::NativeStyle::Glass)
            .tooltip("Reload")
            .accessibility_label("Reload page")
            .selected(true)
            .control_size(crate::NativeControlSize::Small))
    };
    let mut rt = Runtime::new(State::default(), view, (240.0, 100.0), crate::Env::default());
    rt.frame(0.0);
    let declaration = &rt.core().native_views()[0];
    assert_eq!(declaration.symbol.as_deref(), Some("arrow.clockwise"));
    assert_eq!(declaration.tooltip.as_deref(), Some("Reload"));
    assert_eq!(declaration.accessibility_label.as_deref(), Some("Reload page"));
    assert_eq!(declaration.style, crate::NativeStyle::Glass);
    assert_eq!(declaration.size, crate::NativeControlSize::Small);
    assert!(declaration.selected);
}

#[derive(Default)]
struct ValueState { switch: bool, slider: f64, selected: usize, disabled: bool, mounted: bool, events: u32 }

fn value_view(state: &ValueState, cx: &mut Cx<ValueState>) -> El {
    if !state.mounted { return crate::row(); }
    crate::row().children([
        cx.native_view("value-switch", crate::NativeSwitch::new(state.switch).enabled(!state.disabled)).disabled(state.disabled)
            .on_native_value_change(|s: &mut ValueState, value| { if let crate::NativeValue::Boolean(v) = value { s.switch = v; } s.events += 1; }),
        cx.native_view("value-slider", crate::NativeSlider::new(state.slider).range(0.0..=10.0)).disabled(state.disabled)
            .on_native_value_change(|s: &mut ValueState, value| { if let crate::NativeValue::Number(v) = value { s.slider = v; } s.events += 1; }),
        cx.native_view("value-segments", crate::NativeSegmentedControl::new(["One", "Two", "Three"], state.selected)).disabled(state.disabled)
            .on_native_value_change(|s: &mut ValueState, value| { if let crate::NativeValue::Selection(v) = value { s.selected = v; } s.events += 1; }),
    ])
}

#[test]
fn native_boolean_numeric_and_segment_events_update_shared_rust_state() {
    let mut rt = Runtime::new(ValueState { mounted: true, ..ValueState::default() }, value_view, (360.0, 80.0), crate::Env::default());
    rt.frame(0.0);
    assert!(rt.core_mut().queue_native_value("value-switch", crate::NativeValue::Boolean(true)));
    assert!(rt.core_mut().queue_native_value("value-slider", crate::NativeValue::Number(4.5)));
    assert!(rt.core_mut().queue_native_value("value-segments", crate::NativeValue::Selection(2)));
    rt.frame(0.02);
    assert!(rt.state.switch);
    assert_eq!(rt.state.slider, 4.5);
    assert_eq!(rt.state.selected, 2);
    assert_eq!(rt.state.events, 3);
}

#[test]
fn hidden_native_value_control_rejects_events() {
    let view = |_: &ValueState, cx: &mut Cx<ValueState>| {
        cx.native_view("hidden-switch", crate::NativeSwitch::new(false))
            .opacity(0.0)
            .on_native_value_change(|_: &mut ValueState, _: crate::NativeValue| {})
    };
    let mut rt = Runtime::new(ValueState::default(), view, (180.0, 48.0), crate::Env::default());
    rt.frame(0.0);
    assert!(!rt.core_mut().queue_native_value("hidden-switch", crate::NativeValue::Boolean(true)));
}

#[test]
fn native_value_dispatch_coalesces_slider_steps_and_enforces_range_and_type() {
    let mut rt = Runtime::new(ValueState { mounted: true, ..ValueState::default() }, value_view, (360.0, 80.0), crate::Env::default());
    rt.frame(0.0);
    assert!(rt.core_mut().queue_native_value("value-slider", crate::NativeValue::Number(2.0)));
    assert!(rt.core_mut().queue_native_value("value-slider", crate::NativeValue::Number(14.0)));
    assert!(!rt.core_mut().queue_native_value("value-slider", crate::NativeValue::Boolean(true)));
    assert!(!rt.core_mut().queue_native_value("value-segments", crate::NativeValue::Selection(5)));
    rt.frame(0.01);
    assert_eq!(rt.state.slider, 10.0, "the latest continuous value is clamped to the configured range");
    assert_eq!(rt.state.events, 1, "coalesced slider steps dispatch once");
}

#[test]
fn native_values_rebuild_properties_without_replacing_keyed_elements() {
    let mut rt = Runtime::new(ValueState { mounted: true, ..ValueState::default() }, value_view, (360.0, 80.0), crate::Env::default());
    rt.frame(0.0);
    let id = rt.tree.nodes.iter().find(|n| n.key.as_deref() == Some("value-slider")).unwrap().id;
    rt.update(|s, _| { s.slider = 7.0; s.selected = 1; s.switch = true; });
    rt.frame(0.01);
    let next = rt.tree.nodes.iter().find(|n| n.key.as_deref() == Some("value-slider")).unwrap().id;
    assert_eq!(id, next);
    let declarations = rt.core().native_views();
    assert_eq!(declarations[0].value, Some(crate::NativeValue::Boolean(true)));
    assert_eq!(declarations[1].value, Some(crate::NativeValue::Number(7.0)));
    assert_eq!(declarations[2].value, Some(crate::NativeValue::Selection(1)));
}

#[test]
fn disabled_and_removed_native_value_controls_reject_events() {
    let mut rt = Runtime::new(ValueState { mounted: true, disabled: true, ..ValueState::default() }, value_view, (360.0, 80.0), crate::Env::default());
    rt.frame(0.0);
    assert!(!rt.core_mut().queue_native_value("value-switch", crate::NativeValue::Boolean(true)));
    rt.update(|s, _| s.disabled = false);
    rt.frame(0.01);
    assert!(rt.core_mut().queue_native_value("value-switch", crate::NativeValue::Boolean(true)));
    rt.update(|s, _| s.mounted = false);
    rt.frame(0.02);
    assert!(!rt.core_mut().queue_native_value("value-switch", crate::NativeValue::Boolean(false)));
}

#[test]
fn native_slider_configuration_clamps_and_normalizes_values() {
    let slider = crate::NativeSlider::new(15.0).range(0.0..=10.0);
    let control: crate::native_view::NativeControl = slider.into();
    let crate::native_view::Control::Slider { value, min, max, .. } = control.control else { panic!("expected slider") };
    assert_eq!((value, min, max), (10.0, 0.0, 10.0));
}

#[test]
fn invisible_native_button_keeps_fallback_and_cannot_dispatch() {
    let view = |_: &State, cx: &mut Cx<State>| {
        crate::row().w_full().h_full()
            .child(cx.native_view("native", NativeButton::new("Hidden"))
                .on_press(|state: &mut State| state.presses += 1)
                .opacity(0.0))
    };
    let mut rt = Runtime::new(State::default(), view, (240.0, 120.0), crate::Env::default());
    rt.frame(0.0);
    assert!(!rt.core().native_view_visible("native"));
    assert!(!rt.core_mut().queue_native_press("native"));
    assert!(rt.accessibility_tree().nodes.iter().all(|(_, node)| node.author_id() != Some("native")));
}

#[test]
#[cfg(feature = "native-swiftui")]
fn swiftui_declaration_keeps_keyed_identity_updates_properties_and_dispatches_once() {
    let view = |state: &State, cx: &mut Cx<State>| {
        crate::row().w_full().h_full().child(
            cx.native_view(
                "swift",
                SwiftButton::new(if state.presses == 0 { "Increment" } else { "Counted" })
                    .fallback(text("Accessible fallback")),
            )
            .grow(1.0)
            .on_press(|state: &mut State| state.presses += 1),
        )
    };
    let mut rt = Runtime::new(State::default(), view, (260.0, 100.0), crate::Env::default());
    rt.frame(0.0);
    let original = rt.tree.nodes.iter().find(|node| node.key.as_deref() == Some("swift")).unwrap().id;
    assert_eq!(rt.core().native_views()[0].label, "Increment");
    let intrinsic = rt.core().native_view_rect("swift").unwrap();
    assert!(intrinsic[2] > 0.0 && intrinsic[3] > 0.0, "the Elaris fallback supplies intrinsic layout dimensions");
    rt.set_viewport((360.0, 140.0), 1.0);
    rt.frame(0.005);
    let resized = rt.core().native_view_rect("swift").unwrap();
    assert_ne!(intrinsic, resized, "native geometry follows responsive Elaris layout commits");
    assert!(rt.core_mut().queue_native_press("swift"));
    rt.frame(0.01);
    let reused = rt.tree.nodes.iter().find(|node| node.key.as_deref() == Some("swift")).unwrap().id;
    assert_eq!(original, reused);
    assert_eq!(rt.state.presses, 1);
    assert_eq!(rt.core().native_views()[0].label, "Counted");
}

#[test]
#[cfg(feature = "native-swiftui")]
fn swiftui_fallback_remains_in_the_accessibility_tree_without_a_native_host() {
    let view = |_: &State, cx: &mut Cx<State>| {
        cx.native_view("swift-accessible", SwiftButton::symbol("arrow.clockwise").fallback(text("Reload")))
    };
    let mut rt = Runtime::new(State::default(), view, (240.0, 100.0), crate::Env::default());
    rt.frame(0.0);
    assert!(rt.accessibility_tree().nodes.iter().any(|(_, node)| node.author_id() == Some("swift-accessible")));
}

#[test]
#[cfg(feature = "native-swiftui")]
fn disabled_swiftui_control_and_removed_key_reject_queued_actions() {
    let view = |state: &State, cx: &mut Cx<State>| {
        crate::row().w_full().h_full().children(state.mounted.then(|| cx.native_view("swift", SwiftButton::symbol("arrow.clockwise"))
            .disabled(state.disabled)
            .on_press(|state: &mut State| state.presses += 1)))
    };
    let mut rt = Runtime::new(State { mounted: true, presses: 0, disabled: true }, view, (260.0, 100.0), crate::Env::default());
    rt.frame(0.0);
    assert!(!rt.core_mut().queue_native_press("swift"));
    rt.update(|state, _| state.disabled = false);
    rt.frame(0.01);
    assert!(rt.core_mut().queue_native_press("swift"));
    rt.frame(0.02);
    assert_eq!(rt.state.presses, 1, "an active SwiftUI action dispatches once");
    rt.update(|state, _| state.mounted = false);
    rt.frame(0.03);
    assert!(!rt.core_mut().queue_native_press("swift"));
    assert_eq!(rt.state.presses, 1, "removal invalidates future activations");
}
