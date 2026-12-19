//! Compare SwiftUI, AppKit, and Elaris controls against one GPU-rendered backdrop.

use elaris_ui::{App, AppSpec, Color, Cx, El, NativeButton, SwiftButton, TextStyle, col, el, oklch, row, text};

#[derive(Default)]
struct State {
    count: i32,
    disabled: bool,
    show_native: bool,
    benchmark_controls: Option<usize>,
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    if let Some(count) = state.benchmark_controls {
        return benchmark_view(state, cx, count);
    }
    let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
    let native = state.show_native.then(|| {
        let swift_text = cx.native_view("swift-text", SwiftButton::new("SwiftUI +1")
            .fallback(text("SwiftUI +1").padding(12.0).py(6.0)))
            .disabled(state.disabled)
            .on_press(|state: &mut State| state.count += 1);
        let swift_icon = cx.native_view("swift-icon", SwiftButton::symbol("arrow.clockwise")
            .fallback(text("↻").size(36.0, 36.0).center()))
            .disabled(state.disabled)
            .on_press(|state: &mut State| state.count += 1);
        let appkit = cx.native_view("appkit", NativeButton::new("AppKit +1"))
            .disabled(state.disabled)
            .on_press(|state: &mut State| state.count += 1);
        (swift_text, swift_icon, appkit)
    });

    let toggle_disabled = text(if state.disabled { "Enable native controls" } else { "Disable native controls" })
        .padding(8.0).role("button").focusable(true)
        .on_press(|state: &mut State| state.disabled = !state.disabled);
    let toggle_visible = text(if state.show_native { "Remove native controls" } else { "Restore native controls" })
        .padding(8.0).role("button").focusable(true)
        .on_press(|state: &mut State| state.show_native = !state.show_native);
    let elaris = el().size(112.0, 40.0).center().radius(10.0).fill(oklch(0.68, 0.14, 145.0))
        .child(text("Elaris +1").color(ink))
        .on_press(|state: &mut State| state.count += 1);
    let backdrop = row().absolute(0.0, 0.0).w_full().h_full().children((0..7).map(|index| {
        el().grow(1.0).h_full().fill(oklch(0.64, 0.17, index as f32 * 51.0))
    }));

    col().w_full().h_full().child(backdrop)
        .child(col().absolute(28.0, 28.0).w_full().max_w(900.0).padding(22.0).gap(16.0)
            .child(text(format!("Shared Rust counter: {}", state.count)).font(TextStyle::new(23.0, 600.0)).color(ink))
            .child(row().gap(10.0).children([toggle_disabled, toggle_visible]))
            .child(row().w_full().gap(12.0).children(native.map(|controls| vec![controls.0, controls.1, controls.2]).unwrap_or_default()).child(elaris))
            .child(text("Resize this window. Compare native hover and press effects over the colourful GPU-rendered surface. SwiftUI hosting works on macOS 11 and later; Glass style is available on macOS 26 and later.").color(ink)))
}

fn benchmark_view(state: &State, cx: &mut Cx<State>, count: usize) -> El {
    let ink = if cx.system_dark() { Color::WHITE } else { Color::BLACK };
    let controls = (0..count).map(|index| {
        let key = format!("benchmark-{index}");
        let label = format!("Button {}", index + 1);
        cx.native_view(key, SwiftButton::new(label.clone()).fallback(text(label).padding(10.0).py(5.0)))
            .on_press(|state: &mut State| state.count += 1)
    });
    let mut rows = Vec::new();
    let mut current = row().gap(8.0);
    for (index, control) in controls.enumerate() {
        current = current.child(control);
        if (index + 1) % 5 == 0 {
            rows.push(current);
            current = row().gap(8.0);
        }
    }
    if !count.is_multiple_of(5) { rows.push(current); }
    let backdrop = row().absolute(0.0, 0.0).w_full().h_full().children((0..7).map(|index| {
        el().grow(1.0).h_full().fill(oklch(0.64, 0.17, index as f32 * 51.0))
    }));
    col().w_full().h_full().child(backdrop)
        .child(col().absolute(24.0, 24.0).gap(14.0).padding(20.0)
            .child(text(format!("{} controls · shared Rust activations: {}", count, state.count)).font(TextStyle::new(20.0, 600.0)).color(ink))
            .children(rows))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let benchmark_controls = option(&args, "--benchmark-controls");
    let duration_seconds = option(&args, "--duration-seconds");
    let app = App::new(AppSpec::new("Elaris SwiftUI hosting", (820.0, 420.0), State::default, view))
        .init(move || State { show_native: true, benchmark_controls, ..State::default() })
        .args(std::iter::empty());
    if let Some(seconds) = duration_seconds {
        let handle = app.handle();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            handle.quit();
        });
    }
    app.run();
}

fn option<T: std::str::FromStr>(args: &[String], flag: &str) -> Option<T> {
    args.windows(2).find(|pair| pair[0] == flag).and_then(|pair| pair[1].parse().ok())
}
