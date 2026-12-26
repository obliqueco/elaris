// SPDX-License-Identifier: GPL-3.0-only

//! What one frame of a real Elaris screen costs while someone uses it: hovering tabs, scrolling
//! lists, typing an address, opening a tab. See docs/benchmarks/renderer-performance.md.

use super::*;
use elaris_ui::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use std::hash::Hasher;

const SIZE: (f32, f32) = (1280.0, 860.0);
const WARMUP: usize = 90;
/// Frames read back for the pixel hash.
const HASHED: usize = 6;
/// Screens with something going on in every frame. A number at the end is how many tabs, links or
/// files there are.
const SCREENS: &[&str] = &[
    "tabs-idle",
    "tabs-hover",
    "tabs-hover-300",
    "tabs-scroll",
    "tabs-scroll-300",
    "tabs-scroll-1000",
    "tabs-loading",
    "tabs-loading-1",
    "tabs-loading-300",
    "tabs-loading-1000",
    // The view built again in every frame, as any change of the browser's state does once.
    "tabs-rebuild-10",
    "tabs-rebuild-60",
    "tabs-rebuild-300",
    "tabs-rebuild-1000",
    // A trackpad pull past the top and its return.
    "tabs-bounce",
    // Every tab but the open one asleep, which draws them fainter.
    "asleep-idle",
    "asleep-hover",
    "asleep-scroll",
    "omnibox-typing",
    "settings-scroll",
    "settings-hover",
    "settings-bounce",
    "bookmarks-scroll",
    "bookmarks-hover",
    "bookmarks-fling",
    "bookmarks-bounce",
    "bookmarks-typing",
    "bookmarks-rebuild",
    "bookmarks-rebuild-200",
    "downloads-scroll",
    "downloads-rebuild",
    "downloads-rebuild-200",
];
/// What happens once and then settles.
const ACTIONS: &[&str] = &[
    "tabs-switch",
    "tabs-switch-300",
    "tabs-switch-1000",
    "tabs-open",
    "tabs-open-300",
    "tabs-open-1000",
    // Twenty of the tabs are in a folder that closes and opens.
    "tabs-folder",
    "omnibox-open",
    // Between a website and Settings.
    "pages-switch",
];
/// Times an action is repeated before measuring and while measuring.
const ROUNDS: (usize, usize) = (4, 18);

/// Instructions this thread has retired, where the system says.
fn instructions() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn thread_selfcounts(kind: i32, buffer: *mut u64, size: usize) -> i32;
        }
        let mut counts = [0u64; 2];
        // SAFETY: kind 1 (THSC_CPI) writes two u64s, which is what the buffer holds.
        unsafe { thread_selfcounts(1, counts.as_mut_ptr(), size_of_val(&counts)) };
        Some(counts[0]).filter(|&count| count > 0)
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// How many tabs, links or files `name` asks for, or `usual`.
fn count_in(name: &str, usual: usize) -> usize {
    name.rsplit('-').next().unwrap().parse().unwrap_or(usual)
}

pub(super) fn screen(name: &str) -> AppState {
    use elaris_core::bookmarks::BookmarkId;
    let kind = name.split('-').next().unwrap();
    let route = match kind {
        "settings" => "elaris://settings/keyboard",
        "bookmarks" => "elaris://bookmarks",
        "downloads" => "elaris://downloads",
        _ => "example.com",
    };
    // The windows of one test share a profile, and so the bookmarks an earlier screen added.
    crate::profiles::ProfileShared::reset_test_windows();
    let mut state = AppState::new(Some(route));
    let active = state.browser.active_tab().unwrap().id();
    if matches!(kind, "tabs" | "asleep" | "omnibox") {
        for index in 1..count_in(name, 60) {
            let url = format!("https://site-{index}.example/");
            state.browser.open_tab(&url).unwrap();
        }
        let ids: Vec<_> = state.browser.tabs().iter().map(|tab| tab.id()).collect();
        for &id in &ids {
            let icon = elaris_session::SessionFavicon::new(32, 32, vec![200; 32 * 32 * 4]);
            let tab = state.browser.tab_mut(id).unwrap();
            tab.set_favicon(Some(std::sync::Arc::new(icon)));
            tab.asleep = kind == "asleep" && id != active;
        }
        state.browser.activate_tab(active);
        if name.contains("folder") {
            let folder = state.browser.create_folder(&ids[1..2], "Folder").unwrap();
            state.browser.move_into_folder(&ids[2..21], folder);
        }
    }
    if name.starts_with("tabs-loading") {
        state.browser.tab_mut(active).unwrap().load_progress.value = 0.6;
    }
    if matches!(kind, "bookmarks" | "omnibox") {
        state
            .change_bookmarks(|bookmarks| {
                for index in 0..count_in(name, 5_000) as u64 {
                    let url = format!("https://example.com/{index}");
                    bookmarks.add_link(BookmarkId::BAR, &format!("Link {index}"), &url, index)?;
                }
                Ok(())
            })
            .unwrap();
    }
    match kind {
        "omnibox" if name.contains("typing") => {
            // A window that polls would take the tab for one just arrived at, and close the bar.
            state.sync_omnibox_tab();
            state.open_omnibox(crate::omnibox::Mode::New);
        }
        "downloads" => {
            for index in 0..count_in(name, 5_000) {
                let path = format!("/tmp/file-{index}.bin");
                state.browser.add_saved_file(
                    active,
                    elaris_core::context::ProfileId::DEFAULT,
                    Ok(path.into()),
                );
            }
        }
        "pages" => {
            let settings = "elaris://settings/keyboard";
            state.browser.open_tab(settings).unwrap();
            state.browser.activate_tab(active);
        }
        _ => {}
    }
    state
}

