# ADR 0003: Adopt Ladybird native WebExtensions

- Status: accepted
- Date: 2026-12-10

## Context

Elaris temporarily implemented WebExtensions support in its browser and Ladybird bridge while upstream support was unavailable. Ladybird is now actively prioritising native browser extension support. Maintaining a parallel runtime, API surface, worker infrastructure, and engine patch set would increase divergence and duplicate upstream work.

The pre-removal implementation and compatibility research are preserved in git history (see the `archive/webextensions-pre-removal-2026-12-10` tag).

## Decision

Elaris uses Ladybird’s native WebExtensions implementation. The [bridge](../../bridge/README.md) keeps extension management in the original container. People can [allow each extension](../configuration.md#extensions-and-containers) in other containers and separately in private windows. Each additional regular container runs an isolated copy. Engine changes are staged in the build directory.

## Consequences

- Custom WebExtensions runtime, manifest parsing, Chrome API bindings, messaging, storage, networking hooks, worker support, and UI are removed. The [bridge patches](../../bridge/README.md) isolate copies within Ladybird’s implementation.
- Existing extension user data on disk is preserved; this change does not delete profile data.
- Historical research in git history may inform future upstream integration, but does not justify compatibility layers or dormant custom code.
