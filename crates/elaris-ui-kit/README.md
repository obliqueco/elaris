# elaris-ui-kit

Generic, themable UI components for Elaris UI (`elaris-ui`). Components read semantic tokens from a
`Kit`; the browser supplies its own theme, while `elaris-ui-theme-opencode` provides an alternate
theme for kit tests and examples.

## The split

| Crate | Holds |
|---|---|
| `crates/elaris-ui` | Elements, layout, renderer, `Theme::from_json`, box shadows, gradients, `El::anchored` overlays. |
| `crates/elaris-ui-kit` | `Kit` token schema (`Palette`, `Elevation`, `Type`, `Radius`, `Motion`, `Glyphs`, `Metrics`), components, and `Kit::neutral`. |
| `crates/elaris-ui-theme-opencode` | Light/dark theme tokens (`assets/theme.json`), fonts, icons, and `Kit` mapping used by kit tests and examples. |

## Quick start

```rust
let k = elaris_ui_theme_opencode::kit(cx.system_dark());
let mut layer = Vec::new(); // anchored overlays mounted above the body
let body = col()
    .child(Button::new("Save").variant(ButtonVariant::Contrast).on_press(|s: &mut App| s.save()).build(k))
    .child(Switch::new(s.sync).label("Sync").on_toggle(|s: &mut App| s.sync = !s.sync).build(k))
    .child(
        Select::new("model", &MODELS)
            .current(Some(&s.model))
            .open(s.open == Some("model"))
            .on_toggle(|s: &mut App| s.toggle("model"))
            .on_close(|s: &mut App| s.open = None)
            .on_choose(|s: &mut App, v: &str, _: &mut Tx| s.model = v.into())
            .build(k, &mut layer),
    );
elaris_ui_kit::root(body, layer)
```

- **Custom palettes & metrics:** `Kit::from_palette(PaletteSeed { bg, fg, accent })` derives
  accessible semantic tokens in OKLab; `k.metrics` overrides per-component heights, padding, radii,
  flat switch chrome, and `PopupBackdrop::frosted(sigma, alpha)` across menus and popovers.
- **Conventions:** non-overlay builders end in `.build(&k)`; overlays take `.build(&k, &mut layer)`
  and return their trigger element. Disabled controls drop attached handlers automatically;
  `.state(State::Hover | Pressed | Focus | Disabled)` forces visual story states.

## Components

See rustdoc on each builder and the examples under `crates/elaris-ui-kit/examples/` for options.

- **Controls & indicators:** `Button` (10 variants × 5 `ControlSize`s, optional `.rolling(key)`
  and inline `.shortcut(..)`), `IconButton`, `Switch` (compact, standard, `.flat()`),
  `SegmentedControl` (icons, badges, `.as_tabs()`), `Checkbox`, `RadioGroup`/`RadioItem`,
  `Slider`, `ColorPicker`, `TimeField`, `DateTimeField`, `TabStrip` (with `TabGroup` drag reorder
  and tear-out), `LineChart`, `BarChart`, `Badge`, `Keybind`, `Divider`, `Card`, `Accordion`,
  `Collapsible`, `Spinner`, `Loader`, `Progress`, `ProgressCircle`, and `ScrollBarStyle`
  (`.scroll_bar(&k)`, `.scroll_bars_xy(&k)`, `windows` preset, and `row_pitch` with zero view
  commits per scroll frame).
- **Text inputs & forms:** `TextInput` and `TextArea` wrap `elaris_ui::TextEdit` (single-line,
  auto-growing, or scrolling; rich `Mark`s, `Mark::Pill` chips, line fills, `.plain()` composer
  mode, `.read_only(true)`, and `on_change` / `on_submit` / `on_blur` hooks; see
  [`crates/elaris-ui-kit/examples/rich_editor.rs`](examples/rich_editor.rs)). Wrap inputs or `Select` in `Field` for a
  visible label and wrapped `.prefix()` / `.suffix()` help or validation text (passing `.label(..)`
  on the inner editor for screen readers; prefer `Field` + `TextInput` over legacy `TextField`).
- **Overlays & menus:** `Dialog`, `Popover`, `HoverCard` (all 12 Floating UI `Placement`s),
  `Select`, `Combobox` / `PopupList` (virtualized fuzzy-filtered listboxes), `Menu` and
  `context_menu` (checkbox/radio items, nested `on_submenu` WAI-ARIA navigation, viewport-clamped
  scrolling, `Menu::from_popup_menu`), `Tooltip`, and `Toast` / `ToastRegion`.
- **App shell (`elaris_ui_kit::shell`):** `SplitView`, `Sidebar` (`SidebarSection`, `SidebarRow` with
  inline rename and spring drag `Reorder`, `Sidebar::virtual_rows`, `SidebarPeek`,
  `SidebarToggle`), `Toolbar`, and full-window `Page` sharing traffic-light insets and drag bands
  (`cargo run -p elaris-ui-kit --example shell`).

- **Tree and Table:** virtualized single-tab-stop controls with state-owned cursors and ARIA
  `tree` / `grid` semantics. `Tree` + `FileTree` collapse single-child folder chains, filter
  ancestors, lazy-load branches, and scroll 50k nodes at ~0.4 ms p50 (`--example tree`). `Table`
  + `TableState` support sticky resizable/reorderable headers (`TableColumn::label` for icon
  headers), sorting, `scroll_bar(true)`, `selectable_cells(true)`, `scroll_wide(true)` with
  sideways arrow keys, `frozen_columns`, and `virtual_columns` across 100k+ rows (`--example table`).
- **Markdown (feature `markdown`):** streaming-friendly CommonMark + GFM tables (`Markdown::new`),
  cross-block `selectable(true)` copy, `markdown::find` byte-range highlights, `MissingImage`
  fallback modes, `diff` fences, 80-language build-time syntax highlighting via `elaris_ui_kit::syntax`
  (`elaris-ui-highlights`), and 17 native diagram types via `mermaid` fences (feature `mermaid`,
  `elaris-ui-mermaid`).
- **Diff (`elaris_ui_kit::diff`):** `diff::parse` and `FileDiff::from_texts` feed a virtualized
  `DiffView` supporting unified and split modes (wrapped via `set_wrap(true)` or unwrapped with
  horizontal `scroll_bar(true)`), word-level highlights, syntax colouring, expandable context
  folds, sticky file headers, line-range selection, and inline review annotations
  (`cargo run -p elaris-ui-kit --example diff`).

### Accessibility

Every component populates Elaris UI's accessibility tree (see "Accessibility" in
[`crates/elaris-ui/README.md`](../elaris-ui/README.md)): role, accessible name (visible label, inner text,
or explicit `.label(..)` / `.help(..)` on icon buttons and editors), numeric/choice values,
expanded/checked/selected/modal states, and live regions for errors, badges, and toasts.
`tests/a11y` verifies component trees against goldens in `tests/a11y/golden/` (`RUNE_BLESS=1`
updates them).
