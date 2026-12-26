# Benchmarks

For input dispatch, Metal drawable waits and the optional warmed pacing check, see the [phase three report](../docs/performance/phase-three.md).

For the automated 60 Hz pacing check and individual stall traces, see the [phase two report](../docs/performance/pacing.md).

For release wheel latency, native window captures and the compositor comparison, see the [windowed scrolling report](../docs/performance/windowed-scroll.md).

For the alpha.5 restored-tab performance change and its measured limits, see the [alpha.5 performance report](alpha5-performance.md).
For app launch time, see the [macOS startup benchmark](startup-macos.md) and its reproducible window-timing helper.
For native browser-chrome profiling, use the [Elaris UI performance-run guide](ui-performance.md).
For what each part of a frame costs, offscreen and in a window, and for comparing two builds, see the [renderer baseline](../docs/benchmarks/renderer-performance.md).
For what one tab costs to open and keep with content blocking, see the [tab cost benchmark](tab-cost.md).
For memory and CPU with dozens of real sites open, see the [many-tabs benchmark](many-tabs.md).
For navigation, search and video playback in Elaris and stock Ladybird, see [site tasks](#site-tasks).

Pages for measuring how smoothly Elaris shows web content. Run one with timing on:

```sh
ELARIS_PERF=1 ./elaris run "file://$PWD/benchmarks/pages/scroll.html"
```

Every 5 seconds Elaris prints timings to the terminal, separately for the UI thread (`main`) and
the engine thread (`elaris-engine`). See `docs/performance/webview.md` for what each line means
and for past results.

| Page | What it exercises | Healthy result (60 Hz display) |
|---|---|---|
| `css-animation.html` | A CSS animation | `shown` ≈ 60/s, `skipped 0`, `Drawn` p50 ≈ 16.7 ms |
| `js-animation.html` | A `requestAnimationFrame` animation driven by script | Same as above |
| `scroll.html` | The page scrolling itself every frame | Same as above |
| `idle.html` | Nothing moving | Almost no lines: both threads sleep |
| `color-scheme.html` | `prefers-color-scheme`, by CSS and by script | Both lines match the appearance picker, and change with it |
| `passkeys.html` | WebAuthn `create()` / `get()` timings and feature support | Support table all true; runs succeed. Needs `http://localhost`, not `file://` (see below) |

Passkeys need a secure context, so serve `passkeys.html` instead of opening it as a file:

```sh
python3 -m http.server 8123 --directory benchmarks
./elaris run http://localhost:8123/pages/passkeys.html
```

Real sites are worth checking too, by scrolling them with a touchpad. `https://slaterlabs.dev` (a
Next.js site) was used for the measurements in the performance notes.

Keep the window in front while measuring: Rune stops drawing a covered window.

## Site tasks

Use a [full Elaris build](../SETUP.md) and a separate, clean [Ladybird build](https://github.com/LadybirdBrowser/ladybird/blob/master/Documentation/BuildInstructionsLadybird.md)
at the same engine revision. The bridge build includes Elaris patches. Set `STOCK` to the
unmodified checkout. Verify its revision and working tree **before building**; the runner
cannot establish the provenance of a binary. Record both revisions, OS and date with results.

```sh
git rev-parse HEAD HEAD:vendor/ladybird
git -C "$STOCK" rev-parse HEAD   # must match the second hash above
git -C "$STOCK" status --porcelain   # must be empty
```

Run on a desktop or under Xvfb. Pass the actual executables (inside the app bundles on
macOS). Example for a Linux x64 source build, from the Elaris root:

```sh
libs="$PWD/build/cpp-ladybird/lib:$PWD/vendor/ladybird/Build/release/vcpkg_installed/x64-linux-dynamic/lib"
LD_LIBRARY_PATH="$libs" python3 tools/site_tasks.py target/debug/elaris \
  "$STOCK/Build/release/bin/ladybird" > local.json
```

The runner launches one browser at a time with a fresh temporary profile, clears the library
path override for Ladybird and waits for the UI and Hub to exit before removing the
profile. If it cannot verify shutdown with `ps`, it stops and prints the retained
profile path.

The default run serves its fixtures on loopback. It disables content blocking, Elaris automatic update checks and
downloads, and Ladybird background networking in the temporary profiles. These settings
do not enforce network isolation. Use an external network restriction if you need that
guarantee. Live runs keep the browsers' defaults.

The local page follows a link and submits a search containing spaces and `&` into
separate frames, checks each destination's heading, and requires a muted H.264 clip to advance
and end. The fixture doesn't check keyboard input, visible pixels or audio output.
CI tests the runner and HTTP exchange with stand-in clients; running the actual comparison
requires both browsers.

For an optional interactive run, add `--live` before the redirection and save to `live.json`.
Stay signed out. Wait for each prompt; the runner discards queued input before showing it.
Follow the instructions on GitHub, Wikipedia and YouTube, then enter
`pass` for a completed task or `fail` for an observed failure.
Use `consent` for a consent wall without accepting it, and `inconclusive` for a login prompt,
challenge, outage or uncertain result. Early exits and autoplay denials are inconclusive.
Missing results after `--timeout` seconds per launch (default 60) are `timeout`.

JSON pairs the two observations per task. Exit 0 means all passed, 1 means at least one
failed, and 2 means incomplete evidence or a usage error. Repeat a difference in fresh
profiles before attributing it to Elaris. Keep live checks out of required CI.

## Memory audit

Run with an isolated data directory so restored tabs and browsing data do not affect the baseline.

```sh
audit_dir=$(mktemp -d)
ELARIS_DATA_DIR="$audit_dir/profile" ELARIS_PERF=1 \
  ./elaris run "file://$PWD/benchmarks/pages/idle.html" 2>"$audit_dir/perf.log"
```

In a second terminal, find the actual Elaris PID with `ps -ax -o pid,ppid,comm`.
Use the PID of the Elaris binary, excluding the launcher and Cargo. Set `audit_dir`
to the path created above and `elaris_pid` to that PID. Sample each phase into its own CSV.

```sh
python3 benchmarks/scripts/sample-processes.py "$elaris_pid" idle_1 \
  >"$audit_dir/idle_1.csv"
```

Keep the window size, display scale, and refresh rate fixed. Record them alongside the
Elaris commit, OS, and build profile. Allow ten seconds to settle before sampling each
steady state. Use the same address for each idle tab, open each in the foreground, and
wait for its first frame before opening the next. Repeat the sequence in a fresh profile.

| Phase | Procedure |
|---|---|
| `idle_1` | Sample one loaded idle page. |
| `idle_10`, `idle_20` | Sample at ten and twenty loaded idle pages. |
| `switch` | Start sampling, then cycle through ten loaded tabs, one per second. |
| `after_close` | Close ten loaded tabs and sample once settled. Compare with the earlier ten-tab sample. |
| `split_before`, `split_active`, `split_after` | In a fresh run, load the CSS and JS animation pages. Sample both tabs in single-pane mode, then use the tab context menu to split and select the other tab, then sample after exiting Split View. Compare `Drawn`, `Copy`, and `Set` in the timing log. |
| `peek_before`, `peek_cycles`, `peek_after` | In a fresh run, open `links.html`. Shift-click its link to open Peek and press Escape to dismiss. Sample before opening Peek, during five open/close cycles of two seconds each (use `--samples 20`), and after dismissal and settling. |

CSV rows keep Elaris separate from each descendant. Identify Ladybird helpers by the
command column. RSS includes shared resident mappings, so summing helper RSS can
double-count memory. `ps_cpu_percent` is the OS's reported CPU estimate, which may
reflect usage outside the sampling interval. The sampler observes child processes
while they remain descendants of Elaris.

On Linux, add `--linux-memory-detail` to append private resident memory
(`Private_Clean + Private_Dirty`) and proportional set size (PSS, which apportions
shared pages). An unreadable or exited process leaves these fields blank, not zero.
Use the Elaris row on its own for UI-process memory; use the sum of PSS across the
process tree for the browser workload, only when every process was readable.
On macOS, record physical footprint separately from RSS. Do not compare it
directly to Linux private resident memory or Windows private working set.

For before/after idle comparisons, use the same release build settings, OS, display,
window size and profile setup. Measure a fresh New Tab and one loaded local idle
fixture separately. Let each settle for ten seconds, then sample 60 times at one-second
intervals. Repeat at least three times. Pair the memory result with warm-launch and
tab-switch timings from the same machine, so lower idle memory does not hide a slower
first frame after idle.

The `[perf surfaces]` lines record visible and hidden engine views and the RGBA payload
of their latest Rune frames. They appear on view lifecycle and visibility commands and
when frame dimensions change. Counts cover live engine views, including Peek views,
and exclude lazy tabs that have yet to open a view. Payload bytes exclude thumbnail
cache, allocator overhead, Rune atlases, GPU textures and Ladybird-owned buffers.
`spare_rgba_bytes` separately reports the capacity of the engine's single reusable bitmap
buffer at the time of the sample, not an additional frame per view.
Compare these counters with the corresponding RSS samples to investigate which
memory changes track frame retention.

### Hidden-frame eviction

For bitmap frames and macOS GPU copies without remote layers, Elaris keeps the two most
recently hidden full-resolution frames. Older hidden views
keep a full-page fallback with a maximum side of 160 pixels, and switching back shows
the page's current frame again at once. In a development build, set
`ELARIS_EVICT_HIDDEN_FRAMES=0` for a baseline run with eviction disabled.

Run the same sequence in both modes with fresh profiles and `ELARIS_PERF=1`. Confirm the
number of live views in the log before comparing RSS. Add `fallback_rgba_bytes` to
the full-resolution payload when accounting for bitmap images. These RGBA counters do
not include IOSurfaces. For GPU copies on macOS, compare physical footprint and the
resident `IOSurface` row of `vmmap -summary <browser-pid>` at the same tab counts. With eviction
enabled, `EvictFrame` measures copying and downsampling a hidden frame and
`RestoreFrame` measures the engine's attempt to restore it on activation. Neither
timing includes UI input dispatch or presentation. Use contrasting pages during rapid
switching to check for blank frames and confirm both Split View panes and Peek still
paint and dismiss.
