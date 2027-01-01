# Appearance and toolbar customisation

## How users reach it

- **Appearance settings**: **Settings → Appearance** (`elaris://settings/appearance`) for Space colours, glass, transparency, grain, **UI scale** (75%–125%, independent of page zoom), fonts, **Force dark mode on websites**, **Page style** and Reduce Motion. (**Use webpage themes** is under **Settings → Experimental**; Increase Contrast follows the OS setting.)
- **Theme mixer**: right-click empty sidebar space → **Customize…**, open **More tools → Customize Appearance…**, or go to **Settings → Appearance → Space colours → Customize…** for Light/System/Dark mode, colours, transparency and grain.
- **Layout presets & controls**: right-click empty sidebar space or open **More tools → Browser Layout** for named presets, or **Settings → Tabs & sidebar** (`elaris://settings/layout`) for vertical sidebar vs horizontal tab bar, compact mode and sidebar placement.
- **Customize Toolbar**: right-click empty sidebar space → **Customize Toolbar…**, or toolbar menu → **More tools → Customize Toolbar…** to drag toolbar buttons and spacers between areas.

## Main code locations

- Core appearance & settings: `crates/elaris-core/src/appearance.rs`, `crates/elaris-core/src/settings.rs`
- Theme tokens & mixing: `src/ui/theme.rs`, `src/ui/theme/` (`tokens.rs`, `mix.rs`, `menu.rs`, `font.rs`, `webpage.rs`)
- Theme mixer, toolbar & Settings UI: `src/ui/customize/`, `src/ui/toolbar.rs`, `src/ui/toolbar/`, `src/ui/internal/settings/appearance.rs`, `src/ui/internal/settings/layout.rs`, `src/ui/internal/settings/preview.rs`, `src/app/webpage_theme.rs`
- Reference docs: [docs/ui-design.md](../../../../docs/ui-design.md), [docs/configuration.md](../../../../docs/configuration.md)

## How to verify

- App & theme tests:
  - `cargo test --locked --bin elaris ui::theme::tests`
  - `cargo test --locked --bin elaris ui::customize`
  - `cargo test --locked --bin elaris ui::toolbar`
- Screenshots: `./elaris shots --only settings-appearance`, `./elaris shots --only settings-layout`, `./elaris shots --only settings-space-theme`, `./elaris shots --only settings-preview` (compare light and dark; add `--scale 1.25` for alignment and `--font "IBM Plex Mono"` for label fit).
- Interactive check: `./elaris run --ui --gallery` for shared controls, and `./elaris run --ui` to test dragging items in **Customize Toolbar…** and switching appearances in **Customize…**.
