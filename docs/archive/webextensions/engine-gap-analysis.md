# Engine gap analysis

Pinned engine: `vendor/ladybird` at 644a06c792919bb565c5be0ca1f76de49fd60783 (tag 2026.49.2).
All code paths below are relative to `vendor/ladybird/` unless shown as absolute. Source reading, done before the first implementation milestone; the "Since this analysis" section lists what that milestone changed.

Status legend: **reusable** = usable as is; **partial** = exists but needs extension; **missing** = not found by grep or code read.

## Summary

- Non-main worlds exist in the engine (`WrapperWorld::Type::Extension`), but no production code allocates an Extension world or a realm for one. Only tests do (`Tests/LibWeb/TestWrapperWorld.cpp:294`).
- The closest existing analog to an extension page is the **WebUI** path (`about:<host>` pages, dedicated process, `window.ladybird` channel). It is main-world, and its page set is a registry, not a scheme.
- Custom schemes have no registration point. `ResourceLoader` branches on `about`, `resource`, `file`, `http(s)` and rejects everything else. RequestServer accepts only `http(s)`.
- Service workers: the Web API and job machinery exist, but no ServiceWorker global scope is ever allocated and the worker IPC asserts that only Shared or Dedicated agents start.
- Content blocking (adblock-rust engine, network filtering and cosmetic CSS) is real and reusable. Full `webRequest`-style modify/redirect hooks are not present.
- BiDi preload scripts are implemented end to end (UI side stores, engine side runs at document-ready), but only in the main world; sandbox realms are an explicit FIXME. `webExtension.*` BiDi commands are name-only.
- Upstream issue #16223 (Support web extensions) is open. Merged PRs #17202, #17259, #17275, #17282 build non-main-world infrastructure. None of them creates an Extension world in production.

---

## 1. URL schemes, origins, resource loading, trust, storage

