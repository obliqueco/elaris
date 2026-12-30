# ADR 0004 · Engine-independent browser shell

Accepted for Phase 1. See the [audit](../engine-audit.md).

Elaris owns windows, Spaces, tabs, and the [storage keys for containers](../profiles-spaces-containers-plan.md). It also owns chrome, commands, bookmarks, browser history, session metadata, preferences, and permission decisions. An engine owns contexts, documents, scripting, networking, website storage, web permission enforcement and rendering. Ladybird remains the sole production implementation and default.

Reuse typed commands and updates as the internal contract. Statically select an owner-thread backend. Keep value types in the existing library so the bridge and binary share them. A separate crate would add a workspace boundary while commands still depend on host presentation and session types. Revisit extraction when another consumer needs independent builds. Avoid per-frame virtual calls and per-operation forwarding layers. Integrations consume host contracts and must never depend on private UI state.

Keep presentation separate from event delivery. A host target can retain a frame or attach a platform layer. A future native view can have its own attachment and release contract. Preserve native ownership, synchronization, display timing and fallback. Requiring CPU pixels or a universal GPU handle would impose copies or unsupported platform assumptions.

Eventually official plugins should live in separate repositories and support independent development, builds, distribution, installation and updates. Negotiate supported operations and platform limits per instance. Route each live tab to a runtime and context within a browser profile, allowing multiple engines in one session. Persist stable engine identity only when needed, using migrations and treating old records as the default. Preserve the existing default profile path. Give other engines isolated roots, processes, caches and cookie stores. Keep private contexts ephemeral and scoped to their runtime. Never implicitly share credentials or migrate website data.

The current singleton suits one application. Replace it with instance-scoped supervision before coexistence. Scope opaque requests and failures to their originating instance, retire stale callbacks and restore from shell metadata. Thread recovery cannot contain native process faults. Evaluate isolation, trust, update integrity, sandboxing and crash containment before external loading. Defer transport, ABI and package choices until measured against latency, stability, privacy and security requirements.

Ship stable boundaries with the existing engine. Keep experiments off in public builds and mocks test-only. No selector, installer or new engine is part of this decision.
