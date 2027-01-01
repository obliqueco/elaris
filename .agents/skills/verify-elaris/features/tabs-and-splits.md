# Tabs, folders, Split View and Peek

## How users reach it

- **Tabs & layout**: sidebar tab strip or horizontal tab bar (**Settings → Tabs & sidebar**, `elaris://settings/layout`). New tab `⌘T`/`Ctrl+T`, close `⌘W`/`Ctrl+W`, reopen closed `⇧⌘T`/`Ctrl+Shift+T`, pin `⇧⌘P`/`Ctrl+Shift+P`, favourite `⇧⌘B`/`Ctrl+Shift+B`, tab switcher `Ctrl+Tab` or `⇧⌘A`/`Ctrl+Shift+A`.
- **Tab folders**: right-click tabs → folder actions, or `⇧⌘E` / `Ctrl+Shift+E` (**New folder**); drag tabs into/out of folders and customise folder icons/colours.
- **Split View**: `⌘\` / `Ctrl+\` (add pane), `⇧⌘\` / `Ctrl+Shift+\` (add pane below), `⌥⌘\` / `Ctrl+Alt+\` (exit split), or drag a tab onto the viewport split targets.
- **Peek**: `⌘P` / `Ctrl+P` (or configured link open behaviour); promote with `⌥⌘P` / `Ctrl+Alt+P` (to tab) or `⌥⇧⌘P` / `Ctrl+Shift+Alt+P` (to split).

## Main code locations

- Session & geometry: `crates/elaris-session/src/` (`tabs.rs`, `split.rs`, `folder_style.rs`, `session.rs`, `windows.rs`)
- Browser logic: `src/browser/` (`tabs.rs`, `tab.rs`, `folders.rs`, `split.rs`, `split/`, `peek.rs`, `selection.rs`, `lifecycle.rs`)
- App coordination: `src/app/` (`tabs.rs`, `folders.rs`, `folder_close.rs`, `tab_rename.rs`, `tab_rescue.rs`, `session.rs`, `transfer.rs`, `cross_window_drag.rs`)
- UI: `src/ui/sidebar/`, `src/ui/horizontal_tabs/`, `src/ui/split_tabs.rs`, `src/ui/peek.rs`, `src/ui/tab_preview.rs`, `src/ui/tab_switcher.rs`, `src/ui/folder_style.rs`
- Reference docs: [docs/ui-design.md](../../../../docs/ui-design.md), [docs/multi-window.md](../../../../docs/multi-window.md), [docs/live-tab-transfer.md](../../../../docs/live-tab-transfer.md)

## How to verify

- Domain & app tests:
  - `cargo test --locked -p elaris-session`
  - `cargo test --locked --bin elaris tabs`
  - `cargo test --locked --bin elaris folders`
- Screenshots: `./elaris shots --only tabs` (includes `horizontal-tabs`), `./elaris shots --only folders`, `./elaris shots --only split`, `./elaris shots --only peek`.
- Check both vertical sidebar and horizontal tab bar layouts for any tab or folder UI change.
