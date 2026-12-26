# Ladybird bridge

Start with [development setup](../SETUP.md):

| Goal | Command |
| --- | --- |
| Prepare and open the full browser | `./elaris setup --run` |
| Prepare and open the UI without Ladybird | `./elaris setup --ui --run` |
| Build the native engine and bridge | `./elaris build --ladybird` |
| Run the full Linux fixture suite in Docker | `./elaris linux-test` |

The bridge is Elaris's C ABI over the pinned `vendor/ladybird` checkout. Ladybird stays the top-level
CMake project because its Rust rules use `CMAKE_SOURCE_DIR`; Elaris adds its bridge target after
Ladybird's libraries are declared. Patches are applied in the build tree, not to the source checkout.
Elaris leaves the spare WebContent process off to reduce idle memory. Turn on **Open new
tabs faster** in the default profile, or in any profile while profiles share Performance, but not in a
private window. `ELARIS_PREWARM_WEB_CONTENT=1` forces it on in development. Whoever turns it on, only
ordinary tabs in the default profile's own session use the spare process.

## Ladybird 2026.52.0

The default profile owns Ladybird's installed extensions. Ordinary Default tabs share the
engine's default session and registry, regardless of their Space. Only the default profile's
ordinary tabs can manage it: Elaris checks the manager tab's owner before showing cached
extensions or sending commands, since a native page has no Ladybird view to check.
`elaris_ladybird_create_default_private_view` allows extensions with an explicit private-window
grant. Named containers, other profiles, their private windows and `elaris_ladybird_create_private_view` stay
isolated. Native messaging uses Ladybird's permission and host manifest checks. Elaris reserves
browser shortcuts before dispatching extension commands and uses new-tab overrides only for
ordinary tabs of the default profile.
An extension sidebar has its own view alongside the active page. It stays open across tab
switches and can be resized without adding a tab to the user's session.

`elaris_ladybird_watch_extension_windows` opts the browser into Ladybird's window model.
Elaris reports tab-strip order, selection, pinning, focus, bounds and privacy, including a
final report before closing the views. The bridge translates between Elaris tab IDs and
Ladybird view IDs. Window requests are delivered as application events and answered on
the engine thread after the UI reports the changes. Extension popouts use mini windows;
moving a live tab uses the same handoff as detaching a tab. The engine-features fixture
queries the current window, pins a tab and opens, resizes and removes a popup.

Extensions run only in the default profile, so a window takes part only while it uses that
profile. Tabs of other profiles are reported as unnamed slots and never as the current tab,
and requests cannot name them. New windows and popouts open in the default profile, whichever
space is on screen. An extension cannot close a window that also holds another profile's tabs, or
one a tab is moving to or from. Requests that name a window no longer taking part are refused, as
is an ordinary popout when only private windows take part.

The build-tree `extension-registry` patch selects profile ownership in manual mode. The
`extension-sessions` and `extension-resources` patches restrict the manager, content scripts,
tab and navigation events, network observation and package access to the owning session.
The `extension-resources` patch also stops a navigation from asking a source page that lost its process, such as a
password manager's frame in a tab that just closed, whether it hosts an extension.
The extensions page is native (`elaris://extensions`) and drives the registry through
`elaris_ladybird_manage_extensions`; installs and reviews are only raised by that call.
For legacy packages without approval, the registry decides whether to offer review. It checks
the installed package again and requires explicit acceptance before it can run.
The host presents Ladybird's install and permission text as plain text. Toolbar actions use
load serials so a stale menu cannot remove a reloaded package. The engine-features test packs
a local extension, installs it, restores legacy metadata, declines then accepts review, restarts,
checks isolation, opens its popup and removes it.
The same test clicks a clipboard button in the popup and in an inline login picker, then checks
that both form fields receive the selected fixture login through extension messaging.
It also checks webpage `writeText()` and HTML `ClipboardItem` writes, form validation messages,
and the screen wake-lock callbacks Ladybird uses for video. Elaris forwards text, HTML and PNG
from focused, user-activated pages. For a file drag, enter and move supply one empty, unnamed
placeholder per path. Drop starts a fresh drag with only the files supplied at that point and
sends a move so the page can accept it. The test checks the placeholders, dropping after a
leave, changing files during a drag, and dragging text between elements within the page.
Elaris forwards plain text from a focused, user-activated extension document only when Ladybird
attributes the write to that extension's origin. The host treats these copies as sensitive, asks
clipboard managers not to retain them and clears them after one minute if unchanged. Background
scripts cannot overwrite the system clipboard, and the bridge does not grant new clipboard reads.
The `extension-frame-canvas` patch keeps the frames of an extension transparent over a page of another
color scheme: without it Ladybird paints an opaque backdrop behind the overlays a password manager injects.
Drop it once upstream stops giving those frames one.
Upstream now handles sandboxed extension resources and the accessibility selection IPC.
The remaining accessibility patch supports selection in documents outside editable controls.

