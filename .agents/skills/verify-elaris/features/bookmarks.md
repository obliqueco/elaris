# Bookmarks and history

## How users reach it

- **Bookmark current page**: press `⌘D` / `Ctrl+D`, or right-click a tab → **Bookmark Tab** (**Bookmark all tabs**: `⇧⌘D` / `Ctrl+Shift+D`).
- **Bookmarks manager & bar**: `⌥⌘B` / `Ctrl+Alt+B` or `elaris://bookmarks`; toggle the bookmarks bar with `⌥⇧⌘B` / `Ctrl+Shift+Alt+B` (works with both sidebar and horizontal tabs); search bookmarks with `⇧⌘O` / `Ctrl+Shift+O`.
- **History & tab archive**: `⌘Y` (macOS) / `Ctrl+H` (Linux) or `elaris://history`.
- **Clear browsing data**: `elaris://history` or **Settings → Privacy & security → Browsing data**.

## Main code locations

- Core stores: `crates/elaris-core/src/bookmarks.rs`, `crates/elaris-core/src/bookmarks/`, `crates/elaris-core/src/history.rs`
- Storage & app state: `src/runtime/storage/`, `src/app/bookmarks.rs`, `src/app/bookmarks/`, `src/app/history.rs`, `src/app/archive.rs`, `src/app/clear_data.rs`
- UI: `src/ui/bookmarks/`, `src/ui/internal/bookmarks.rs`, `src/ui/internal/bookmarks/`, `src/ui/internal/history.rs`, `src/ui/internal/clear_data.rs`
- Reference docs: [docs/internal-pages.md](../../../../docs/internal-pages.md), [docs/configuration.md](../../../../docs/configuration.md#editing-bookmarks)

## How to verify

- Domain & app tests:
  - `cargo test --locked -p elaris-core bookmarks`
  - `cargo test --locked -p elaris-core history`
  - `cargo test --locked --bin elaris bookmarks`
  - `cargo test --locked --bin elaris history`
- Screenshots: `./elaris shots --only library` and `./elaris shots --only visits`
- Large-list performance (optional): `cargo test --release --locked internal_page_timing -- --ignored --nocapture`.
