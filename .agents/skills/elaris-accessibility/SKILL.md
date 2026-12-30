---
name: elaris-accessibility
description: Implement or verify Elaris accessible names, roles, actions, keyboard traversal, modal focus, contrast, reduced motion and the AccessKit connection to Ladybird page content.
---

# Elaris accessibility

Start with the [accessibility architecture](../../../docs/accessibility.md#architecture). Identify whether the missing behaviour belongs to a shared control, browser focus routing or the [page tree integration](../../../src/runtime/page_accessibility.rs). For a page issue, compare the incoming event with the exposed tree before changing the host.

- Apply the [control guidelines](../../../docs/accessibility.md#writing-accessible-ui) at the shared owner. Check the name, role, state and action before and after interaction. Avoid duplicate announcements from decorative children.
- For a modal, test Tab and Shift-Tab containment, background exclusion, dismissal and the next focus target. Check page handoff when closing the omnibox or find bar.
- For visual changes, check increased contrast and reduced motion with the same action and final state.

Use the [surface test recipes](../../../docs/accessibility.md#testing-a-surface) from the repository root. In [app scenes](../../../src/app/tests/accessibility.rs), enable full keyboard access for traversal, inspect the tree and send real key events. Review changed golden trees before accepting them. For a new control or surface, check announcements with VoiceOver or Orca and report manual coverage separately from automated results.
