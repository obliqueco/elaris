# Bitwarden compatibility report

Status: **not verified end to end**. The original, unmodified Bitwarden Chromium package has not been loaded in the actual Elaris browser during this milestone. No real popup screenshot was captured. The earlier worker-only survey below is historical and does not establish popup or full-package compatibility.

## Evidence available

- The `elaris-extensions` integration tests use Bitwarden-derived manifest/localisation fixtures and verify manifest acceptance/localisation parity. These are not the original complete package.
- The official, unmodified `oss-dist-chrome-2026.11.0.zip` was downloaded from the [Bitwarden Browser v2026.11.0 release](https://github.com/bitwarden/clients/releases/tag/browser-v2026.11.0), SHA-256 `407b741949bc8ba3ba2af425c6a3ef124454c7bd72eb0a1db0679dc3c2fd7713`. The real package was installed in the `ladybird_extension_load` engine harness. Manifest acceptance succeeded and its worker entered `Starting`, then logged `TypeError: Cannot access property "onAlarm" on undefined object "chrome.alarms"`; the worker later reported `Running`. This is an observed missing Chrome API (`chrome.alarms`), not an isolated Ladybird web-platform failure. This harness is not the Elaris browser UI.
- The previous `oss-dist-chrome-2026.11.0` survey used a modified survey copy: it removed a manifest feature and added a worker probe. It exercised only the background worker, not the popup, options page, content scripts, offscreen document or WASM. It must not be described as an unmodified Elaris-browser run.
- Extension pages, service workers, runtime messaging, storage, tab/window snapshots, action state and the anchored popup host now exist as experimental pieces, but the latest original package and browser UI path have not been exercised together.

## Current known API blockers

| API | Current Elaris status |
|---|---|
| `chrome.runtime` | Implemented subset; see [runtime API](runtime-api.md). |
| `chrome.storage.local` / `.session` | Implemented; `managed` and `sync` are absent. |
| `chrome.i18n` | Localisation subset implemented; compare the [i18n compatibility tests](i18n.md). |
| `chrome.tabs` / `.windows` | Supported subset plus `onActivated`, `onUpdated`, `onRemoved` and `onFocusChanged`; unsupported methods remain explicit failures. |
| `chrome.action` | Toolbar popup click, `onClicked`, title/popup/badge/icon-path/imageData and enabled state implemented. `openPopup()` has a deferred path after a recent trusted toolbar click; other activation sources and context-dependent or newer CSS color functions remain unsupported. |
| Other APIs | `alarms`, `permissions`, `webNavigation`, `webRequest`, `contextMenus`, `offscreen`, `storage.managed`, and native messaging have not been implemented. |

## Unknown until the original package is run

Manifest acceptance is now observed for the original package in the engine harness. Its worker reaches the missing `chrome.alarms` API before the other startup paths could be assessed. It is not yet known whether localisation reaches every page, or whether the popup renders and completes runtime messaging, storage, active-tab queries, action updates and network calls in the actual browser. No Ladybird web-platform failure has been isolated for the original popup because that popup has not been loaded. The earlier worker survey observed `ServiceWorkerGlobalScope.registration` and notification gaps, but those observations do not establish a popup blocker.

The remaining test must use the exact release package without edits, launch the bridge-enabled Elaris browser with a synthetic local server and explicitly authorized test host, then exercise the worker, popup, options page, local storage, runtime messages, active tab, action state and denied/allowed network cases. Keep credentials and production endpoints out of the test. Capture screenshots only on an isolated test desktop. Report API absences separately from reproducible Ladybird web-platform bugs. No such isolated desktop was available in this run.

See [actions and options](actions-options.md), [tabs and windows](tabs-windows.md), and the [roadmap](roadmap.md) for current limits.
