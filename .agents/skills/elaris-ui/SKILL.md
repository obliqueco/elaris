---
name: elaris-ui
description: Build or refine native Elaris browser controls, internal pages, layout, themes and motion. Use for browser chrome and the component gallery, excluding website content.
---

# Elaris UI

Run commands at the repository root. Find the affected surface in the [design guide](../../../docs/ui-design.md) and compare a neighbouring control in the same state.

- Reuse [shared controls](../../../src/ui/components/) and [theme tokens](../../../src/ui/theme/). Keep browser decisions in state or commands. Only move behaviour into [Elaris UI](../../../docs/ElarisUI.md) when it works without browser concepts.
- For a shared control, add representative states to the [gallery](../../../src/ui/gallery.rs). Open it with `./elaris run --ui --gallery`. Check the control in the browser too, where clipping, focus and window chrome can differ.
- For a layout fix, capture the failing state before editing. Follow [screenshot comparisons](../../../docs/ui-design.md#screenshots-and-comparisons) with matching inputs. For clipped labels try a wide font, for alignment try fractional scale, and for tab changes compare horizontal and vertical layouts.
- For motion, interrupt or reverse the transition midway. Check reduced motion and the settled state. Use elapsed time and the window's display cadence.

Report the states inspected and any differences that remain. A gallery image alone cannot verify input or focus.
