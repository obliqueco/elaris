// SPDX-License-Identifier: GPL-3.0-only

//! The interface's colours and measurements, in one place. Every colour the interface draws is
//! a token of [`Theme`], named for what it is for, with a light and a dark value here; sizes
//! build on Rune's spacing and radius scales.

mod tokens;
pub(crate) use tokens::*;
#[cfg(test)]
mod tests;

use elaris_ui::tok::radius;
use elaris_ui::{Color, oklch, oklcha};
use elaris_ui_kit::{Kit, PaletteFocus, PaletteSeed};

use elaris_core::appearance::{AccentColor, BackgroundColor, GlassStyle};
use elaris_core::settings::Settings;
use elaris_core::theme::{Accent, Look, Mode, Rgba};
use elaris_session::folder_style::FolderColor;

/// The hue every neutral leans toward, a cool grey.
const HUE: f32 = 265.0;
const OVERLAY_GLASS_ALPHA: f32 = 0.45;
/// Maximum tint over macOS glass; the frost material supplies the rest.
const GLASS_MAX_TINT: f32 = 0.55;
/// Wayland blur is untinted. Leave some backdrop visible even at maximum tint.
const WAYLAND_MAX_TINT: f32 = 0.85;
/// Native internal pages sit just above the window tint while still letting glass show through.
const INTERNAL_PAGE_OPACITY_BOOST: f32 = 0.08;
/// The most opaque the selected tab and the address field get over glass, at full blur.
const GLASS_MAX_CHROME_ALPHA: f32 = 0.7;
const GLASS_MAX_FIELD_ALPHA: f32 = 0.55;
/// With a colour of the user's own, the interface turns dark below this OKLab lightness of the
/// window it makes.
const DARK_BELOW_LIGHTNESS: f32 = 0.62;
/// How much of the window colour's chroma its neutrals take on, and the most they take.
const COLOR_NEUTRAL_CHROMA: f32 = 0.3;
const COLOR_NEUTRAL_CHROMA_MAX: f32 = 0.04;
/// How much of that copy and icons take on.
const INK_TINT: f32 = 0.35;
/// With the system's Increase Contrast on, borders and hairlines are drawn in the text colour at
/// these strengths, enough to meet 4.5:1 and 3:1 against every surface.
const INCREASED_CONTRAST_BORDER: f32 = 0.85;
const INCREASED_CONTRAST_SEPARATOR: f32 = 0.75;

