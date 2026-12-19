// SPDX-License-Identifier: GPL-3.0-only

//! The ring the passkey sheet draws once a phone has the request: it turns while the phone works,
//! and on success it closes and a check draws inside it. Each part is its own keyed canvas, so the
//! stage it belongs to mounts and removes it with its own transition.

use elaris_ui::{El, LineCap, Shape, Transition, canvas_with, el};

use crate::ui::theme::{self, Theme};

/// Points around the ring, clockwise from the top, so a stroke drawn on traces it like a clock hand.
const SEGMENTS: usize = 96;

/// The parts of the ring a stage shows, all in the same square.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ring {
    /// A phone works on the request: an arc turns over a faint track.
    Turning,
    /// The ceremony succeeded: the ring closes, then the check draws.
    Closed,
}

pub(super) fn view(ring: Ring, theme: &Theme) -> El {
    let accent = theme.accent;
    let side = theme::PASSKEY_RING_SIDE;
    let mut square = el().key("passkey-ring").size(side, side).child(
        // The track stays through both stages, so the ring reads as one object that closes.
        part("passkey-ring-track", move |shape, [w, h]| {
            shape.stroke_with(
                circle([w, h], 1.0),
                true,
                theme::PASSKEY_RING_STROKE,
                LineCap::Round,
                accent.alpha(theme::PASSKEY_RING_TRACK_ALPHA),
            )
        }),
    );
    square = match ring {
        Ring::Turning => square.child(
            part("passkey-ring-arc", move |shape, size| {
                shape.stroke(
                    circle(size, theme::PASSKEY_RING_ARC),
                    theme::PASSKEY_RING_STROKE,
                    accent,
                )
            })
            .looping(elaris_ui::LoopSpec::rotation(theme::PASSKEY_RING_PERIOD))
            .transition(Transition::opacity().springs(theme::PASSKEY_STAGE_SPRINGS)),
        ),
        Ring::Closed => square
            .child(
                part("passkey-ring-closed", move |shape, size| {
                    shape.stroke(circle(size, 1.0), theme::PASSKEY_RING_STROKE, accent)
                })
                .transition(Transition::draw().springs(theme::PASSKEY_RING_CLOSE)),
            )
            .child(
                part("passkey-check", move |shape, size| {
                    shape.stroke(check(size), theme::PASSKEY_RING_STROKE, accent)
                })
                .transition(Transition::draw().springs(theme::PASSKEY_CHECK_DRAW))
                .enter_delay(theme::PASSKEY_CHECK_DELAY),
            ),
    };
    square.a11y_hidden()
}

/// One stroke of the ring, filling the square it shares with the others.
fn part(key: &'static str, draw: impl Fn(Shape, [f32; 2]) -> Shape + 'static) -> El {
    canvas_with(move |size, _| draw(Shape::new(), size))
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
}

/// `share` of a circle inset by half the stroke, clockwise from the top.
fn circle([width, height]: [f32; 2], share: f32) -> Vec<[f32; 2]> {
    let radius = (width.min(height) - theme::PASSKEY_RING_STROKE) / 2.0;
    let centre = [width / 2.0, height / 2.0];
    let steps = (SEGMENTS as f32 * share).round().max(1.0) as usize;
    (0..=steps)
        .map(|step| {
            let angle = std::f32::consts::TAU * share * step as f32 / steps as f32
                - std::f32::consts::FRAC_PI_2;
            [
                centre[0] + radius * angle.cos(),
                centre[1] + radius * angle.sin(),
            ]
        })
        .collect()
}

/// A check centred in the ring, drawn from its short stroke into its long one.
fn check([width, height]: [f32; 2]) -> Vec<[f32; 2]> {
    let side = width.min(height);
    let origin = [(width - side) / 2.0, (height - side) / 2.0];
    [[0.3, 0.52], [0.44, 0.65], [0.7, 0.38]]
        .map(|[x, y]| [origin[0] + x * side, origin[1] + y * side])
        .to_vec()
}
