# Password manager audit

Purpose: decide the order in which Elaris (Ladybird engine) should implement chrome.* APIs.
Date of audit: 2026-12-08. Counts are static reference counts from the versions named in section 0; they will drift as the extensions update. The audit was produced by a research pass and spot-checked, not independently re-derived. Method: manifests and source (open-source extensions) plus manifests and minified bundles from the published Chrome Web Store CRX (all four). Nothing was executed. The extracted packages were treated as untrusted data and are not kept in the repository.

## 0. Sources and versions

| Extension | Source (open) | Published CRX (Chrome Web Store, id) | Version in CRX | Source version |
|---|---|---|---|---|
| Bitwarden | github.com/bitwarden/clients, commit `9693c4b` (2026-12-08), `apps/browser/src/manifest.v3.json` (template) | `nngceckbapebfimnlniiiahkandclblb` | 2026.11.0 | 2026.11.1 |
| Proton Pass | github.com/ProtonMail/WebClients, commit `1b7b9ab` (2026-12-08), `applications/pass-extension/manifest-chrome.json` | `ghmbeldphafepmbegfdlkpapadhbakde` | 1.45.0 | 1.45.0 |
| 1Password | closed | `aeblfdkhhhdcdjpifhhbdiojplfjncoa` | 8.12.48.25 | n/a |
| Apple iCloud Passwords | closed | `pejdijmoenmkgeppbflobdenhhabjlaj` | 3.4.1 | n/a |

CRX download: `https://clients2.google.com/service/update2/crx?response=redirect&prodversion=140.0&acceptformat=crx2,crx3&x=id%3D<ID>%26uc`. With `prodversion=120.0` the endpoint returned HTTP 204 (no body) for 1Password and Bitwarden, so 140.0 was used. All four packages are CRX3 (`Cr24`, version 3); headers were stripped and the archives unzipped.

## 1. Per-extension findings

### 1.1 Bitwarden (MV3, Chrome build, store CRX 2026.11.0)

Manifest: source `apps/browser/src/manifest.v3.json`, identical in structure to the CRX manifest.

| Field | Value |
|---|---|
| manifest_version / min Chrome | 3 / 134 |
| background | `service_worker: background.js`, no `type: module` |
| action | `default_popup: popup/index.html` |
| side_panel | `default_path: sidepanel-disabled.html` (Chrome build placeholder; the source calls `chrome.sidePanel` when available) |
| options_ui | none |
| permissions | activeTab, alarms, clipboardRead, clipboardWrite, contextMenus, idle, offscreen, scripting, sidePanel, storage, tabs, unlimitedStorage, webNavigation, webRequest, webRequestAuthProvider, notifications |
| optional_permissions | nativeMessaging, privacy |
| host_permissions | `https://*/*`, `http://*/*` |
| content_scripts | (1) `content/content-message-handler.js`, all_frames false, document_start, ISOLATED. (2) `content/trigger-autofill-script-injection.js` + `content/autofill.css`, all_frames true, document_start. Both `*://*/*`, `file:///*`, excluding `*.xml` |
| externally_connectable | none |
| match_about_blank | not set on either content script |
| side_panel | placeholder only (`sidepanel-disabled.html`); source feature-checks `chrome.sidePanel` |
| web_accessible_resources | `content/fido2-page-script.js`, `notification/bar.html`, `overlay/menu*.html`, icons, fonts; matches `<all_urls>`, `use_dynamic_url: true` |
| CSP | extension_pages: `script-src 'self' 'wasm-unsafe-eval'; object-src 'self'`; sandbox pages `overlay/menu-button.html`, `overlay/menu-list.html` |
| commands | `_execute_action`, `autofill_login`, `autofill_card`, `autofill_identity`, `generate_password`, `lock_vault` |
| nativeMessaging | Optional. Source: `browser-api.ts:874` `connectNative`, used by `desktop-ipc.transport.ts:119` with `com.8bit.bitwarden` (desktop app IPC). `safariApp.ts` uses `sendNativeMessage` (Safari only) |
| offscreen | Yes. Source: `platform/offscreen-document/`, `createDocument`/`closeDocument`/`hasDocument`, reasons CLIPBOARD, LOCAL_STORAGE, TESTING. Bundle: 6 call sites |

Observed chrome.* usage (source counts, non-spec `apps/browser/src` and `libs/platform`; bundle totals are namespace references in the extracted package):

