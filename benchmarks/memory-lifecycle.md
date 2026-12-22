# Tab memory lifecycle on macOS arm64

Release builds from baseline `993c081d9` and the three lifecycle changes, with pinned Ladybird `9cda49ded7e7`. All profiles were temporary. No upstream code changed.

## Loaded tabs

The table shows the second completed pair of runs with the saved release test binaries, after compilation finished. A temporary harness using `Engine::start` and `Browser` selected each local `benchmarks/pages/idle.html` page and waited for its title, frame and load completion. It used 1280 × 720 bitmap frames without a window renderer. Each checkpoint settled for three seconds, then used the median of five RSS samples 100 ms apart from `sample-processes.py`. Descendant RSS sums can count shared pages multiple times.

| Phase | Elaris MiB before → after | Ladybird descendants MiB before → after |
|---|---:|---:|
| First loaded page | 60.4 → 60.8 | 166.0 → 166.0 |
| Idle for another 10 s | 60.4 → 60.8 | 166.3 → 166.3 |
| 20 loaded | 139.9 → 140.2 | 1,574.3 → 1,575.9 |
| 100 loaded | 431.8 → 432.5 | 7,504.9 → 7,503.0 |
| 99 asleep | 81.3 → 81.9 | 176.2 → 176.2 |
| Close 99, then open and close 100 more, one left | 81.5 → 82.1 | 176.9 → 172.9 |

**No repeatable reduction in whole-process RSS for loaded pages.** The first pair, overlapping builds, showed 422.4 → 95.6 MiB in Elaris at 100 tabs. That drop did not reproduce. One additional baseline attempt timed out waiting for a page title and was discarded. Both completed pairs returned from 104 descendants to five after sleep and after churn.

## Resource ownership

- **Sleeping tabs.** Live RGBA payload across 100 surfaces after sleeping 99 fell from 15.88 to 3.52 MiB in both pairs. Only the active frame remained. RSS includes allocator and shared mapping retention. The browser now detaches the closed view's surface and preview source. Wake still restores the page through Ladybird.
- **Hidden tabs.** A temporary counter at the eviction copy site recorded 97 → 0 full-frame copies in both pairs. This avoids 341 MiB of cumulative copy traffic, with 3.52 MiB per temporary buffer. A newer frame or missing bitmap still takes the copy path.
- **Session icons.** In a separate fake-engine release probe with 100 distinct 64 × 64 RGBA icons, median RSS across three runs was 35.42 → 32.25 MiB. Removing the retained hex strings saves 3.125 MiB of payload. Encoding now runs when serializing the session. Legacy numeric arrays and the hex file format remain supported.

## Windowed launch

The normal native release app restored sessions with 64 × 64 icons and one visible page. Other pages remained deferred. Five samples at 200 ms intervals per checkpoint, one launch per case. Startup timing and helper creation varied, so these observations do not establish a startup improvement.

| Phase | Elaris MiB before → after | Ladybird descendants MiB before → after |
|---|---:|---:|
| One tab, 1 s | 125.6 → 114.4 | 3.0 → 0.0 |
| One tab, 10 s | 161.8 → 152.0 | 192.5 → 196.9 |
| 20 restored, 10 s | 165.2 → 156.7 | 192.0 → 197.7 |
| 100 restored, 10 s | 169.5 → 167.9 | 197.5 → 197.4 |

Ladybird subprocesses dominate the fully loaded case. GPU residency, repeated window destruction and Linux were not measured. The temporary sampling hooks are excluded from production code.
