# Extension service workers

Status: **experimental, implemented, and not reachable from the browser UI** (milestone 4). A Manifest V3 `background.service_worker` runs as a real `ServiceWorkerGlobalScope` in a process of its own, takes lifecycle events from the browser process, and is killed on disable or removal. `chrome.runtime` exists as of milestone 5 ([runtime-api](runtime-api.md)), but not `storage` or `tabs`, so no real extension (and none of the four password managers) runs yet; see the [roadmap](roadmap.md).

## What exists

| Part | Where | Checked by |
| --- | --- | --- |
| `background.service_worker` and `type: module` in the manifest; `page` and `scripts` reported as unsupported | `crates/elaris-webext-manifest` | unit tests |
| The worker, hosted by upstream's worker machinery: a thread of a WebContent process launched for it alone, no owner, `ServiceWorkerGlobalScope` | `bridge/patches/extension-worker-host.patch`, `extension-workers.patch` | `elaris_ladybird_extension_workers` (C++), `ladybird_extension_workers` (Rust) |
| The interfaces a service worker global exposes (`fetch`, `importScripts`, timers, ...): generated, because the pinned engine has no exposure set for it | `bridge/tools/generate_service_worker_bindings.py` | same |
| Package loading over the worker's own connection; the browser resolves the asking origin from the settings it built when it started the worker | `extension-workers.patch`, `extension-ipc.patch` | same: the provider sees `chrome-extension://<id>` as initiator for `importScripts`, ES module imports and `fetch`; the entry script is checked only by its being served and run |
| The browser-held record: extension, generation, process, state, start count; registration persists across idle stops | `bridge/src/extensions/background_workers.cpp` | C++ and Rust tests |
| One process per extension at a time: a replaced or stopped process is waited for (not timed) before the next is launched; events sent meanwhile queue in order | same | `replacing_a_running_worker...`, `events_sent_before_the_worker_is_up...` |
| Recovery: a worker that is lost, fails to start or stops answering is ended and counted; events are refused for a backoff that doubles (1 s to 60 s by default), nothing restarts it on its own, and 10 s up forgives it | same | `a_worker_killed_from_outside...`, `a_worker_that_cannot_start...`, `an_event_that_is_never_answered...` |
| Bounded keep-alive: events and holds each have a timer (5 min by default); an idle timer (30 s) runs only with nothing outstanding; a start timer ends a script that never finishes | same | `a_hold_keeps_a_worker_alive...` |
| Disable during startup, during an event, and at shutdown; an answer from a replaced generation, or for an event the worker was not sent, is ignored; a hold is lost with the worker that took it | same | the last C++ tests, which also submit an old worker's answer through a test-only hook |
| What the host is told (state changes, event answers) is queued and delivered in order on the owner's loop after the transition that caused it, so a host that revokes from a callback cannot invalidate the record in use | same | all of the above |
| Typed events (`install`, `activate`): the browser sends a kind it defines, the worker turns it into the event of its global and refuses any other kind; answers come back under the browser's id and unknown, stale or repeated ids are ignored | same, `Services/WebContent/Worker/ConnectionFromClient.cpp` | same |
| Idle stop (default 30 s), event timeout (default 300 s, ends the worker), wake-up by an event, limits changeable at runtime | same | same |
| Revocation: disable, removal and a withdrawn grant kill the process, even in a script that never returns; the extension's floor refuses a start below it (one at or above it, a new grant, is allowed), and no event restarts it | same, `Controller` | same |
| `Controller::start_background`, `Engine::start_worker`, `Engine::send_worker_event` | `crates/elaris-extensions` | unit tests with a recording engine |
| Two demo extensions: a module worker that imports from its package, and a classic worker that spins forever once activated | `examples/extensions/worker-demo`, `worker-other-demo` | the Rust example, in the macOS and Linux bridge workflows |

## Event lifetime and keep-alive

