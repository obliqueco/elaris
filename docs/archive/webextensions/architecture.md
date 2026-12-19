# WebExtensions architecture

Elaris is building toward running Chromium Manifest V3 extensions on Ladybird, without Chromium. This page describes what exists after the third milestone (content scripts, then pages and package resources), how it is put together, and where it stops. [Roadmap](roadmap.md) lists what is left; the [engine gap analysis](engine-gap-analysis.md) and [password manager audit](password-manager-audit.md) are the research behind it.

**Status: experimental and opt-in.** With `ELARIS_EXPERIMENTAL_EXTENSIONS` set, the browser loads unpacked extensions from `ELARIS_EXTENSION_DIRS` and starts enabled workers. The browser UI has an Extensions menu, pinning, toolbar action state, anchored popup views and options-page navigation. `chrome.runtime`, local/session `chrome.storage`, dynamic extension URLs, `chrome.i18n`, and partial `chrome.tabs`/`chrome.windows` support are available. The supported API subset and its limits are documented in [actions and options](actions-options.md), [tabs and windows](tabs-windows.md), [runtime](runtime-api.md) and [storage](storage-api.md). There is no install/management UI, and the original Bitwarden package has not yet completed an end-to-end run in the actual browser.

## What works

**Background service workers (milestone 4).** `background.service_worker` runs as a `ServiceWorkerGlobalScope` on a thread of a WebContent process launched for it alone, reusing upstream's worker hosting. The browser process holds the registration (extension, generation, origin, process, state) and is the only source of events; the worker process refuses any event kind it was not built for. Disable, removal and a withdrawn grant kill the process, including one stuck in a script. The browser starts enabled workers and currently delivers the implemented runtime, storage, action and browser lifecycle events. See [service workers](service-workers.md) for the limits.

**Browser action views (milestone 7B, partial).** The toolbar is permanent Elaris UI; an extension popup is a temporary Ladybird view owned by an Elaris UI anchored overlay. It is not inserted into the browser's tab list. The view closes with the overlay while worker/storage state remains in the extension host. `chrome.action.openPopup()` has a deferred, generation-checked path after a recent trusted toolbar click, bound to that window and tab; other activation sources remain unsupported. Popup sizing follows bounded document measurements from the dedicated view. The native repeated-open/close/focus/GPU path has not received its requested isolated desktop testing. The original Bitwarden package has not been exercised in the actual browser UI. See [actions and options](actions-options.md).

**Tabs and windows (milestone 7A, partial).** Supported methods use browser-owned snapshots and validate explicit IDs. `tabs.onActivated`, `tabs.onUpdated`, `tabs.onRemoved` and `windows.onFocusChanged` are delivered from trusted UI state. Unsupported window operations fail; unknown geometry is omitted. See [tabs and windows](tabs-windows.md).

**Extension pages (milestone 3).** `chrome-extension://<id>/` URLs load packaged HTML, ES modules, CSS and images in a process of their own. The origin is a tuple origin keyed by the extension ID and a secure context, so `'self'` in the page policy means that extension. The `extension_pages` policy is delivered as a response header and enforced by LibWeb, not only checked in Rust. Every load is answered by the browser process from the package: a navigation by the UI process, a subresource by an IPC request that names only the requesting document's environment ID and the page, from which the UI process looks up the origin it holds for that document. The renderer's claim about who is asking is never used. A website gets only what `web_accessible_resources` lists; extensions get nothing of each other's; a private window gets nothing unless the extension was allowed there. Disabling or removing kills the extension's page process and stops its content scripts through an engine gate in LibJS, so no promise job, timer, handler or module import runs further.

| Behaviour | Checked by |
| --- | --- |
| Own origin, `isSecureContext`, relative URLs, an ES module import, a stylesheet, SVG and PNG images, a 2 MiB file over IPC, `localStorage` | `ladybird_extension_pages` (Rust, real views, two demo extensions in `examples/extensions/`) |
| Inline script, `eval` and a remote script are blocked by the page policy; the extension's own module runs | same |
| `..`, `%2e%2e`, a backslash and a symlink out of the package are not served; a file inside is | same |
| One extension cannot fetch another's files | same |
| A website loads an exposed image and script but not a private one, cannot `fetch` either, and cannot navigate to a private page; it can navigate to an exposed one, which gets its own process | same |
| The extension's page does not share a process with a website and its process hosts nothing else | same |
| A private window refuses the extension until it is allowed there | same |
| Disable stops a running page and its later loads, for the browser and for websites; removal does too | same |
| Revocation in the engine alone: no bootstrap, no cooperating script; rAF, port handlers, async continuations and promise chains stop | `elaris_ladybird_extensions` |

An unpacked Manifest V3 extension with static content scripts can be loaded, enabled, disabled and removed. Its scripts run in an isolated JavaScript world of the page's own renderer: they see and change the page's DOM, and neither side can see the other's JavaScript objects.