| Capability | Status | Evidence (path:symbol) |
|---|---|---|
| Special-scheme list (hard-coded) | partial | `Libraries/LibURL/URL.cpp:special_schemes` (ftp, file, http, https, ws, wss); `is_special_scheme`. Not data-driven. Non-special schemes get their own parse path via Rust (`URL::is_special()` at `Libraries/LibURL/URL.h:137`). |
| Tuple vs opaque origin | partial | `Libraries/LibURL/Origin.h` `OpaqueData::Type {Standard, File, SandboxedFile}`; `Origin::create_opaque`. `URL::origin()` (`Libraries/LibURL/URL.cpp:443-457`) delegates to `rust_url_origin`. Per WHATWG a non-special scheme yields an opaque origin; the Rust impl was not read. No "extension origin" type exists. |
| Site / partitioning key | partial | `Libraries/LibURL/Site.cpp:Site::serialize_for_partitioning` (file special-cased, opaque -> nothing). `Site::obtain` drives process and agent-cluster keys. |
| Resource loader scheme dispatch | partial (clean extension point) | `Libraries/LibWeb/Loader/ResourceLoader.cpp` ~L523-580: branches `about` (`handle_about_load_request`, L416), `resource` (L543), `file` (L559); everything not `http`/`https` ends at "Protocol not implemented: {}" (L578-580). A `chrome-extension`/`elaris-extension` branch would go beside these. |
| `about:` generated pages | reusable as template | `ResourceLoader::handle_about_load_request` (L416) serves bytes from `resource://ladybird/about-pages/<path>.html` with a fixed `text/html` header. |
| Fetch scheme handling | partial | `Libraries/LibWeb/Fetch/Fetching/AgentFetching.cpp:247-259` (`blob:` resolved at fetch start; `is_http_or_https_scheme` gates the preload path). Non-HTTP schemes go to ResourceLoader; no per-scheme fetch registry. |
| RequestServer scheme gate | missing for custom schemes | `Services/RequestServer/ConnectionFromClient.cpp:271-274` `is_supported_protocol_name` = http/https only; `is_fetchable_url` L276-284. Extension resources must be served in-process (WebContent/UI), never via RequestServer. |
| Blob URL store | reusable | `Libraries/LibWeb/FileAPI/BlobURLStore.cpp`; `Libraries/LibURL/BlobURLEntry.h`. Pattern for an in-memory resource store keyed by URL. |
| Secure contexts | partial | `Libraries/LibWebCommon/SecureContexts/AbstractOperations.cpp`: `is_origin_potentially_trustworthy` trusts `file` and `resource` schemes (~L40-48); step 8 ("configured as trustworthy") is a comment only, not implemented. `is_url_potentially_trustworthy` special-cases `about:blank`, `about:srcdoc`, and `URL::is_webui_url` (~L60-66). An extension scheme would be NotTrustworthy by default and needs a small patch. |
| Mixed content | reusable | `Libraries/LibWeb/MixedContent/SettingsObject.cpp` (`Prohibits Mixed Security Contexts` via `is_origin_potentially_trustworthy`). |
| CSP | partial | `Libraries/LibWeb/ContentSecurityPolicy/*` (`Violation.cpp`, `BlockingAlgorithms.cpp`, `Directives/*`). No manifest- or extension-sourced policy source found. |
| Cookies (partition context) | partial | `Libraries/LibHTTP/Cookie/Cookie.h:72-76` `PartitionContext {top_level_site, has_cross_site_ancestor}`; `Cookie::partition_key`. `Libraries/LibWebView/CookieJar.cpp:53` compares `URL::Site::serialize_for_partitioning`. An extension scheme's cookies would be keyed by its site; not tested. |
| Storage key | partial | `Libraries/LibWebCommon/StorageAPI/StorageKey.h:20-24`: origin only; comment says "expected to change; see Client-Side Storage Partitioning". No top-level partition. |
| Internal URL list | partial | `Libraries/LibURL/InternalURLs.h` `ENUMERATE_INTERNAL_URLS` (bookmarks, downloads, history, newtab, settings, version, welcome) and `is_webui_url`. Compile-time list; not extensible at runtime. |
| WebUI page registry | reusable | `Libraries/LibWebView/WebUI.h:33-49` (`PageType`, `Page{host,...}`, `page_for_host`, `add_application_page`); `Libraries/LibWebView/WebUI.cpp:68` `add_application_page`. `Libraries/LibWebView/CanonicalDocument.cpp:44-49`: `about:<host>` URLs resolve to a WebUI host. |
| WebUI registration from app | reusable | `Services/Hub/HubServer.ipc` `add_web_ui_page(String host, String title)`; `Services/Hub/ConnectionFromUI.cpp:605` forwards to `WebView::WebUI::add_application_page`. Also `send_web_ui_message`, `web_ui_consume_user_activation`. |
| WebUI page -> JS channel | partial (main world) | `Services/WebContent/WebUIConnection.cpp:43-60`: the constructor defines `window.ladybird` on the realm with `host_defined_wrapper_world(realm)`, i.e. the **main** world. `WebUIServer.ipc` (`send_message`) and `WebUIClient.ipc` (`received_message`). Extension pages must not reuse this channel as isolation. |

**Implication for Elaris.** A custom scheme is feasible but needs four touch points: (a) a `ResourceLoader` branch that serves in-process from an extension registry; (b) an origin decision for the scheme (opaque per WHATWG, or a tuple origin with a new `OpaqueData` or special-scheme entry); (c) a secure-context exemption in `AbstractOperations.cpp`; (d) a per-extension resource store analogous to `WebUI::page_for_host`. Keep RequestServer out of it. The WebUI pattern (dedicated process, host-keyed registry) is the right template; the `window.ladybird` channel is not, since it is main-world.

---

## 2. WebContent processes, IPC validation, sandboxing, process model

