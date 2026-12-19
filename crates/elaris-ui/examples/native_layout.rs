//! Native AppKit controls and Elaris controls share state in one responsive layout.

use elaris_ui::{App, AppSpec, Color, Cx, El, NativeButton, TextStyle, Tx, col, el, oklch, row, text};

struct State {
    count: i32,
    show_native: bool,
    expanded: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { count: 0, show_native: true, expanded: false }
    }
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
    let native = state.show_native.then(|| {
        let increment = cx.native_view("increment", NativeButton::new("Increment"))
            .on_press(|state: &mut State| state.count += 1);
        let decrement = cx.native_view("decrement", NativeButton::new("−")
            .fallback(text("−").size(36.0, 36.0).center()))
            .on_press(|state: &mut State| state.count -= 1);
        let disabled = cx.native_view("disabled", NativeButton::new("Unavailable"))
            .on_press(|state: &mut State| state.count += 100)
            .disabled(true);
        (increment, decrement, disabled)
    });
    let toggle = text(if state.show_native { "Remove native controls" } else { "Add native controls" })
        .font(TextStyle::new(14.0, 500.0)).padding(8.0).role("button").focusable(true)
        .on_press_tx(|state: &mut State, tx: &mut Tx| {
            state.show_native = !state.show_native;
            tx.animated();
        });
    let transition = text(if state.expanded { "Shrink row" } else { "Expand row" })
        .font(TextStyle::new(14.0, 500.0)).padding(8.0).role("button").focusable(true)
        .on_press_tx(|state: &mut State, tx: &mut Tx| {
            state.expanded = !state.expanded;
            tx.animated();
        });
    let rust_button = el().size(if state.expanded { 180.0 } else { 132.0 }, 36.0)
        .center().radius(8.0).fill(oklch(0.68, 0.08, 145.0))
        .child(text("Elaris +1").color(ink))
        .on_press(|state: &mut State| state.count += 1);

    col().w_full().h_full().padding(24.0).gap(14.0)
        .child(text(format!("Shared Rust counter: {}", state.count)).font(TextStyle::new(20.0, 600.0)).color(ink))
        .child(row().gap(8.0).child(toggle).child(transition))
        .child(row().w_full().gap(10.0)
            .child(el().grow(1.0))
            .children(native.map(|(increment, decrement, disabled)| vec![increment, decrement, disabled]).unwrap_or_default())
            .child(rust_button))
        .child(text("Resize the window to follow the responsive row. The controls use intrinsic content sizing; the row transition is animated.").color(ink))
}

fn main() {
    App::new(AppSpec::new("Elaris native layout", (720.0, 320.0), State::default, view)).run();
}