/// The input of one frame of a screen.
pub(super) fn drive(name: &str, runtime: &mut elaris_ui::Runtime<AppState>, frame: usize) {
    // Down for a second, then back up.
    let down = (frame / 60).is_multiple_of(2);
    let sweep = if down { frame % 60 } else { 59 - frame % 60 } as f32;
    let sidebar = name.starts_with("tabs") || name.starts_with("asleep");
    let x = if sidebar { 120.0 } else { 800.0 };
    match name.split('-').nth(1).unwrap() {
        "hover" => runtime.pointer_move(x, 200.0 + sweep * 9.0),
        "scroll" => runtime.wheel(x, 500.0, if down { -9.0 } else { 9.0 }),
        "rebuild" => runtime.update(|_, _| {}),
        gesture @ ("bounce" | "fling") => {
            use elaris_ui::GesturePhase::{Began, Ended, Moved};
            let fling = if down { -160.0 } else { 160.0 };
            let (dy, phase) = match frame % 60 {
                0 => (12.0, Began),
                1..=14 => (if gesture == "fling" { fling } else { 14.0 }, Moved),
                15 => (0.0, Ended),
                _ => return,
            };
            runtime.pointer_move(x, 500.0);
            let event = elaris_ui::WheelEvent::new(0.0, dy).at(x, 500.0);
            runtime.wheel_event(event.phase(phase).precise(true));
        }
        // The address bar takes the keyboard as it opens.
        "typing" if frame == 0 && name.starts_with("bookmarks") => {
            runtime.update(|_, tx| tx.focus(crate::ui::BOOKMARKS_SEARCH, false));
        }
        // A letter at a time, and at the end from the start again over what was typed.
        "typing" if frame % 6 == 5 => {
            let text = "example.com/12";
            let typed = frame / 6 % text.len();
            let state = &mut runtime.state;
            let field = match name.starts_with("bookmarks") {
                true => &mut state.bookmarks.page.search,
                false => &mut state.omnibox.input,
            };
            let heard = typed == 0 || field.text.starts_with(&text[..typed]);
            assert!(heard, "{name} doesn't hear the keys: {:?}", field.text);
            if typed == 0 {
                field.set_selection(0, field.text.len());
            }
            runtime.ime(elaris_ui::Ime::Commit(text[typed..=typed].into()));
        }
        _ => {}
    }
}

/// Does the action `name` for the `round`th time. Every other one takes the one before it back.
pub(super) fn act(name: &str, state: &mut AppState, round: usize) {
    let back = !round.is_multiple_of(2);
    match name.split('-').nth(1).unwrap() {
        "switch" => {
            let tabs = state.browser.tabs();
            let id = tabs[(round + 1) * 7 % tabs.len()].id();
            state.browser.activate_tab(id);
        }
        "open" if name.starts_with("omnibox") => match back {
            true => state.omnibox.close(),
            false => state.open_omnibox(crate::omnibox::Mode::New),
        },
        "open" if back => state.close_now(state.browser.tabs().last().unwrap().id()),
        "open" => {
            state.browser.open_tab("https://opened.example/").unwrap();
        }
        "folder" => state.toggle_folder(state.browser.folders()[0].id),
        _ => unreachable!("{name}"),
    }
}

