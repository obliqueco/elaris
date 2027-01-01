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

## Ladybird 2026.53.1

The default profile owns Ladybird's installed extensions. Ordinary Default tabs share the
engine's default session and registry, regardless of their Space. Only the default profile's
ordinary tabs can manage it: Elaris checks the manager tab's owner before showing cached
extensions or sending commands, since a native page has no Ladybird view to check.
`elaris_ladybird_create_default_private_view` allows extensions with an explicit private-window
grant. Named containers and other profiles run only the extensions set with
`elaris_ladybird_set_session_extensions`. Their private windows and `elaris_ladybird_create_private_view`
run none. Native messaging uses Ladybird's permission and host manifest checks. Elaris reserves
browser shortcuts before dispatching extension commands and uses new-tab overrides only for
ordinary tabs of a container the extension runs in.
An extension sidebar has its own view alongside the active page. It stays open across tab
switches and can be resized without adding a tab to the user's session.

`elaris_ladybird_watch_extension_windows` opts the browser into Ladybird's window model.
The host calls `elaris_ladybird_extension_windows_ready` after the initial window and each
restored window have reported all their containers or closed. Background queries wait for
that signal, with a ten-second limit in case a window never connects.
Elaris reports tab-strip order, selection, pinning, focus, bounds and privacy, including a
final report before closing the views. The bridge translates between Elaris tab IDs and
Ladybird view IDs. Window requests are delivered as application events and answered on
the engine thread after the UI reports the changes. Extension popouts use mini windows;
moving a live tab uses the same handoff as detaching a tab. The engine-features fixture
queries the current window, pins a tab and opens, resizes and removes a popup.

A window is reported once to each container it takes part in: the ordinary one while it uses the
default profile, and any other while it has a tab of that container and an extension is turned on
there. Tabs of other containers are reported as unnamed slots and never as the current tab, and
requests cannot name them. New windows and popouts open in the container of the extension that asked,
whichever space is on screen. An extension cannot close a window that also holds another container's
tabs, or one a tab is moving to or from. Requests that name a window no longer taking part are refused, as
is an ordinary popout when only private windows take part.

The build-tree `extension-registry` patch selects profile ownership in manual mode. The
`extension-sessions` and `extension-resources` patches restrict the manager, content scripts,
tab and navigation events, network observation and package access to the owning session.

The `extension-copies` patches run an extension in another persistent session. Ladybird's own path
for private windows shares one background page, one storage area and the default cookie jar with
them, so reusing it would carry data between containers. Each session instead loads its own copy from
the installed package, with its own background page, origin, storage, optional permissions, window
model and window IDs. `BrowsingSession::extension_realm()` names the session a copy belongs to, and
is zero for the default session and its private windows, which keep the installed instance. Only the
installed instance is listed, updated and removed. Calls and events of a copy are answered from its
own session. Copies cannot use browser-wide bookmarks, history, sessions, DNS, privacy or browser
settings. The `extension-copies-rust` patch stages LibWebView's Rust crate in the build tree so a
copy's load, permissions and unload cannot change which extension controls the browser's settings.
It binds a copy to the original ID and approved package digest, releases each container's window model
on close and uses Ladybird's installed-package parser to identify which copies to keep. Removal clears
the copy under its session's directory now or when the session next opens. An unreadable or damaged
package list skips cleanup. Drop these patches when Ladybird runs extensions per session.

Ladybird now captures the hosted extension at navigation start and checks that it is still loaded.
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

Elaris uses manual headless mode to drive Ladybird's event loop. The
[persistent-session patch](patches/persistent-session.patch) opens Default's origin
private file system first. Its exclusive lock lets the ordinary session persist
IndexedDB, service worker registrations and Cache Storage. A process that falls back
to a temporary file system keeps these stores in memory and cannot clear the owner's
site data or discard its session cookies. The lock leaves session recovery disabled.

Startup fails if Ladybird cannot remove orphaned cache items or read stored worker
and cache IDs, so it cannot reuse an ID belonging to another origin. Clearing these
stores stops at the first failure to avoid waiting for the SQLite busy timeout on
every entry. A clear deletes cache names and items together. If a page deletes a
cache it still holds open, the items remain available until the last handle closes.
Script and response files are removed after the database commits. If removal
fails, clearing site data checks the affected store against its current rows and
reports failure while unreferenced files remain. The same check runs at startup.
Remove these changes once Ladybird supports exclusive storage for embedded
browsers and reports failures loading or clearing these stores.

