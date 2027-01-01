// SPDX-License-Identifier: GPL-3.0-only

//! Two-finger horizontal trackpad swipes across the sidebar that page between spaces.
//!
//! The numbers are Arc's, measured: the content follows the fingers at half their distance, a
//! gesture becomes a swipe once it has travelled a few points sideways, a flick or half a page
//! commits, and past the first or last space the content rubber-bands. A vertical gesture is
//! never claimed, so the tab list scrolls as usual; a horizontal one is claimed whole, momentum
//! included, so nothing scrolls while the sidebar pages.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use elaris_ui::{GesturePhase, WheelEvent};

/// Travel in points before a gesture is told apart as sideways or vertical.
const LOCK_DISTANCE: f32 = 6.0;
/// How much more sideways than vertical a gesture must be to page.
const LOCK_RATIO: f32 = 1.2;
/// Pages the content moves per page of finger travel.
const TRACKING: f32 = 0.5;
/// Pages per second above which a release commits whatever the position.
const FLICK_VELOCITY: f32 = 0.8;
/// How far past this a release at rest commits, in pages.
const COMMIT_POSITION: f32 = 0.5;
/// The recent travel a release reads its velocity from.
const VELOCITY_WINDOW: Duration = Duration::from_millis(80);
const COAST_GAP: Duration = Duration::from_millis(80);
/// The resistance past the first or last space, and the most it gives, in pages.
const BAND_STIFFNESS: f32 = 0.55;
const BAND_REACH: f32 = 0.5;

/// Past the last space, Arc offers a new one (`NewSpaceSwipe`): the tab list overscrolls on a
/// band softer than the space swipe's own, and the feedback at the edge is fully out at
/// `NEW_SHOW` points of it. A lift makes a space after holding at or beyond `NEW_FILL` for
/// `NEW_HOLD`.
pub(crate) const NEW_SHOW: f32 = 15.0;
pub(crate) const NEW_FILL: f32 = 22.5;
const NEW_HOLD: Duration = Duration::from_millis(100);

/// How far the tab list overscrolls, in points, for `travel` points of fingers past the last
/// space on a `page` wide sidebar: Arc's band, `page(1 - 1 / (0.15 (travel / 2) / page + 1))`.
pub(crate) fn overscroll(travel: f32, page: f32) -> f32 {
    if travel <= 0.0 || page <= 0.0 {
        return 0.0;
    }
    page * (1.0 - 1.0 / (0.15 * (travel / 2.0) / page + 1.0))
}

/// What a release does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Back to the space on screen.
    Stay,
    /// To the space this many places on: `-1` is the one before.
    Switch(isize),
    /// Past the last space with the pull held: a space is made.
    NewSpace,
}

/// What the sidebar does with one wheel event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// Not a space swipe: the list scrolls as it would.
    Pass,
    /// A swipe, now `position` pages toward the next space (negative toward the previous).
    Track { position: f32 },
    /// The fingers lifted: the swipe ends with `Outcome`.
    End(Outcome),
    /// Momentum after a swipe, which nothing may scroll.
    Swallow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Idle,
    Undecided { dx: f32, dy: f32 },
    Horizontal,
    Vertical,
}

#[derive(Debug)]
pub(crate) struct SpaceSwipe {
    axis: Axis,
    /// Travel in points in the fingers' direction, positive rightward.
    travel: f32,
    /// Recent `(when, travel)`, for the release's velocity.
    samples: VecDeque<(Instant, f32)>,
    /// The lift or last momentum delta of a released swipe.
    coasting: Option<Instant>,
    /// Since when the pull past the last space has reached the threshold, if it has.
    full_since: Option<Instant>,
}

impl Default for SpaceSwipe {
    fn default() -> Self {
        Self {
            axis: Axis::Idle,
            travel: 0.0,
            samples: VecDeque::new(),
            coasting: None,
            full_since: None,
        }
    }
}

/// Resistance past an end: 0 at rest, approaching 1 as `x` grows.
fn band(x: f32) -> f32 {
    1.0 - 1.0 / (BAND_STIFFNESS * x + 1.0)
}

impl SpaceSwipe {
    /// Whether a swipe is under way, so the sidebar draws its pages shifted.
    pub(crate) fn active(&self) -> bool {
        self.axis == Axis::Horizontal
    }