| Behaviour | Checked by |
| --- | --- |
| Manifest V3 parsing and validation, match patterns, IDs, grants, lifecycle, injection planning, persistence | 67 unit tests in `elaris-webext-manifest` and `elaris-extensions` |
| A script runs in an isolated world; the page cannot see its globals, new window properties, extension APIs (`chrome`, `browser`, `ladybird`, `internals`) or prototype changes, and it cannot see the page's | `elaris_ladybird_extensions` (C++, real view) and `ladybird_extensions` (Rust, real view) |
| One revocation stops the extension in every renderer process, while another extension keeps running | `elaris_ladybird_extensions`: three views over two sites, so two WebContent processes, one shared; the test checks the process IDs and fails if revoke skips a process |
| A request for a document that has moved on is ignored | both |
| A request planned before a disable or removal is ignored | both |
| Disabling or removing stops a script that is still running | both |
| A page outside the granted hosts, and a private window, get nothing | `ladybird_extensions` |

## Messaging

`chrome.runtime` and cross-context messaging are routed by the browser process and bound in each renderer; see [runtime-api](runtime-api.md). The engine tests are `elaris_ladybird_extension_messaging` and the `ladybird_extension_runtime` example.

## Crates and code

| Part | Where | Role |
| --- | --- | --- |
| `elaris-webext-manifest` | `crates/elaris-webext-manifest` | What an extension is: `Manifest` (V3), `ExtensionId`, `MatchPattern`, `ApiPermission`, `ResourcePath`. Pure; no filesystem or engine. |
| `elaris-extensions` | `crates/elaris-extensions` | Browser-side runtime: `ExtensionPackage` (the only file reader), `Grants`, `Registry` with generations, `injection::plan`, `Controller`, persistence. Defines the `Engine` trait it needs. |
| Ladybird adapter | `src/ladybird/extensions.rs`, `src/ladybird/bridge/` | `LadybirdEngine` implements `Engine` over live views; FFI wrappers for `elaris_ladybird_extension_run` and `_revoke`. |
| Renderer world code | `bridge/src/extensions/extension_worlds.{h,cpp}` | Creates, runs and revokes extension worlds inside WebContent. Elaris's own C++, built into the renderer target. |
| Engine patches | `bridge/patches/extension-{ipc,worlds,revocation,scheme,browser-process}.patch` | Typed IPC messages; the world request and the revocation gate in LibJS; the scheme, its origin and its secure-context rule; and the browser-process side: resource broker, navigation loader and process pinning. |
| Resource path | `bridge/src/extensions/{resource_broker,resource_hook,extension_fetch}.*`, `src/ladybird/bridge/resources.rs`, `crates/elaris-extensions/src/resources.rs` | The broker asks Rust's `Registry::load_resource`, which applies manifest, grants, web-accessible and private-window policy and reads the verified package. |

## How a script runs

```text
 Elaris process                                     WebContent (renderer)
 ───────────────                                    ─────────────────────
 Registry ── enabled? granted host? private?
   │         match pattern? exclude?
   ▼
 injection::plan ── reads script files through
   │                ExtensionPackage (containment checks)
   ▼
 LadybirdEngine ── elaris_run_extension_scripts( ──►  handle_request
                    page, document ID,                       ├ id well-formed, size limits
                    extension, generation, scripts)          ├ generation ≥ revocation floor
   (typed IPC message)                                       ├ active top-level document?
                                                             ├ still the planned document ID?
                                                             └ find or create the world
                                                                 WrapperWorld(Extension) over
                                                                 the page's Window; run the source
```

The browser reads files and decides what applies. The renderer is handed source; it never reads extension files and never decides whether a script applies. It does re-check the document, because a navigation can land between the browser planning and the request arriving.

### The isolated world

LibWeb already separates a document's DOM objects from their JavaScript wrappers: each `WrapperWorld` has its own wrappers, so two worlds share one `Window` and one DOM tree but no JavaScript objects. The pinned Ladybird defines `WrapperWorldType::Extension` and tests building one (`Tests/LibWeb/TestWindowProxyWorld.cpp`), but nothing in production created one. `create_world()` does, with the same steps: a new realm whose global wraps the page's `Window`, a per-world `WindowProxy`, its own `Intrinsics`, and a `HostDefined` pointing at the page's principal realm. This is not page script injection; the extension's realm is not the page's realm.

### Revocation

Every enable, disable and removal advances the extension's *generation* in the registry. A disable or removal sends `revoke` with a *floor*: the first generation that may run again. The renderer marks the extension's worlds revoked and refuses any `run` below the floor, so a request that was already in flight cannot revive it.