Elaris tells the engine whether it is restoring tabs when opening each persistent session.
On shutdown the bridge releases the disk-backed cookie jars before deferred session cleanup,
so even a restart within the 30-second write interval sees the latest cookies.
If a client still holds Default after the application shuts down, the bridge closes
its database and worker backends before releasing the file system lock. A worker
with a writable sync access handle can still write after IPC disconnects. Shutdown
waits up to 250 ms for all such writers together. Each remaining writer keeps the
profile locked until its pipe closes. Startup rechecks those pipes before acquiring
the lock in case the last writer closed while the event loop was stopped.
On a fresh start the cookie jar discards session cookies, not persistent cookies. The native
`cargo test --locked --features ladybird-bridge --test ladybird_forms` fixture uses a loopback
server to exercise HTTP authentication, datalist selection, links to selected text and both restart paths.
It also checks the Global Privacy Control signal after restart in ordinary and private views,
comparing page JavaScript with the headers on navigation, page fetch and dedicated worker fetch.

For **Copy Link to Highlight**, the [WebContent patch](patches/highlight-directives.patch)
records the history entry with the range. If that committed entry still matches the active
document, it restores the hidden directives on a copy of the URL for Ladybird's generator.
The generator replaces text directives and keeps the others. The page sees only the stripped
URL. Rebuild WebContent with the bridge and drop the patch once Ladybird passes the entry's
directives to its generator.

The bridge pairs the generated link with the menu before a native popup snapshots its rows.
If the URL is still pending after 100 ms or generation fails, the menu opens without that
command. Elaris rejects URLs with credentials and applies its usual tracking cleanup.
Link menus omit the selected text, so a separate range flag keeps **Copy** available
even when no highlight URL can be shared. **Copy** asks the page for the original
selection so line breaks and formatting survive.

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

## Page developer tools

Use **Developer → Developer Tools** (Command-Shift-I on macOS, Control-Shift-I on
Linux) or **Inspect Element** in the page menu. Command-Option-I also works on
macOS. For the Performance Inspector, use Command-Option-Shift-I on macOS or
Control-Alt-Shift-I on Linux. The dock belongs to the tab. Use
the crosshair to pick an element. Click a CSS declaration to draft an inline
override, or select an attribute to edit it. Press Enter or Apply to update
the live document. The Console and Sources → Snippet run JavaScript in that
page; only run code you trust. In the Console, Up and Down recall expressions
from the current log and return to your unfinished draft.

The phone button next to the crosshair toggles **Responsive mode**. It resizes
the live page in CSS pixels without reloading it. Start at 400 × 800, choose a
preset, drag an edge or the corner, or enter dimensions from 100 to 2048. Use
Up or Down in a dimension field for one-pixel steps, Shift for ten, and Escape
to cancel an edit or drag. Rotate swaps width and height.

The percentage menu sets preview zoom (Fit or a fixed scale) and device pixel
ratio (automatic, 1× or 2×). Preview zoom alone doesn't change media queries.
Responsive mode does not change the site's saved zoom, user agent or input
devices. The camera captures the viewport; the presets menu also offers a
full-page capture. Both appear in Downloads. Closing the dock restores the
normal viewport.

Network records while the dock is open, including while another panel is
selected. Reload to capture the page load. Filter by URL, method, initiator
or status. **Failed** limits results to network failures and HTTP errors
(400 and above). Select a request for headers, text payloads, response and
timing. Pause stops new recordings; in-flight requests can finish. The last
256 requests stay in memory across navigation until cleared or closed.
Text previews are limited to 32 KiB each. The bridge masks cookie,
authorization and X-API-Key headers, but URLs and bodies can contain private
data. Review them before sharing a capture.

`elaris_ladybird_devtools` sends the [typed commands](../src/engine_api/devtools.rs)
to `ViewImplementation` on the engine thread. Replies use `ELARIS_LADYBIRD_DEVTOOLS`;
the request ID identifies the inspected document so commands from before a navigation
cannot edit the next page. No remote debugging port is opened. Closing the dock
releases the callbacks, mutation listener and picker. The Shields picker needs
the same callbacks and is only available when the dock is closed.

The [invalidation patch](patches/devtools-invalidation.patch) lets Elements ask
WebContent for one change notification without serializing the mutated subtree.
The bridge rearms it when requesting the next snapshot, spacing automatic updates
from 400 ms to 2 s based on tree size. Switching panels or tabs stops the watch
until Elements is visible again. Console and Network still record in the
background without redrawing the dock. Standard Ladybird mutation listeners
still receive full records. Remove this patch when
upstream provides a lightweight one-shot DOM watch.

