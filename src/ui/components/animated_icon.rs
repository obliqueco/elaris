// SPDX-License-Identifier: GPL-3.0-only

//! Icons that play a short animation while hovered. An `AnimatedIcon` pairs a static rest glyph
//! with a motion glyph whose SMIL `<animate>` elements Rune plays on mount. While the pointer is
//! over the control, the motion glyph replaces the rest glyph under its own key, so each hover
//! mounts it afresh and it plays from the start. Off the hover, the rest glyph returns in the
//! same pose the motion glyph starts and ends in.
//!
//! Motion glyphs are hand-written SMIL, ported from the motion of lucide-animated (MIT). Add a
//! motion glyph with a `static` `Icon` whose body animates only `currentColor` shapes.

use elaris_ui::{Color, Drag, El, Icon, MotionSource, Phase, Spring, Transition, Tx, el, icon};
use std::time::Duration;

use crate::app::AppState;

/// A glyph that plays `motion` while its owner is hovered and shows `rest` otherwise. The owner
/// is the element that carries the hover handler, so the same icon can appear twice on screen
/// (a toolbar button and a menu row) and each plays only for its own hover.
pub(crate) struct AnimatedIcon {
    rest: &'static Icon,
    motion: &'static Icon,
    pressed: Option<&'static Icon>,
    duration: Duration,
}

impl AnimatedIcon {
    /// `duration` mirrors the motion glyph's SMIL duration so hover exits can let it finish.
    const fn with_pressed(
        rest: &'static Icon,
        motion: &'static Icon,
        pressed: &'static Icon,
        duration: Duration,
    ) -> Self {
        Self {
            rest,
            motion,
            pressed: Some(pressed),
            duration,
        }
    }
}

/// A mounted motion glyph and the time at which its SMIL animation finishes.
pub(crate) struct Run {
    generation: u64,
    until: f64,
}

/// Adds a short runway after hover ends, accounting for the next UI frame mounting SMIL.
const RUNWAY: Duration = Duration::from_millis(20);

/// Records `owner` as hovered on each pointer change. Leaving clears only the owner that was
/// hovered, while its motion glyph remains mounted until its SMIL run finishes.
pub(crate) fn hover_change(
    owner: impl Into<String>,
    animated: &'static AnimatedIcon,
) -> impl Fn(&mut AppState, bool, &mut Tx) + 'static {
    let owner = owner.into();
    move |state, inside, tx| {
        if set_hovered(&mut state.animated_icon_hover, &owner, inside) {
            if inside {
                if !state.reduced_motion() {
                    start(state, &owner, animated, tx.clock());
                    tx.wake_after(animated.duration + RUNWAY);
                }
            } else {
                finish_after_run(state, &owner, tx);
            }
            tx.animated();
        }
    }
}

/// Tracks the held pointer state for an icon control. The motion is a reversible held pose,
/// rather than a one-shot animation that restarts on every click.
pub(crate) fn press_change(
    owner: impl Into<String>,
) -> impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static {
    let owner = owner.into();
    move |state, drag, tx| {
        let pressed = match drag.phase {
            Phase::Down => true,
            Phase::Move => return,
            Phase::Up => false,
        };
        if pressed {
            state.animated_icon_pressed = Some(owner.clone());
        } else if state.animated_icon_pressed.as_deref() == Some(&owner) {
            state.animated_icon_pressed = None;
        } else {
            return;
        }
        tx.animated();
    }
}

/// Removes finished runs after the application poll, unless a hover or menu highlight still owns
/// the glyph. Returns whether rendering needs another commit.
pub(crate) fn settle(state: &mut AppState, clock: f64, tx: &mut Tx) -> bool {
    let hovered = state.animated_icon_hover.as_deref();
    let highlighted = state.context_menu_highlight.as_deref();
    let before = state.animated_icon_runs.len();
    state
        .animated_icon_runs
        .retain(|owner, run| keep_run(owner, run, clock, hovered, highlighted));
    let changed = before != state.animated_icon_runs.len();
    if changed {
        tx.animated();
    }
    changed
}

fn start(state: &mut AppState, owner: &str, animated: &'static AnimatedIcon, clock: f64) {
    state.animated_icon_sequence = state.animated_icon_sequence.wrapping_add(1);
    let generation = state.animated_icon_sequence;
    state.animated_icon_runs.insert(
        owner.to_owned(),
        Run {
            generation,
            until: clock + animated.duration.as_secs_f64() + RUNWAY.as_secs_f64(),
        },
    );
}

fn keep_run(
    owner: &str,
    run: &Run,
    clock: f64,
    hovered: Option<&str>,
    highlighted: Option<&str>,
) -> bool {
    clock < run.until || hovered == Some(owner) || highlighted == Some(owner)
}

fn finish_after_run(state: &mut AppState, owner: &str, tx: &mut Tx) {
    let Some(run) = state.animated_icon_runs.get(owner) else {
        return;
    };
    let remaining = run.until - tx.clock();
    if remaining > 0.0 {
        tx.wake_after(Duration::from_secs_f64(remaining));
    } else {
        state.animated_icon_runs.remove(owner);
    }
}

/// Updates `slot` for a pointer change on `owner`, returning whether it changed.
fn set_hovered(slot: &mut Option<String>, owner: &str, inside: bool) -> bool {
    let hovered = slot.as_deref() == Some(owner);
    if inside {
        if hovered {
            return false;
        }
        *slot = Some(owner.to_owned());
        true
    } else if hovered {
        *slot = None;
        true
    } else {
        false
    }
}

