# Settings

## How users reach it

- Press `⌘,` (macOS) or `Ctrl+,` (Linux), open **Settings** from the toolbar/app menu, or navigate to `elaris://settings` (or a section route such as `elaris://settings/general`, `appearance`, `search`, `bookmarks`, `layout`, `sites`, `privacy`, `performance`, `keyboard`, `advanced`, `experimental`, `about`).
- Use the search field at the top of the Settings sidebar to filter settings across categories.
- Edit `config.toml` directly via **Settings → Advanced**, reload without restarting, or reset settings to defaults.

## Main code locations

- Model & TOML config: `crates/elaris-core/src/settings.rs`, `crates/elaris-core/src/config/`, `crates/elaris-session/src/internal.rs`
- App actions & search: `src/app/settings_actions.rs`, `src/app/settings_search.rs`, `src/app/settings_sharing.rs`, `src/runtime/storage/`
- UI views: `src/ui/internal/settings/mod.rs`, `nav.rs`, `shell.rs`, `search.rs`, `results.rs`, and per-category modules under `src/ui/internal/settings/`
- Reference docs: [docs/configuration.md](../../../../docs/configuration.md), [docs/internal-pages.md](../../../../docs/internal-pages.md)

## How to verify

- Domain & app tests:
  - `cargo test --locked -p elaris-core config`
  - `cargo test --locked --bin elaris settings`
- Screenshots: `./elaris shots --only settings` (categories, narrow/wide/min layouts, light/dark; add `--font "IBM Plex Mono"` to catch clipped labels), plus `./elaris shots --only search-results` and `./elaris shots --only empty-results` for Settings search.
- Manual check: open `elaris://settings` in `./elaris run --ui`, search for the changed setting, toggle it, verify `config.toml` updates and survives a reload/restart.