| Capability | Status | Evidence (path:symbol) |
|---|---|---|
| Process type enum | reusable | `Libraries/LibWebView/ProcessType.h:13-25` (Browser, UI, Hub, Compositor, WebContent, RequestServer, ImageDecoder, MediaServer, AudioServer, CameraServer, VideoDecoderServer, WebRTCClient). No extension-host type. Adding one touches `Libraries/LibWebView/ProcessManager.cpp` (`ProcessType::WebContent` cases at ~L27, ~L59). |
| WebContent entry and sandbox | reusable | `Services/WebContent/main.cpp:308-309`: `RendererSandbox::apply_sandbox(mach_server_name)` unless `--disable-sandbox`. `Services/RendererSandboxLinux.cpp:apply_sandbox` (seccomp via `Libraries/LibSandbox/Seccomp.cpp`); `Services/RendererSandboxMacOS.cpp` (Seatbelt; profile rules not inspected); `Libraries/LibSandbox/Sandbox.cpp`. |
| WebContent IPC surface | reusable | `Services/WebContent/WebContentServer.ipc`: `connect_to_web_ui(PageId, handle)`, `connect_to_request_server(handle, client_id, top_level_site)`, `set_site_compatibility_data`, `set_permission_snapshot`, `run_webdriver_bidi_command`, `set_webdriver_bidi_session_state`. Routed by `Web::PageId`. |
| UI-side validation of WebContent messages | reusable | `Libraries/LibWebView/WebContentClient.cpp:584-589` `may_act_for_page` (page ID must be one handed to this connection, closed pages included); L591 `may_act_for_storage_area`; `hosted_navigable(CrossProcessId)`. Messages in `Services/WebContent/WebContentClient.ipc` are routed by PageId. |
| Hosted-document bookkeeping | reusable | `Libraries/LibWebView/WebContentClient.h:150-160`: `has_hosted_local_file_content`, `hosted_web_ui`, `set_hosted_web_ui`, `note_hosted_document`. Comments say site isolation gives these processes their own. |
| Process placement for special documents | reusable | `Libraries/LibWebView/CanonicalNavigable.cpp:984-1000`: a document with `web_ui_host()` goes only to the process that hosts that WebUI (else a new process); local-file content has its own process; otherwise by site. `TabProcesses::PerTabWithoutSiteIsolation` short-circuits (L990). `set_hosted_web_ui` at L1031. |
| Site / agent-cluster keys | reusable | `Libraries/LibWebView/CanonicalBrowsingContextGroup.cpp:118` (`URL::Site::obtain`), `:166` (`AgentClusterKey`). `Libraries/LibWebView/CanonicalDocument.cpp:78` `may_share_a_process_with_tabs_of_its_origin` is false for WebUI documents. |
| Origin-keyed sandboxed docs | reusable | `CanonicalBrowsingContextGroup::process_hosting_sandboxed_documents_of_origin` (`Libraries/LibWebView/CanonicalBrowsingContextGroup.h:69-72`). |
| WebUI IPC connect | reusable | `Services/WebContent/PageClient.cpp:~2779-2787` `connect_to_web_ui`: `VERIFY(!m_web_ui)`; `WebUIConnection::connect`. |
| Main-world JS injection from UI | reusable (main world only) | `Services/WebContent/PageClient.cpp:2939-2964` `run_javascript`: `ClassicScript::create("(client connection run_javascript)", ...)` on the active document's settings, i.e. main world. |
| Hub process | partial | `Services/Hub/HubServer.ipc` (UI-facing broker: `add_web_ui_page`, `notification_show`, `process_snapshots`, `terminate_process`, `dump_cookies`). Not a worker or extension host. |

**Implication for Elaris.** The WebUI model generalises: a `hosted_web_ui` slot becomes "hosted extension id" (or a general "isolated host key"), and `CanonicalNavigable` placement sends extension-origin documents to a dedicated process. The IPC validation (`may_act_for_page`) already prevents a process from acting for pages it was not given. Adding a new message type to `WebContentServer.ipc` is the normal path, and the UI-side check must be repeated for it.

---

## 3. Service workers and worker lifecycle

