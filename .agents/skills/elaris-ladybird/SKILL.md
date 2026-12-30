---
name: elaris-ladybird
description: Change or debug Elaris integration with the pinned Ladybird engine, including C ABI calls, Rust callbacks, native views, engine threads and build-tree patches.
---

# Ladybird integration

Trace the affected request or event across the [C header](../../../bridge/include/elaris_ladybird.h), [C++ implementation](../../../bridge/src/), [Rust declarations](../../../src/ladybird/bridge/ffi.rs) and [callback decoder](../../../src/ladybird/bridge/callback.rs). Follow the consumer through view teardown as well as success.

- Match field order, widths, nullability and ownership on both sides. Check borrowed buffers before reading them and copy data that must outlive a callback. Preserve panic containment and document each unsafe operation's safety argument.
- For asynchronous work, check the owning thread, view and session. Exercise a late reply after navigation or closure. Keep the UI responsive using the existing [thread and wake model](../../../bridge/README.md#frames-and-threads).
- Keep vendor sources untouched. When integration requires an upstream change, document the minimal build-tree patch and check it against the pinned revision using the [patch guide](../../../bridge/README.md#patch-conflicts).

From the repository root, rebuild native changes with `./elaris build --ladybird`. Follow [focused C++ checks](../../../bridge/README.md#focused-local-c-checks) and the [Rust smoke guide](../../../bridge/README.md#rust-boundary). Choose a fixture that observes the changed event or operation. Check that tests actually ran and that `./elaris build --ui` still works independently.
