# Windowed scrolling and compositor investigation

December 11, 2026 · Apple M5 · Darwin 27.2 arm64 · 60 Hz · 2× backing scale

**Keep native page layers as the default.** Rune can sustain a scrolling page on this machine, but the texture path spends browser CPU and GPU time even when the chrome is stationary. The largest verified saving during interaction came from cutting unnecessary UI commits. The measurements do not establish a reduction in isolated input latency.

## Reproduce

The release baseline was 67f755f93 with the titlebar change subsequently committed as 16d0684d6. Both browsers used Ladybird 9cda49ded7e7a5f6608670e077c1b66bade04508 from the same local build. The standalone executable was build/cpp-ladybird/bin/Ladybird.app/Contents/MacOS/ladybird. No engine patches or new dependencies were used.

After the native build described in SETUP.md, run from the repository root. Use fresh output directories and leave the target unobstructed on the main screen. ScreenCaptureKit needs screen recording access. The input modes also require permission to post events and send real wheel events to the foreground window. Avoid interacting with the desktop during a trial.

```sh
export ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib"
export ELARIS_LADYBIRD_RESOURCE_DIR="$PWD/build/cpp-ladybird/bin/Ladybird.app/Contents/Resources"
cargo build --release --locked --features ladybird-bridge
swiftc -parse-as-library -O benchmarks/native/window-motion.swift -o /tmp/window-motion
out=$(mktemp -d)
python3 benchmarks/scripts/window-scroll.py target/release/elaris "$out/scroll"
python3 benchmarks/scripts/window-scroll.py target/release/elaris "$out/split" --split
python3 benchmarks/scripts/window-scroll.py target/release/elaris "$out/wheel" --input wheel
python3 benchmarks/scripts/window-scroll.py target/release/elaris "$out/burst" --input burst
```

The harness seeds a disposable profile. It retains raw host timestamps, Rune frame logs, browser diagnostics and parent CPU samples. The initial experiments used equivalent temporary scripts. The input trials opened the local fixture directly after removing the automatic scroll loop, waited four seconds and captured the next 45 or 540 events. The consolidated harness waits five seconds and uses session restore to control the number of windows. The original probe timestamp preceded its foreground check. The final helper timestamps immediately before posting. Keep the same helper across an A/B pair.

For the renderer comparison I built a separate optimized diagnostic binary with only ELARIS_PERF and ELARIS_REMOTE_LAYERS temporarily permitted by crates/elaris-core/src/dev.rs. Run with ELARIS_PERF=1 and alternate ELARIS_REMOTE_LAYERS=1 and 0 in that build. Stock releases ignore both variables. The exception was removed. The existing texture path provided a working alternative without implementing a second experimental renderer.

## Measurement boundaries

- ScreenCaptureKit samples the target window and compares the middle half of a pixel column at 75% width. The alternating rows in benchmarks/pages/scroll.html give a motion signal even in a split. Only the right pane is sampled. Capture timestamps include WindowServer and capture scheduling. A gap above 25 ms is a long interval at 60 Hz, not proof of a dropped display refresh. In burst mode it can also reflect input spacing.
- The automatic workload scrolls four CSS pixels per animation callback. The comparison used a loopback copy with an extra requestAnimationFrame recorder posting timestamps after warmup. The input workload disables that loop. Isolated injections use 32 pixels approximately every 200 ms. Bursts request four pixels every 15 ms plus scheduling and foreground checks. The first changed sample after each isolated injection estimates input-to-window latency. It excludes hardware input and physical scanout.
- Rune timestamps are host nanoseconds. Count nonzero view entries as builds. For input, include frames from 10 ms before the first injection to 150 ms after the last. CPU is the logged frame thread time. Total is elapsed host frame work. Neither measures GPU completion. Percentiles use nearest rank unless specified. Logging, capture and ambient machine load introduce noise. The samples are short and correlated.

## Wheel invalidation

The host queues new wheel gestures and dispatches deltas for a held handler immediately when input order allows. In both cases an accepted handler normally dirties the view. The page handler sends a mouse command to Ladybird. Ordinary scrolling changes no chrome, yet Rune was rebuilding the browser on nearly every delivered delta. Layout itself was small. In the first burst its p95 was 0.006 ms.

