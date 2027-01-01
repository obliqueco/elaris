# Spaces and containers

## How users reach it

- **Create / edit**: press `⌥⌘N` / `Ctrl+Alt+N` (**New Space**), `⌥⇧⌘N` / `Ctrl+Shift+Alt+N` (**Edit Space**), right-click empty sidebar space → **New Space…**, open the toolbar menu → Space header → **New space**, or go to **Settings → General → Spaces** (`elaris://settings/general`).
- **Switch Spaces**: once two or more Spaces exist, the sidebar Space switcher, toolbar Spaces button, Space heading menu and **Move to Space** appear; also swipe between Spaces or press `⌥⌘,` / `⌥⌘.` (macOS) or `Ctrl+Alt+,` / `Ctrl+Alt+.` (Linux).
- **Containers**: enable **Settings → Experimental → Containers**. Assign a Space's container via **Settings → General → Spaces → (Space actions menu) → Container**, and manage containers under **Settings → General → Containers**. Use **Open in** from tab or link context menus, or **New Tab in** from the sidebar and New Tab menus.
- **Space theme**: right-click empty sidebar space → **Customize…**, or open **Settings → Appearance → Space colours → Customize…**.

## Main code locations

- Session model & catalog: `crates/elaris-session/src/spaces.rs`, `crates/elaris-session/src/catalog.rs`
- Browser & app actions: `src/browser/spaces.rs`, `src/app/space_actions.rs`, `src/app/space_catalog.rs`, `src/app/space_delete.rs`, `src/app/space_profiles.rs`, `src/app/space_swipe.rs`, `src/app/containers.rs`
- UI: `src/ui/spaces.rs`, `src/ui/spaces/`, `src/ui/customize/`, `src/ui/internal/settings/profiles.rs`
- Reference docs: [docs/browsing-contexts.md](../../../../docs/browsing-contexts.md), [docs/profiles-spaces-containers-plan.md](../../../../docs/profiles-spaces-containers-plan.md)

## How to verify

- Unit & app tests:
  - `cargo test --locked -p elaris-session spaces`
  - `cargo test --locked --bin elaris spaces`
  - `cargo test --locked --bin elaris containers`
  - `cargo test --locked --bin elaris space_delete`
  - `cargo test --locked --bin elaris space_swipe`
- Screenshots: `./elaris shots --only spaces`, `./elaris shots --only containers` and `./elaris shots --only settings-space-theme`
- Manual check (isolated `ELARIS_DATA_DIR`): create a second Space (verify the switcher appears), switch Spaces, customise its theme via **Customize…**, delete a Space and check tab migration/erasure behaviour.
