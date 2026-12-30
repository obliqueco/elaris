# Phase two — where scrolling pauses

12 December 2026. Native layered composition throughout. Same M5 MacBook Air, 60 Hz panel and pinned Ladybird build as the [first investigation](windowed-scroll.md). Optimized executables were built from a232ac474 and the swipe change in daab19397 before unrelated command refactoring landed in the workspace.

**The old 106-gap count is heavily confounded by the input generator.** Some new traces show delayed delivery from Ladybird. Others show timely engine notifications with irregular captured motion. One clean-input trial shows an Elaris drawable wait spanning a hold. The evidence supports several causes and no blanket change to presentation scheduling.

## Reproduce and detect regressions

Use the release build and permissions in [the original instructions](windowed-scroll.md). Recompile the helper and keep the target frontmost on a 60 Hz main display. These trials post wheel input to the window. Avoid interacting during the run.

```sh
swiftc -parse-as-library -O benchmarks/native/window-motion.swift -o /tmp/window-motion
out=$(mktemp -d)
python3 -B benchmarks/scripts/window-scroll.py target/release/elaris "$out/paced" \
  --input paced --check-pacing
python3 -B -m unittest discover -s benchmarks/scripts -p test_pacing.py
```

The new mode requests 120 two-pixel deltas per second on absolute monotonic deadlines. A delayed injection does not shift every later deadline. Check the measured stream because the OS can still batch events. The original burst mode remains available for comparison. The separate slow wheel mode remains the appropriate input-latency test.

The check returns nonzero for an input gap over 25 ms, insufficient motion coverage, more than 2% of intervals over 25 ms or any interval over 50 ms. The last two budgets are provisional local warning thresholds, adjustable with --max-long-percent and --max-gap-ms. A source failure invalidates a trial. Retain failed trials and repeat with no competing workload before classifying a browser regression. Use repeated alternating builds, with unchanged display, power settings, fixture and capture tooling.

pacing.json records the distribution of input and motion intervals in milliseconds, plus each long interval with nearby event times and Rune records. Times for motion and injections are host seconds. Rune t and stage durations are nanoseconds. The two-refresh lead-in captures work preceding a visible hold. Counts measure changes in a window stripe, so unchanged content, capture loss and a missed presentation can look alike.

Four separate nine-second validation attempts had maximum injection gaps of 37.01, 32.93, 18.40 and 28.70 ms. The third passed with one long interval among 538. The check rejected the other three for poor stimulus timing, including a run with **zero** long motion intervals. An experimental mach_wait_until loop also failed the input check twice in three runs (maximum input gaps 10.78, 28.66 and 28.82 ms). I retained the asynchronous deadline implementation. The main limitation of this guard on a busy desktop is its high invalid-trial rate. Do not treat a rejected input stream as evidence of a browser slowdown.

## What the previous benchmark measured

The two changed runs in phase one sent 540 inputs apiece. Their 539 spacings occupied 9.881 and 9.708 seconds, equivalent to 593 and 582.5 refresh periods. Even ideal one-change-per-input delivery leaves roughly 97 refresh periods without fresh input across those runs. That arithmetic cannot identify 97 specific stalls. The 15 ms relative sleep also paid the time of the foreground checks, event creation, posting and timer overshoot on every iteration.

I repeated the old stimulus with timestamp logging. The 600 injections all reached the UI handler, engine send and wheel reply. Median input spacing was 18.13 ms. The 66 long capture intervals coincided with 66 long gaps in wheel acknowledgments and remote frame notifications. In 65 cases both ends of a notification gap fell within 20 ms of the corresponding capture endpoints. Forwarding from handler to engine took 0.12 ms median and 0.25 ms p99. The slower stimulus explains why counting long intervals in that workload alone exaggerates rendering problems.

## Per-frame attribution

