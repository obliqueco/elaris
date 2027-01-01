---
name: verify-elaris
description: Build, run, debug and verify Elaris changes on Linux and macOS, choose targeted tests and screenshots, and keep the feature map current. Use when verifying a change, reproducing a bug or preparing PR evidence.
---

# Verify Elaris

Run commands from the repository root. If the host looks broken, run `./elaris doctor [--ui]` first. For deeper domain workflows, see [elaris-testing](../elaris-testing/SKILL.md), [elaris-ui](../elaris-ui/SKILL.md), [elaris-accessibility](../elaris-accessibility/SKILL.md), [elaris-performance](../elaris-performance/SKILL.md) and [elaris-ladybird](../elaris-ladybird/SKILL.md).

## Build and launch

| Need | Command |
| --- | --- |
| Interface only (fast, no Ladybird) | `./elaris build --ui` · `./elaris run --ui` |
| Component gallery / onboarding | `./elaris run --ui --gallery` · `./elaris run --ui --onboarding` |
| Preview Linux layout on macOS | `./elaris run --ui --linux-ui` |
| Full browser without compiling engine | `./elaris build --fast` |
| Launch full browser (reuses local/prebuilt engine; prompts or exits if missing) | `./elaris run https://example.com` |
| Rebuild engine and bridge after native changes | `./elaris build --ladybird` · `./elaris build` |
| Linux in Docker (from macOS or Linux) | `./elaris desktop` · `./elaris linux-ui [url]` · `./elaris linux-test` |
| T3 Code UI worktree setup | `./elaris setup --ui --skip-system-deps` ([Using T3 Code](../../../SETUP.md#using-t3-code)) |

Isolate manual runs from your real profile:

```sh
data_dir="$(cd "$(mktemp -d)" && pwd -P)"
ELARIS_DATA_DIR="$data_dir" ELARIS_LADYBIRD_PROFILE_DIR="$data_dir/profile" \
  ./elaris run https://example.com
```

## Checks and targeted tests

- While editing: `./elaris check --fast` (`fmt`, `architecture`, `ui-source`, `types`, `tools-tests`).
- Before pushing: `./elaris check` (or `./elaris check --only <step...>`; `--list` shows names). `./elaris check --ci` adds C++ formatting and Ladybird patch checks when `clang-format` and the submodule are available.
- Targeted Rust tests (check the test count when filtering):
  - Domain crates: `cargo test --locked -p elaris-core -p elaris-session -p elaris-commands` (or `-p elaris-memory-saver`, `-p elaris-bookmark-import`).
  - App or browser tests: `cargo test --locked --bin elaris <filter>`.
- C++ bridge tests: `./elaris engine build --tests`, then `ctest --test-dir build/cpp-ladybird --output-on-failure -R <pattern>` ([bridge/README.md](../../../bridge/README.md)).

## Logs and crash info

- App logs print to stderr, filtered by `ELARIS_LOG` (e.g. `ELARIS_LOG=warn,engine=trace,storage=debug`; see [Logging](../../../SETUP.md#logging)). Pass `-v` to `./elaris run` to stream live output; macOS bundle runs otherwise write to `build/elaris-run.log`, and build logs live in `build/logs/`.
- Elaris has no crash reporter. For Rust panics, run with `RUST_BACKTRACE=1`. For engine or page crashes, check `ELARIS_LOG=engine=debug` and OS crash logs (`~/Library/Logs/DiagnosticReports` on macOS, `coredumpctl` or stderr on Linux).

## Performance inspector and benchmarks

- **Performance Inspector**: **Developer → Performance Inspector** (macOS), right-click empty sidebar space → **Performance Inspector**, or `⌥⇧⌘I` (macOS) / `Ctrl+Shift+Alt+I` (Linux) ([docs/performance/inspector.md](../../../docs/performance/inspector.md), [benchmarks/ui-performance.md](../../../benchmarks/ui-performance.md)).
- **Timing**: `ELARIS_PERF=1` (debug builds only) for page pipeline stats; `ELARIS_STARTUP_PERF=1` (debug and release) for startup timing.
- **Benchmarks**: `./elaris bench` for native UI benchmarks; see [benchmarks/README.md](../../../benchmarks/README.md) for local browsing, scroll pacing and memory audits.

## Screenshots for UI changes

```sh
./elaris shots --out target/shots/before        # baseline before editing
./elaris shots --baseline target/shots/before   # compare after editing (*.diff.png on mismatch)
```

Narrow with `--only <name>`, `--gallery`, `--scale 1.25` or `--font "IBM Plex Mono"` ([docs/ui-design.md](../../../docs/ui-design.md#screenshots-and-comparisons)). For one live window capture, pass `-- --snap /tmp/elaris.png` to `./elaris run --ui`.

## PR evidence

Follow [.github/pull_request_template.md](../../../.github/pull_request_template.md) and the acceptance table in [AGENTS.md](../../../AGENTS.md): before/after proof, exact commands and results, host OS and build mode, matching before/after screenshots or recordings for visible UI changes (uploaded directly with `gh pr create` / `gh pr edit --attach`, never committed to a branch), and explicit gaps for anything untested (such as macOS or manual runs).

## Feature map

Load **only** the file for the feature you are changing. **When a PR changes a feature's UI entry points, main code locations or verification steps, update its map file in the same PR** (or add a new file for a new user-facing feature).

| Feature | Map |
| --- | --- |
| Spaces & containers | [features/spaces.md](features/spaces.md) |
| Profiles & shared settings | [features/profiles.md](features/profiles.md) |
| Settings (`elaris://settings`) | [features/settings.md](features/settings.md) |
| Appearance & toolbar customisation | [features/appearance-and-toolbar.md](features/appearance-and-toolbar.md) |
| Bookmarks & history | [features/bookmarks.md](features/bookmarks.md) |
| Browser & file import | [features/browser-import.md](features/browser-import.md) |
| Content blocking (Elaris Shields) | [features/content-blocking.md](features/content-blocking.md) |
| Passkeys (WebAuthn) | [features/passkeys.md](features/passkeys.md) |
| Downloads | [features/downloads.md](features/downloads.md) |
| Private browsing | [features/private-browsing.md](features/private-browsing.md) |
| Tab hibernation (Memory Saver) | [features/tab-hibernation.md](features/tab-hibernation.md) |
| Tabs, folders, Split View & Peek | [features/tabs-and-splits.md](features/tabs-and-splits.md) |
| Omnibox & search | [features/omnibox-and-search.md](features/omnibox-and-search.md) |
| Extensions | [features/extensions.md](features/extensions.md) |
| Site controls, permissions, Find & Reader | [features/site-controls.md](features/site-controls.md) |
