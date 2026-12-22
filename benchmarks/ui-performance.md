# Elaris UI performance runs

Use the full native release browser with Ladybird for end-to-end runs. Keep an isolated data directory, use only local pages, and write the versioned in-memory recorder snapshot once when exporting or shutting down. The browser does not write a frame log for every frame in this workflow.

```sh
run_dir="$(mktemp -d)"
export ELARIS_LADYBIRD_LIB_DIR="/path/to/prebuilt/cpp-ladybird/lib"
export ELARIS_LADYBIRD_RESOURCE_DIR="/path/to/prebuilt/Ladybird.app/Contents/Resources"
export DYLD_LIBRARY_PATH="$ELARIS_LADYBIRD_LIB_DIR:/path/to/prebuilt/vcpkg_installed/arm64-osx-dynamic/lib"
cargo build --release --locked --features 'ladybird-bridge,elaris-ui/frame-profile'

ELARIS_DATA_DIR="$run_dir/data" \
ELARIS_LADYBIRD_PROFILE_DIR="$run_dir/ladybird-profile" \
RUNE_PERF_CAPTURE="$run_dir/raw-capture.json" \
target/release/elaris "file://$PWD/docs/performance/captures/fixtures/static.html"
```

This builds the Rust browser against an existing Ladybird bridge and resources; it does not invoke the combined Ladybird build. Set the library, resource, and dependency paths to the artifacts for the machine under test.

Start and stop recording in the Performance Inspector for each measured phase, then export a local capture while the browser remains open. `RUNE_PERF_CAPTURE` is a fallback for an orderly shutdown. Do not use `RUNE_FRAME_LOG` for overhead comparisons: its legacy JSONL profiler writes each frame to disk and may include source paths and wake call sites.

Convert the raw snapshot with explicit baseline metadata. Use the pinned Ladybird submodule commit from `vendor/ladybird`; record the display refresh actually used by the window.

```sh
python3 tools/benchmarks/frame_capture.py \
  --scenario static_idle --build-configuration release \
  --ladybird-revision "$(git -C vendor/ladybird rev-parse HEAD)" \
  --backend Metal --display-refresh-hz 60 \
  "$run_dir/raw-capture.json" "$run_dir/static-idle.json"
```

The converter preserves the Elaris revision embedded in a versioned capture. It keeps worktree state unknown unless the source recorded it; for legacy frame logs it falls back to the selected checkout's revision and dirty state. It also records OS, backend, scenario, build configuration, Ladybird revision, display rate, and sample count, mean, median, p95, p99, min, max, and sample variance for available durations. Treat captures from different revisions, hardware, OS versions, display modes, profiles, or workloads as separate baselines.

## Required scenarios

Use `docs/performance/captures/fixtures/static.html` in every browser tab unless a scenario says otherwise. It has no scripts or network requests. Use the same window size, zoom, appearance, display, and profile reset procedure. For UI-only microbenchmarks, label the result `ui_only`; they do not replace these browser runs.

| Scenario | Repeatable workload |
| --- | --- |
| `cold_start` | Launch a new process with a fresh, empty Elaris and Ladybird profile; record time until the first visible browser window and first page frame separately. This is a cold profile, not a cold OS boot. |
| `warm_start` | Pre-launch once with a persistent isolated profile, close normally, then run repeated process starts with that same profile and warmed filesystem cache. Exclude the warm-up launch. |
| `static_idle` | Load one local fixture, wait ten seconds for initial animations to settle, then record 60 seconds without input. |
| `tab_open_close` | Repeat opening one local fixture tab, waiting for its first page frame, and closing it 20 times. |
| `large_tab_collection` | Open 20 fixture tabs, wait for each first frame, sample settled state, switch through each tab once per second, then close the extra tabs and sample after settling. |
| `tab_drag_reorder` | Reorder the same five already-loaded tabs by dragging each one position right, then restore their initial order. Repeat 10 times. |
| `sidebar_resize` | Drag the sidebar divider between the same two widths for 10 round trips; sample active resize and the settled state. |
| `sidebar_expand_collapse` | Collapse and expand the sidebar 20 times, with a one-second settling interval between transitions. |
| `favourite_add_remove` | Add the local fixture to favourites, remove it, and repeat 20 times. |
| `favourite_morph_reorder` | Drag the same five favourites through a fixed order and back 10 times; record animation and settle windows separately. |
| `split_view_resize` | Put two local fixture tabs in split view, resize the divider between two fixed positions 10 times, then exit split view. |
| `downloads_panel_transitions` | Open and close the Downloads panel 20 times without starting a network download. |
| `window_resize` | Resize one browser window through the same three recorded dimensions and back 10 times. |
| `multiple_windows` | Open three browser windows with one local fixture tab each, leave them idle, then switch focus between them at a fixed cadence. |
| `repeated_window_create_destroy` | Create, load, and close a new window 20 times, waiting for the first page frame before each close. |

Perform every interaction in the full native browser, not a headless runtime. Keep each capture local and use only fixture URLs. When using the inspector, select the browser window under test; the inspector window itself is excluded from that window's frame measurements.

## Measurements

Retain the capture with per-frame CPU stage timings, request-to-processing delay, refresh interval, presentation targets and feedback, GPU command-buffer and render-pass spans where supported, animation and invalidation details, shared-device resource snapshots, and per-window layer-target churn. The converter provides count, mean, median, p95, p99, min, max, and sample variance for each duration. Report available values only; a missing GPU timestamp is not zero.

Sample process CPU and memory separately with `benchmarks/scripts/sample-processes.py`. Keep the Elaris PID and Ladybird helper rows separate; helper RSS may share mappings and must not be summed as unique memory. For idle CPU, record a settled 60-second interval with capture off, basic recording on, GPU timing/resource sampling on, inspector visible with active capture, inspector visible with display updates paused, and inspector closed with capture active. Repeat each condition three times using the same binary, profile, display, and page fixture. Record capture-retained bytes and query-slot count alongside RSS so recorder and outstanding-readback storage are visible.

Recording is opt-in at runtime. In the no-recording condition, keep the inspector closed and do not set `RUNE_PERF_CAPTURE`. For the basic-recording comparison, use the Resources section to disable GPU diagnostics while leaving frame recording active. Re-enable it for the GPU/resource condition. Do not claim zero instrumentation cost.

## Refresh-rate checks

Synthetic scheduler tests cover 60, 75, 90, 120, 144, 165, 240, and 360 Hz, variable intervals, unknown refresh, and rate changes during animation. They are not physical monitor validation. For hardware runs, record each window's display association and refresh, then move it between the available displays while a timed animation is active. Confirm animations finish after the same elapsed time, the settled browser stops rendering, and each window follows its own display. On systems without a high-refresh monitor, mark physical behavior unverified.