| Capability | Status | Evidence (path:symbol) |
|---|---|---|
| SW registration algorithm | partial | `Libraries/LibWeb/ServiceWorker/ServiceWorkerContainer.cpp:140` `register_`; `:339` `Job::create`. `Libraries/LibWeb/ServiceWorker/Job.cpp:97-100` rejects untrustworthy script origins; `Registration.cpp`, `ServiceWorkerRecord.cpp`, `ServiceWorkerRegistration.idl`. |
| SW global scope (IDL/C++) | partial | `Libraries/LibWeb/ServiceWorker/ServiceWorkerGlobalScope.{h,cpp,idl}` exist. |
| SW global allocation at runtime | **missing** | `Services/WebContent/Worker/WorkerHost.cpp:121-127` allocates only `SharedWorkerGlobalScope` and `DedicatedWorkerGlobalScope`. No `ServiceWorkerGlobalScope` allocation exists outside the ServiceWorker directory (grep). |
| Worker IPC agent-type guard | **missing** | `Services/WebContent/Worker/ConnectionFromClient.cpp:333-334`: `VERIFY(is_shared \|\| agent_type == AgentType::DedicatedWorker)`. A ServiceWorker agent would hit this VERIFY. `Libraries/LibWebView/WorkerAgentManager.cpp:51` and `:217` accept only SharedWorker / DedicatedWorker. |
| Agent type enum | reusable | `Libraries/LibWebCommon/HTML/WorkerTypes.h:15-21` (`SimilarOriginWindow, DedicatedWorker, SharedWorker, ServiceWorker, Worklet`). |
| Worker host process | reusable | `Libraries/LibWebView/WorkerAgentManager.cpp:135-136`: `Application::the().launch_web_content_process_without_page(session)`, then `async_start_worker_thread(transport, agent_type)`. `Services/WebContent/Worker/WorkerThread.cpp:126` starts DedicatedWorker only. |
| Worker parent object | partial | `Libraries/LibWeb/HTML/WorkerAgentParent.{h,cpp}` (dedicated and shared branches; `:131` DedicatedWorker-specific). |
| Lifetime / keep-alive | partial | `Libraries/LibWebView/WorkerAgentManager.h:152-153` `extended_lifetime` timer; `:177` shared-worker extended lifetime 30 s. No idle-stop or event-driven wake policy for a service worker. |
| Event dispatch into workers | missing | No extension-event IPC found. Worker IPC: `Services/WebContent/WebWorkerServer.ipc`, `WebWorkerClient.ipc` (not read in detail). |
| `chrome.*` binding injection into worker globals | missing | `Libraries/LibWeb/Bindings/RustBindingsServices.cpp:417` only tests `is<ServiceWorkerGlobalScope>`. `Libraries/LibWeb/HTML/Scripting/Agent.cpp:15` `Agent::main_world()` is the only world factory on the agent side. |

**Implication for Elaris.** An MV3 background service worker could in principle be a realm in its own worker process, reusing `WorkerAgentManager` and `WorkerThread`, with a new agent type or an extension-specific global scope. What is missing is most of the work: a ServiceWorker global allocation path, relaxing the worker VERIFY, an event source (install, alarms, messages, port connections), idle termination, and a non-main-world global with the `chrome.*` surface. Treat this as the largest and riskiest area. A simpler MV2 background page (a document in a hidden extension process) avoids most of it.

---

## 4. Script injection, content blocking, matching

