# Phase three — input during Metal drawable waits

13 December 2026 · macOS arm64 · native page layers · source snapshot `334b5f796` · Ladybird `9cda49ded`

**Keep the existing scheduler.** Earlier wheel handling saved fractions of a millisecond after dispatch. It did not keep the loop responsive during a blocking acquisition. In four controlled runs all 68 long dispatch gaps contained the start of a delayed frame. The ordinary three-drawable runs did not reproduce the original wait.

## What can stall

The [phase-two observation](pacing.md) was a 33.71 ms interval between captured changes overlapping 24.89 ms in Rune's **acquire stage**. That stage includes multiple operations. The old trace cannot resolve which one waited or establish that the wait caused the whole gap.

1. AppKit delivers scroll events to winit's macOS view (`vendor/winit/src/platform_impl/macos/view.rs`). In `app_state.rs`, `maybe_queue_event` dispatches immediately unless the handler is in use. Reentrant events wait for the run loop. Its `cleared` callback services user events and pending redraws before AboutToWait. A long redraw prevents the next event from entering Rune even if the OS already has it.
2. Under `crates/elaris-ui/src`, `window/host/events/window/pointer.rs::on_wheel` routes the delta, runs eligible held wheels, requests redraw and resets the hold. In `runtime/input/gesture.rs`, an unclaimed handler chain waits in frame order. Only an already owned, all-held wheel queue drains immediately. Transactions still need the next step. A pending key, modal dismissal or different gesture must retain its place.
3. Elaris `src/ui/viewport/page.rs` requests live-only updates when no history arrow is visible. `Browser::wheel_page` checks targeting and swipe state, then sends a mouse command and wakes the existing engine thread. `src/engine/runtime.rs` calls the bridge, translates WheelResult for browser swipe arbitration and batches ReadyToPaint per view. Ladybird's compositor can update the remote layer independently once input reaches it. A reply, remote notification, chrome present and capture sample are four distinct observations.
4. Rune's `window/host/draw/frame.rs` gates work on visibility, backoff and display-link opportunities. A skipped opportunity yields to the loop. In `frame/host_step.rs::run`, ordinary drawing moves the window, checks blending and acquires **before** advancing the runtime. This keeps live values fresh. The runtime drains actions, commits changes and builds as needed. Native material or blend changes can require a replacement drawable. Miss handling distinguishes whether state already advanced. A quiet timer can instead step once and compare against `window/surface/presented.rs`, subject to restrictions on native content, motion, pending work and captures.
5. `window/surface/pacing.rs` filters lost, unconfigured, zero-size and occluded surfaces and can reconfigure on failure. In `crates/elaris-ui-gpu/src/metal/surface.rs` the native backend checks visibility and calls `Shared::pace` before `nextDrawable`. In `submit.rs`, the two-frame GPU limit tests the oldest submitted value and can wait up to 1,000 ms on an unsignalled shared event. GPU completion does not imply that Core Animation has released a displayed texture.
6. Steady macOS latency 2 selects three drawables, already the maximum. Startup can temporarily use two. The installed macOS SDK's QuartzCore/CAMetalLayer.h specifies two or three slots, a blocking call and an optional **one-second** timeout. Rune disables that timeout on macOS. Visibility checks cannot reserve a slot. Turning the timeout on would still allow a very long UI stall.
7. `window/host/render.rs` prepares resources, encodes, submits and presents chrome with native materials and embedded draws. CPU work, driver calls and layer transactions all occupy the event thread. Nontransactional Metal presentation schedules the drawable on the command buffer. Transactional presentation waits for scheduling and calls present directly. Some first-frame/reveal paths explicitly wait for GPU completion. A returned present does not timestamp scanout.

## Experiments

I built one optimized diagnostic binary from an archive of the source revision above, using the existing Ladybird libraries and the [phase-two protocol](pacing.md). All variants used the same executable, display, default window size, local manual fixture and disposable profiles. Temporary instrumentation timestamped entry to Rune wheel routing and the call to the selected wheel closure on the host clock. It also logged wall spans over 0.1 ms separately around GPU pacing and drawable retrieval. Logging itself can perturb scheduling.

