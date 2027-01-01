# Extensions

## How users reach it

- **Extensions page**: `⇧⌘U` (macOS) / `Ctrl+Shift+U` (Linux), toolbar menu → **Extensions**, or `elaris://extensions` (opened in a regular tab using the original container).
- **Toolbar & sidebar**: pinned extension buttons and popups in the toolbar, and extension sidebar panels where declared.
- **Container & private access**: open an extension's details on `elaris://extensions`. Enabled extensions always run in the original container; separate profiles start off, new containers can opt into **Copy profile extensions**, and access can be toggled per container under **Works in** when Containers are enabled. Toggle **Allow in private windows** for private-window access. Extensions loaded from a folder run only in the original container.

## Main code locations

- Core settings & access: `crates/elaris-core/src/extension_access.rs`, `crates/elaris-core/src/pinned_extensions.rs`
- App & browser wiring: `src/app/extensions.rs`, `src/app/extensions/`, `src/app/extension_windows.rs`, `src/browser/extension_sidebar.rs`
- UI: `src/ui/extensions.rs`, `src/ui/extension_sidebar.rs`, `src/ui/internal/extensions.rs`, `src/ui/internal/extensions/`
- Reference docs: [docs/adr/0003-webextensions-on-ladybird.md](../../../../docs/adr/0003-webextensions-on-ladybird.md), [docs/configuration.md](../../../../docs/configuration.md#extensions-and-containers)

## How to verify

- App tests:
  - `cargo test --locked --bin elaris extensions`
- Screenshots: `./elaris shots --only extension` (covers `page-extensions*`, `extension-popup`, `extension-sidebar`, `horizontal-extensions`)
- Manual check (with Ladybird): install/load an extension in an isolated profile, test its popup, options page and toolbar pinning, and verify reload prompts on open tabs if applicable.
