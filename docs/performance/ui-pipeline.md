# Elaris UI performance diagnostics

## Frame measurements

```text
OS event / worker wake
  → host event loop and input routing
  → redraw scheduling and display pacing
  → surface or drawable acquisition
  → Runtime motion update
  → queued events, poll, view, commit, layout, text, paint, apply
  → resource uploads and scene construction
  → GPU command encoding and queue submission
  → platform presentation feedback, where supported
```

`frame-profile` reuses the existing frame recorder and platform hooks. Recording is off by default; enable it through `AppHandle::performance()` or set `RUNE_PERF_CAPTURE` to a local path. The inspector can export a snapshot while the browser remains open; the environment-configured path is written on orderly shutdown. A frame record contains scalar values only, not a view tree, GPU handle, URL, page title, page content, typed input, credentials, browsing history, or a window key.

Nested stages overlap: `Commit` contains `View`, `Layout`, and `Text`; `Layout` can contain text measurement; `Runtime` contains those phases. Do not sum inclusive stage durations. `Submit` measures CPU queue submission, not GPU execution. CPU budget overrun compares UI-thread CPU time to the current display interval. It does not indicate a presentation miss.

The native GPU timing path uses a bounded asynchronous timestamp-query pool. It reuses the pool in the native-surface renderer when one exists; a regular UI-only renderer uses a standalone timer without creating video pipelines. When `TIMESTAMP_QUERY` is supported, `gpu_render_pass` spans the first Elaris render pass (including isolated layer passes, when present) through the frame pass. It includes browser chrome and imported surfaces drawn through that pass, but does not separate those workloads. When `TIMESTAMP_QUERY_INSIDE_ENCODERS` is also supported, `gpu_execution` spans frame command-encoder creation through its final submission timestamp. This is command-buffer execution, not all work submitted to the GPU queue before the encoder. Unsupported query modes, saturated slots, and unmappable results stay unavailable. Drawable acquisition, CPU submission, and presentation remain separate measurements. Results are matched to their original window, frame, and capture generation; late results for reset, closed, or evicted records are discarded. Query readback is asynchronous and adds no per-frame disk write or synchronous GPU wait.

Resource observations have two distinct scopes. `gpu_resources` contains shared wgpu-device live counters for textures, buffers, and pipelines; Vulkan exposes estimated texture/buffer bytes and allocation counts, Direct3D 12 exposes estimated bytes, and Metal exposes neither. These capability gaps serialize as `null`, not zero. Sampled allocation and release totals are net live-count changes between frame samples; short-lived churn can be missed. The first sample after recording starts establishes a live baseline, so existing resources do not appear as capture allocations. `layer_targets` on each frame reports the owning window renderer's active, retained, and spare isolated layer-target objects, including estimated target and filter-scratch bytes. Its peak counts and bytes are maxima observed during the current recording generation, including after the peak frame leaves the bounded history. Allocation, release, and reuse totals count pooled target objects and are cumulative over that renderer's lifetime; per-frame deltas are baselined within each recording generation and are unavailable on the first sample. These estimated bytes are not physical GPU residency. Glyph/image atlases and caches are not classified separately, and external Ladybird-owned backing surfaces are excluded from Elaris allocation ownership (their wgpu wrappers can appear in shared-device counters).

Frame scheduling follows each window's current display timing when the platform reports it. The Linux Wayland/X11 and Windows poll pacers use the selected monitor's interval without a fixed refresh-rate range; Windows' 1–8 ms DXGI polling interval only collects in-flight presentation feedback and does not pace rendering. macOS uses its per-window display link. Elaris updates each browser window's Ladybird refresh hint from known per-frame intervals on macOS and Linux, so a window move or rate change reaches its pages. AppKit's initial maximum-rate query is left unavailable when it returns zero. The browser currently initializes Ladybird's page/video pacing hint to 60 Hz until a known per-window rate arrives; Ladybird also sanitizes invalid hints to that default. This is a documented engine-interface fallback, not the Elaris UI scheduler's rate: Elaris frame captures keep unknown refresh and target intervals unavailable, and its scheduler uses a bounded anti-spin timer without claiming a display rate. The iOS display link uses the associated scene's display and the system's default frame-rate range, which follows the display and is retargeted when the scene moves. Linux CPU-first windows use compositor frame callbacks when available, then the reported monitor interval, and this same anti-spin fallback when neither exists. Physical high-refresh validation is still required on each supported platform. macOS Low Power Mode and thermal pressure remain explicit power-saving pacing policies; normal mode follows the display cadence.