/// One frame's cost.
struct Sample {
    /// Thousands of instructions the runtime's frame took, and drawing it.
    update: Option<f64>,
    render: Option<f64>,
    /// Microseconds the runtime's frame took.
    time: f64,
    /// Whether it ran the view.
    rebuilt: bool,
}

/// An action one way, there or back.
#[derive(Default)]
struct Way {
    rounds: Vec<Vec<Sample>>,
    /// The most layer passes and layer bytes a frame took.
    layers: (usize, u64),
}

/// The window a screen is drawn in.
struct Stage {
    gpu: Gpu,
    target: Offscreen,
    renderer: Renderer,
    runtime: elaris_ui::Runtime<AppState>,
    /// The most layer passes and layer bytes a frame took.
    layers: (usize, u64),
}

impl Stage {
    fn new(name: &str, dark: bool, scale: f32) -> Self {
        let gpu = Gpu::headless();
        let (width, height) = ((SIZE.0 * scale) as u32, (SIZE.1 * scale) as u32);
        let env = elaris_ui::Env::new(dark, scale);
        Self {
            target: Offscreen::new(&gpu.device, width, height),
            renderer: Renderer::new(&gpu.device, OFFSCREEN_FORMAT),
            runtime: elaris_ui::Runtime::new(screen(name), crate::ui::view, SIZE, env),
            layers: (0, 0),
            gpu,
        }
    }

    /// Runs and draws a frame that starts with `input`. Says too whether more frames follow.
    fn frame(&mut self, input: impl FnOnce(&mut elaris_ui::Runtime<AppState>)) -> (Sample, bool) {
        let since = |start: Option<u64>| Some((instructions()? - start?) as f64 / 1e3);
        let generation = elaris_ui::commit_generation();
        let (count, start) = (instructions(), std::time::Instant::now());
        input(&mut self.runtime);
        let more = self.runtime.frame(1.0 / 60.0);
        let (update, time) = (since(count), start.elapsed().as_secs_f64() * 1e6);
        let rebuilt = elaris_ui::commit_generation() != generation;
        let count = instructions();
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        self.renderer
            .render_runtime_to_offscreen(device, queue, &self.target, &mut self.runtime);
        let render = since(count);
        // What the next frame reuses then doesn't depend on how far behind the GPU is.
        device
            .poll(elaris_ui::wgpu::PollType::wait_indefinitely())
            .unwrap();
        let stats = self.renderer.layer_stats();
        self.layers.0 = self.layers.0.max(stats.extra_passes);
        self.layers.1 = self.layers.1.max(stats.live_bytes);
        let sample = Sample {
            update,
            render,
            time,
            rebuilt,
        };
        (sample, more)
    }
}

/// The value `part` of the way through `samples` in order, or `-` when one is missing.
fn at(samples: impl Iterator<Item = Option<f64>>, part: f64) -> String {
    let Some(mut samples) = samples.collect::<Option<Vec<_>>>() else {
        return "-".into();
    };
    samples.sort_by(f64::total_cmp);
    let index = (samples.len().max(1) - 1) as f64 * part;
    samples
        .get(index as usize)
        .map_or("-".into(), |value| format!("{value:.0}"))
}

fn print(name: &str, cells: &[String]) {
    let cells: String = cells.iter().map(|cell| format!("{cell:>9}")).collect();
    println!("{name:<22}{cells}");
}

fn measure_screen(name: &str, stage: &mut Stage, frames: usize) {
    for frame in 0..WARMUP {
        stage.frame(|runtime| drive(name, runtime, frame));
    }
    stage.layers = (0, 0);
    let mut hash = std::hash::DefaultHasher::new();
    let samples: Vec<_> = (0..frames)
        .map(|frame| {
            let (sample, _) = stage.frame(|runtime| drive(name, runtime, WARMUP + frame));
            if frame.is_multiple_of((frames / HASHED).max(1)) {
                hash.write(&stage.target.read(&stage.gpu.device));
            }
            sample
        })
        .collect();
    let update = |part| at(samples.iter().map(|s| s.update), part);
    let time = |part| at(samples.iter().map(|s| Some(s.time)), part);
    let mean = samples.iter().map(|s| s.time).sum::<f64>() / frames as f64;
    let rebuilt = || samples.iter().filter(|s| s.rebuilt);
    print(
        name,
        &[
            update(0.5),
            update(0.95),
            at(samples.iter().map(|s| s.render), 0.5),
            time(0.5),
            format!("{mean:.0}"),
            time(0.95),
            time(1.0),
            format!("{:.2}", rebuilt().count() as f64 / frames as f64),
            at(rebuilt().map(|s| Some(s.time)), 0.5),
            stage.layers.0.to_string(),
            (stage.layers.1 / 1024).to_string(),
            format!("  {:016x}", hash.finish()),
        ],
    );
}

