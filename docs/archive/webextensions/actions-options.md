# `chrome.action`, popups and options pages (experimental)

Extensions remain disabled unless `ELARIS_EXPERIMENTAL_EXTENSIONS` is set. Unpacked development packages are loaded from `ELARIS_EXTENSION_DIRS`.

## Browser UI

The Extensions menu lists enabled extensions with their names and manifest icons. Users can pin and unpin an extension; pin choices are stored in browser settings, separately from Ladybird or extension profile data. Pinned actions show the current icon, title, badge and enabled state. The menu also links to an extension's options page, which opens as a normal tab.

An action with a configured popup opens a short lived, dedicated Ladybird view in an Elaris UI anchored overlay. It does not create or activate a browser tab. macOS uses the native `NSPopover` backend through `OverlayOptions::popover`; Linux and Windows use Elaris UI's anchored `OverlayPlacement::Rect`. The view uses the existing GPU surface where available, clips its content to rounded corners, receives keyboard, pointer, wheel and IME input, and closes on Escape/outside dismissal. Escape returns focus to the owner window; outside dismissal leaves focus with the new target. Closing the overlay closes that view; the extension worker and storage stay alive. Private popups inherit the originating window's private session and are available only when the extension has private browsing enabled.

The bridge installs a browser-owned `ResizeObserver` and `MutationObserver` only in this dedicated popup view. Reported document dimensions are clamped to 320×120–800×600 CSS pixels, then converted using the popup's display scale before resizing its Ladybird viewport. The extension page can request a larger bounded popup but cannot move the anchor or affect another view. Native repeated-open/close, focus and GPU cleanup validation is still pending.

The popup starts at **320 × 120 logical points** and follows measured document size up to **800 × 600 CSS pixels**. Adaptive placement when a window straddles displays with different scales on Linux/Windows, and native repeated open/close GPU and focus testing remain unfinished. No isolated native desktop was available for a Bitwarden screenshot.

## Action APIs

Implemented through the trusted browser action state: `setIcon` (package-relative `path` or bounded RGBA `imageData`), `setTitle`/`getTitle`, `setPopup`/`getPopup`, badge text and badge background/text colors, and `enable`/`disable`/`isEnabled`. Values can be global or tab-specific; tab overrides inherit the global value, and are discarded when that tab closes. `getPopup()` returns the relative package path (or an empty string), while the browser UI keeps a resolved extension URL internally. Passing `text: null` with `tabId` clears that tab's badge override and restores the global badge text. Manifest action icons and extension icons are loaded from the verified package. `imageData` accepts either a single `ImageData` payload or a size-to-`ImageData` map, capped at 1024×1024 pixels. Badge strings support CSS named and hexadecimal colors, `rgb()`/`rgba()`, `hsl()`/`hsla()`, `hwb()`, `lab()`/`lch()` and `oklab()`/`oklch()`; four-channel RGBA arrays are accepted, and fully transparent badge text colors are rejected. Context-dependent system colors, `color()` and `color-mix()` remain unsupported and return an error.

Toolbar invocation of an action with a popup opens the popup and does not dispatch `onClicked`. An action without a popup dispatches `onClicked`. A real toolbar invocation is sent to the engine before the popup view is opened; the engine validates the enabled extension/tab and grants `activeTab` only for the visible active tab. Grants end on origin change, tab close, extension disable or removal.

`chrome.action.openPopup()` is available only after a recent authenticated action click. The click's window and active tab are bound to the deferred request; content scripts, stale requests, duplicate completions, and requests after a tab or window change are refused. Its Promise settles only after Elaris UI accepts the anchored popup view request. This is a limited user-gesture path, not full Chromium compatibility: other activation sources and programmatic opens without that click are unsupported. Context-menu and keyboard-command action invocation are also absent.

## Security and implementation boundary

The UI selects the popup only from the installed extension's action state and checks its extension URL, enabled state, current tab, privacy grant and toolbar anchor. The popup is opened as a private or normal Ladybird view from its originating window. Deferred `openPopup()` requests carry browser-authenticated context and request IDs, are held to the originating extension generation, and are discarded when that document closes. Renderer requests still pass through the extension context and generation checks in the bridge and browser host. Window create/update/remove calls remain unavailable and fail rather than inventing geometry or success.

The permanent toolbar and overlay host are Elaris UI code. Only the temporary `chrome.action` bindings and extension context routing are in the Ladybird bridge; the anchored overlay does not depend on a Ladybird fork or Chrome-specific UI framework.