The stop is in the engine. `JS::g_realm_revocation_check` is consulted before any function from a revoked realm is called or constructed and before a promise job from one runs, so a timer, listener, `on*` property, observer, `requestAnimationFrame` callback, message port handler, async continuation or in-flight `fetch` callback that was left behind does nothing. A revoked world is marked, not detached, until its document is pruned. String timer handlers from non-main worlds are refused, because they would be compiled where the gate cannot see them. Where the extension has a page, its process is also force-killed, which stops a parser, module imports and requests that are still in flight.

A page is served by the browser process and committed later, so a revocation can land between the two. The broker counts revocations per extension and notes the count a page was served under; the commit refuses a page whose count has moved, or that was never served, before any process is pinned to it (`extension-browser-process.patch`). `elaris_ladybird_extensions` simulates the race by revoking from inside the provider.

## Security model

| Requirement | How it holds today |
| --- | --- |
| Permissions enforced in trusted processes | Grants are checked in the browser process before anything is sent. The renderer is not trusted to decide; it is only given work. |
| Websites cannot reach extension APIs | A website's own scripts get no `chrome` global; `chrome.runtime` is installed only into isolated content-script worlds, extension pages and the worker, and every message is routed by the browser process (tested, including from a hostile renderer). A content script's world is a separate realm, so page JavaScript cannot read its globals (tested). A website reads an extension file only if `web_accessible_resources` lists it for the website's origin (tested for images, scripts, `fetch` and navigation). |
| Resource requests are authorised against the real document | The renderer sends an environment ID, not an origin. The UI process resolves it from state it holds; a navigation names its source document the same way, and one the user typed has none. The extension origin must also match the process pinned to that extension. Site isolation must be on: an extension document is refused under `PerTabWithoutSiteIsolation`. |
| Extensions cannot read each other's data | Each extension has its own world per document; nothing is shared but the DOM. Messages to another extension are refused, and no storage API exists to share. |
| Package integrity | A managed install copies the package into browser-owned storage, refusing symlinks and special files, records a SHA-256 for every file, and makes the copy read-only. Every read re-hashes the bytes it actually read, and a file added or changed afterwards is refused, as is a restore whose files no longer match. The digests live in the browser's saved state, so this does not defend against someone who can rewrite that too. Until CRX3 install exists a managed install needs the manifest `key`, which fixes the ID. |
| Local files | `file:` pages need a separate grant on top of a matching pattern (`<all_urls>` included), denied by default and revoked like a disable when withdrawn. |
| Traversal and unsafe resource loading | `ResourcePath` rejects `..`, absolute, encoded and drive-letter forms; `ExtensionPackage` then canonicalises and requires the result to be a regular file under the canonical root, so symlinks that leave the package fail. Files over 8 MiB are refused. |
| Private browsing off by default | `Grants` carries a per-extension private flag that is false until set; planning skips private views unless it is. Withdrawing it advances the generation and revokes, like a disable. |
| Sandboxing preserved | No change to the sandbox profile. Extension pages run in sandboxed WebContent processes pinned to one extension, which host nothing else. |
| Renderer requests stay within browser-owned policy | Runtime/storage/action requests are routed through the bridge and revalidated against extension identity and generation; tabs/windows reads use trusted snapshots and per-extension privacy filtering. The popup URL is checked against the installed extension and popup view is created by the browser UI. `world: MAIN` remains refused rather than approximated. |
| Popups do not become tabs or outlive dismissal | A toolbar invocation creates a separate engine view and Elaris UI overlay; dismissal closes that view and restores focus to its owner window. The extension worker and storage remain with the host. Native repeated-open/close resource testing is still outstanding. |
| Never silently grant unsupported permissions | Unknown permission names fail the load. Known names Elaris does not implement are recorded and never granted (`SUPPORTED` is empty). Unsupported manifest features are reported as diagnostics. |
| Disabled or removed extensions stop | Generations and revocation floors, tested against in-flight requests and running scripts. |
| Saved state cannot widen access | Persistence stores decisions only; grants are intersected with the manifest on every load. |

### Limits and known gaps