    /// Handles one wheel event over a sidebar `width` points wide, with `before` and `after`
    /// whether a space lies on either side.
    pub(crate) fn wheel_at(
        &mut self,
        event: &WheelEvent,
        now: Instant,
        width: f32,
        before: bool,
        after: bool,
    ) -> Step {
        let trackpad = event.precise && !event.notch && !event.touch && width > 0.0;
        let unmarked_tail = trackpad
            && event.phase != GesturePhase::Began
            && event.dx.abs() >= event.dy.abs() * LOCK_RATIO
            && self
                .coasting
                .is_some_and(|last| now.duration_since(last) <= COAST_GAP);
        if unmarked_tail || (event.momentum && self.coasting.is_some()) {
            self.coasting = (event.phase != GesturePhase::Ended).then_some(now);
            return Step::Swallow;
        }
        // Only a trackpad pages: a notched wheel or a touchscreen has other uses for sideways.
        if !trackpad || event.momentum {
            return Step::Pass;
        }
        if event.phase == GesturePhase::Began {
            *self = Self::default();
            self.axis = Axis::Undecided { dx: 0.0, dy: 0.0 };
        } else if self.axis == Axis::Idle {
            // A gesture seen from its middle, such as one that began elsewhere.
            self.coasting = None;
            self.axis = Axis::Undecided { dx: 0.0, dy: 0.0 };
        }
        if let Axis::Undecided { dx, dy } = self.axis {
            let (dx, dy) = (dx + event.dx, dy + event.dy);
            if dx.abs().max(dy.abs()) <= LOCK_DISTANCE {
                self.axis = Axis::Undecided { dx, dy };
            } else if dx.abs() > LOCK_RATIO * dy.abs() {
                self.axis = Axis::Horizontal;
                // What came before the lock was part of the swipe.
                self.travel = dx - event.dx;
                self.samples.clear();
            } else {
                self.axis = Axis::Vertical;
            }
        }
        match self.axis {
            Axis::Horizontal => {
                if event.dx != 0.0 {
                    self.travel += event.dx;
                    self.samples.push_back((now, self.travel));
                }
                while self
                    .samples
                    .front()
                    .is_some_and(|(at, _)| now.duration_since(*at) > VELOCITY_WINDOW)
                {
                    self.samples.pop_front();
                }
                // The hold starts as the overscroll passes `NEW_FILL`, and starts over if it
                // falls back.
                let pulled = if after {
                    0.0
                } else {
                    overscroll(-self.travel, width)
                };
                if pulled >= NEW_FILL {
                    self.full_since.get_or_insert(now);
                } else {
                    self.full_since = None;
                }
                if event.phase == GesturePhase::Ended {
                    let outcome = self.release(now, width, before, after);
                    self.axis = Axis::Idle;
                    self.coasting = Some(now);
                    return Step::End(outcome);
                }
                Step::Track {
                    position: self.position(width, before, after),
                }
            }
            // Until the gesture shows its direction the sidebar holds it, for the runtime hands a
            // declined gesture to scrolling for good and never asks again. The few points held
            // are what a vertical scroll gives up.
            Axis::Undecided { .. } => {
                if event.phase == GesturePhase::Ended {
                    self.axis = Axis::Idle;
                    return Step::Pass;
                }
                Step::Swallow
            }
            Axis::Vertical | Axis::Idle => {
                if event.phase == GesturePhase::Ended {
                    self.axis = Axis::Idle;
                }
                Step::Pass
            }
        }
    }

    /// The pages toward the next space the content is drawn at, with the first and last space
    /// resisting.
    fn position(&self, width: f32, before: bool, after: bool) -> f32 {
        if !after && self.travel < 0.0 {
            return overscroll(-self.travel, width) / width;
        }
        let pages = (-self.travel * TRACKING / width).clamp(-1.0, 1.0);
        let resisted = |blocked: bool, pages: f32| {
            if blocked {
                pages.signum() * BAND_REACH * band(pages.abs())
            } else {
                pages
            }
        };
        if pages > 0.0 {
            resisted(!after, pages)
        } else {
            resisted(!before, pages)
        }
    }

    /// Pages per second toward the next space over the last moments of the swipe.
    fn velocity(&self, width: f32) -> f32 {
        let (Some((first, start)), Some((last, end))) = (self.samples.front(), self.samples.back())
        else {
            return 0.0;
        };
        let span = last.duration_since(*first).as_secs_f32();
        if span <= f32::EPSILON {
            return 0.0;
        }
        // The first event's delta happened before the measured interval.
        let travel = end - start;
        -travel * TRACKING / width / span
    }

    fn release(&self, now: Instant, width: f32, before: bool, after: bool) -> Outcome {
        if self
            .full_since
            .is_some_and(|since| now.duration_since(since) > NEW_HOLD)
        {
            return Outcome::NewSpace;
        }
        let pages = (-self.travel * TRACKING / width).clamp(-1.0, 1.0);
        let velocity = self.velocity(width);
        let step = if velocity.abs() > FLICK_VELOCITY {
            velocity.signum()
        } else if pages.abs() > COMMIT_POSITION {
            pages.signum()
        } else {
            return Outcome::Stay;
        };
        match (step > 0.0, before, after) {
            (true, _, true) => Outcome::Switch(1),
            (false, true, _) => Outcome::Switch(-1),
            _ => Outcome::Stay,
        }
    }
}