| API | Evidence |
|---|---|
| runtime | getURL 16, sendMessage 15, connect 10, reload 5, getContexts 5, getManifest 4, getPlatformInfo 1, connectNative 1; onMessage.addListener 10, onConnect 5, onInstalled 1. Bundle: 391 refs |
| tabs | query 4, get 2, update 2, create 1, remove 1, getCurrent 3, captureVisibleTab 1, sendMessage 1, executeScript 2 (MV2 fallback); onRemoved 6, onUpdated 4, onActivated 3, onReplaced 2. Bundle: 160 refs |
| windows | update 3, getAll 2, getCurrent 1, get 1, create 1, remove 1; onFocusChanged 4, onCreated 1. Bundle: 86 |
| storage | local get/set (12 refs), session (9), managed.get (3, enterprise `environment`); onChanged 1. Bundle: 55 |
| scripting | executeScript 3, insertCSS 2, registerContentScripts 1, unregisterContentScripts 1 (`browser-api.ts`, `browser-script-injector.service.ts`). Bundle: 66 |
| extension (MV2 compat) | getViews 4, getBackgroundPage 1 (`browser-api.ts`) |
| webNavigation | getFrame 2, getAllFrames 1; onCommitted (`badge-browser-api.ts`), onCompleted listeners in `overlay-notifications.background.ts:481`, `auto-submit-login.background.ts:249` |
| webRequest | onBeforeRequest (`auto-submit-login.background.ts:126`, `overlay-notifications.background.ts:250`), onCompleted (`overlay.background.ts:1689`, `overlay-notifications.background.ts:251`), onBeforeRedirect (`browser-api.ts:471`, `auto-submit-login.background.ts:130`), onAuthRequired (feature-checked in `main.background.ts`, `browser-api.ts`) |
| alarms | create 1, get 1, clear 1, clearAll 1, onAlarm 1 |
| action / browserAction | `chrome.action` 3 refs (`browser-api.ts` MV3 path), `browserAction` MV2 fallback |
| sidePanel | `open` 1, `setOptions` 1 (feature-checked) |
| offscreen | createDocument, closeDocument, hasDocument (source + bundle) |
| privacy | `privacy.services.{passwordSavingEnabled, autofillAddressEnabled, autofillCreditCardEnabled}.{get,set}` in `browser-api.ts:1047-1089` (optional permission) |
| permissions | `request` 1, `contains` 1 (for optional nativeMessaging/privacy) |
| contextMenus | 28 refs in source (`overlay`, `context-menu`); bundle 6 |
| notifications | create 2, clear 1; onClicked, onButtonClicked (`browser-system-notification.service.ts`) |
| commands | getAll 1; onCommand listener 1 |
| management | getSelf 1 (`browser-api.ts`, to identify the install type) |
| idle | `chrome.idle.IdleState` type use in `idle.background.ts`; permission declared |
| dom | `chrome.dom.openOrClosedShadowRoot` fallback for closed shadow roots, `autofill/services/dom-query.service.ts:554` |
| i18n | used (`__MSG_` keys in manifest) |

No `declarativeNetRequest` use. No `chrome.identity`. Namespace references include type-only usage in TypeScript (e.g., `chrome.tabs.Tab`); the counts above are call and listener sites only.

### 1.2 Proton Pass (MV3, store CRX 1.45.0)

Manifest: source `applications/pass-extension/manifest-chrome.json` (version 1.45.0). The store CRX differs from source in `externally_connectable` (see section 2).

| Field | Value |
|---|---|
| manifest_version / min Chrome | 3 / 102 |
| background | `service_worker: background.js` |
| action | `default_popup: popup.html`; icons only |
| options_ui | `settings.html` |
| permissions | activeTab, alarms, offscreen, scripting, storage, unlimitedStorage, webNavigation, webRequest |
| optional_permissions | privacy, webRequestAuthProvider, clipboardRead, clipboardWrite, nativeMessaging |
| host_permissions | `https://*/*`, `http://*/*` |
| content_scripts | (1) `orchestrator.js`, all_frames true, document_end, `https/http://*/*`. (2) `webauthn.js`, **world: MAIN**, all_frames false, document_start, excludes `pass.proton.{me,dev,black,pink}` and `pass.protontech.ch` |
| externally_connectable | Source: `https://*.proton.me/*`, `*.proton.dev`, `*.proton.black`, `*.proton.pink`, `*.protontech.ch`. Store CRX: `account.proton.me`, `pass.proton.me` only |
| match_about_blank | not set on either content script |
| side_panel / options | none / `settings.html` |
| web_accessible_resources | `dropdown.html`, `toast.html`, `elements.js`, assets (`https/http://*/*`); `onboarding.html` (proton domains); `*.wasm` (`<all_urls>`) |
| CSP | `script-src 'self' 'wasm-unsafe-eval'; object-src 'self';` |
| commands | `_execute_action` (Ctrl+Shift+X), `open-larger-window` |
| nativeMessaging | Optional. Source: only a feature check (`activation.ts:344`, `!browser.runtime.connectNative`). `runtime.sendNativeMessage` used in `lib/utils/safari.ts:44` (Safari build only). Store bundle contains one `connectNative` string, probably from the bundled polyfill |
| offscreen | Yes. `app/worker/offscreen/offscreen.utils.ts` (createDocument, hasDocument, closeDocument), `offscreen.ts` (clipboard write, ref-counted) |
| Polyfill | `webextension-polyfill` (`browser.*` namespace). Store bundle is minified and the polyfill's `browser` references are not countable, so the counts below are from source |

