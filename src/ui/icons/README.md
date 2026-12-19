# UI icons

Each Rune icon lives in its own Rust module in this folder. To add one:

1. Add `name.rs` with a `pub(crate) static NAME: Icon`, using `super::icon`.
2. Register it in `mod.rs` with `icon_module!(name, NAME);`.
3. Import it at call sites as `crate::ui::icons::NAME` (or `icons::NAME` where the module is already in scope).

Lunicons SVG paths use a 24-unit view box. Wrap their paths in a group scaled by `0.6666667` to fit Rune's 16-unit icon canvas. Keep custom artwork, platform-specific glyphs, and brand marks as separate modules when they have no suitable Lune equivalent.
