> **Elaris UI.** This crate is part of Elaris Browser's in-repo UI framework, derived from [Rune](https://github.com/anomalyco/rune)
> (see [`docs/ElarisUI.md`](../../docs/ElarisUI.md) and `third_party/rune/PROVENANCE.md`). It is internal and unpublished, and
> not an externally maintained dependency. The text below is Rune's original README and still uses its name and paths.

# rune

Rune's core crate: views, layout, animation, GPU rendering, text, native platform bridges, and
headless agent tooling. Apps depend on `rune` alone; it re-exports the public APIs of the
foundation crates beneath it (`elaris-ui-core`, `elaris-ui-motion`, `elaris-ui-gpu`, `elaris-ui-image`, `elaris-ui-text`,
`elaris-ui-edit`, `elaris-ui-spell`, `elaris-ui-media`).

- **How it works internally:** [`ARCHITECTURE.md`](../../third_party/rune/ARCHITECTURE.md) (crate layering,
  single-thread frame pipeline, `RuntimeCore` state ownership, hosts, and shader variants).
- **Companion docs:** [`elaris-ui-kit`](../elaris-ui-kit/README.md) (themable components).

## Using Elaris UI

Elaris UI is an internal crate: Elaris depends on it by path and pins nothing. The vendored `[patch.crates-io]`
forks it needs (`winit`, `sctk-adwaita`, `parley_engine`, `wgpu-hal`, `naga`, `accesskit_*`) are patched in the
workspace root `Cargo.toml` and live in `vendor/`. Patch `winit` and `sctk-adwaita` together, and
`accesskit_atspi_common` with `accesskit_unix`, as the root manifest does. To bring in an upstream Rune fix, see
[`docs/ElarisUI.md`](../../docs/ElarisUI.md).

### Linux system packages

Linux builds link `libxkbcommon` and `libwayland-client`:

- **Debian/Ubuntu:** `apt-get install libxkbcommon-dev libwayland-dev` (plus `libxkbcommon-x11-0`
  and `mesa-vulkan-drivers` for X11/Xvfb or software Vulkan).
- **Fedora:** `dnf install libxkbcommon-devel wayland-devel`
- **Arch:** `pacman -S libxkbcommon wayland`

Headless `--snap` runs need no display server. Visible opaque and transparent windows fall back to
`CpuPainter` when no Vulkan driver is present unless `CpuFirst::Off` or `WGPU_ADAPTER_NAME` is set.
Wayland-only apps can disable the default `x11` feature (`default-features = false`) so no X11
libraries are linked (clipboard then uses `wl-clipboard-rs` over Wayland data-control).

## Core model

### Views, state, and background work

- **Plain Rust views:** `fn view(s: &S, cx: &mut Cx<S>) -> El` builds an element tree with
  `row()`, `col()`, `el()`, and `text()`. Explicit `.key(..)` strings preserve retained identity
  across commits; scope app keys (or use `"parent/child"` paths) so they don't collide with
  component internals.
- **Queued handlers:** `.on_press(|s: &mut S| ..)`, `.on_press_tx(|s, tx| ..)`, and
  `.on_drag(|s, drag, tx| ..)` queue mutations between frames with `&mut S`, then re-run `view`
  and retarget spring tracks. Pointer hover and press states retarget tracks directly without
  re-running `view`.
- **High-frequency values (`Live<T>`):** scroll offsets, zoom, audio meters, and canvas pan/scale
  bind directly through `Live<f32>` (`El::live_opacity`, `El::live_translate`, `El::live_scale`)
  and `Tx::live_only()` with zero view commits per frame (see `examples/live-values`). Scaling
  does not clip to the element's box; clip an unscaled parent viewport (`.clip_soft(0.0)` or
  `.clip_rounded(r)`).
- **Off-thread work:** `elaris_ui::Latest<T>` runs debounced latest-wins queries on a bounded worker
  pool and wakes `poll` once with the newest answer; `elaris_ui::task::spawn` and `elaris_ui::task::serve`
  run one-off tasks and long-lived services off the UI thread; `elaris_ui::machine` models modal/timed
  flows as pure `step(&mut State, Event) -> Effects<Effect>` state machines fenced by `Attempt`.