Observed APIs (source, `applications/pass-extension/src`, non-test; call and listener sites):

| API | Evidence |
|---|---|
| runtime | getURL 22, reload 5, sendMessage (via `WorkerMessageBroker`), connect 2, getFrameId 2, requestUpdateCheck 1, getManifest 1, getBrowserInfo 1 (Firefox); onMessage 6, onMessageExternal 1 (`worker/index.ts:69`), onInstalled, onStartup, onUpdateAvailable, onConnect 1 |
| tabs | create 9, query 6, sendMessage 3, remove 4, get 4, update 3, getCurrent 3; onUpdated 4, onActivated 2, onRemoved 2 |
| windows | update 2, create 1; onFocusChanged 2 |
| storage | local 4, session 4 (`inline.ts:452`, `useExtensionReauth.ts`, `reload.ts`); 17 files reference storage |
| scripting | executeScript 3 (`worker/services/injection.ts:54,76,107`, `world: 'MAIN'` at :78,:109), insertCSS 1 |
| webNavigation | getFrame 5, getAllFrames 3 (`worker/services/inline.ts`, `autofill.ts`, `lib/utils/frames.ts`) |
| webRequest | onAuthRequired 3 (`worker/listeners/auth-required.ts:87`, optional perm webRequestAuthProvider), onCompleted 4 (`main-frame.tracker.ts:50`, `auth-required.ts:88`), onErrorOccurred 3 (`xmlhttp-request.tracker.ts:129`), onBeforeRequest 1 (`xmlhttp-request.tracker.ts:127`, requestBody), onBeforeSendHeaders 1 (`api-proxy.ts:50`, **Firefox only**, Chrome uses service worker path) |
| privacy | `privacy.services.*.{get,set}` (`lib/utils/privacy.ts`, optional permission) |
| permissions | request 3, contains 3 (`optional_permissions` flow) |
| alarms | create 2, get 2, clear 1, clearAll 1; onAlarm 3 |
| action | setBadgeText 1, setBadgeBackgroundColor 1, openPopup 1 |
| commands | onCommand 1, `commands` 5 refs |
| offscreen | createDocument, hasDocument, closeDocument (`offscreen.utils.ts`) |
| identity | 1 false positive (`identity` as a field name) |

Not used: contextMenus, notifications, sidePanel, declarativeNetRequest, connectNative (beyond the feature check), management, idle, dom.

### 1.3 1Password (MV3, store CRX 8.12.48.25)

| Field | Value |
|---|---|
| manifest_version / min Chrome | 3 / 140 |
| background | `service_worker: background/background.js`, **`type: module`** |
| action | `default_popup: popup/index.html` |
| options_ui | none (no options page) |
| permissions | alarms, contextMenus, downloads, idle, management, nativeMessaging, notifications, privacy, scripting, storage, tabs, webNavigation, webRequest, webRequestAuthProvider, declarativeNetRequestWithHostAccess (all required) |
| optional_permissions | none |
| host_permissions | `<all_urls>` |
| content_scripts (7) | (1) `inline/inject-content-scripts.js`, `<all_urls>`, all_frames true, document_start. (2) `inline/injected/webauthn.js`, `https://*/*`, `http://localhost/*`, all_frames true, document_start. (3) `inline/injected/webauthn-listeners.js`, same matches, **world: MAIN**, all_frames true, document_start. (4) `inline/injected/b5.js` + `b5integration.css`, 1Password domains, document_idle. (5) `inline/injected/kolide.js`, Kolide domains, document_start. (6) `inline/injected/autofill.js`, `https://autofill.me/*`, document_start. (7) `inline/injected/apono.js`, Apono portal, document_idle |
| externally_connectable | none in manifest. `runtime.onMessageExternal.addListener` is still used in the bundle (see section 2) |
| match_about_blank | not set on any of the 7 content scripts |
| side_panel | none |
| web_accessible_resources | fonts, images, `inline/injected.js`, `inline/menu/menu.html`, `inline/notification/notification.html`, `inline/modal/modal.html`, `inline/universal-sign-on/universal-sign-on.html`, `*.js.map`; `<all_urls>` |
| declarative_net_request | one static ruleset `ruleset_1` (`rules_1.json`), enabled. No DNR API calls in the bundle |
| storage | `managed_schema: schema.json` |
| CSP | extension_pages: `default-src 'none'; base-uri 'none'; ...; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src ...` (long allowlist; full text in the extracted package) |
| commands | `_execute_action` (Ctrl+Shift+X, Cmd+Shift+X on mac), `lock` (Ctrl+Shift+L) |
| nativeMessaging | Yes (required permission). Bundle: `connectNative` 4 refs (Chrome-relevant). `sendNativeMessage` appears 16 times with an empty application name (`""`), a pattern Safari also uses, so it is not counted as Chrome evidence. Which host names 1Password connects to was not determined |
| offscreen | No (no permission, no calls) |
| devtools | `devtools/` page; `chrome.devtools.panels.openResource` (1 call site) |

