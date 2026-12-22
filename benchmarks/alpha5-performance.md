# Alpha.5 performance pass

Updated on 2026-12-05. The prior pass measured and fixed eager Ladybird views for restored background tabs. This follow-up moves nonessential profile reads off the startup thread, adds opt-in phase timing, and removes blocking work from two UI callbacks. No before/after native startup or frame-time comparison was run during this pass.

## Measurement conditions

| Item | Recorded value |
|---|---|
| Machine | Apple M5 MacBook Air, 24 GB RAM, arm64 |
| OS | macOS 27.2.1, build 26B131 |
| Display | Built-in Liquid Retina, 2880 × 1864; refresh rate was not reported by `system_profiler` |
| Rust | 1.100.1 |
| Starting revision | `4ca523b95` |
| Ladybird | Pinned submodule `621938ed4f5`; not rebuilt for this pass |
| Workload | Headless fake-engine lifecycle tests; one selected page with restored background tabs, plus a two-pane restore |

No native browser window was opened during this pass. The measurements below are command counts from the fake engine, not wall-clock time, CPU, memory, GPU, or presentation measurements. Tests ran in debug and optimized release configurations as noted.

## Measured result

| Workload | Before | After | Evidence |
|---|---:|---:|---|
| Three-tab restored session, one visible tab | 3 `Open` commands | 1 `Open` command | The pre-change fake-engine run observed all three opens; the updated regression test observes only the selected tab. That is 2 fewer opens (66.7%) for this workload. |
| One-pane restored session with 1, 5, 10, 25, or 50 tabs | The old connect loop opened every eligible page | 1 `Open` command in each case | `restored_view_open_count_stays_at_the_visible_tab_count` passes in debug and optimized release. |
| Two visible restored split panes and one background tab | Not separately measured before the change | 2 `Open` commands; background tab remains unopened | `restored_split_opens_both_visible_views_and_defers_other_tabs` passes in debug. |
| Selecting a deferred restored tab | N/A | One `Open`, then that tab's own URL is loaded | `restored_background_tabs_open_their_views_only_when_selected` checks both view identity and URL. |

The 66.7% figure applies only to `Open` command count in the three-tab fake-engine case. It is not a measured percentage for startup time, memory, or user-visible responsiveness.

## Cause and change

`Browser::connect` sent `Open` for every restored non-internal tab even though page loading was deferred for background tabs. This allocated engine views before they were visible. The browser now opens selected and restored split-pane views on connection, then opens a deferred view when that tab becomes visible. Zoom, accessibility, and mute state are applied when the view is created. Closing, display changes, zoom updates, accessibility changes, and close preflight skip tabs that have no engine view.

The fake-engine tests cover deferred creation at 1, 5, 10, 25, and 50 tabs, split panes, tab selection, page association, and closing a never-opened tab. No Ladybird scheduling or memory policy was added.

## Startup critical path

Set `ELARIS_STARTUP_PERF=1` and `ELARIS_STARTUP_PERF_FILE=/path/to/startup.csv` to collect phase timestamps. Samples stay in memory during startup. On the normal fast-exit path, Elaris UI calls the registered final-exit hook; the writer flushes and syncs the CSV before process termination. Orderly exits write it after `app.run()` returns. Normal runs without the opt-in variable do not write a trace. A forced termination, crash, or startup/display failure that bypasses normal exit hooks is not covered. `start_ms` is relative to Rust `main`; phases also include their duration. The probes cover:

| Area | Trace events |
|---|---|
| Rust/app setup | `rust_main`, `application_setup`, `profile_path_resolution`, `application_state_construction`, `native_window_created` |
| Synchronous profile work | `profile_directory_initialization`, `configuration_load`, `session_deserialization`, `session_restoration`, `storage_initialization` |
| Background profile work | `font_family_scan` |
| Storage worker | `bookmark_loading`, `download_history_loading`, `passport_loading`, `database_open_and_migrations` |
| Engine | `ladybird_connection_requested`, `ladybird_runtime_start`, `ladybird_runtime_ready`, `browser_connected_to_engine` |
| UI milestones | `first_ui_frame_drawn`, `first_interactive_ui_poll`, `first_usable_webview_frame` |

`AppState::build` still reads configuration and the saved session synchronously. Configuration determines startup mode and browser settings; session data determines the tabs and window layout that must be presented. Directory creation happens before the profile files are opened. `Storage::open_shared` now starts the existing storage worker before returning; that worker loads bookmarks, download history and Passport data, then opens the history database and runs its migrations. The UI consumes the launch-data bundle through the existing worker notification and poll path. Bookmark and Passport controls show a loading state until their data arrives, edits are gated while loading, and a download-history clear requested during loading filters the pending data so cleared entries cannot reappear.

