# Elaris UI architecture, Phase 3

| Priority | Finding and decision | Benefit and risk |
| --- | --- | --- |
| 1 | Shared window startup and promotion registered a peer separately from constructing its runtime. The constructor now takes the window waker and registers against its own state slot. | Callers cannot supply a subscription from another state slot. Startup, promotion and Android callback replacement need coverage. |
| 2 | Typed and state-free press handlers duplicated button role promotion. They now use one registration path. The unused in-place setter was removed after checking repository call sites. | One place to maintain activation semantics. Existing state-free handler tests exercise role, pointer, touch and keyboard dispatch. |
| 3 | Two crate-shaped directories held only fixtures included by Metal tests. They now live under the GPU crate with upstream project names and path mappings. | The fixture owner is evident. The move affects test includes and upstream patch adoption. |

## Boundaries and ownership

The platform hosts own native windows and presentation callbacks. Each window runtime owns its
retained elements, input and focus, layout, scene, and motion tracks. Views build elements using
`Cx`, and queued handlers receive state and a `Tx` between frames. The runtime commits changes
through layout and paint, then hands rendering to the backend. Foundation crates keep text,
layout, GPU resources, media and motion math separate from window and component orchestration.

Shared secondary windows borrow app state on the UI thread. Each `SharedRuntime` owns one
registration, with a weak back-reference so dropping a window unregisters its wake callback
without extending app-state lifetime. The wake fan-out snapshots callbacks before invoking them,
so it can release the peer-list borrow. The Android host can still replace its callback.

The browser owns tab and session data, navigation policy, and Ladybird views. The engine adapter
owns the framework surface handle. Elaris UI hosts external surface content and handles rendering
and resource diagnostics. The inspector consumes recorded data on its own update cadence.

Use `on_press_tx_any(Tx::minimize)` for window commands that need only the transaction. The
previous browser call was `on_press_tx(|_: &mut AppState, tx| tx.minimize())`. Handlers such as
tab activation still take typed state through `on_press_tx`.

## Separate follow-ups

- **Dependency features.** Keep `windows-core` in `elaris-ui-text` and `objc2-io-surface` in `elaris-ui-media`.
  DirectWrite's `#[implement]` expands to `::windows_core`, and CoreVideo's IOSurface integration
  requires the direct dependency's feature selection. Audit feature isolation with target builds
  before attempting consolidation.
- **Native surface and overlay lifetime testing.** Exercise repeated create, detach and close on
  macOS and Wayland with existing resource counters. Keep the quit-confirmation SIGBUS investigation
  in [issue #350](https://github.com/obliqueco/elaris/issues/350).
- **Phase 2 measurements.** Keep comparative baselines, full overhead measurement, physical
  high-refresh and monitor reassociation, and the remaining manual interactions in the existing
  [performance checklist](performance/inspector.md#remaining-native-release-checklist).

## Phase 4 implementation order

1. Establish deterministic interruption tests around existing `Animated` sampling and velocity
   preservation. Exercise real sidebar and Downloads paths across irregular frame intervals and
   reduced-motion changes while a track is active.
2. Clarify ownership of gesture samples, release velocity and destination tracks. Start with the
   sidebar resize handoff, which already uses the motion crate's gesture math. Keep navigation
   decisions and drag payloads in the browser.
3. Test stable identity and cancellation for matched-geometry flights when the destination is
   removed or retargeted. Cover tab-to-favourite and split-view transitions before sharing helpers.
4. Define how layout tracks, live values, presence transitions and choreography compose when they
   affect one element. Test runtime cleanup and idle wake behavior before generalizing the API.
