# Omnibox and search

## How users reach it

- **Address / command bar**: click the toolbar/sidebar address field, press `⌘L` / `Ctrl+L`, open a new tab (`⌘T` / `Ctrl+T`), or open the command palette (`⌘K` / `Ctrl+K`).
- **Search engines & keywords**: **Settings → Search** (`elaris://settings/search`) to set the default provider, add custom search engines, or assign keyword prefixes; switch engines inline from the omnibox.
- **Copied links**: turn on **Settings → Search → Suggest copied links**, copy a web link, then open the address bar or a new tab. Typing hides the offer, and private windows never show it.

## Main code locations

- Core address & search rules: `crates/elaris-core/src/address.rs`, `crates/elaris-core/src/search.rs`
- Omnibox engine & matching: `src/runtime/omnibox/` (`mod.rs`, `editor.rs`, `bookmarks.rs`, `copied_link.rs`), `src/app/omnibox_actions.rs`, `src/app/search_engines.rs`
- UI: `src/ui/omnibox/`, `src/ui/toolbar.rs`, `src/ui/internal/settings/engines.rs`
- Reference docs: [docs/configuration.md](../../../../docs/configuration.md)

## How to verify

- Domain & app tests:
  - `cargo test --locked -p elaris-core address`
  - `cargo test --locked -p elaris-core search_engine`
  - `cargo test --locked -p elaris-core search_keyword`
  - `cargo test --locked --bin elaris omnibox`
  - `cargo test --locked --bin elaris copied_link`
- Screenshots: `./elaris shots --only commands`, `./elaris shots --only omnibox-links`, `./elaris shots --only address-idle`, `./elaris shots --only settings-search`
- Focus regression check: verify typing, inline completion, dismissing with `Escape`, and keyboard handoff back to the page without clicking.