- **A** used stock scheduling.
- **B** allowed a wheel since the last frame gate to request the quiet-timer path, retaining its eligibility and pixel checks. This single-window diagnostic did not relax any native material or embedded-view restrictions.
- **C** allowed an all-wheel action queue to drain immediately via the held-wheel path even before ownership was established. It retained the transaction and redraw. This deliberately changes when a first handler runs, potentially before the next tree update.
- **Two** forced the Metal layer to two drawables with A scheduling while leaving the GPU limit alone.
- **Stall** inserted a 25 ms sleep before every thirtieth drawable request, starting with the first. This models a busy event thread from the perspective of incoming events. It neither reproduces actual pool exhaustion nor measures Metal performance.

Use `--input paced --check-pacing` for 1,080 scheduled deltas over nine seconds and `--input wheel` for 45 isolated responses. Source gaps above 25 ms invalidate paced comparisons. Intentional stress can fail the output budget even with valid input. Intervals measure changed capture samples and can reflect capture loss. Isolated latency runs require exactly one change per injection interval. Frame statistics include the phase-two 10 ms lead and 150 ms tail. Percentiles use nearest rank. CPU totals sum logged main-thread frame CPU only. Parent CPU is the median of ten ps samples spanning the probe launch and input. Neither includes the whole process tree.

### Input control and reproduction

The first A/B/C paced attempts all failed the source guard (28.85, 48.72 and 48.53 ms maximum). Each had a long gap at index 0 or 1. Waiting 350 ms after capture started still gave 38.78 and 82.23 ms in C and B. That delay alone did not isolate the first post. I added an opt-in `paced-warm` mode. It posts one guarded two-pixel wheel event, waits 350 ms, resets the deadline origin and then runs the complete phase-two stream. The prelude can change gesture ownership. Compare only like modes and keep the cold isolated test. No samples from the timed sequence are trimmed. The original paced mode is unchanged.

After [building the native release](windowed-scroll.md), run on the unobstructed 60 Hz main display with capture and event permissions. The probe posts real input and checks the foreground target for every event.

```sh
out=$(mktemp -d)
swiftc -parse-as-library -O benchmarks/native/window-motion.swift -o "$out/probe"
python3 -B benchmarks/scripts/window-scroll.py target/release/elaris "$out/wheel" \
  --probe "$out/probe" --input wheel
python3 -B benchmarks/scripts/window-scroll.py target/release/elaris "$out/paced" \
  --probe "$out/probe" --input paced-warm --check-pacing
python3 -B -m unittest discover -s benchmarks/scripts -p test_pacing.py
```

The commands reproduce stock observations. The experimental switches and per-event logs were temporary. For the diagnostic comparison, pair host dispatch and handler timestamps in order only when counts agree and each dispatch precedes its corresponding handler. Never pair individual high-rate injections with dispatches. AppKit can coalesce them. The warm-up is outside the active window. The first two isolated pairs and early paced attempts overlapped a Rust test build, so use later repetitions to check them.

### Paced trials

Twelve of sixteen warmed diagnostic runs passed the input guard. All rows below passed the input guard, including output failures. Times are ms. In run names, p denotes paced-warm, t denotes two slots, s denotes synthetic stalls and the number distinguishes repetitions. Dispatch gap is the maximum spacing between Rune wheel callbacks. Handler delay starts at dispatch. Motion is p95 / p99 / max. Long counts intervals over 25 ms. Acquisition and frame elapsed use p99 / max. CPU columns show summed frame ms and median parent percentage.