These source and lifecycle changes establish which work moved, but this pass did not collect native before/after timings. The expected benefit is that bookmark, download-history and Passport file reads no longer delay first-window construction; their contribution and the total startup change remain unmeasured. The trace is provided to quantify each phase on the owner machine. Regression tests cover report serialization and verify that the CSV is readable after the writer flushes and syncs it; the app registers this writer with the UI framework's existing normal fast-exit hook.

One owner-supplied debug launch of `target/debug/elaris` with isolated profile-directory overrides reported a 1,140 ms first frame: 975 ms setup, 19 ms init, 4 ms first view and 142 ms window/GPU. It is one unaggregated sample; cache state, exact workload and display refresh were not reported, and the phase CSV was unavailable. It does not establish a before/after improvement or identify which setup phase dominated. The same output reported one update closure blocked for 10 ms with 0 ms CPU; its call site was not identified by the diagnostic.

The callback audit found history search and page queries already use the storage worker, and session writes are queued. Custom filter-list import now reads and validates the selected file on the existing `Latest` worker pool; closing or quitting cancels its pending result. The non-quitting window-close hook had a blocking storage-worker wait, matching the kind of callback stall in the supplied log; it now queues an ordered barrier without waiting on the UI thread. Application shutdown still waits for the final barrier before exit. The supplied diagnostic did not identify whether that was the reported 10 ms callback. Explicit bookmark saves and reloads still synchronously wait for storage-worker completion so the live bookmark list changes only after storage accepts the edit. They are user-triggered and were left unchanged to preserve the existing conflict and error behavior; a slow worker can still delay that specific action.

## Deferred-view lifecycle review

Coverage now includes current zoom and accessibility settings being applied when a deferred view is created, accessibility already enabled when the engine connects, a deferred page selected after an engine restart, and transfer of a deferred tab to another window without losing its surface or URL. The connection path had missed `SetAccessibility(true)` for views opened during engine connection; it now applies the setting before layout and loading. Existing tests continue to cover restored splits, navigation and sleeping-tab wake behavior.

## Reproducible macOS comparison

The helper measures first visible window time and summarizes startup phase timestamps and durations with median and nearest-rank p95. It alternates the `main` and performance executables and uses isolated Elaris, Ladybird, home and downloads directories for each run. `fresh` creates a new profile per launch; `warm` performs an unmeasured seed launch per build, then reuses that build's isolated profile. OS caches remain shared and warm naturally.

Compile the helper once, then run it against matching debug or release browser executables built from separate worktrees. Pass the display's measured refresh rate. For an engine-backed run, link both builds against the same existing Ladybird bridge and runtime libraries; this does not rebuild Ladybird.

After building this revision as `target/release/elaris`, use this command for one optimized release-build trace. It creates an isolated profile, launches the browser, and prints the phase CSV after the browser exits normally. For `first_usable_webview`, the executable must already have the Ladybird bridge/runtime configured. The command does not build or package Elaris or Ladybird.

```sh
profile_dir="$(mktemp -d "${TMPDIR:-/tmp}/elaris-startup.XXXXXX")" &&
mkdir -p "$profile_dir/home" "$profile_dir/data" "$profile_dir/ladybird" "$profile_dir/downloads" &&
{
  HOME="$profile_dir/home" \
  ELARIS_DATA_DIR="$profile_dir/data" \
  ELARIS_LADYBIRD_PROFILE_DIR="$profile_dir/ladybird" \
  ELARIS_DOWNLOAD_DIR="$profile_dir/downloads" \
  ELARIS_STARTUP_PERF=1 \
  ELARIS_STARTUP_PERF_FILE="$profile_dir/startup.csv" \
  ./target/release/elaris
  status=$?
  if [ -f "$profile_dir/startup.csv" ]; then
    cat "$profile_dir/startup.csv"
  else
    echo "Startup trace was not written; confirm the browser exited normally." >&2
  fi
  exit "$status"
}
```

For equivalent main-versus-PR measurement, use the repeated-run helper below with release executables from each revision and identical Ladybird libraries. This single-launch command is for owner-side phase diagnosis; one run is not a median or p95 result.

