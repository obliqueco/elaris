# Elaris UI provenance

Elaris UI (`crates/elaris-ui*` and `vendor/`) is Rune source imported from the Elaris Rune fork and renamed. It is ordinary Elaris source, not a submodule or external dependency. This file records where it came from; it keeps Rune's name in the places that refer to the original project.

| | |
|---|---|
| Original upstream | <https://github.com/anomalyco/rune> |
| Upstream commit | `308baad4b` (`dev`, 2026-12-02) |
| Elaris fork | <https://github.com/elarisbrowser/rune> |
| Fork commit | `807a51f34bbe4c328b1230ea88fa75cc1b341732` |
| Fork tag | `final-rune-sync` |
| Synchronised | 2026-12-02 |
| Previous sync base | `cf78d499` (2026-11-28); previous fork head `59daadaeb` |
| License | MIT, Copyright (c) 2026 Anomaly (`third_party/rune/LICENSE`) |

## Layout

The crates were imported with the fork's paths (`crates/rune`, `crates/rune-<x>`, `themes/opencode`) and then renamed. Old to new:

| Rune | Elaris UI |
|---|---|
| `crates/rune` (`rune`) | `crates/elaris-ui` (`elaris-ui`) |
| `crates/rune-<x>` (`rune-<x>`) for `core edit gpu highlights image kit media mermaid motion spell staging taffy text` | `crates/elaris-ui-<x>` (`elaris-ui-<x>`) |
| `themes/opencode` (`rune-theme-opencode`) | `crates/elaris-ui-theme-opencode` |
| `crates/procwatch` | unchanged |
| `vendor/<crate>` and its `.patch` | unchanged; `rune-tiny-skia-path` keeps its package name |
| `www/public/fonts/geist*.ttf` (test fixtures) | `crates/elaris-ui-text/tests/fonts/` |
| WGSL files of `crates/rune-fx` and `crates/rune-light`, included by GPU shader tests | `crates/elaris-ui-gpu/tests/fixtures/rune-{fx,light}/` (shader sources only) |

`scripts/` holds the vendor regeneration scripts, `rune-dev` and `web-build.sh`; `tools/rune-dev-guard` is the hot-reload guard. The fork's root `LICENSE`, `THIRD_PARTY_NOTICES.md`, `ARCHITECTURE.md` and `CHANGELOG.md` are in this directory.

Left as `rune` on purpose: the `RUNE_*` environment variables, thread names, cache-key domain strings, bundle identifiers in tests, the `rune_compositor` settings key, the `scripts/rune-dev` launcher, comments, and the shader sources (their hash is checked against precompiled Metal and DX12 shaders). The `elaris_ui_*` crate names are not API-stable.

## History

The source is imported as a single squashed commit, without the fork's git history or its contributor graph. The imported paths equal the fork's `final-rune-sync` tree. Excluded: `www`, `site`, `examples`, `research`, `spikes`, `demo`, and crates Elaris does not build (`rune-fx` and `rune-light` contribute only the shader sources above, copied from the tag). Authorship and the complete original history stay recoverable from the fork at the `final-rune-sync` tag.

## Upstream patches adopted since the import

None. See [docs/ElarisUI.md](../../docs/ElarisUI.md) for how to adopt one and where to record it.
