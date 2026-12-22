# `chrome.storage` compatibility

Status: **experimental** (milestone 6). `chrome.storage.local` and `chrome.storage.session` work against the real engine and a real on-disk store. Like the rest of the extension runtime they are not wired into the app UI.

There is no `chrome.storage.sync` and no `chrome.storage.managed`. Neither is faked: there is no account to sync with and no enterprise policy to read, so both stay `undefined`, as does every other namespace that is not implemented. An extension that reads `managed` (Bitwarden does, for its enterprise `environment` setting) gets a `TypeError` it can catch, not an empty answer that looks like a policy.

Where the code lives:

| Piece | Where |
| --- | --- |
| The store: areas, quotas, access levels, persistence | `crates/elaris-extensions/src/runtime/storage/mod.rs` |
| Its lifecycle (policy from grants, session ends, removal) | `crates/elaris-extensions/src/controller.rs` |
| The browser-process router that checks each call and fans out changes | `bridge/src/extensions/message_router.cpp` (`storage_request`) |
| The renderer binding: Chrome's value conversion, argument rules, errors | `bridge/src/extensions/chrome_api.cpp` |
| The host seam | `elaris_ladybird_set_extension_storage_handler` in `bridge/include/elaris_ladybird.h`, `Ladybird::set_extension_storage_handler` in Rust |

## Where the data is

The browser process owns it. A renderer holds no data: not a cache, not the last answer. Every call crosses to the browser process, which answers from the store.

```
content script / page / worker                      browser process                         host (Rust)
chrome.storage.local.set({k: 1})  ── request id ──▶  router: who is this context?
                                                      same extension, same generation?
                                                      size and JSON depth within limits?
                                                      trusted? (not a content script)
                                                                       ── JSON request ──▶  Storage::handle_json
                                                                       ◀── answer + changes
                                    ◀── onChanged ──  every other context of the extension
                                    ◀── response ──   the caller, after its own onChanged
```

- **Identity is the browser's.** The router takes the extension from the context record it made, never from the request. A request names a context id and a request id and nothing else; `trusted` is overwritten with what the browser knows (a content script is an untrusted context), so a renderer cannot claim to be trusted or to be another extension. A context of an older generation, of another process, or of another extension is refused.
- **Nothing in a renderer outlives it.** Contexts hold only the callbacks waiting for an answer.
- **The store is behind a C function pointer.** The engine does not know what a `Storage` is. The host answers `request JSON -> answer JSON`, so the engine can be moved or replaced without touching what an extension stored (see [upstream-adoption](upstream-adoption.md)).

## Where `chrome.storage` exists

| Context | `local` | `session` |
| --- | --- | --- |
| Extension page, background service worker | yes | yes |
| Content script (an *untrusted* context) | yes | only while the area's access level is `TRUSTED_AND_UNTRUSTED_CONTEXTS` |
| A website's own scripts | no `chrome` global at all | no |

A context has `chrome.storage` only if the user granted the extension `storage` (the controller passes the granted API names at registration). An extension that did not ask for it, or whose grant was withdrawn, sees `chrome.storage === undefined`, as in Chrome.

Access levels follow Chrome: `session` defaults to `TRUSTED_CONTEXTS`, `local` to `TRUSTED_AND_UNTRUSTED_CONTEXTS`; `setAccessLevel` works from trusted contexts only. The level is checked on every call and for every change that is fanned out, so a change to it applies to the contexts that exist already.

## API surface

| API | State | Notes |
| --- | --- | --- |
| `get(keys?)` | works | `null`/omitted: everything; string; array; object (defaults). Errors and `No matching signature.` as in Chrome |
| `getKeys()` | works | |
| `getBytesInUse(keys?)` | works | key length plus the compact JSON length of the value, as Chrome counts `local` |
| `set(items)` | works | values converted as Chrome's converter does (below) |
| `remove(keys)` | works | |
| `clear()` | works | |
| `setAccessLevel({accessLevel})` | works | trusted contexts only |
| `onChanged` on the area and on `chrome.storage` | works | `(changes)` and `(changes, areaName)`; fired before the callback of the write that caused it, in the writer too; nothing fires for a write that changes nothing |
| Callbacks and promises | works | `lastError` is set only during the callback; omitting the callback returns a promise |
| `QUOTA_BYTES` | works | 10 485 760 on both areas |
| `QUOTA_BYTES_PER_ITEM`, `MAX_ITEMS`, `MAX_WRITE_OPERATIONS_*` | unsupported | those belong to `sync` |
| `sync`, `managed` | unsupported | `undefined` |