| Capability | Status | Evidence (path:symbol) |
|---|---|---|
| Content blocker engine | reusable | `Libraries/LibWeb/ContentBlocker/Rust/Cargo.toml`: crate `libweb_content_blocker_rust`, dependency `adblock = "0.13.5"`. `Libraries/LibWeb/Loader/ContentBlocker.{h,cpp}`: `ContentBlocker::the().is_filtered(url, source_url, destination, initiator, mode)`. |
| Network-level blocking hook | reusable | `Libraries/LibWeb/Loader/ResourceLoader.cpp:191, 212, 339` calls `ContentBlocker::the().is_filtered(...)` before loading; `should_block_request` at ~L319. This is block-only: no redirect, header rewrite, or response modification. |
| Cosmetic CSS injection per document | reusable (for hiding) | `Libraries/LibWeb/DOM/Document.cpp:1278` `ContentBlocker::the().cosmetic_style_sheet_for_url(...)` and `:1319` `has_generic_cosmetic_selectors_for_url`. `Libraries/LibWeb/Loader/ContentBlocker.h:56-57`. |
| Content-blocker UI state | reusable | `Libraries/LibWebView/ContentBlocking.h` (`ContentBlockingState`, `BlockedResource`, `ContentBlockingSnapshot`). Settings and list size limits in `Libraries/LibWebView/Application.cpp:120-121`. |
| WebCompat rules | partial | `Libraries/LibWebCommon/Loader/SiteCompatibility.h:19-47`: `UserAgentTransformation`, `hide_selectors`, `exposed_interfaces`. `selectors_to_hide` applied at `Libraries/LibWeb/CSS/StyleScope.cpp:310`. Data is pushed by `WebContentServer.ipc` `set_site_compatibility_data`. `exposed_interfaces` has no .cpp caller except `Libraries/LibWeb/HTML/Window.cpp:188` (`add_window_exposed_interfaces`); not traced further. Rules are site-data, not user scripts. |
| User scripts / content scripts | **missing** | Grep for `user_script`, `userscript`, `UserScript`, `content_script`, `ContentScript` across `Libraries` and `Services` (.cpp, .h, .ipc, .rs): no hits except an unrelated SVG attribute name. |
| WebDriver ExecuteScript | reusable, main world only | `Libraries/LibWeb/WebDriver/ExecuteScript.cpp:40-82`: compiles the function in `realm.global_environment()` and calls it with `Bindings::wrap(Bindings::host_defined_wrapper_world(realm), ...)`. Main world. |
| BiDi script.evaluate / callFunction realms | partial | `Libraries/LibWeb/WebDriver/BiDi/Script.cpp:240-241`: `sandbox` given -> `UnsupportedOperation "Sandbox realms are not supported"` (FIXME). Default is the navigable's main realm. |
| BiDi preload scripts, UI side | reusable | `Libraries/LibWebView/WebDriverBiDi.cpp:2067-2150` `script_add_preload_script`: stores `function_declaration`, `arguments`, `contexts`, `sandbox`, `user_contexts` in `m_session_state.preload_scripts`; `push_session_state` (L169) sends to WebContent. `script_remove_preload_script` at L2162. Dispatch at L1173-1176. |
| BiDi preload scripts, engine side | partial (main world, no sandbox) | `Libraries/LibWeb/WebDriver/BiDi/BiDi.cpp:150-163` `document_is_ready_for_scripts` calls `run_webdriver_bidi_preload_scripts` (`Libraries/LibWeb/WebDriver/BiDi/Script.cpp:750-810`). Called from `Libraries/LibWeb/DOM/Document.cpp:8402`, `LocalNavigable.cpp:1207`, `LocalTraversableNavigable.cpp:135`. Runs in `environment_settings.realm()` (main). Entries with `sandbox != null` are skipped (`Script.cpp:793` FIXME). Not match-pattern filtered beyond the BiDi `contexts` and `user_contexts` fields. |
| Match patterns (`<all_urls>`, `*://*/*`) | **missing** | Grep for `match_pattern`, `MatchPattern`, `all_urls`, `url_matches_pattern` in `Libraries` and `Services`: no extension-style matcher. |
| URLPattern (WHATWG) | reusable | `Libraries/LibWeb/URLPattern/URLPattern.idl` (`libweb_js_bindings(URLPattern/URLPattern)` at `Libraries/LibWeb/idl_files.cmake:628`). Rust matcher: `Libraries/LibURL/Rust/src/pattern/component.rs` (`Component::compile`, `matches`, `execute`), `constructor_string_parser.rs`; FFI in `Libraries/LibURL/RustIntegration.h`. Usable as the matcher for host/path patterns, but not the Chrome match-pattern grammar; a translator is needed. |

**Implication for Elaris.** Reusable today: the adblock engine (network blocking and cosmetic CSS), the per-document stylesheet hook, and the URLPattern matcher. The BiDi preload pipeline is the nearest thing to content scripts (run a function at document-ready in the main realm, with per-context filters), but it is WebDriver-gated, main-world only, and has no sandbox realm, so it is a template, not a mechanism. Content scripts need a non-main realm per (extension, document), a run-at hook, and a match layer.

---

## 5. Existing 'WebExtension' code in WebDriver

| Item | Status | Evidence (path:symbol) |
|---|---|---|
| BiDi command name `webExtension.install` | partial (name only) | `Services/WebDriver/BiDiSession.cpp:106` in `s_command_names`. |
| BiDi command name `webExtension.uninstall` | partial (name only) | `Services/WebDriver/BiDiSession.cpp:107`. |
| BiDi module name `webExtension` | partial (name only) | `Services/WebDriver/BiDiSession.cpp:121` in `s_module_names`. Module and command names are used for validation (L218, L455, L521). |
| Handler for webExtension commands | **missing** | No handler in `Services/WebContent/WebDriverBiDi.cpp` (falls through to `ErrorCode::UnknownCommand`, "Command is not supported"), in `Libraries/LibWebView/WebDriverBiDi.cpp` (no `webExtension` string), or in `Libraries/LibWeb/WebDriver/BiDi/*`. |
| Error codes | partial (defined, unused) | `Libraries/LibWebCommon/WebDriver/Error.h:48` `InvalidWebExtension`, `:61` `NoSuchWebExtension`; messages in `Error.cpp:54` and `:67`. No other uses found in `Libraries` or `Services`. |
| Preload script BiDi commands | reusable | `script.addPreloadScript` / `removePreloadScript`, see section 4. |

