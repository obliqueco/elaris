# Browser and file import

## How users reach it

- **First-run onboarding**: select a detected browser during setup (replay with `./elaris run --ui --onboarding`).
- **Settings**: **Settings → Bookmarks & import** (`elaris://settings/bookmarks`) to import from a detected browser (Chromium/Firefox variants, Arc, Safari, Dia, Ardia, Zen), toggle **Include open tabs** / **Include browsing history**, import a Netscape HTML bookmarks file or Dia Markdown export under **Import from a file**, or export bookmarks.

## Main code locations

- Parsers & migration logic: `crates/elaris-bookmark-import/src/` (`lib.rs`, `chromium.rs`, `firefox.rs`, `safari.rs`, `arc.rs`, `ardia.rs`, `netscape.rs`, `tabs.rs`, `history.rs`, `migration.rs`, `merge.rs`)
- App orchestration: `src/app/bookmark_import.rs`, `src/app/bookmark_import/`, `src/app/onboarding.rs`
- UI: `src/ui/internal/settings/bookmarks.rs`, `src/ui/onboarding.rs`, `src/ui/onboarding/`
- Reference docs: [docs/browser-import.md](../../../../docs/browser-import.md), [docs/arc-migration.md](../../../../docs/arc-migration.md)

## How to verify

- Crate & app tests:
  - `cargo test --locked -p elaris-bookmark-import`
  - `cargo test --locked --bin elaris bookmark_import`
- Screenshots: `./elaris shots --only onboarding-import` and `./elaris shots --only settings-bookmarks`
- Manual check: run `./elaris run --ui --onboarding` with an isolated `ELARIS_DATA_DIR`, or import a fixture HTML/Markdown file from **Settings → Bookmarks & import** and verify the import summary rows, bookmarks, and created Spaces/folders.