- **Large lists and caching:** `El::virtual_rows` mounts only visible rows plus overscan (skipping
  `view` during pure scroll remounts when `&S` is unchanged), and `elaris_ui::memo` shares unchanged
  subtrees, flattened nodes, and Taffy layout subtrees across commits.

### Layout rules

Rune uses Taffy 0.15 (Flexbox and CSS Grid) over `elaris-ui-taffy::LayoutStore`. Every element defaults
to `display: flex`, `position: relative`, `flex-shrink: 0`, and `box-sizing: border-box` (`col()`
is `column`; `row()`, `el()`, and `text()` are `row`). Borders paint inside the box with zero
layout width unless `.border_layout()` is set.

- **Scrolling inside flex columns:** `.grow(g)` sets `flex: g 1 0` (`flex-basis: 0`), so a grown
  `.scroll(..)` inside an unbounded auto-height ancestor collapses to `0 pt`. Bound an ancestor's
  height (`.h(..)` or `.h_full()`) and add `.min_h(0.0)` on every intermediate flex column above
  the scroll viewport.
- **Truncation:** `.shrink()`, `.truncate()`, `.truncate_middle()`, `.truncate_head()`, and
  `.truncate_fade()` set `flex-shrink: 1` and lower automatic `min-width` to `0`.
- **Overlays and sticky headers:** `.anchored*` positions popovers and menus against an anchor
  key, flipping and clamping inside the window (or `.anchored_in(key)` boundary; `.anchored_fit`
  clamps both axes so long menus scroll). `.sticky_top`, `.sticky_bottom`, and `.sticky_left` pin
  headers during paint and hit testing without re-running layout.

### Motion, rendering, and materials

- **Analytic springs:** `Spring::new(duration, bounce)` tracks retarget keeping exact position and
  velocity. Layout animates per edge so stationary edges never jiggle; `Transition` keeps removed
  keyed elements mounted until their exit settles; colours interpolate in premultiplied OKLab.
  Nothing animates on frame 1; `Tx::instant()` snaps state updates; Reduce Motion replaces spatial
  travel with `REDUCED_FADE`.
- **Renderer and blending:** one instanced 128-byte uber-quad pipeline (`Classic`, `Windfoil`, and
  subpixel `Lcd` variants) draws rounded/squircle rects, borders, analytic Gaussian outer/inset
  shadows (`blur = 2σ`), Oklab linear/radial gradients, vector paths (`Shape`, `Area`), images,
  and glyphs, with inline soft-edge clips on every instance. All hosts and `Offscreen::new` blend
  in sRGB by default; `.srgb_blend(false)` (with `OFFSCREEN_FORMAT_LINEAR`) opts into linear-light
  blending.
- **Effects and backdrops:** `El::backdrop_blur` blurs in-window content behind an element;
  `El::system_material` (`Glass`, `Popover`, `Sidebar`) composes native `NSGlassEffectView` /
  `NSVisualEffectView` underlays on macOS (synced via `presentsWithTransaction`), Mica/Acrylic on
  Windows 11 (`windows-system-material`), and Wayland blur on Linux (drop opaque fills or use
  translucent alpha so the blur shows through); `WindowBackdrop` configures whole-window OS
  materials. Apps needing custom GPU passes (`rune-fx`, `rune-light`, `examples/gpu-compute`)
  attach a `Compositor<S>`.
- **Hosted panels on macOS:** call `cx.glass_style(GlassStyle::Frosted)` or
  `cx.glass_style(GlassStyle::Liquid)` in the window view. This applies to `SystemMaterial::Glass`
  and `cx.native_glass` panels, including overlays. Liquid is the framework default and falls
  back to Frosted when AppKit lacks `NSGlassEffectView`. The `elaris-ui-glass` crate owns the
  effect views; Rune keeps the same Metal layer, layout and input handling across style changes.
  Supply a readable fallback fill for Reduce Transparency and unavailable hosts.