The [overlay patch](patches/devtools-overlay.patch) adds one opt-in layout query
to WebContent. It returns viewport geometry and accessibility data without changing
the inspected node on hover. This replaces the built-in debug label and highlight
for top-level elements. The [Rust bindings patch](patches/accessibility-rust.patch)
provides the computed role, accessible name and document selection operations that
moved out of Ladybird's C++ API. Remove these patches when Ladybird exposes
equivalent queries and selection controls.
After `./elaris engine build --tests`, use the Rust boundary environment below with
`cargo test --locked --features ladybird-bridge --test ladybird_devtools`.
Run `cargo test --locked --features ladybird-bridge --bin elaris live_responsive_viewport -- --ignored`
to verify CSS layout, media queries, pixel density and PNG dimensions against a live local page.

After a resize, Ladybird can still display an old frame or reuse a larger backing
store. The [save-session patch](patches/save-session.patch) only saves a bitmap
directly when both its frame and allocation match the viewport. Otherwise
WebContent paints the capture. The [viewport-screenshot patch](patches/viewport-screenshot.patch)
uses the viewport's device-pixel bounds for that paint, not the whole document.
Drop these bounds checks when upstream handles both capture paths.

## Reader View

The [WebContent patch](patches/reader-projection.patch) handles a reserved
`elaris:reader` reference with no node ID on Ladybird's tagged URL resolver.
This keeps the document base and article in one reply without sharing the
inspector's tree callback. Build the patched page process and the
[bridge](src/bridge/reader.inc) together. A bridge-only relink against a stock
page process cannot provide Reader View.

WebContent walks the top document's light DOM, skipping forms, editors, hidden
text and embedded documents. It sends structural tags, rendered text, image
descriptions, link destinations and ordered list numbering (start, reversed
and item values). The walk stops at 48 levels, 65,536 visited nodes or 1 MiB
of projected fields. The base URL is limited to 8 KiB and the
serialized reply to 4 MiB. Over-budget documents yield no partial article.

Site Controls and the page menu enable Reader only after a fresh projection
passes the article [extractor](../src/browser/reader/extract.rs). Link labels
count as linked text even when Reader rejects the destination. Live menus
opened during loading check when loading finishes. Native page menus snapshot
their rows once and wait at most 100 ms before showing Reader disabled.
The command rechecks the live document before showing it. A five-second timeout
allows a retry. A zero request ID cancels, and navigation invalidates pending
results. Reader View yields to DevTools and the Shields picker.

Elaris draws native text without running page code, loading markup, fetching
resources or saving a copy. The original page stays loaded behind the reader
and can still update. A primary click or keyboard activation follows HTTP(S)
links without credentials in the current tab. Reader ignores middle clicks on
links. PDFs use the separate PDF viewer.

With the Rust boundary environment below, run
`cargo test --locked --features ladybird-bridge --test ladybird_reader` for the
local fixture, including hidden content, relative links and the inspector handoff.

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

Elaris stages the pinned PDF.js distribution under `build/cpp-ladybird/elaris-pdfjs` before Ladybird
collects its resources. [viewer.css](pdf/viewer.css) and [viewer.mjs](pdf/viewer.mjs) extend the
upstream stylesheet and module in that build directory only. The viewer HTML, security policy,
Ladybird transport, PDF worker and download path stay upstream. The transport drops the filename a
site suggests in `Content-Disposition`, so `viewer.mjs` reads it from the same response. Run `./elaris build --ladybird`
after editing the viewer and reopen the PDF in a new tab. On a PDF.js upgrade, check the toolbar
IDs and editor events against the new distribution. Test page navigation, Fit to width, Find,
Markup and Save with the sidebar both open and closed.

The focused `elaris_ladybird_form_pickers` test loads a webpage and answers its picker requests through the bridge. It checks file contents, multiple files, color and date choices, grouped select options, disabled options, and cancellation. Run it with `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_form_pickers`. The pinned Ladybird revision accepts individual files and has no directory-upload request.

`elaris_ladybird_fullscreen` presses a key on a page that cancels it and toggles fullscreen, as a video player's shortcut does. It checks that the key enters, leaves and enters fullscreen again without a click, and on Linux that the bridge reports when the page has laid out.

## Passkeys

