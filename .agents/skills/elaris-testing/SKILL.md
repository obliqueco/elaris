---
name: elaris-testing
description: Choose and run Elaris regression tests for browser state, keyboard and pointer input, window interactions, visual changes and cross-platform fixtures. Use when reproducing a bug or deciding which checks cover a change.
---

# Elaris regression tests

Run from the repository root. Reduce the report to a starting state, an action and an observable result. For a regression, reproduce the failure on the original code and rerun the same case after the fix.

- **State or commands.** Test the owning crate with a minimal state transition. Assert what survives a switch, close or restore when relevant.
- **Input or window behaviour.** Start from a neighbouring [app test](../../../src/app/tests/). Send the actual key or pointer sequence through the runtime. For focus bugs, send the next keystroke without clicking and check its recipient. On macOS use [site_controls::window_with_site_controls](../../../src/app/tests/site_controls.rs) for the native Site Control Centre, which lives outside the browser tree.
- **Appearance.** Compare [captures](../../../docs/ui-design.md#screenshots-and-comparisons) at the failing size and scale. Check interaction separately.
- **Real web content.** Use the relevant [bridge fixture](../../../bridge/README.md) with Ladybird. For Linux fixtures see [setup](../../../SETUP.md) and `./elaris linux-test`.

Check the test count when filtering. Run the applicable [contributor checks](../../../CONTRIBUTING.md#check-your-change) including `./elaris check` for code changes. Report the host, engine mode and any skipped platform or unavailable fixture.