/// `icon` at `size`: its motion glyph while `owner` is hovered (and not `reduced`), its rest glyph
/// otherwise. `key` names the element and is suffixed per variant, so the two keep separate
/// nodes and the motion glyph replays on each hover.
pub(crate) fn glyph(
    state: &AppState,
    animated: &'static AnimatedIcon,
    owner: &str,
    key: &str,
    size: f32,
    color: Color,
    reduced: bool,
) -> El {
    // A menu row also plays while it is the keyboard-focused row, which is how a menu opened under
    // a still pointer shows its first row before the pointer moves.
    let run = state.animated_icon_runs.get(owner);
    let hovered = !reduced
        && (state.animated_icon_hover.as_deref() == Some(owner)
            || state.context_menu_highlight.as_deref() == Some(owner)
            || run.is_some());
    let pressed = !reduced && state.animated_icon_pressed.as_deref() == Some(owner);
    if let Some(arrow) = animated.pressed {
        return download_glyph(key, size, color, reduced, pressed, arrow)
            .diagnostic_animation_source(MotionSource::AnimatedIcons);
    }
    let (glyph, variant) = if hovered {
        (animated.motion, "motion")
    } else {
        (animated.rest, "rest")
    };
    // Swapping glyphs remounts the element, so it must not fade in: that flickers on every hover.
    let generation = run.map_or(0, |run| run.generation);
    icon(glyph, size)
        .key(format!("{key}-{variant}-{}-{generation}", glyph.name))
        .color(color)
        .transition(Transition::none())
        .diagnostic_animation_source(MotionSource::AnimatedIcons)
}

fn download_glyph(
    key: &str,
    size: f32,
    color: Color,
    reduced: bool,
    pressed: bool,
    arrow: &'static Icon,
) -> El {
    let motion = if reduced {
        Spring::NONE
    } else {
        Spring::new(0.35, 0.3)
    };
    let tray = el()
        .key(format!("{key}-tray"))
        .size(size, size)
        .center()
        .child(icon(&DOWNLOAD_TRAY, size).color(color))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let arrow = el()
        .key(format!("{key}-arrow"))
        .size(size, size)
        .center()
        .child(icon(arrow, size).color(color))
        .offset(0.0, if pressed { 1.5 } else { 0.0 })
        .offset_motion(motion)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    el().key(format!("{key}-download"))
        .size(size, size)
        .child(tray)
        .child(arrow)
        .a11y_hidden()
        .transition(Transition::none())
}

static DOWNLOAD_TRAY: Icon = Icon {
    name: "download-tray",
    view: 16.0,
    body: r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 14v3a3 3 0 0 0 3 3h10a3 3 0 0 0 3-3v-3"/></g>"#,
};

static DOWNLOAD_PRESSED: Icon = Icon {
    name: "download-pressed-arrow",
    view: 16.0,
    body: r#"<g transform="scale(0.6666667)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3V15"/><path d="M7 10L12 15L17 10"/></g>"#,
};

pub(crate) static DOWNLOAD: AnimatedIcon = AnimatedIcon::with_pressed(
    &crate::ui::icons::DOWNLOAD,
    &crate::ui::icons::DOWNLOAD_MOTION,
    &DOWNLOAD_PRESSED,
    Duration::from_millis(500),
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_tracks_one_icon_and_ignores_leaves_of_others() {
        let mut slot = None;
        assert!(set_hovered(&mut slot, "reload", true));
        assert_eq!(slot.as_deref(), Some("reload"));
        // Entering the same owner again changes nothing.
        assert!(!set_hovered(&mut slot, "reload", true));
        // Leaving a different owner keeps the hovered one.
        assert!(!set_hovered(&mut slot, "other", false));
        assert_eq!(slot.as_deref(), Some("reload"));
        assert!(set_hovered(&mut slot, "reload", false));
        assert_eq!(slot, None);
    }

    #[test]
    fn two_owners_of_one_icon_hover_independently() {
        // The toolbar reload button and the Reload menu row share RELOAD; hovering one must not
        // play the other.
        let mut slot = None;
        assert!(set_hovered(&mut slot, "reload", true));
        assert!(set_hovered(&mut slot, "tab-context-item0", true));
        assert_eq!(slot.as_deref(), Some("tab-context-item0"));
        assert!(!set_hovered(&mut slot, "reload", false));
    }

    #[test]
    fn a_hover_exit_keeps_the_motion_glyph_until_its_run_finishes() {
        let run = Run {
            generation: 1,
            until: 0.52,
        };

        assert!(keep_run("reload", &run, 0.2, None, None));
        assert!(!keep_run("reload", &run, 0.53, None, None));
    }

    #[test]
    fn a_finished_run_stays_mounted_while_its_owner_is_still_active() {
        let run = Run {
            generation: 1,
            until: 0.52,
        };

        assert!(keep_run("reload", &run, 0.53, Some("reload"), None));
        assert!(keep_run("reload", &run, 0.53, None, Some("reload")));
    }

    #[test]
    fn motion_glyphs_animate_under_the_text_system() {
        use elaris_ui::text::{IconKind, TextSystem};

        // Rune classes an icon as animated only if its SMIL parses, so a typo in a motion body
        // would otherwise fail silently to a static icon.
        let mut text = TextSystem::new(&[], ("Inter", "Inter"));
        let motion = &crate::ui::icons::DOWNLOAD_MOTION;
        assert_eq!(
            text.icon_kind(motion),
            IconKind::AnimatedMono,
            "{}",
            motion.name
        );
    }
}
