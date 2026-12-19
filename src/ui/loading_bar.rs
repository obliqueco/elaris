//! The page-load progress bar along the bottom edge of the address field: an accent fill,
//! glowing brightest at its leading tip and clipped to the field's shape. It grows in from
//! zero, creeps toward each next milestone (quickly, then slower as it nears), sweeps a soft
//! pulse across the field while loading, and on completion sprints to the end before fading away.

use std::f32::consts::FRAC_PI_2;

use elaris_ui::{Anim, AnimExt, Color, Easing, El, LoopSpec, MotionSource, el};

use crate::tab::Tab;
use crate::ui::theme::{self, Theme};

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
    if progress.value <= 0.0 {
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
        .h(theme::LOADING_LINE_HEIGHT)
        .frame_motion(motion)
        .fill(theme.accent.alpha(theme::LOADING_TRAIL_ALPHA))
        .blur(theme::LOADING_TRAIL_BLUR);
    // A faint, softened streak above the line gives the glass a reflected edge to catch.
    let reflection = el()
        .pin(
            Some(0.0),
            None,
            Some(0.0),
            Some(theme::LOADING_LINE_HEIGHT + 2.0),
        )
        .h(theme::LOADING_REFLECTION_HEIGHT)
        .frame_motion(motion)
        .linear_gradient(
            FRAC_PI_2,
            [
                (0.0, theme.accent.alpha(0.0)),
                (
                    0.55,
                    theme.accent.alpha(theme::LOADING_REFLECTION_ALPHA * 0.35),
                ),
                (
                    theme::LOADING_TIP_START,
                    theme.accent.alpha(theme::LOADING_REFLECTION_ALPHA),
                ),
                (1.0, tip.alpha(theme::LOADING_REFLECTION_ALPHA * 1.5)),
            ],
        )
        .blur(theme::LOADING_REFLECTION_BLUR);
    let line = el()
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(theme::LOADING_LINE_HEIGHT)
        .frame_motion(motion)
        .linear_gradient(
            FRAC_PI_2,
            [
                (0.0, theme.accent.alpha(theme::LOADING_TAIL_ALPHA)),
                (theme::LOADING_TIP_START, theme.accent),
                (1.0, tip),
            ],
        );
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
        let pulse = el()
            .pin(Some(0.0), None, Some(0.0), Some(0.0))
            .h(theme::LOADING_LINE_HEIGHT)
            .linear_gradient(
                FRAC_PI_2,
                [
                    (0.0, tip.alpha(0.0)),
                    (0.5, tip.alpha(theme::LOADING_SWEEP_ALPHA)),
                    (1.0, tip.alpha(0.0)),
                ],
            )
            .blur(theme::LOADING_SWEEP_BLUR)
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
    let fill = el()
        .key(format!("{scope}-fill-{:?}", tab.id()))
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
        })
        .child(trail)
        .child(reflection)
        .child(bloom)
        .child(core)
        .child(line);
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