thread_local! {
    /// Whether the system asks for more contrast. The preference is the user's, not a window's,
    /// so the view records it once per build and every theme derived after reads it.
    static INCREASED_CONTRAST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the window's compositor blurs what is behind it (Wayland `ext_background_effect_v1`
    /// or KDE blur). It can change while running, so the view records it once per build.
    static COMPOSITOR_BLUR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Records the system's Increase Contrast (macOS), high contrast (Windows, GNOME) preference for
/// the themes built from now on. Call it at the top of each window's view.
pub(crate) fn follow_system_contrast(increased: bool) {
    INCREASED_CONTRAST.set(increased);
}

/// Records whether the compositor can blur behind the window, for the themes built from now on.
/// Call it at the top of each window's view.
pub(crate) fn follow_compositor_blur(supported: bool) {
    COMPOSITOR_BLUR.set(supported);
}

#[derive(Clone)]
pub(crate) struct Theme {
    /// Whether the interface draws dark: the appearance setting, or the window colour's call.
    pub(crate) dark: bool,
    /// The window behind the sidebar and around the page.
    pub(crate) window: Color,
    /// Where the window fades to, top to bottom, when the theme has a gradient.
    pub(crate) window_to: Option<Color>,
    /// The page's container, seen before a page draws.
    pub(crate) page: Color,
    /// Background for Elaris pages, slightly more opaque than the window tint.
    pub(crate) internal_page: Color,
    /// Soft surface behind cohesive settings groups. It thins with the window tint so glass
    /// reads through it.
    pub(crate) settings_surface: Color,
    /// The settings sidebar and cards, raised above `settings_surface` and as translucent.
    pub(crate) settings_panel: Color,
    /// Hairlines between rows inside a grouped surface.
    pub(crate) separator: Color,
    pub(crate) text: Color,
    /// Labels that matter less: inactive tabs, the status line, placeholders.
    pub(crate) text_muted: Color,
    pub(crate) icon: Color,
    /// The selected colour for emphasized controls and indicators.
    pub(crate) accent: Color,
    /// Development build chip colours, shared by the About page in both appearance modes.
    pub(crate) build_badge_dev_fill: Color,
    pub(crate) build_badge_dev_text: Color,
    /// Alpha build chip colours, matching the blue brand mark.
    pub(crate) build_badge_alpha_fill: Color,
    pub(crate) build_badge_alpha_text: Color,
    pub(crate) build_badge_edge: Color,
    /// The window controls at rest, before the pointer fades the native ones in on macOS.
    #[cfg(not(elaris_ui = "linux"))]
    pub(crate) window_control: Color,
    /// Background of the sidebar address field.
    pub(crate) address_field: Color,
    pub(crate) control_border: Color,
    pub(crate) focus: Color,
    /// Borders and copy for a problem the user should fix, such as conflicting shortcuts.
    pub(crate) danger: Color,
    pub(crate) selection: Color,
    /// Overlays on buttons and rows under the pointer, and while pressed.
    pub(crate) hover: Color,
    pub(crate) press: Color,
    /// The active tab, raised above the sidebar.
    pub(crate) tab_active: Color,
    pub(crate) tab_active_shadow: Color,
    /// A tab lifted for a reorder, including inactive tabs.
    pub(crate) tab_drag: Color,
    /// A quiet mark for the current tab drop slot.
    pub(crate) tab_drop_indicator: Color,
    /// The dim layer and raised surface of the omnibox.
    pub(crate) overlay_scrim: Color,
    pub(crate) overlay_panel: Color,
    /// The omnibox panel's tint over its blur, where it frosts instead of drawing Liquid Glass.
    pub(crate) overlay_glass: Color,
    pub(crate) overlay_border: Color,
    pub(crate) overlay_shadow: Color,
    pub(crate) overlay_selected: Color,
    /// A translucent well on an overlay, such as a chip or file tile, that lets its glass show.
    pub(crate) overlay_well: Color,
    /// The band behind a menu's header, and the buttons in the body below it.
    pub(crate) overlay_header: Color,
    pub(crate) overlay_control: Color,
    pub(crate) overlay_control_hover: Color,
    /// How faint a control that can't be used now is.
    pub(crate) disabled_opacity: f32,
}

impl Theme {
    /// A folder icon's ink on the sidebar: its chosen colour, or the sidebar's muted icon colour.
    /// It keeps 3:1 on the window's own colour, under a row's hover and a hovered folder's tint.
    pub(crate) fn folder_ink(&self, color: Option<FolderColor>) -> Color {
        let window = self.window.alpha(1.0);
        let tinted = paint(self.hover.alpha(self.hover.a * 0.75), window);
        let surfaces = [window, paint(self.hover, window), paint(self.hover, tinted)];
        color.map_or(self.text_muted, |color| {
            folder_ink_on(color, self.dark, &surfaces)
        })
    }

    /// A folder colour in the Customize Folder picker, at rest, hovered and chosen.
    pub(crate) fn folder_picker_ink(&self, color: Option<FolderColor>) -> Color {
        let panel = self.overlay_panel;
        let surfaces = [
            panel,
            paint(self.hover, panel),
            paint(self.overlay_selected, panel),
        ];
        color.map_or(self.text_muted, |color| {
            folder_ink_on(color, self.dark, &surfaces)
        })
    }

    /// This theme for someone who asked the system for more contrast: copy that matters less reads
    /// as strongly as body copy, icons and the focus ring take the text colour, and borders and
    /// hairlines are drawn in it rather than a faint tint. Every colour stays a token, so the
    /// identity (surfaces, accent fills, glass) is untouched.
    fn with_increased_contrast(mut self) -> Theme {
        let ink = self.text.alpha(1.0);
        self.text_muted = ink;
        self.icon = ink;
        self.focus = ink;
        self.control_border = ink.alpha(INCREASED_CONTRAST_BORDER);
        self.overlay_border = ink.alpha(INCREASED_CONTRAST_BORDER);
        self.separator = ink.alpha(INCREASED_CONTRAST_SEPARATOR);
        self
    }

    /// Pins the colours a theme names, over what its seeds derived.
    fn pin(&mut self, pinned: &std::collections::BTreeMap<String, Rgba>) {
        for (name, rgba) in pinned {
            if let Some(slot) = self.token_mut(name) {
                *slot = color_of(*rgba);
            }
        }
    }

    /// The colour token a theme file calls `name`; the names are `elaris_core::theme::TOKENS`.
    fn token_mut(&mut self, name: &str) -> Option<&mut Color> {
        Some(match name {
            "window" => &mut self.window,
            "page" => &mut self.page,
            "text" => &mut self.text,
            "text_muted" => &mut self.text_muted,
            "icon" => &mut self.icon,
            "accent" => &mut self.accent,
            "separator" => &mut self.separator,
            "address_field" => &mut self.address_field,
            "control_border" => &mut self.control_border,
            "focus" => &mut self.focus,
            "danger" => &mut self.danger,
            "selection" => &mut self.selection,
            "hover" => &mut self.hover,
            "press" => &mut self.press,
            "tab_active" => &mut self.tab_active,
            "tab_drag" => &mut self.tab_drag,
            "overlay_panel" => &mut self.overlay_panel,
            "overlay_border" => &mut self.overlay_border,
            "overlay_selected" => &mut self.overlay_selected,
            _ => return None,
        })
    }

    pub(crate) fn kit(&self, surface: Color) -> Kit {
        let mut kit = Kit::from_palette_focus(
            PaletteSeed {
                bg: surface,
                fg: self.text,
                accent: self.accent,
            },
            PaletteFocus::Custom(self.focus),
        );
        // Kit uses faint text for informational labels and shortcuts as well as disabled items.
        kit.c.text_faint = self.text_muted;
        kit.c.text_muted = self.text_muted;
        kit.c.text_weak = self.text_muted;
        kit.c.icon_muted = self.icon;
        kit.c.icon_faint = self.icon;
        kit.c.hover = self.hover;
        kit.c.pressed = self.press;
        kit.metrics.dialog = Some(elaris_ui_kit::DialogMetrics {
            radius: radius::LG,
            padding: DIALOG_INSET,
            title: Some(DIALOG_TITLE),
        });
        kit
    }
}

/// The palette for a dark or light interface, as the appearance setting alone makes it.
#[cfg(test)]
pub(crate) fn palette(
    dark: bool,
    glass_enabled: bool,
    tint_opacity: u8,
    accent_choice: AccentColor,
) -> Theme {
    let alpha = if glass_enabled {
        f32::from(tint_opacity.min(100)) / 100.0
    } else {
        1.0
    };
    tinted(
        dark,
        alpha,
        glass_enabled,
        Neutral::default(),
        Accent::Named(accent_choice),
    )
}

/// The theme the interface draws with in the window's default theme. Without a colour of the
/// user's own it follows the system. With one, the window takes the colour as strongly as
/// `background_opacity` says, the interface turns dark or light with the result, and its
/// neutrals lean toward the colour's hue. Either way the glass shows through as `tint_opacity`
/// lets it. Callers that know the space on screen use [`for_look`] with its own look.
pub(crate) fn for_settings(settings: &Settings, system_dark: bool) -> Theme {
    for_look(&settings.look(None), system_dark)
}

/// The theme for a resolved [`Look`]: the settings and the chosen theme laid together.
pub(crate) fn for_look(look: &Look, system_dark: bool) -> Theme {
    let mut theme = resolved(look, system_dark);
    theme.pin(&look.overrides);
    if INCREASED_CONTRAST.get() {
        theme.with_increased_contrast()
    } else {
        theme
    }
}

/// Glass over a web page can have the opposite contrast to the browser window.
pub(crate) fn toolbar_theme(look: &Look, background: Color) -> Theme {
    let dark = background.to_oklab()[0] < DARK_BELOW_LIGHTNESS;
    let mut theme = tinted(
        dark,
        window_alpha(look),
        glass(look),
        Neutral::default(),
        look.accent,
    );
    theme.pin(&look.overrides);
    if INCREASED_CONTRAST.get() {
        theme.with_increased_contrast()
    } else {
        theme
    }
}

fn resolved(look: &Look, system_dark: bool) -> Theme {
    let forced = match look.mode {
        Mode::Auto => None,
        Mode::Light => Some(false),
        Mode::Dark => Some(true),
    };
    let alpha = window_alpha(look);
    let Some(picked) = look.background else {
        return tinted(
            forced.unwrap_or(system_dark),
            alpha,
            glass(look),
            Neutral::default(),
            look.accent,
        );
    };
    let strength = f32::from(look.background_opacity.min(100)) / 100.0;
    let base = tinted(
        forced.unwrap_or(system_dark),
        1.0,
        false,
        Neutral::default(),
        look.accent,
    );
    let window = base.window.mix(background_color(picked), strength);
    let window_to = look
        .gradient_to
        .map(|to| base.window.mix(background_color(to), strength));
    let [lightness, a, b, _] = window.to_oklab();
    let neutral = Neutral {
        hue: b.atan2(a).to_degrees().rem_euclid(360.0),
        chroma: (a.hypot(b) * COLOR_NEUTRAL_CHROMA).min(COLOR_NEUTRAL_CHROMA_MAX),
    };
    let mut theme = tinted(
        forced.unwrap_or(lightness < DARK_BELOW_LIGHTNESS),
        alpha,
        glass(look),
        neutral,
        look.accent,
    );
    theme.window = window.alpha(alpha);
    theme.window_to = window_to.map(|to| to.alpha(alpha));
    theme
}

/// Whether the interface draws glass: always on macOS, and on Linux where the compositor blurs
/// behind the window. Elsewhere the window stays opaque whatever the setting says.
pub(crate) fn glass(look: &Look) -> bool {
    look.glass_enabled && (cfg!(elaris_ui = "macos") || COMPOSITOR_BLUR.get())
}

/// Hosts `content` in a native glass surface when `enabled`. Only macOS has one; elsewhere the
/// authored fill and blur stay, so callers need no platform check.
pub(crate) fn native_glass_panel(
    cx: &mut elaris_ui::Cx<crate::app::AppState>,
    enabled: bool,
    key: &'static str,
    radius: f32,
    content: elaris_ui::El,
) -> elaris_ui::El {
    #[cfg(target_os = "macos")]
    if enabled {
        return cx.native_glass(key, radius.round() as u32, content);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (cx, enabled, key, radius);
    content
}

/// How much of the window's tint covers the glass behind it.
pub(crate) fn window_alpha(look: &Look) -> f32 {
    if !glass(look) {
        return 1.0;
    }
    let tint = f32::from(look.tint_opacity.min(100)) / 100.0;
    if cfg!(elaris_ui = "linux") {
        // Reduce visual noise sooner on compositors with a light blur, without losing clear glass
        // at zero. The protocol controls the region, not the blur radius.
        WAYLAND_MAX_TINT * tint * (2.0 - tint)
    } else {
        tint * GLASS_MAX_TINT
    }
}

/// Whether a frosted layer thickens Liquid Glass as the tint rises, so the glass blurs more the
/// more opaque it gets. Compositor blur has one strength, so only macOS layers it.
pub(crate) fn frosts(look: &Look) -> bool {
    cfg!(elaris_ui = "macos") && glass(look) && look.glass_style == GlassStyle::Liquid
}

pub(crate) fn background_color(color: BackgroundColor) -> Color {
    let (hue, saturation, value) = color.hsv();
    elaris_ui_kit::Hsv::new(hue, saturation, value).to_color()
}

/// The hue every neutral leans toward, and how far beyond its own chroma.
#[derive(Clone, Copy)]
struct Neutral {
    hue: f32,
    chroma: f32,
}

impl Default for Neutral {
    fn default() -> Self {
        Self {
            hue: HUE,
            chroma: 0.0,
        }
    }
}

fn tinted(dark: bool, alpha: f32, glass: bool, tint: Neutral, accent_choice: Accent) -> Theme {
    let neutral = |lightness: f32, chroma: f32| oklch(lightness, chroma + tint.chroma, tint.hue);
    // Copy keeps nearly neutral, so it reads the same over any colour.
    let ink =
        |lightness: f32, chroma: f32| oklch(lightness, chroma + tint.chroma * INK_TINT, tint.hue);
    let accent_swatch = accent_of(accent_choice);
    let accent = accent_focus_color(accent_choice, dark);
    let selection = if dark {
        accent_swatch.mix(Color::BLACK, 0.58)
    } else {
        accent_swatch.mix(Color::WHITE, 0.55)
    };
    // Over glass they stay translucent at any blur, so the glass still reads through them.
    let (chrome_ceiling, field_ceiling) = if glass {
        (GLASS_MAX_CHROME_ALPHA, GLASS_MAX_FIELD_ALPHA)
    } else {
        (1.0, 1.0)
    };
    // Keep the field and selected tab distinguishable even with the window tint turned off.
    const MIN_CHROME_ALPHA: f32 = 0.25;
    let chrome_alpha = MIN_CHROME_ALPHA + (chrome_ceiling - MIN_CHROME_ALPHA) * alpha;
    // Fields sit on the window rather than over it, so they follow its translucency closely and
    // let the backdrop read through instead of covering it with a near-solid block.
    const MIN_FIELD_ALPHA: f32 = 0.08;
    let field_alpha = MIN_FIELD_ALPHA + (field_ceiling - MIN_FIELD_ALPHA) * alpha;
    if dark {
        Theme {
            dark,
            window_to: None,
            window: neutral(0.185, 0.004).alpha(alpha),
            page: neutral(0.232, 0.005),
            internal_page: neutral(0.232, 0.005)
                .alpha((alpha + INTERNAL_PAGE_OPACITY_BOOST).min(1.0)),
            settings_surface: neutral(0.255, 0.006).alpha(chrome_alpha),
            settings_panel: neutral(0.255, 0.006).alpha(chrome_alpha),
            separator: oklcha(1.0, 0.0, 0.0, 0.07),
            text: ink(0.955, 0.003),
            text_muted: ink(0.81, 0.008),
            icon: ink(0.82, 0.006),
            accent,
            build_badge_dev_fill: oklch(0.85, 0.18, 90.0),
            build_badge_dev_text: neutral(0.24, 0.012),
            build_badge_alpha_fill: oklch(0.74, 0.14, 255.0),
            build_badge_alpha_text: oklch(0.22, 0.06, 255.0),
            build_badge_edge: oklch(1.0, 0.0, 0.0).alpha(0.5),
            #[cfg(not(elaris_ui = "linux"))]
            window_control: oklcha(1.0, 0.0, 0.0, 0.16),
            address_field: neutral(0.262, 0.006).alpha(field_alpha),
            control_border: neutral(0.56, 0.015),
            focus: accent,
            danger: oklch(0.72, 0.16, 25.0),
            selection,
            hover: neutral(0.66, 0.008).alpha(0.08),
            press: neutral(0.66, 0.008).alpha(0.13),
            tab_active: neutral(0.36, 0.009).alpha(chrome_alpha),
            tab_active_shadow: oklcha(0.0, 0.0, 0.0, 0.3),
            tab_drag: neutral(0.32, 0.009).alpha(chrome_alpha),
            tab_drop_indicator: accent,
            overlay_scrim: oklcha(0.0, 0.0, 0.0, 0.16),
            overlay_panel: neutral(0.255, 0.006),
            overlay_glass: neutral(0.255, 0.006).alpha(OVERLAY_GLASS_ALPHA),
            overlay_border: oklcha(1.0, 0.0, 0.0, 0.11),
            overlay_shadow: oklcha(0.0, 0.0, 0.0, 0.55),
            overlay_selected: accent.alpha(0.055),
            overlay_well: oklcha(1.0, 0.0, 0.0, 0.015),
            overlay_header: neutral(0.215, 0.005),
            overlay_control: oklcha(1.0, 0.0, 0.0, 0.055),
            overlay_control_hover: oklcha(1.0, 0.0, 0.0, 0.1),
            disabled_opacity: 0.35,
        }
    } else {
        Theme {
            dark,
            window_to: None,
            window: neutral(0.956, 0.007).alpha(alpha),
            page: oklch(1.0, 0.0, 0.0),
            internal_page: oklch(1.0, 0.0, 0.0)
                .alpha((alpha + INTERNAL_PAGE_OPACITY_BOOST).min(1.0)),
            settings_surface: neutral(0.971, 0.005).alpha(chrome_alpha),
            settings_panel: neutral(0.995, 0.002).alpha(chrome_alpha),
            separator: neutral(0.2, 0.02).alpha(0.08),
            text: ink(0.2, 0.008),
            text_muted: ink(0.38, 0.016),
            icon: ink(0.32, 0.01),
            accent,
            build_badge_dev_fill: oklch(0.85, 0.18, 90.0),
            build_badge_dev_text: neutral(0.24, 0.012),
            build_badge_alpha_fill: oklch(0.74, 0.14, 255.0),
            build_badge_alpha_text: oklch(0.22, 0.06, 255.0),
            build_badge_edge: oklch(1.0, 0.0, 0.0).alpha(0.5),
            #[cfg(not(elaris_ui = "linux"))]
            window_control: neutral(0.2, 0.02).alpha(0.16),
            address_field: neutral(0.929, 0.006).alpha(field_alpha),
            control_border: neutral(0.55, 0.015),
            focus: accent,
            danger: oklch(0.55, 0.2, 27.0),
            selection,
            hover: neutral(0.2, 0.02).alpha(0.06),
            press: neutral(0.2, 0.02).alpha(0.1),
            tab_active: oklch(1.0, 0.0, 0.0).alpha(chrome_alpha),
            tab_active_shadow: neutral(0.2, 0.02).alpha(0.18),
            tab_drag: neutral(0.968, 0.009).alpha(chrome_alpha),
            tab_drop_indicator: accent,
            overlay_scrim: neutral(0.2, 0.02).alpha(0.12),
            overlay_panel: neutral(0.995, 0.002),
            overlay_glass: neutral(0.995, 0.002).alpha(OVERLAY_GLASS_ALPHA),
            overlay_border: neutral(0.2, 0.02).alpha(0.12),
            overlay_shadow: neutral(0.2, 0.02).alpha(0.2),
            overlay_selected: accent.alpha(0.13),
            overlay_well: neutral(0.2, 0.02).alpha(0.05),
            overlay_header: neutral(0.955, 0.005),
            overlay_control: neutral(0.2, 0.02).alpha(0.05),
            overlay_control_hover: neutral(0.2, 0.02).alpha(0.09),
            disabled_opacity: 0.3,
        }
    }
}

/// Accent swatches and semantic accent tokens share one palette.
pub(crate) fn accent_color(accent: AccentColor) -> Color {
    let (lightness, chroma, hue) = accent_values(accent);
    oklch(lightness, chroma, hue)
}

/// How far a light page's selection mixes the accent toward white. Ladybird turns the opaque
/// result into the most transparent colour that looks the same over white, as macOS does.
const PAGE_SELECTION_LIGHT_MIX: f32 = 0.7;
/// A dark page's selection: the accent at this opacity, so text stays readable through it.
const PAGE_SELECTION_DARK_ALPHA: f32 = 0.6;

/// The page text selection colours for this accent, as `0xAARRGGBB` for light and dark pages.
pub(crate) fn page_selection_colors(accent: Accent) -> (u32, u32) {
    let swatch = accent_of(accent);
    let argb = |color: Color| {
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
        channel(color.a) << 24 | channel(color.r) << 16 | channel(color.g) << 8 | channel(color.b)
    };
    let light = swatch.mix(Color::WHITE, PAGE_SELECTION_LIGHT_MIX);
    let dark = Color {
        a: PAGE_SELECTION_DARK_ALPHA,
        ..swatch
    };
    (argb(light), argb(dark))
}

/// The swatch of a named or custom accent.
pub(crate) fn accent_of(accent: Accent) -> Color {
    match accent {
        Accent::Named(named) => accent_color(named),
        Accent::Custom(rgba) => color_of(rgba),
    }
}

pub(crate) fn color_of(rgba: Rgba) -> Color {
    // Theme files write hex, which is sRGB; Color is linear, as every token derived here is.
    let [r, g, b, a] = rgba.to_unit();
    let decode = elaris_ui::color::srgb_decode;
    Color {
        r: decode(r),
        g: decode(g),
        b: decode(b),
        a,
    }
}

fn accent_focus_color(accent: Accent, dark: bool) -> Color {
    let lightness = if dark { 0.72 } else { 0.55 };
    let (chroma, hue) = match accent {
        Accent::Named(named) => {
            let (_, chroma, hue) = accent_values(named);
            (chroma, hue)
        }
        Accent::Custom(rgba) => {
            let [_, a, b, _] = color_of(rgba).to_oklab();
            (a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
        }
    };
    oklch(lightness, chroma, hue)
}

fn accent_values(accent: AccentColor) -> (f32, f32, f32) {
    match accent {
        AccentColor::Blue => (0.67, 0.19, 255.0),
        AccentColor::Purple => (0.67, 0.16, 300.0),
        AccentColor::Pink => (0.67, 0.18, 350.0),
        AccentColor::Orange => (0.69, 0.15, 62.0),
        AccentColor::Green => (0.67, 0.16, 150.0),
        AccentColor::Gray => (0.65, 0.015, HUE),
    }
}

/// A folder icon's colour. Light and dark share chroma and hue; dark runs lighter so every colour
/// reads the same against its sidebar.
fn folder_color(color: FolderColor, dark: bool) -> Color {
    let (light, dark_lightness, chroma, hue) = match color {
        FolderColor::Red => (0.58, 0.74, 0.17, 25.0),
        FolderColor::Orange => (0.62, 0.78, 0.15, 58.0),
        FolderColor::Yellow => (0.60, 0.86, 0.13, 92.0),
        FolderColor::Green => (0.58, 0.76, 0.14, 150.0),
        FolderColor::Teal => (0.58, 0.76, 0.1, 195.0),
        FolderColor::Blue => (0.58, 0.74, 0.15, 255.0),
        FolderColor::Purple => (0.58, 0.74, 0.15, 300.0),
        FolderColor::Pink => (0.6, 0.76, 0.16, 350.0),
    };
    oklch(if dark { dark_lightness } else { light }, chroma, hue)
}

/// `color` at its appearance's lightness, moved away from `surfaces` until it keeps 3:1 on each
/// of them, as a custom window colour can sit near it.
fn folder_ink_on(color: FolderColor, dark: bool, surfaces: &[Color]) -> Color {
    let [start, a, b, _] = folder_color(color, dark).to_oklab();
    let (chroma, hue) = (a.hypot(b), b.atan2(a).to_degrees());
    let darken = surfaces.iter().all(|surface| surface.luminance() > 0.18);
    let mut lightness = start;
    loop {
        let ink = oklch(lightness, chroma, hue);
        let legible = surfaces
            .iter()
            .all(|&surface| contrast(ink, surface) >= FOLDER_INK_CONTRAST);
        if legible || !(0.0..=1.0).contains(&lightness) {
            return ink;
        }
        lightness += if darken { -0.01 } else { 0.01 };
    }
}

/// The least a folder's ink contrasts with what it sits on, as WCAG asks of icons.
const FOLDER_INK_CONTRAST: f32 = 3.0;

/// WCAG's contrast ratio of `foreground` drawn over the opaque `background`.
fn contrast(foreground: Color, background: Color) -> f32 {
    let foreground = paint(foreground, background).luminance();
    let background = background.luminance();
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

/// `foreground` drawn source-over on the opaque `background`. Rune colours are linear sRGB.
fn paint(foreground: Color, background: Color) -> Color {
    background.mix(foreground.alpha(1.0), foreground.a)
}
