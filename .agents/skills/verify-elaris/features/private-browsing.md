# Private browsing

## How users reach it

- **File → New Private Window**, the toolbar/app menu, or `⇧⌘N` (macOS) / `Ctrl+Shift+N` (Linux).
- Private windows show a private New Tab surface, keep an ephemeral private session shared only across open private windows of the same history group, and isolate private downloads until the last private window closes.

## Main code locations

- Context & session boundaries: `crates/elaris-core/src/context.rs`, `crates/elaris-core/src/downloads.rs`, `crates/elaris-session/src/windows.rs`
- App & browser policy: `src/app/window_sessions.rs`, `src/app/session.rs`, `src/browser/lifecycle.rs`, `src/browser/downloads.rs`, `src/shields/worker.rs`
- Engine lifecycle & reset: `src/engine/runtime/lifecycle.rs`, `bridge/src/`
- UI: `src/ui/internal/new_tab.rs`, `src/ui/downloads/`
- Reference docs: [docs/private-browsing.md](../../../../docs/private-browsing.md)

## How to verify

- Unit & app tests:
  - `cargo test --locked --bin elaris private`
  - `cargo test --locked --bin elaris session`
- Screenshots: `./elaris shots --only private` (covers `private`, `mini-private`, `visits-private`, `library-empty-private`)
- Engine check (with Ladybird): verify cookies/storage isolate from ordinary windows and reset after closing the last private window, and verify private downloads clear on last-window close while keeping saved files.