| Run | Source max | Dispatches | Dispatch gap | Handler p99 / max | Motion | Long | Acquire | Frame | CPU ms | Parent % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Ap2 | 17.62 | 541 | 24.63 | 0.18 / 0.52 | 32.62 / 33.83 / 35.68 | 55 | 0.22 / 0.29 | 1.52 / 2.61 | 432 | 18.6 |
| Asp1 | 19.17 | 537 | 36.78 | 0.13 / 0.48 | 32.40 / 34.31 / 63.68 | 36 | 26.17 / 26.25 | 27.03 / 27.67 | 345 | 13.65 |
| Csp1 | 15.76 | 537 | 36.37 | 0.13 / 0.15 | 19.25 / 51.17 / 52.56 | 23 | 26.18 / 26.27 | 27.10 / 27.24 | 339 | 13.4 |
| Asp2 | 15.49 | 541 | 36.93 | 0.14 / 0.42 | 18.95 / 50.74 / 53.36 | 22 | 26.18 / 26.22 | 27.23 / 27.45 | 284 | 13.7 |
| Cp3 | 17.77 | 541 | 22.41 | 0.14 / 0.22 | 18.23 / 19.09 / 33.91 | 1 | 0.13 / 0.25 | 1.61 / 2.12 | 305 | 14.3 |
| Bp3 | 17.68 | 541 | 22.37 | 0.17 / 0.36 | 18.70 / 19.47 / 20.06 | 0 | 0.13 / 0.21 | 1.52 / 1.74 | 230 | 13.7 |
| Ap3 | 17.42 | 541 | 21.93 | 0.17 / 0.35 | 18.86 / 19.64 / 32.55 | 3 | 0.13 / 0.20 | 1.37 / 1.73 | 234 | 14.15 |
| Ap4 | 16.23 | 541 | 22.44 | 0.15 / 0.36 | 33.49 / 34.84 / 35.43 | 48 | 0.12 / 0.28 | 1.15 / 1.85 | 218 | 13.25 |
| Bp4 | 18.46 | 542 | 21.57 | 0.16 / 0.39 | 33.72 / 34.45 / 34.97 | 90 | 0.11 / 0.13 | 1.28 / 1.88 | 247 | 13.25 |
| Cp4 | 16.08 | 541 | 27.49 | 0.14 / 0.16 | 18.21 / 19.39 / 35.17 | 1 | 0.11 / 0.18 | 1.42 / 6.92 | 261 | 13.35 |
| Atp4 | 16.0 | 541 | 21.27 | 0.15 / 0.43 | 18.39 / 19.07 / 33.87 | 1 | 8.66 / 9.73 | 9.51 / 10.67 | 239 | 13.0 |
| Csp3 | 16.4 | 541 | 36.8 | 0.16 / 2.19 | 34.92 / 51.04 / 65.15 | 98 | 26.19 / 26.21 | 27.24 / 27.37 | 266 | 12.65 |

In sequence 3 and 4, A/B/C had no GPU pacing call over 0.1 ms between the first and last timed dispatches. The longest measured drawable retrieval there was 0.17 ms. Across those six active frame windows, acquisition wall minus thread CPU peaked at 0.014 ms, submit at 0.084 ms wall and present at 0.796 ms wall. The earlier 24.89 ms wait did not recur under those conditions. Ap3 and Ap4 had 3 and 48 long motion intervals despite almost identical frame tails. Bp4 had 90 and no dispatch gap above 22 ms. Delivery downstream or capture timing needs independent evidence.

A separate uninstrumented release check with the final paced-warm helper had a 11.54 ms maximum injection gap. It failed the motion budget with 36 long intervals out of 503, p99 33.49 ms and max 34.10 ms. Across 542 logged frames (three view builds), p99 / max acquisition was 0.089 / 0.139 ms, submit 0.029 / 0.041 ms and present 0.394 / 0.628 ms. Parent CPU was 11.75%. This independently shows how little a motion gap alone says about drawable availability.

**B never took the quiet path.** All 1,085 marked gates across Bp3 and Bp4 had native materials active. Skipping on instance equality alone would discard the framework's protection for changes outside the instance stream. B's variation is a useful control for interpreting C's low long-interval counts. On a continuing gesture most deltas already reach their handler before the gate in A. The first handler is a small part of a nine-second run.

**Two drawables increased blocking.** Atp4 spent up to 9.58 ms off CPU during acquisition and up to 9.63 ms retrieving a drawable. Three of four launches also recorded a roughly 1,002 ms retrieval before measured scrolling. The probe surrounds the autorelease pool and call, so it cannot infer the internal reason or prove a timeout. The other three input streams failed (37.07, 43.23 and 138.60 ms maximum gaps). In rejected Atp1 the 75.84 ms maximum acquisition included separate pacing and retrieval spans as large as 21.23 and 54.40 ms, respectively. These are diagnostics, excluded from the comparison. No case for shrinking the pool or adding another in-flight frame emerged.

**Controlled stalls expose the limit of earlier dispatch.** Asp1, Csp1, Asp2 and Csp3 each recorded 17 acquisitions longer than 16 ms and 17 dispatch gaps over 25 ms. Every such gap contained the start of a frame with one of these acquisitions. Acquisition off-CPU maxima were 26.01–26.04 ms. The delay was deliberately inside the acquisition timer. Csp2 failed the source check at 40.67 ms. The OS can batch new events while Rune is inside a blocking call. Speeding up the subsequent handler cannot recover that waiting time.

### Isolated input

Each row includes 45 one-to-one injection and motion pairs. The first two latency columns show p95 / p99 / max, the window column shows median / p95 / p99 / max. At this sample count p99 equals max. All latencies are ms. The first column of delays includes event posting, OS scheduling and any wait to enter the host. The next ends just before invoking the page closure.

