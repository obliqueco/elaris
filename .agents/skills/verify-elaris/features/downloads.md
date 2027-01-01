# Downloads

## How users reach it

- **Downloads popover**: click the Downloads icon button in the sidebar footer (shows an active-count badge during transfers).
- **Downloads page**: press `⇧⌘J` (macOS) or `Ctrl+J` (Linux), open **Downloads** from the menu, or navigate to `elaris://downloads` (supports `?q=<filter>`).
- **Settings**: **Settings → General → Downloads** (`elaris://settings/general`) for the download folder, **Ask where to save each file**, and hiding the idle Downloads button.

## Main code locations

- Core state & history: `crates/elaris-core/src/downloads.rs`, `crates/elaris-core/src/download_history.rs`
- Browser, app & engine: `src/browser/downloads.rs`, `src/app/downloads_page.rs`, `src/app/download_prompt.rs`, `src/engine/runtime/downloads.rs`
- UI: `src/ui/downloads.rs`, `src/ui/downloads/` (`panel.rs`, `list.rs`, `actions.rs`), `src/ui/internal/downloads.rs`
- Reference docs: [docs/downloads.md](../../../../docs/downloads.md)

## How to verify

- Domain & browser tests:
  - `cargo test --locked -p elaris-core downloads`
  - `cargo test --locked --bin elaris browser::tests::downloads`
- Screenshots: `./elaris shots --only page-downloads` and `./elaris shots --only transfers`
- Engine/manual check (with Ladybird): set `ELARIS_DOWNLOAD_DIR` to a disposable absolute directory alongside isolated `ELARIS_DATA_DIR` so test files stay out of the user's Downloads folder. Exercise save prompt, cancel, pause/resume and retry; check C++ bridge download smoke tests in `build/cpp-ladybird`.