The page handler now calls Tx::live_only when no history swipe is visible. An engine result that begins a swipe invalidates through Browser::poll. While a swipe exists the handler retains normal commits for progress, dismissal and navigation. Internal pages still decline the event. The regression test uses the full view and fake engine, verifies ten deliveries and counts zero rebuilds. The lower-level Runtime::wheel helper initially produced zero deliveries because it scrolls Rune containers directly. Runtime::wheel_event exercises the actual handler route.

Two release runs per build in baseline, changed, changed, baseline order gave 1,080 injections per build. Times below are milliseconds.

| Rapid input | Baseline | Changed |
|---|---:|---:|
| Logged Rune frames | 1,210 | 1,178 |
| View builds by run | 529, 539 | 3, 3 |
| Sum of frame CPU by run | 537, 724 | 428, 322 |
| Frame CPU p50 / p95 / p99 | 0.988 / 1.981 / 2.283 | 0.603 / 1.109 / 1.255 |
| Build p50 / p95 / p99 | 0.630 / 1.315 / 1.547 | 0.244 / 0.450 / 0.579 |
| Host total p50 / p95 / p99 | 1.159 / 2.295 / 2.597 | 0.752 / 1.428 / 1.592 |
| Changed window samples after input | 1,060 | 1,067 |
| Motion gaps above 25 ms | 144 | 106 |
| Motion interval p50 / p95 / p99 / max | 16.87 / 33.64 / 34.51 / 35.37 | 16.73 / 33.19 / 33.73 / 49.37 |

The pooled p95 CPU saving was 44%. The worst observed gap increased. The tail still contains two-refresh gaps. Eliminating rebuilds leaves the host redraw request and input processing intact. Suppressing the entire redraw would risk stranding queued handlers, pending transactions and changes to the overlay.

Three isolated runs per build matched 135 inputs to 135 changes on each side. View builds fell from 201 to 60. Input-to-change p50 / p95 / p99 moved from 25.32 / 39.44 / 41.84 to 26.51 / 38.89 / 42.73 ms. Baseline run medians ranged from 18.84 to 29.62 ms. Treat the isolated timing difference as inconclusive. Early process-directed event injection often produced no motion. Using session events with foreground and window hit checks resolved that failure. Continuous gestures cannot establish a one-to-one input latency distribution.

## Duplicate page work at startup

An unbundled HTTP launch produced two visible surfaces and about 120 engine presentations per second on a 60 Hz display. Both AppState and the incoming URL inbox consumed the first argument. An isolated loopback server recorded two GETs and two completed scroll runs for a single URL. Reserving one matching argument for AppState reduced that to one GET and one completed run. With two distinct URLs each was requested once. A unit test covers missing claims, unmatched claims and intentionally repeated URLs. System events after launch bypass the filter. This saves a complete page load for affected launches. It does not speed up normal restored sessions.

## Native layers versus Rune

With remote layers, Ladybird commits into its own Core Animation context. The bridge reports presentations. The first frame enables the cutout. Rune positions the layer, clip and overlays in the window transaction. Subsequent page motion bypasses the UI renderer. Snapshots still service thumbnails and edge colours.

With Rune, FrameBlitter encodes a full-size Metal copy into a reusable IOSurface. It waits for scheduling so the source stays protected while the GPU reads it. Rune imports the destination, prepares and presents the window, then reports a completed serial so older slots can be released. A new frame can replace an undrawn frame. This introduces a second scheduling boundary and extra bandwidth even without CPU readback. At 694 × 628 CSS pixels and 2× scale a full four-byte copy carries about 6.65 MiB per frame, about 399 MiB/s at 60 Hz before accounting for both reads and writes. Removing the copy without a producer lifetime contract risks starving or overwriting backing stores.

| Automatic scroll | Parent CPU median | Motion intervals | p50 / p95 / p99 ms | Gaps above 25 ms |
|---|---:|---:|---:|---:|
| Standalone Ladybird | 5.0% | 554 | 16.70 / 18.62 / 33.89 | 18 |
| Stock Elaris | 0.7% | 550 | 16.65 / 20.45 / 34.85 | 22 |
| Diagnostic layers | 0.7% | 546 | 16.68 / 19.25 / 20.33 | 2 |
| Diagnostic Rune | 21.55% | 538 | 16.80 / 18.95 / 32.07 | 6 |
| Diagnostic layers, split | 0.7% | 572 | 16.75 / 19.99 / 21.13 | 2 |
| Diagnostic Rune, split | 24.25% | 545 | 16.75 / 19.22 / 20.54 | 3 |