Ladybird runs WebAuthn ceremonies itself: platform passkeys, security keys over USB, and phones over a QR code and Bluetooth. It asks the host to show each step, and `src/passkey/passkey_prompter.cpp` turns those requests into the `ELARIS_LADYBIRD_PASSKEY` event (JSON, described in `src/passkey/passkey_prompter.h`) and the host's answers into the engine's callbacks. The Rust UI draws the steps in `src/ui/passkey_prompt/`. The `elaris_ladybird_passkey_prompter` test checks the step logic without a page: `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_passkey_prompter`. On macOS the Hub helper needs the Bluetooth entitlement and the app's `Info.plist` its usage description for the phone flow.

Ctrl+wheel goes to the page before site zoom. The [input](patches/ctrl-wheel.patch)
and [compositor](patches/ctrl-wheel-compositor.patch) patches reserve physical Control
for both precise and discrete wheels, including on macOS, so scrolling cannot run
ahead of a canvas listener. The [view patch](patches/ctrl-wheel-view.patch) leaves
uncancelled steps to Elaris's saved site zoom rather than zooming a second time.
Retire these patches when upstream supports host-controlled wheel defaults.
Run `cargo test --locked --features ladybird-bridge --bin elaris canvas_can_cancel_ctrl_wheel -- --ignored`
with the environment below to check both targets on a scrollable page.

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

The [Rust dependencies patch](patches/rust-dependencies.patch) updates the `2026.53.1` engine's
Rust dependencies without writing to the Ladybird checkout. CMake stages `Cargo.lock` and the
build and license modules together. The pinned Cargo uses `CARGO_RESOLVER_LOCKFILE_PATH` for
the engine workspace, including the content blocker. Builds use `--locked`.
After `./elaris cpp-configure`, audit the effective inputs from the repository root:

```sh
cargo audit -f build/cpp-ladybird/elaris-rust-dependencies/compiled/Cargo.lock
```

Recheck when updating Ladybird. Revisit the patch and its staging block once upstream includes `url` 2.5.9.

The staged Rust workspace includes the compositor, WebView and Web bindings. It defaults to
`cargo/elaris` in the CMake build tree so its build scripts can't overwrite files that Ladybird
tracks in `cargo/build`. CMake watches Rust test and example directories for additions and removals
without scheduling a reconfigure on every Ninja dry run. The Rust patches carry
Peek and wheel input, private permission blocks, passkey dismissal and active download paths across
the corresponding C++ interfaces.
Ladybird now packs small tiles into shared surfaces and preserves the newest pending frame size during a resize.

`./elaris engine build` applies the [native dependencies patch](patches/native-dependencies.patch)
to temporary copies of Ladybird's build scripts, manifests and ports. It updates dav1d,
FreeType, HarfBuzz, libdwarf, libvpx, D-Bus on Linux and Sparkle on macOS. Running `Meta/ladybird.py deps`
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

Elaris also applies [disable-reporting.patch](patches/disable-reporting.patch) to LibWebView. It keeps Ladybird's crash capture running but never keeps or submits crash reports, and it makes web-compatibility report submissions fail before any network request.

If reporting is enabled later, only engine crashes can be reported. `ElarisApplication` overrides `captures_browser_crashes()` to `false`, so the Elaris host process never installs Ladybird's browser crash handler. Engine processes (WebContent, RequestServer, ImageDecoder, Compositor, and the other helpers) still capture crashes. Hub, which is part of the engine, still captures its own.

The [Peek patch](patches/peek.patch) uses Ladybird's verified navigation for Peek, full windows and mini windows
(Cmd+Option-click on macOS or Ctrl+Alt-click on Linux). A new window adopts the prepared request in the source
session once its engine connects, preserving the initiating origin and referrer policy.

DOM activation and mouse dispatch share [one eligibility check](src/host_link.h) for clicks marked for Peek or a
full window. Only non-editable HTTP, HTTPS and file links that Ladybird's click lookup can reach qualify.
Downloads and SVG anchors keep their normal activation. A marked click on an SVG anchor inside an HTML link
follows only the SVG anchor. Clicking an SVG icon without its own anchor still opens the enclosing HTML link.

People choose the click that previews a link, so the patch names no key for it. The host decides from its settings and
sets `link_click` on the button release it sends: `LINK_PEEK` or `LINK_WINDOW`. The bridge adds a mark from
[link_click.h](src/link_click.h) to the event's modifiers, in a bit Ladybird leaves free, and the patch keeps it on the
DOM `click` event so the page does not follow the link as well. The compositor checks every mouse event on its way to
the page and drops its connection over an unknown modifier, so the [compositor patch](patches/peek-compositor.patch)
lets the two marks through on the release of the primary button. The page reads only the keys that were really held. A
changed setting applies from the next click because no page process stores it. Drop the marks if Ladybird lets a host
decide what a modified click on a link does.

