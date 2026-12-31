# Elaris UI

Elaris UI is the interface framework inside Elaris Browser. It lives in this repository under `crates/elaris-ui*`
and is built and maintained with the browser. It began as a copy of [Rune](https://github.com/anomalyco/rune) and
now evolves on its own around what a browser needs. The decision is recorded in
[ADR 0001](adr/0001-internalise-rune-as-elaris-ui.md).

Elaris UI is internal. It is not published, has no public API guarantees, and Elaris is its only consumer.
See [SwiftUI in Rune](swiftui.md) for custom native views and [native surfaces](native-surfaces.md)
for popovers, glass and presentation.

## Crates

| Crate | Role |
| --- | --- |
| `elaris-ui` | Windows, elements, layout, input, animation, platform integration |
| `elaris-ui-kit` | Ready-made components and theming |
| `elaris-ui-core`, `-text`, `-gpu`, `-image`, `-media`, `-motion`, `-staging`, `-taffy`, `-edit`, `-spell`, `-highlights` | Rendering, text, GPU, media and layout building blocks |
| `elaris-ui-theme-opencode` | A theme used by the kit's tests and examples only |
| `procwatch` | Process sampling helper |
| `vendor/` | Patched third-party crates (`winit`, `wgpu-hal`, `naga`, `parley_engine`, `sctk-adwaita`, `accesskit_*`, `tiny-skia-path`), each with a `.patch` that records the change and a `scripts/vendor-*.sh` that regenerates it. |

Browser behaviour (tabs, history, sessions, permissions, downloads, navigation policy) stays in `src/` and
`crates/elaris-core`. The framework never depends on them. See the layering in the ADR.

## Provenance

The exact baseline is in [`third_party/rune/PROVENANCE.md`](../third_party/rune/PROVENANCE.md): upstream
`anomalyco/rune` at `308baad4b`, the Elaris fork at `807a51f34bbe` (tag `final-rune-sync`), imported on 2026-12-02. Rune is
MIT licensed; its licence and notices are in `third_party/rune/` and are reproduced in `THIRD_PARTY_NOTICES.md`.
Keep copyright notices when moving or renaming code.

The standalone fork <https://github.com/obliqueco/rune> is kept as a historical reference and is not used by any
build.

## Taking upstream changes

Elaris UI does not merge Rune. Watch <https://github.com/anomalyco/rune> for fixes worth having: security and memory
safety, rendering, performance, accessibility, platform compatibility, GPU resource management and stability.
Review each one on its own and skip architectural changes that conflict with Elaris.

```sh
./elaris adopt-rune --check <upstream-commit>   # does it apply? commits nothing
./elaris adopt-rune <upstream-commit> [...]     # port it, keeping the author
```

The command fetches the commit from <https://github.com/anomalyco/rune> (or `--repo <url-or-path>`), renames crate paths
and identifiers for Elaris UI (`crates/rune-*` to `crates/elaris-ui-*`, `rune_*` to `elaris_ui_*`, `rune::` to `elaris_ui::`),
drops files Elaris UI does not carry (`www/`, `site/`, `examples/`, `research/`, and the parts listed as `REMOVED` in `tools/elaris_cli/adopt_rune.py`), applies it with `git am -3`, and adds a
`Rune-Commit: <sha>` trailer. `git am` keeps the original author. It leaves `RUNE_*` variables and `rune_compositor` alone.
It needs a clean working tree and refuses merge commits.

Read the result before building. The history was squashed on import, so there is no common base: where Elaris has diverged,
or upstream split a file we edited, the patch stops mid-way. Resolve it, `git am --continue`, and add the trailer with
`git commit --amend --trailer 'Rune-Commit: <sha>'`. Then add the row the command prints to the table below.

| Date | Upstream commit | Summary | Elaris commit |
| --- | --- | --- | --- |
| 2026-12-06 | `ac29a92d7` | perf(gpu): smaller default shared allocation blocks (memory-policy portion only) | `d8a63626d` |
| 2026-12-09 | `0404f1802` | perf(gpu): cap default GPU suballocation blocks at 8 MiB | `d8a63626d` |
| 2026-12-02 | `bbfb54def` | fix(clipboard): copy and paste on Wayland compositors without data-control (GNOME) (#3276) | `ff47ed264` |
| 2026-12-02 | `888cd328d` | fix(rune-edit): rebase display transforms on undo and redo (#3277) (#3292) | `1a41e934a` |
| 2026-12-07 | `864529032` | perf(text): shrink idle outline backing (outline-store portion only) | `a331566d7` |
| 2026-12-09 | `ed4177405` | perf(text): purge stale-scale glyph and icon masks (adapted to Elaris atlas) | `951a20b6f` |
| 2026-12-02 | `f7ed7728a` | fix(rune-dev): exclude submodule gitlinks and directories during source collection (#3291) | `00b6eac6a` |
| 2026-12-02 | `c14bb8807` | fix(paint): include parent dissolve state in PaintKeep own_key (#3299) | `9462f7bf8` |
| 2026-12-02 | `4e7faa49d` | fix(runtime): clear live_only check when follow-up poll commits (#3293) | `e3f41b8dc` |
| 2026-12-02 | `d7ca6c5eb` | fix(render): serialize tests touching global prewarm slot (#3305) | `9349b290d` |
| 2026-12-02 | `a7a6f3552` | test(media): fix underrun recovery drain race in audio output test (#3286) | `ec0500473` |
| 2026-12-09 | `d5adc4062` | perf(ui): release idle tree scratch and skip release-only diagnostic allocation (partial port) | `e5d9bc44f` |
| 2026-12-02 | `49e88231a` | fix(wgpu-hal): recreate Vulkan command pool on shrink so NVIDIA releases peak host memory (#3306) | `a1589aff3` |
| 2026-12-02 | `f80b6982d` | fix(runtime): stop rebuilding view on built-in keyboard scrolling (#3312) | `872fb9cf5` |
| 2026-12-09 | `8685adc03` | perf(input): skip idle native IME redraws (#4917) | `ddaaa86b5` |
| 2026-12-02 | `c2cf59210` | fix(focus): drop focus handoff when modal returns focus to nothing (#3311) | `0cbcd8322` |
| 2026-12-02 | `0f36ed7d3` | fix(x11): map InputOnly XDND source window before pointer/keyboard grabs (#3310) | `b36d8bea4` |
| 2026-12-06 | `ac29a92d7` | perf(render): cap spare layer targets (layer-pool portion only) | `33a3d35fb` |
| 2026-12-09 | `0d1b9c82b` | perf(metal): avoid startup upload blits and trim idle spares (bounded wait adaptation) | `daa638457` |
| 2026-12-02 | `a48b98368` | fix(wayland): cache compiled XKB keymap per UI thread for layer-shell overlays (#3296) (#3309) | `e5ff22d75` |
| 2026-12-09 | `d7c657931` | fix(render): preserve pending glyph atlas uploads | `5f1ceca55` |
| 2026-12-09 | `8450acd8f` | fix(render): retry transient embedded surface timeouts | `879f9a73d` |
| 2026-12-09 | `d4084979a` | fix(render): redraw overlapping software backdrop blurs correctly | `e62feb2e5` |
| 2026-12-09 | `455564b61` | fix(linux): recognise unavailable desktop portal replies | `f0d560a98` |
| 2026-12-09 | `734cb608f` | fix(render): keep slow GPU warm-ups available after completion | `f457dae84` |
| 2026-12-16 | `5accbbc23` | perf(images): pack idle atlas shelves in 64-row units (idle sizing only) | `f1f72f5a6` |
| 2026-12-12 | `dbf5f7a08` | fix(edit): keep IME preedit cursors on UTF-8 boundaries (ime preedit cursor normalization only) | `2c92fe604` |
| 2026-12-12 | `29b16bfc5` | perf(ui): avoid allocating tooltip targets on pointer probes (borrowed tooltip target probes only) | `a4094a15e` |
| 2026-12-11 | `bf4d06412` | fix(ui): snap layout when interface zoom changes | `849d65644` |
| 2026-12-16 | `7f2ff73b6` | perf(text): avoid per-cubic allocations when smoothing macOS glyphs | `0be04adf1` |
| 2026-12-18 | `0dae67011` | fix(input): smooth drag release velocity against brief lift pullback (#9810) | `19638a133` |
| 2026-12-19 | `890c1b2ce` | fix(rune-runtime): advance Bézier WheelEase on first positive frame (#9982) | `ec8b190bb` |
| 2026-12-13 | `70c45995b` | fix(motion): keep folds, fades and streaming content in sync (group opacity's fade only) | `2ebc23e07` |
| 2026-12-10 | `70ba2fed2` | fix(paint,text): invalidate PaintKeep on mid-frame atlas eviction and block caching missed glyphs (#5596) (without the idle paint stamp) | `344897f0a` |
| 2026-12-08 | `4185f3af6` | fix(paint): disable PaintKeep inside rotated layers (turn_index != 0) (#4495) | `2c71d8531` |
| 2026-12-04 | `f118ed6f0` | fix(paint): allow paint keep to copy unchanged still El::pixels subtrees (#3540) | `f10d4ca06` |
| 2026-12-07 | `a7ac3f5cc` | fix(paint): re-check ImageAtlas::can_hold before reporting debug keep_check mismatch (without Pixels::update_rects) | `7d2615fb0` |
| 2026-12-22 | `6af4d3bbc` | perf(runtime-paint): preserve shift reuse across resting hidden hover-owner nodes (adapted to Elaris) | `815c0c770` |
| 2026-12-06 | `9e0b8f494` | fix(text): stop shaving ascenders on faded, live and grid text (without per-line layout overrides) | `8e30fc3a3` |
| 2026-12-09 | `5a2d75fe8` | perf(paint): skip redundant layers inside rounded clips (desktop paths present here) | `aa2102d83` |
| 2026-12-08 | `df014adfd` | perf(paint): extend loop_step to TRACKS/LIVE/SCROLL and relax PaintKeep::shift (only the part that moves layers) | `f63589096` |

### Desktop ports, 2026-12-22

Screened upstream through [`fc2756edb`](https://github.com/anomalyco/rune/commit/fc2756edb). These are selected
changes, not a new baseline. The source revisions below identify the original patches and their authors.

| Area | Rune revisions | Elaris scope |
| --- | --- | --- |
| Desktop scrolling | `f7b14de30`, `c2cc0117a`, `3b6591237` | Native trackpad elasticity, per-axis chaining and touch rebound in browser UI, not Ladybird content. |
| Desktop accessibility | `587c2ec8f`, `dd4076525` | Speak current shortcuts through AX help and AT-SPI descriptions with the pinned adapters; track VoiceOver independently of accessibility activation. |
| Metal | `ed6bccd2a` | Shrink hidden drawable pools, keep the layer's contents (clearing them blanks every later frame) and reject stale native presentations across hide/show. |
| Accessibility | `e46059164`, `4a323ffa7`, `061a4da77` | Omit uncopied text from selectable runs, expose meaningful separators and preserve heading levels. |
| Accessible scrolling | `687f2171e`, `eb733ac52` | Keep both offsets in double precision through the request queue; no virtual-list replacement. |
| Scrolling | `2a6675fce`, `105be317a`, `fedf6a559`, `4d0a62e87`, `13c057c5f`, `fe9997364` | Track fling velocity in a ring, rebase touch holds, distinguish direct touch from synthesized motion and correct horizontal autoscroll. |
| Hover | `4494e42bd`, `a35d78532`, `7c8a6e632` | Preserve ancestor capture, narrow candidates to ancestors while retaining Elaris hit order, skip resting animation work. |
| Painting | `1cda6606d`, `3f35e8157`, `fa6790b3e`, `395c7d1c6`, `73e878f6e`, `698d8f1e0` | Bound damage, cluster dirty rectangles, permit transparent black partial clears, account for scroll precision and respect clipping and opacity. |
| Text and layout | `36b387414`, `9653dbf37`, `d16c4b969`, `4750deb0b`, `c2f106167` | Invalidate stale text and grid layouts, reuse line segmentation, streamline layout stack growth and dictionary probes. |
| Input | `44b380872`, `34a1d599e`, `f6c22502f`, `433601b54`, `e5292d86d` | Preserve focus on window drags, skip redundant touch moves, parse chords, separate selection bands and map IME hits. |
| Kit | `7465b029a`, `f12f1e9df`, `32e23e622`, `cf06a962d`, `f085fefff` | Slider geometry, RTL split drag, submenu highlighting, elevation input, type-ahead and spinner math. |
| macOS | `d1c85a943`, `bb2342cda` | Native menu images and overlay occlusion retries. |
| Linux | `d47072718`, `fbbee6d7b`, `7a8f0f81b`, `d6c03fa56`, `74aeeb785` | Launch timing, AppImage startup, Wayland overlay input and sizing, portal filters. |
| Runtime | `f07f1ca85`, `62c1220c9`, `910d998c4` | Observer ordering, unwind safety and CPU boot recording bounds. |

## Working on it

- Change the framework in its own commit, with tests, and keep it free of browser concepts.
- **Refresh-rate independence is permanent.** Each window follows the presentation cadence of its associated display where the platform exposes it. Do not add an application-wide 60 Hz cap or infer a refresh rate when timing is unavailable. Animation progress uses monotonic elapsed time, and settled windows remain idle until invalidated.
- **A frame copies what it painted before and would paint again.** Debug builds paint it anyway and print where the two differ.
  With `RUNE_PAINT_KEEP_STRICT=1`, which `./elaris check` and CI set for the browser tests, a difference fails the test.
  `RUNE_PAINT_KEEP=0` turns copying off, to see whether a drawing bug comes from it. `RUNE_PAINT_KEEP_LOG=1` prints how many
  nodes each frame copied and why it couldn't copy the others.
- `vendor/*.patch` files are the source of truth for patched crates. Regenerate with the matching script rather than
  editing `vendor/<crate>` by hand.
- Formatting, lints and the `unwrap`/`expect` ratchet follow the quality policy below.
- `./elaris hot` runs the hot-reload launcher from `scripts/rune-dev` and `tools/rune-dev-guard`.
- To recover the last standalone revision: `git clone https://github.com/obliqueco/rune && git checkout final-rune-sync`.

## Dependency decisions

| Crate | Locked | Decision |
| --- | --- | --- |
| `naga` | 30.0.2 with `vendor/naga.patch` | The patch fixes `Statement::Emit` ranges when constant folding (gfx-rs/wgpu#7793) and 30.0.2 does not include it: it only widens one `cfg` in `front/mod.rs`. `vendor/naga` was 30.0.1, so cargo ignored it (`patch not used`) and `naga_override_tests` failed. It is rebased onto 30.0.2 with `scripts/vendor-naga.sh 30.0.2`. Delete the patch only when a naga release contains the fix. |
| `taffy` | 0.15.1 (`>= 0.15.1` required) | 0.15.1 clamps an auto-width flex row to fit-content as `elaris-ui-taffy`'s `LayoutStore` does, so the upstream baseline now measures as often. Layout parity is unchanged; the differential test expects equal counts. |
| `wgpu-hal` | 30.0.1 patched, `wgpu` 30.0.2 | Unchanged; builds and passes with `wgpu`/`wgpu-core` 30.0.2. |

## Quality policy

Elaris UI is first-party code. It keeps Rune's lint strictness where the code already meets it, and ratchets the rest.

- **Formatting.** `cargo fmt --check` covers every framework crate (`max_width = 120`, `use_small_heuristics = "Max"` in each
  `rustfmt.toml`). The one-off formatting commit is listed in `.git-blame-ignore-revs`
  (`git config blame.ignoreRevsFile .git-blame-ignore-revs`). Exception: `elaris-ui` stays unformatted
  (`disable_all_formatting`) because rustfmt cannot resolve the Windows-only `#[path]` test includes under
  `src/platform/win32/drop_target`. Restructure those includes, then enable formatting.
  `vendor/` is never formatted: it mirrors upstream plus its `.patch`.
- **Clippy config.** Rune's `clippy.toml` (no `dbg`/panic/unwrap in tests; `std::env::var`, `SystemTime::now` and
  `Instant::now` disallowed in favour of `elaris_ui_core::env`/`time`) is copied into each framework crate, because clippy reads
  the file beside a crate's manifest and Elaris's own crates must not be affected. `tools/check_ui_source.py` fails when a copy
  differs from `crates/elaris-ui/clippy.toml`. `disallowed_methods`, `dbg_macro`, `await_holding_*` and
  `undocumented_unsafe_blocks` are denied.
- **`unwrap`/`expect`/`todo`.** The crates still `allow` `unwrap_used` (373 hits in non-test code), `expect_used` (162) and
  `todo` (0). They are temporary allowances. `tools/check_ui_lints.py` counts them per crate and fails CI when a count rises above
  `tools/ui_lint_baseline.json` on macOS or `tools/ui_lint_baseline_linux.json` on Linux. The native backend code differs
  between hosts, so CI checks both macOS and x86-64 Linux independently. The original baseline commit (`3a2c807e`) also counted 320
  `elaris-ui` unwraps on Linux with Rust 1.98; the Linux baseline starts at the current, lower count of 318.
  Lower the appropriate baseline with `--update` on that host after removing some. Tests may use them.
- **`type_complexity`** is allowed in `elaris-ui` only; its signatures are inherited.
- **`needless_range_loop`** is allowed in `elaris-ui` (temporary; Rust 1.100's clippy flags its indexed loops). **`default_constructed_unit_structs`**
  is allowed in `elaris-ui-media` because `backend::Native` is a unit struct only on some platforms. A few `needless_bool` cases are allowed
  per function where other platforms add guards.
- **`unsafe`.** `unsafe_code` is denied by default; FFI and SIMD modules opt in locally and every block needs a `SAFETY` comment
  (`undocumented_unsafe_blocks = deny`). On macOS that holds. The Linux- and Windows-only blocks are not compiled in macOS
  checks, so their comments are only verified when CI builds those targets. Counts of `unsafe` blocks today: `elaris-ui` 1,565,
  `elaris-ui-media` 328, `elaris-ui-gpu` 104, `elaris-ui-text` 52, `elaris-ui-image` 38, `elaris-ui-spell` 16, `elaris-ui-core` 12,
  others 1-2 or none. Invariants have not been audited line by line.

## Architecture

[Phase 3 architecture](ui-architecture-phase-3.md) describes the implemented API and ownership changes and the motion follow-ups.
