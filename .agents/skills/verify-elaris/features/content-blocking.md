# Content blocking (Elaris Shields)

## How users reach it

- **Global settings**: **Settings → Privacy & security → Elaris Shields** (`elaris://settings/privacy`) to choose Standard/Aggressive, toggle Ads, Trackers, **Cookie banners**, **Pop-ups and distractions** and ad filter sources, manage HTTP(S) subscriptions or local filter files, and edit manual rules.
- **Per-site controls**: click the Site Control Centre icon in the address bar → **Elaris Shields** to view blocked count, pause for the session, add a permanent host exception, or enable **Log blocked hosts**.
- **Element picker**: Site Control Centre → **Hide an element…**, or press `⇧⌘X` (macOS) / `Ctrl+Shift+X` (Linux) with Shields on and DevTools closed.

## Main code locations

- Core rules & config: `crates/elaris-core/src/shields.rs`, `crates/elaris-core/src/shields/` (`privacy.txt`, `payments.txt`)
- Worker & filter manager: `src/shields/mod.rs`, `src/shields/manager.rs`, `src/shields/worker.rs`
- App & engine wiring: `src/app/content_blocking.rs`, `src/app/shields.rs`, `src/app/shields_picker.rs`, `src/engine/runtime/session_settings.rs`, `src/ladybird/bridge/shields.rs`
- UI: `src/ui/internal/settings/blocking.rs`, `src/ui/site_permissions/`
- Reference docs: [docs/content-blocking.md](../../../../docs/content-blocking.md), [docs/shields-syntax.md](../../../../docs/shields-syntax.md), [bridge/README.md](../../../../bridge/README.md#elaris-shields)

## How to verify

- Crate & app tests:
  - `cargo test --locked -p elaris-core shields`
  - `cargo test --locked --bin elaris shields`
  - `cargo test --locked --bin elaris site_controls`
- Screenshots: `./elaris shots --only site-shields` and `./elaris shots --only page-blocked`
- Engine verification (with Ladybird): confirm blocking, pausing and element hiding on a real page in an isolated profile (`ELARIS_DATA_DIR`), and run Shields C++/bridge checks per [bridge/README.md](../../../../bridge/README.md#elaris-shields). UI-only builds do not download or apply filter lists.
