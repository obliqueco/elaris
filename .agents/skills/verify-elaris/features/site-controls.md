# Site controls, permissions, Find and Reader View

## How users reach it

- **Site Control Centre**: click the lock/site icon in the address bar (shows site identity, permissions, Elaris Shields, and the action strip: Copy page URL, Reload, Reader View, Duplicate tab and Settings).
- **Site settings & exceptions**: **Settings → Site settings** (`elaris://settings/sites`) for default zoom, autoplay, and saved per-origin permission overrides.
- **Page zoom**: toolbar menu, or `⌘=` / `⌘-` / `⌘0` (macOS) and `Ctrl+=` / `Ctrl+-` / `Ctrl+0` (Linux).
- **Find in Page**: `⌘F` / `Ctrl+F`, next `⌘G` / `Ctrl+G`, previous `⇧⌘G` / `Ctrl+Shift+G`.
- **Developer Tools**: `⌥⌘I` or `⇧⌘I` (macOS) / `Ctrl+Shift+I` (Linux), or page context menu.

## Main code locations

- Core permissions & find state: `crates/elaris-core/src/permissions.rs`, `crates/elaris-session/src/find.rs`
- Browser & app logic: `src/browser/site_controls.rs`, `src/browser/find.rs`, `src/browser/reader.rs`, `src/browser/devtools.rs`, `src/app/find.rs`, `src/app/site_exceptions.rs`
- UI: `src/ui/site_permissions/`, `src/ui/permission_prompt.rs`, `src/ui/find.rs`, `src/ui/reader.rs`, `src/ui/devtools/`, `src/ui/internal/settings/sites.rs`
- Reference docs: [bridge/README.md](../../../../bridge/README.md#website-permission-verification)

## How to verify

- Domain, browser & app tests:
  - `cargo test --locked -p elaris-core permissions`
  - `cargo test --locked --bin elaris site_controls`
  - `cargo test --locked --bin elaris find`
  - `cargo test --locked --bin elaris reader`
- macOS note: the native Site Control Centre lives outside the browser tree; use `site_controls::window_with_site_controls` in `src/app/tests/site_controls.rs` to test its shared panel alongside the page.
- Screenshots: `./elaris shots --only site-shields`, `./elaris shots --only settings-sites`, `./elaris shots --only devtools`.
