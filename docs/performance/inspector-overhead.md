# Inspector overhead and native-run evidence

This is a limited idle-process comparison on macOS (Apple Silicon), using the release binary and isolated temporary profiles. Both browser windows were blank, the recorder was disabled, and no page workload was running. The baseline had no inspector window; the second process had the inspector visible and refreshing every 500 ms.

| State | 1 s `top` CPU samples (5 samples) | `top` memory | `ps` RSS |
| --- | ---: | ---: | ---: |
| Browser, inspector closed | 0.0% each sample | 37 MiB | 104,096 KiB |
| Browser, inspector visible, capture stopped | 0.0–0.1% | 64 MiB | 111,520 KiB |

The visible inspector process used about 7.3 MiB more RSS in this run. macOS `top`'s memory column showed a larger 27 MiB difference, reflecting its different process-memory accounting. CPU stayed at or below 0.1% in both idle samples. These numbers are directional only: the machine had other active processes, the profiles were separate, the inspector snapshot was empty, and the measurements cover five idle seconds. They are not release-browser overhead measurements with active recording.

## UI-only release run

The release UI-only app opened the Performance Inspector from the Developer menu. I started and paused capture, opened the Frames section, and selected a frame. The [saved native screenshot](screenshots/inspector-ui-only-release.png) shows a 392-sample UI-only capture with one frame selected. That frame reports 2.18 ms CPU time, 15.76 ms wall time, a 16.67 ms target, 3.73 ms request-to-processing delay, 0.03 ms drawable acquisition, and 0.01 ms CPU submission. GPU execution and presentation feedback are explicitly unavailable in this run. It contains no Ladybird page workload and is not a browser benchmark baseline.

The UI-only validation above did not verify export, display-update pause, browser interactions, or active resource metrics. A later full release-browser run reused the prebuilt Ladybird bridge and dependencies from the main checkout. The native Overview, Frames, Invalidation, and Resources sections opened; the utility window resized; frame selection and resource values updated while the browser remained responsive. The screenshots and 600-frame capture are exploratory artifacts linked below and in [inspector usage](inspector.md). Their raw capture metadata omits the build revision and rendering backend, and its resource panel shows unsupported Metal byte counters as zero; do not use them as a revision-pinned baseline or as evidence of supported byte counts. Exporting to a user-selected path while the browser remains open, independent display-update pause, and the full interaction matrix still need verification. One orderly Cmd+Q shutdown did not reproduce the reported SIGBUS and is not enough to rule it out.

The full-browser run is not an overhead benchmark: it includes inspector and pointer interaction and has no paired diagnostics-disabled control. Active-recording overhead, process CPU and memory comparisons, and three-run scenario variance remain outstanding. No zero-overhead claim is made.

## Full-browser Metal capture

The local static fixture ran in the native release browser with a 60 Hz display interval. The inspector recorded 600 frames over 251 seconds. CPU frame time was 0.447 ms median, 1.085 ms p95, and 1.733 ms p99; the GPU render-pass span was 3.237 ms median, 5.598 ms p95, and 9.171 ms p99. Drawable acquisition was 0.037 ms median and 0.098 ms p95; CPU submission was 0.010 ms median and 0.023 ms p95. Request-to-processing delay was available for 399 frames: 8.704 ms median and 15.995 ms p95.

The shared-device wgpu snapshot reported 10 live textures, 25 buffers, and 10 render pipelines at the end; peaks were 26 textures and 70 buffers. This older capture serializes unsupported Metal byte and allocation counters as zero because it predates explicit capability fields. Those zeros are unavailable measurements, not actual allocation totals or physical GPU residency. The current source records byte and allocation-count support separately and emits null for unsupported values, covered by serialization tests; a fresh native export is needed to verify those fields end to end. Elaris layer-target pooling peaked at three targets and an estimated 832 KiB. The UI does not separate glyph-atlas or image-cache objects from shared-device counts, and external Ladybird backing allocations remain outside Elaris-owned accounting.

Presentation classification was on time for 177 frames, late within one refresh for 256, and at least one refresh late for 82; 85 frames lacked a classifiable target/feedback pair. For the 515 classifiable frames, target lateness was 0.00025 ms median, 16.669 ms p95, and 16.674 ms p99. CPU and GPU spans for the at-least-one-refresh-late group were not higher than the on-time group, and drawable acquisition remained below 0.1 ms at p95. Actual presentation intervals had a 16.667 ms median, with long idle gaps in the overall distribution. This capture does not reproduce the earlier 165-of-193 offset pattern, identify one cause for the late classes, or prove visible dropped frames.

The capture contains pointer, keyboard, animation, and unclassified invalidations from inspector use. Active animation frames include `hover`, `loading`, `viewport`, `tabs`, and `panels` sources. The first two recorded frames contain startup tracks which complete immediately; later activity is interleaved with user interaction. A clean, untouched 60-second static-idle sample is still required before drawing a steady-state idle conclusion.

## Screenshots

- [Light appearance, empty capture](screenshots/inspector-light.png)
- [Dark appearance, empty capture](screenshots/inspector-dark.png)
- [UI-only release capture, frame graph and selected frame](screenshots/inspector-ui-only-release.png)
- [Full-browser release overview with GPU samples](screenshots/inspector-macos-release-browser-gpu.png)
- [Full-browser frame inspection](screenshots/inspector-macos-release-browser-frames.png)
- [Full-browser GPU resource inspection](screenshots/inspector-macos-release-browser-resources.png)