- **A content script's world still has the page's origin.** Pages have their own origin; the isolated world of a content script is a second view of the page's `Window`, so treat it as the page's origin (its requests are the page's and are held to the page's CORS, tested).
- **Revoked timers stay registered.** A repeating timer an extension world left on an ordinary page keeps waking the renderer after a revoke, though its callback no longer runs. Cancelling it needs the timer map to know which world owns each registration.
- **Revoked worlds are kept until their document goes.** A world is marked, not freed, so a callback that is still queued can see the mark. An extension revoked and run again in the same document therefore leaves one retained world per cycle until the document is destroyed.
- **A compromised renderer can navigate its own tab to any enabled extension's page.** The UI process counts a navigation as the user's only if it started it itself (its own record, per navigable and URL, used up by the load), and otherwise resolves the source document from the environment ID. A navigation that names no source document at all, as a history traversal does not, is also treated as the user's, so a renderer that leaves it out gets the same. Either way it cannot read a resource it is not allowed, and the page runs in the extension's own process; closing this needs the UI process to know which navigations it did not start.
- **Inline handler attribute strings run in the main world** by specification; the page policy's `script-src-attr 'none'` blocks them in extension pages.
- **Extension frames inside websites** are placed in the extension's own process, and a frame of a page that is not exposed is not loaded (tested for `<iframe>`). Only the main resource of a frame is checked here; nested frames, workers and `<object>` were not tested.
- **"Open link in new tab" and similar menu actions** start a navigation from the browser UI, so an extension URL chosen that way is treated as the user's even when it sits in a website's link.
- **`ResizeObserver` and similar** were not each asserted as stopped; the gate sits below them and the page process is killed.
- **Pages can message only their own extension.** `chrome.runtime` messaging works between an extension's pages and worker, and from its content scripts to them (a content script sends but never receives runtime messages); no other namespace exists, so a page can do nothing else privileged.
- **Timing.** Scripts run after the browser sees the load finish, not at `document_start`. `run_at` is honoured only as the point the browser asks, so `document_start` and `document_end` scripts run late. Shipping scripts with the navigation commit, or hooking `document_is_ready_for_scripts`, is the fix.
- **Development installs are mutable.** `Registry::install_unpacked` reads a directory the developer keeps editing, resolving and checking each path on every read; someone who can write there can change what runs. It is reported as a development install (`Extension::is_development`) and must be labelled so in any UI. Normal installs use `Registry::install_managed`.
- **Top frame only.** Subframes are never injected, even for `all_frames`.
- **Worlds live until the next request.** Nothing observes a document being destroyed, so worlds of documents that are no longer active are released when the next extension request reaches the renderer, or on a revoke. Until then a navigated-away document stays alive.
- **CSS is not injected**, `match_about_blank` is ignored, and `world: MAIN`, split incognito and Manifest V2 are refused. Diagnostics report the first two.
- **Document identity** is the cross-process document ID, carried with each run.
- **Tested on macOS (arm64) only.** The C++ code is portable and the Linux workflow and `tools/linux-test.sh` run the new example, but no Linux result exists yet.

## Network access (milestone 6)

Extension pages and workers can reach the network. A request is CORS-exempt only when its origin is the extension's and its URL is in the hosts the user granted; everything else is ordinary CORS. The browser process holds the grants and pushes them only to the processes pinned to the extension, with its generation; revocation kills those processes. See [network security](network-security.md) for the model, the Chromium comparison and what a hostile renderer can and cannot do.

## Upstream patches

Whole-file build-tree patches that leave `vendor/ladybird` untouched: `extension-ipc` (messages appended to the end of two endpoints), `extension-worlds` (world and resource-reply handling in `ConnectionFromClient`), `extension-revocation` (the revocation gate in LibJS and the timer-string refusal), `extension-scheme` (LibURL origin, secure-context rule, the `Fetching` scheme branch, and the environment ID in the client snapshot) and `extension-browser-process` (broker request handling, navigation loader, process pinning, which reuses the WebUI placement). `extension-worker-host` (hosts a worker and binds its site on its request client) and the host-access hooks in `extension-scheme`, `extension-ipc`, `extension-worlds` and `extension-browser-process` came with network access. The rest is Elaris code outside Ladybird's tree. What each patch is for and when to drop it is in [upstream adoption](upstream-adoption.md). Coordinate on [LadybirdBrowser/ladybird#16223](https://github.com/LadybirdBrowser/ladybird/issues/16223) before proposing any of it.

## Running the checks

```sh
# Unit tests, no engine
cargo test --locked -p elaris-webext-manifest -p elaris-extensions

# Engine tests, after ./elaris cpp-configure (see bridge/README.md)
ninja -C build/cpp-ladybird elaris_ladybird_extensions WebContent
ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_extensions

# Extension pages against real views
cargo run --locked --features ladybird-bridge --example ladybird_extension_pages -- "$PWD/vendor/ladybird/Base/res" "$PWD/build/cpp-ladybird/elaris-extension-pages-profile" "$PWD/examples/extensions"

# Full stack: Rust runtime, bridge and Ladybird against the demo extension
prefix="$PWD/vendor/ladybird/Build/release/vcpkg_installed/arm64-osx-dynamic"
ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib" DYLD_LIBRARY_PATH="$PWD/build/cpp-ladybird/lib:$prefix/lib" \
  cargo run --locked --features ladybird-bridge --example ladybird_extensions -- \
  "$PWD/vendor/ladybird/Base/res" "$PWD/build/ext-demo-profile" "$PWD/examples/extensions/content-script-demo"
```

The demo extension is `examples/extensions/content-script-demo`.
