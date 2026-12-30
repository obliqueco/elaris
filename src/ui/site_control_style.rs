// SPDX-License-Identifier: GPL-3.0-only

//! Shared dimensions for the Site Control Centre.

use elaris_ui::TextStyle;
use elaris_ui::tok::space;

pub(crate) const WIDTH: f32 = 240.0;
/// The panel's padding. Every inner surface is concentric with the panel: its radius is the
/// panel's less this padding.
pub(crate) const PADDING: f32 = space::S2 + 2.0;
pub(crate) const OUTER_RADIUS: f32 = 16.0;
pub(crate) const INNER_RADIUS: f32 = OUTER_RADIUS - PADDING;
/// Where every icon and line of text starts inside the padded panel, so they share one edge.
pub(crate) const INSET: f32 = space::S2;
pub(crate) const ACTION_HEIGHT: f32 = 32.0;
pub(crate) const EXTENSION_COLUMNS: usize = 5;
pub(crate) const EXTENSION_HEIGHT: f32 = OVERFLOW_SIZE;
pub(crate) const ACTION_GAP: f32 = space::S2;
pub(crate) const HEADER_HEIGHT: f32 = 44.0;
pub(crate) const FOOTER_HEIGHT: f32 =
    ORIGIN.line_height + ROW_GAP + SUBTITLE.line_height + space::S2;
pub(crate) const ROW_HEIGHT: f32 = 32.0;
pub(crate) const CYCLE_ROW_HEIGHT: f32 = 28.0;
pub(crate) const ROW_ICON_WELL: f32 = 24.0;
pub(crate) const OVERFLOW_SIZE: f32 = 32.0;
pub(crate) const ACTION_GLYPH: f32 = 18.0;
pub(crate) const ROW_GLYPH: f32 = 15.0;
pub(crate) const ROW_GAP: f32 = 2.0;
pub(crate) const ICON_GAP: f32 = space::S2;
pub(crate) const SECTION_GAP: f32 = space::S3;
pub(crate) const CAPTION_HEIGHT: f32 = 24.0;
/// A note has room for this many lines, which the native popover's height counts on. In the panel
/// Elaris draws, a longer one takes more.
pub(crate) const NOTE_LINES: f32 = 2.0;
pub(crate) const NOTE_LINE_HEIGHT: f32 = 18.0;
pub(crate) const NOTE_HEIGHT: f32 = NOTE_LINES * NOTE_LINE_HEIGHT + SECTION_GAP;
/// The security page's explanation takes this many lines, for the same reason.
pub(crate) const EXPLANATION_HEIGHT: f32 = 4.0 * 16.0;
pub(crate) const TITLE: TextStyle = TextStyle::new(13.0, 600.0).lh(17.0);
pub(crate) const ROW_TITLE: TextStyle = TextStyle::new(13.0, 500.0).lh(17.0);
pub(crate) const ORIGIN: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
pub(crate) const SUBTITLE: TextStyle = TextStyle::new(11.5, 400.0).lh(15.0);
pub(crate) const CAPTION: TextStyle = TextStyle::new(14.0, 600.0).lh(18.0);

/// Each extension tile's width in a panel `panel` wide.
pub(crate) fn extension_width(panel: f32) -> f32 {
    (panel - 2.0 * PADDING - (EXTENSION_COLUMNS - 1) as f32 * ACTION_GAP) / EXTENSION_COLUMNS as f32
}

#[cfg(test)]
mod tests {
    use elaris_ui::Color;

    fn luminance(color: Color) -> f32 {
        // Color already stores straight-alpha linear sRGB.
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (lighter, darker) = if luminance(a) > luminance(b) {
            (luminance(a), luminance(b))
        } else {
            (luminance(b), luminance(a))
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    fn composite(foreground: Color, background: Color) -> Color {
        Color {
            r: foreground.r * foreground.a + background.r * (1.0 - foreground.a),
            g: foreground.g * foreground.a + background.g * (1.0 - foreground.a),
            b: foreground.b * foreground.a + background.b * (1.0 - foreground.a),
            a: 1.0,
        }
    }

    #[test]
    fn site_control_labels_and_warnings_contrast_with_their_surfaces() {
        for dark in [false, true] {
            let theme = super::super::theme::palette(dark, false, 100);
            let card = composite(theme.overlay_control, theme.overlay_panel);
            assert!(contrast(theme.text_muted, theme.overlay_panel) >= 4.5);
            assert!(contrast(theme.text_muted, card) >= 4.5);
            assert!(contrast(theme.icon, card) >= 3.0);
            assert!(contrast(theme.danger, card) >= 3.0);
            assert!(contrast(theme.text, card) >= 4.5);
        }
    }
}