**Implication for Elaris.** `webExtension.install` and `uninstall` are reserved names, not an implementation. The BiDi spec's shape (install from a path or archive, return an id) is a reasonable target, but it is a from-scratch handler. The error codes are free to reuse. Do not rely on the BiDi module for a user-facing install flow; it is WebDriver-only in any case.

---

## 6. Document creation and script-execution lifecycle hooks

| Hook | Status | Evidence (path:symbol) |
|---|---|---|
| Document creation (window) | reusable | `Libraries/LibWeb/DOM/Document.cpp:858` `Document::create(Page&, GC::Ref<EventTarget>, URL)`; `HTMLDocument::create` at `Document.cpp:618` and `:7025`. |
| Realm creation for a document | reusable | `Libraries/LibWeb/Bindings/MainThreadVM.cpp:925` `create_a_new_javascript_realm` -> `JS::Realm::initialize_host_defined_realm`; host-defined installed at `MainThreadVM.cpp:993` with `wrapper_world` (main in production). |
| Principal host-defined | reusable, main world only | `Libraries/LibWeb/Bindings/PrincipalHostDefined.cpp:31`: `allocate<PrincipalHostDefined>(eso, intrinsics, agent->main_world(), page)`. No other production allocation site for `HostDefined` with a non-main world (grep). |
| Document created with its own origin (PageClient) | reusable | `Libraries/LibWeb/Page/Page.h:872` `page_did_create_populated_document_with_an_origin_of_its_own`, called at `Libraries/LibWeb/HTML/LocalNavigable.cpp:3256`. Whether the realm exists at that point was not verified. |
| Document ready for scripts | reusable | `Libraries/LibWeb/WebDriver/BiDi/BiDi.cpp:150` `document_is_ready_for_scripts`; call sites `Document.cpp:8402`, `LocalNavigable.cpp:1207`, `LocalTraversableNavigable.cpp:135`. Best existing document-start-like hook. `Document::set_ready_to_run_scripts` at `Document.cpp:8422`. |
| Parser finish | reusable | `Libraries/LibWeb/HTML/Parser/HTMLParser.cpp:715` `HTMLParser::the_end(document, parser, generation)`. |
| DOMContentLoaded | reusable | `Libraries/LibWeb/HTML/Parser/HTMLParser.cpp` ~L975-995: phase `WaitingForDOMContentLoaded`, `queue_global_task(DOMManipulation)`, fires the event. |
| Readiness transitions | reusable | `Libraries/LibWeb/DOM/Document.cpp:5083` `update_readiness`; Interactive at ~L5110; Complete at ~L5120. |
| Load complete | reusable | `Libraries/LibWeb/DOM/Document.cpp:5225` `completely_finish_loading`; `page_did_completely_finish_loading` at `Document.cpp:5278` (`Page.h:876`). |
| Active document change | reusable | `Document.cpp:7506` `page_did_change_active_document_in_top_level_browsing_context` (`Page.h:945`); child variant at `Document.cpp:7518`. |
| Page load finished | reusable | `Page.h:947` `page_did_finish_loading`. |
| PageClient virtual hook count | reusable | `Libraries/LibWeb/Page/Page.h`: 276 lines containing `virtual` (PageClient surface; key ones listed above). |
| document_idle | partial | No dedicated idle hook. Closest: `page_did_completely_finish_loading` (Document.cpp:5278) or a timer after it. |

**Implication for Elaris.** The run-at points map cleanly: document_start is `document_is_ready_for_scripts` (before parsing script runs), document_end is DOMContentLoaded (queued task in HTMLParser), document_idle is the load-complete hook (`completely_finish_loading` / `page_did_completely_finish_loading`). Do not wire content scripts through BiDi; add a real embedder hook next to `run_webdriver_bidi_preload_scripts`, with an isolated realm.

---

