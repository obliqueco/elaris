//! AppKit controls sharing Rust state in an animated, mixed native/Elaris layout.

use elaris_ui::{App, AppSpec, Color, Cx, El, NativeButton, NativeControlSize, NativeSegmentedControl, NativeSlider, NativeStyle, NativeSwitch, NativeSymbolScale, NativeSymbolWeight, NativeValue, TextStyle, Tx, col, el, oklch, row, text};

#[derive(Default)]
struct State { count: u32, disabled: bool, mounted: bool, expanded: bool, switch: bool, slider: f64, segment: usize }

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
    let backdrop = row().absolute(0.0, 0.0).w_full().h_full().children((0..8).map(|i| {
        el().grow(1.0).h_full().fill(oklch(0.62, 0.19, i as f32 * 45.0))
    }));
    let switch_fallback = text(if state.switch { "On" } else { "Off" }).padding(8.0).role("switch").focusable(true)
        .disabled(state.disabled).on_press(|s: &mut State| s.switch = !s.switch);
    let slider_fallback = el().w(150.0).h(28.0).role("slider").range_value(state.slider, 0.0, 1.0).range_step(0.01)
        .disabled(state.disabled).on_set_value(|s: &mut State, value, _tx| s.slider = value);
    let segment_fallback = row().gap(4.0).children(["Default", "Compact", "Wide"].into_iter().enumerate().map(|(index, label)| {
        text(label).padding(8.0).role("button").focusable(true).disabled(state.disabled || index == 2)
            .on_press(move |s: &mut State| s.segment = index)
    }));
    let mut native = if state.mounted {
        vec![
            cx.native_view("native-standard", NativeButton::new("Standard").tooltip("Standard AppKit button").enabled(!state.disabled))
                .disabled(state.disabled).on_press(|s: &mut State| s.count += 1),
            cx.native_view("native-glass", NativeButton::symbol("arrow.clockwise").fallback(text("↻").size(36.0, 36.0).center())
                .style(NativeStyle::Glass).symbol_size(18.0).symbol_weight(NativeSymbolWeight::Medium).symbol_scale(NativeSymbolScale::Medium)
                .tint(oklch(0.72, 0.14, 230.0)).tooltip("Reload").accessibility_label("Reload page"))
                .disabled(state.disabled).on_press(|s: &mut State| s.count += 1),
            cx.native_view("native-toggle", NativeButton::new("Toggle").style(NativeStyle::Toggle).selected(state.disabled))
                .disabled(state.disabled).on_press(|s: &mut State| s.disabled = !s.disabled),
            cx.native_view("native-switch", NativeSwitch::new(state.switch).fallback(switch_fallback).enabled(!state.disabled).accessibility_label("Example switch"))
                .disabled(state.disabled).on_native_value_change(|s: &mut State, value| if let NativeValue::Boolean(value) = value { s.switch = value }),
            cx.native_view("native-slider", NativeSlider::new(state.slider).range(0.0..=1.0).fallback(slider_fallback).width(150.0).enabled(!state.disabled)
                .accessibility_label("Example slider"))
                .disabled(state.disabled).on_native_value_change(|s: &mut State, value| if let NativeValue::Number(value) = value { s.slider = value }),
            cx.native_view("native-segments", NativeSegmentedControl::new(["Default", "Compact", "Wide"], state.segment).fallback(segment_fallback).symbol(0, "sun.max").accessibility_label("Layout mode").width(220.0).enabled(!state.disabled).disabled_segments([2]))
                .disabled(state.disabled).on_native_value_change(|s: &mut State, value| if let NativeValue::Selection(index) = value { s.segment = index }),
        ]
    } else {
        Vec::new()
    };
    let native_values = native.split_off(native.len().min(3));
    let actions = row().gap(10.0)
        .child(text(if state.mounted { "Remove controls" } else { "Insert controls" }).padding(8.0).role("button").focusable(true)
            .on_press_tx(|s: &mut State, tx: &mut Tx| { s.mounted = !s.mounted; tx.animated(); }))
        .child(text(if state.disabled { "Enable controls" } else { "Disable controls" }).padding(8.0).role("button").focusable(true)
            .on_press_tx(|s: &mut State, tx: &mut Tx| { s.disabled = !s.disabled; tx.animated(); }))
        .child(text(if state.expanded { "Restore position" } else { "Animate position" }).padding(8.0).role("button").focusable(true)
            .on_press_tx(|s: &mut State, tx: &mut Tx| { s.expanded = !s.expanded; tx.animated(); }));

    col().w_full().h_full().child(backdrop)
        .child(col().absolute(if state.expanded { 40.0 } else { 24.0 }, if state.expanded { 58.0 } else { 24.0 }).gap(14.0).padding(20.0)
            .child(text(format!("Shared Rust state · activations: {} · switch: {} · slider: {:.2} · segment: {}", state.count, state.switch, state.slider, state.segment))
                .font(TextStyle::new(20.0, 600.0)).color(ink))
            .child(actions)
            .child(row().w_full().gap(10.0).children(native)
                .child(el().size(130.0, 40.0).center().radius(10.0).fill(oklch(0.7, 0.13, 150.0))
                    .child(text("Elaris button").color(ink)).on_press(|s: &mut State| s.count += 1)))
            .child(row().w_full().gap(10.0).children(native_values))
            .child(cx.native_view("mini", NativeButton::new("Mini control").control_size(NativeControlSize::Mini).width(130.0).height(24.0)))
            .child(text("AppKit supplies native appearance and interaction; Elaris owns layout and Rust state. Glass bezel requires macOS 26+. Resize the window and repeatedly insert/remove the controls.").color(ink)))
}

fn main() { App::new(AppSpec::new("Elaris native controls", (980.0, 520.0), State::default, view)).run(); }
