// SPDX-License-Identifier: GPL-3.0-only

//! The Passport card, drawn from a [`Card`] alone. The page, its dialogs and the exported image all
//! draw it here, so a shared image matches what the browser shows.

use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};

use elaris_core::passport::card::Card;
use elaris_core::passport::stamps::{CATALOGUE, StampDefinition};
use elaris_core::passport::{Artwork, Palette};
use elaris_ui::{
    Beat, Color, Easing, El, Image, ImageCache, Sequence, SurfaceFit, TextStyle, col, el, row, text,
};

use super::style::{PassportStyle, passport_style};

/// The width every measurement below is drawn at; a card of another width scales them all.
pub(crate) const BASE_WIDTH: f32 = 360.0;
/// Height over width, as a printed membership card stands.
pub(crate) const ASPECT: f32 = 1.38;

const PADDING: f32 = 24.0;
const CORNER: f32 = 18.0;
const ART_HEIGHT: f32 = 228.0;
const ART_FOOT_CORNER: f32 = 10.0;
const HORIZON_CORNER: f32 = 16.0;
const NAME_GAP: f32 = 22.0;
const DESIGNATION_GAP: f32 = 6.0;
const STAMP: f32 = 70.0;
/// How far each stamp tucks under the one before, as stamps pressed by hand overlap.
const STAMP_OVERLAP: f32 = 26.0;
/// The clear margin around each stamp's ink, as a share of its artwork, pulled back so the first
/// stamp's ink lines up with the name and footer.
const STAMP_INSET: f32 = 0.11;
/// Earlier stamps' ink, a little faded beside the newest.
const FADED_INK: f32 = 0.72;
const FOOTER_GAP: f32 = 14.0;
const PILL_HEIGHT: f32 = 24.0;
const PILL_CORNER: f32 = 6.0;
const PILL_PADDING: f32 = 9.0;
const HATCH_WIDTH: f32 = 18.0;

/// A stamp pressed onto the card: dropped from above at an angle, squashed on impact, then settled
/// with a small spring.
const IMPRESSION: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).scale(1.55).rotate(-0.32),
    Beat::new(0.16)
        .scale(0.9)
        .rotate(0.05)
        .easing(Easing::EASE_IN),
    Beat::new(0.3)
        .scale(1.04)
        .rotate(-0.02)
        .easing(Easing::EASE_OUT),
    Beat::new(0.44)
        .scale(0.99)
        .rotate(0.006)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(0.58).easing(Easing::EASE_OUT),
];
/// Before the first stamp lands, and between stamps landing together.
const IMPRESSION_DELAY: f64 = 0.3;
const IMPRESSION_STAGGER: f64 = 0.14;
/// How long the impressions of `count` stamps take to finish.
pub(crate) fn impression_seconds(count: usize) -> f64 {
    IMPRESSION_DELAY
        + IMPRESSION_STAGGER * count.saturating_sub(1) as f64
        + IMPRESSION[IMPRESSION.len() - 1].at
}

/// The size the scale factor `k` gives a measurement.
fn scaled(size: f32, weight: f32, k: f32) -> TextStyle {
    TextStyle::new(size * k, weight)
}

/// The card's corner radius at `width` points.
pub(crate) fn corner(width: f32) -> f32 {
    CORNER * width / BASE_WIDTH
}

/// The card at `width` points, with the few stamps it has room for. Stamps in `fresh` are pressed on
/// as it shows.
pub(crate) fn card(card: &Card, width: f32, fresh: &[&str]) -> El {
    let k = width / BASE_WIDTH;
    let style = passport_style(card.appearance.palette);
    let ink = style.ink;
    col()
        .key("passport-card")
        .size(width, width * ASPECT)
        .padding(PADDING * k)
        .fill(style.paper)
        .radius(corner(width))
        .continuous_corners()
        .role("img")
        .label(description(card))
        .child(artwork(&style, card.appearance.artwork, k))
        .child(title(card, ink, k))
        .child(el().grow(1.0))
        .child(stamps(card, k, fresh))
        .child(footer(card, ink, k).mt(FOOTER_GAP * k))
}