Elaris tells the engine whether it is restoring tabs when opening each persistent session.
On shutdown the bridge releases the disk-backed cookie jars before deferred session cleanup,
so even a restart within the 30-second write interval sees the latest cookies.
On a fresh start the cookie jar discards session cookies, not persistent cookies. The native
`cargo test --locked --features ladybird-bridge --test ladybird_forms` fixture uses a loopback
server to exercise HTTP authentication, datalist selection and both restart paths.
It also checks the Global Privacy Control signal after restart in ordinary and private views,
comparing page JavaScript with the headers on navigation, page fetch and dedicated worker fetch.

The pinned engine exposes `globalPrivacyControl` on `Navigator` only. A dedicated worker
shares its page's loader settings, so enabling GPC adds `Sec-GPC: 1` to its script load
and fetches even though `navigator.globalPrivacyControl` is `undefined` in the worker.
Service workers and separately hosted shared workers do not inherit the page's loader
settings. A service worker forwarding `fetch(event.request)` can therefore omit `Sec-GPC`
even when the page reports `true`.

The runtime keeps a profile's session until its last download completion has reached Rust.
Retirement asks only that session's RequestServer children to quit gracefully. Closing the
control connection alone can leave a child waiting for another client after a renderer crash.
The bridge still waits for those children to exit before releasing or clearing the profile.

Elaris closes private views before reset. Its `private-request-servers` patch then disconnects
the retired session's clients. Ladybird's `request_server_client_sessions` test expects old
clients to remain connected for views that survive reset, so that assertion does not apply to
the patched engine. Use `elaris_ladybird_download_smoke` to check the private reset in Elaris.

## macOS media keys

Play/Pause targets the first playing view in creation order, even when another tab has focus.
After a key pauses a session, Play or Toggle resumes only that page's session. Same-document
history traversal preserves the target. Replacing the document, closing the view or a renderer
crash clears it. Ladybird dispatches the site's Media Session handlers
when present. Its default action remembers which elements it paused in the active document.

Ladybird's `ActiveMediaSessionTracker` admits audible media elements with a duration of at
least five seconds and excludes `MediaStream` sources. A shorter clip stays ineligible even
when it loops for longer than five seconds. Such a clip can light the tab's audio indicator
without being controllable through media keys.

The `elaris_media_keys_test` CTest exercises routing and Now Playing updates against Ladybird's
coordinator without a window. On macOS, also play two eligible tracks in tab A, pause one on
the page, then play and manually pause a track in tab B. With B focused, press Play/Pause
twice. Only A's playing track should pause and resume.

## Focused local C++ checks

On macOS, build the dependencies and tests through Elaris so the native library pins below apply:

```sh
./elaris engine build --tests
ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_smoke
```

`cpp-configure` alone selects the installed vcpkg triplet and Ladybird's pinned Rust toolchain; it does not update native dependencies. The smoke test needs Ladybird's resources and helper executables. CMake wires the helper runtime paths to the build libraries and the installed vcpkg libraries.

