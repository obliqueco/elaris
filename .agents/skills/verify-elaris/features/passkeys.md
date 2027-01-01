# Passkeys (WebAuthn)

## How users reach it

- Triggered automatically when a website in a secure context (`https://` or `http://localhost`) calls `navigator.credentials.create()` or `get()`.
- Elaris displays a modal sheet over the active page for account choice, security key, QR/phone pairing, PIN entry, status messages and ceremony success.

## Main code locations

- Bridge & C++ prompter: `bridge/src/passkey/passkey_prompter.cpp`, `bridge/src/passkey/passkey_prompter.h`, `bridge/patches/passkey-ceremony-succeeded.patch`
- Rust state & dispatch: `src/runtime/passkey.rs`, `src/engine/runtime/`
- UI modal sheet: `src/ui/passkey_prompt/` (`mod.rs`, `sheet.rs`, `qr.rs`, `ring.rs`, `copy.rs`)
- Reference docs: [docs/passkeys.md](../../../../docs/passkeys.md), [bridge/README.md](../../../../bridge/README.md#passkeys)

## How to verify

- App UI tests: `cargo test --locked --bin elaris passkey_sheet`
- Step & motion screenshots (light/dark):
  `ELARIS_PASSKEY_SHOTS=target/shots/passkey cargo test --locked passkey_screenshots -- --ignored`
- C++ bridge unit test (after `./elaris engine build --tests`):
  `ctest --test-dir build/cpp-ladybird --output-on-failure -R elaris_ladybird_passkey_prompter`
- Manual end-to-end check (requires Ladybird and localhost, never `file://`):
  ```sh
  python3 -m http.server 8123 --directory benchmarks
  ./elaris run http://localhost:8123/pages/passkeys.html
  ```
