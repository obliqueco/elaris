# Profiles and shared settings

## How users reach it

- **Create a profile**: open **New Space** (`⌥⌘N` / `Ctrl+Alt+N`, right-click empty sidebar space → **New Space…**, or **Settings → General → Spaces**) and toggle **Separate Profile**, or select **Share Profile with…** to reuse an existing profile.
- **Manage profiles & startup Space**: **Settings → General → Spaces** and **Start in** (`elaris://settings/general`).
- **Share settings across profiles**: **Settings → General → Share settings** (visible once a non-default profile exists; writes `shared-settings.toml` beside the default profile's `config.toml`).
- **Delete profile data**: delete the last Space using a separate profile and choose **Erase Space data**.

## Main code locations

- Core storage & isolation: `crates/elaris-core/src/profiles.rs`, `crates/elaris-core/src/profiles/`, `crates/elaris-core/src/context.rs`, `crates/elaris-core/src/shared_settings.rs`, `crates/elaris-migrator/`
- Runtime & app coordination: `src/runtime/profiles/`, `src/app/profile_actions.rs`, `src/app/space_profiles.rs`, `src/app/settings_sharing.rs`, `src/app/window_sessions.rs`
- UI: `src/ui/profiles.rs`, `src/ui/profiles/`, `src/ui/internal/settings/profiles.rs`, `src/ui/internal/settings/sharing.rs`
- Reference docs: [docs/browsing-contexts.md](../../../../docs/browsing-contexts.md), [docs/profile-migrations.md](../../../../docs/profile-migrations.md), [docs/configuration.md](../../../../docs/configuration.md#share-settings)

## How to verify

- Domain & app tests:
  - `cargo test --locked -p elaris-core profiles`
  - `cargo test --locked -p elaris-migrator`
  - `cargo test --locked --bin elaris profiles`
  - `cargo test --locked --bin elaris settings_isolation`
  - `cargo test --locked --bin elaris new_tab_profiles`
- Screenshots: `./elaris shots --only profiles`
- Engine boundary (with Ladybird): two-profile runtime tests under `src/engine/runtime/tests/two_profiles/`.
- Manual check: launch with isolated `ELARIS_DATA_DIR`, create a Space with a separate profile, confirm independent history/bookmarks/settings and test **Share settings** across windows.
