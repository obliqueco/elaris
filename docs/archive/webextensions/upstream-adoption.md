# Keeping the extension patches replaceable

Elaris carries engine patches for extensions only until Ladybird has the same thing. Each one is a whole-file build-tree patch (`bridge/patches/`); `vendor/ladybird` is untouched. This page says what each is for, what would let it go, and how the rest of Elaris is kept from depending on it.

## Seams

- **Persistent data is Elaris's.** The registry, grants, the manifest and (from the storage work) an extension's stored data live in Elaris crates and files. The engine is told what it needs through the C API (`elaris_ladybird_extension_*`) and holds nothing it cannot be re-sent: registration, host access and the resource provider are all pushed again on start.
- **The C API is the seam.** Nothing above `bridge/include/elaris_ladybird.h` names a Ladybird type. Replacing the engine side of a call changes no UI or controller code.
- **Policy stays in Rust.** Which hosts an extension may read is computed by `Grants::network_hosts` from the manifest and the user's grants; the engine only enforces a list it is given.

## Patches and when to drop them

| Patch | What it does for extensions | Remove when |
| --- | --- | --- |
| `extension-scheme` | `chrome-extension:` origin, secure-context rule, the `Fetching` branch for package files, and the **CORS exemption hooks** for granted hosts (`request_has_host_access` in main fetch, `http_fetch` and response filtering) | Upstream ships extension support. If upstream adds only an origin access list in `Fetching` (Chromium's `OriginAccessList` equivalent), replace just the CORS hooks (three call sites keyed on `host_access_allows`) and feed upstream's list from `set_host_access`; the scheme, secure-context rule and package-fetching branch stay until upstream replaces them |
| `extension-worker-host` | Hosts a service worker in its own process, and binds the worker's own site on its RequestServer client (`RequestServerSiteBindings::bind_site_of_origin`) | Upstream provides equivalent worker hosting (its own process, pinned to the extension, with its grants delivered) as well as binding a worker's origin. Site binding alone does not replace `start_extension_worker`, the process pinning or the grant delivery, so the patch stays |
| `extension-workers` | `ServiceWorkerGlobalScope` for an extension, event dispatch | Upstream dispatches events to a registered worker |
| `extension-worlds` | Content-script worlds, resource replies, **host-access table setting** (`elaris_set_extension_host_access`) and its forgetting on revoke | Upstream has worlds for extensions; the host-access handler goes with the exemption hooks |
| `extension-ipc` | The browser-to-renderer and renderer-to-browser messages for the above, including the three `elaris_extension_storage_*` messages, all `[NotRouted]` | When the patches that use each message go |
| `extension-browser-process` | Process pinning per extension, navigation loader, the broker pushing host access to a pinned page's process | Upstream places extension documents in a process of their own |
| `extension-revocation` | An engine gate on revoked realms, timer-string refusal | Upstream has an extension-world revocation or equivalent |
| `extension-bindings` | The `chrome` object's binding for a world | Upstream's extension API surface |

The storage data lives in the Rust `Storage` store, reached from the router through one C function pointer (`elaris_ladybird_set_extension_storage_handler`), so the engine side can be replaced without moving any stored data. The storage messages go with the patches that use them; upstream's `chrome.storage` (if it ever ships) would replace the binding in `chrome_api.cpp`, not the store.

The C++ outside the patches (`bridge/src/extensions/`: the host-access table and matcher, the broker, the router, `chrome.*`) has no upstream counterpart to wait for; it is the part that would be rewritten, not deleted, if upstream grew a different shape.

## Adoption checklist for an engine bump

1. `./elaris patches check` and `./elaris cpp-configure`; a patch that no longer applies means upstream moved the code, which is the cue to look for what replaced it.
2. Run `elaris_ladybird_extension_*` and the Rust examples. The network test is the one that shows a changed fetch path.
3. If upstream added the capability a patch above lists in "remove when", delete the patch, point the call it served at upstream's, and keep the test that exercised it.

## Context environment (dynamic URLs and `chrome.i18n`)

No IPC patch changed. The router's opaque `apis` string given to each context is now `{"apis":[...],"environment":{...}|null}`, filled by `elaris_ladybird_extension_set_environment` (generation-checked, 32 MiB cap, enforced in Rust before sending). It carries the dynamic host and patterns and the resolved i18n catalogue. **Remove when** upstream provides `runtime.getURL` with dynamic URLs and `chrome.i18n`: delete the environment, `compose_context_data`, and the `make_i18n` / `getURL` branches in `chrome_api.cpp`. Details: [dynamic-url.md](dynamic-url.md), [i18n.md](i18n.md).

## Tabs and windows (no new patch)

`chrome.tabs` and `chrome.windows` reuse the storage request channel as `op: host`, so there is no IPC patch, no new C ABI function and no new engine message. **Remove when** upstream ships those APIs: delete `make_host_api` and `host_methods` in `chrome_api.cpp`; `elaris-extensions::browser` stays. Details: [tabs-windows.md](tabs-windows.md).

## Actions and popup UI (no Ladybird UI patch)

The temporary `chrome.action` methods use the same host request channel. `openPopup()` uses one deferred C ABI response (`elaris_ladybird_extension_host_response`) so the API Promise resolves only after the browser UI accepts the popup request; context, request and extension generation are checked in the router. Elaris owns action state, pin preferences, toolbar rendering and popup lifetime. Popups use Elaris UI's anchored overlay with a dedicated Ladybird view; a temporary bridge callback reports bounded document-size changes, while the overlay remains independent of the temporary bindings and can host upstream WebExtensions pages later. **When upstream supplies action APIs**, remove the `action` namespace methods, deferred request routing and response entry point in `chrome_api.cpp`/the bridge, then connect upstream action events/state to the existing browser-owned UI. Do not move the permanent toolbar or native popover into Ladybird. See [actions and options](actions-options.md).