The smoke executable checks invalid arguments and a failed profile initialization, then creates three views in one application. Each view loads the deterministic `tests/smoke.html`, observes navigation, title, loading start/finish and ready-to-paint callbacks, pumps without blocking, resizes, waits with a timeout and until woken from another thread, and is closed and destroyed. It also destroys and reinitializes the application. The test verifies invalid dimensions and rejects a resize from a non-owner thread. CTest passes resource, profile and page paths to the executable.

The `elaris_ladybird_engine_features` test checks that the bundled site compatibility rules hide Ladybird from `cnn.com` while leaving `example.com` alone. It sets `XDG_DOWNLOAD_DIR` to a fresh folder in the test profile so Ladybird uses its default download path. It opens `tests/sample.pdf` there in the pdf.js viewer without a download, clicks Save after the first page renders and checks for the original and a byte-identical numbered copy. Run it with `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_engine_features`.

The focused `elaris_ladybird_form_pickers` test loads a webpage and answers its picker requests through the bridge. It checks file contents, multiple files, color and date choices, grouped select options, disabled options, and cancellation. Run it with `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_form_pickers`. The pinned Ladybird revision accepts individual files and has no directory-upload request.

`elaris_ladybird_fullscreen` presses a key on a page that cancels it and toggles fullscreen, as a video player's shortcut does. It checks that the key enters, leaves and enters fullscreen again without a click, and on Linux that the bridge reports when the page has laid out.

## Passkeys

Ladybird runs WebAuthn ceremonies itself: platform passkeys, security keys over USB, and phones over a QR code and Bluetooth. It asks the host to show each step, and `src/passkey/passkey_prompter.cpp` turns those requests into the `ELARIS_LADYBIRD_PASSKEY` event (JSON, described in `src/passkey/passkey_prompter.h`) and the host's answers into the engine's callbacks. The Rust UI draws the steps in `src/ui/passkey_prompt/`. The `elaris_ladybird_passkey_prompter` test checks the step logic without a page: `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_passkey_prompter`. On macOS the Hub helper needs the Bluetooth entitlement and the app's `Info.plist` its usage description for the phone flow.

## Rust boundary

The Rust wrapper and executable smoke example are behind the `ladybird-bridge` feature. After building the C++ bridge, link and run them on macOS with:

```sh
prefix="$PWD/vendor/ladybird/Build/release/vcpkg_installed/arm64-osx-dynamic"
ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib" \
DYLD_LIBRARY_PATH="$PWD/build/cpp-ladybird/lib:$prefix/lib" \
  cargo run --locked --features ladybird-bridge --example ladybird_smoke -- \
  "$PWD/vendor/ladybird/Base/res" \
  "$PWD/build/cpp-ladybird/elaris-rust-profile" \
  "$PWD/bridge/tests/smoke.html"
```

The C ABI unsafe code is isolated in `src/ladybird/bridge/`, with the raw declarations in `ffi.rs`. Its owner is neither `Send` nor `Sync`, views borrow that owner, and Rust callback panics are caught before returning through C. The example tests navigation/title/frame delivery, resize and an application reinitialization. Normal Cargo builds remain independent of the bridge.

The callback panic boundary regression test can be run with:

```sh
ELARIS_LADYBIRD_LIB_DIR="$PWD/build/cpp-ladybird/lib" \
DYLD_LIBRARY_PATH="$PWD/build/cpp-ladybird/lib:$prefix/lib" \
  cargo test --locked --features ladybird-bridge --lib \
  callback_panics_are_contained_at_the_ffi_boundary
```

## Linux verification in GitHub Actions

Run **Actions → Ladybird bridge (Linux) → Run workflow** and select the branch.
The [manual workflow](../.github/workflows/ladybird-bridge-linux.yml) uses the pinned Ladybird
submodule and Ladybird's Linux CI image. It checks the bridge, helpers, C++ and Rust smoke tests,
feature-enabled Clippy, and FFI cleanup under Xvfb with Mesa software rendering. It runs
clang-tidy on Elaris-owned C++ and uploads available diagnostics on failure. It is not a native
Linux desktop or GPU test.