A temporary release build took CLOCK_UPTIME_RAW timestamps at Browser::wheel_page, ViewCommand::Mouse dispatch, Event::WheelResult, Event::ReadyToPaint and thumbnail request and completion. The timestamps share the host clock with Rune and ScreenCaptureKit. Per-event logging was removed after the experiment. It can affect scheduling, so these runs are diagnostic. I also recorded nine seconds of Instruments Metal System Trace during a 19-second paced run, attached to the browser, and aligned the trace start to host time using a wall-clock and CACurrentMediaTime pair. Trace alignment is approximate. The display tables represent the whole display.

Ladybird's Services/Compositor/Rust/src/core/presenting.rs leases the window-server store, asks the remote layer to show it, releases eligible content, then posts DidPresentFrameInRemoteLayer. Receipt in Elaris is evidence of progress up to that notification. It provides no timestamp for physical scanout. The bridge passes a serial, while the second argument of the native callback is pixel ratio. The trace therefore cannot pair a particular engine serial with a particular display swap.

The table covers every motion gap over 25 ms inside the recorded steady display interval. Host timestamps are seconds. Other values are milliseconds. Input, IPC, reply and notification columns give the longest spacing between successive events in a window from 25 ms before each hold through 6 ms after. IPC denotes sending from the engine thread. Host work is the largest Rune total starting from 24 ms before the hold through its end.

| Hold start | Motion | Injected | IPC | Reply | Notification | Host work |
|---:|---:|---:|---:|---:|---:|---:|
| 225754.9248 | 33.34 | 10.12 | 16.77 | 33.19 | 33.33 | 0.87 |
| 225755.0413 | 33.37 | 10.32 | 17.65 | 33.94 | 33.94 | 1.05 |
| 225755.0747 | 34.01 | 9.44 | 17.48 | 32.67 | 33.08 | 1.53 |
| 225755.3761 | 33.26 | 10.06 | 26.24 | 33.51 | 33.10 | 1.52 |
| 225755.4408 | 33.71 | 10.11 | 17.90 | 33.11 | 33.15 | 0.80 |
| 225755.4910 | 33.64 | 8.89 | 17.58 | 32.95 | 32.76 | 0.69 |
| 225755.5412 | 33.17 | 8.82 | 17.48 | 33.92 | 34.23 | 0.68 |

- All seven show a missing refresh worth of progress in the reply and notification stream. Six show regular engine sends. At 225755.3761 the UI handler spacing also rose to 26.25 ms. The input source continued, implicating dispatch or coalescing before forwarding in that case. Receipt times alone cannot separate Ladybird scheduling from IPC queueing or delayed pumping.
- Instruments recorded 569 vsync rows and 568 display swaps with no adjacent gap above 25 ms. No client drawable-wait rows were recorded in this trace. Grouping GPU intervals by submitting process and command buffer gave maximum nearby Elaris spans of 5.73 ms and WindowServer spans of 7.16 ms. These spans can overlap. No evidence here warrants changing IOSurface ownership, synchronization or buffer counts. Nothing measured outstanding store leases directly.
- A periodic thumbnail request at 225755.11384 returned at 225755.11976, after the first three holds and before the other four. Further requests at 225745.09928 and 225765.11526 did not line up with that cluster. The one-second and ten-second capture policy remains unchanged. No repeated periodic cause was established.
- In a separate run the injector stopped for 97.74 ms starting at 225717.1080. UI dispatch paused for 90.50 ms, notifications for 87.39 ms and captured motion for 84.67 ms. There was also a 58.76 ms UI-to-engine delay. This is a shared scheduling disturbance. The trace cannot determine which runnable process was responsible.
- In another diagnostic run 1,200 posted events became 601 UI calls, 601 engine sends and 601 replies. The median send delay was 0.12 ms and p99 was 0.21 ms. Forty-eight of 52 long motion intervals contained two presentation notifications. A window capture can lag, merge or miss changes even when the engine reports frames regularly. No conclusion about lost scroll distance follows from coalesced event counts.
- A separate nine-second run with the new guard had a single 33.71 ms hold at 226002.33879. The Rune frame starting 10.87 ms earlier spent 24.89 ms acquiring a drawable out of 25.52 ms total, with 0.32 ms thread CPU. The following frame handled four input events. This is a concrete main-thread wait coinciding with a motion gap. Other runs had holds with sub-millisecond host work. Removing all wheel redraws could strand first-gesture handlers, queued transactions or history arrows. The next experiment should separate input dispatch from drawable acquisition while preserving those semantics.

