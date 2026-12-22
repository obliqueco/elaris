# Repository layout

Elaris keeps the repository organized by ownership and execution path. Runtime Rust modules are
grouped under `src/runtime/`, browser-specific modules under `src/browser/`, and platform code
under `src/platform/`.

| Path | Contents |
| --- | --- |
| `src/` | Application crate entry points and top-level runtime composition |
| `src/app/` | Application state, lifecycle, window coordination, and user actions |
| `src/browser/` | Tabs, navigation, browser state, input routing, shortcuts, and site controls |
| `src/engine/` | Engine-thread ownership, commands, updates, rendering, and Ladybird integration |
| `src/runtime/` | Shared services: storage, profiles, omnibox, input translation, toasts, and startup diagnostics |
| `src/platform/` | Operating-system facades and platform implementations |
| `src/ui/` | Elaris UI views, components, surfaces, and themes |
| `crates/` | Reusable domain and UI workspace crates |
| `bridge/` | The C++ ABI bridge and headless Ladybird views |
| `benchmarks/pages/` | Web pages used by performance and integration benchmarks |
| `benchmarks/scripts/` | Benchmark harnesses and sampling scripts |
| `benchmarks/native/` | Native macOS benchmark probes |
| `benchmarks/data/` | Benchmark patches and static input data |
| `tools/` | Developer commands, checks, release helpers, and benchmark tooling |
| `scripts/` | Repository maintenance and vendoring entry points |
| `docs/` | Design, architecture, development, release, and benchmark documentation |
| `assets/` | Branding, icons, fonts, and launch media |

Generated build output stays outside the tracked layout in `build/`, `target/`, and
`linux-test-results/`. Local Rune checkouts and captures are also intentionally untracked.

Use `./elaris check --fast` while editing and `./elaris check` before pushing. New code should be
placed with the owner that consumes it rather than added to the repository root.
