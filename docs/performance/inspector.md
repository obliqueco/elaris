# Native performance inspector

Open **Developer → Performance Inspector** from a browser window. The utility window is closed by default and is not registered as an inspected browser window. It uses `AppHandle::performance()` and the existing bounded frame recorder; it does not keep a second recorder.

## Controls and sections

- **Start / Stop recording** follows the recorder's actual state. **Pause / Resume capture** retains history while stopping new frame samples. **Pause / Resume display** only stops inspector refreshes. **Clear** resets the recorder history. **Export…** writes a privacy-filtered local JSON capture without closing the browser.
- Select a browser window from the picker. Closed windows disappear from the source registry; a frame selection that has been evicted is cleared safely.
- **Overview** shows available display timing, CPU and wall timings, GPU command-buffer and render-pass timings, frame scheduling and presentation data, active animation tracks, redraw rate, and sample distributions.
- **Frames** plots CPU, GPU command-buffer, and GPU render-pass samples against each frame's own display interval, preserves missing samples as gaps, and selects individual frames.
- **Invalidation** and **Animations** show cause counts and track lifecycle/source diagnostics from the framework recorder.
- **Resources** shows shared-device wgpu live counters and estimated texture/buffer bytes, plus per-window Elaris layer-target pool counts, reuse, churn, and estimated bytes. Missing backend data is labelled unavailable, disabled, or waiting rather than shown as zero.

GPU timestamp queries are asynchronous and bounded. `TIMESTAMP_QUERY` provides the render-pass span across Elaris' isolated layers and final frame pass, including imported surfaces drawn there. When `TIMESTAMP_QUERY_INSIDE_ENCODERS` is also available, a separate GPU command-buffer span runs from frame command-encoder creation to submission. It excludes queue work submitted before that encoder. Neither measurement separates browser chrome from external-surface compositing, and neither is drawable acquisition, CPU submission, or presentation time. Unsupported or incomplete results stay unavailable.

Shared-device resource counters include live wgpu textures, buffers, and pipelines visible through backend counters. Vulkan also exposes estimated texture/buffer bytes and backend allocation counts; Direct3D 12 exposes estimated bytes; Metal exposes neither. Unsupported values remain unavailable. Sampled allocation and release values are net live-count changes between recorded frames, so short-lived churn is not counted. Layer-target allocation, release, and reuse counters count pooled target objects and are cumulative for the renderer lifetime. Layer-target peak counts and bytes cover the current recording generation, including peaks whose frame has since been evicted. Auxiliary blur and shader scratch bytes are included in the target-byte estimate, but those auxiliary allocations are not counted as target objects. Byte values are estimates, not physical GPU residency. Imported Ladybird surfaces and other external backing allocations are outside Elaris's ownership; wgpu wrapper resources may still appear in shared-device counters. Glyph atlas and image-cache resources are not separately classified.

## Refresh and observer cost

The inspector refreshes at a modest timer interval only while visible and display updates are enabled. It snapshots only the selected browser window and skips copying frame history when that recorder's revision has not changed. Its own window is excluded from the source registry. Hiding or closing the inspector stops refresh work; pausing display updates does not pause capture. Browser rendering continues at the window's platform presentation cadence.

Graph budgets follow each frame's reported refresh interval; unknown refresh values remain unknown. Intentional idle gaps are not classified as missed frames. Presentation classifications require matching target and feedback timestamps. Read [the frame lifecycle and timing semantics](ui-pipeline.md) before comparing overlapping CPU stages or presentation measurements.

Capture export is local and contains only allow-listed scalar diagnostics. It excludes URLs, page contents, browsing history, typed input, cookies and credentials. Schema version 4 extends versions 1–3; [the Python converter](../../tools/perf/frame_capture.py) accepts the versioned JSON and legacy JSONL formats.

## Validation status

The [Overview](screenshots/inspector-macos-release-browser-gpu.png), [Frames](screenshots/inspector-macos-release-browser-frames.png), and [Resources](screenshots/inspector-macos-release-browser-resources.png) are real native screenshots from an earlier release-browser run. Its [600-frame capture](captures/phase-2d-macos-release-browser-gpu.json) predates backend capability metadata and is exploratory only.

A later native release run used the already-built Ladybird bridge and resources from the main checkout; Ladybird was not rebuilt. The inspector opened from Developer, recorded the browser, and exported a local capture while the browser remained open. The [schema-4 capture](captures/phase-2d-macos-release-browser-gpu-2026-12-03.json) records revision `6daf1edc2ff06c3b099d6736a94569e7758a7e55`, macOS, Metal, and 600 retained frames. Its CPU frame duration was 0.669 ms median, 1.486 ms p95, and 1.730 ms p99. GPU render-pass duration was 2.317 ms median, 5.187 ms p95, and 7.001 ms p99. Metal exposed no command-buffer execution timestamps in this run, so that series is unavailable (zero samples), not zero milliseconds. Resource snapshots reported 18 live buffers, 7 textures, and 4 render pipelines, with peaks of 30, 13, and 4 respectively; estimated bytes and backend allocation counts were explicitly unsupported. The graph reported 120 Hz frame budgets in part of the capture and 60 Hz later. Its presentation-interval mean is dominated by long idle gaps; the median was 16.667 ms. This is diagnostic evidence from an inspector-open, settling run, not a controlled benchmark baseline or proof of visible missed frames.

Exporting while the browser remained open is verified. Tab dragging, sidebar resizing, favourite and split-view transitions, both appearances in the full release browser, physical high-refresh displays, multi-monitor reassociation, and shutdown equivalence with diagnostics enabled and disabled remain unverified. The SIGBUS investigation is tracked in [issue #350](https://github.com/elarisbrowser/elaris/issues/350); this orderly export does not rule out the reported shutdown crash. The [release UI-only screenshot](screenshots/inspector-ui-only-release.png) and earlier [light](screenshots/inspector-light.png) and [dark](screenshots/inspector-dark.png) screenshots remain separate UI-only design evidence.

### Remaining native release checklist

- Launch a release browser against the local fixture with an isolated Elaris and Ladybird profile, using the existing Ladybird artifacts.
- Open the inspector from **Developer**, exercise recording and capture pause/resume, independent display pause/resume, clear, window selection, and frame selection.
- Visit all five sections, resize the utility window, and check both appearances. With Metal, confirm timing and live counts are present while unsupported estimated bytes and memory-allocation counts are shown as unavailable.
- While recording and while the inspector is visible, exercise tab dragging, sidebar resizing, favourite transitions, split-view resizing, and panel transitions. Confirm the browser stays responsive and the inspector is absent from browser-window statistics.
- If displays with different refresh rates are available, run a timed animation while moving browser windows between them, then confirm settled windows return to idle. Record the physical display configuration with the capture.
- Compare shutdown with diagnostics enabled and disabled as part of [issue #350](https://github.com/elarisbrowser/elaris/issues/350); do not treat a single orderly exit as ruling out the reported SIGBUS.
