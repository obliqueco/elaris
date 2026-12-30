# ADR 0003: Adopt Ladybird native WebExtensions

- Status: accepted
- Date: 2026-12-10

## Context

Elaris temporarily implemented WebExtensions support in its browser and Ladybird bridge while upstream support was unavailable. Ladybird is now actively prioritising native browser extension support. Maintaining a parallel runtime, API surface, worker infrastructure, and engine patch set would increase divergence and duplicate upstream work.

The pre-removal implementation and compatibility research are preserved in git history (see the `archive/webextensions-pre-removal-2026-12-10` tag).

## Decision

Elaris uses Ladybird’s native WebExtensions implementation. The [bridge](../../bridge/README.md) enables extensions in the default profile’s default container across all Spaces. In that profile’s private windows, each extension needs an explicit grant. Named containers and other profiles remain isolated. Elaris-specific integration must remain outside Ladybird’s source tree and use upstream APIs.

## Consequences

- Custom WebExtensions runtime, manifest parsing, Chrome API bindings, messaging, storage, networking hooks, worker support, UI, and Ladybird patches are removed.
- Existing extension user data on disk is preserved; this change does not delete profile data.
- Historical research in git history may inform future upstream integration, but does not justify compatibility layers or dormant custom code.