The `session-policies`, `session-policies-view` and `session-policies-network` patches give a `BrowsingSession` its own autoplay settings, blocking policy and filter snapshot. `Application::apply_session_policies` updates only that session's live clients; newly launched clients receive the same snapshot. Elaris opts out of Ladybird's profile-wide list loading and updates. The `session-filter-loader` patch selects the session's matcher for navigations, service worker script and preload requests, extension identity requests and CSP directives in the UI process. Each loader retains its snapshot through in-flight work. The renderer still uses Ladybird's existing process-local matcher; a renderer belongs to only one session. `persistent-session` also lets `ClearBrowsingDataOptions` name one session, so `clear_browsing_data` clears that session's stores, request-server caches and downloads and never another's. A session whose `storage_guard` says the host no longer owns its directories is refused before anything is cleared. Drop each patch with the code that reads the new fields.

The [session-download-path patch](patches/session-download-path.patch) gives `BrowsingSession` two ways to choose a destination. `choose_download_path` handles automatic downloads and screenshots. Without it the session uses the default profile's folder, so the bridge sets it on every other session. An empty folder selects the platform Downloads directory.

For page downloads, `elaris_ladybird_set_download_prompt` enables `prompt_download_path` on the view's session. The [download-session patch](patches/download-session.patch) retains the original request and client, immutable bytes or service worker body while the host handles `ELARIS_LADYBIRD_DOWNLOAD_PROMPT`. Answer with `elaris_ladybird_reply_to_download` on the originating view and request ID. A null path or destroying that view cancels the pending save. Before closing a view for sleep, the engine checks `elaris_ladybird_has_download_prompt` on the callback thread so even a request still in transit keeps the view alive. Screenshots and direct starts with a destination skip the prompt. These patches change LibWebView headers; rebuild dependants and drop the hooks when Ladybird supports asynchronous per-session path selection.

The picker returns a path without a file identity. Page saves and direct transfers use Ladybird's exclusive rename and number collisions at completion. The [session-downloader patch](patches/session-downloader.patch) reserves active and paused transfers' final and temporary paths across sessions. Explicit close requires a committed download and request context for each paused transfer. The [save command](patches/session-download-save-rust.patch) retries failed writes from Ladybird's current transfer state. A failed retry keeps the session open. At shutdown, each secondary session retries the save once for every unsaved paused transfer that can resume after restart. A failure logs a warning and the session still retires. The whole-session clear used in tests refuses paused transfers. Production clears data in place and removes only inactive downloads when clearing download history.

The [Rust downloader patch](patches/session-downloads-rust.patch) keeps private partials in the locked session directory while validating extension subfolders against the original download root. Across filesystems it records the root for [crash recovery](src/private_downloads.h), copies to a hidden file there and publishes the completed file. If deleting a failed copy also fails, reset clears local partials and leaves the journal for the next startup. Unix recovery looks for the exact randomized staging name recorded before copying. If the directory’s device or inode changes, a missing copy leaves the record pending. For older records without a staging name, a changed device requires both the original inode and a staged file carrying the generation’s random token. Windows checks the drive’s volume serial number. Both readers accept older path-only records and keep unresolved records for the next startup. Sessions can share a Downloads folder, so restore discards stale replacement permissions and cleanup only removes a failed record's own partial. Drop this patch and the extra FFI field together when Ladybird supports separate private staging and session-aware cleanup.

The [private-session-blocks patch](patches/private-session-blocks.patch) gives a private session's `PermissionManager` a list of blocked sites to honor in place of the ordinary session's. Ladybird's private session inherits the blocks of `Application::default_session`, which is the default profile's, so another profile's private windows would follow the wrong profile. The bridge sets the list for those windows only, from their own profile's blocks and never its grants. The patch stands alone and changes `PermissionManager.h`, so applying it rebuilds everything that includes that header. Drop it when Ladybird lets a private session name the session it inherits from.

