// SPDX-License-Identifier: GPL-3.0-only

//! Two-finger horizontal trackpad swipes over a page that go back or forward in its history.
//!
//! A touchpad scroll goes to the page first. Ladybird reports for each wheel event whether the page
//! used it: cancelled it, or had it scroll something sideways. Elastic overscroll at an edge does not
//! count. Once the page has been sent part of a gesture and used it, the gesture stays a scroll.
//! Otherwise a sideways gesture becomes a swipe the page no longer sees, once history allows that way.
//! Releasing a swipe past the commit distance navigates.

use std::collections::VecDeque;

use elaris_ui::{GesturePhase, MagnifyEvent, WheelEvent};

use crate::tab::TabId;

/// Travel in points before an unused scroll may become a swipe.
const LOCK_DISTANCE: f32 = 10.0;
/// How much more sideways than vertical a scroll must be to become a swipe.
const LOCK_RATIO: f32 = 2.0;
/// Travel in points that arms a swipe to navigate on release.
const COMMIT_DISTANCE: f32 = 140.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Back,
    Forward,
}

/// What the view draws for a swipe in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SwipeView {
    pub(crate) tab: TabId,
    pub(crate) direction: Direction,
    /// From 0 at the lock to 1 at the commit distance.
    pub(crate) progress: f32,
    /// How far past the commit distance the fingers pull, from 0 and approaching 1.
    pub(crate) overpull: f32,
    /// Releasing now navigates.
    pub(crate) armed: bool,
}

/// What to do with one wheel event.
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    /// An ordinary scroll for the page.
    Page,
    /// The swipe took it; `armed_now` when it just crossed the commit distance.
    Swallowed {
        armed_now: bool,
    },
    Release,
    Navigate(TabId, Direction),
}

#[derive(Default)]
pub(crate) struct Swipes {
    gesture: Option<Gesture>,
    /// The momentum after a released swipe, which must not scroll the page.
    coasting: bool,
    sent: Sent,
}

/// Wheel events sent to one tab and how many Ladybird has finished, which it does in order, so a
/// result can be matched to the gesture it belongs to.
#[derive(Default)]
struct Sent {
    tab: Option<TabId>,
    sent: u64,
    finished: u64,
    zooms: VecDeque<(u64, MagnifyEvent)>,
}

struct Gesture {
    tab: TabId,
    /// The count of events sent to the tab before this gesture's first.
    first: u64,
    /// Travel in the fingers' direction, positive rightward.
    dx: f32,
    dy: f32,
    /// The travel up to each event sent to the page and not yet finished, oldest first.
    unanswered: VecDeque<[f32; 2]>,
    /// None until a page reply hands the gesture to history navigation.
    direction: Option<Direction>,
}

impl Gesture {
    /// Travel toward `direction`, in commit distances.
    fn pull(&self, direction: Direction) -> f32 {
        let travel = match direction {
            Direction::Back => self.dx,
            Direction::Forward => -self.dx,
        };
        travel / COMMIT_DISTANCE
    }

    fn progress(&self, direction: Direction) -> f32 {
        self.pull(direction).clamp(0.0, 1.0)
    }

    fn overpull(&self, direction: Direction) -> f32 {
        let past = (self.pull(direction) - 1.0).max(0.0);
        past / (past + 1.0)
    }
}

impl Swipes {
    pub(super) fn expect_zoom(&mut self, tab: TabId, event: MagnifyEvent) {
        self.track(tab);
        self.sent.zooms.push_back((self.sent.sent, event));
    }

    pub(super) fn take_zoom(&mut self, tab: TabId) -> Option<MagnifyEvent> {
        let sent = &mut self.sent;
        if sent.tab != Some(tab) || sent.zooms.front()?.0 != sent.finished {
            return None;
        }
        sent.zooms.pop_front().map(|(_, event)| event)
    }

    pub(super) fn forget_zooms(&mut self) {
        self.sent.zooms.clear();
    }