| Run | Post to dispatch | Dispatch to handler | Post to changed window | CPU ms | Parent % |
|---|---:|---:|---:|---:|---:|
| Cw1 | 1.72 / 26.44 / 26.44 | 0.12 / 0.37 / 0.37 | 15.62 / 32.24 / 60.01 / 60.01 | 79 | 2.35 |
| Aw1 | 1.44 / 25.98 / 25.98 | 0.55 / 0.74 / 0.74 | 15.69 / 27.55 / 66.16 / 66.16 | 65 | 1.65 |
| Aw2 | 1.95 / 67.49 / 67.49 | 0.70 / 0.93 / 0.93 | 15.55 / 35.35 / 110.21 / 110.21 | 81 | 2.7 |
| Cw2 | 6.05 / 53.90 / 53.90 | 0.20 / 0.72 / 0.72 | 16.17 / 43.20 / 93.83 / 93.83 | 82 | 2.55 |
| Aw3 | 0.96 / 21.52 / 21.52 | 0.71 / 0.88 / 0.88 | 15.11 / 32.31 / 50.79 / 50.79 | 98 | 2.9 |
| Cw3 | 1.06 / 21.10 / 21.10 | 0.26 / 0.34 / 0.34 | 16.73 / 32.67 / 34.12 / 34.12 | 105 | 2.35 |
| Cw4 | 2.03 / 22.89 / 22.89 | 0.22 / 0.42 / 0.42 | 19.47 / 35.23 / 47.96 / 47.96 | 105 | 3.4 |
| Aw4 | 2.19 / 26.62 / 26.62 | 0.68 / 0.71 / 0.71 | 17.95 / 27.86 / 58.43 / 58.43 | 106 | 2.35 |

C shortened local dispatch-to-handler p95 in each isolated pair. In the last two pairs it was 0.22–0.26 ms. Window p95 remained 32.67–35.23 ms, compared with 27.86–32.31 ms in A. Maxima were lower in C, but first-post delays dominated several tails and 45 samples cannot resolve a rare-event improvement. The paced stress test still blocked dispatch. C also contradicts the current first-delta ordering contract. Restricting the fast path to held gestures already preserves that contract. I discarded the prototype.

## Decision and regression checks

Keep the native layered default and the existing Rune scheduling. No runtime flags, extra buffers, threads, queues, synchronization or browser-specific redraw suppression remain. Neither local latency nor CPU measurements justify changing input semantics. This leaves a real limitation: the main thread still cannot receive new events while waiting in Metal.

The appropriate owner is the in-repo Rune-derived Elaris UI host and Metal backend. Elaris can request a redraw but cannot know whether another window, transaction, overlay or capture depends on it. A general solution should be validated there before proposing it to Rune. This investigation examined the checked-in implementation only.

- Moving the full runtime step earlier can help work already queued but ages live animation, layout and input during the wait. Retrying must preserve exactly-once actions and discard invalidated size or surface state. A later same-thread present can simply move the stall to the next event.
- Polling the GPU event could defer a known backlogged frame until the next display opportunity. It cannot guarantee a free drawable and the normal runs showed no recurring GPU pacing wait to justify a missed refresh. A display tick is also no guarantee. Busy polling, speculative acquisition and another render queue would add cost without demonstrated benefit.
- If natural stalls recur, record GPU event values, drawable identity and presentation feedback alongside event timestamps. Test whether known GPU backlog predicts waits before using the existing display link to retry. Measure motion with engine serials visible in content. Preserve synchronous resize, visibility, first reveal, captures and native transactions.

The benchmark now reports per-stage wall and estimated off-CPU tails for acquire, submit and present. It subtracts paired thread CPU samples before taking percentiles, clamps clock skew and omits missing CPU samples. Descheduling also contributes. Six Python tests cover these calculations, missing input, coverage, repeated holds and nearby frame attribution. Eleven selected framework tests passed on the unchanged implementation, including first versus held wheel ordering, queued keys, gesture routing, missed drawables and quiet frames stepping once. The application suite, formatting, locked check and warnings-as-errors Clippy passed. The reduced-feature framework test build emitted an unrelated unused import warning for KIND_IMAGE.

No Linux, physical trackpad, high-refresh or variable-refresh validation. The capture stripe cannot detect every visual artefact or identify scanout. There was no memory, energy, race or full visual-equivalence study of the rejected prototypes. No production change depends on them.