### Value conversion

`set` does not use `JSON.stringify`. It follows Chrome's value converter, which the probe in `tools/extension-compat/storage-probe` showed: a value that cannot be stored (`undefined`, a function, a symbol, a BigInt, `NaN`, `Infinity`) is left out of an object and is `null` in an array; a cycle becomes `null` where it closes; getters run and `toJSON` does not; a `Date`, `Map`, `Set`, `RegExp` or `Error` is `{}`; a typed array or an `ArrayBuffer` is the error `Cannot serialize value to JSON`; an object nested 100 deep is stored empty.

### Quotas

| | `local` | `session` |
| --- | --- | --- |
| Limit | 10 MiB, or none with `unlimitedStorage` | 10 MiB |
| A write that would exceed it | fails whole: `Resource::kQuotaBytes quota exceeded` | fails whole: `Session storage quota bytes exceeded. Values were not stored.` |
| Exactly at the limit | stored | refused (Chrome's session check is `>=`) |

A failed write changes nothing and fires no event.

## Persistence

- `local` is `<root>/<id>/local.json`, the root being the host's choice, written to a temporary file, flushed, renamed over the old file, and the directory flushed. A crash leaves the old data or the new, never half of either. If the write fails, the change is undone in memory and the caller gets the error.
- A file that cannot be read as storage is renamed aside (`local.unreadable-<pid>`) rather than overwritten or deleted, and the extension starts empty. The user's data is not silently destroyed.
- An extension id that is not 32 letters `a`–`p` never becomes a path.
- `session` is in memory only. It survives the extension's worker restarting, because the store is the browser's and not the worker's, and it is cleared when the extension is unloaded (disabled, reloaded, updated, removed) or the browser exits. Chromium clears it on every unload too.
- Uninstalling removes the extension's directory and its policy. Disabling keeps `local`.

## Behaviour that differs from Chrome

- **Session byte accounting.** Chromium estimates the memory a session area uses (`getBytesInUse` of a 100-byte string is 112, and a small integer is 0). Elaris counts key and JSON bytes, as for `local`: 107, and 2 for `{"s":1}`. Quota enforcement uses the same count, so an extension near the 10 MiB limit sees it at a slightly different point.
- **Worker wake-up registrations are per browser session.** Chromium persists which events a worker registered, so a change wakes a worker even after a browser restart. Here the browser process remembers that the worker registered a `storage.onChanged` listener for as long as it runs; after a restart a worker is woken for a change only once it has run and listened again (it normally starts at launch).
- **Private windows share the store.** The store is per extension, not per window, so a context in a private window hears changes made elsewhere. Chrome's `split` incognito mode, which would separate them, is not offered.
- **No `sync` or `managed`** (above).

The 114 results of the Chromium 159 probe are in `tools/extension-compat/storage-probe/chromium-159.json`. `examples/ladybird_extension_storage.rs` runs the same worker in the engine and fails on any difference that is not listed with its reason, so a new divergence or a fixed one both show.

## Tests

| What | Where |
| --- | --- |
| The store: areas, quotas, errors, access, persistence, corruption, path safety | `crates/elaris-extensions/src/runtime/storage/mod.rs` |
| Policy and lifecycle | `crates/elaris-extensions/src/controller.rs` |
| Permission gate, untrusted callers, forged trust and context ids, malformed and over-deep requests, change fan-out and the closed-area gate, waking a sleeping worker, a stale generation | `bridge/tests/extension_messaging.cpp` |
| Same behaviour as Chromium, through the real engine and the real store | `examples/ladybird_extension_storage.rs` |

## Engine patches

`chrome.storage` adds messages to the patches the runtime already carries and no patch of its own: `extension-ipc` (the request, response and change messages), `extension-browser-process` and `extension-worker-host` (receiving a request and sending an answer), `extension-worlds` and `extension-workers` (delivering them in the renderer, and the granted APIs for a context). Their removal conditions are in [upstream-adoption](upstream-adoption.md); the binding itself (`chrome_api.cpp`) and the router are Elaris's own code and are not patches.