## 7. Upstream state (LadybirdBrowser/ladybird)

| Item | State | Notes |
|---|---|---|
| Issue #16223 "Support web extensions" | OPEN; created 2026-11-27; updated 2026-12-05 | Tracking issue. Body lists requested workflows (full uBlock Origin content blocking, password managers, download managers, userscripts and keyboard navigation, RSS, cookie automation, wallets) and unchecked platform decisions (manifest versions, `browser.*`/`chrome.*` compatibility, isolation and permissions, install/update, distribution). `gh api .../comments` filtered to the maintainer returned none. |
| PR #17202 "LibWeb: Manage wrappers in Rust" | MERGED 2026-12-06 | Moves wrapper lookup, storage and preservation to Rust. Non-main world wrappers move into per-realm Rust data. Relevant to any new world's global. |
| PR #17259 "Use settings objects in Trusted Types, XHR and task queueing" | MERGED 2026-12-06 | Plumbing for realm-correct settings objects. |
| PR #17275 "LibWeb: Make more APIs correct in non-main worlds" | MERGED 2026-12-06 | Body cites "a browser extension" as the motivating non-main world. |
| PR #17282 "Give non-main worlds their own stored values and promises" | MERGED 2026-12-07 | Per-world views of History.state, CustomEvent.detail, promises, etc. |
| Related merged | MERGED | #17300 (JS exceptions in C++ steps kept pending in Rust), #17502 (HTML element constructor in Rust), #9973 (split Web API objects from wrappers). |
| Open PRs matching "extension" | none about extension worlds | Open hits were #12751 (Rust toolchain) and #16396 (SVG markers). Search "web extension" matched only #14741 (merged, ResizeObserver test). |
| Extension world in production | **missing** | `Libraries/LibWeb/Forward.h:125-129` `WrapperWorldType {Main, Internal, Extension}`. Uses of `Type::Extension` are only in `Tests/LibWeb/TestWrapperWorld.cpp`, `TestWorldCallback.cpp`, `TestWindowProxyWorld.cpp`. `Type::Internal` is not allocated in production either (the only hits are CSS `Display::Type::Internal`). |
| Per-world window proxies | reusable | `Libraries/LibWeb/HTML/BrowsingContext.cpp:418` `window_proxy_for(WrapperWorld&, JS::Realm&)`; `Libraries/LibWeb/HTML/WindowProxy.cpp:271, 380, 408, 419-423` (`is_of_main_world`). |

**Upstream plan read.** Upstream is building the substrate (wrappers in Rust, per-world values and promises, test hooks) and names extensions as the motivating case, but has not yet created an Extension world, a realm for one, or any extension API. Creating one would be a fork-free patch in Elaris integration code, or an upstream contribution. Issue #16223 is the place to coordinate.

### Rust bindings and world globals

| Item | Status | Evidence |
|---|---|---|
| Rust learns world type | reusable | `Libraries/LibWeb/Bindings/RustBindingsServices.cpp:209-212` `web_bindings_wrapper_world(realm, &is_main_world)`. |
| Rust wrapping checks world | reusable | `Libraries/LibWeb/Bindings/RustBindingsServices.cpp:58-61` `VERIFY(&wrapper_world == &host_defined_wrapper_world(preferred_realm))`. |
| Rust per-realm data | reusable | `Libraries/LibWeb/Bindings/Rust/src/bindings/realm_data.rs`; `services.rs`; `interface.rs`. |
| Creating a non-main realm global | partial (test-only template) | `Tests/LibWeb/TestWrapperWorld.cpp:294-305` `install_test_host_defined(realm, world_type, principal_realm)`: `realm.create<Intrinsics>(realm)`, `allocate<WrapperWorld>(type)`, `set_host_defined(allocate<HostDefined>(intrinsics, world, principal_realm))`. Production would need the same three steps plus a principal realm; no production caller exists. |

**Implication.** No Rust binding change is required to create the world's global; the pattern is C++ (`HostDefined` + `Intrinsics` + `WrapperWorld(Extension)`), and the Rust side already keys caches by world. This is inferred from the merged PRs and the test helper, not verified by building a world.

---

## 8. Implications for Elaris (combined)