```sh
xcrun swiftc benchmarks/native/startup-compare.swift -o /tmp/elaris-startup-compare

# Use the same existing Ladybird build for both worktrees.
git worktree add --detach /tmp/elaris-main origin/main
git worktree add --detach /tmp/elaris-alpha5 codex/alpha5-performance
export ELARIS_LADYBIRD_LIB_DIR=/absolute/path/to/existing/build/cpp-ladybird/lib
export DYLD_LIBRARY_PATH="$ELARIS_LADYBIRD_LIB_DIR:/absolute/path/to/existing/ladybird/dependency-libraries"
(cd /tmp/elaris-main && cargo +stable build --locked --features ladybird-bridge)
(cd /tmp/elaris-alpha5 && cargo +stable build --locked --features ladybird-bridge)

# Debug, empty-profile launches
/tmp/elaris-startup-compare debug 120 fresh \
  /tmp/elaris-main/target/debug/elaris \
  /tmp/elaris-alpha5/target/debug/elaris 10 >startup-debug-fresh.csv

# Debug, initialized-profile launches
/tmp/elaris-startup-compare debug 120 warm \
  /tmp/elaris-main/target/debug/elaris \
  /tmp/elaris-alpha5/target/debug/elaris 10 >startup-debug-warm.csv

# Optional equivalent saved-session workload; the helper clones this non-private Elaris data
# directory into each run while giving each run a fresh Ladybird profile.
/tmp/elaris-startup-compare debug 120 fresh \
  /tmp/elaris-main/target/debug/elaris \
  /tmp/elaris-alpha5/target/debug/elaris 10 \
  --profile-template /path/to/non-private/session-data >startup-debug-session.csv

# Record the machine and display details alongside the CSV.
system_profiler SPHardwareDataType SPDisplaysDataType
```

The helper prints machine model, OS, build mode, refresh rate, workload and repetition count to stderr, and CSV rows plus median/p95 summaries to stdout. Use the same Rust profile, Ladybird libraries, display mode, local workload and repetition count for both executables. The commands above build debug browser binaries while reusing the existing pinned Ladybird bridge; release measurements require corresponding release binaries. No native graphical release comparison was run for this pass.

The existing [macOS startup results](startup-macos.md) are historical: they record a 0.304 s Elaris median on 2026-11-30 at revision `410495e3`, from ten process-cold launches with warm OS/filesystem caches. They are not an alpha.5 before/after comparison.

The current [UI performance guide](ui-performance.md) describes the full native-browser scenarios. The `./elaris bench` command runs a release `elaris-ui` native integration example and is UI-only; it does not measure browser startup or restored-tab lifecycle. Its CLI now forwards `--refresh-hz` so captures can record the display rate when that harness is used.

These runtime measurements remain open for a native macOS run: cold and warm startup phase medians/p95; first visible frame, interactive UI and usable webview; tab and window interaction latency; session restore; animation pacing; omnibox responsiveness; idle CPU; and Elaris versus Ladybird memory/resource use at 1, 5, 10, 25 and 50 tabs. Linux x86_64 and ARM64 runtime performance was not tested. No graphical or physical refresh-rate behavior is claimed here.

For owner-side browser measurements, use the same machine, display mode, isolated profiles, local fixtures, and refresh rate for each before/after capture. Follow the exact startup commands and warm-profile procedure in [startup-macos.md](startup-macos.md), then run the scenarios in [ui-performance.md](ui-performance.md). For its UI-only native harness, the command can now record refresh metadata with:

```sh
./elaris bench ordinary --count 10 --runs 5 --idle-seconds 60 --refresh-hz 120
```

Replace `120` with the actual display refresh rate. Do not treat that UI-only capture as a browser lifecycle result.

## Validation

- `cargo fmt --check`: passed.
- `cargo check --locked`: passed.
- `cargo clippy --locked -- -D warnings`: passed.
- `cargo test --locked`: passed: 520 Elaris application tests, 1 bridge parser test, 120 core tests, and 11 memory-saver tests; one GPU-backed Passport export test remains ignored.
- Optimized release tests passed: both startup trace writer tests and all 26 `browser::tests::engine` lifecycle tests, including navigation before first view creation, restored split panes, engine restart, and deferred-tab transfer.
- `swiftc -typecheck benchmarks/native/startup-compare.swift`: passed.
- Linux x86_64 cross-check did not reach Elaris compilation: the host lacks `x86_64-linux-gnu-gcc`. Linux ARM64 cross-compilation and runtime were not tested.

All validation was headless. No native windows or optimized app launch timings were collected. Interactive timing still requires owner-side measurement with the optimized native browser and the existing Ladybird build.
