# Session architecture validation

## Test count audit

The reported 974 and 803 totals can both be reproduced. They count different targets on
different revisions. On macOS arm64, `cargo test --locked` gave the following passing counts.
All four revisions also had five ignored browser tests.

| Revision | Browser binary | Browser library | Commands | Session | Core | Other default libraries | Default total |
|---|---:|---:|---:|---:|---:|---:|---:|
| `0ec9f73ba` before command extraction | 806 | 7 | — | — | 138 | 23 | 974 |
| `1928755e5` UI review | 803 | 7 | 8 | — | 138 | 23 | 979 |
| `025ecdee8` starting point | 938 | 7 | 8 | — | 138 | 23 | 1,114 |
| `77fc88735` refactor | 933 | 7 | 8 | 17 | 136 | 23 | 1,124 |

The other libraries were bookmark import (8), memory saver (11) and migrator (4). The default
members are listed in the root Cargo manifest. A full `--workspace` run includes additional UI
and tooling packages. The two SIGTERM tests produce nested reports with filtered tests. Counting
the outer, unfiltered result lines avoids double counting them.

* The earlier 974 report did not identify a commit in the checkout. `0ec9f73ba` reproduces
  that total. At `619b25e0f`, eight shortcut tests moved from the binary into the command
  library. Five new tests cover wheel dispatch, two swipe behaviours, shelf ordering and
  search focus. This gives 806 − 8 + 5 = 803 in the binary and 974 + 5 = 979 overall.
* Comparing test function names across those two runs showed no missing passing names.
  A name comparison cannot prove identical assertions. The current starting point had
  135 additional passing browser tests since the review.
* In this change, the binary test lists differ by five split tests, two find tests and
  one session validation test moved into `elaris-session`, plus three new integration
  tests for private view reset, dropdown dismissal and typed text. Three internal route tests
  moved from core. Six new session tests exercise selection, identity release, section
  boundaries, legacy decoding, split restoration and window handoff. Core gained a test
  for separate private download revisions. The net gain is ten tests.

To compare scopes, use `cargo test --locked --bin elaris` for the browser alone and
`cargo test --locked` for all default members. To compare inventories on two source snapshots,
append `-- --list` and keep the package and target beside each test name.

## Reproduction and limits

Measurements used macOS arm64 debug builds and the existing bridge built from Ladybird
`9cda49ded7e7a5f6608670e077c1b66bade04508`. No profile from a regular browser session was used.

* Build the browser using the [bridge instructions](../../bridge/README.md) and
  `cargo build --locked --features ladybird-bridge --bin elaris`. Preserve each executable in
  the same directory. Set a fresh `ELARIS_DATA_DIR` and `ELARIS_STARTUP_PERF_FILE` per launch
  with `ELARIS_STARTUP_PERF=1`. Pass the loopback URL as the first argument.
* The first page navigates to a second URL on its first animation callback. The second page
  moves a 150 px square three pixels on each callback and sends 121 timestamps back to the
  local server. Require all timestamps, sample the browser process with `ps -o rss= -p PID`
  at six seconds and send SIGTERM to flush the startup trace. Read `first_ui_frame_drawn`
  and `first_usable_webview_frame`. The measurements begin inside Rust main. RSS excludes
  helper processes. Callback intervals measure page scheduling and cannot establish compositor
  presentation times or GPU costs.
* For the incremental build sample, warm each source snapshot with
  `cargo build --locked --bin elaris`. Touch only `src/main.rs` and repeat the command three
  times per revision. This measures recompilation and linking with cached dependencies.
  No cold dependency or Ladybird rebuild was measured.
