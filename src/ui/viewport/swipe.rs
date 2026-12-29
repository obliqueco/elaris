// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Anim, Animated, Color, El, ElementShader, Live, ShaderSpec, Transition, Tx, el};

use crate::browser::swipe::{Direction, SwipeView};
use crate::ui::theme::{self, Theme};

pub(crate) struct SwipeMotion {
    snap: Animated<f32>,
    release: Animated<f32>,
    phases: Live<[f32; 2]>,
}

impl Default for SwipeMotion {
    fn default() -> Self {
        Self {
            snap: Animated::new(0.0),
            release: Animated::new(1.0),
            phases: Live::new([0.0, 0.0]),
        }
    }
}

impl SwipeMotion {
    pub(crate) fn tick(&mut self, armed: Option<bool>, clock: f64, tx: &mut Tx) {
        if let Some(armed) = armed {
            if self.release.target() != 0.0 {
                self.snap.set(0.0);
                self.release.set(0.0);
                self.phases = Live::new([0.0, 0.0]);
            }
            let spring = if armed {
                theme::SWIPE_SNAP
            } else {
                theme::SWIPE_REJOIN
            };
            self.snap.animate_to(f32::from(armed), spring, clock);
        } else if self.release.target() == 0.0 {
            self.release
                .animate_to(1.0, exit_curve(self.snap.target() == 1.0), clock);
        } else if self.release.is_settled(clock) {
            return;
        }
        self.phases
            .set([self.snap.sample(clock), self.release.sample(clock)]);
        if !self.snap.is_settled(clock) || !self.release.is_settled(clock) {
            tx.wake_after(std::time::Duration::ZERO);
        }
    }

    pub(super) fn layer(&self, swipe: Option<SwipeView>, theme: &Theme, reduced: bool) -> El {
        el().key("swipe-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .inert()
            .a11y_hidden()
            .children(swipe.map(|swipe| {
                self.indicator(
                    Some(swipe.direction),
                    theme::SWIPE_REACH * swipe.progress + theme::SWIPE_STRETCH * swipe.overpull,
                    swipe.armed,
                    theme,
                    reduced,
                )
            }))
    }

    pub(crate) fn space_layer(&self, pull: Option<f32>, theme: &Theme, reduced: bool) -> El {
        use crate::app::space_swipe::{NEW_FILL, NEW_SHOW};
        el().key("space-edge-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .inert()
            .a11y_hidden()
            .children(pull.map(|pull| {
                self.indicator(
                    None,
                    theme::SWIPE_REACH * (pull / NEW_SHOW).min(1.0),
                    pull >= NEW_FILL,
                    theme,
                    reduced,
                )
            }))
    }

    fn indicator(
        &self,
        direction: Option<Direction>,
        reach: f32,
        armed: bool,
        theme: &Theme,
        reduced: bool,
    ) -> El {
        thread_local! {
            static LIQUID: ShaderSpec = ShaderSpec::new(include_str!("swipe.wgsl"));
        }
        let (left, right, inward) = match direction {
            Some(Direction::Back) => (Some(0.0), None, 1.0),
            Some(Direction::Forward) | None => (None, Some(0.0), -1.0),
        };
        let space = direction.is_none();
        let radius = theme::SWIPE_RADIUS;
        let extent = 2.5 * radius;
        let glass = theme
            .icon
            .mix(theme.overlay_panel, if theme.dark { 0.28 } else { 0.035 })
            .mix(theme.accent, if theme.wash.is_some() { 0.35 } else { 0.04 });
        let ink = if theme.dark {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let shader = LIQUID.with(|spec| {
            ElementShader::new(spec)
                .uniform_vec4([inward, reach, radius, f32::from(armed)])
                .uniform_vec4(glass.premul_srgb(1.0))
                .uniform_color(ink)
        });
        let shader = if reduced {
            shader.uniform_vec2([f32::from(armed), 0.0])
        } else {
            shader.live_vec2(&self.phases)
        };
        let shader = shader.uniform_f32(f32::from(space));
        let travel = if armed { 6.0 } else { -reach };
        let track = el()
            .key(if space {
                "space-edge"
            } else {
                "swipe-indicator"
            })
            .pin(left, Some(0.0), right, Some(0.0))
            .w(2.0 * extent)
            .center()
            .offset(inward * (reach - radius - extent), 0.0)
            .offset_motion(Anim::INSTANT)
            .child(
                el().key(if space {
                    "space-edge-disc"
                } else {
                    "swipe-indicator-disc"
                })
                .size(2.0 * extent, 2.0 * extent)
                .transition(Transition::none())
                .shader(shader),
            );
        if reduced {
            track.transition(Transition::none())
        } else {
            track
                .transition(Transition::offset(inward * travel, 0.0).fade_last(0.02))
                .transition_motion(Anim::INSTANT, exit_curve(armed))
        }
    }
}

fn exit_curve(armed: bool) -> elaris_ui::Curve {
    if armed {
        theme::SWIPE_COMMIT
    } else {
        theme::SWIPE_CANCEL
    }
}