Each row is one window capture of approximately nine seconds. CPU is the median of ten ps samples with one core equal to 100%, excluding helpers. Ladybird used its default 855 × 880 viewport, Elaris 694 × 628 and split panes 343 × 628 each. Treat standalone as a reference. The window sizes and logging differ. The gap variation between two layered runs rules out ranking these paths on a few isolated holds.

The split session contained 20 tabs. Only the two visible pages requested content. This tests deferred restoration and simultaneous composition, not 20 active renderers. Both visible pages had 16.7 ms p99 callback intervals on both paths. During the single and split capture windows the layered runs logged zero Rune draws versus 544 and 550 on the texture path. Rune single-pane acquisition reached 6.23 ms p99 despite a 0.17 ms p95. Its bridge copy stage was 0.79 ms median and 1.08 ms p95 in a steady five-second period. That stage includes CPU scheduling waits.

During 20 targeted sidebar shortcut attempts at 400 ms spacing over scrolling content, the eight-second windows starting five seconds after the first logged frame contained 465 layered and 480 Rune draws. Host total p95 / p99 was 1.99 / 2.29 ms and 1.89 / 2.33 ms respectively. Animation brings much of the same work back to both paths. The script did not verify every toggle visually. Callback intervals over 25 ms numbered zero and one respectively.

A separate single 45-pulse trial on the manual fixture gave input-to-change p50 / p95 / max of 26.00 / 42.04 / 55.46 ms in standalone Ladybird, 33.02 / 41.97 / 42.30 ms in diagnostic layered Elaris and 34.19 / 48.94 / 51.05 ms with diagnostic Rune. These diagnostic binaries predate the wheel optimization. The extra presentation boundary is a plausible source of latency, but the short trials do not establish causality.

## Native profiling and GPU timing

A four-second macOS sample of the browser during automatic scroll mostly found waiting threads. The Metal System Trace attached to the layered host had no application encoding intervals in the steady window. That is expected when a helper owns presentation. An early traced run had 34 callback gaps above 25 ms, compared with one in the initial untraced run. The viewport also changed. I excluded traced runs from pacing comparisons.

I repeated the trace on the Rune path during synthetic rapid wheel input. Use xctrace record with the Metal System Trace template, attach to the browser PID for five seconds and export the following schemas with xctrace export. Resolve XML id/ref elements per table. Join metal-application-command-buffer-submissions to metal-gpu-intervals by command buffer ID and group by submitting thread. For each matched buffer take the earliest GPU start through the latest end, including intervening stalls, and use floor(p × (n − 1)) on the sorted spans.

| Submitting thread | Buffers | GPU span p50 / p95 / p99 / max ms |
|---|---:|---:|
| Browser main | 332 | 1.817 / 4.680 / 5.415 / 7.064 |
| Engine | 290 | 0.188 / 0.412 / 5.085 / 8.345 |
| Rune video completion | 331 | 0.015 / 0.017 / 0.019 / 0.023 |

The command buffers can overlap and their counts differ. Do not sum their percentiles or interpret them as whole GPU frame times. This trace cannot attribute every engine tail to a blit, measure the native compositor's full cost or determine the time photons reached the display. The GPU spans and acquisition tails show why low median CPU work alone cannot justify another presentation pass.

## Decision and remaining work

Retain layered presentation for ordinary pages and Rune for transforms such as Peek, unsupported hosts and effects requiring sampled pixels. The remote layer uses runtime-checked private macOS API and limits backdrop sampling. Linux Wayland subsurfaces and the dmabuf import fallback have different clipping, buffer release and synchronization requirements. Do not assume a shared texture stays valid after the producer reuses it. Keep the CPU fallback.

A replacement should first demonstrate a bounded import and release protocol, reliable presentation timestamps and no extra idle chrome draws. Compare matched viewport sizes with repeated interleaved runs, a frame identifier visible in both panes and native presentation feedback. Require parity on clipping, overlay ordering, scale changes, live resize, hidden-tab eviction and import failure. The existing Rune path has no demonstrated pacing advantage to offset its steady cost.

This investigation did not test Linux, high-refresh or variable-refresh panels, physical trackpad momentum, sustained thermal load, video playback, or a large collection of simultaneously live renderers. Capture-based long intervals still need attribution across engine production, window service and capture itself. The first follow-up is to correlate each presented page serial with display feedback while retaining the low-overhead hosted path.