fn title(card: &Card, ink: Color, k: f32) -> El {
    col()
        .w_full()
        .mt(NAME_GAP * k)
        .child(
            text(&card.name)
                .key("passport-name")
                .font(scaled(28.0, 700.0, k).lh(32.0 * k).tracking(-0.4 * k))
                .color(ink)
                .wrap()
                .max_lines(2)
                .truncate()
                .w_full(),
        )
        .child(
            text(card.designation.to_uppercase())
                .key("passport-designation")
                .font(scaled(10.5, 600.0, k).tracking(2.4 * k))
                .color(ink)
                .single_line()
                .mt(DESIGNATION_GAP * k),
        )
}

/// What a screen reader says for the card.
fn description(card: &Card) -> String {
    let stamps = match card.stamps.len() {
        0 => "no stamps yet".to_owned(),
        1 => "1 stamp".to_owned(),
        count => format!("{count} stamps"),
    };
    format!(
        "Elaris Passport of {}, {}, member since {}, {stamps}",
        card.name, card.designation, card.joined.year
    )
}

fn artwork(style: &PassportStyle, artwork: Artwork, k: f32) -> El {
    let width = (BASE_WIDTH - 2.0 * PADDING) * k;
    let height = ART_HEIGHT * k;
    // Rune limits a corner to half the shorter side, so the arch is drawn as a shape as tall as
    // it is wide, rounded across its top, and the frame clips it to the artwork's height and feet.
    let foot = ART_FOOT_CORNER * k;
    let (shape_size, corners, frame) = match artwork {
        Artwork::Arch => (
            [width, width.max(height)],
            [width / 2.0, width / 2.0, 0.0, 0.0],
            [0.0, 0.0, foot, foot],
        ),
        Artwork::Orbit => ([height, height], [height / 2.0; 4], [0.0; 4]),
        Artwork::Horizon => ([width, height], [HORIZON_CORNER * k; 4], [0.0; 4]),
    };
    let [shape_width, shape_height] = shape_size;
    let [first, middle, last] = style.art;
    let shape = el()
        .key("passport-art")
        .size(shape_width, shape_height)
        .corners(corners)
        .linear_gradient(3.0 * PI / 4.0, [(0.0, first), (0.55, middle), (1.0, last)])
        .animate_layout()
        .child(
            // A soft light from the top left gives the colour depth without a second gradient hue.
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .corners(corners)
                .radial_gradient(
                    [0.3, 0.18],
                    [shape_width * 0.75, height * 0.8],
                    [
                        (0.0, Color::WHITE.alpha(0.24)),
                        (1.0, Color::WHITE.alpha(0.0)),
                    ],
                ),
        )
        .a11y_hidden();
    row()
        .w(width)
        .h(height)
        .justify_center()
        .items_start()
        .clip_corners(frame)
        .child(shape)
}

fn stamps(card: &Card, k: f32, fresh: &[&str]) -> El {
    let size = STAMP * k;
    let landing: Vec<&str> = card
        .featured()
        .iter()
        .map(|stamp| stamp.definition.id)
        .filter(|id| fresh.contains(id))
        .collect();
    let mut stamps = row().key("passport-stamps").h(size).w_full().center_y();
    for (index, held) in card.featured().iter().enumerate() {
        let definition = held.definition;
        let placement = held.placement;
        let newest = index + 1 == card.featured().len();
        // The first stamp sits on the text edge; later ones keep their hand-pressed nudge.
        let nudge = if index == 0 { 0.0 } else { placement.dx };
        let mut stamp = stamp(definition, size)
            .help(format!(
                "{} · {} · Collected {}",
                definition.name,
                definition.description,
                held.earned.long()
            ))
            .opacity(if newest { 1.0 } else { FADED_INK })
            .rotate(placement.rotate)
            .offset(
                (nudge - STAMP_OVERLAP * index as f32 - STAMP_INSET * STAMP) * k,
                placement.dy * k,
            );
        if let Some(order) = landing.iter().position(|id| *id == definition.id) {
            stamp = stamp.sequence(
                Sequence::new(IMPRESSION)
                    .delay(IMPRESSION_DELAY + IMPRESSION_STAGGER * order as f64),
            );
        }
        stamps = stamps.child(stamp);
    }
    stamps
}