## Retained browser change

After a gesture had locked to scrolling, Swipes::wheel still appended each delta to the queue of unanswered history-swipe candidates. Replies advanced the sequence counter but stopped removing samples once locked. With five outstanding replies and 1,024 further reply/delta pairs the old implementation retained 1,028 samples. The regression test failed with that value and now reports zero. The new implementation discards the candidate as soon as scrolling wins or an undecided gesture ends. Sent and finished counters remain independent so delayed replies cannot claim a later gesture. The swipe direction preference is read lazily only for relevant horizontal movement. Tests cover vertical drift, momentum forwarding, late replies, reversed natural scrolling and momentum suppression after navigation.

This removes growth during long gestures and avoids repeated platform preference lookups. The injected wheel stream does not reproduce physical touch phases. No physical trackpad or kinetic scrolling speedup is claimed.

## Matched workload and energy proxies

The manual fixture uses the alternating rows of benchmarks/pages/scroll.html with the automatic loop removed. Each run posted 1,200 deltas over ten seconds. Native browser window sizes were left at defaults. The Elaris run order was changed, baseline, baseline, changed. Standalone used the same local Ladybird executable and manual file. Different viewport sizes, background load and capture overhead limit comparisons. CPU seconds below are deltas of ps process time over nine seconds inside the active window, including surviving descendants and excluding WindowServer and capture. These are observations, including trials that the new input guard would reject.

| Release run | Input max ms | Motion p95 / p99 / max ms | Over 25 ms | Parent / tree CPU seconds |
|---|---:|---:|---:|---:|
| Baseline A | 31.53 | 17.58 / 18.62 / 32.70 | 1 | 0.66 / 0.97 |
| Baseline B | 30.71 | 19.41 / 19.78 / 33.16 | 1 | 0.92 / 1.28 |
| Changed A | 24.19 | 17.55 / 18.81 / 19.42 | 0 | 0.51 / 0.75 |
| Changed B | 20.66 | 17.08 / 17.48 / 18.26 | 0 | 0.89 / 1.31 |
| Standalone A | 25.98 | 18.29 / 33.07 / 34.73 | 6 | — |
| Standalone B | 34.84 | 17.73 / 18.79 / 33.85 | 5 | 0.21 / 0.59 |

One standalone attempt lost foreground focus and produced no usable input. The small counts and unequal input tails preclude a causal improvement claim. Standalone also exhibited holds, so Elaris chrome is not necessary for them to occur. The comparison cannot isolate an upstream defect from OS or capture scheduling.

In one settled idle sample per executable, tree CPU seconds were 0.00 baseline, 0.07 changed and 0.02 standalone, at hundredth-second reporting resolution per process. The parked page does little work. Active input still caused around 600 Rune frames per ten seconds with just two or three view builds. This remains a target for reducing energy use. Metal traces show real host GPU submissions during scrolling. powermetrics required elevated privileges, so these samples give no wattage, battery-life or energy-saving estimate. They do not measure a long idle session or timer wakeups over minutes.

## Limits

No change to native composition, IPC ordering, Ladybird code or resource lifetimes. No Linux, high-refresh, variable-refresh or physical momentum validation. For a conclusive attribution beyond notification receipt, the next measurement needs an engine frame identifier visible in the captured content plus matching presentation feedback. A capture timestamp alone cannot distinguish repeated source pixels from missed capture delivery.
