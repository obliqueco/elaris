// SPDX-License-Identifier: GPL-3.0-only

use super::frosted::Frosted;
use crate::app::AppState;
use crate::ui::theme::{self, Theme};
use elaris_ui::{Cx, El, KeyEvent, MotionSource, Transition, col, el};

pub(in crate::ui) fn move_selection(
    event: &KeyEvent,
    current: Option<usize>,
    len: usize,
) -> Option<usize> {
    super::controls::list_step(event)?.target(current, len, current.is_some())
}

pub(in crate::ui) struct AnchoredPanel {
    key: &'static str,
    top: f32,
    height: f32,
    radius: f32,
    glass: bool,
    reduced: bool,
}

impl AnchoredPanel {
    pub(in crate::ui) fn new(
        state: &AppState,
        cx: &mut Cx<AppState>,
        key: &'static str,
        frontmost: bool,
    ) -> Self {
        let height = cx.window_size().1;
        let minimum = theme::OMNIBOX_INPUT_HEIGHT
            + theme::OMNIBOX_LABEL_HEIGHT
            + 2.0 * (theme::OMNIBOX_ROW_HEIGHT + theme::OMNIBOX_PADDING);
        let top = (height - theme::FIELD_PADDING - minimum)
            .clamp(theme::FIELD_PADDING, theme::OMNIBOX_TOP_OFFSET);
        Self {
            key,
            top,
            height: (height - top - theme::FIELD_PADDING).clamp(0.0, theme::OMNIBOX_MAX_HEIGHT),
            radius: state.chrome_radius() + theme::OMNIBOX_PADDING,
            glass: frontmost
                && theme::window_panel_glass(state)
                && !cx.system_reduced_transparency(),
            reduced: cx.is_reduced_motion(),
        }
    }

    pub(in crate::ui) fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub(in crate::ui) fn list_limit(&self, header: f32) -> f32 {
        (self.height - header - 2.0 * theme::OMNIBOX_PADDING).max(0.0)
    }

    fn native_glass(&self) -> bool {
        cfg!(elaris_ui = "macos") && self.glass
    }

    pub(in crate::ui) fn surface(&self, theme: &Theme) -> El {
        col()
            .key(self.key)
            .w_full()
            .max_w(theme::OMNIBOX_WIDTH)
            .continuous_corners()
            .padding(theme::OMNIBOX_PADDING)
            .fill(if self.glass {
                theme.settings_panel
            } else {
                theme.overlay_panel
            })
            .glass_surface(
                self.glass,
                theme.overlay_glass,
                theme::OMNIBOX_BACKDROP_BLUR,
                self.radius,
            )
            .border(theme::OMNIBOX_BORDER_WIDTH, theme.overlay_border)
            .shadow(
                theme::OMNIBOX_SHADOW_Y,
                theme::OMNIBOX_SHADOW_BLUR,
                theme.overlay_shadow,
            )
            .token_motion(if self.reduced {
                elaris_ui::Spring::NONE
            } else {
                theme::OMNIBOX_MOTION
            })
            .transition(Transition::none())
            .mount_together()
            .diagnostic_animation_source(MotionSource::Panels)
            .children(self.native_glass().then(|| {
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(theme.overlay_panel.alpha(theme::OMNIBOX_GLASS_TINT))
                    .a11y_hidden()
            }))
    }

    pub(in crate::ui) fn wrap(
        self,
        cx: &mut Cx<AppState>,
        theme: &Theme,
        scrim: &'static str,
        panel: El,
    ) -> El {
        let dim = if self.native_glass() {
            theme::NATIVE_GLASS_SCRIM_FACTOR
        } else {
            1.0
        };
        #[cfg(target_os = "macos")]
        let panel = if self.native_glass() {
            cx.native_glass_overlay(
                self.key,
                self.radius.round() as u32,
                theme.glass_scheme(),
                panel,
            )
        } else {
            panel
        };
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
        col()
            .key(scrim)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(theme::WINDOW_RADIUS)
            .continuous_corners()
            .clip_rounded(theme::WINDOW_RADIUS)
            .px(theme::FIELD_PADDING + 4.0)
            .items_center()
            .fill(scrim_color(theme, dim))
            .pt(self.top)
            .pb(theme::FIELD_PADDING)
            .justify_start()
            .transition(Transition::none())
            .child(panel)
    }
}

fn scrim_color(theme: &Theme, dim_factor: f32) -> elaris_ui::Color {
    theme
        .overlay_scrim
        .alpha(theme.overlay_scrim.a * dim_factor.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_glass_scrim_keeps_a_small_dismissal_cue_without_full_dimming() {
        let theme = theme::for_settings(&elaris_core::settings::Settings::default(), false);
        let none = scrim_color(&theme, 0.0);
        let reduced = scrim_color(&theme, theme::NATIVE_GLASS_SCRIM_FACTOR);
        let existing = scrim_color(&theme, 1.0);
        assert_eq!(none.a, 0.0);
        assert_eq!(
            reduced.a,
            theme.overlay_scrim.a * theme::NATIVE_GLASS_SCRIM_FACTOR
        );
        assert_eq!(existing, theme.overlay_scrim);
    }
}
