# Renderer performance: Phase 7A baseline

## Scope and environment

This checkout is `main` at `4eeb08bee` (macOS arm64, Apple M5 MacBook Air,
macOS 27.2.1; built-in Retina display 2880 × 1864; refresh rate unavailable).
Ladybird is pinned and was not rebuilt. No benchmark window was opened, so this
report contains no new runtime measurements or claimed bottleneck.

## Frame path

Input and host wakes are routed through the window event loop and display-paced
redraw scheduler. A frame acquires a drawable, advances runtime motion, then
commits queued events and state through view reconciliation, layout, text and
paint. The host prepares resources, builds scene commands, encodes/submits GPU
work, composes imported/native surfaces, and presents. Platform presentation
feedback is recorded where available. The detailed stage boundaries and their
overlap are documented in [UI pipeline diagnostics](../performance/ui-pipeline.md).

The existing `frame-profile` capture separates request delay, drawable
acquisition, UI-thread CPU stages, queue submission, asynchronous GPU render
pass/execution timestamps, and presentation targets/feedback. It also records
invalidation causes and shared-device resource counters where supported.
These measurements distinguish likely CPU, GPU, acquisition, and scheduling
costs; they must be interpreted separately. In particular, queue submission is
not GPU execution, a CPU budget overrun is not a missed presentation, and Metal
does not expose the resource byte estimates available on some other backends.

## Findings and changes

Source inspection confirms the diagnostics already cover the stages needed to
locate avoidable work. Existing runtime checks skip unchanged declarations,
and the renderer retains reusable resources. Existing frame captures also show
that idle scheduling, animation activity, and independently changing native
surfaces have separate request attribution. None of this establishes a current
CPU or GPU bottleneck for representative release workloads.

No renderer optimization was made: without matched captures, changing hot-path
code would be speculative. Accordingly, there are no before/after values for
CPU p50/p95/p99, GPU time, presentation intervals, deadlines, draw/pass counts,
allocation churn, memory, or idle CPU. No regression test could be tied to an
optimization in this pass.

## Phase 9 compositor notes

Ladybird surfaces are currently imported into Elaris rendering through the
existing native-surface path while the layered native compositor remains in
place. The frame recorder can correlate external-surface revisions with UI
frames, but does not attribute all imported-surface costs separately from
browser chrome in the GPU pass. Capture data is needed to establish whether
texture sharing/copying, ownership synchronization, producer availability, or
presentation timing explains the prior unified-composition stutter. No
compositor change is justified by the evidence collected here.

## Next steps

On an isolated macOS desktop with an existing Ladybird build, run matched
release captures using the repository runner:

```sh
python3 benchmarks/scripts/native_bench.py ordinary mixed glass-independent --count 10 --runs 5 --refresh-hz <display-hz>
```

Record the actual display mode and diagnostics configuration. Compare the
runner's idle and active distributions and process samples, then use the
Performance Inspector and Instruments to investigate any outliers. Repeat
ordinary workloads on Linux to separate shared renderer costs from AppKit and
WindowServer. Phase 7B should target only a hotspot reproduced in these traces;
capture independent Ladybird surface updates alongside UI-only controls before
planning Phase 9 composition work.