## Redraw causes and frame association

The window keeps a fixed-size pending request batch. At frame entry, the earliest request time and per-cause counters move into that attempt. Further requests during processing accumulate in a fresh pending batch for the next frame. A successful draw consumes the in-flight batch, a missed frame restores it for retry, and a frame that confirms cached pixels are unchanged consumes its batch while keeping later requests pending. This preserves causes across actual retries without attributing a completed no-op attempt to a later rendered frame. A frame without a tracked request uses current host state to classify the fallback cause: active runtime/compositor motion is `animation`, a pending commit is `reactive_state`, a live resize is `window_resize`, and otherwise it is `platform_request`.

| Cause | Meaning and derived request count |
| --- | --- |
| `initial_window` | First window draw; counted as layout and paint work requested. |
| `pointer_input`, `keyboard_input`, `reactive_state`, `animation` | Known host/runtime request sources; counted as paint requests. |
| `window_resize`, `layout_invalidation` | Geometry or explicit layout cause; counted as layout and paint requests. |
| `paint_invalidation`, `theme_change`, `overlay_update` | Known paint-facing change; counted as paint requests. |
| `external_surface_update` | A visible native surface advanced its content revision since the previous presented frame; counted once per changed surface and separately from UI paint. Intermediate latest-wins frames may be coalesced before the UI observes them. |
| `explicit_request`, `platform_request` | Application or platform request; counted as paint requests. |
| `unclassified` | Existing request call sites where the cause cannot be distinguished safely. |

External-surface attribution compares content revisions only with the previous presented frame in the same continuous recording interval. The first compared frame after capture start, resume, or clear establishes a baseline and contributes no external-surface update count; changes before that baseline are intentionally omitted. Frames drawn by the compositor remain excluded.

The derived layout/paint counters describe request categories, not proof that the next frame performed that much work. Existing stage timings show the work that actually ran. `total_requests`, `distinct_causes`, and `coalesced_requests` describe the requests merged into one frame. Counts use fixed-size integers; there are no per-request strings or allocations.

The 600-frame per-window history reports request rate, per-cause request rates and affected frames, layout/paint/external-surface counts, coalescing, and rendered frame rate for frames with active animation tracks. It also separates request counts on frames with and without active store tracks. CPU frame durations and frame intervals can be compared across those groups. A page may keep changing its native surface while browser chrome has no active animation tracks; those updates appear as external surface changes. This is correlation, not evidence that an animation caused the cost.

Elapsed rates, frame intervals, and animation FPS sum only adjacent samples from the same recording generation. Paused, disabled, or cleared capture gaps do not lower rates or appear as frame intervals; the first sample after a gap has no interval to its predecessor.

## Animation measurements

Instrumentation attaches to `AnimationStore`'s existing schedule, retarget, settle, direct-set, and track-removal boundaries. `active_tracks` is the store's active track count after the runtime motion update; it counts tracks, not user-visible interactions, and can include delayed tracks waiting to begin. Started/retargeted/completed/cancelled counts are track events during that recorded frame. One interaction can affect several tracks. On hosts without explicit requests, a scheduled frame is attributed to animation when the runtime or compositor reports active motion.

`animation_update` brackets `Scene::frame`: track sampling plus the scene's animation/presence bookkeeping. Its wall and UI-thread CPU durations exclude the following view commit, layout, text, paint, and apply scopes. The runtime may step motion more than once during a frame; measurements are accumulated once. Scroll, compositor, and native web content activity can keep a window active without increasing the animation-store track count.