### Text, editing, and key routing

Parley shapes and wraps text (two-tier shape + line-break cache so width resizes re-break without
reshaping). Default `FontSmoothing` is `On` (CoreGraphics pipeline port with ppem-dependent
subpixel steps and dilation) on macOS, and `WindfoilChromium` (GPU outline box
coverage with Skia text gamma) elsewhere; `Off`, `DirectWrite`, `Windfoil`, `Slug`, `HintedGpu`,
`Hinted`, `WindfoilRgb`, and `ClearType` are selectable via `App::font_smoothing` or
`Tx::set_font_smoothing`.

`TextEdit` (`crates/elaris-ui-edit`) provides single-line, multi-line, and rich text editing (inline
`Mark`s, `Mark::Pill` chips, paragraph blocks, multi-caret, bounded undo, HTML clipboard
import/export), paired with native IME bridges on macOS (`NSTextInputClient`), Windows (IMM32
clauses and reconversion) and Wayland (`zwp_text_input_v3`), plus platform spellchecking (`elaris-ui-spell`), cross-block
`selectable(true)` text, and `positioned_text(&PositionedText)` for glyph-less selectable and
accessible text layers over externally rendered pages (such as PDF bitmaps).

### Key routing

OS keys (after global shortcuts and native menu key equivalents) route to the first step that
consumes them:

1. **Active IME preedit:** `Return` and `Escape` during composition stay inside the input method.
2. **`App::on_key_capture`:** window-wide capture hook (skipped during IME composition);
   `tx.text_focused()` reports editor focus, and `tx.key_inferred()` marks modifier releases
   inferred from state changes or focus loss (`App::modifier_keys`).
3. **Active `El::key_layer` / `El::key_layer_up`:** routes keys to the topmost non-exiting,
   input-reachable key layer (not behind an open modal or `inert`) before focused routing when
   focus is outside the layer, or at the layer boundary when focus is inside.
4. **`El::on_key_preview`:** outermost-first capture walk from allowed ancestors down to the
   focused element (including focused text fields; stops at modal/`modal_scope`/inert boundaries).
5. **`El::on_key` / `El::on_key_any`:** innermost-first bubble walk from the focused element
   (skipped when a text field has focus).
6. **Default button:** unmodified `Return` presses `default_button()` unless the focused element
   claims `Return` (a field with `on_submit`, a `press_on_return()` control, a list/menu/tree/grid
   row, or a link).
7. **Field `on_input_key` & popovers:** runs on the focused editor; then unmodified `Escape`
   closes the topmost `El::on_escape` surface not behind a modal.
8. **Unfocused `App::on_key`:** runs when `tx.focused()` is `None`.
9. **Built-in focus navigation:** `Escape` dismisses the active modal (whole-window or
   `.modal_scope(host)`); `Tab`/`Shift+Tab` (and opt-in `Option+Tab`) move focus; arrows/Home/End/Page
   keys drive sliders and `focus_group`s; `Space` activates controls; `Return` activates
   `press_on_return()` items, rows, and links.
10. **Focused `TextEdit` editor:** handles typing, caret motion, selection, and clipboard shortcuts.
11. **Focused `App::on_key`:** fallback with `tx.focused()` set for keys the focused control
    passed up.
12. **Selectable text copy:** `Cmd/Ctrl+A` and `Cmd/Ctrl+C` on active read-only selections.
13. **Viewport paging:** `PageUp`, `PageDown`, `Home`, and `End` scroll the nearest
    overflowing scroll viewport around focus, the pointer, or the tree.
    `El::keys_scroll("list")` names the one they scroll with focus in a pane whose list lies
    beside the focus, such as under its search field. It comes before the one under the
    pointer, which they scroll only if the named one has nothing to scroll. On the root it
    names the one to scroll in place of the first in the tree. While a viewport or an element
    that names one has focus itself, `Up`, `Down`, `Space`, and `Shift+Space` scroll it too.

### Windows, trays, overlays, and media

