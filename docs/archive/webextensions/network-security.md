# Extension network access

Extension pages and background workers can reach the network. This is how, and where it differs from Chromium.

## What the engine does

- **Cause of the old refusal.** The request server lets a client use only the network isolation keys the browser process registered for it. Documents and extension pages register their own site; a background worker, which runs in a fresh process, did not. `start_extension_worker` now registers the worker's extension origin, so the refusal ("not bound to the network isolation key") no longer happens.
- **Grants decide CORS, not the renderer.** The browser process holds each extension's granted hosts (the user's grants intersected with its `host_permissions`, `Grants::network_hosts`) and pushes them, with the extension's generation, only to the processes pinned to that extension. The engine's fetch treats a request whose origin is that extension and whose URL matches a granted host as CORS-exempt: no preflight, no `cors_check`, a basic (readable) response.
- **Everything else is ordinary CORS.** A host the extension was not granted is fetched as any cross-origin request. A content script stays under its page's origin and CORS; there is no global CORS switch.
- **Redirects.** The grant is evaluated for every hop and again for the response, so a redirect from a granted host to an ungranted one is held to CORS from that hop on.
- **Trust.** `elaris_ladybird_extension_set_host_access` is a browser-process call; the IPC to renderers is `[NotRouted]`, so a renderer cannot send it, and a process only accepts a table for the extension and generation it is pinned to. Patterns are bounded (4096 patterns of at most 2048 bytes).
- **Revocation.** Disabling, removing or updating an extension kills its pinned processes, which cancels the requests they had in flight (the engine test sees the server's connection abandoned). The table is forgotten with the extension.
- **Unchanged.** TLS verification, the cookie jar's isolation by network isolation key, and private browsing's separate session all sit below this layer and are not altered.

## Compared with Chromium

Chromium 159 (Chrome for Testing) was driven with the same probe (`tools/extension-compat/net_probe.py`, extension in `tools/extension-compat/net-probe/`) and the Elaris engine with `elaris_ladybird_extension_network`. A page and a worker of the extension were each checked.

| Behaviour | Chromium | Elaris | Same |
| --- | --- | --- | --- |
| Granted host, no CORS headers | readable | readable | yes |
| Host not granted, no CORS headers | blocked | blocked | yes |
| Host not granted, CORS headers | readable | readable | yes |
| Redirect from a granted host to one not granted | re-checked per hop | re-checked per hop | yes |
| Granted host, cookies, default credentials | sent and stored | **none sent, none stored** | **no** |
| `credentials: 'omit'` | none sent | none sent | yes |
| Cookie set on a host that was not granted, then sent back | not sent | not sent | yes |
| `Origin` set by a script in its request | **the script's value goes out** | the extension's own origin goes out | **no** |
| A website on the granted host sees a cookie the extension set | not compared | no | n/a |

Two differences were observed and are recorded, not designed:

- **No cookies on extension-origin requests.** Chromium treats a granted host as the extension's own site and shares the browser's jar with it. The engine here sends none; whether it also stores any is not checked (the test only observes that later requests carry no cookie, and locks that in so a change is noticed). That cannot leak between extensions or between an extension and a website, but an extension that relies on a site's session cookie from its worker will not work. Whether password managers need it is not yet known (the Bitwarden investigation will say); allowing it needs a per-extension decision about which jar, and private browsing keeping its own.
- **`Origin` is not scriptable.** The engine keeps it a forbidden header for extension requests, so a server can trust it more than it could in Chromium.

## Private browsing

An extension is in a private window only when the user allowed it (`allowed_in_private`). Its page there reads what the extension was granted, the grant being the extension's and not the session's, and nothing it sets reaches a normal session (tested: the private page's request is answered, and no cookie is sent or kept). A background worker always runs in the normal session.

## TLS

A grant lifts CORS and nothing else. An `https` host that the extension was granted, with a certificate that is not trusted (a self-signed one in the test), fails with a network error, and the server never sees a request (`The server's certificate is self-signed`).

## A hostile renderer

Everything in a renderer is untrusted, so the layers that do not depend on it:

| Attempt | Why it fails | Where tested |
| --- | --- | --- |
| A page or worker asks the browser for a grant | There is no renderer-to-browser message that carries one; the only message is browser-to-renderer and `[NotRouted]` | `tools/tests/test_extension_ipc.py` |
| The embedder sets a grant for an extension that was not registered, a generation it is not at, a revoked one, or a list that is not a list or is oversized | `elaris_ladybird_extension_set_host_access` checks against the browser's own records | `elaris_ladybird_extension_network` |
| A late grant message from before a revocation | the renderer's table ignores a generation older than what it holds or the revocation floor | same |
| Extension B uses what A was granted | grants go only to the processes pinned to A, and the table is keyed by the request's extension origin | same (`workerB`) |
| A script names `Origin: chrome-extension://zzz` | the request goes out with its true origin | same |
| A website, or an extension's content script in one, claims the grant | the exemption needs an extension origin; a content script's requests are the page's | same (`cs1`) |

The exemption from CORS is decided in the renderer that makes the request. A renderer that is fully compromised can skip CORS whatever the table says, as it can for any request in this engine; what it cannot do is bypass TLS or keep a request alive after the extension is revoked (its process is killed). It is not claimed to be limited to network identities the browser registered: the pinned request server still accepts renderer-supplied cross-site navigation isolation keys (upstream removes that only on master; see `docs/public-beta-readiness.md`), and what that allows for cookies is not tested here.

## Tests

`elaris_ladybird_extension_network` (C++) runs the same battery in an extension page and in its worker against a local server: reads, POST with headers and a body, redirects, streaming, abort and timeout, XMLHttpRequest, cookies, `Origin`, a private window, a self-signed HTTPS server (a `python3` process with the certificate in `bridge/tests/fixtures/tls`), a grant withdrawn while a request is in flight, malformed grants and patterns, and revocation cancelling a request. `ladybird_extension_network` runs the Rust controller's grants against the engine.

## Not verified

Linux results, a TLS failure inside a worker (the page is covered), and Chromium's behaviour in a private window.
