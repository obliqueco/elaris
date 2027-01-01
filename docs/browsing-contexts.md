# Spaces and containers

A Space groups tabs. Its **profile** holds history, bookmarks, extensions,
settings and containers. A **container** holds logins, cookies, website storage
and cache. Regular windows share the list of Spaces and keep their own tabs and
folders.

To show container controls, turn on **Settings → Experimental → Containers**
for the current profile. The switch is off by default. Turning it off keeps
existing tabs and Spaces in their assigned containers. If any Spaces still use
named containers, choose **Move Back…** to return each Space to its profile’s
original container. This includes Spaces that aren’t open.

Save unfinished work before confirming. Eligible regular and pinned tabs reload
in every window and you may need to sign in again. Favourites keep their logins.
The named containers and their data stay saved. To use those logins again,
turn Containers on and choose the container for the Space.

## Choose what to share

In **New Space**, enter a name and choose an icon. By default the new Space uses
the current Space's profile and container.

- **Share Profile with…** selects an existing profile. Turn on **Separate Profile**
  to create a profile when you save the Space. You can still
  [share selected settings](configuration.md#share-settings).
- With Containers enabled, go to **Settings → General → Spaces** and open the
  Space’s actions menu. Choose **Container** to select which logins new tabs use.
  **No Container** uses the profile’s ordinary session. Choose **New Container…**
  to create a separate session, then select it from the same menu. Leave **Copy
  profile extensions** on to start with the profile’s enabled extensions. Each
  copy has separate data.

[Passkeys](passkeys.md#spaces-and-shared-credential-services) and system credentials
stay shared. Separate containers do not hide network activity. You can
[choose where extensions work](configuration.md#extensions-and-containers).

In **Edit Space**, open **More Space options** to reorder Spaces with the arrows
or change the profile or search engine. If the change affects open tabs,
choose **Leave them** to keep their current logins or **Reload open tabs** to
reopen eligible regular and pinned tabs in the new container. Save unfinished
work first. Reloading loses form contents and Back and Forward history. Staying
on a page that asks before closing cancels the edit. Favourites keep their
containers. If you chose **Leave them**, select the checked container again
in the Space’s **Container** menu to reload the remaining tabs later.

## Use a different container for one tab

Right-click a web tab or link and choose **Open in**, then a container. Elaris
opens a copy in the current Space. **No Container** uses the current profile's
ordinary session. Other profiles' ordinary sessions appear by profile name. The
original tab keeps its history and form contents. Choose **New Container…** to
create a container and open the copy there. For a blank tab, right-click the
sidebar and choose **New Tab in**, or right-click **New Tab** to see the choices
directly. Files and web addresses with embedded credentials omit these commands,
as do private and mini windows.

Links and popups use the container of the tab that opened them. **Move to
Space** moves the live tab without reloading it. When its container differs from
the Space's default, a colour fade and icon identify the container on the tab
even when Containers is off.
Hover over the tab for the name. To switch to the destination Space's container,
choose **Reload as** followed by its name. Save unfinished work first.

## Manage Spaces

Open **Settings → General → Spaces** to edit or delete a Space. Under [**Start in**](configuration.md#starting-space),
choose **Last used** or a Space. Its profile and container apply at startup and
in new regular windows. To open a particular Space once, choose
**Open in New Window** from its menu.

**Containers** lists named containers and each profile's ordinary session.
Editing an ordinary session changes the profile's name, colour or icon. Editing
a named container changes only that container. For a container that no Space
uses by default, choose **Make a Space** to create a Space that uses it.
**Delete…** asks before erasing data. The original container is protected. Close
tabs and finish downloads before erasing a container.

### Delete a Space

Keep at least one Space. If deleting the Space would leave its favourites nowhere
to appear, choose whether they move to a neighbouring Space or are removed.
Moved favourites reopen at their pinned pages and lose unsaved changes and tab
history. They use the new Space's logins, so you may need to sign in again.
If any favourite can't open there, the whole move stops. You can still cancel
or remove the favourites.

| Situation | What happens |
| --- | --- |
| Another Space uses the same container | Tabs move there and stay signed in. Nothing is erased. |
| Only this Space uses the container and Elaris can erase it | Its regular and pinned tabs close. **Erase site data** removes cookies, website storage and cache. Shared history and bookmarks stay. **Erase Space data** also removes the separate history, bookmarks, settings and downloads list. Downloaded files and passkeys stay. |
| Elaris must keep the container | Tabs move to a neighbouring Space and keep their containers. The original container is protected. A tab elsewhere, a favourite, a saved window, a download or other containers in the profile can also prevent erasure. |

Staying on a page that asks before closing cancels deletion. **Reopen Closed Tab**
cannot recover tabs that used erased data. If Elaris cannot start erasing the
data, the container stays in **Containers**. If it has already blocked access,
Elaris tells you it will finish erasing the files the next time it starts.

## Contributor reference

See [how Elaris stores containers](profiles-spaces-containers-plan.md) for the storage
keys and deletion checks. See [startup and restore](multi-window.md#startup-and-restore)
for missing data and older sessions.

### Verifying site containers

With the [bridge and helper processes](../bridge/README.md) built for testing,
run the probes separately so each process owns its Ladybird application:

```sh
export ELARIS_SESSION_PROBES=1 ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib"
cargo test --locked -p elaris --features ladybird-bridge --lib two_profiles_keep_native_website_data_apart_and_across_restarts
cargo test --locked -p elaris --features ladybird-bridge --bin elaris views_open_in_their_own_profiles_session_and_never_the_default
cargo test --locked -p elaris --features ladybird-bridge --bin elaris site_containers_keep_one_origins_sign_ins_storage_and_workers_apart
ctest --test-dir build/cpp-ladybird --output-on-failure -R 'elaris_ladybird_(download_smoke|session_tls)'
```

The library test checks partitioned cookies and HSTS in sibling containers and a
second profile. The browser test checks restored owners, shared settings and which
reloads reach the network.

The site container test opens two named containers of one profile and the ordinary
session on one loopback origin. Each signs in as someone else, then must keep its own
cookie on the network, local storage, IndexedDB, service worker and Cache Storage across
a restart. One container also closes and reopens while the browser runs. The test fails
if the engine has no service workers.

While the parent holds Default's file system lock, a fresh process can still see the
ordinary session's cookie and local storage. Its IndexedDB, service workers and Cache
Storage start empty and stay in memory. A site data clear must report failure in that
process, and its startup must leave the owner's session cookie intact. After the lock is
released, the next process opens Default, drops its last view and application without
waiting, then restarts the engine. It must see all three logins. A competing SQLite writer must
prevent both page-initiated deletion and a successful site data clear. The test closes
a tab holding a deleted cache while that writer is active. A trigger then forces deletion
of a named cache's items to fail and verifies the name survives. The test also blocks
removal of worker scripts and cached responses. Even after the rows are gone, a clear
must report failure until it can remove the files. The test restores access and checks
both directories are empty after retrying in the same process. A final restart verifies
both containers kept their data and the ordinary session is empty.

Each Cargo command must report `1 passed`: without `ELARIS_SESSION_PROBES=1` these tests
are not compiled, and Cargo succeeds having run none.

The C++ fixtures exercise native sessions directly for HTTP cookies, local storage,
IndexedDB, OPFS, Cache Storage and service worker registration, fetch and retirement.
A Rust type check cannot establish those results. Earlier measurements below apply
only to the named builds.

## Historical evidence at d43b0f6e (2026.50.2) and later milestones

The admission gates, window ownership rules and measurements below describe the builds
tested at each stage.

The original evidence below applies to Ladybird 2026.50.2. After the 2026.51.0 pin,
secure pages can register service workers. The native download smoke now exercises
registration and activation, an independent view in the same session, a second
session on the same origin with its own worker and Cache Storage, clean retirement,
restart, and a site-data clear scoped to one session that stays cleared after
another restart. It does not claim isolation for other worker APIs, third-party
origins, or every shutdown path.

## Original audit and trust boundaries

| Owner | Findings and constraints |
| --- | --- |
| src/runtime/storage/store.rs, elaris-core/paths, elaris-session | PROCESS_STORAGE caches the first open. Config watcher, history, bookmarks including favourites, Passport, downloads and ordinary window snapshots use one path set. Session restore, pins and internal pages assume one profile. Dev/release and explicit Ladybird roots can differ. Keep OS credentials, passkeys, autofill, site settings and internal page actions bound to the originating profile before enabling another. |
| src/engine/runtime, ladybird/bridge, bridge/src/bridge.cpp | One owner thread, Application, callback queue and view map. Events, prompts, popup adoption, cache reloads and sleeping state use tab/request IDs. Prepared loads compare session IDs. Discarded state previously used only tab ID. Downloads use application observers and native IDs split by privacy. Permission writes and clearing include default-session APIs. Private decisions overlay ordinary restrictions. |
| LibWebView/Application, BrowsingSession, IndexedDBRegistry | session_for_new_view selects default or weakly cached private. Default database setup and clearing are application-specific. Private gets distinct cookie, storage, HSTS, file system and blob stores. IndexedDB backends key by session ID (older private investigation predates this). Separate store objects alone do not prove disk separation or cleanup. |
| Application::create_web_content_client, RequestServerManager | WebContent launch, permission snapshot and network bindings receive a session. RequestServer instances match session and optionally site. Elaris carries private server retirement. Audit spare processes, redirects, speculative loads, worker launches and reconnect paths before admitting additional sessions. Require distinct cache roots and pools. |
| WorkerAgentManager | Shared-worker keys include session ID. BroadcastChannel fanout checks private mode. This cannot separate two ordinary identities or overlapping private generations. |

## Admission contract and PR sequence

1. Bind sleeping history and sessionStorage to the engine session. Keep existing regular/private loopback tests and reject mismatched restores before consuming state.
2. Adopt legacy paths in place as profile 1, container 1, Space 1. Use a typed lease per live view and inherit the opener lease. A Space selects a container and owns layout only. No process per Space. Private sessions share a generation until final release. Failed reset must block reuse. Never serialize temporary identities. Keep existing private history, restore, bookmark enrichment and download filters. Explicit saves remain user files.
3. Upstream prerequisite for additional identities: inject BrowsingSession through view construction, renderer selection and recovery, replace privacy-only worker IPC routing with sender-derived session IDs, extract per-session database/cache setup and clearing, scope permission defaults and download observers. Test two ordinary sessions concurrently before exposing registration. Preserve sandbox and site isolation. Share the event loop only with validated sender ownership.
4. Profiles milestone: replace process storage with profile-owned services, inject leases into window creation, internal pages, credential prompts, async jobs and restore. Allocate immutable numeric IDs transactionally. Resolve new data under profiles/ID/containers/ID and platform cache equivalents. Reject aliases and symlink ancestors. Tombstone before deletion, drain leases and remove only owned roots. Never recursively remove legacy roots. Test interruption, concurrent opens, restart and stale callbacks before profile switching.

Application owns platform preferences. Profile sets history, downloads and security defaults. Space owns appearance and tab organisation. Container and runtime restrictions may only tighten security. Ephemeral lifetime forbids persistent metadata regardless of preferences.

## Evidence still required

The loopback download smoke covers ordinary/private cookie, local and session storage, permissions, download and reset scenarios. It cannot establish multi-profile isolation. Require positive same-context controls alongside negative cross-context probes for partitioned cookies, IndexedDB restart and clear, OPFS, Cache Storage, service and shared workers, BroadcastChannel, blob URLs and shared storage. Treat unsupported APIs as unverified. Also gate on HTTP cache/auth, DNS, proxy, TLS resumption and client certificates, background traffic, crash cleanup, private favicon and temporary file audits. No memory-only claim. Measure cold startup, idle and loaded RSS, child counts, navigation and teardown with identical builds and fixtures on both platforms.

## Stage 2 host implementation and recovery

The engine thread serializes acquisition. Each Rust WebView owns a strong reference to an immutable ID, scoped to its Ladybird owner. The manager holds weak references. Popup adoption checks the owner and clones the source lease. An absent opener closes the request. The last private close triggers reset. A failed reset leaves an expired generation that must successfully reset before the next private acquisition. Native session IDs guard prepared loads and sleeping snapshots. Rust generation numbers are process-local and must never be serialized or used as native IPC credentials.

The first layout record reserves the existing platform paths, including explicit engine overrides. No extra directory tree is created. Startup publishes browsing-layout.toml with the private atomic create helper, then validates the winning bytes. There is no database move or conversion. Version 1 accepts only the canonical record. Restore the original record after corruption or use the compatible build for newer layouts. Storage failure withholds the engine and configuration paths. Both process singletons reject a second path set. This does not prevent two separate application launches from configuring the same engine override.

Remaining host work includes replacing privacy flags on queued browser commands with leases, binding all background work to generations and removing singletons before activating multiple profiles. Production does not expose arbitrary persistent registration, independent deletion or overlapping private generations. The profile and container IDs currently describe the reserved layout only.

### Local measurement

A macOS optimized Rust microbenchmark ran five batches of one million iterations with black-boxed results. Median times were 0.68 ms for a boolean control, 0.70 ms for repeated regular acquisition and release with an existing lease, and 17.0 ms for private generation creation, release and retirement with a no-op reset. These small loop timings are sensitive to compiler optimization and machine load during the concurrent native build. They exclude native startup, IO and teardown. See the native measurements below for the subsequent engine changes.

### Engine validation on macOS

With matching helpers rebuilt at d43b0f6e, CTest passed elaris_ladybird_smoke (4.41 s), elaris_ladybird_download_smoke (7.05 s) and elaris_ladybird_engine_features (0.90 s). These are test durations. The sleeping-tab probe rejected a private view with the same host ID and then successfully restored the ordinary view. The loopback IndexedDB probe observed an empty private store after an ordinary write, shared the private write with another private view, read the original ordinary value and found an empty store after reset. This covers the two existing modes only. Linux validation runs in the bridge workflow.

## Stage 3 native sessions

**Admission remains limited to controlled smoke builds.** Production still admits the original ordinary and private identities. The extra C ABI is compiled with ELARIS_BUILD_SMOKE_TESTS. The Rust probe additionally requires a test build and ELARIS_SESSION_PROBES=1. Do not enable additional identities for arbitrary browsing yet.

### Session ownership

* The bridge resolves the original two entry points to native sessions. ViewImplementation, HeadlessWebView, child frames, popups and picture-in-picture receive the session object. Only the default session may take the spare renderer. CanonicalNavigable already compares the session before process reuse. Page attachment checks exact session equality. The existing sandbox and origin checks remain in force.
* BroadcastChannel takes ownership from the sending WebContentClient or the worker's live weak session. Disconnected IPC endpoints are excluded. Native session equality is checked alongside the canonical storage key. Shared workers already include the session ID in their lookup. Worker quotas still use private mode, leaving possible resource contention.
* Session creation opens separate SQLite stores and uses Ladybird's exclusive OPFS lock. Secondary paths are derived from a numeric key below the explicit profile's data and cache roots. The default layout is unchanged. The bridge rejects duplicate active roots, symlinks, non-private root permissions, unexpected file types and hard-linked files. This assumes a trusted, private fixture tree. Path inspection does not protect against concurrent filesystem replacement or all mount aliases.
* RequestServerManager scopes connections by session and optional site. It rejects mismatched client bindings and retired sessions. Site cache directories use the existing keyed site digest under the session root. Secondary caches do not enter the default dormant cache list. Cache quota accounting and the site digest secret remain shared. Clearing targets one session's site data, cache clients and views. It also removes that session's site caches that no RequestServer uses any more, if they were used within the range, and only while the session's roots pass validation. Anything left behind makes the clear fail.
* Contexts records the stable container identity separately from the nonzero native ID. Registration follows successful creation. A WebView retains its lease through native destruction. Close refuses live views, retires network instances and pumps until the last content references drain. This matters because CookieJar and HSTSStore synchronize in their destructors. Destruction leaves the files intact. Stage 3B adds a separate clear barrier and post-close verification below.

### Test evidence

The macOS download smoke holds one loopback origin across six fresh engine processes. The seed process opens two persistent sessions and two views per identity. It checks different HTTP cookies, local storage and IndexedDB values, same-session BroadcastChannel delivery, independent SharedWorker connection counters, same-session cache hits with distinct HTTP response tokens and a blob URL readable only in the creating session. The next process checks persistence. The remaining processes exercise interrupted and live clearing, then verify both identities again. Tests check distinct Ladybird.db and FileSystem/Index.db files, refuse a symlink alias and reject duplicate and closed handles. The HTTP cache probe checks both reuse and restart.

The macOS Rust probe also passed with two concurrent native identities. Run it with a matching smoke build using the command below.

```sh
./elaris engine build --tests
ELARIS_SESSION_PROBES=1 ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib" \
  cargo test --locked --lib -p elaris --features ladybird-bridge native_session_leases
```

Rebuild all LibWebView objects when introducing a staged header. An incremental build retained an IndexedDBRegistry object compiled against the old BrowsingSession layout. The patch now appends fields to preserve existing offsets. A complete library rebuild restored the regular/private negative control. All patches apply to the unmodified pin. The session routing, construction, storage factory and retirement patches are candidates for upstreaming separately. Remove each when equivalent upstream behavior passes the same controls.

### Native performance on Apple Silicon

Three fresh-process runs with empty profiles used the same smoke bridge, a local HTTP storage fixture, 800 × 600 views and 500 ms settling time. The table shows medians of summed RSS from ps for the host and descendants. Shared pages can be counted more than once. The second session was added before closing one of the first session's views. This measures a headless native process tree, excluding Elaris UI. OS file caches were warm.

| State | Processes including host | Aggregate RSS (MiB) |
| --- | ---: | ---: |
| Idle | 4 | 100.8 |
| One tab | 7 | 236.6 |
| Two tabs in A | 7 | 238.4 |
| Two tabs in A and one in B | 10 | 355.3 |
| One tab each | 10 | 354.6 |
| Both sessions drained | 4 | 120.9 |

Median bridge initialization took 30.8 ms. Opening A took 6.5 ms and B took 6.7 ms. Navigation to the fixture title took 154 ms for A's first view, 168 ms for its second and 158 ms for B's first. Closing remaining views and draining both sessions took 13.0 ms. The second identity added three processes and about 116 MiB at equal tab count. These figures do not measure full cold desktop startup, Linux, or the change from a pre-patch browser build.

## Stage 3B production admission (historical)

**Closed.** The production bridge exposes default and private view creation. The single test admission path is `elaris_ladybird_test_open_session` in the separate `probes/libelaris_session_probes` library. Its entry points, including the child termination fixture, are excluded from the runtime bridge even when CMake builds smoke executables. Only Rust unit tests built with the probe switch link the probe library. The admission CTest checks runtime exports. A macOS desktop build with the switch set still linked the runtime bridge. This boundary assumes a trusted host and trusted binaries.

### Ownership and cleanup

| Operation | Implemented behavior and local macOS evidence | Remaining boundary |
| --- | --- | --- |
| Secondary downloads | A session owns its FileDownloader and SQLite DownloadStore. Response adoption and destination continuations retain the session or reject retirement. Rust keys active leases by native session and download ID. Two same-name transfers reached different paths. Cancelling A left B's completed file intact. Neither entered the default or private event stream. The Rust loopback test holds back the last three bytes, drops the initiating view, verifies that the lease prevents close, then completes the transfer and compares the saved bytes after close. | Pending fetches and running downloads block explicit close. Close retries failed saves and requires a committed download and request context for each paused transfer. Shutdown pauses resumable transfers, cancels the rest and retries each unsaved pause once. A failure produces a warning and shutdown continues. The whole-session clear used in tests blocks pending, running and paused transfers. Production clears data in place and leaves active transfers alone. Explicitly saved files belong to the user. The default and private streams still use Ladybird's existing downloader. Delayed destination prompts and interrupted shutdown need additional coverage. |
| Permissions | Each secondary uses its own Permissions.json, expiry scheduling and OS authorization observer. Replies check the prompt ID, originating view, live document and decision generation. Concurrent geolocation requests at one origin accepted different decisions after a wrong-view reply. Decisions survived restart and site data clearing. | The fixture uses a test location provider. Camera, microphone and notifications use the same question path. OS grants remain necessary. File pickers use their own document checks. Clipboard, real devices, passkeys and OS dialogs lack two-session coverage. Legacy bulk settings target the ordinary profile. Private decisions stay in the private manager and respect the site blocks of the profile it serves. |
| Delayed work | Bridge-wide IDs prevent an old dialog response resolving a replacement view at the same host tab ID. Renderer crash drops pending navigation descriptors, menus, find requests, source requests, dialogs, permissions and pickers. | Host queues, arbitrary authentication and long-lived worker races still require generation checks and coverage. |
| Recovery | Killing A's renderer and site RequestServer in turn required replacement child IDs, B's original child, correct redirect and worker cookies, local storage and IndexedDB values. Rust also checked the recovered view's original lease. | Controlled termination covers selected children. It does not exhaust crash timing, pending IPC or simultaneous failures. |

Ladybird normally removes partial files older than 24 hours by matching numeric IDs in a destination directory. Secondary partials use a nonnumeric ID component so the default sweep ignores them. Secondary downloaders never sweep shared directories. They clean up files tracked in their own records. The fixture ages an active partial and an unrelated file by 48 hours and verifies both survive another downloader starting. An unrecorded secondary partial may remain after an abrupt exit. Safe reclamation requires an ownership record, as age alone does not establish abandonment.

A loopback click opens a real window.open popup in A. B cannot adopt the pending request. A adopts it and reads its cookie, local storage and cloned session storage. After forced discard, a view with the same tab ID in B cannot consume the snapshot. A can wake it with the original cookie and local storage. Forced discard permits loss of session storage. Retirement drops matching history and Ladybird session storage snapshots, including on private reset. The test verifies a second snapshot is gone after clearing and reopening A.

### Clearing contract

The smoke API accepts one category per operation. It creates a pending directory under the secondary data root, blocks new views including popups and returns pending while existing views are held. The caller closes A's views and pumps the owner loop. The bridge retires A's RequestServers, waits for tracked children and strong session references, and consumes the old ID. Existing documents may still run before the barrier drains. Success requires a fresh native session for subsequent browsing.

* Site data invokes Ladybird's stores, releases them to flush writes and checks the closed SQLite files read-only for cookies, web storage, dynamic HSTS, IndexedDB metadata and records and OPFS entries. It also checks the OPFS files directory. Permission decisions and download history are separate.
* HTTP cache waits for the same barrier, removes only the generated secondary cache directory and verifies an empty replacement. The legacy profile tree is never a removal target. The loopback test requires a fresh HTTP response token in A, the original token in B and intact cookies and IndexedDB in A. Both cache tokens survived a fresh engine process.
* A competing category is rejected. Store, verification and marker errors fail the selected category. A surviving marker fences the next open until that category is retried. The restart fixture exits after fencing A, resumes in a new process, repeats a live clear and checks another restart. B navigates and writes IndexedDB while A is fenced.

This is a drain-and-reopen test protocol. It requires trusted private fixture directories. It does not prove durable recovery from power loss, secure erasure, safety against concurrent local directory replacement, or exhaustive cancellation of background writers. Production orchestration, worker and transaction stress tests, category-specific fault injection, private clearing and robust filesystem ownership remain gates.

### Network and worker boundaries

The clipboard belongs to the user. Application holds one clipboard item. WebContentPage checks user input for paste and routes document reads through the view, including an origin and previous-writer check. This does not provide a private clipboard.

The pinned RequestServer manager binds by session and site. The process owns its curl handles and resolver. Application request options still supply common environment proxy settings and PAC configuration. RequestServer's Rust dns.rs may delegate to the system resolver. OS caches, trust roots, client identities, outbound IP, proxy infrastructure and hardware are shared or externally controlled. TLS resumption, client certificates, proxy credentials, DNS behavior and speculative requests need controlled verification before offering per-session policy.

The HTTP/1.1 fixture returned the same connection token twice to A and a different repeated token to B. The fixture also checked for foreign session cookies on subsequent requests to either socket. An explicit Basic authorization header reached the fixture from A and was absent from B. A separate 401 challenge produced AbortError. These checks cover loopback HTTP only.

LibFetch Fetching.cpp aborts username/password prompts. Authentication entry creation, reuse and proxy authentication are unfinished. A successful explicit header test cannot establish separation of a future credential cache.

The loopback document in A lacked navigator.serviceWorker. Navigator.idl marks serviceWorker experimental. LibWeb/ServiceWorker/Job.cpp omits worker creation, rejects Run Service Worker and leaves unregistration unimplemented. Keep service workers disabled for additional identities until registration, control, storage, network routing, termination and clearing have positive controls. SharedWorker counters and dedicated worker fetches exercise different features.

### Threat model

| Threat | Boundary |
| --- | --- |
| Accidental cross-identity access | Immutable sessions, typed leases, per-session stores and scoped callbacks. Host storage remains process-global. |
| Malicious same-origin pages | Engine session checks supplement origin and partition checks. The tests cover the channels listed above. Shared external servers can correlate requests. |
| Compromised renderer | Sender-derived IPC ownership and existing sandboxing reduce authority. This work establishes no general containment guarantee against renderer compromise or a compromised browser process. |
| Stale IPC or callbacks | Retired senders, mismatched session bindings and stale request IDs are rejected on the covered paths. Untested queues remain a blocker. |
| Filesystem aliases and local users | Numeric roots, owner and link checks and OPFS locking reject common mistakes. A local user with direct access, mount manipulation or replacement during a check is outside this guarantee. |
| Shared OS services | GPU, OS services and network infrastructure can expose shared state or timing. Profiles and Containers provide neither network anonymity nor fingerprinting protection. |

### Desktop measurements on Apple Silicon

One exploratory series used the actual debug desktop application, a local HTTP fixture, isolated directories and two restored one-tab windows. A temporary instrumented build selected a secondary session for the second view and closed it after four seconds. This harness was excluded from the product. A CoreGraphics observer measured first visible window from launch. The first fresh-profile launch took 1,028 ms and a repeat took 184 ms. OS caches were uncontrolled. This measures process startup, with no claim of a cold OS cache.

| State | Processes | Sum RSS MiB | Sum physical footprint MiB | Launch to last fixture ready ms |
| --- | ---: | ---: | ---: | ---: |
| Idle, fresh | 4 | 264.8 | 118.0 | — |
| Idle, repeat | 4 | 260.2 | 119.9 | — |
| One loaded view | 6 | 415.7 | 298.7 | 538 |
| One loaded, second identity open without a view | 6 | 416.0 | 296.4 | 525 |
| Two loaded, one session | 6 | 410.7 | 338.2 | 520 |
| Two loaded, two sessions | 9 | 553.3 | 393.8 | 568 |
| After closing secondary view and draining session | 6 | 399.9 | 243.5 | — |

The process tree was sampled two seconds after visibility and again five seconds later for teardown. RSS from ps can double count shared pages. Footprint uses proc_pid_rusage for every sampled PID. In this run B opened in 1.32 ms and drained in 23.57 ms. Closing the unused session took 1.40 ms. The second active identity added three processes and 142.6 MiB summed RSS at equal view count. About 153 MiB RSS was reclaimed after closing B. The fixture's HTTP request to ready signal took 3–5 ms. This excludes navigation dispatch and connection setup. Fifteen requestAnimationFrame intervals took 245 ms with one session and 291 ms with two, with maxima of 17 and 39 ms respectively. Frame callbacks are a short responsiveness sample. They do not measure actual presentation latency. Repeat with a reproducible harness, presentation timestamps, Linux PSS and controlled cold starts before drawing performance conclusions.

## Stage 3C admission decision

**Closed.** This section supersedes earlier assessments. Since the Stage 4 closing assessment below the shipped library also contains the session calls, but a build-time switch that only the probe library sets keeps every one of them from opening a session. Neither a preference nor an environment variable can enable these identities in the installed app.

Review the stack from #503 and #504 through #507–#521 in numerical order, then #522. Main at `2c49b5355` is an ancestor. No parent approval can be inferred from a downstream green build. Keep the original commit ancestry when merging and retarget only the direct child after verifying its diff. The namespace protection in #520 remains useful with older binaries. The new downloader patch supersedes the remaining sweep in the current binary. There is no second engine implementation or change to the vendor pin.

### Evidence and blockers

Results describe local Apple Silicon runs. Linux results require the corresponding head workflow. “Verified” applies only to the behavior in that row. Every unresolved release blocker prevents admission. A missing platform run also blocks release independently. D denotes `elaris_ladybird_download_smoke`, T denotes `elaris_ladybird_session_tls` and R denotes the Rust `native_session_leases` tests.

| Behavior and boundary | Test | macOS | Linux | Classification and limits |
| --- | --- | --- | --- | --- |
| Shipped library exports no test hook, and its admission switch is off | elaris_ladybird_admission, elaris_ladybird_admission_exports_*, elaris_ladybird_admission_closed | Pass | Pass (arm64 local, x86_64 CI) | Verified for the tested binary. See the closing assessment. |
| Same-origin cookie, Web Storage, IndexedDB, dynamic HSTS, partitioned jar, OPFS filename, size and bytes survive restart separately | D seed/read/verify | Pass | Pending | Verified for fixture values. HSTS and partition keys use native store APIs, without testing HTTPS upgrades or third-party cookie policy. |
| Document Cache Storage put/match | D cache-storage fixture | Pass | Pending | Unresolved release blocker for broader semantics. LibWeb Bindings Rust cache_storage.rs keeps a map per CacheStorage. No cross-document persistence established. |
| BroadcastChannel, shared worker counter, blob access and dedicated worker network cookie and IndexedDB read after recovery | D peer controls and recovery | Pass | Pending | Verified for tested origins. Worker quotas remain shared by mode. |
| Site and HTTP cache clears, pending restart, live IndexedDB writer, B writes, failed commit and retry | D interrupt/resume/clear and finish_clear | Pass | Pending | Verified for these barriers. Failure fences were also checked with an untracked file in OPFS contents (`file system contents clear incomplete`, fence kept, B unaffected, retry succeeds) and a hard-linked cache file (`cannot fence session`, nothing changed, retry succeeds). Unresolved release blocker for mid-write process death inside SQLite, individual SQLite and IndexedDB store failures and exhaustive worker retirement. |
| Session directory lock, alias and replacement rejection, bounded layout marker read | D directory_probe and layout_adoption_retries_without_rewriting_legacy_files | Pass | Pending | Verified: every ancestor of a secondary root must belong to this user or root and be closed to group and other writers. A sticky directory others can write to is trusted only for an entry this user owns, so only the same user can rename or replace a root. A replaced cache root refuses new network children (D `replace` phase). The `replace-control` phase drops the guard and shows the same swap then loads and writes into the replacement, so the first phase fails because of the guard. Unresolved release blocker: SQLite journals, OPFS and a running network child still reopen by path, so a same-user replacement is detected only at the next guarded operation, not prevented |
| Popup ownership, late adoption rejection, sleep, renderer and site RequestServer replacement, active Rust leases | D and R | Pass | Pending | Verified for controlled interleavings. Rust tests pin that a reset closes the old view before its identity opens again and that page events from before a reset stay dropped until the matching barrier (`a_reset_closes_the_old_view_before_its_identity_opens_again`, `page_events_from_before_a_reset_wait_for_the_matching_barrier`). That is sufficient for the admitted identities. Lease-checked dispatch for several profiles stays a Stage 4 admission gate. |
| Geolocation decisions across restart, stale replies and private reset | D and smoke | Pass | Pending | File and colour pickers are per view and checked against the view's current request id. The paste path writes the shared application clipboard before pasting, which is operating-system state and not session state. Camera, microphone, geolocation and notifications share one view-bound prompt path carrying the document and decision generation, and every other permission name is refused at entry. Real-engine checks (D `permissions`): a bulk grant reaches only the ordinary session, secondary sessions still prompt, and a reply to a prompt from a replaced document is ignored while the new document's prompt stays pending. Physical camera and microphone devices were not exercised, so device enumeration and selection rely on the same path without a device test. `blocked_by_default` is bridge-wide and applies only to ordinary and private views, so a secondary session ignores it: Stage 4 admission gate. Clipboard read and write permissions are not offered. The clipboard is shared operating-system state and is not isolated |
| Same numeric download IDs, cancellation, aged unrelated file, paused B resumed after restart with exact bytes, lease after closing view | D and R | Pass | Pending | Host-started downloads (retry, Save Link As) carry no session binding: the bridge always starts them in the default ordinary session, and `Browser::start_download` refuses private windows (`private_windows_do_not_issue_ordinary_download_requests`). A save dialog answers in the window that opened it, so this is safe for the admitted identities. Admission gate: bind host-started downloads to the originating view's session before any secondary identity can open a save dialog. Unresolved release blocker for substituted partials, forced interruption and failed reopen |
| One private generation, denied overlap during drain, new generation empty, failed retirement retains fence | D and private_leases_require_successful_retirement | Pass | Pending | Verified for orderly retirement. Private partials now live in a per-generation directory (`PrivateDownloads/Private-<random>` under the profile cache), created 0700 below trusted ancestors and held under an exclusive lock for the generation's life. Reset cancels the downloads and removes the directory, and a leftover non-regular, hard-linked or foreign file keeps the reset open. A new process removes only directories whose lock nobody holds, whose name has the generation prefix and which this user owns. A held, foreign-named or symlinked entry survives (D recovery fixtures). Completion renames into place, or on EXDEV copies beside the destination under a hidden `.p` name, fsyncs and renames, so no half-copied file looks finished. Existing destination files are not replaced, and a refused destination fails the download (D `test_private_transfers`, cross-device through a disk image). No private URL or filename was found in profile files after the run. Real termination: child processes ended by SIGKILL during an active download, while the partial moved across filesystems, and with the generation live after completion. A new process then recovers the dead generation by its released lock, and a hidden copy left in the destination is reclaimed only when the generation's own journal lists that directory and the file is regular, unlinked, owned by this user and named with that generation's random name. User files with look-alike names survive (D `kill_probe`). The journal sits inside the generation and is deleted with it. A copy killed before its directory was journalled cannot be reclaimed and is preserved. Linux has not run these tests |
| HTTP reuse, redirects, explicit Authorization, worker requests and site reconnect | D | Pass | Pending | Verified within the fixture |
| TLS 1.3 connection and ticket reuse, no client key configured, shared environment proxy and 407 | T | Pass | Pending | Verified for this configuration. Unresolved release blocker for speculation, proxy bypass and resolver paths outside the fixture |
| Service worker execution and interactive HTTP auth | D service and auth-challenge | Absent / AbortError | Pending | Unsupported and safely unavailable in tested configuration. Revalidate on pin or feature changes. |
| Local administrator, arbitrary same-user modification, OS trust and resolver caches, anonymity and fingerprinting | Threat model above | Out of scope | Out of scope | Explicitly outside the supported threat model |
| Cross-platform checks, review, reproducible desktop performance | CI and session-desktop.py | Local evidence below | Pending | Unresolved release blocker |

### Stage 4 native session integration

Verified (probe builds on macOS; the Linux bridge job runs the same tests):

- Each profile and container opens a native session in `Identity-N` roots the profile owns, and
  website data stays apart across restarts
  (`two_profiles_keep_native_website_data_apart_and_across_restarts`).
- Every `Open` carries the context its view belongs to and that profile's lease. The host refuses an
  `Open` whose context is not its sender's, and the runtime reports an error rather than using
  another session or a view the tab already has in one (`engine::runtime::tests::two_profiles`).
- A session opened for another profile blocks every permission prompt until that profile's
  defaults arrive; each session keeps its own set (`download_smoke`, permissions phase). A private
  window blocks what its profile blocks, by default and for a site, and takes none of its grants
  and nothing of the default profile's.
- A profile's own list of site decisions replaces what its session's file kept each time the session
  opens, so a decision reset while the session was closed stays reset. A lasting answer to a page's
  prompt goes to the engine with the reply and holds the page's profile open, so its tab and window
  can close. The engine thread saves it to that profile once the page's document has taken the
  reply; a page that navigated or lost the frame that asked takes none, and nothing is saved. A
  decision for the site or a new default made before then stands instead, a reset included, as does
  any made later. A private session of the profile takes over a block at once.
- Autoplay, content blocking and browsing data clearing are session commands for any other
  profile. Autoplay and the Shields policy live on its `BrowsingSession` (`session-policies`
  patches). Clearing runs against that session only, with its views open: its cookies, storage,
  IndexedDB, HSTS, file system, HTTP cache and downloads, never another session's or the
  application's crash reports and history (`persistent-session` patch, `ClearBrowsingDataOptions::session`).
- Every session saves to its own profile's folder: host-started downloads, the ones a page starts
  and screenshots (`session-download-path` patch, `BrowsingSession::choose_download_path`). A
  private window saves to the folder of its profile. A session with no folder set uses the platform
  Downloads directory, never the default profile's choice.
- Other engine-wide commands (settings, permission defaults) are admitted only from
  the default profile's default container, so another profile cannot change what the default profile
  browses with
  (`only_the_engines_own_profile_changes_engine_wide_state`).

Blockers before Profiles can be admitted:

| Area | State |
|---|---|
| Autoplay, force-dark, content blocking | Per session. Each profile owns its [Shields](content-blocking.md) lists, subscriptions and rules. A private session inherits its profile's filters but has separate temporary pauses. The two-profile fixture checks opposing policies and per-view blocked request counts. |
| Downloads | Every update carries the context that started it and reaches only windows of that context. An action names the context of the window that sent it, which must be the one the transfer belongs to, and one the engine refuses is shown as failed. Host-started downloads (retry, Save Link As) start in the session of the window that asked and are refused in a private window. Destinations come from the session the transfer belongs to, including downloads an extension starts. Verified by `download_updates_reach_only_their_own_contexts_windows`, and the native `session_downloads` and `session_host_downloads` tests. |
| Private session | One native session, single owner. A second profile's private window is refused while another profile's private generation lives. |
| Lifecycle | Sessions open lazily through `bind`, and `retire_idle` closes the ones nothing uses. A close that outlasts its wait is remembered, and the next use of the context finishes it before opening afresh. A closed profile's storage worker keeps its services until the last queued write is done, so reopening the profile meanwhile gets the same storage back and the UI thread never waits for the disk. Profile deletion is refused while a lease is held, and one confirmed while those last writes run is carried out when they finish. |
| Restoration | A window's session records its profile and container (the default pair is left implicit). A session naming any other identity is refused whole, never restored into the default, and its file is kept. Spaces own no tab or engine state yet, so none is recorded. |
| Credentials, autofill, passkeys | Audited: requests and answers are bound to their view and profile (`prompt_replies_stay_with_the_profile_that_owns_the_view`). The OS keychain and Secret Service entries behind platform passkeys are shared by every profile, container and private window, so they are not isolated and stay a blocker for any isolation claim. See `passkeys.md`. |
| Linux | Native suites run on Linux arm64 locally (Docker) and on x86_64 in CI. See the closing assessment. |

### Stage 4 host ownership

Production admission stays closed: only the default profile opens, and no entry point creates another. The rows below are host-side evidence from Rust tests on macOS. Linux runs only in CI. None of them exercise a second native Ladybird session.

| Requirement | Test | Status and limits |
| --- | --- | --- |
| Registry: stable identities, transactional creation, interrupted creation and deletion, fenced deletion, damaged metadata, concurrent registries | `elaris_core::profiles::tests` (12) | Verified. Numbers are never reused. A lease is a shared lock, so deletion waits for every holder, in any process. Deletion never follows a symlink and never touches the legacy root. A damaged registry is an error and is left untouched. |
| Default profile keeps the legacy layout | `a_new_registry_holds_only_the_default_profile_at_its_legacy_paths`, `the_default_profile_and_its_legacy_files_are_never_deleted` | Verified. Other profiles own `profiles/<id>`. |
| No process-global profile storage, settings, permissions, downloads, bookmarks, Passport or window-session map | `profiles::tests`, `app::tests::profiles` | Verified for those services. They live in the profile's `ProfileShared`, held by each window through its `ProfileServices`. `PROCESS_STORAGE` is removed. |
| Same-profile windows follow shared settings and permissions; other profiles do not | `windows_of_one_profile_follow_its_settings`, `windows_of_another_profile_do_not_follow_them`, `permission_decisions_stay_inside_their_profile` | Verified. Synchronisation now runs in unit tests. |
| A profile's session file lists only its own windows | `a_profile_saves_only_its_own_windows` | Verified. The map was process-wide before, so a second profile's file would have listed the first's windows. |
| Tabs never move to a window of another profile | `tabs_never_move_to_a_window_of_another_profile` | Verified, with a negative control: the test fails without the check. The handoff is abandoned before any tab leaves the source. |
| Configuration reloads belong to one profile and survive another closing | `a_configuration_reload_belongs_to_one_profile_and_survives_another_closing` | Verified. There is no file watcher. Each profile's storage worker reloads its own file on request. |
| Engine commands are checked against the sending window's profile and mode before they are queued | `engine::ownership_tests` (3) | Verified for tab-keyed commands, including interleaved sends from two profiles, mode mismatch and reset. A view cannot open in a mode its window does not have. Global engine commands are unchecked. |

Still open and still blocking admission:

* **One engine, one profile directory.** Resolved in Stage 4: the runtime opens a profile's views in a native session in roots that profile owns (`two_profiles`).
* **Bridge-wide commands.** Resolved in Stage 4: autoplay, force-dark, content blocking, download directory, download prompts and permissions are session commands for any other profile. A profile's prompt preference applies to its named containers and private views. A Save dialog answers only the originating view’s request in the same engine generation.
* **Host downloads** start in the session of the window that asked (`session_host_downloads`).
* **Session restoration** records profile and container per window session and refuses a mismatch (`a_session_restores_only_into_the_identity_that_saved_it`). Private windows never save, and no runtime handle is serialised. A refused file is preserved byte for byte: the storage holds session writes for the rest of the process (`a_refused_session_file_survives_every_later_save`). Legacy sessions without an identity restore as the default profile's. Verified through real native sessions by `session_restoration`. **Outstanding:** Space identity is not recorded or restored, since no Space model owns tabs yet.
* **Credentials.** Prompt routing is audited and covered. Platform passkeys live in OS credential services shared by all profiles (`passkeys.md`) and must not be called isolated. Elaris has no password manager.
* The drift workflow against upstream master reports three Ladybird patches that no longer apply there. That does not affect the pinned revision.

### Stage 4 final remediation

Each row names the test that fails without the fix. Results are from macOS Apple Silicon probe builds unless stated.

| Boundary | Change | Evidence |
| --- | --- | --- |
| Tab ownership | A host `TabId` binds once, to the owner that names it. `Open` carries its context and lease, which must be that owner's, a popup joins only its opener's owner and a closed tab keeps its owner. | `an_open_carries_its_own_context_and_lease`, `a_forged_or_released_tab_cannot_open`, `popups_join_only_their_openers_owner` |
| Cache clearing | Reloading without cache clears the tab's own session cache. A private tab only bypasses cache. The dormant-cache probe checks files left on disk by a profile's exited network processes. | Native `session_cache_reload` over two profiles, a container, the default and the private session. Forcing the default session makes it fail. `session_dormant_cache_clear` was added but has not been run. |
| Command authority | Every command has a scope. Appearance is open. Clear on quit and diagnostics (processes) need the application handle. Default-session scope is for the default non-private owner. | `a_private_window_cannot_change_the_default_sessions_state`, `process_commands_need_the_applications_authority` |
| Download events | Updates and failures are tagged with the originating context and held for windows that do not match. Stale callbacks from retired sessions are dropped. A private transfer belongs to the profile whose private session ran it, and nothing more is reported of it once that profile's last private window closes. | Native `session_downloads` and `a_private_transfer_stays_with_the_profile_that_ran_it`, `forgotten_private_downloads_stay_gone_until_the_engine_answers`, `download_actions_stay_with_their_own_kind_of_window` |
| Task Manager | Listing carries each process's contexts. Ending a process re-reads the list and refuses a changed pid or the browser process. An ordinary handle is refused. | Native `session_processes`: ending one profile's renderer leaves the default's alone and the tab recovers in its own session. |
| Filesystem | Data directories are restricted on one open handle (`O_DIRECTORY|O_NOFOLLOW`, `fstat`, `fchmod` on that descriptor), so a swapped symlink cannot redirect the chmod. The original reports were not available, so this covers the two sites an audit found. Other candidates were reviewed and left as they are. | `restricting_a_directory_never_changes_what_a_symlink_points_at` |
| Probes | The session probes inspect the selected session's own root instead of a derived path. | `download_smoke` phase `outside-clear`. The old derivation fails it. |
| Restoration | Each profile restores its own tabs into its own native session with its own website storage. Another profile's, a deleted, an unknown or another container's session is refused whole and kept byte for byte. A legacy session restores as the default's. A private window saves nothing. | Native `session_restoration` |

### Stage 4 closing assessment

**Production admission stays closed.** The shipped library contains the session calls and refuses to open any session beyond the default profile's. The switch (`ELARIS_ADMIT_ADDITIONAL_PROFILES`) is a compile definition that only the `elaris_session_probes` target sets. No preference, environment variable or command line can change it. It is enforced where sessions are made, not in the interface:

| Path | Refusal | Test |
| --- | --- | --- |
| Bridge creation (`open_persistent_session`, before any root is touched) | `this build does not admit additional profiles` | `elaris_ladybird_admission_closed` links the shipped library, checks the switch, that a second profile's roots stay empty, that every session call refuses and that the default session still opens a view |
| Rust wrapper (`Ladybird::open_context`) | the same error | `production_admission_refuses_a_second_profile_and_keeps_the_default_session` |
| Runtime registration (`Runtime::bind`, before a lease is taken) | the same error, and the tab gets an error and no view | same test |
| Exports | the shipped library exports `elaris_ladybird_open_session_at` and `elaris_ladybird_additional_profiles_admitted` and no `elaris_ladybird_test_*` | `elaris_ladybird_admission`, `elaris_ladybird_admission_exports_*` |
| Release | the released engine runs the same checks in the release smoke test | `release.yml` |

Allowed creation exists only in the probe library, which the native suites use: `native_session_leases`, `two_profiles` (`views_open_in_their_own_profiles_session_and_never_the_default`, which includes restoration and host downloads) and the C++ `elaris_ladybird_download_smoke`.

Closed in this stage:

| Blocker | Change | Evidence |
| --- | --- | --- |
| Linux x86_64 crash | The Rust test binary bundles SQLite and Ladybird links its own. With probes the binary exported only the symbols the probe library referenced, so a database could be opened by one copy and used by the other (`sqlite3_mutex_enter` through a null mutex method in `Database::create`). Probe builds on Linux now export every `sqlite3_*` symbol, so every caller shares the binary's copy. | `native_session_leases` and the native `two_profiles` suite pass on x86_64. A build without probes exports none (`nm -D` counts 0 on arm64) and the bridge library references none, so the shipped binary has no mixed copies. Verified on arm64 with 287 exported symbols. An earlier attempt to hide the bundled copy (`--exclude-libs`) aborted with `free(): invalid size`, so it was not used. |
| Event ownership | `ContentBlockerRulesRejected` carries the context that produced it and is delivered only to windows of that context. The answer to a permission prompt is saved to the profile of the page that asked once the page has taken it, and a private window stores nothing. Shields updates name the sender's own context; snapshots require an owned tab. | `rejected_rules_reach_only_their_own_contexts_windows`, `a_prompt_answer_goes_to_its_pages_profile`, `a_prompt_answer_the_page_no_longer_takes_is_not_saved`, `a_prompt_answer_yields_to_a_reset_made_before_the_page_took_it`, `shields_commands_stay_in_their_own_context`, `a_private_window_stores_no_permission_choice` |
| Retained events | Updates held for windows that never poll are bounded: a download keeps its announcement and its newest report (each report is a whole snapshot), finished downloads are dropped first beyond 256 and running ones last, a private cancellation leaves only itself, and failures and rejected rulesets are capped at 32 per context with the newest kept. Held updates name a context and hold no lease, so closing a window frees its lease at once. | `what_is_held_for_a_window_that_never_polls_is_bounded`, `held_private_downloads_collapse_and_closed_windows_release_their_lease`, `progress_held_for_absent_windows_keeps_the_announcement_and_the_newest_report` |
| Host-started downloads | Retry and Save Link As start in the originating window's own session, never the default, and a private window starts nothing. | `session_host_downloads` over two profiles: each saves what its own server sends, where it chose, the other never lists it, a retry replaces the failed record, and a private window sends no request |
| Pending close | A session whose close outlasted its wait stayed registered while Ladybird was closing it, so a view for that context failed to open (seen on the slower x86_64 runner). The context now remembers the close and finishes it before it opens afresh. | `two_profiles` on x86_64 (run 49583831846) |
| Native session path | See the table above. | See above. |

Validation record. Validated head `8770f36a4`, which contains every Stage 4 change. Linux x86_64 is CI run 49583831846 and macOS is run 49583831751 (the macOS job was re-run once after the runner cancelled it before any step started). Arm64 Linux ran locally in Docker.

| Check | macOS arm64 (CI and local) | Linux arm64 (Docker, local) | Linux x86_64 (CI) |
| --- | --- | --- | --- |
| `elaris_ladybird_smoke`, `form_pickers` | Pass | Pass | Pass |
| `elaris_ladybird_session_tls` | Pass | Pass | Pass |
| `elaris_ladybird_download_smoke`, whose phase list includes interrupted SQLite writes (`crashwrite`, `recover`) | Pass | Pass | Pass |
| `elaris_ladybird_admission`, `_exports_*`, `_closed` | Pass | Pass | Pass |
| `native_session_leases` (2) | Pass | Pass | Pass |
| `two_profiles` native (2), including `session_host_downloads` and the pending-close fix | Pass | Pass | Pass |
| `production_admission` | Pass | Pass | Pass |
| Rust workspace suite (5708 in the main crate), clippy, `cargo fmt --check` | Pass (local) | | CI |
| Ladybird patches apply | Pass (23, local) | | |

**Stage 4 is complete.** The temporary crash backtrace step is removed. Production admission remains closed.

Not blockers, and not claimed to be isolated:

* **Space identity** is not persisted. No Space model owns tabs yet.
* **Service workers** are absent in this pin and unavailable, not isolated.
* **Per-session DNS, proxy and client certificate configuration** have no upstream support. A shared environment proxy applies to every session.
* **OS credential stores and platform passkeys** are shared by every profile, container and private window (`passkeys.md`).

Remaining filesystem sites, reviewed against the threat model (a malicious page or renderer, a stale or buggy host, another local user without write access to Elaris's directories; a same-user process that can already modify the data directories is out of scope):

| Site | What it does | Decision |
| --- | --- | --- |
| `ProfileRegistry::remove_root` and `owns_root` | Deletes a deleted profile's directory after reading a 16 byte owner marker with `symlink_metadata` and then `remove_dir_all`. | Left as it is. The directory sits in Elaris's own profile directory under a held exclusive lease. Replacing it between the check and the removal needs write access there, which is the out-of-scope attacker. `remove_dir_all` does not follow a symlink at the root and refuses an unmarked or replaced root before deleting. A swap would only make deletion fail. |
| `bookmarks` `replace.rs` compare-then-remove | After swapping the staged file with the destination, deletes the displaced entry only if its contents still equal the snapshot, else keeps it as a recovery copy. | Left as it is. This guards against another Elaris window or editor saving concurrently, not against hostile replacement. The only failure of a race is a recovery copy that is kept, never data loss, and it never recurses into the destination. |
| Passport recovery | Elaris hard-links an unreadable Passport to an unused recovery name before replacing the original. | If preservation fails, Elaris leaves the original untouched and disables Passport writes for the run. A page cannot reach this path. |

### Behaviour classes

* **Verified.** The rows above and the evidence table, within each row's stated limits.
* **Unsupported upstream.** Service workers and interactive HTTP authentication are absent. Client certificate selection, per-session DNS and proxy configuration, and scoped request ownership for downloads have no upstream support in this pin.
* **Shared operating-system services.** Platform passkeys, the system credential stores, the clipboard, the resolver and OS trust are shared by every profile, container and private window. They are not independently isolated and no claim is made that they are.
* **Threat model.** A same-user process that can modify the data directories, a local administrator, fingerprinting and anonymity are out of scope.

### Ownership audit

* **Open, navigate and restore.** Runtime::apply_tab_command dispatches by host TabId. The WebView retains its immutable lease. Adoption additionally requires the original request, live opener, identical native session and no pending clear. Discarded snapshots carry the native session. Renderer recovery keeps that view. Ordinary View, Close, ForgetSleep and delayed navigation commands have no independent context generation. Host reuse of a TabId with pending commands must be fenced before multi-profile dispatch.
* **Prompts and callbacks.** Permission, dialog and picker replies check pending requests on their originating view. Document checks and crash invalidation are described above. Host bulk permission settings still target the application service, as does the bridge's `elaris_ladybird_set_download_directory`. Never route secondary operations through those APIs: a session's folder is set with `elaris_ladybird_set_session_download_directory`, or `elaris_ladybird_set_private_download_directory` for the private session. The session observer keys secondary progress by native session and download ID. Explicit close refuses running transfers and unsaved pauses. Resume requires the original store. Legacy and private actions still require host-side prompt ownership tests.
* **Background work.** The native session selects renderer, worker clients, storage and RequestServer. Normal secondary close now retains directory locks until tracked network children exit and strong session references drain. Clear also fences admission and consumes the old handle. The failure test makes each pending directory nonempty after fencing. Removal fails, reopening stays fenced, and retry after removing the obstruction must succeed. The interrupt child calls _exit with a distinct status after fencing A while B is live. The parent requires that exact exit and restarts without running bridge destructors. The `crashwrite` and `recover` phases of D end the process inside an open write transaction on A's `Ladybird.db` (cache forced to spill, no commit) while B is live. The next start opens both, passes `PRAGMA integrity_check`, shows none of the interrupted rows and keeps A's and B's stored values. Power loss, torn writes below SQLite and interruption inside Ladybird's own writers remain untested.
* **Private reset.** Close private views first. Native reset returns pending until the prior weak session expires and tracked RequestServers exit. Rust pumps the owner loop with a bounded wait and preserves the generation fence on failure. Independent overlapping private generations are deliberately unavailable. Temporary OPFS contents can occupy disk under Ladybird's per-process temporary directory. Destruction and later dead-process cleanup are best effort. User-saved downloads remain.
* **Filesystem.** POSIX openat walks each component with O_NOFOLLOW and O_DIRECTORY. Separate 0700 secondary data and cache directories have advisory exclusive locks, owner/device/inode checks and link validation. Cache deletion uses held descriptors and unlinkat. It keeps the root and never traverses the legacy profile for removal. The migrator reads only the fixed V1 size, compares an opened file against both path observations on Unix and refuses aliases. The default layout stays in place. Locks require cooperating processes and local filesystem semantics. SQLite, OPFS and the network child still receive paths. A replacement during an internal open is outside the proof provided by preflight and postflight checks. macOS has no way to open a path relative to a directory descriptor for SQLite, so the boundary is the user account: ancestors must not be writable by anyone else, and `BrowsingSession::storage_guard` re-validates the roots before each RequestServer launch. A process running as the same user can already read every profile, so it is outside the isolation threat model.
* **Download cleanup.** Neither startup nor the first ordinary save sweeps a directory by filename or age. Invalid resume records no longer authorize deletion. Restoration requires a regular single-link sibling distinct from the final destination. A record and stat check cannot establish continuous inode ownership across restart. Leave untracked files alone until that can be proven.
* **Network.** T uses an ephemeral certificate passed only to test helpers, with normal verification and no system trust changes. Both sessions establish a fresh TLS connection, reuse one socket, force a reconnect and resume. The server requests an optional client certificate. No certificate was presented. RequestServer's Rust curl bindings expose no client identity selector in this pin. The separate no-forward HTTP proxy for identity.invalid verifies the same synthetic environment credential on both sessions, no origin Authorization, distinct cookies and one 407 per session. Application.cpp reads ProxyConfiguration from the environment and LibHTTP passes its userinfo to curl. The environment credential is shared application policy. This is inappropriate for profile-owned proxy secrets. No independent DNS or proxy configuration is offered.
* **Upstream changes.** Retire the downloader patch only when upstream supports scoped request ownership and record-based cleanup. Re-run D and T when changing the pin. Require same-session controls for registration, execution, termination and clearing before enabling service workers. Require separate challenge and cache tests before enabling authentication prompts or client certificate selection. Preserve process sandboxing.

### Reproducible desktop sample

Run `python3 benchmarks/scripts/session-desktop.py --runs 3` with the native test build and an interactive desktop. The script archives HEAD into a temporary directory, applies the instrumentation there and builds a separate release binary linked to the probe bridge. Never distribute this binary. The loopback fixture restores one active tab per window. Samples below used the desktop source at `5a90bb51f` with native probes at `ba935e8f0`, repeated with `--reuse` after builds finished. Fresh means an empty profile with uncontrolled OS caches. Warm reuses the idle profile. Memory includes helper processes three seconds after launch. Each entry is median (minimum–maximum) across three runs on Apple Silicon.

| Workload | Processes | RSS MiB | Physical footprint MiB | Launch to first draw ms |
| --- | ---: | ---: | ---: | ---: |
| Fresh idle | 4 | 227.8 (227.2–229.1) | 136.7 (129.2–181.1) | 174.3 (173.3–178.1) |
| Warm idle | 4 | 222.3 (222.2–222.4) | 135.1 (120.6–179.2) | 158.7 (148.9–164.0) |
| One | 6 | 395.3 (388.2–397.5) | 305.8 (303.9–310.9) | 176.0 (170.5–189.1) |
| One plus dormant B | 6 | 397.9 (384.1–398.3) | 312.4 (297.8–313.6) | 195.5 (180.6–203.6) |
| Two sharing | 6 | 382.1 (379.0–390.5) | 346.6 (258.4–361.8) | 177.0 (175.6–185.1) |
| Two independent | 9 | 529.9 (520.9–531.6) | 414.4 (316.8–424.4) | 182.5 (169.6–193.3) |

B opened in 3.74 ms (3.72–3.79) and drained in 21.45 ms (21.32–21.59). At seven seconds the tree returned to six processes and 380.7 MiB RSS (370.3–381.4). Dormant B closed in 3.06 ms (1.80–3.50). The active second identity adds independent child processes and about 148 MiB aggregate RSS versus sharing. RSS can double-count pages.

For one, shared and separate, the slowest request-to-ready interval per run was 2.42 (2.38–2.89), 5.30 (4.54–5.67) and 29.55 (29.39–29.88) ms respectively. This excludes dispatch and initial connection setup. Launch-to-ready medians were 499, 495 and 579 ms. The additional latency needs profiling before assigning a cause. Median p95 gaps between application draws were 17.60, 16.61 and 16.55 ms. Windows interleave and draw counts vary with occlusion. These are responsiveness samples, without physical display timestamps. Linux PSS support is in the sampler. No Linux desktop results are recorded.

### Final Stage 4 desktop sample

Reproduced after the remediation with `python3 benchmarks/scripts/session-desktop.py --runs 3`. The harness now builds a disposable `bench-session` profile (optimised, inheriting dev, because the build script refuses probe builds in the release profile) and opens its second profile through the engine's own path: registry, lease, `bind`, `retire_idle`. Apple Silicon, medians of three runs, three seconds after launch.

| Workload | Processes | RSS MiB | Footprint MiB | First draw ms | Session open ms | Retire ms | After retirement (procs / RSS MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Fresh idle | 4 | 230.6 | 138.8 | 175.3 | | | |
| Warm idle | 4 | 223.6 | 135.8 | 158.3 | | | |
| One | 6 | 387.9 | 233.0 | 186.8 | | | |
| One plus dormant profile | 6 | 389.6 | 303.9 | 195.9 | 18.0 | 0.0 | 6 / 378.6 |
| Two sharing | 6 | 392.4 | 364.3 | 184.8 | | | |
| Two profiles | 9 | 531.2 | 415.0 | 192.4 | 18.4 | 22.4 | 6 / 381.1 |
| Three containers | 12 | 674.1 | 522.4 | 198.0 | 3.9 (last) | 33.9 | 6 / 386.3 |

An active second session adds about three processes and 140 MiB RSS, and a dormant one adds no processes. Retiring returns the tree to six processes. Session open time is the `bind` call and, for three containers, only the last is recorded. No Linux numbers exist. Footprint varies between runs, so treat it as indicative.

### Release sequence

Keep the gate closed through review and platform validation. Once engine blockers are resolved, scope configuration, history, bookmarks, downloads, credentials, restore and internal page services to the owning profile. Validate that two concurrent profiles cannot redirect outstanding host operations before exposing any UI.
