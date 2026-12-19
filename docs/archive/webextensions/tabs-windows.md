# `chrome.tabs`, `chrome.windows` and browser events (experimental)

Off unless `ELARIS_EXPERIMENTAL_EXTENSIONS` is set. Unpacked development extensions are loaded from `ELARIS_EXTENSION_DIRS`; installed state is kept in the browser profile.

## Architecture and privacy

| Part | Location | Responsibility |
|---|---|---|
| API policy | `elaris-extensions::browser` | Validates extension requests against trusted host snapshots and grants. |
| JS bindings | `bridge/src/extensions/chrome_api.cpp` | Exposes supported methods and forwards JSON through the existing host channel. |
| Browser snapshots/events | `src/browser/extensions.rs`, `src/browser_extensions/state.rs` | UI thread publishes actual tabs and derives events; engine thread reads the snapshots. |
| Worker delivery | `crates/elaris-extensions/src/controller.rs`, `src/engine/runtime/extensions.rs` | Applies private access and extension-generation checks before event delivery. |

Sensitive tab URL, title and favicon fields are redacted unless the extension has `tabs`, a matching host permission or an `activeTab` grant. Private tabs and windows are hidden unless private browsing is enabled for that extension. A genuine toolbar action grants `activeTab` for the visible active tab; it is revoked on origin change, tab close, extension disable or removal.

Window IDs are validated against the current trusted snapshot. An explicit unknown or negative ID returns an error; it never selects a different window. Action popovers also retain their browser-owned window identity through native anchor selection; macOS refuses to fall back to an overlapping window if that owner is unavailable. Elaris does not expose window bounds, so `left`, `top`, `width` and `height` are omitted instead of filled with invented values. `windows.create`, `windows.update` and `windows.remove` are unavailable and fail; they do not report success without a real browser operation.

## Methods and events

Implemented tab methods: `query`, `get`, `create`, `update`, `remove` and `reload`. Implemented window methods: `get`, `getAll`, `getLastFocused`, and the supported `state`/`populate` reads. `getLastFocused` retains the last Elaris window when focus leaves Elaris and returns to it when that window remains open.

The browser host refuses, by name: pinned or indexed `tabs.create`, `pinned`/`highlighted` in `update`, making a tab inactive, and all of `windows.create`/`update`/`remove` (the process has no window-management path from the engine thread yet). Window bounds, state, type and always-on-top are omitted until the browser can report actual values; they are not filled with placeholders.
Implemented browser events:

- `tabs.onActivated` when the active tab changes.
- `tabs.onUpdated` when URL, title, favicon, loading status or the supported tab state changes.
- `tabs.onRemoved` when a tab closes, including window-close removal details.
- `windows.onFocusChanged` when a window gains focus and when focus leaves Elaris. Focus loss is briefly deferred so switching between two Elaris windows emits the new window rather than a spurious `WINDOW_ID_NONE` between them.

Not provided (absent, never successful stubs): `tabs.onCreated`, `tabs.onMoved`, `tabs.getCurrent`, `sendMessage`, `captureVisibleTab`, `duplicate`, `move`, `goBack`/`goForward`, tab groups, other `windows.on*` events, or window creation/geometry changes. Unsupported `tabs.create` placement/pinning and unsupported tab update fields return errors.

## Lifecycle and tests

Each browser window publishes snapshots on the UI thread. The extension host derives event payloads from changes between snapshots, redacts sensitive fields per extension, and delivers them to enabled workers. Action overrides are removed with their tab. Deferred action-popup requests are bound to the trusted click's window and active tab, then rejected if either changes before the UI handles them. The state and browser policy tests cover event deltas, explicit invalid IDs, private filtering, and omitted geometry; the bridge integration test exercises delivery to a worker.

The APIs are experimental and were not probed against a Chromium executable. Error text is Elaris-specific. See [architecture](architecture.md) for extension process isolation and [upstream adoption](upstream-adoption.md) for the temporary bridge boundary.