For the hybrid GPU regression in [issue 720](https://github.com/obliqueco/elaris/issues/720), use a
Wayland session presenting on AMD with both AMD and NVIDIA Vulkan drivers visible. Start Elaris
without GPU overrides, open a WebGL page, and check `ps -C ladybird-gpu -o args=` for `--gpu-device`.
The device and driver UUIDs should match the AMD entry in `vulkaninfo --summary`, and the log should
not report `no supported DRM format modifiers for shared image`. The bridge resolves Wayland's DRM
node before probing Vulkan and passes that same identity to Ladybird's system probe and Compositor.

[Normal CI](../.github/workflows/ci.yml) formats Elaris-owned C++, and runs Rust formatting, check,
Clippy and tests without building Ladybird. The bridge workflows cache vcpkg, ccache and the tested
runtime with the headers and build rules needed to relink the bridge. Only main saves them; pull requests restore them.

A change limited to the smoke tests and fixtures listed in `TEST_ONLY` in
[release_engine.py](../tools/elaris_cli/release_engine.py) reuses that runtime. If only the contents of
`bridge.cpp` or its existing `.inc` files changed, [bridge_tests.py](../tools/elaris_cli/bridge_tests.py)
recompiles that source and relinks both the shipping and session-probe libraries before running any tests.
Linux also runs clang-tidy on the changed translation unit. Other native inputs, including headers, patches
and new files, require a full build. Reruns and manual runs bypass the runtime cache.

Every path builds the current smoke tests and fixtures. The macOS engine feature test is the only cached
test executable, and its sources are part of the cache key. Release engines use a separate exact key
that covers every test and bridge source.

## Runtime layout and previous checks

- macOS Apple Silicon: configured and compiled against Ladybird `644a06c792919bb565c5be0ca1f76de49fd60783`. The C++ smoke, form picker, and engine feature CTests passed.
- Linux (arm64, `./elaris linux-build` in the devcontainer on Apple Silicon): configure, compile, and all four `elaris_ladybird_*` CTest executables pass, as do feature-enabled Clippy, the Rust FFI tests and the Rust smoke example. That local check did not cover x86_64, a native desktop, or its GPU.
- Packaged runtime: the bridge picks Ladybird's helper directory at run time (beside the executable on macOS, or `libexec` under the prefix on Linux) and falls back to the build tree. Resources come from Ladybird's own layout unless `ELARIS_LADYBIRD_RESOURCE_DIR` or `resource_dir` overrides them.
- `cargo fmt --check`, `cargo check --locked`, `cargo clippy --locked -- -D warnings`, and `cargo test --locked` passed. Feature-enabled Rust check, Clippy and the callback-panic test passed. `clang-format` and the bridge's compiler warning-as-error build passed. `clang-tidy` is not installed in this environment, so static analysis with it remains unrun.
- Ladybird loads `WebCompat.json` and its pdf.js viewer while the application is created, from the `Ladybird.app` resources next to `WebContent`. `platform_init()` replaces the resource root the host passes in during `create()`, so the bridge's resource directory does not supply either of them. Both work from a build tree; a packaged build must keep that bundle layout, or change Ladybird's initialization.
- AppleClang needs one narrow warning exception for the statement-expression expansion inside Ladybird's `WEB_VIEW_APPLICATION` macro. No other Elaris C++ warnings were suppressed.

## Patch conflicts

`./elaris patches check` dry-runs every patch in `patches/` against the checkout and reports each as clean, fuzzy (applies with an offset; refresh it) or conflict. `./elaris engine build` runs it before configuring CMake, and the patch workflow also checks it. Before bumping the `vendor/ladybird` pin, check the target first:

```sh
./elaris patches check --upstream     # fetch and check upstream master
./elaris patches check --ref <commit> # a revision already fetched into vendor/ladybird
```

`./elaris patches refresh` regenerates every fuzzy patch against the checkout so it applies cleanly again; conflicts still need fixing by hand.

CMake also applies each `THEN` sequence to the same staged files, with fuzz disabled.
Run `./elaris cpp-configure` after refreshing patches: a patch can apply on its own but
depend on context that an earlier patch in the sequence changed.

The weekly `Ladybird patches` workflow runs the `--upstream` check so drift shows up before a bump.

The [Rust dependencies patch](patches/rust-dependencies.patch) updates the `2026.52.0` engine's
Rust dependencies without writing to the Ladybird checkout. CMake stages `Cargo.lock` and the
build and license modules together. The pinned Cargo uses `CARGO_RESOLVER_LOCKFILE_PATH` for
the engine workspace; the separate content blocker keeps its own lockfile. Builds use `--locked`.
After `./elaris cpp-configure`, audit the effective inputs from the repository root:

```sh
cargo audit -f build/cpp-ladybird/elaris-rust-dependencies/compiled/Cargo.lock
cargo audit -f bridge/content-blocker/Cargo.lock
```

Recheck both when updating Ladybird. Remove the patch and its staging block once the upstream
lockfile includes the fixed versions of `serde_json`, `url` and `curve25519-dalek` (via `dtls`).

The [compact tile surfaces patch](patches/compact-tile-surfaces.patch) builds `compositor_core`
from a staged Rust workspace, linking unchanged crates back to the pin. Partial tiles use the
smallest power-of-two surface that fits the painted area, its offset within the cell and the
sampling border. This keeps tiles ready for scrolling without allocating a full surface for
each narrow edge. Remove the patch and compositor staging when Ladybird sizes partial tiles
to their contents and accounts for their actual size in the spare pool.

`./elaris engine build` applies the [native dependencies patch](patches/native-dependencies.patch)
to temporary copies of Ladybird's build scripts, manifests and ports. It updates FreeType,
HarfBuzz, libdwarf, libvpx, D-Bus on Linux and Sparkle on macOS. Running `Meta/ladybird.py deps`
directly would install the upstream versions instead. Elaris's own macOS updater uses the
separately pinned [Sparkle SDK](../packaging/macos/sparkle.py).

The build also patches temporary copies of three ports from the pinned vcpkg registry:

- [Expat](vcpkg/expat.patch) uses a SHA-512 verified [upstream revision](https://github.com/libexpat/libexpat/commit/d2fde09e5503f8ff70750f92f37292be2748b15c) with fixes after 2.11.0.
- [PCRE2](vcpkg/pcre2.patch) uses [vcpkg's 10.50 update](https://github.com/microsoft/vcpkg/commit/a12ffa608788dcb9e27f89666f50e78dff2d9cb7) for Ladybird's Qt host, without the Windows-only patch.
- [SPIRV-Tools](vcpkg/spirv-tools.patch) carries [Khronos's constant folding fix](https://github.com/KhronosGroup/SPIRV-Tools/commit/9e470e2dd60ede8cbf2222cbe0e3a05e139ecf88) for the shader compiler used while building FFmpeg on Linux.

`patches check` covers the Ladybird inputs; the dependency build checks the registry patches.
Verify resolved sources in each installed port's `share/<port>/vcpkg.spdx.json`. Retire each
override when the pin includes its fixes, checking font rendering and the Qt build before
adopting new font library versions.

Elaris also applies [disable-reporting.patch](patches/disable-reporting.patch) to LibWebView. It keeps Ladybird's crash capture running but never keeps or submits crash reports, and it makes web-compatibility report submissions fail before any network request. The two switches are `reporting_enabled` in `ReportSubmission.cpp` and the `crash_report_sending()` getter in `Settings.h`.

If reporting is enabled later, only engine crashes can be reported. `ElarisApplication` overrides `captures_browser_crashes()` to `false`, so the Elaris host process never installs Ladybird's browser crash handler. Engine processes (WebContent, RequestServer, ImageDecoder, Compositor, and the other helpers) still capture crashes. Hub, which is part of the engine, still captures its own. Every report names `application` (`elaris`), `application_version` (from `Cargo.toml`) and `engine` (`ladybird`), next to the Ladybird build information. A future reporting backend can change the two switches and set `ReportSubmission::set_post_function` to its own transport.

The [Peek patch](patches/peek.patch) uses Ladybird's verified link callback for Shift-click (Peek)
and Cmd+Option-click on macOS or Ctrl+Alt-click on Linux (mini window)
on HTTP, HTTPS and file links. Normal links, downloads and other modifier combinations keep
their upstream activation paths.

The `session-policies`, `session-policies-view` and `session-policies-network` patches give a `BrowsingSession` its own autoplay settings, blocking policy and filter snapshot. `Application::apply_session_policies` updates only that session's live clients; newly launched clients receive the same snapshot. Elaris opts out of Ladybird's profile-wide list loading and updates. The `session-filter-loader` patch selects the session's matcher for navigations, service worker script and preload requests, extension identity requests and CSP directives in the UI process. Each loader retains its snapshot through in-flight work. The renderer still uses Ladybird's existing process-local matcher; a renderer belongs to only one session. `persistent-session` also lets `ClearBrowsingDataOptions` name one session, so `clear_browsing_data` clears that session's stores, request-server caches and downloads and never another's. A session whose `storage_guard` says the host no longer owns its directories is refused before anything is cleared. Drop each patch with the code that reads the new fields.

The [session-download-path patch](patches/session-download-path.patch) lets a `BrowsingSession` choose where it saves what nobody picked a path for, through `BrowsingSession::choose_download_path`. The `download-session` and `save-session` patches resolve page downloads and screenshots through the session they belong to, so both need this one. Without a choice a session uses `Application::default_path_for_downloaded_file`, which is the default profile's folder. The bridge therefore gives every other session a choice when it opens, and an empty one means the platform Downloads directory. It changes `BrowsingSession.h`, so applying it rebuilds LibWebView and everything that includes it. Drop it when Ladybird resolves download paths per session.

The [private-session-blocks patch](patches/private-session-blocks.patch) gives a private session's `PermissionManager` a list of blocked sites to honor in place of the ordinary session's. Ladybird's private session inherits the blocks of `Application::default_session`, which is the default profile's, so another profile's private windows would follow the wrong profile. The bridge sets the list for those windows only, from their own profile's blocks and never its grants. The patch stands alone and changes `PermissionManager.h`, so applying it rebuilds everything that includes that header. Drop it when Ladybird lets a private session name the session it inherits from.

The [wheel-scroll-result patch](patches/wheel-scroll-result.patch) lets the host tell a wheel event that scrolled something sideways from one that did not. `LocalNavigable` counts the compositor's scroll offsets it adopts that moved a box along the x axis, and `EventLoop` finishes a wheel event the compositor scrolled with the new `EventResult::HandledScrolledHorizontally` when that count rose since the last wheel event. The bridge reports it as `WHEEL_RESULT` value 2 and Elaris keeps that gesture a scroll. The new value stays last in the enum: LibWeb's Rust code has its own `EventResult` and the two convert by value, so a value added earlier makes a key press the page cancelled read as dropped. Elastic overscroll moves no box, so it still allows a history swipe. Scrolling that another wheel event or a rendering update adopts in between can be counted for the neighbouring event.

The [application-restart patch](patches/application-restart.patch) drops macOS helper-process messages that a destroyed `Application` left queued. The bridge keeps one event loop for the thread's lifetime, so such a message would otherwise run against freed memory once the host starts Ladybird again.

The [passkey-ceremony-succeeded patch](patches/passkey-ceremony-succeeded.patch) tells the host that a WebAuthn ceremony it showed gave the site its credential. Ladybird's `on_dismiss_passkey_prompt` says nothing about how a ceremony ended, so the prompt could not tell success from a timeout or a page that took its request back. `WebContentPage`'s two completion callbacks now call the new `ViewImplementation::on_passkey_ceremony_succeeded` before they dismiss the prompt, only for a result that is not an `AuthenticatorError` and only while the ceremony still asks the view's user. It changes the same files as the Peek patch, so `elaris_patch_ladybird(peek ... THEN passkey-ceremony-succeeded)` applies it to Peek's staged copies. An authenticator that answers dismisses its prompt a moment before this, on the same turn of the event loop, so `PasskeyPrompter` holds an engine dismissal until the next turn and ends the step as `succeeded` when the success comes first. `./elaris patches check` dry-runs each patch on its own against the checkout, so it does not check this one on top of Peek's; the build applies them in order and stops if that fails.

The patch helper supports both `Libraries/*` and `Services/WebContent/*` sources.

## Frames and threads

The CPU fallback copies frames as RGBA for the host to display. On macOS a host can instead let the Compositor show a view's frames itself (`elaris_ladybird_set_remote_layer`): it reports a CoreAnimation context ID in a `REMOTE_LAYER` event for the host to show with a `CALayerHost`, and `elaris_ladybird_request_snapshot` returns a scaled copy of the frame on display. A host can give Ladybird a thread of its own: `elaris_ladybird_wait` blocks that thread until Ladybird has work, and `elaris_ladybird_wake` interrupts it from any other thread. Elaris does this so the UI thread never waits on Ladybird; see [webview performance](../docs/performance/webview.md).

## Website permission verification

Serve the fixture on loopback so Ladybird considers it a secure context.

```sh
python3 -m http.server 41729 --bind 127.0.0.1 --directory bridge/tests
```

In a second terminal, set the bridge library paths as above and run:

```sh
ELARIS_TEST_LOCATION=1 cargo run --locked --features ladybird-bridge \
  --example ladybird_permissions -- "$PWD/vendor/ladybird/Base/res" \
  "$(mktemp -d)" http://127.0.0.1:41729/permissions.html
```

These switches, like the other `ELARIS_*` development and test variables, are read only in debug builds. A release build ignores them. The fixture selects a deterministic position source for the process. To check the
browser UI with an isolated profile, launch with `ELARIS_TEST_LOCATION=1`,
`ELARIS_DATA_DIR` set to a new absolute directory, and
`./elaris run http://127.0.0.1:41729/permissions.html`. Request location, allow
it, and repeat the request. Reset Location in site controls, request it again,
block it, and repeat the request. Reset again, request location, then follow
**Navigate away** while the prompt is open. The prompt should disappear and a
fresh request should ask again.

The microphone and notifications buttons use the real Web APIs. For a
microphone OS-denial check on macOS, deny Elaris access in System Settings,
reset the site's microphone override, and request it. Elaris should show a
system denial notice and keep the site override unset. Then set the site
override to Block and request again to check browser denial. Enable microphone
access in the system and allow the site to check the activity indicator and
**Stop microphone**. Notifications use Notification Center in the macOS app
bundle and the desktop notification daemon on the Linux session bus.

Set `ELARIS_TEST_CAMERA=1` for the example to also check the camera: a blocked
site gets `NotAllowedError`, and an unset one gets a `camera` prompt whose
denial the page accepts. It needs no camera hardware. Run it with a real camera and
allow the prompt by hand to check the picture and the tab's camera indicator.

Defaults can be edited in Elaris's `config.toml` using `ask` or `block`.
Elaris applies a blocked default in the bridge by refusing the prompt, so a
saved site decision still takes precedence, Ladybird's own settings and system
authorization still apply, and `navigator.permissions.query` reports `prompt`
for blocked-by-default sites.

```toml
[pages]
autoplay = "block-audio"   # allow, block-audio or block

[permission_defaults]
location = "ask"
microphone = "ask"
notifications = "block"

[permissions."https://example.com"]
notifications = "allow"
autoplay = "allow"
```

The same fixture server also serves `external.html` and `storage.html`. The example checks that an
unhandled page link does not raise a dialog, but opening it from the browser's context menu shows
the missing-handler notice. It also checks external link prompts on macOS and site data clearing.

## Elaris Shields

Call `elaris_ladybird_set_view_shields` on the owner thread before the first navigation. It applies to every view in that native session. Pass an enabled flag, a JSON array of disabled hosts and the combined UTF-8 rules. A null rules pointer retains the snapshot; an empty string clears it. Invalid hosts or a failed matcher build leave the old policy and snapshot in place. Send a full snapshot for each new private generation: its views share one session and resetting it discards the snapshot.

For ordinary profiles `elaris_ladybird_set_session_content_blocking` and `elaris_ladybird_set_session_shields_rules` can configure the policy and rules separately, even before creating a view. ID zero denotes the default session. Legacy list settings remain readable but do not start downloads or install rules. Elaris owns list updates and decides which snapshot to publish. Request matching uses Ladybird's adblock-rust implementation without a round trip to the host.

### YouTube player ads

YouTube can send ad placements and the requested video in the same response. Blocking that request would also block playback. The `shields-player` patch runs [a built-in filter](src/shields/YouTubeFilter.h) in the page before its first script, only on the listed HTTPS YouTube hosts when the document allows content blocking and the renderer has rules. Site exceptions and pauses take effect on reload.

The filter removes ad metadata from `ytInitialPlayerResponse` and from direct or nested `playerResponse` objects decoded by `JSON.parse` or `Response.json()` during navigation. It does not run code from subscriptions, change the media stream, or count removed fields as blocked requests. It cannot remove ads stitched into a video. The engine-features fixture checks host matching, both delivery paths and preservation of content and captions. Retire the patch if Ladybird exposes equivalent document-start filtering.

### Filter snapshots

The browser process compiles a session's rules once. Each page process then reads the compiled filters from one read-only file instead of parsing the lists and keeping its own engine. Sessions with the same rules share one snapshot.

- `bridge/content-blocker` wraps Ladybird's `libfetch_rust` and replaces its archive, because a Rust archive carries its own standard library and only one can be linked. Its build script compiles Ladybird's own `content_blocker.rs` with renamed C symbols and adds `src/snapshot.rs`, which writes and opens the file.
- `bridge/vendor/adblock.patch` lets an adblock-rust engine read its filters from memory it does not own. The filters are not verified when they are opened, so only a file that this build's browser process wrote may be used.
- The `filter-snapshots` patch gives `ContentBlocker` the two calls, and `filter-snapshots-renderer` adds the message that sends the file to a page process.
- A page process must not be able to change the file, since every other page reads it. On macOS it is an unlinked file whose only shared descriptor was opened for reading. On Linux it is a memory file sealed against writes and resizing.

The `elaris_ladybird_engine_features` test compares an engine opened from a file with one compiled from the same rules, tries to write to the file and checks that a page gets, changes and loses its hiding rules. [Tab cost](../benchmarks/tab-cost.md) measures the effect. When the pin moves to another adblock-rust release, run `scripts/vendor-adblock.sh` and match the version in `bridge/content-blocker/Cargo.toml`.

The `shields-count` patches observe existing block notifications before Ladybird's
100-entry, unique host/type display cache. The navigation loader attributes a
blocked navigation to its view. `elaris_ladybird_shields_snapshot` reads this
counter and optionally enables a bounded host/type log outside private mode.
Remove these hooks when upstream provides per-navigation totals and equivalent
privacy controls. `elaris_ladybird_pick_element` uses the existing inspector's
one-shot node hit test and tree callback. It returns only the selected ancestor
path, refuses private views and times out rather than taking over an active picker.
`elaris_ladybird_preview_element` uses device coordinates at depth −1 to highlight
the hovered node. A nonnegative depth highlights the picked node (0) or one of
its ancestors. Depth −2 cancels any outstanding pick and clears the highlight.
Only unique IDs from the top document are used as selector anchors.
No script resources are loaded by the bridge.