- **Multi-window & lifetime:** `App::window`, `elaris_ui::open_window`, and `elaris_ui::run_windows` run
  multiple independent typed windows in one process, while `App::shared_window`,
  `Tx::open_shared_window`, and `AppHandle::open_shared_window` (`SharedWindowSpec<S>`) open
  secondary windows over the primary app's shared state `S` with automatic cross-window dirty/wake
  sync; `App::keep_running` / `windowless` keep tray or background apps alive after windows
  close; `App::single_instance` focuses an existing instance; `App::on_open_url` and
  `App::on_open_files` handle deep links and document opens.
- **Menus, trays, dialogs, and OS integration:** native menu bars (`App::menu`), pop-up/context
  menus (`Tx::popup_menu`), system status/tray items (`App::tray`: macOS `NSStatusItem`, Windows
  notification icons, Linux StatusNotifierItem), global shortcuts (`App::shortcuts`), native file
  dialogs (`native-file-dialog`) and modal alerts (`MessageDialog`), OS file drops (`on_drop_files`, `on_file_drag` across macOS,
  Windows, Wayland, and X11) and outbound drags (`drag_out` across macOS, Windows, Wayland, and
  X11 XDND v5), launch-at-login (`elaris_ui::login_item`), Spotlight indexing (`elaris_ui::spotlight`),
  credential storage (`elaris_ui::credentials`), haptics (`Tx::haptic`), and `rune-notify`
  notifications.
- **Overlays & embedded hosts:** `App::overlay` creates non-activating always-on-top surfaces
  (macOS `NSPanel`, Wayland `wlr-layer-shell`, X11 override-redirect, Windows `WS_EX_NOACTIVATE`
  tool windows; see `examples/overlay`). `LayerHost<S>` (`platform::embed`) renders directly into
  an Apple `CAMetalLayer` on macOS.
- **Images, video, and audio:** `Pixels` updates dynamic RGBA buffers without re-running `view`;
  `NativeSurface` imports zero-copy GPU video frames (macOS `IOSurface` via `CVMetalTextureCache`,
  Windows D3D shared textures, Linux dmabufs; see `examples/video-tiles`); `elaris-ui-media` provides
  `Player`, `Thumbnails`, `Recorder`, and `AudioOutput`.

## Accessibility

Every window and overlay exposes its tree through [AccessKit](https://accesskit.dev) (macOS
`NSAccessibility` / VoiceOver, Windows UI Automation / Narrator & NVDA, Linux AT-SPI / Orca) via
the default `accessibility` feature (`crates/elaris-ui/src/a11y/`).

- **Lazy and incremental:** nothing builds until an assistive client queries the surface;
  subsequent frames diff and send only changed nodes.
- **Semantic defaults:** `El::role`, `El::label` (or inner text on buttons/rows/tabs), `.key(..)`
  as the automation ID, focus, `expanded`, `checked`, slider ranges, `TextEdit` and `positioned_text` value/caret/line
  ranges, modal background pruning, and automatic omission of `secure` text and unlabelled layout
  wrappers. Icon-only buttons require `.label(..)` (or `.help(..)`).
- **Composite actions & testing:** `El::on_a11y_action` handles bubbled actions on
  container-managed widgets (`listbox`, `tree`, `grid`, `menu`, `tablist`). Inspect trees with
  `--tree` or `Runtime::accessibility_json`, and trigger assistive actions in tests with
  `Runtime::accessibility_action`.

## Launching fast

Run `scripts/app-audit <repo>` to scan an app for common startup and frame-budget pitfalls.

- **Prewarm GPU & shaders:** call `elaris_ui::prewarm_gpu()` first in `main` on macOS (or
  `prewarm_gpu_on(GpuBackend::Wgpu)` when opting out of the default native `metal-backend`). Rune
  ships precompiled `.metallib` shaders on macOS native Metal (refresh with
  `scripts/precompile-metal-shaders.sh` after editing WGSL) and precompiled DXBC uber shaders on
  Windows. Opt into background effect compilation after first present with `App::prewarm_effects`.