    /// `natural` when content follows the fingers, as macOS's natural scrolling has it; swipes
    /// always follow the fingers.
    pub(crate) fn wheel(
        &mut self,
        tab: TabId,
        wheel: &WheelEvent,
        natural: impl FnOnce() -> bool,
    ) -> Step {
        if !wheel.precise || wheel.mods.ctrl {
            self.cancel();
            return self.send_to_page(tab);
        }
        if wheel.momentum {
            return if self.coasting {
                Step::Swallowed { armed_now: false }
            } else {
                self.send_to_page(tab)
            };
        }
        self.coasting = false;
        if wheel.phase == GesturePhase::Began {
            self.track(tab);
            self.gesture = Some(Gesture {
                tab,
                first: self.sent.sent,
                dx: 0.0,
                dy: 0.0,
                unanswered: VecDeque::new(),
                direction: None,
            });
        }
        let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.tab == tab) else {
            return self.send_to_page(tab);
        };
        let ended = wheel.phase == GesturePhase::Ended;
        // After release no later page reply can start a swipe. Sent still counts
        // these answers so they cannot be mistaken for the next gesture.
        if ended && gesture.direction.is_none() {
            self.gesture = None;
            return self.send_to_page(tab);
        }
        let dx = if wheel.dx == 0.0 || natural() {
            wheel.dx
        } else {
            -wheel.dx
        };
        let Some(direction) = gesture.direction else {
            gesture.dx += dx;
            gesture.dy += wheel.dy;
            gesture.unanswered.push_back([gesture.dx, gesture.dy]);
            return self.send_to_page(tab);
        };
        let before = gesture.progress(direction) >= 1.0;
        gesture.dx += dx;
        let armed = gesture.progress(direction) >= 1.0;
        if ended {
            self.gesture = None;
            self.coasting = true;
            self.sent.sent += 1;
            if armed {
                return Step::Navigate(tab, direction);
            }
            return Step::Release;
        }
        Step::Swallowed {
            armed_now: armed && !before,
        }
    }

    /// Ladybird finished a wheel event for `tab`. `used` says the page cancelled it or scrolled sideways by it; `can_go`
    /// says whether history has a page that way. Returns whether a swipe began.
    pub(crate) fn page_result(
        &mut self,
        tab: TabId,
        used: bool,
        can_go: impl Fn(Direction) -> bool,
    ) -> bool {
        if self.sent.tab != Some(tab) {
            return false;
        }
        let index = self.sent.finished;
        self.sent.finished += 1;
        let Some(gesture) = self
            .gesture
            .as_mut()
            .filter(|gesture| gesture.tab == tab && gesture.direction.is_none())
            .filter(|gesture| index >= gesture.first)
        else {
            return false;
        };
        // Only travel the page has answered for counts: a later event may still scroll something.
        let Some([dx, dy]) = gesture.unanswered.pop_front() else {
            return false;
        };
        if used {
            self.gesture = None;
            return false;
        }
        if dx.hypot(dy) < LOCK_DISTANCE {
            return false;
        }
        let direction = if dx > 0.0 {
            Direction::Back
        } else {
            Direction::Forward
        };
        if dx.abs() < dy.abs() * LOCK_RATIO || !can_go(direction) {
            self.gesture = None;
            return false;
        }
        // The swipe starts from the travel since, so its indicator grows from nothing.
        gesture.dx -= dx;
        gesture.direction = Some(direction);
        gesture.unanswered.clear();
        true
    }

    pub(crate) fn cancel(&mut self) {
        self.gesture = None;
        self.coasting = false;
    }

    pub(crate) fn view(&self) -> Option<SwipeView> {
        let gesture = self.gesture.as_ref()?;
        let direction = gesture.direction?;
        let progress = gesture.progress(direction);
        Some(SwipeView {
            tab: gesture.tab,
            direction,
            progress,
            overpull: gesture.overpull(direction),
            armed: progress >= 1.0,
        })
    }

    fn track(&mut self, tab: TabId) {
        if self.sent.tab != Some(tab) {
            self.sent = Sent {
                tab: Some(tab),
                ..Sent::default()
            };
        }
    }

    fn send_to_page(&mut self, tab: TabId) -> Step {
        self.track(tab);
        self.sent.sent += 1;
        Step::Page
    }
}
