---
name: elaris-performance
description: Measure Elaris startup, scroll stalls, frame pacing, GPU work, idle CPU or memory per tab. Use to investigate regressions and verify performance changes on macOS or Linux.
---

# Elaris performance

Choose one symptom and a repeatable workload from the [benchmark index](../../../benchmarks/README.md). Run from the repository root with an isolated profile. Record the revision, build mode, engine, platform, display and power settings. Compare optimized builds under the same conditions.

- **Chrome stutter or idle redraws.** Follow the [UI capture guide](../../../benchmarks/ui-performance.md). Inspect redraw causes and [frame stages](../../../docs/performance/ui-pipeline.md). Inclusive timings overlap. Separate drawable waits, CPU submission, GPU execution and presentation. Keep missing counters unknown.
- **Page scroll stalls.** Check [input pacing](../../../docs/performance/pacing.md#reproduce-and-detect-regressions) before attributing a gap to rendering. Compare [engine and UI timings](../../../docs/performance/webview.md). Keep the fixture's display assumptions local to that trial.
- **Memory growth.** Use the [memory audit](../../../benchmarks/README.md#memory-audit). Separate host and child processes, compare equivalent loaded and hidden tab states, then measure after closing and settling. Shared pages can inflate summed RSS.

Alternate baseline and candidate runs. Report the metric, units, spread, invalid trials and remaining uncertainty. Confirm a smoother interaction still lets the settled window sleep.
