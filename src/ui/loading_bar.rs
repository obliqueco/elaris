//! The page-load progress bar along the bottom edge of the address field: an accent fill,
//! glowing brightest at its leading tip and clipped to the field's shape. It grows in from
//! zero, creeps toward each next milestone (quickly, then slower as it nears), sweeps a soft
//! pulse across the field while loading, and on completion sprints to the end before fading away.
//!
//! None of its soft lights is a blurred layer: each would cost every frame of every page load
//! several passes. The trail is shadows of the line, and the reflection and the pulse are
//! [`Glows`], blurred once and held.

use std::f32::consts::FRAC_PI_2;

use elaris_ui::{Anim, AnimExt, Color, Easing, El, LoopSpec, MotionSource, Pixels, el};

use crate::app::AppState;
use crate::tab::Tab;
use crate::ui::theme::{self, Theme};

/// How many deviations of its blur a glow reaches either way; past them it is too faint to see.
const GLOW_REACH: f32 = 3.0;

thread_local! {
    static GLOWS: Glows = Glows::new();
}

/// Thin lines of light, blurred once: each holds how strong the light is along the line and falls
/// off as a Gaussian across it. Drawing one stretches it to its place and tints it, like a
/// one-colour icon.
#[derive(Clone)]
struct Glows {
    /// The reflection's accent, which hands over to its tip from [`theme::LOADING_TIP_START`] on.
    reflection: Pixels,
    reflection_tip: Pixels,
    pulse: Pixels,
}

impl Glows {
    fn new() -> Self {
        Self {
            reflection: glow(&[
                (0.0, 0.0),
                (0.55, 0.35),
                (theme::LOADING_TIP_START, 1.0),
                (1.0, 0.0),
            ]),
            reflection_tip: glow(&[(theme::LOADING_TIP_START, 0.0), (1.0, 1.0)]),
            pulse: glow(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]),
        }
    }
}

/// A line of light whose strength runs through `stops`, `(position, strength)` from its left end
/// to its right.
fn glow(stops: &[(f32, f32)]) -> Pixels {
    const WIDTH: u32 = 64;
    const HEIGHT: u32 = 16;
    let middle = |index: u32, count: u32| (index as f32 + 0.5) / count as f32;
    let along = |at: f32| {
        let next = stops.partition_point(|stop| stop.0 < at);
        if next == 0 || next == stops.len() {
            return stops[next.min(stops.len() - 1)].1;
        }
        let ((from, start), (to, end)) = (stops[next - 1], stops[next]);
        start + (end - start) * (at - from) / (to - from)
    };
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        let deviations = (middle(y, HEIGHT) * 2.0 - 1.0) * GLOW_REACH;
        let across = (-0.5 * deviations * deviations).exp();
        for x in 0..WIDTH {
            let strength = along(middle(x, WIDTH)) * across;
            rgba.extend_from_slice(&[255, 255, 255, (strength * 255.0).round() as u8]);
        }
    }
    Pixels::from_rgba(WIDTH, HEIGHT, rgba)
}

/// `light` in `color`, its brightest row `above` the field's bottom edge and `blur` its deviation,
/// reaching `past` the ends of the box it is placed in. That box is as tall as the bar's glow.
fn place_glow(light: &Pixels, color: Color, above: f32, blur: f32, past: f32) -> El {
    let reach = GLOW_REACH * blur;
    el().pin(
        Some(-past),
        Some(theme::LOADING_GLOW_RADIUS[1] - above - reach),
        Some(-past),
        Some(above - reach),
    )
    .pixels(light)
    .pixels_tint(color)
}

