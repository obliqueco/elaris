# ADR 0001: Internalise Rune as Elaris UI

- Status: accepted
- Date: 2026-12-02

## Context

Elaris built its desktop interface on [Rune](https://github.com/anomalyco/rune) through a fork,
`obliqueco/rune`, pinned from `Cargo.toml` as a Git dependency. The fork held 49 Elaris commits on top of
upstream. Browser work kept needing framework changes, and each one meant a change in a second repository, a pin
update, and a merge from upstream that was getting harder. The last merge touched 41 files with conflicts because
upstream had split large modules (`window`, `overlay`, `el`) while Elaris edited the same code. Upstream also moves
quickly: about 470 commits in four days before the final sync.

Rune is a general-purpose framework and does not accept pull requests. Elaris's changes (native macOS popovers and
hosted layers, Wayland surface sizing, accessibility tree grafting, close and quit guards) are browser-shaped, and the
fork's documentation already asked for them to avoid browser concepts in Rune's API.

## Decision

Import the final synchronised Rune source into this repository as ordinary workspace crates and maintain it here as
**Elaris UI**. Elaris is its only consumer. We keep its Rune origin and licence, drop the standalone
dependency, and stop merging upstream.

Elaris UI may contain browser-oriented UI: tab strip layout, animated sidebars, split panes, shared-element
transitions, drag and drop, window chrome, webview surface compositing, native effects, navigation gestures and
overlay systems. It does not own browser business logic.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Stay on the fork and keep merging | Keeps the two-repository workflow and growing conflicts, and constrains every change to Rune's direction. |
| Keep the fork as a submodule or path dependency | Same coordination cost with more tooling, and contributors need a second checkout. |
| Contribute everything upstream | Upstream takes issues, not pull requests, and much of our work is browser-specific. |
| Rewrite from scratch | Months of work to reach text, GPU, accessibility and platform parity we already have. |
| Move to GPUI, Iced or another framework | A different rendering and layout model means rewriting every view, and none is built around embedding a native web engine surface. |

## Consequences

Benefits:

- One repository, one review, one CI run for a change that spans browser and UI.
- Freedom to change rendering, animation, layout, compositing and platform integration without upstream constraints.
- No pin or fork-sync procedure; new contributors clone Elaris and build.

Costs:

- Elaris now owns the framework's bugs, security fixes and platform support, including targets it does not ship
  (Windows and Android code paths come with the import and are not tested by Elaris CI). The web target was
  removed later, because Elaris never runs its interface in a page.
- Upstream fixes must be found and ported by hand.
- The repository is larger: the working tree adds the
  imported crates, `vendor/` forks and their generating scripts.

## Baseline

| | |
| --- | --- |
| Upstream | <https://github.com/anomalyco/rune> at `308baad4b` (`dev`, 2026-12-02; upstream CI green) |
| Elaris fork | <https://github.com/obliqueco/rune> at `807a51f34bbe4c328b1230ea88fa75cc1b341732` |
| Tag | `final-rune-sync` on the fork |
| Synchronised | 2026-12-02; previous base `cf78d499`, previous fork head `59daadaeb` |
| Excluded upstream changes | None intentionally |

Elaris-specific changes carried over (49 commits ahead of upstream, not counting reverted work):

- Native macOS overlays: popover presentation, attaching an overlay to the key window, Liquid Glass that refracts hosted surfaces.
- Hosted native surfaces on macOS: wrapper layers, clip inheritance, corner radius, edge overlap, an app-provided layer.
- Wayland: app surface sizing, subsurfaces, window-wide backdrop, touchpad scroll scaling, occlusion of suspended windows.
- Accessibility: grafting foreign accessibility trees under elements, assistive-client start and stop notification.
- Windows and input: close and quit requests that apps can veto, borderless minimise, window drag tracking, held wheel handlers, borrowing a raw display handle.
- Views and rendering: display-only and unpainted views, per-element press scale, backdrop blur that replaces what it blurs, releasing media frames when idle.
- `vendor/winit.patch` carries a macOS `swipeWithEvent:` change beside the upstream patch set.

Validation at the baseline: Rune's unit and integration tests and `scripts/check-local.sh` passed on macOS, and Elaris
built, linted and ran its tests against it. Two Elaris tests
(`horizontal_tabs::an_empty_horizontal_window_keeps_only_the_toolbar_until_a_tab_arrives` and
`layout_switch_preserves_split_tabs_and_window_state`) fail before and after the sync. Linux, Windows, Android and
web targets were not built for the final sync.

## Provenance and licence

Rune is MIT licensed, Copyright (c) 2026 Anomaly. The licence, Rune's third-party notices and a provenance record are
in `third_party/rune/`; `tools/notices.py` reproduces them in `THIRD_PARTY_NOTICES.md`. Imported crates keep
`license = "MIT"`; the rest of Elaris is GPL-3.0-only. The source was imported as one squashed commit, without the fork's git history. Per-commit authorship and the full
history stay in the standalone fork at the `final-rune-sync` tag.

Elaris UI is derived from Rune and is not presented as written from scratch.

## Architecture boundaries

```
Elaris Browser   browser state, navigation, sessions, profiles, permissions, history, downloads
      │          (src/, crates/elaris-core)
      ▼
Elaris UI        browser-oriented components, layouts, motion, drag and drop, gestures,
      │          window chrome, compositing interfaces      (elaris-ui, elaris-ui-kit)
      ▼
UI core          rendering, text, layout primitives, input, accessibility, GPU resources,
                 platform abstraction                        (elaris-ui-core, -text, -gpu, ...)
```

This is a conceptual layering, not a crate per layer. Rules:

- Dependencies point downward only. The framework never depends on the browser, and the browser reaches Ladybird
  through its own bridge, not through the UI crates.
- The framework does not own history, session persistence, navigation policy, profile storage or permission decisions.
  It exposes mechanisms; the browser supplies policy.
- Webview surfaces enter the UI through explicit compositing interfaces, so the engine and the UI stay independent.
- Keep platform code isolated per platform and keep shared logic platform-free.

## Taking upstream changes

No routine merges. Review Rune for security, memory-safety, rendering, performance, accessibility, platform, GPU
resource and stability fixes, and port them one at a time, keeping the original author and recording the upstream
commit. Skip architectural changes that conflict with Elaris. The procedure and a log of adopted patches are in
[docs/ElarisUI.md](../ElarisUI.md).

## Principles

- Elaris is the only required consumer: no Rune API compatibility, no external API stability, never published.
- Prefer simple, idiomatic code and clean ownership with predictable resource lifetimes.
- Smooth, interruptible animation and responsiveness are core capabilities.
- Use native platform functionality where it improves the experience, and keep it behind platform modules.
- Keep accessibility and keyboard interaction working, and keep or improve test coverage.
- Add dependencies reluctantly. Remove unused functionality only after confirming it is unneeded on every supported
  and planned platform.

## Migration and rollback

1. Sync the fork with upstream and validate it (tag `final-rune-sync`).
2. Pin Elaris to that revision.
3. Import the source into this repository.
4. Switch the workspace to the local crates.
5. Rename the crates to Elaris UI.
6. Update tooling, CI and documentation.

Each step is a separate commit on one branch, and the import is a merge commit. To roll back, revert the import
merge with `git revert -m 1`, together with the later steps: that returns to the Git dependency pinned at
`final-rune-sync`. Resetting Elaris to its pre-migration commit returns to the earlier fork pin (`59daadaeb`). The old
fork is not deleted or rewritten. Archiving it is a recommendation for the maintainers once the migration has shipped,
not part of this change.