Observed APIs (bundle the extracted package; `tally.json` counts for chrome.* and separate `browser.*` counts, since 1Password's bundle also uses a `browser` binding):

| API | Evidence |
|---|---|
| runtime | getURL 33, sendMessage 23, onMessage 15, lastError 43 refs, sendNativeMessage 2 (chrome.*; the bundle has 16 `sendNativeMessage(` strings including internal wrappers), connect 2, id 8 refs, reload 2, getManifest 1, requestUpdateCheck 1, onSuspend 1, onMessageExternal 1, onConnect 1; `browser.runtime` 31 refs |
| tabs | create 27, sendMessage 11, remove 9, update 7, query 5, get 3, reload 2, captureVisibleTab 2, executeScript 2, onUpdated 4, onRemoved 3, onActivated 1, onCreated 1 (chrome); `browser.tabs` 60 refs |
| notifications | create 8, update 3, getAll 2, clear 1, clicked/buttonClicked/closed listeners |
| privacy | `chrome.privacy.services` 11 refs (required permission) |
| windows | getCurrent 2, getAll 1, onFocusChanged 2, onCreated 1; `browser.windows` 9 refs |
| contextMenus | create 1, update 1, removeAll 1, onClicked 1 |
| action | `action.getUserSettings` 2, `browser.action` 4, `browserAction` 6 (MV2 compat) |
| scripting | executeScript 4 (chrome), 1 (browser) |
| alarms | `browser.alarms` 32 refs, chrome.alarms create 1 / clear 1 / onAlarm 1 |
| webNavigation | getFrame 1, getAllFrames 1, onCommitted, onBeforeNavigate, onDOMContentLoaded, onCreatedNavigationTarget (chrome); `browser.webNavigation` 2 |
| webRequest | onBeforeRedirect 1 (chrome); `browser.webRequest` 3 refs (event names not separated in the minified bundle; permission `webRequestAuthProvider`) |
| storage | `browser.storage` 10, `chrome.storage.managed.get` 9, `storage.local.get` 5 |
| idle | `browser.idle` 6 |
| management | `browser.management` 3 |
| downloads | `browser.downloads` 3 |
| commands | `browser.commands` 3 |
| permissions | `addHostAccessRequest`, `removeHostAccessRequest` (chrome) 1 each; `browser.permissions` 1 |
| dom | `chrome.dom.openOrClosedShadowRoot` 1 (closed shadow root fallback, Chrome-only) |
| devtools | `chrome.devtools.panels.openResource` 2 |
| i18n | `chrome.i18n.getMessage` 80, `getUILanguage` 7 |

Not used: sidePanel, offscreen, identity, chrome.declarativeContent, `chrome.dom` beyond 1 site.

### 1.4 Apple iCloud Passwords (MV3, store CRX 3.4.1)

| Field | Value |
|---|---|
| manifest_version / min Chrome | 3 / none declared |
| background | `service_worker: background.js` |
| action | `default_popup: page_popup.html` |
| options_ui | `settings.html`, `open_in_tab: false` |
| permissions | privacy, declarativeContent, nativeMessaging, webNavigation, storage, contextMenus, scripting (all required) |
| optional_permissions | none |
| host_permissions | `*://*/*` |
| content_scripts | `content_script.js`, `*://*/*`, all_frames true, document_idle |
| externally_connectable | none |
| match_about_blank | not set on the content script |
| side_panel | none |
| web_accessible_resources | `completion_list.html` (`<all_urls>`) |
| CSP | none declared (MV3 default) |
| commands | none |
| nativeMessaging | Yes, required. `runtime.connectNative("com.apple.passwordmanager")` (bundle, one site). Whether this host exists outside Apple's platform was not checked |
| offscreen | No |
| tabs permission | Not declared, but `tabs.query` 14 and `tabs.sendMessage` 13 are called (works through host permissions) |

Observed APIs (bundle the extracted package, 5 JS files, `tally.json`):

| API | Evidence |
|---|---|
| privacy | `privacy.services` 60 refs (required permission; the heaviest user of any API in this bundle) |
| storage | sync 10, session 10, local 9 (`chrome.storage` 10) |
| tabs | query 14, sendMessage 13, onRemoved 3, onCreated 2, onActivated 2, onUpdated 1, create 1, get 1, connect 1 |
| runtime | onMessage 4, connect 3, onConnect 3, getURL 2, getManifest 1, sendMessage 1, getFrameId 1, onInstalled 1, onSuspend 1, onSuspendCanceled 1, onUpdateAvailable 1, connectNative 1 |
| webNavigation | getAllFrames 7, getFrame 5, onBeforeNavigate 1, onCompleted 1, onHistoryStateUpdated 1, onTabReplaced 1 |
| contextMenus | removeAll 2, create 1, onClicked 1 |
| declarativeContent | onPageChanged 2, ShowPageAction 1, PageStateMatcher 1 (Chrome-only API, page-action style) |
| action | openPopup 1 |
| windows | onFocusChanged 1 |
| scripting | executeScript 1 |

Not used: alarms, webRequest, DNR, offscreen, sidePanel, commands, externally_connectable, notifications, idle, management.

## 2. Consolidated matrix

Legend: **Y** = used in shipped code (source or bundle). **D** = declared in manifest only, not observed in code. **O** = optional permission, used when granted. **S** = static declaration only (e.g., DNR ruleset). **-** = not present.

| API / feature | Bitwarden | 1Password | Proton Pass | iCloud Passwords |
|---|---|---|---|---|
| Service worker (MV3) | Y | Y (module) | Y | Y |
| runtime messaging (sendMessage, onMessage, connect) | Y | Y | Y | Y |
| runtime lifecycle (onInstalled, onStartup, reload, getURL) | Y | Y | Y | Y |
| runtime.onMessageExternal | - | Y (no externally_connectable) | Y (externally_connectable) | - |
| storage.local | Y | Y | Y | Y |
| storage.session | Y | Y (sub-area not split from `browser.storage` 10 refs) | Y | Y |
| storage.managed | Y | Y | - | - |
| storage.sync | - | - | - | Y |
| tabs (query, get, create, update, remove, sendMessage) | Y | Y | Y | Y |
| tabs events (onUpdated, onRemoved, onActivated) | Y | Y | Y | Y |
| windows | Y | Y | Y | Y (minor) |
| scripting (executeScript, insertCSS) | Y | Y | Y | Y (1 site) |
| scripting dynamic content scripts (register/unregister) | Y (1 site each) | - | - | - |
| scripting world: MAIN | Y (`fido2.background.ts:236,270`) | Y (content script world) | Y (`executeScript` `world: 'MAIN'`, `injection.ts:78,109`) | - |
| content_scripts world: MAIN (manifest) | - | Y (webauthn-listeners.js) | Y (webauthn.js) | - |
| action (popup, badge, openPopup) | Y | Y | Y | Y |
| action.getUserSettings | - | Y (2) | - | - |
| browserAction (MV2 compat) | Y (fallback) | Y (`browser.browserAction` 6) | - | Y (1) |
| sidePanel | Y (behind feature check; placeholder in manifest) | - | - | - |
| options_ui / options page | - | - | Y (`settings.html`) | Y (`settings.html`) |
| commands | Y (6) | Y (2) | Y (2) | - |
| permissions (request, contains, onAdded) | Y | Y (1) | Y | - |
| alarms | Y | Y | Y | - |
| webNavigation (getFrame, getAllFrames, events) | Y | Y | Y | Y |
| webRequest (events) | Y (onCompleted, onBeforeRedirect, onBeforeRequest) | Y (3 refs) | Y (onAuthRequired, onCompleted, onErrorOccurred, onBeforeRequest) | - |
| webRequest blocking (onAuthRequired) | Y (`asyncBlocking` on Chrome, `blocking` on Firefox; `web-request.background.ts:332-336`) | - | Y (`blocking`, `auth-required.ts:87`) | - |
| webRequestAuthProvider | Y (perm) | Y (perm) | O (optional) | - |
| webRequest.onBeforeSendHeaders | - | - | Firefox-only path | - |
| declarativeNetRequest (API calls) | - | - | - | - |
| declarativeNetRequest (static rules) | - | S (`rules_1.json`) | - | - |
| declarativeNetRequestWithHostAccess (perm) | - | D (required perm, no calls) | - | - |
| offscreen | Y (CLIPBOARD, LOCAL_STORAGE, TESTING) | - | Y (clipboard) | - |
| nativeMessaging (connectNative) | O (`com.8bit.bitwarden`, `desktop-ipc.transport.ts:119`) | Y (required perm; `connectNative` 4 refs; `sendNativeMessage` with empty name not counted as Chrome evidence) | O (feature check; Safari `sendNativeMessage`) | Y (required; `com.apple.passwordmanager`) |
| contextMenus | Y | Y | - | Y |
| notifications | Y | Y | - | - |
| privacy.services (get/set) | O (optional, used) | Y (required) | O (optional, used) | Y (required) |
| idle | D (type use only, `idle.background.ts`) | Y (browser.idle 6) | - | - |
| management.getSelf | Y | Y (browser.management 3) | - | - |
| downloads | - | Y (browser.downloads 3, perm) | - | - |
| clipboardRead / clipboardWrite | D (perm; usage not checked) | - | O | - |
| chrome.dom.openOrClosedShadowRoot | Y (fallback, dom-query.service.ts:554) | Y (1) | - | - |
| chrome.devtools.panels | - | Y (2) | - | - |
| chrome.declarativeContent | - | - | - | Y (5) |
| chrome.i18n | Y (`__MSG_` manifest keys) | Y (`getMessage` 80) | not checked (no `__MSG_` keys in manifest) | Y (`__MSG_` manifest keys; bundle `chrome.i18n`) |
| externally_connectable | - | - | Y | - |
| web_accessible_resources | Y | Y | Y | Y |
| identity | - | - | - | - |
| CSP customized | Y (`wasm-unsafe-eval`) | Y (long, explicit) | Y (`wasm-unsafe-eval`) | - (default) |
| Distribution (CWS) | Y | Y | Y | Y |

Notes on the matrix:

- Bitwarden, 1Password and Proton Pass all use `alarms`, `webNavigation`, `scripting`, `tabs` and `storage` in shipped code, so these are the common core.
- `declarativeNetRequest` API calls: none of the four. Only 1Password ships a static ruleset.
- `offscreen` is used by Bitwarden and Proton only, and both use it for the clipboard.
- Native messaging is the only API where the four extensions diverge sharply: iCloud and 1Password declare it required, Bitwarden and Proton treat it as optional.

## 3. Recommended implementation order for Elaris

Ordered by how many of the four extensions depend on the API, and how much blocks the rest. Tier 0 blocks loading any of the four. Later tiers unlock extra features on specific extensions.

| Order | Feature | Used by | Why this position |
|---|---|---|---|
| 1 | **Service worker lifecycle** (MV3 `background.service_worker`, event wake-up, `onInstalled`/`onStartup`) | 4/4 | Every shipped build is MV3 with a service worker (1Password as an ES module). Nothing runs without it. |
| 2 | **chrome.runtime** messaging: `sendMessage`, `onMessage`, `connect` / `Port`, `getURL`, `lastError`, `getManifest`, `reload`, `id` | 4/4 | The popup, content scripts and worker all talk over runtime messaging. Biggest single surface (1Password 1,638 namespace refs, Bitwarden 391). |
| 3 | **chrome.storage** `local` + `session`, then `managed` | 4/4 (managed: Bitwarden, 1Password) | Needed for vault state and service-worker restart survival (`session`). `managed` is an enterprise policy path, so it can follow. |
| 4 | **chrome.tabs** (query, get, create, update, remove, sendMessage; onUpdated, onRemoved, onActivated) | 4/4 | Autofill, popup opening, tab lifecycle. |
| 5 | **chrome.scripting** `executeScript` and `insertCSS` (with `world`) | 4/4 | Injected autofill and overlays. `world: MAIN` is needed for 1Password and Proton webauthn scripts. Dynamic `registerContentScripts` is Bitwarden-only, so defer it. |
| 6 | **Content scripts** (`matches`, `all_frames`, `run_at`, `world: MAIN`, CSS) | 4/4 | Must exist before scripting is useful. Includes the `world` split. |
| 7 | **chrome.action** (popup, `setBadgeText`, `setBadgeBackgroundColor`, `openPopup`) and the `action` manifest key | 4/4 | The toolbar popup is the main UI for all four. Add `browserAction` fallback only if needed. |
| 8 | **chrome.webNavigation** (`getFrame`, `getAllFrames`, `onCompleted`, `onCommitted`) | 4/4 | Frame discovery for multi-frame autofill. |
| 9 | **chrome.alarms** (create, get, clear, clearAll, onAlarm) | 3/4 (not iCloud) | Session keep-alive and lock timers. Needed before any persistent background work. |
| 10 | **chrome.permissions** (`request`, `contains`, `onAdded`, `onRemoved`) and optional_permissions | 3/4 (Bitwarden, 1Password, Proton) | Bitwarden and Proton list `nativeMessaging` and `privacy` as optional and call `permissions.request`/`contains`. 1Password calls it once. |
| 11 | **chrome.privacy.services** (password saving, autofill toggles) | 4/4 (optional for two) | Autofill settings. Requires a `privacy` manifest permission and a Chrome-specific policy surface. Medium priority. |
| 12 | **Options page** (`options_ui`) and **popup** page wiring | 2/4 options (Proton, iCloud); 4/4 popup | Popups are already covered by item 7. Options pages come after permissions. |
| 13 | **chrome.commands** (`_execute_action`, named commands, `onCommand`) | 3/4 (not iCloud) | Keyboard shortcuts. Low effort once `action` works. |
| 14 | **chrome.contextMenus** (create, update, removeAll, onClicked) | 3/4 (Bitwarden, 1Password, iCloud) | Right-click "fill" entries. |
| 15 | **chrome.windows** (get, create, update, onFocusChanged, onCreated) | 4/4 (minor for iCloud) | Needed for the "open in larger window" flow and focus handling. |
| 16 | **chrome.notifications** (create, update, clear, onClicked, onButtonClicked, onClosed) | 2/4 (Bitwarden, 1Password) | System notification path. Only needed when the browser has a notification surface. |
| 17 | **chrome.idle** and **chrome.management.getSelf** | Bitwarden (`management.getSelf` only; idle is a type reference), 1Password (both) | Idle-lock detection and self-identification for enterprise installs. Low priority. |
| 18 | **chrome.webRequest** (`onCompleted`, `onBeforeRedirect`, `onErrorOccurred`, `onBeforeRequest`, `onAuthRequired`) and `webRequestAuthProvider` | 3/4 (Bitwarden, 1Password, Proton) | Auth-prompt capture and request tracking. `onAuthRequired` is registered with `asyncBlocking` (Bitwarden, Chrome) and `blocking` (Proton), so the engine must hold requests while a handler answers. Needs a request-hook layer in Ladybird, so it is high effort. |
| 19 | **offscreen** documents (`createDocument`, `hasDocument`, `closeDocument`, reasons CLIPBOARD, LOCAL_STORAGE) | 2/4 (Bitwarden, Proton) | Only needed for clipboard writes from a service worker. Could be replaced by a native clipboard bridge. Depends on item 1. |
| 20 | **Native messaging** (`runtime.connectNative`, `nativeMessaging` permission, per-host manifest) | iCloud and 1Password (required permission), Bitwarden and Proton (optional) | Gates one of the four entirely: iCloud Passwords depends on its native helper and does nothing useful without it. Requires a native host, OS registration and a secure channel. On macOS, Apple installs the `com.apple.passwordmanager` host manifest into Chrome's `NativeMessagingHosts` directory, and its `allowed_origins` names the iCloud extension ID `pejdijmoenmkgeppbflobdenhhabjlaj`. Elaris would need Apple's helper and a host lookup to run iCloud Passwords; whether Elaris can use Apple's helper was not tested. Do after the rest. |
| 21 | **externally_connectable** and `runtime.onMessageExternal` | Proton (store and source), 1Password (listener without key) | Lets the web page talk to the extension. Proton's store manifest lists only `account.proton.me` and `pass.proton.me`. Medium priority; it is a security surface. |
| 22 | **chrome.dom.openOrClosedShadowRoot** | Bitwarden (fallback), 1Password | Chrome-specific extension-only helper for closed shadow roots. Bitwarden uses it as a fallback after another method (`dom-query.service.ts:554`); 1Password's fallback was not checked. Low priority; a fallback is available. |
| 23 | **declarativeNetRequest** static rules (`declarative_net_request.rule_resources`) | 1Password only | No DNR API calls in any of the four. Static ruleset is one file. Lowest priority. |
| 24 | **chrome.sidePanel** | Bitwarden (feature-checked, placeholder manifest) | Bitwarden ships with the side panel disabled by default for Chrome (`sidepanel-disabled.html`). Lowest priority. |
| 25 | **chrome.declarativeContent** | iCloud only | Chrome-only page-action rule API used for showing the icon on matching pages. Replace with `action` plus content checks rather than implement it. |
| 26 | **chrome.devtools.panels** | 1Password (2 call sites) | Devtools page support. Not needed for password-manager function. Lowest priority. |
| 27 | **CRX3 package format** | 4/4 (distribution; all four downloaded as CRX3) | Only needed if Elaris installs packaged CRX files. Unpacked or Elaris-distributed installs do not need it. Do last. |
| 28 | **Chrome Web Store** | 4/4 (distribution) | Install and update channel. Not a browser feature. Elaris would need its own distribution or unpacked install path. Do last, and only if the goal is to install these exact builds. |

Items 1 through 8 cover the common core that all four depend on. Items 9 through 16 add per-extension features. Items 17 through 28 are specialized, high-effort, or Chrome-specific, and each has a workaround or a single consumer.

## 4. Key findings and caveats

1. **All four are MV3 service-worker extensions in their Chrome builds.** There is no MV2 background-page dependency on the Chrome paths. The MV2 `browserAction` and `chrome.extension.getViews` references in Bitwarden and 1Password are compatibility fallbacks.
2. **`declarativeNetRequest` is not used by any of the four**, except a single static ruleset in 1Password (`rules_1.json`). It should be the lowest priority in the API list.
3. **`offscreen` is used only for clipboard and storage helpers** (Bitwarden: CLIPBOARD, LOCAL_STORAGE, TESTING; Proton: clipboard write).
4. **Native messaging differs by extension.** iCloud requires it with Apple's own host name, `com.apple.passwordmanager`. 1Password declares it as required. Bitwarden and Proton treat it as optional; Proton's source only checks for it and uses `sendNativeMessage` on Safari.
5. **Proton's store manifest differs from its source.** `externally_connectable` in the store CRX lists `account.proton.me` and `pass.proton.me`. The source lists `*.proton.me`, `*.proton.dev`, `*.proton.black`, `*.proton.pink`, `*.protontech.ch`. The store build is older than the source, or the source has been changed since publication. Compare against the store manifest when planning.
6. **Bitwarden store version (2026.11.0) is behind the source template (2026.11.1)**. The source is the newer reference, and the store build is the one that users run.
7. **1Password uses `browser.*` as well as `chrome.*`** in its bundle. Counting only `chrome.` undercounts its usage. the extracted package has both.
8. **Closed-shadow-root access (`chrome.dom.openOrClosedShadowRoot`)** is used by Bitwarden (with a fallback) and by 1Password. It is Chrome-specific and is a gap any new engine will have.
9. **iCloud Passwords does not declare `tabs`** but calls `tabs.query` 14 times and `tabs.sendMessage` 13 times. Host permissions (`*://*/*`) are expected to be enough in Chrome (not tested). Elaris should match Chrome's observed behavior, not the manifest key alone.

## 4a. Status after milestone 5 (`chrome.runtime`)

`chrome.runtime` messaging (items that all four depend on: `sendMessage`, `onMessage`, `connect`, `onConnect`, `getURL`, `getManifest`, `onInstalled`, `onStartup`, `getContexts`) now works across content scripts, extension pages and the worker; see [runtime-api](runtime-api.md). Still missing for these extensions:

- `externally_connectable` and `onMessageExternal` (Proton's web-to-extension path), and native messaging (iCloud, 1Password).
- Message `sender.tab`: there is no tabs API, so a content script's sender has no `tab`. Extensions that route replies by `sender.tab.id` (iCloud, Bitwarden) need `chrome.tabs` first.
- **Network access from the worker.** Closed in milestone 6: the worker's origin is bound in the request server and granted hosts are CORS-exempt (see [network-security.md](network-security.md)). The network test observes that worker requests with default, `include` and `omit` credentials send no cookie. Whether cookies are stored, and TLS failures and private browsing for these requests, are separate questions that are not settled.
- Chrome keeps a service worker alive for some port and message traffic (not verified here); here an open port holds nothing, so a worker with a long-lived port idles out and the port closes.

## 5. Not obtained or not verified

- **Proton bundle call counts.** The store bundle is minified with the `webextension-polyfill` wrapper, so `browser.*` call sites are not countable. Proton counts are from the open-source source tree (commit `1b7b9ab`) only. The store build may differ from source (see finding 5).
- **Bitwarden source scope.** Counts are from `apps/browser/src` and `libs/platform`. `libs/common` and other shared libraries were not grepped for chrome.* usage.
- **Runtime behavior not tested.** No extension was loaded or executed. Counts are static reference counts, not call frequencies at runtime. Listeners registered via aliased variables would be missed.
- **Store bundle version coverage.** Bitwarden and Proton source versions are newer than their store CRXs. Only the CRX versions shown in section 0 were analyzed for the bundle counts.
- **Chrome's `onMessageExternal` rule.** For 1Password (no `externally_connectable` key) I did not verify the runtime rule that determines which senders reach `onMessageExternal`. The statement that it only reaches other extensions is from Chrome's documented behavior, not from testing.
- **Apple native host.** Its manifest exists on macOS (see item 20). Whether its helper app is usable by a non-Chrome browser was not tested.
- **Chrome Web Store policy.** Whether CWS serves CRX packages to non-Chrome browsers was not checked. Section 3 item 28 assumes Elaris would need its own distribution path.
- **Firefox and Safari builds** (`__firefox__`, `__safari__` keys in Bitwarden, `manifest-firefox.json` and `manifest-safari.json` in Proton) were not analyzed beyond noting that they exist.
- **iCloud bundle** has 5 JS files only; counts are small and likely complete for the extension itself.
