//! Matched native and Elaris control workloads for the existing performance inspector.
//!
//! Select `ordinary`, `native`, `mixed`, `glass-independent`, or `glass-grouped` with
//! `ELARIS_NATIVE_BENCH_WORKLOAD` and a count of 1, 5, 10, 25, 50, or 100 with
//! `ELARIS_NATIVE_BENCH_COUNT`. Glass workloads run only on macOS.

use std::time::Duration;

use elaris_ui::{App, AppSpec, Cx, El, NativeButton, TextStyle, Tx, col, row, text};

const COUNTS: [usize; 6] = [1, 5, 10, 25, 50, 100];
#[cfg(target_os = "macos")]
const GLASS_KEYS: [&str; 100] = [
    "glass-000", "glass-001", "glass-002", "glass-003", "glass-004", "glass-005", "glass-006", "glass-007", "glass-008", "glass-009",
    "glass-010", "glass-011", "glass-012", "glass-013", "glass-014", "glass-015", "glass-016", "glass-017", "glass-018", "glass-019",
    "glass-020", "glass-021", "glass-022", "glass-023", "glass-024", "glass-025", "glass-026", "glass-027", "glass-028", "glass-029",
    "glass-030", "glass-031", "glass-032", "glass-033", "glass-034", "glass-035", "glass-036", "glass-037", "glass-038", "glass-039",
    "glass-040", "glass-041", "glass-042", "glass-043", "glass-044", "glass-045", "glass-046", "glass-047", "glass-048", "glass-049",
    "glass-050", "glass-051", "glass-052", "glass-053", "glass-054", "glass-055", "glass-056", "glass-057", "glass-058", "glass-059",
    "glass-060", "glass-061", "glass-062", "glass-063", "glass-064", "glass-065", "glass-066", "glass-067", "glass-068", "glass-069",
    "glass-070", "glass-071", "glass-072", "glass-073", "glass-074", "glass-075", "glass-076", "glass-077", "glass-078", "glass-079",
    "glass-080", "glass-081", "glass-082", "glass-083", "glass-084", "glass-085", "glass-086", "glass-087", "glass-088", "glass-089",
    "glass-090", "glass-091", "glass-092", "glass-093", "glass-094", "glass-095", "glass-096", "glass-097", "glass-098", "glass-099",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Workload { Ordinary, Native, Mixed, GlassIndependent, GlassGrouped }

impl Workload {
    fn from_environment() -> Self {
        match elaris_ui::env::var("ELARIS_NATIVE_BENCH_WORKLOAD").as_deref() {
            Some("native") => Self::Native,
            Some("mixed") => Self::Mixed,
            Some("glass-independent") => Self::GlassIndependent,
            Some("glass-grouped") => Self::GlassGrouped,
            _ => Self::Ordinary,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Native => "native",
            Self::Mixed => "mixed",
            Self::GlassIndependent => "glass-independent",
            Self::GlassGrouped => "glass-grouped",
        }
    }
}

struct State { workload: Workload, count: usize, expanded: bool, activations: u64, started: Option<elaris_ui::time::Instant>, phase: u8, idle_seconds: u64 }

fn poll(state: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let Some(started) = state.started else { state.started = Some(elaris_ui::time::now()); tx.wake_after(Duration::from_millis(1500)); return false; };
    let elapsed = started.elapsed().as_secs_f64();
    match state.phase {
        0 if elapsed >= 1.5 => { state.phase = 1; tx.wake_after(Duration::from_secs(state.idle_seconds)); false }
        1 if elapsed >= 1.5 + state.idle_seconds as f64 => { state.expanded = true; state.phase = 2; tx.animated(); tx.wake_after(Duration::from_secs(2)); true }
        2 if elapsed >= 3.5 + state.idle_seconds as f64 => { state.expanded = false; state.phase = 3; tx.animated(); tx.wake_after(Duration::from_secs(2)); true }
        3 if elapsed >= 5.5 + state.idle_seconds as f64 => { state.phase = 4; tx.wake_after(Duration::from_secs(1)); false }
        4 if elapsed >= 6.5 + state.idle_seconds as f64 => { tx.quit(); false }
        0 => { tx.wake_after(Duration::from_secs_f64((1.5 - elapsed).max(0.001))); false }
        1 => { tx.wake_after(Duration::from_secs_f64((1.5 + state.idle_seconds as f64 - elapsed).max(0.001))); false }
        2 => { tx.wake_after(Duration::from_secs_f64((3.5 + state.idle_seconds as f64 - elapsed).max(0.001))); false }
        3 => { tx.wake_after(Duration::from_secs_f64((5.5 + state.idle_seconds as f64 - elapsed).max(0.001))); false }
        4 => { tx.wake_after(Duration::from_secs_f64((6.5 + state.idle_seconds as f64 - elapsed).max(0.001))); false }
        _ => false,
    }
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let mut cells = Vec::with_capacity(state.count);
    for index in 0..state.count {
        let native = match state.workload {
            Workload::Native => true,
            Workload::Mixed => index % 2 == 0,
            _ => false,
        };
        let glass = matches!(state.workload, Workload::GlassIndependent | Workload::GlassGrouped);
        let content = if glass {
            text("Glass item")
                .size(88.0, 30.0)
                .center()
                .font(TextStyle::new(12.0, 400.0))
                .role("button")
                .focusable(true)
                .on_press(|state: &mut State| state.activations += 1)
        } else if native {
            cx.native_view(format!("native-{index}"), NativeButton::new("Control").width(88.0).height(30.0))
                .on_press(|state: &mut State| state.activations += 1)
        } else {
            text("Control").size(88.0, 30.0).center().role("button").focusable(true)
                .on_press(|state: &mut State| state.activations += 1)
        };

        #[cfg(target_os = "macos")]
        let content = if glass {
            cx.native_glass(GLASS_KEYS[index], 12, content)
        } else {
            content
        };
        #[cfg(not(target_os = "macos"))]
        let content = content;
        cells.push(content);
    }

    let rows = cells.chunks(10).map(|items| row().gap(4.0).children(items.iter().cloned())).collect::<Vec<_>>();
    #[cfg(target_os = "macos")]
    let rows = if state.workload == Workload::GlassGrouped {
        vec![cx.native_glass_group("bench-group", elaris_ui::GlassGroup::new().spacing(8.0).children(rows))]
    } else {
        rows
    };

    let toggle = text(if state.expanded { "Reverse animation" } else { "Run animation" })
        .padding(8.0).role("button").focusable(true)
        .on_press_tx(|state: &mut State, tx: &mut Tx| { state.expanded = !state.expanded; tx.animated(); });
    col().w_full().h_full().padding(16.0).gap(8.0)
        .child(text(format!("{} · {} items · activations {}", state.workload.label(), state.count, state.activations)))
        .child(toggle)
        .child(col().gap(4.0).offset(0.0, if state.expanded { 10.0 } else { 0.0 }).children(rows))
}

fn initial_state() -> State {
    let valid_count = |value: &str| matches!(value, "1" | "5" | "10" | "25" | "50" | "100");
    if let Some(value) = elaris_ui::env::var("ELARIS_NATIVE_BENCH_COUNT")
        && !valid_count(&value)
    {
        eprintln!("unsupported native benchmark count: {value}");
        std::process::exit(2);
    }
    if let Some(value) = elaris_ui::env::var("ELARIS_NATIVE_BENCH_WORKLOAD") {
        if !matches!(value.as_str(), "ordinary" | "native" | "mixed" | "glass-independent" | "glass-grouped") { eprintln!("unsupported native benchmark workload: {value}"); std::process::exit(2); }
        #[cfg(not(target_os = "macos"))]
        if value != "ordinary" { eprintln!("native benchmark workload requires macOS AppKit"); std::process::exit(2); }
    }
    let workload = Workload::from_environment();
    let count = elaris_ui::env::var("ELARIS_NATIVE_BENCH_COUNT").and_then(|v| v.parse().ok())
        .filter(|count| COUNTS.contains(count)).unwrap_or(10);
    State { workload, count, expanded: false, activations: 0, started: None, phase: 0, idle_seconds: elaris_ui::env::var("ELARIS_NATIVE_BENCH_IDLE_SECONDS").and_then(|v| v.parse().ok()).unwrap_or(60) }
}

fn main() {
    let mut spec = AppSpec::new("Native integration benchmark", (980.0, 520.0), initial_state, view);
    if elaris_ui::env::var("ELARIS_NATIVE_BENCH_AUTOMATED").as_deref() == Some("1") { spec.poll = Some(poll); }
    App::new(spec).run();
}