- **CPU-first startup (`CpuFirst`):** on Windows and Linux, opaque windows
  paint frame 1 immediately on `CpuPainter` and hand over to the GPU in the background
  (`CpuFirst::Auto`, overridable via `RUNE_CPU_FIRST`), staying on `CpuPainter` at idle when only
  software adapters (WARP, lavapipe) exist.
- **Defer non-visual startup to `on_ready`:** network, indexing, tray icons, and secondary windows
  belong in `App::on_ready`, which runs after frame 1. Land post-launch state within the first
  second via `tx.instant()` so startup stays still and holds at most two drawables.
- **Zero work at rest:** `poll` must return `true` only when visible state changed, and custom
  `Compositor::animating` must return `false` once settled. Resting windows release spare layouts,
  images, and GPU targets after 10 s idle (and call `malloc_trim(0)` once off-thread on
  Linux/glibc; disable with `App::trim_heap_at_rest(false)`).
- **Desktop iteration & Windows installers:** reuse hidden launcher windows (`AppHandle::hide` /
  `show`), and strip `__COMPAT_LAYER` (`Command::env_remove("__COMPAT_LAYER")`) when
  launching a Windows app from a `*-setup.exe` installer so `apphelp.dll` shims don't slow `main`.

## Agent tooling

Debug builds always include headless CLI flags; release builds opt in with
`features = ["tooling"]`. Headless runs use the real renderer and layout engine on a deterministic
virtual clock with no display server:

```sh
S=target/debug/settings
$S --list-scenes
$S --snap out.png [--scene light] [--at 0.4] [--settle] [--size 620x520] [--scale 2]
$S --tree tree.json [--settle]                 # elements, layout/drawn rects, styles, a11y tree
$S --script examples/settings/scripts/demo.json --frames 24 --every 3 --strip strip.png
$S --script examples/settings/scripts/demo.json --video demo.mp4 [--keys] [--pointer]
$S --trace run.jsonl                           # frame-by-frame motion trace for scripts/motion-audit
$S --window KEY --list-windows                 # select a secondary window or overlay
```

- **Headless integration tests:** `App::headless_runtime` drives clicks, keys, `TextEdit` input,
  timers, and layout/a11y assertions in `cargo test` without opening windows (`on_ready` is
  skipped unless `--realtime` is passed on the CLI).
- **Playground (`App::playground`):** register component stories via `rune-register` and launch
  with `--playground` to browse stories across themes, scales, and reduced motion, or snapshot
  them headlessly by story ID.

## Live Rust editing

Use `./elaris hot` (which runs `scripts/rune-dev`) for hot-patching, or `scripts/rune-dev` / `scripts/rune-hot` with the opt-in `hot` feature
(`hot = ["rune/hot"]`, backed by Dioxus `dx` 0.7.10 and `subsecond::HotFn` in
`crates/elaris-ui/src/hot.rs`):

```sh
scripts/rune-dev --local settings              # workspace example on this machine
scripts/rune-hot --manifest ../my-app/Cargo.toml --patch 'src/ui/**/*.rs'
```

- **What patches live vs restarts:** function-body edits (free functions excluding `main`, and
  inherent `impl` methods) plus value-only `const` edits (when not used in layout/type/discriminant,
  `const fn`, `static`, or startup contracts) hot-patch in place while preserving `AppSpec::init`
  state, scroll positions, and active springs; `AppSpec::setup` and `OverlaySpec::setup` also
  re-run through the patch table before the view recommits (guard one-time work on app state), and
  panicking patched `setup`, `poll`, `on_key`, or `view` callbacks fall back to startup.
  Signature, struct/type, `static`, layout-determining `const`, import, trait-impl, or dependency
  edits require a restart (`--local` and `scripts/rune-hot` rebuild and relaunch automatically,
  starting fresh from `AppSpec::init` unless the app opts into `App::dev_state(save, restore)`).
- **Headless live loop:** pass `-- --snap-on-patch out.png --hot-control control.json` to emit a
  fresh PNG + `.json` tree on every patch or atomic JSON control command (`tap`, `scroll`,
  `pause`, `step`).