/// The bar for `tab`'s latest load, pinned inside a field of corner `radius`; place it as the
/// field's last child. `None` until the tab has started loading.
pub(in crate::ui) fn loading_bar(
    scope: &str,
    tab: &Tab,
    radius: f32,
    theme: &Theme,
    reduced: bool,
) -> Option<El> {
    let progress = tab.load_progress;
    if progress.value <= 0.0 && !progress.faded {
        return None;
    }
    // The line and the tip's glow are pinned to the fill's edge, so they share its curve rather
    // than racing ahead on the commit's default spring.
    let motion = if reduced || progress.resetting {
        Anim::INSTANT
    } else if progress.done() {
        theme::LOADING_FINISH
    } else {
        theme::LOADING_CREEP
    };
    let tip = theme.accent.mix(Color::WHITE, theme::LOADING_TIP_WHITE);
    // Let the whole progress trace spill softly into the glass, so the light doesn't live only
    // at the leading edge.
    let trail = el()
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(theme::LOADING_TRAIL_HEIGHT)
        .frame_motion(motion);
    let trail = [theme.accent, theme.accent, tip]
        .into_iter()
        .zip(theme::LOADING_TRAIL)
        .fold(trail, |trail, (light, (above, blur, alpha))| {
            trail.shadow(-above, blur, light.alpha(alpha))
        });
    let glows = GLOWS.with(Glows::clone);
    // A faint, softened streak above the line gives the glass a reflected edge to catch.
    let reflection = [
        (
            &glows.reflection,
            theme.accent.alpha(theme::LOADING_REFLECTION_ALPHA),
        ),
        (
            &glows.reflection_tip,
            tip.alpha(theme::LOADING_REFLECTION_ALPHA * 1.5),
        ),
    ]
    .map(|(light, color)| {
        let above = theme::LOADING_REFLECTION_ABOVE;
        place_glow(light, color, above, theme::LOADING_REFLECTION_BLUR, 0.0).frame_motion(motion)
    });
    let highlight = if theme.dark { Color::WHITE } else { tip };
    let falloff = el()
        .pin(None, None, Some(-theme::LOADING_TIP_FADE), Some(0.0))
        .w(theme::LOADING_TIP_FADE)
        .h(theme::LOADING_LINE_HEIGHT)
        .frame_motion(motion)
        .linear_gradient(
            FRAC_PI_2,
            [
                (0.0, highlight),
                (0.35, highlight.alpha(0.4)),
                (1.0, highlight.alpha(0.0)),
            ],
        );
    let line = el()
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(theme::LOADING_LINE_HEIGHT)
        .frame_motion(motion)
        .linear_gradient(
            FRAC_PI_2,
            [
                (0.0, theme.accent.alpha(theme::LOADING_TAIL_ALPHA)),
                (0.5, theme.accent),
                (
                    theme::LOADING_TIP_START,
                    if theme.dark { tip } else { theme.accent },
                ),
                (1.0, highlight),
            ],
        )
        .child(falloff);
    let bloom = el()
        .pin(None, None, Some(-theme::LOADING_GLOW_RADIUS[0]), Some(0.0))
        .w(2.0 * theme::LOADING_GLOW_RADIUS[0])
        .h(theme::LOADING_GLOW_RADIUS[1])
        .frame_motion(motion)
        .radial_gradient(
            [0.5, 1.0],
            theme::LOADING_GLOW_RADIUS,
            [
                (0.0, theme.accent.alpha(theme::LOADING_GLOW_ALPHA)),
                (1.0, theme.accent.alpha(0.0)),
            ],
        );
    let core = el()
        .pin(None, None, Some(-theme::LOADING_CORE_RADIUS[0]), Some(0.0))
        .w(2.0 * theme::LOADING_CORE_RADIUS[0])
        .h(theme::LOADING_CORE_RADIUS[1])
        .frame_motion(motion)
        .radial_gradient(
            [0.5, 1.0],
            theme::LOADING_CORE_RADIUS,
            [
                (0.0, tip.alpha(theme::LOADING_CORE_ALPHA)),
                (1.0, tip.alpha(0.0)),
            ],
        );
    let sweep = (!reduced && !progress.done()).then(|| {
        let pulse = place_glow(
            &glows.pulse,
            tip.alpha(theme::LOADING_SWEEP_ALPHA),
            theme::LOADING_LINE_HEIGHT / 2.0,
            theme::LOADING_SWEEP_BLUR,
            theme::LOADING_SWEEP_BLUR / 2.0,
        )
        .looping(LoopSpec::opacity(
            theme::LOADING_SWEEP_PERIOD,
            0.0,
            theme::LOADING_PULSE_LOW,
            1.0,
        ));

        el().key(format!("{scope}-sweep-{:?}", tab.id()))
            .pin(Some(0.0), None, None, Some(0.0))
            .w_frac(theme::LOADING_SWEEP_WIDTH)
            .h(theme::LOADING_GLOW_RADIUS[1])
            .looping(
                LoopSpec::slide(theme::LOADING_SWEEP_PERIOD, [-1.0, 0.0], [3.0, 0.0])
                    .easing(Easing::LINEAR),
            )
            .child(pulse)
    });

    // One fill per tab: a new load draws it empty for a frame, then it grows from there.
    let id = tab.id();
    let fill = el()
        .key(format!("{scope}-fill-{id:?}"))
        .pin(Some(0.0), None, None, Some(0.0))
        .w_frac(if progress.resetting {
            0.0
        } else {
            progress.target()
        })
        .h(theme::LOADING_GLOW_RADIUS[1])
        .frame_motion(motion)
        .opacity(if progress.done() { 0.0 } else { 1.0 })
        .opacity_motion(if progress.done() {
            theme::LOADING_FADE.delay(theme::LOADING_FADE_DELAY)
        } else {
            Anim::INSTANT
        });
    let fill = if progress.faded {
        fill
    } else {
        fill.child(trail)
            .children(reflection)
            .child(bloom)
            .child(core)
            .child(line)
    };
    let fill = if progress.resetting {
        fill.instant_changes()
    } else if progress.done() && !progress.faded {
        fill.on_motion_settled_tx(0, move |state: &mut AppState, _, _| {
            if let Some(tab) = state.browser.tab_mut(id) {
                tab.load_progress.retire();
            }
        })
    } else {
        fill
    };
    Some(
        el().key(format!("{scope}-loading"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .clip_rounded(radius)
            .continuous_corners()
            .a11y_hidden()
            .child(fill)
            .children(sweep)
            .diagnostic_animation_source(MotionSource::Loading),
    )
}