The [wheel-scroll-result patch](patches/wheel-scroll-result.patch) lets the host tell a wheel event that scrolled something sideways from one that did not. `LocalNavigable` counts the compositor's scroll offsets it adopts that moved a box along the x axis, and `EventLoop` finishes a wheel event the compositor scrolled with the new `EventResult::HandledScrolledHorizontally` when that count rose since the last wheel event. The bridge reports it as `WHEEL_RESULT` value 2 and Elaris keeps that gesture a scroll. The new value stays last in the enum: LibWeb's Rust code has its own `EventResult` and the two convert by value, so a value added earlier makes a key press the page cancelled read as dropped. Elastic overscroll moves no box, so it still allows a history swipe. Scrolling that another wheel event or a rendering update adopts in between can be counted for the neighbouring event.

The [application-restart patch](patches/application-restart.patch) drops macOS helper-process messages that a destroyed `Application` left queued. The bridge keeps one event loop for the thread's lifetime, so such a message would otherwise run against freed memory once the host starts Ladybird again. The [decoder restart patch](patches/decoder-restart.patch) uses a weak reference to the original default session to discard late video decoder replies before they can target a new process manager or call back into the old application. Remove it when Ladybird cancels these requests on shutdown.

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

The profile worker calls `elaris_ladybird_prepare_shields` to compile text or copy authenticated compiled bytes into an immutable file. This call needs no application or session. On the owner thread, `elaris_ladybird_set_prepared_shields` borrows the file for the matching source rules and installs the matcher before navigation. The worker also prepares private additions in memory. The text path handles failed preparation. Sessions with identical rules can share the same snapshot.

The worker atomically replaces `Shields/compiled` for an ordinary profile. A profile-local `Shields.key` authenticates the format, Ladybird revision, exact combined rules and compiled bytes with HMAC-SHA256. Only the private profile directory and its owner are trusted. Never pass bytes from a writable file directly to the matcher. The pinned adblock-rust skips FlatBuffer verification for same-version data. Missing, oversized, stale or unauthenticated entries are cache misses. Private-only workers never write either file.

With the Rust boundary environment above, run `cargo test --locked --features ladybird-bridge --bin elaris shields_first_load -- --ignored --nocapture` to check the first blocked navigation in two fresh processes and a rule change in the second.

- The `session-policies` patch uses Ladybird's `ContentBlocker::compile_rules`, read-only file helper and `set_content_blockers` IPC for each session. An empty snapshot clears the rules without creating a file.
- The [shields-repaint patch](patches/shields-repaint.patch) requests a frame for each page when the renderer invalidates its user styles. Without it, an idle page can keep showing the old filters until the next input. Remove the patch when Ladybird schedules that frame itself.
- A page process must not be able to change the file, since every other page reads it. On macOS it is an unlinked file whose only shared descriptor was opened for reading. On Linux it is a memory file sealed against writes and resizing. On Windows the bridge compiles the source rules into immutable shared memory and skips the Unix descriptor cache.

The `elaris_ladybird_engine_features` test compares an engine opened from a file with one compiled from the same rules, tries to write to the file and checks that a page gets, changes and loses its hiding rules. [Tab cost](../benchmarks/tab-cost.md) measures the effect.

The `shields-count` patches observe existing block notifications before Ladybird's
100-entry, unique host/type display cache. The navigation loader attributes a
blocked navigation to its view. `elaris_ladybird_shields_snapshot` reads this
counter and optionally enables a bounded host/type log outside private mode.
Remove these hooks when upstream provides per-navigation totals and equivalent
privacy controls. `elaris_ladybird_pick_element` uses the existing inspector's
one-shot node hit test and tree callback. It returns the selected ancestor path,
how many elements share each step's tag and classes, and whether `body` or `html`
keeps the page from scrolling. A pick inside a frame or a shadow tree returns the
top-level frame or host element. It times out rather than taking over an active picker.
`elaris_ladybird_preview_element` takes a preview ID and device coordinates at
depth −1, or a picked ancestor depth starting at zero. It shares the dock's
layout query and returns only top-level viewport bounds to Shields. At a picked
depth, a class mask adds the elements with the same tag and those classes, up to
200 outlines. An element in a frame is outlined as the frame. Engines without the query use the native highlight.
Depth −2 releases the callbacks and cancels pending work. Before saving,
`elaris_ladybird_recheck_element` reads the path of the same node in the same
document again. Rust checks the host, chooses the shortest selector from IDs,
classes and child positions and refuses selectors based on position alone. Ladybird serializes
the DOM before the bridge can limit its work. The ID scan stops at 100,000
elements or 500,000 child entries, and the selected path at 64 levels.
No script resources are loaded by the bridge.