Chromium does not treat extension events as service worker events. `chrome.*` events (`runtime.onMessage`, alarms, tabs, storage) are not DOM events and have no `waitUntil`; the browser keeps the worker alive while an event or an asynchronous API call is outstanding, ends an event that runs over five minutes, and stops a worker idle for 30 seconds. Only `install` and `activate` are `ExtendableEvent`s there. Elaris follows that model: an **item** (an event the worker has not answered, or a **hold** the browser takes for work it does for the worker, such as an asynchronous API call) keeps the worker out of the idle timer and is bounded by its own timer. `chrome.runtime` will take a hold per outstanding call and reuse the same bounds.

`ExtendableEvent` and `waitUntil()` are not implemented, deliberately. The pinned engine has no `ExtendableEvent` at all; it arrived upstream after the pin (about 1,700 commits later) in Rust, tied to the registration machinery this design does not use. Adding a C++ copy would diverge from upstream, need a new IDL file in LibWeb's tree and be thrown away at the next pin bump, and a shim in script would be the artificial workaround to avoid. So at this pin `install` and `activate` are plain events and are finished when dispatched, and `event.waitUntil` does not exist. An extension that calls it on those two events fails. When the pin moves, `waitUntil` should become a hold on the event.

## Security model

- **One trusted record.** The browser process creates the worker's origin and environment ID from the script URL it was asked to start, which must be a file of the extension's own package. Nothing the worker says changes its identity.
- **No registration the web can reach.** Upstream's `Registration`/`Job` machinery is not used, so no page can register a `chrome-extension:` worker; `navigator.serviceWorker` stays behind its experimental flag.
- **Package files come from the browser process**, which answers a worker only if the process is pinned to that extension, and applies the same policy as for pages (an extension's private files are not served to another; files it lists in `web_accessible_resources` are, as for pages; the `extension_pages` policy is the script policy, so a remote `import` is blocked).
- **Always the normal profile.** A worker never runs in a private session.
- **Revocation is a kill**, not a request. The LibJS gate from milestone 1 is not relied on.
- **Hostile worker IPC.** The worker can only send a request for a package file (the environment is resolved by the browser) and an answer to an event id; both are checked against the browser's record.

## Limits, stated plainly

- **Not wired into the app.** The browser UI does not start workers; `Controller::start_background` is called by the tests.
- **Only `chrome.runtime`.** A worker has `chrome.runtime` (messaging, ports, `onInstalled`, `onStartup`; see [runtime-api](runtime-api.md)) and nothing else: no alarms, storage or tabs. A message to a sleeping worker wakes it and is delivered once its script has registered listeners. An open port holds nothing: the worker still idles out and its ports close.
- **No `ExtendableEvent` or `waitUntil`**: the pinned engine has no such event for this worker, so `install` and `activate` are plain events, treated as finished when they are dispatched. A handler's promise is not waited for.
- **No `waitUntil`**, as above.
- **Exit is polled.** A child's exit reaches no object in this layer at the pin, so the browser looks for the end of a process it closed every 10 ms, only while one is on its way out.
- **Tested on macOS arm64 only** locally; Linux runs in CI. Windows is not built.
- **The replacement bug was upstream's ownerless-agent rule, not timing.** `WorkerAgentManager::remove_web_content_owner` closes every agent without an owner whenever any WebContent client is destroyed. Extension workers have none, so any process ending ended every extension worker. One line in `extension-worker-host.patch` exempts them. Upstream HEAD has the same loop, harmless for it because its agents always have owners.
- **Upstream.** Ladybird accepts no pull requests from non-maintainers (`CONTRIBUTING.md`), so nothing here can be offered as a patch. Upstream HEAD already has the service worker exposure set, so the generator script has nothing to contribute; the worker hosting is extension policy and stays here. The only upstream-facing item is a bug report if the ownerless-agent loop ever matters to them.
- **The generator script is a stopgap.** Ladybird 2026.50.0 still has the `TODO()` for the service worker exposure set; upstream HEAD has it. The patches will need rework when the pin moves, because upstream moved its service worker objects to Rust.
