// SPDX-License-Identifier: GPL-3.0-only

mod editor;
mod fields;
pub(crate) mod icon_picker;
mod stranded;
mod switcher;

use super::{icons, theme};
use elaris_ui::{Color, El, Icon, el};

const SYMBOLS: [(&str, &str, &Icon); 20] = [
    ("planet", "Elaris", &icons::PLANET),
    ("flask", "Flask", &icons::FLASK),
    ("graduation", "Graduation cap", &icons::GRADUATION),
    ("person", "Person", &icons::PERSON),
    ("lock", "Lock", &icons::LOCK),
    ("palette", "Palette", &icons::PALETTE),
    ("globe", "Globe", &icons::GLOBE),
    ("pizza", "Pizza", &icons::PIZZA),
    ("sun", "Sun", &icons::SUN),
    ("star", "Star", &icons::STAR_FILLED),
    ("camera", "Camera", &icons::CAMERA),
    ("folder", "Folder", &icons::FOLDER),
    ("location", "Place", &icons::LOCATION),
    ("activity", "Activity", &icons::ACTIVITY),
    ("layers", "Layers", &icons::LAYERS),
    ("moon", "Moon", &icons::MOON),
    ("dice", "Dice", &icons::DICE),
    ("keyboard", "Keyboard", &icons::KEYBOARD),
    ("microphone", "Microphone", &icons::MICROPHONE),
    ("grid", "Grid", &icons::GRID),
];

/// Fit only identity glyphs to their ink, including strokes. The same artwork in
/// other controls keeps its original view box.
fn fitted(glyph: &Icon) -> String {
    if glyph.view == 0.0 {
        return glyph.body.to_owned();
    }
    const SIZE: usize = 128;
    let mut lo = [SIZE; 2];
    let mut hi = [0; 2];
    for (i, alpha) in elaris_ui::text::icon_coverage(glyph, SIZE as u32)
        .into_iter()
        .enumerate()
    {
        if alpha == 0 {
            continue;
        }
        for (axis, value) in [i % SIZE, i / SIZE].into_iter().enumerate() {
            lo[axis] = lo[axis].min(value);
            hi[axis] = hi[axis].max(value + 1);
        }
    }
    if hi[0] == 0 {
        return format!(
            r#"<svg viewBox="0 0 {0} {0}">{1}</svg>"#,
            glyph.view, glyph.body
        );
    }
    let unit = glyph.view / SIZE as f32;
    let side = ((hi[0] - lo[0]).max(hi[1] - lo[1]) + 2) as f32 * unit;
    let origin = |i: usize| ((lo[i] + hi[i]) as f32 * unit - side) / 2.0;
    format!(
        r#"<svg viewBox="{} {} {side} {side}">{}</svg>"#,
        origin(0),
        origin(1),
        glyph.body
    )
}

pub(super) fn symbol(token: Option<&str>) -> Option<&'static Icon> {
    use std::sync::LazyLock;
    static BODIES: LazyLock<[String; SYMBOLS.len()]> =
        LazyLock::new(|| SYMBOLS.map(|(_, _, glyph)| fitted(glyph)));
    static GLYPHS: LazyLock<[Icon; SYMBOLS.len()]> =
        LazyLock::new(|| std::array::from_fn(|i| Icon::svg(SYMBOLS[i].0, &BODIES[i])));
    let token = token?;
    SYMBOLS
        .iter()
        .position(|entry| entry.0 == token)
        .map(|i| &GLYPHS[i])
}

pub(super) fn dot(cell: f32, color: Color) -> El {
    let diameter = theme::SPACE_DOT_SQUEEZED.min((cell - 2.0).max(0.0));
    el().size(diameter, diameter)
        .radius(diameter / 2.0)
        .fill(color)
}

pub(super) use editor::{EDITOR_WIDTH, view as editor};
#[cfg(test)]
pub(crate) use fields::engine_options;
pub(super) use switcher::{management_menu, mark, space_items, switcher, titlebar_width};
