// SPDX-License-Identifier: GPL-3.0-only

//! The Passport as an image to share. The card is laid out and drawn off screen by the same code
//! the page uses, at several times its on-screen size, so the image matches the browser's card.
//!
//! Only a [`Card`] goes in, so the image can't carry the Passport's identifier.

use elaris_core::passport::card::Card;
use elaris_ui::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use elaris_ui::{Cx, El, Env, Runtime, row};

use super::card::{ASPECT, BASE_WIDTH, card, wait_for_artwork};
use super::style::passport_style;

/// Device pixels per point in the exported image.
const SCALE: f32 = 3.0;
/// The backdrop around the card, in points.
const MARGIN: f32 = 36.0;

/// Straight sRGB RGBA pixels, row by row.
pub(crate) struct Rendered {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

impl Rendered {
    pub(crate) fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        elaris_ui::render::write_png(path, self.width, self.height, &self.rgba)
    }
}

struct Frame {
    card: Card,
}

fn view(frame: &Frame, _: &mut Cx<Frame>) -> El {
    row()
        .w_full()
        .h_full()
        .center()
        .fill(passport_style(frame.card.appearance.palette).backdrop)
        .child(card(&frame.card, BASE_WIDTH, &[]))
}

/// Draws `card` in the interface font `font` (as Settings stores it). This makes its own GPU device,
/// so call it off the interface thread.
pub(crate) fn render(card: Card, font: &str) -> Result<Rendered, String> {
    wait_for_artwork(&card)?;
    let size = (
        BASE_WIDTH + 2.0 * MARGIN,
        BASE_WIDTH * ASPECT + 2.0 * MARGIN,
    );
    let (width, height) = (
        (size.0 * SCALE).round() as u32,
        (size.1 * SCALE).round() as u32,
    );
    let gpu = Gpu::try_new(Gpu::instance(), None)?;
    let mut runtime = Runtime::new(
        Frame { card },
        view,
        size,
        Env {
            system_dark: false,
            scale: SCALE,
        },
    );
    let default = elaris_core::settings::DEFAULT_FONT;
    if font != default {
        runtime.set_font_families(&format!("{font}, {default}"), default);
    }
    runtime.frame(0.0);
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, width, height);
    renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut runtime);
    Ok(Rendered {
        width,
        height,
        rgba: target.read(&gpu.device),
    })
}

#[cfg(test)]
mod tests {
    use elaris_core::passport::stamps::AnniversaryWindow;
    use elaris_core::passport::{Passport, PassportId};

    /// Needs a GPU, so it runs on request: `cargo test -- --ignored passport_export`.
    /// Set `ELARIS_PASSPORT_EXPORT` to a path to keep the image for inspection.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn passport_export_draws_the_card_at_high_resolution() {
        const YEAR: u64 = 365 * 86_400;
        let mut passport = Passport::new(PassportId::generate(), 0, env!("ELARIS_BUILD_VERSION"));
        passport.set_display_name("Wolfeschlegelsteinhausen Bergerdorff", 1);
        passport.award_anniversaries(
            YEAR,
            Some(0),
            &[AnniversaryWindow {
                year: 1,
                opens: YEAR,
                closes: YEAR + 86_400,
            }],
        );
        let card = passport.card();
        assert_eq!(card.stamps.len(), 2);
        let rendered = super::render(card, elaris_core::settings::DEFAULT_FONT).unwrap();
        assert!(rendered.width >= 1200 && rendered.height > rendered.width);
        assert_eq!(
            rendered.rgba.len(),
            (rendered.width * rendered.height * 4) as usize
        );
        let image =
            elaris_ui::ClipboardImage::from_rgba(rendered.width, rendered.height, &rendered.rgba)
                .expect("the exported card fits the clipboard image format");
        let clipboard = elaris_ui::clipboard::memory();
        clipboard.set_content(elaris_ui::ClipboardContent::default().with_image(image));
        assert!(clipboard.content().is_some());
        if let Some(path) = std::env::var_os("ELARIS_PASSPORT_EXPORT") {
            rendered.save(std::path::Path::new(&path)).unwrap();
        }
    }
}
