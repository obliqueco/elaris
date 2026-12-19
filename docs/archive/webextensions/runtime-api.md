# `chrome.runtime` compatibility

Status: **experimental** (milestone 5). `chrome.runtime` and cross-context messaging work against the real engine. They are not wired into the app UI, and `chrome.storage` (local and session) is the only other namespace, see [storage-api](storage-api.md). `chrome.tabs` and the rest stay `undefined`.

Where the code lives: renderer bindings in `bridge/src/extensions/chrome_api.cpp`; the browser-process router in `bridge/src/extensions/message_router.cpp`; lifecycle events in `crates/elaris-extensions/src/controller.rs`. The engine changes are the `extension-bindings` patch plus changes to `extension-ipc`, `extension-browser-process`, `extension-worker-host`, `extension-workers` and `extension-worlds` (see [Engine patches](#engine-patches)).

## Where `chrome` exists

| Context | `chrome.runtime` |
| --- | --- |
| Content script (isolated world) | messaging half: `id`, `getURL`, `getManifest`, `sendMessage`, `connect`, `onMessage`, `onConnect`, `lastError` |
| Extension page | everything below |
| Background service worker | everything below |
| A website's own scripts | no `chrome` global at all |

A content script is installed into its isolated world only; nothing is injected into the page's world. Content scripts never *receive* runtime messages (as in Chrome, where that is `tabs.sendMessage`, which does not exist here).

## API surface

| API | State | Notes |
| --- | --- | --- |
| `runtime.id`, `getURL`, `getManifest` | works | `getManifest` returns a fresh copy each call |
| `runtime.sendMessage` (callback and promise) | works | validated like Chrome (`No matching signature.` errors); async `sendResponse` with `return true`; first response wins; no response gives the "port closed" `lastError` |
| `runtime.onMessage` | works | multiple listeners, `sender`, `sendResponse` |
| `runtime.connect`, `onConnect`, `Port` | works | `name`, `sender`, `postMessage`, `disconnect`, `onMessage`, `onDisconnect`; ids are stable and never reused |
| `runtime.lastError` | works | set only during a callback, as in Chrome |
| `runtime.getContexts` | partial | pages and workers only; `TAB`/`BACKGROUND` types; `tabId` and `windowId` are -1 (no tabs API) |
| `runtime.reload` | partial | accepted from pages and workers; the browser process emits a `RELOAD` event for the host. Nothing in the app acts on it yet |
| `runtime.onInstalled` | works | once per install (`install`) or per restore at a different saved version (`update`, with `previousVersion`). Not on a worker restart, an idle wake or a grant change |
| `runtime.onStartup` | works | once per browser start for extensions that were enabled then; not for one enabled or installed later |
| Events (`addListener`, `removeListener`, `hasListener`, `hasListeners`) | works | |
| `onMessageExternal`, `onConnectExternal`, `externally_connectable` | unsupported | a foreign `extensionId` gets `Could not establish connection. Receiving end does not exist.` |
| Native messaging, `onSuspend`, `getBackgroundPage`, `getPlatformInfo`, `requestUpdateCheck`, `setUninstallURL` | unsupported | `undefined` |

## Behaviour that differs from Chrome

- **Sender has no `tab`.** There is no tabs API, so a content script's sender carries `id`, `url`, `origin`, `frameId`, `documentId` and `documentLifecycle` only. A worker's sender has `id` and `origin`.
- **`getContexts` ids.** `tabId` and `windowId` are -1 for every context.
- **`sendResponse()` with no argument** answers `null`. Chrome's exact behaviour was read from source, not run.
- **Receivers** are the extension's own pages and its worker, excluding the sender's own context.
- **Network access** is covered in [network-security.md](network-security.md). Earlier tests report over a package URL for historical reasons; workers can now fetch hosts they were granted.
- **`runtime.reload`** does nothing visible: see above.
- **Lifecycle events are not persisted.** An `onInstalled` or `onStartup` still owed when the browser exits (for instance to an extension that stayed disabled) is not saved; a restore owes only an update (from the saved version) and a start. The controller is not yet wired to the app's save points, which persisting it needs.

## How a message travels

Every message goes through the browser process. A renderer or worker never addresses another process.

1. A context is registered with the router when its script world, page or worker starts. The **browser allocates the context id** (monotonic, never reused); the renderer is told it.
2. A renderer sends `open_channel(context, port, ...)`. The router checks that the connection the message arrived on **speaks for** that context, and that the port id is higher than the last one that context used. A forged, stolen, stale or reused id is refused.
3. The router picks the receivers, stamps the **sender** itself (never taken from the renderer), allocates the receiver's port id (bit 63 set, so the two id spaces cannot collide) and delivers.
4. A message to a **sleeping worker** wakes it: the channel is held, the worker starts, its script registers listeners, then the message is delivered. Wakes are bounded (256 pending), and reuse the worker's start, hold and backoff rules.
5. When a document navigates, a context closes, an extension is disabled or revoked, or a worker ends, the router closes every port of the context and tells the other end.

An open port does **not** keep a worker alive, but a message through one does, as in Chromium (`extension_message_port.cc` starts and finishes a service-worker request around each delivered message): every message to the worker, and every message the worker posts, restarts its idle timer. The timer is restarted, not held, so a port that goes quiet no longer keeps the worker up. When the idle timer ends the worker, the other end hears `onDisconnect`.

## Limits

| Limit | Value |
| --- | --- |
| Message size | 64 MiB serialized |
| JSON depth | 256 (checked iteratively, so a nesting bomb cannot overflow the stack) |
| Port name | 4096 bytes |
| Error text | 4096 bytes |
| Ports per context | 1024 |
| Pending wakes | 256 |
| Contexts per extension | 1024 |

Message contents are never logged.

## Security

- Every renderer and worker is untrusted. Identity is the connection a message arrived on, not a field in it.
- Revoked or stale workers cannot send or receive; revocation ends the process and the router drops its contexts.
- Private browsing keeps its existing rule: an extension without the private grant has no context in a private window.
- `list_contexts` and `request_reload` are refused from a content script (a website's process).

## Tests

| What | Where |
| --- | --- |
| Rust unit tests: lifecycle events, registration, `onStartup` rules | `cargo test -p elaris-extensions` |
| C++ integration, including hostile renderer and hostile worker probes | `elaris_ladybird_extension_messaging` |
| Full stack, two extensions against the real engine | `cargo run --features ladybird-bridge --example ladybird_extension_runtime` |
| Same extension in Chromium, for comparison | `tools/extension-compat` (run against Chrome for Testing 159: see below) |

## Verification against Chromium

The `runtime-demo` extension was run in **Chrome for Testing 159.0.8154.6** (headless, macOS arm64) with `tools/extension-compat/run_chromium.py`, and its reports were compared with the full-stack Elaris example (`ELARIS_RUNTIME_REPORTS`, through `normalize.py`). The run found two real differences, now fixed and covered by `elaris_ladybird_extension_messaging`:

- an unserializable `sendMessage` message (a BigInt, a cycle or a function) is `TypeError: Error in invocation of runtime.sendMessage(...): Could not serialize message.`, not the engine's own stringify error; `port.postMessage` throws a plain `Error: Could not serialize message.`;
- `addListener()` with no argument, or with something that is not a function, is ignored; a second argument throws `TypeError: This event does not support filters`.

What still differs, all known and documented above: `sender.tab` (no tabs API), `chrome.permissions` and `onConnectExternal` (not implemented; `undefined` here, objects in Chrome), and extensions' `onStartup`, which Chrome does not fire for an extension loaded after the browser started (the harness loads it on the command line; Elaris fires it for the extension's own start). The Chromium run loads only the first demo extension, so the second extension's reports and the cross-extension checks have no Chromium counterpart. Elaris's worker also reports a `getContexts` result that the Chromium run did not produce within its 25 seconds; why is not understood. The page URL the content script runs on also differs because the harness serves it at another path.

Keep-alive semantics (see above) come from reading `extension_message_port.cc` and the lifecycle documentation; no Chromium run measured idle timings.

## Engine patches

| Patch | What milestone 5 added |
| --- | --- |
| `extension-bindings` (new) | exposes the native `chrome` object hook to isolated worlds, pages and the worker |
| `extension-ipc` | `.ipc` messages for channels, ports, contexts, runtime events and test-only probes |
| `extension-browser-process` | the router's hooks in the browser process; `WebContentPage.h` added to the patched files |
| `extension-worker-host`, `extension-workers` | worker delivery and probes; and a fallback in `entry_realm()` so an isolated world's code can read `location` (its realm is not its window's principal realm) |
| `extension-worlds` | passes the context id and manifest to the world |

The `entry_realm()` fallback is general: it applies to any realm, not just extension worlds. It lives in `extension-workers.patch` although it fixes content scripts.

## Combined demo

`examples/extensions/combined-demo` is one service worker that uses `chrome.runtime`, `chrome.storage` (local, session and `onChanged`) and a granted network host together. `examples/ladybird_extension_combined.rs` runs it in the real engine against the real store and a local server that sends no CORS headers, and checks that the granted read succeeds, that the same server under a host that was not granted is reached but withheld, and that every report matches. It runs in both bridge workflows.