| Area | What to reuse | What to build |
|---|---|---|
| Scheme and loading | `ResourceLoader` branch pattern; `WebUI` registry pattern; `is_webui_url`-style check | Extension resource store; scheme origin decision; secure-context exemption (small upstream-able patch or local integration) |
| Isolation | `WrapperWorld::Type::Extension`; `window_proxy_for`; per-world values (#17282) | Production realm creation per extension; `chrome.*` bindings in that realm; the run-at hook |
| Processes | `ProcessType`; `WebContentClient` hosted-key bookkeeping; `CanonicalNavigable` placement; `may_act_for_page` | Extension-host process type or keyed placement; new IPC messages with UI-side checks |
| Background | `WorkerAgentManager`, `WorkerThread` | ServiceWorker global allocation; relax worker VERIFY; event dispatch; idle policy (or MV2 background page first) |
| Content blocking | `ContentBlocker` (adblock), `Document` cosmetic stylesheet hook | Request-modify hooks (beyond block); extension webRequest bridge |
| Content scripts | BiDi preload pipeline (`document_is_ready_for_scripts`), URLPattern matcher | Match-pattern grammar, per-extension non-main realm, run_at mapping (start/end/idle, section 6) |
| Management | BiDi `webExtension` names, `InvalidWebExtension`/`NoSuchWebExtension` error codes | Install/uninstall/list APIs in UI process (`Libraries/LibWebView`); BiDi handler optional |

---

## Chromium and Firefox design notes (from general knowledge, not verified in this tree)

These are design inspiration only. Do not copy code.

**Chromium** (BSD-3-Clause)
- Content scripts run in an isolated world per extension (V8 isolated world). Injection is driven by a renderer-side script injection manager with run locations (document_start, document_end, document_idle).
- Extension registry in the browser process (`extensions::ExtensionRegistry`); extension URLs are `chrome-extension://<id>/...`; resources marked web-accessible are the only ones exposed to pages.
- MV3 background is a service worker with extension-specific lifetime: events keep it alive, idle timeout otherwise, plus explicit keep-alive APIs. `chrome.*` is injected into the worker context.
- Permissions use host match patterns (`<all_urls>`, `*://*/*`) for both content scripts and `host_permissions`.

**Firefox** (MPL-2.0, file-level copyleft)
- `WebExtensionPolicy` maps each extension's ID to a `moz-extension://<uuid>/` base URL and governs what its resources and origins may do.
- Content scripts run in a sandbox with Xray-style separation from page JS (their own globals, no page-visible properties).
- Extension pages and background run in a privileged extension process; the process model keeps extension documents apart from web content.

**Licensing.** Chromium is BSD-3-Clause; Firefox is MPL-2.0. Both permit reading for design; porting code requires attribution and, for MPL, file-level copyleft obligations. Prefer clean-room implementation from the W3C WebExtensions drafts and the public MDN and Chrome developer documentation.

---

## Since this analysis

The first milestone (see [architecture](architecture.md)) closed one row of this table: production code now allocates a `WrapperWorld` of type `Extension` and a realm for it, in `bridge/src/extensions/extension_worlds.cpp`, following `Tests/LibWeb/TestWindowProxyWorld.cpp`. A real view runs scripts in it (`bridge/tests/extensions.cpp`). Everything else in this document is unchanged. Two findings below were checked again while building it:

- The Rust bindings needed no change; the C++ recipe was enough.
- The patch helper (`bridge/Peek.cmake`) could only replace `Libraries/*` sources, so it now also accepts `Services/WebContent/*`.

## Not found / not verified

- Grep for `chrome-extension` and `moz-extension` in `Libraries`, `Services`, `UI`: no hits.
- Grep for `user_script`, `UserScript`, `content_script`, `ContentScript`: no hits (aside from an SVG attribute name).
- Grep for `match_pattern`, `MatchPattern`, `all_urls`: no extension-style matcher.
- Rust `URL::origin` implementation (`Libraries/LibURL/Rust`) not read; the non-special-scheme opaque origin is per WHATWG and was not verified in code.
- RendererSandboxMacOS profile rules not read.
- Services/WebContent/WebWorkerServer.ipc and WebWorkerClient.ipc not read in detail.
- Upstream issue #16223 has 23 comments; only the maintainer filter was checked (none returned). Other comments not read.
- No build or runtime test was performed; all statements are from source reading.