With `frame-profile`, `AnimationStore` track lifecycle counters carry a fixed source id: `unclassified`, `sidebar`, `tabs`, `hover`, `panels`, `split_view`, `favourites`, `downloads`, `loading`, `animated_icons`, `viewport`, or `browser_chrome`. The id is an enum value; the exported label comes from a static table. Captures include starts, retargets, completions, cancellations, active tracks, and active tracks whose node was not painted. If one source is active or changing in a frame, animation redraw requests are associated with that source as a temporal correlation, not proof that it caused the request. A fixed-size source table is stored with the frame; source ids do not add per-frame strings or allocations. The recorder and source counters remain off unless performance recording is enabled.

These lifecycle counters cover `AnimationStore` tracks. Animated SVG icon playback uses separate `PaintState` playback clocks and is not yet included in these per-source counts or lifecycle events; the `animated_icons` id labels only track-backed motion carrying that tag. The older captures predate both the source ids and this instrumentation boundary, so neither identifies SVG-clock activity.

## Scheduling and presentation

The recorder preserves monotonic timestamps for the earliest redraw request, CPU processing start, CPU present-path completion, requested presentation target, and actual presentation feedback. `request_to_processing` measures request-to-processing delay. Existing acquire, submit, frame-start interval, and stage measurements remain separate. Missing targets, refresh intervals, thread CPU readings, or feedback remain `null`.

When both target and actual feedback exist, each frame receives one classification:

| Classification | Rule |
| --- | --- |
| `on_time` | Actual presentation is at or before target. |
| `late_within_refresh` | Actual is after target by less than the frame's refresh interval. |
| `late_by_refresh` | Actual is at least one refresh interval after target. |

The compatibility field `missed_deadline` is `true` only for `late_by_refresh`, `false` for the other classifiable cases, and `null` when classification is unavailable. `observed_present_interval` is the gap between actual presentation timestamps in feedback-time order, even if callbacks arrive out of frame-sequence order. A late target classification is not by itself proof that a user saw a dropped frame; inspect actual presentation intervals, active/idle state, and the interaction. Intentional idle time is not counted as a dropped frame.

