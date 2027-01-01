// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::Color;

use crate::ui::theme::{self, Theme, ink_on, paint, srgb_over};

#[derive(Clone, Copy)]
pub(crate) struct MenuStyle<'a> {
    pub theme: &'a Theme,
    pub context: bool,
    pub radius: f32,
    pub inset: f32,
    pub row_height: f32,
    pub row_padding: f32,
    pub separator_gap: f32,
    pub submenu_gap: f32,
    pub panel: Color,
    pub text: Color,
    pub hover: Color,
    pub press: Color,
    pub focus: Color,
}

impl MenuStyle<'_> {
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub fn label_font(self) -> elaris_ui::TextStyle {
        if self.context {
            elaris_ui::TextStyle::new(14.0, 500.0)
        } else {
            elaris_ui::tok::type_::BODY
        }
    }

    pub fn row_radius(self) -> f32 {
        (self.radius - self.inset).max(0.0)
    }

    pub fn panel_radius(self, has_header: bool) -> f32 {
        if self.context && has_header {
            self.radius + self.inset
        } else {
            self.radius
        }
    }

    /// Linear blending gives the brightest dark menu, encoded sRGB the darkest light one.
    fn pressed_background(self) -> Color {
        // An expanded submenu paints the hover tint under focus, hover and press.
        let remaining = (1.0 - self.hover.a).powi(2) * (1.0 - self.focus.a) * (1.0 - self.press.a);
        let tint = self.press.alpha(1.0 - remaining);
        let glass = self.theme.menu_glass(self.panel);
        if self.theme.dark {
            paint(tint, paint(glass, Color::WHITE))
        } else {
            srgb_over(tint, srgb_over(glass, Color::BLACK))
        }
    }

    pub fn accent_ink(self) -> Color {
        ink_on(
            self.theme.accent,
            &[self.panel, self.pressed_background()],
            3.0,
        )
    }
}

impl Theme {
    fn menu_highlights(&self, panel: Color, tint: Color) -> (Color, Color) {
        if !self.dark {
            // A space can pair a much darker accent with lighter checkmarks and chevrons.
            let (hover, press) = if self.wash.is_some() {
                (0.08, 0.12)
            } else {
                (0.12, 0.18)
            };
            return (tint.alpha(hover), tint.alpha(press));
        }

        // The expanded fill, focus and hover all use the hover tint. Their alphas plus
        // press bound the combined opacity, even over glass on a white page.
        let (hover, press) = (0.09, 0.12);
        let base = paint(self.menu_glass(panel), Color::WHITE).luminance();
        let icon = self.icon.luminance().min(self.text_muted.luminance());
        let limit = ((self.text.luminance() + 0.05) / 4.5).min((icon + 0.05) / 3.0) - 0.05;
        let gain = (tint.luminance() - base) * (3.0 * hover + press);
        let scale = ((limit - base) / gain.max(f32::EPSILON)).clamp(0.0, 1.0);
        (tint.alpha(hover * scale), tint.alpha(press * scale))
    }

    /// This theme for a floating panel's content, whose rows and buttons highlight as a menu's do.
    pub(crate) fn for_panel(&self) -> Theme {
        let (hover, press) = self.menu_highlights(self.overlay_panel, self.accent);
        // As in pressed_background, the worst glass backdrop also bounds solid panels.
        let over: fn(Color, Color) -> Color = if self.dark { paint } else { srgb_over };
        let backdrop = if self.dark {
            Color::WHITE
        } else {
            Color::BLACK
        };
        let panel = over(self.menu_glass(self.overlay_panel), backdrop);
        let pressed = |base| over(press, over(hover, base));
        let well = |base| over(self.overlay_control, base);
        let row = pressed(panel);
        let card = well(panel);
        let button = pressed(card);
        // Shifting the ink shifts the badge tinted with it, so this repeats until it settles.
        let badge_ink = |mut ink: Color| {
            for _ in 0..8 {
                let badge = over(ink.alpha(theme::BADGE_TINT), row);
                let next = ink_on(ink, &[card, badge], 3.0);
                if next == ink {
                    break;
                }
                ink = next;
            }
            ink
        };
        Theme {
            hover,
            press,
            text: ink_on(self.text, &[button], 4.5),
            text_muted: ink_on(self.text_muted, &[row, card], 4.5),
            icon: ink_on(self.icon, &[button, well(row), well(card)], 3.0),
            focus: ink_on(self.focus, &[row], 3.0),
            accent: badge_ink(self.accent),
            danger: badge_ink(self.danger),
            ..self.clone()
        }
    }

    pub(crate) fn menu_style(&self, context: bool) -> MenuStyle<'_> {
        if !context {
            let (hover, press) = self.menu_highlights(self.overlay_panel, self.accent);
            return MenuStyle {
                theme: self,
                context,
                radius: theme::MENU_RADIUS,
                inset: theme::MENU_INSET,
                row_height: theme::MENU_ROW_HEIGHT,
                row_padding: theme::MENU_ROW_PADDING,
                separator_gap: theme::MENU_SEPARATOR_GAP,
                submenu_gap: 0.0,
                panel: self.overlay_panel,
                text: self.text,
                hover,
                press,
                focus: hover,
            };
        }
        self.context_menu_style()
    }

    pub(crate) fn context_menu_style(&self) -> MenuStyle<'_> {
        let inset = 8.0;
        let panel = if self.dark && !super::INCREASED_CONTRAST.get() {
            self.overlay_panel.mix(self.text, 0.03)
        } else {
            self.overlay_panel
        };
        let (hover, press) = self.menu_highlights(panel, self.text_muted);
        let mut style = MenuStyle {
            theme: self,
            context: true,
            radius: 17.0,
            inset,
            row_height: 35.0,
            row_padding: 12.0,
            separator_gap: 6.0,
            submenu_gap: inset + theme::MENU_GAP,
            panel,
            text: self.text,
            hover,
            press,
            focus: hover,
        };
        if self.dark && !super::INCREASED_CONTRAST.get() {
            style.text = ink_on(
                self.text.mix(panel, 0.04),
                &[style.pressed_background()],
                4.5,
            );
        }
        style
    }
}
