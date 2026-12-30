// SPDX-License-Identifier: GPL-3.0-only

use super::frosted::Frosted;
use crate::app::AppState;
use crate::omnibox::Mode;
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
        self.material(theme)
            .clip_rounded(self.radius)
            .shadow(
                theme::OMNIBOX_SHADOW_Y,
                theme::OMNIBOX_SHADOW_BLUR,
                theme.overlay_shadow,
            )
            .token_motion(theme::spatial_motion(self.reduced, theme::OMNIBOX_MOTION))
            .transition(Transition::none())
    }

    /// The omnibox's surface: deeper than [`Self::surface`], and moving in and out. It doesn't
    /// clip, which would cut off its own shadows, so its contents clip and round themselves.
    pub(in crate::ui) fn raised_surface(&self, theme: &Theme) -> El {
        let ink = theme.overlay_shadow;
        let panel = theme::OMNIBOX_DEPTH
            .into_iter()
            .fold(self.material(theme), |panel, (y, blur, share)| {
                panel.shadow(y, blur, ink.alpha(ink.a * share))
            });
        let panel = if theme.top_lit() {
            let (top, bottom) = theme::OMNIBOX_RIM;
            let light = elaris_ui::Color::WHITE;
            panel.border_gradient(
                theme::OMNIBOX_BORDER_WIDTH,
                light.alpha(top),
                light.alpha(bottom),
            )
        } else {
            panel
        };
        panel
            // Every step of an eased height would resize the native glass.
            .token_motion(theme::spatial_motion(
                self.reduced || self.native_glass(),
                theme::OMNIBOX_SHRINK_MOTION,
            ))
            .transition(theme::omnibox_reveal(self.reduced, self.native_glass()))
    }

    fn material(&self, theme: &Theme) -> El {
        col()
            .key(self.key)
            .w_full()
            .max_w(theme::OMNIBOX_WIDTH)
            .radius(self.radius)
            .continuous_corners()
            .padding(theme::OMNIBOX_PADDING)
            .fill(if self.glass {
                theme.settings_panel
            } else {
                theme.overlay_panel
            })
            .liquid_glass(
                self.glass,
                theme.overlay_glass,
                theme::OMNIBOX_BACKDROP_BLUR,
            )
            .border(theme::OMNIBOX_BORDER_WIDTH, theme.overlay_border)
            .mount_together()
            .diagnostic_animation_source(MotionSource::Panels)
            .children(self.native_glass().then(|| {
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(self.radius)
                    .continuous_corners()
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
        let panel = self.host(cx, theme, panel);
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

    /// Stands `panel`, a [`Self::raised_surface`], over its own dim inside `place`.
    pub(in crate::ui) fn float(
        self,
        cx: &mut Cx<AppState>,
        theme: &Theme,
        dim: &'static str,
        mode: Mode,
        place: El,
        panel: El,
    ) -> El {
        let (scrim, native_factor) = if mode == Mode::New {
            (theme.omnibox_scrim(), theme::OMNIBOX_NATIVE_SCRIM_FACTOR)
        } else {
            (theme.overlay_scrim, theme::NATIVE_GLASS_SCRIM_FACTOR)
        };
        let share = if self.native_glass() {
            native_factor
        } else {
            1.0
        };
        let dim = el()
            .key(dim)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(theme::WINDOW_RADIUS)
            .continuous_corners()
            .fill(scrim.alpha(scrim.a * share))
            .transition(theme::omnibox_dim_reveal(self.reduced))
            .a11y_hidden();
        place
            .pt(self.top)
            .child(dim)
            .child(self.host(cx, theme, panel))
    }

    /// Hosts the panel in Liquid Glass where the platform has it.
    fn host(&self, cx: &mut Cx<AppState>, theme: &Theme, panel: El) -> El {
        #[cfg(target_os = "macos")]
        if self.native_glass() {
            return cx.native_glass_overlay(
                self.key,
                self.radius.round() as u32,
                theme.glass_scheme(),
                panel,
            );
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (cx, theme);
        panel
    }
}

/// Where a [`AnchoredPanel::float`]ing panel stands. It stays mounted, empty, while the panel is
/// closed: only what is inside a mounted parent can play its exit, and fading the parent itself
/// would isolate the glass from the page.
pub(in crate::ui) fn place(key: &'static str) -> El {
    col()
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .px(theme::FIELD_PADDING + 4.0)
        .pb(theme::FIELD_PADDING)
        .items_center()
        .justify_start()
        .transition(Transition::none())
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