fn measure_action(name: &str, stage: &mut Stage) {
    // Longer than any of Elaris's own motion.
    const LIMIT: usize = 180;
    for _ in 0..WARMUP {
        stage.frame(|_| {});
    }
    // Doing it and taking it back cost different amounts, so each is a line of its own.
    let mut ways: [Way; 2] = Default::default();
    for round in 0..ROUNDS.0 + ROUNDS.1 {
        stage.layers = (0, 0);
        let (first, mut more) =
            stage.frame(|runtime| runtime.update(|state, _| act(name, state, round)));
        let mut samples = vec![first];
        while more && samples.len() < LIMIT {
            let (sample, again) = stage.frame(|_| {});
            samples.push(sample);
            more = again;
        }
        if round >= ROUNDS.0 {
            let way = &mut ways[round % 2];
            way.rounds.push(samples);
            way.layers.0 = way.layers.0.max(stage.layers.0);
            way.layers.1 = way.layers.1.max(stage.layers.1);
        }
    }
    let worst = |round: &Vec<Sample>| round.iter().map(|s| s.time).fold(0.0, f64::max);
    let mean = |round: &Vec<Sample>| round.iter().map(|s| s.time).sum::<f64>() / round.len() as f64;
    for (Way { rounds, layers }, end) in ways.iter().zip(["", "-back"]) {
        print(
            &format!("{name}{end}"),
            &[
                at(rounds.iter().map(|round| round[0].update), 0.5),
                at(rounds.iter().map(|round| round[0].render), 0.5),
                at(rounds.iter().map(|round| Some(round[0].time)), 0.5),
                at(rounds.iter().map(|round| Some(worst(round))), 0.5),
                at(rounds.iter().map(|round| Some(worst(round))), 1.0),
                at(rounds.iter().map(|round| Some(mean(round))), 0.5),
                at(rounds.iter().map(|round| Some(round.len() as f64)), 0.5),
                layers.0.to_string(),
                (layers.1 / 1024).to_string(),
            ],
        );
    }
}

/// Prints what each screen costs per frame, and what each action costs until it settles, once for
/// doing it and once for taking it back. `kinstr` is thousands of instructions this thread retired,
/// `us` microseconds.
///
/// `ELARIS_SCREEN_COSTS` names one of them, `ELARIS_SCREEN_FRAMES` how many frames a screen gets,
/// `ELARIS_SCREEN_SCALE` the window's scale and `ELARIS_SCREEN_DARK=1` the dark appearance.
///
/// ```sh
/// cargo test --locked --release screen_costs -- --ignored --nocapture
/// ```
#[test]
#[ignore = "manual screen timing; see docs/benchmarks/renderer-performance.md"]
fn screen_costs() {
    let set = |name: &str| std::env::var(name).ok();
    let only = set("ELARIS_SCREEN_COSTS");
    let frames = set("ELARIS_SCREEN_FRAMES").map_or(120, |n| n.parse().unwrap());
    assert!(frames > 0, "ELARIS_SCREEN_FRAMES must be at least 1");
    let scale = set("ELARIS_SCREEN_SCALE").map_or(2.0, |scale| scale.parse().unwrap());
    let dark = set("ELARIS_SCREEN_DARK").is_some_and(|dark| dark == "1");
    let asked = |name: &&&str| only.as_ref().is_none_or(|only| only == **name);
    let titles = |cells: &[&str]| cells.iter().map(|&cell| cell.into()).collect::<Vec<_>>();
    print(
        "screen",
        &titles(&[
            "kinstr", "p95", "render", "us", "mean", "p95", "max", "rebuilds", "us then", "passes",
            "layer kB", "  pixels",
        ]),
    );
    for name in SCREENS.iter().filter(asked) {
        measure_screen(name, &mut Stage::new(name, dark, scale), frames);
    }
    print(
        "action",
        &titles(&[
            "kinstr", "render", "first us", "worst us", "max", "mean", "frames", "passes",
            "layer kB",
        ]),
    );
    for name in ACTIONS.iter().filter(asked) {
        measure_action(name, &mut Stage::new(name, dark, scale));
    }
}
