# Tab hibernation (Memory Saver)

## How users reach it

- **Settings**: **Settings → Performance → Memory Saver** (`elaris://settings/performance`) to enable/choose mode, inspect freed memory, and manage **Keep a site awake** domains.
- **Manual hibernation**: right-click a web tab → **Hibernate** (or press `z` while the tab menu is open; configurable via `hibernate_tab_menu`), press `⌥⌘S` (macOS) / `Ctrl+Alt+S` (Linux) on the active tab or a multi-tab selection, or use **Task Manager** (`elaris://processes`, also in the empty-sidebar context menu).
- **Indicators**: sleeping tabs show dimmed/sleeping hints in the tab list; awake tabs can report why they stayed awake (audio, edits, camera/mic, kept site, etc.).

## Main code locations

- Policy & pressure: `crates/elaris-memory-saver/src/` (`lib.rs`, `awake.rs`, `pressure.rs`)
- Schedule & browser integration: `src/app/memory_saver.rs`, `src/browser/sleep.rs`, `src/app/task_manager.rs`
- UI: `src/ui/internal/settings/memory.rs`, `src/ui/internal/task_manager.rs`, `src/ui/sidebar/tabs/`, `src/ui/horizontal_tabs/`
- Reference docs: [docs/configuration.md](../../../../docs/configuration.md)

## How to verify

- Crate, browser & app tests:
  - `cargo test --locked -p elaris-memory-saver`
  - `cargo test --locked --bin elaris memory_saver`
  - `cargo test --locked --bin elaris browser::tests::sleep`
- Screenshots: `./elaris shots --only sleeping-tabs`, `./elaris shots --only tab-awake`, `./elaris shots --only settings-performance`, `./elaris shots --only page-processes`
- Manual check (with Ladybird): hibernate a background tab via context menu or `elaris://processes`, verify it unloads and reloads cleanly when reselected, and check a domain added to **Keep a site awake** stays awake.
