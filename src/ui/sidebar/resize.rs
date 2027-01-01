// SPDX-License-Identifier: GPL-3.0-only

//! Resizing the sidebar by dragging its edge. Past its limits the edge stretches with growing
//! resistance, as a scroll view does at its ends, and on release it springs back within them.
use crate::platform::haptics::{self, Haptic};

use elaris_ui::{Animated, Cursor, El, Tx, VelocityTracker, el};

use crate::app::AppState;
use crate::ui::{theme, toolbar};

#[derive(Default)]
pub(super) struct ResizeMotion {
    samples: VelocityTracker<f32>,
    input_origin: Option<elaris_ui::time::Instant>,
    clock_origin: f64,
    spring: Option<Animated<f32>>,
    outside_limits: bool,
    /// The edge is held, so it may sit past its limits.
    dragging: bool,
    /// The narrowest the sidebar gets in this gesture, with room for its toolbar rows.
    min: f32,
}

impl ResizeMotion {
    fn begin(&mut self, width: f32, min: f32, now: f64) {
        self.min = min;
        self.dragging = true;
        self.spring = None;
        self.samples.reset();
        self.samples.add(now, width);
        self.outside_limits = false;
    }

    fn release(&mut self, width: f32, input_at: f64, now: f64, reduced: bool) -> f32 {
        let target = settled(width, self.min);
        if reduced || width == target {
            return target;
        }
        let mut spring = Animated::new(width);
        // The undamped energy bound keeps the release inside the rubber-band reach, even
        // if a very short input interval reports a large outward velocity.
        let reach = theme::RUBBER_BAND_REACH;
        let offset = width - target;
        let velocity_limit =
            theme::SIDEBAR_SETTLE.omega() * (reach * reach - offset * offset).max(0.0).sqrt();
        let velocity = self
            .samples
            .velocity_at(input_at)
            .clamp(-velocity_limit, velocity_limit);
        spring.release(velocity, target, theme::SIDEBAR_SETTLE, now);
        self.spring = Some(spring);
        width
    }

    fn input_seconds(&self, tx: &Tx) -> f64 {
        match (self.input_origin, tx.input_time()) {
            (Some(origin), Some(at)) => at.saturating_duration_since(origin).as_secs_f64(),
            _ => tx.clock() - self.clock_origin,
        }
    }

    fn advance(&mut self, now: f64, reduced: bool) -> Option<f32> {
        let spring = self.spring.as_ref()?;
        if reduced || spring.is_settled(now) {
            return self.spring.take().map(|spring| spring.target());
        }
        Some(spring.sample(now))
    }
}

/// The handle over the sidebar's inner edge, the one facing the page. Its parent
/// holds the sidebar `inset` from its side. It is the parent's last child, so it sits over both
/// the sidebar and the page.
pub(crate) fn handle(state: &AppState, inset: f32) -> El {
    let right = state.sidebar_on_right();
    let edge = inset + state.sidebar.width - theme::RESIZE_HANDLE / 2.0;
    // Dragging towards the page widens the sidebar on either side.
    let grow = if right { -1.0 } else { 1.0 };
    el().key("sidebar-resize")
        .pin(
            (!right).then_some(edge),
            Some(0.0),
            right.then_some(edge),
            None,
        )
        .w(theme::RESIZE_HANDLE)
        .h_full()
        .cursor(Cursor::ResizeColumn)
        .label("Resize sidebar")
        .on_drag(move |state: &mut AppState, drag, tx| match drag.phase {
            // The width at the press, kept for the gesture.
            elaris_ui::Phase::Down => {
                state.browser.release_sidebar_resize();
                let min = toolbar::sidebar_min_width(state);
                let motion = &mut state.sidebar.resize_motion;
                motion.input_origin = tx.input_time();
                motion.clock_origin = tx.clock();
                motion.begin(state.sidebar.width, min, 0.0);
                drag.data = state.sidebar.width;
            }
            elaris_ui::Phase::Move => {
                let motion = &mut state.sidebar.resize_motion;
                let width = stretched(drag.data + grow * drag.dx, motion.min);
                motion.samples.add(motion.input_seconds(tx), width);
                let outside_limits = settled(width, motion.min) != width;
                if outside_limits && !motion.outside_limits {
                    haptics::play(Haptic::Snap);
                }
                motion.outside_limits = outside_limits;
                state.sidebar.width = width;
            }
            elaris_ui::Phase::Up => {
                state.sidebar.resize_motion.dragging = false;
                if drag.cancelled() {
                    state.sidebar.width = settled(drag.data, state.sidebar.resize_motion.min);
                    return;
                }
                let reduced = state.reduced_motion();
                let now = tx.clock();
                let motion = &mut state.sidebar.resize_motion;
                let width = stretched(drag.data + grow * drag.dx, motion.min);
                let input_at = motion.input_seconds(tx);
                if width != state.sidebar.width {
                    motion.samples.add(input_at, width);
                }
                state.sidebar.width = motion.release(width, input_at, now, reduced);
                let min = state.sidebar.resize_motion.min;
                state.remember_sidebar_width(settled(width, min));
                if state.sidebar.resize_motion.spring.is_some() {
                    tx.wake_after(std::time::Duration::ZERO);
                }
            }
        })
}

/// Springs a released sidebar back within its limits. The poll calls it every frame; true when
/// the view needs building for it.
pub(crate) fn settle(state: &mut AppState, tx: &mut Tx) -> bool {
    let reduced = state.reduced_motion();
    let Some(width) = state.sidebar.resize_motion.advance(tx.clock(), reduced) else {
        return false;
    };
    if state.sidebar.resize_motion.spring.is_some() {
        tx.wake_after(std::time::Duration::ZERO);
    }
    if state.sidebar.width == width {
        return false;
    }
    state.sidebar.width = width;
    tx.instant();
    true
}

pub(crate) fn active(state: &AppState) -> bool {
    let motion = &state.sidebar.resize_motion;
    motion.dragging || motion.spring.is_some()
}

/// Widens a sidebar at rest that is too narrow for its toolbar rows, as a saved width can be, or
/// one from before the toolbar changed. The settings keep the width the user chose. True when the
/// view needs building for it.
pub(crate) fn widen(state: &mut AppState, tx: &mut Tx) -> bool {
    if active(state) || state.horizontal_tabs() || state.is_mini() {
        return false;
    }
    let Some(width) = toolbar::widened_sidebar(state) else {
        return false;
    };
    state.sidebar.width = width;
    tx.instant();
    true
}

/// The width the sidebar shows while dragged to `wanted`: exact within its limits, from `min` up,
/// and beyond them only part of the way, less the further it is pulled.
pub(crate) fn stretched(wanted: f32, min: f32) -> f32 {
    elaris_ui::rubber_band_clamp(
        wanted,
        min,
        theme::SIDEBAR_MAX_WIDTH,
        theme::RUBBER_BAND_REACH,
    )
}

/// The width the sidebar keeps once released at `wanted`, no narrower than `min`.
pub(crate) fn settled(wanted: f32, min: f32) -> f32 {
    wanted.clamp(min, theme::SIDEBAR_MAX_WIDTH)
}