On macOS the target comes from Core Video's display-link output timestamp, which Apple describes as the display time for a frame, and actual feedback comes from Metal's drawable `presentedTime`, the host time when it was displayed onscreen ([Core Video](https://developer.apple.com/documentation/corevideo/cvdisplaylinkoutputcallback), [Metal](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime)). Targets and feedback are converted to the same host monotonic clock and correlated through the drawable/frame sequence. The callback reports `presentedTime == 0` for an unpresented or dropped drawable; those values remain unavailable. Other platform paths report feedback only when their existing presentation source can match an individual frame. The refresh interval is read per frame; the recorder does not assume a fixed rate.

### Phase 2B late-presentation investigation

The Phase 2B macOS capture has 193 classifiable frames: 165 actual timestamps are about 16.67 ms after target, despite a 2.655 ms mean and 5.091 ms p95 CPU frame time. In that file the median actual presentation interval is 16.667 ms; 11 adjacent intervals exceed 25 ms, but the capture lacks causes needed to distinguish idle gaps from active misses. The bounded follow-up capture is materially different: only 5 of 553 classifiable frames are a full refresh late, with a 16.667 ms median presentation interval.

The source timestamps have distinct semantics and use the host monotonic clock: Core Video supplies the time for the frame to output, while Metal reports when the drawable appeared onscreen. The existing hook associates target and feedback through the recorded frame and drawable sequences. The two captures do not support one fixed clock-conversion offset or a universal association error. The first capture's roughly one-refresh target offset is present in the measurements; CPU work and drawable acquisition are too short to explain it. GPU execution time is unavailable, and request-to-processing time was not recorded in Phase 2B, so a missed CPU-side schedule versus late GPU or platform presentation cannot be separated. The mostly refresh-paced on-screen cadence does not prove that users saw a dropped frame. Keep target offset, actual interval, and CPU budget as separate measurements.

Phase 2C adds the missing timing context and uses three presentation classes. In the quiet static-page capture below, none of the 98 frames with feedback was a full refresh late. This does not retroactively identify the cause of the Phase 2B offsets; it shows that they are not a constant offset reproduced by every macOS run. No scheduling rewrite was made.

### Phase 2C macOS runtime captures

Captures use the release browser with the local static fixture. They contain scalar timing and cause data only; the page address and page content are absent.

| Capture | Frames | Requests and activity | CPU and presentation |
| --- | ---: | --- | --- |
| [`phase-2c-macos-idle-static.json`](captures/phase-2c-macos-idle-static.json) | 112 over 138.8 s | 126 requests (0.91/s); 93 animation-attributed, 27 unclassified; 97 frames had active tracks (6 started, 4 retargeted, 6 completed). No external surface changes. | CPU mean 0.918 ms, p95 1.488 ms. Of 100 frames with actual feedback, 98 had targets: 90 on time, 8 late within one refresh, none at least one refresh late. Twelve frames lack actual feedback. Presented interval p50 16.667 ms, p95 16.671 ms. |
| [`phase-2c-macos-tab-open-close.json`](captures/phase-2c-macos-tab-open-close.json) | 12 | Tab opened with the static fixture and closed; 21 requests, mostly pointer and keyboard input. | CPU mean 1.143 ms, p95 5.189 ms. Seven frames have actual presentation timestamps and six observed intervals; targets are unavailable for all frames, so target-based classification is unavailable. Interval p50 1,033.330 ms, p95 20,583.269 ms. |

The old static capture has no source ids, but its timeline separates startup settling from steady idle. All 93 animation-attributed redraw requests occur in the first 1.952 s; 92 are on frames with active tracks and one is on the frame where the final three tracks complete. Those frames contain six starts, four retargets, and six completions. The remaining 136.9 s contain no animation-attributed redraws, though nine frames still occur for other causes. There are no external surface updates. This rules out a recurring animation loop in that capture; it does not identify which UI source owned the startup tracks because the file predates source attribution. The 27 unclassified requests remain unattributed. The tab capture has real presentation feedback but no target timestamps; its long observed intervals span time between actions and do not provide a target-offset comparison.

A prior native release-browser session loaded the same local fixture and exercised tab creation, drag reordering and closure; sidebar resizing and collapse/expand; favourite add/remove; split-view entry and divider resizing; and the Downloads panel opening/closing. That process exited with SIGBUS and produced no configured export. These actions are not represented in the two capture files above, so no per-scenario metric comparison is claimed.

### Phase 2C.1 validation status

Three macOS release-browser crash reports from 2026-12-02 have the same main-thread ARM64 `EXC_BAD_ACCESS` / SIGBUS. `ESR` reports `(PC alignment)`; the program counter, fault address, and `x16` all equal `0x0bad4007`, an invalid instruction target rather than a normal data address. The stack reaches it during ImageIO `PNGReadPlugin::InitializePluginData`, through IconServices' `ISIcns` image decode, while AppKit instantiates an `NSAlert` nib and its placeholder `NSImageView`; `quit_guard` from the Cmd+Q key equivalent created the alert. The alert is constructed before Elaris requests tab closure, so the active stack is not in window/renderer teardown. The app bundle is ad-hoc/linker-signed without the hardened-runtime flag; that is an environment condition to match in a controlled comparison, not an established cause. Earlier corruption or an indirect callback/lifetime issue remains possible. The quit guard is unchanged on pre-Phase-2C `main`, but a matched runtime reproduction on that build is still needed before calling this pre-existing or unrelated.

Release binaries were built for Phase 2C with profiling enabled, Phase 2C without the `frame-profile` feature, and pre-Phase-2C `main`, all with Ladybird integration. Runtime A/B could not be completed in that session: the CUA bridge reported `cgWindowNotFound` for the browser and Finder, so no reproducible SIGBUS run or ordered quit/export could be driven. A first temporary bundle also failed at launch with a separate `dyld` SIGABRT because its Ladybird library search path was wrong; that report is a harness setup failure, not the reported SIGBUS. The corrected profile bundle launched with Ladybird helper processes and isolated profiles, but no native window was exposed and no capture was exported. The crash root cause remains undetermined; [issue #350](https://github.com/elarisbrowser/elaris/issues/350) tracks the evidence and the required controlled comparisons.

The source ids, lifecycle fields, and GPU/resource diagnostics now have a full release-browser capture. It uses the already-built Ladybird artifacts from the main checkout; Ladybird was not rebuilt. That later run exited orderly and did not reproduce the SIGBUS, but it was not a matched recording-on/off or pre-#347 comparison. The crash remains unconfirmed and is tracked in [issue #350](https://github.com/elarisbrowser/elaris/issues/350). Individual deterministic captures for tab open/close, tab reorder, sidebar resize, sidebar expand/collapse, favourite add/remove, split-view resize, and Downloads panel transitions remain outstanding.

### Phase 2D release-browser capture and presentation follow-up

[`phase-2d-macos-release-browser-gpu.json`](captures/phase-2d-macos-release-browser-gpu.json) is an exploratory, 600-frame capture over 251 seconds on the local static fixture, with a 16.666 ms reported display interval. It predates the capability-aware schema and lacks build revision and backend metadata, so these measurements are not a revision-pinned baseline. The native inspector showed asynchronous GPU render-pass timing for every retained frame. The capture includes substantial inspector and pointer interaction; it is not a clean static-idle baseline.

| Measurement | Samples | Median | p95 | p99 |
| --- | ---: | ---: | ---: | ---: |
| CPU frame duration | 600 | 0.447 ms | 1.085 ms | 1.733 ms |
| Wall frame duration | 600 | 0.560 ms | 2.329 ms | 3.044 ms |
| GPU render-pass span | 600 | 3.237 ms | 5.598 ms | 9.171 ms |
| Drawable acquisition | 600 | 0.037 ms | 0.098 ms | 0.115 ms |
| CPU submission | 600 | 0.010 ms | 0.023 ms | 0.027 ms |
| Request-to-processing delay | 399 | 8.704 ms | 15.995 ms | 17.017 ms |

Presentation classes were on time for 177 frames, late within one refresh for 256, at least one refresh late for 82, and unavailable for 85. Target lateness over the 515 classifiable frames was 0.00025 ms median, 16.669 ms p95, and 16.674 ms p99. The at-least-one-refresh-late frames did not have higher CPU or GPU durations than on-time frames: their CPU mean was 0.508 ms and GPU mean 2.739 ms, versus 0.537 ms and 3.247 ms for on-time frames. Drawable acquisition stayed below 0.1 ms at p95 in the late group. Overall actual presentation interval median was 16.667 ms, but its tail contains long intentional idle gaps. The interactive run therefore does not establish visible dropped frames or a single cause for the late classifications.

The follow-up does not reproduce the original 165-of-193 (~85.5%) one-refresh offset rate: 82 of 515 classifiable frames (~15.9%) were classified at least one refresh late here. It also does not show a fixed offset: median target lateness is near zero, while the upper tail clusters around refresh intervals. Low measured CPU work, low drawable acquisition, and GPU spans below 4 ms at p95 for the late group make those individual costs insufficient explanations for the one-refresh offsets. The instrumentation uses per-frame ids, maps Core Video host targets and Metal `presentedTime` feedback to the process monotonic clock, and excludes frames without both timestamps from classification. The remaining evidence is consistent with scheduling target/feedback variation or normal operating-system presentation behavior, but does not distinguish them. No scheduling change is justified by this run.

The first recorded frame contains five active animation sources; the second completes them. Later activity is interleaved with pointer and keyboard input. Across the capture, source observations include hover, loading, viewport, tabs, and panels. Active frames rendered at about 59.6 frames/s when measured between adjacent active samples. Because this run contains inspector actions, it cannot identify which later bursts would occur in steady-state idle. The untouched Phase 2C static capture still provides the cleanest idle evidence: its animation-attributed requests end within the first 1.952 seconds, followed by 136.9 seconds with no animation-attributed redraws.

## Capture format and local conversion

The runtime recorder writes schema version 4 JSON. Schema versions 1 through 3 remain readable. Version 2 adds request delay, per-cause counts and rates, per-window invalidation aggregates, active animation counts and update time, signed presentation offset, observed presentation interval, a classification string, and allow-listed animation source ids and lifecycle counters. Version 3 adds asynchronous GPU render-pass duration, shared-device resource counters, and per-frame per-window layer-target pool metrics. Version 4 adds the separately capability-gated GPU command-buffer span. Unsupported values stay `null`. Frame slot size is recorded in capture metadata as `frame_record_slot_bytes`; total reserved history is bounded by 16 windows × 600 records.

The older `RUNE_FRAME_LOG` JSONL profiler remains available. It may contain local source paths and wake call sites, so keep that input private. The converter accepts JSONL and version 1 through 4 captures, applies a field allow-list, filters nested cause labels to the fixed enum, and writes version 4 JSON:

```sh
RUNE_FRAME_LOG=/tmp/elaris-frames.jsonl cargo run --features elaris-ui/frame-profile
python3 tools/perf/frame_capture.py /tmp/elaris-frames.jsonl /tmp/elaris-capture.json --backend Metal
```

## Platform limits and measurements

| Platform | Presentation feedback |
| --- | --- |
| macOS | Metal drawable feedback and Core Video target on paced frames. |
| Linux Wayland | Refresh interval when reported; actual timestamps only with `wp_presentation`. Ladybird page surfaces are separately composed. |
| Linux X11 | wgpu surface pacing; no reliable per-frame scanout timestamp. |
| Windows | DXGI frame statistics on supported flip-model swap chains; CPU-first/bitblt paths do not claim scanout timing. |
| Web/headless | CPU frame and stage timing only; no physical presentation measurement. |

Ladybird page layout, scripting, video decode, and page rendering are outside Elaris UI stage costs. A video or animated page can update its external surface while browser chrome is visually idle; those updates must not be attributed to chrome animation.

The Phase 2B frame record occupied 512 bytes per slot (307,200 bytes per window, 4,915,200 bytes for 16 windows). Phase 2C occupies 664 bytes per slot (398,400 bytes per window, 6,374,400 bytes for 16 windows): +152 bytes per slot, or +29.7%.

The 30,000-frame debug microbenchmark measured Phase 2B at 31 ns/frame disabled, 944 ns/frame recording, and 5.28 µs/frame snapshotting every 60 frames. Phase 2C measured 9.8 ns/frame disabled, 467.7 ns/frame basic recording, 472.1 ns/frame with invalidation and animation data, and 10.70 µs/frame snapshotting every 60 frames. The optimized Phase 2C test harness with debug assertions enabled measured 4.3 ns/frame disabled, 112.4 ns/frame basic recording, 118.5 ns/frame with invalidation and animation data, and 1.60 µs/frame snapshotting every 60 frames. Insertion allocated zero times in every mode; 500 snapshots allocated 70,686 times in Phase 2B and 90,602 times in Phase 2C. These are recorder-path measurements, not full browser-frame costs, and single-run timings are noisy. The release browser captures above are real application measurements, not equivalent disabled-versus-enabled browser benchmarks or CI performance gates.

## Reproducible interaction runs

Use the local fixture in `captures/fixtures/static.html`, the same display and window geometry, and the full Ladybird browser build. Separate startup and settling frames from a later steady-idle window. One deterministic scenario per file is required for idle, tab open/close, tab drag reorder, sidebar resize, sidebar expand/collapse, favourite add/remove, split-view resize, and Downloads panel open/close. Repeat each interaction enough to expose inconsistent behavior. Compare request causes, per-source lifecycle and hidden tracks, active tracks, external surface updates, platform frame requests, total rendered frames, animation update duration, CPU stage distributions, request-to-processing delay, target offsets, and actual presentation intervals. Record focus state when comparing focused and unfocused windows. Never label an interaction as tested unless it was performed in the browser build. Record unsupported gestures explicitly.
