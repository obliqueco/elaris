# Contributing to Elaris

## Get running

From the repository root, run `./elaris setup --ui --run` for interface work, or `./elaris setup --run` to run with Ladybird. See [Development setup](SETUP.md) for prerequisites and Docker alternatives. If a build fails for a reason that looks like your machine, run `./elaris doctor` first: it lists what is missing and how to fix it.

Most interface work needs no engine. `./elaris run --ui` launches the browser without Ladybird, and `./elaris run --ui --gallery` opens the [component gallery](docs/ui-design.md#component-gallery) to build a control on its own. Rebuilding after an edit takes a few seconds.

## Check your change

| When | Run |
| --- | --- |
| While editing | `./elaris check --fast` (formatting, type checking, architecture boundaries, source rules, CLI tests) |
| Before pushing | `./elaris check` (adds Clippy, browser tests and Elaris UI tests) |
| Native checks on this host | `./elaris check --ci` (adds C++ formatting and Ladybird patch checks when their tools are available) |
| One step | `./elaris check --only clippy` (`--list` shows the names) |
| Visible UI change | `./elaris shots --baseline <earlier captures>`; see [Screenshots and comparisons](docs/ui-design.md#screenshots-and-comparisons) |

These run on the Rust version `rust-toolchain.toml` pins, the one CI installs, so a local pass on a host matches CI on that host. Linux-only code is only compiled on Linux. For C++ bridge changes, run `./elaris cpp-format` and `./elaris cpp-tidy` after configuring the bridge, then follow the [bridge test guide](bridge/README.md).

Every PR runs **Detect changes**, **Verify UI source** (including CLI and feedback relay tests) and **PR gate**. On PRs and pushes, changes limited to root Markdown, Markdown under `docs/`, `.agents/skills/` or `.github/ISSUE_TEMPLATE/`, the PR template, and skill metadata at `.agents/skills/*/agents/openai.yaml` skip platform builds, browser tests, updater tests and the advanced CodeQL scan. A script in a skill directory still triggers checks. PRs can also skip Linux platform checks and browser tests for changes under `services/` and `tools/tests/`, which remain eligible for CodeQL.

The advanced CodeQL workflow scans GitHub Actions, C/C++, Python and Rust. Scheduled weekly and manual scans bypass path filtering. For the switch from GitHub default setup, first land the workflow on `main`, then disable default setup, set the repository Actions variable `CODEQL_ADVANCED` to `true` and run CodeQL manually to verify all four uploads. Default setup blocks advanced CodeQL uploads.

For a PR, **Detect changes** compares GitHub's test merge with its first parent after verifying the checkout and PR head. If either cannot be verified, CI runs all checks. **Verify UI source** must pass before macOS and Windows native validation start. Windows UI validation can start as soon as path detection finishes.

**Windows validation** runs for shared Rust, Windows platform, icon and build changes. On PRs, Clippy runs in parallel with the x64 UI package, icon, smoke and browser tests. Both jobs must pass. On `main`, a single job runs them together and saves Rust dependencies for all Windows jobs.

Engine, bridge and Windows integration changes also select a separate native job that tests session storage and links the browser against Ladybird. Edits limited to examples or `tests/ladybird_*` keep the Windows UI checks and skip the native build. Failed attempts save a separate partial vcpkg cache only when they add packages. Successful native builds on `main` can save one compiler cache of up to 512 MiB per toolchain when repository usage is below 8 GiB. The job summary shows compiler hits when enabled.

**macOS validation** runs for shared application and crate sources, Mac platform and packaging, vendored dependencies and build inputs. Linux-only and Windows-only platform directories are excluded. The job always smoke-tests the UI package. PRs skip the native lint ratchet and optimized SwiftUI link when framework inputs are unchanged. Engine, bridge and shared native build changes also run the C++ and Rust integration suites there.

Changes under `tools/pgo/` refresh the release engine on `main` without invalidating the bridge test runtime. The PR gate rejects unexpected skips. On `main`, the active run finishes and only the newest pending push waits. Platform detection compares against the last successful push so intervening changes are included. An unavailable base or manual **CI** run selects all checks.

When the package jobs run, download `Elaris-UI-macOS-ARM64.tar.gz`, `Elaris-UI-Linux-X64.tar.gz` or `Elaris-UI-Windows-X64.tar.gz` from **CI → Artifacts** for seven days. Extract with `tar -xzf <archive>` and run `ElarisDev.app/Contents/MacOS/elaris`, `./elaris` or `elaris.exe` on the matching OS. These are UI-only development builds, not signed releases. Only run trusted code; use a disposable test account. For web content or bridge changes, test with Ladybird separately.

On fresh runners, a checkout makes even unchanged Rust path dependencies look newer than their compiled libraries. After the registry cache restores, CI restores the UI framework, vendored Rust libraries and the crates that depend on those patches together. It restores original input timestamps only when the file names, modes, contents, compiler and job configuration match. Cargo still checks freshness and builds the browser and test binaries. Only successful pushes to main save this cache; manual runs and retries bypass it.

**Rust cache maintenance** runs separately after a successful first CI attempt on a push to `main`. It warns at 8 GiB of repository cache usage. It removes older Rust dependency caches only when the matching job restored the newest compatible entry exactly. It separates jobs, architectures, toolchains and archive formats and keeps entries accessed since the job started. For workspace caches it also requires successful timestamp validation, keeps the previous generation and protects entries used in the hour before the job started. Legacy workspace entries expire normally.

The write job rechecks each reported cache ID and its replacement before deletion. Set the repository Actions variable `ELARIS_PRUNE_RUST_CACHES` to `false` for report-only mode. To preview candidates locally, run `python3 tools/ci_cache_retention.py RUN_ID` with a successful main CI run ID and an authenticated GitHub CLI.

On PRs and `main` pushes where only Rust or the UI framework import script affects the native Windows check, CI can relink against the import library from a successful `main` push. It verifies the producer, archive digest, native inputs and runner image, then compiles the session test from the current checkout. Reused libraries are never republished. The import library cannot run the browser and is never used for releases.

Linux and macOS bridge tests key their runtime on their own workflow and shared build inputs. Unrelated platform workflow changes leave that runtime reusable. New engine inputs, missing or invalid artifacts, manual runs and retries build from source. Compiler and package caches can still accelerate these builds.

## Keep pull requests easy to merge

- Use a short-lived `fix/…`, `feat/…` or `perf/…` branch. Our default is a PR, green CI (including **PR gate**) and a squash merge. This is team policy: GitHub allows direct pushes to `main` and `release/0.5.0` without a review or passing checks. CI still runs on pushes, and force pushes and branch deletion are blocked.
- Target `main` for 0.5.0 work. Merging a PR does not release it. The release owner [pushes the `v0.5.0` tag](docs/release.md#cut-a-release) when ready, and GitHub Actions creates `release/0.5.0`. Later changes to `main` do not automatically enter that branch.
- Keep each pull request focused. Put an Elaris UI framework change in its own commit so framework failures are separate from browser changes. The framework lives in `crates/` and builds with the browser; there is no separate checkout or pin. See [docs/ElarisUI.md](docs/ElarisUI.md).
- Group changes by purpose, not by file or editing session. Make one [Conventional Commit](https://www.conventionalcommits.org/) per logical change. For example, `fix(tabs): restore focus after closing a tab` includes the fix and its regression test. Use `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build` or `ci` as appropriate.
- After verification, review the full diff against the base branch, push the task branch and open one pull request for the related commits. If the task already has an open PR, update it instead. This is the default for agents unless the user requests local-only work. Opening a PR does not authorize merging it.
- Link issues with `Refs #123` in the PR and squash message. Avoid closing keywords and GitHub's **Development** links. Close issues only after confirming the fix shipped.
- Test on each affected OS, include the build and results, and attach screenshots for visible changes. Verify the interaction in the app, check for regressions and update docs and release notes as needed.

For triage, use `bug` or `feature`. Reserve `release-blocker` for work that must ship in the next release. Use `needs-testing` while verification is missing; replace it with `ready-to-merge` once checks, testing and any required review are complete.

## Pull request volume and AI-assisted work

AI tools are welcome. Unreviewed output is not. If you can't explain what your PR changes, why it works, and how you checked it, don't open it.

- **Avoid duplicate work.** Check for existing issues and PRs first. Don't open duplicate PRs or split one fix into a pile of tiny PRs.
- **Own the whole diff.** Read every changed line, follow the project's conventions, and remove generated filler. Be ready to explain the tradeoffs and address review feedback yourself.
- **Show what you verified.** For bug fixes, explain how you reproduced the problem and how you confirmed the fix. List the checks you actually ran and what you couldn't verify. If you can't build or test the change, report the issue or ask for help rather than submitting a batch of speculative fixes.

Maintainers may close duplicate or unreviewable PRs without reviewing them one by one. The same standards apply whether or not AI was used.

## Work in the right place

- `src/`: Rust application, UI, browser state, and engine-thread integration.
- `crates/`: shared Rust libraries. The domain crates (`elaris-core`, `-session`, `-commands`, ...) have no UI; `elaris-ui*` is the framework and has no browser knowledge.
- `bridge/`: Elaris's C ABI bridge to Ladybird.
- `tools/elaris_cli/`: the `./elaris` developer commands.

Keep browser state separate from Elaris UI rendering, and isolate platform-specific code under `src/platform/`. The [architecture boundaries](docs/architecture.md#boundaries) are checked automatically. Reuse existing Elaris UI APIs. Keep ordinary `cargo run` working without Ladybird.

Ladybird follows the revision pinned by the repository. Don't edit `vendor/ladybird` directly; keep Elaris's integration and any documented compatibility patches in this repository. See [Architecture](docs/architecture.md), [Ladybird integration](docs/ladybird-embedding.md) and [moving the pin](#update-the-pinned-ladybird).

## Recipes

Each lists the places a change touches, found by following an existing example.

**A component.** Add it under `src/ui/components/` (shared controls) or beside the surface that owns it. Take colours, sizes and fonts from `src/ui/theme.rs`, `src/ui/theme/tokens.rs` and the Elaris UI kit, never literal values. Add a `section` to `src/ui/gallery.rs` with one row per state, then check it with `./elaris run --ui --gallery` and `./elaris shots --gallery`.

**A keyboard command.** In `crates/elaris-commands/src/catalogue.rs`, add a `Shortcut` variant and a `(variant, "config_name", "Settings title")` entry to `GROUPS`. Add a binding to `DEFAULTS` if the command has a default shortcut. Handle it in the `match shortcut` in `src/browser/shortcuts.rs`. The crate's tests cover conflicts and the settings list; add the native menu item under `src/platform/macos/menu/` only if macOS needs one.

**A setting.** Follow `reduce_motion`. Add the field and its default to `Settings` in `crates/elaris-core/src/settings.rs`, a `SettingsChange` variant, the key in `config/load.rs` and `config/write.rs` (and `DEFAULT_CONFIG` in `config/mod.rs`), a setter on `AppState` in `src/app/settings_actions.rs`, and the control in the matching file under `src/ui/internal/settings/`. Describe the key in [docs/configuration.md](docs/configuration.md). Settings that need a restart or touch the engine say so in their row.

**A surface or page.** Add its state to `AppState` and its view under `src/ui/`; keep the view a function of state. Add a fixture and key to `src/app/tests/settings_shots.rs` so `./elaris shots` captures it in both appearances and at the minimum window size.

**Accessibility.** Every control needs an accessible name, the right role and a keyboard route; every new surface goes in the sweep in `src/app/tests/accessibility.rs`. Read [docs/accessibility.md](docs/accessibility.md) first, and say in your pull request whether you listened to the change with VoiceOver or Orca, not only whether tests pass.

**A log message.** Use `elaris_core::log::{warn, error, info, debug}` with a subsystem from `elaris_core::log::targets`. Say what failed and give identifiers or counts, never an address, title, search text or the name of a saved file. See [Diagnostics](docs/architecture.md#diagnostics).

## Update the pinned Ladybird

```sh
./elaris patches check --upstream   # would our patches still apply to upstream master?
./elaris pin --ladybird <ref>       # fetch the branch, tag or commit, pin it, and show each patch's status
./elaris patches refresh            # only if a patch applies with offset or fuzz
./elaris build --ladybird           # dependencies rebuild automatically; unchanged ones do not
./elaris check --ci
```

A patch that conflicts stops `pin`; fix it in `bridge/patches/` and run it again. [Ladybird security maintenance](docs/ladybird-security-maintenance.md) says when to bump and who reviews it. A new pin, changed vcpkg inputs (including native dependency patches) or a different C++ toolchain invalidates the dependency build. Editing a source patch applied by CMake does not reinstall vcpkg packages.

## License

Elaris accepts contributions under [GPL-3.0-only](LICENSE), without a CLA or copyright assignment. Third-party components keep their own licenses. See [Trademarks](docs/TRADEMARKS.md) for branding guidance.