/// One stamp in its original ink.
fn stamp(definition: &StampDefinition, size: f32) -> El {
    el().key(format!("passport-stamp-{}", definition.id))
        .size(size, size)
        .pixels_fit(stamp_image(definition).pixels(), SurfaceFit::Fit)
        .role("img")
        .label(definition.name)
}

fn footer(card: &Card, ink: Color, k: f32) -> El {
    let label = |copy: String, weight: f32, tracking: f32| {
        text(copy)
            .font(scaled(9.5, weight, k).tracking(tracking * k))
            .color(ink)
            .single_line()
    };
    let rule = k.max(1.0);
    let pill = row()
        .key("passport-membership")
        .h(PILL_HEIGHT * k)
        .center_y()
        .radius(PILL_CORNER * k)
        .border(rule, ink.alpha(0.85))
        .clip_rounded(PILL_CORNER * k)
        .child(label(card.edition.clone(), 650.0, 1.4).px(PILL_PADDING * k))
        .child(
            el().w(HATCH_WIDTH * k)
                .h_full()
                .border_sides([0.0, rule, 0.0, rule], ink.alpha(0.85))
                .pixels_tile(hatch_image().pixels(), [8.0 * k, 8.0 * k])
                .pixels_tint(ink.alpha(0.4))
                .a11y_hidden(),
        )
        .child(
            label(format!("Member since {}", card.joined.year), 500.0, 0.2).px(PILL_PADDING * k),
        );
    row()
        .w_full()
        .center_y()
        .justify_between()
        .child(pill)
        .child(
            col()
                .items_end()
                .child(label("ELARIS".into(), 650.0, 1.8))
                .child(label("BROWSER".into(), 650.0, 1.8)),
        )
}

/// A diagonal hatch tile, inked like the stamps.
const HATCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 8 8"><path d="M-2 2L2-2M0 8L8 0M6 10L10 6" stroke="#000" stroke-width="1"/></svg>"##;

fn hatch_image() -> &'static Image {
    static HATCH_IMAGE: OnceLock<Image> = OnceLock::new();
    HATCH_IMAGE.get_or_init(|| load(HATCH.as_bytes()))
}

fn stamp_image(definition: &StampDefinition) -> &'static Image {
    static STAMPS: OnceLock<Vec<OnceLock<Image>>> = OnceLock::new();
    // Decoded once, on first use; the renderer keeps prefiltered mips for smooth scaling.
    let images = STAMPS.get_or_init(|| CATALOGUE.iter().map(|_| OnceLock::new()).collect());
    let index = CATALOGUE
        .iter()
        .position(|stamp| stamp.id == definition.id)
        .expect("stamps come from the catalogue");
    images[index].get_or_init(|| load(definition.artwork))
}

fn images(card: &Card) -> impl Iterator<Item = &'static Image> + '_ {
    std::iter::once(hatch_image()).chain(
        card.featured()
            .iter()
            .map(|stamp| stamp_image(stamp.definition)),
    )
}

/// Queues the visible artwork without blocking or skipping later stamps while the first loads.
pub(crate) fn artwork_pending(card: &Card) -> bool {
    let mut pending = false;
    for image in images(card) {
        pending |= !image.is_ready();
    }
    pending
}

/// Export has its own worker and must not capture a card with missing artwork.
pub(crate) fn wait_for_artwork(card: &Card) -> Result<(), String> {
    for image in images(card) {
        image.wait().map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn load(bytes: &'static [u8]) -> Image {
    static CACHE: OnceLock<ImageCache> = OnceLock::new();
    CACHE
        .get_or_init(|| ImageCache::new(Arc::new(crate::app::AppState::passport_artwork_changed)))
        .load(bytes)
}

/// A small swatch of a palette's artwork, for choosing it.
pub(crate) fn swatch(palette: Palette, size: f32) -> El {
    let [first, middle, last] = passport_style(palette).art;
    el().size(size, size)
        .radius(size / 2.0)
        .linear_gradient(3.0 * PI / 4.0, [(0.0, first), (0.55, middle), (1.0, last)])
}
