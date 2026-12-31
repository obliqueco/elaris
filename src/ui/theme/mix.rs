// SPDX-License-Identifier: GPL-3.0-only

use super::{INCREASED_CONTRAST, REDUCED_TRANSPARENCY, Theme, ink_on, paint, tinted};
use elaris_core::settings::Settings;
use elaris_session::spaces::{SpaceTheme, ThemePoint};
use elaris_ui::{Animatable, Color, color};

#[derive(Clone, Copy, Hash)]
pub(crate) struct Wash {
    pub(crate) colors: [Color; 3],
    pub(crate) home: [Color; 2],
    pub(super) web_page: Color,
}

fn hsl(hue: u16, saturation: f32, lightness: f32) -> Color {
    let l = lightness.round() / 100.0;
    let a = saturation.round() / 100.0 * l.min(1.0 - l);
    let channel = |offset: f32| {
        let k = (offset + f32::from(hue) / 30.0) % 12.0;
        color::srgb_decode(l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0))
    };
    let [r, g, b] = [0.0, 8.0, 4.0].map(channel);
    Color { r, g, b, a: 1.0 }
}

pub(crate) fn mix_color(point: ThemePoint) -> Color {
    let radius = f32::from(point.saturation) / 100.0;
    hsl(
        point.hue,
        (34.0 + radius * 80.0).min(96.0),
        90.0 - radius * 31.0,
    )
}

pub(super) fn glass_requested(mix: SpaceTheme) -> bool {
    mix.glass && !REDUCED_TRANSPARENCY.get()
}

/// How much a mix at `strength` covers the desktop. The upper half stays gentle, since most mixes
/// sit there, and the lower half falls away to clearly see-through.
fn glass_alpha(strength: f32) -> f32 {
    let below_half = (0.5 - strength).max(0.0);
    0.55 + 0.40 * strength - 1.6 * below_half * below_half
}

fn tone(point: ThemePoint, dark: bool, strength: f32, depth: f32) -> Color {
    let amount = f32::from(point.saturation) / 100.0 * strength * depth;
    let [_, a, b, _] = mix_color(point).to_oklab();
    let (lightness, chroma) = if dark {
        (0.215 + 0.18 * amount, 0.13 * amount)
    } else {
        (0.97 - 0.22 * amount, 0.125 * amount)
    };
    let scale = chroma / a.hypot(b).max(f32::EPSILON);
    let tone = Color::from_oklab([lightness, a * scale, b * scale - 0.008, 1.0]);
    let y = tone.luminance();
    if dark && y > 0.065 {
        tone.mix(Color::BLACK, 1.0 - 0.065 / y)
    } else if !dark && y < 0.46 {
        tone.mix(Color::WHITE, (0.46 - y) / (1.0 - y))
    } else {
        tone
    }
}

pub(crate) fn for_mix(settings: &Settings, mix: SpaceTheme, system_dark: bool) -> Theme {
    let dark = mix.dark(system_dark);
    let strength = f32::from(mix.intensity) / 100.0;
    let glass = super::glass_supported() && glass_requested(mix);
    let translucent =
        !INCREASED_CONTRAST.get() && (cfg!(not(elaris_ui = "macos")) || dark == system_dark);
    let alpha = if !glass {
        1.0
    } else if translucent {
        glass_alpha(strength)
    } else {
        let minimum = super::min_glass_alpha(dark);
        minimum + (0.99 - minimum) * strength
    };
    let points = &mix.colors[..usize::from(mix.count.clamp(1, 3))];
    let first = points[0];
    let last = points[points.len() - 1];
    let stop = |point| tone(point, dark, strength, 1.0).alpha(alpha);
    let start = stop(first);
    let end = stop(last);
    let middle = if points.len() == 3 {
        stop(points[1])
    } else {
        start.mix(end, 0.5)
    };
    let colors = [start, middle, end];
    let mut theme = tinted(dark, alpha, glass, settings.accent());
    theme.font_stretch = super::font::stretch(&settings.font);
    theme.window = start;
    theme.wash = Some(Wash {
        colors,
        home: [
            tone(first, dark, strength, if dark { 0.52 } else { 0.39 }),
            tone(last, dark, strength, if dark { 0.60 } else { 0.45 }),
        ],
        web_page: super::page_color(system_dark),
    });
    let radius = f32::from(first.saturation) / 100.0;
    // The slider also sets transparency, so a low value must not drain solid surfaces of colour.
    let tint = radius * (0.5 + 0.5 * strength);
    let surface = |s, d, l| hsl(first.hue, s, if dark { d } else { l });
    theme.internal_page = surface(tint * 34.0, 11.0, 98.0);
    theme.settings_surface = surface(6.0 + tint * 42.0, 15.0, 95.0);
    theme.settings_panel = surface(10.0 + tint * 52.0, 14.0, 93.0);
    // Every menu, panel and dialog sits on this colour.
    theme.overlay_panel = surface(10.0 + tint * 30.0, 17.0, 97.0);
    theme.overlay_glass = theme.overlay_panel.alpha(super::OVERLAY_GLASS_ALPHA);
    theme.overlay_header = theme.settings_panel;
    theme.text = color::hex(if dark { "#fbf9ff" } else { "#201e30" }).unwrap();
    theme.separator = theme.text.alpha(if dark { 0.16 } else { 0.12 });
    theme.overlay_border = theme.separator;
    let base = start.alpha(1.0);
    theme.address_field = if dark {
        base.mix(Color::WHITE, 0.035).alpha(0.65)
    } else {
        Color::WHITE.alpha(0.37)
    };
    theme.tab_active = if dark {
        base.mix(Color::WHITE, 0.065).alpha(0.78)
    } else {
        Color::WHITE.alpha(0.85)
    };
    theme.tab_drag = theme.tab_active.alpha(0.94);
    let pressed = colors.map(|stop| {
        let background = if translucent {
            stop.alpha(1.0)
        } else {
            super::over_desktop(stop, dark)
        };
        paint(theme.press, background)
    });
    let surfaces = [
        pressed[0],
        pressed[1],
        pressed[2],
        paint(theme.press, theme.tab_active.alpha(1.0)),
    ];
    let muted = color::hex(if dark { "#d4d3e0" } else { "#504d62" }).unwrap();
    theme.text_muted = ink_on(muted, &surfaces, 4.5);
    theme.icon = theme.text_muted;
    let lightness = if (28..208).contains(&first.hue) {
        24.0
    } else {
        37.0
    };
    let accent = surface((25.0 + radius * 65.0).min(74.0), 78.0, lightness);
    theme.accent = ink_on(accent, &surfaces, 3.0);
    theme.tab_drop_indicator = theme.accent;
    theme.focus = theme.accent;
    theme.control_border = ink_on(theme.control_border, &surfaces, 3.0);
    theme.overlay_selected = theme.accent.alpha(if dark { 0.09 } else { 0.12 });
    theme.selection = theme.internal_page.mix(theme.accent, 0.25);
    if INCREASED_CONTRAST.get() {
        theme.with_increased_contrast()
    } else {
        theme
    }
}

pub(super) fn blend(mut from: Theme, to: Theme, progress: f32) -> Theme {
    // Use the release spring's premultiplied Oklab interpolation so a new
    // swipe can catch a moving gradient without changing its colour.
    if progress >= 1.0 {
        return to;
    }
    let blend_at = |a: Color, b, t| if a == b { a } else { a.lerp(b, t) };
    let blend = |a, b| blend_at(a, b, progress);
    let window = blend(from.window, to.window);
    let wash = (from.wash.is_some() || to.wash.is_some()).then(|| {
        let stops = |theme: &Theme| theme.wash.map_or([theme.window; 3], |wash| wash.colors);
        let home = |theme: &Theme| theme.wash.map_or([Color::TRANSPARENT; 2], |wash| wash.home);
        Wash {
            colors: std::array::from_fn(|i| blend(stops(&from)[i], stops(&to)[i])),
            home: std::array::from_fn(|i| blend(home(&from)[i], home(&to)[i])),
            web_page: from.web_page(),
        }
    });
    // A translucent endpoint contributes less colour to the premultiplied
    // wash. Keep the panels in step with it while they share the same ink.
    let panel_progress = if from.dark != to.dark && window.a > 0.0 {
        progress * to.window.a / window.a
    } else {
        progress
    };
    let panel = blend_at(from.overlay_panel, to.overlay_panel, panel_progress);
    let glass = blend_at(from.overlay_glass, to.overlay_glass, panel_progress);
    if from.dark != to.dark {
        // Switch ink with the background's lightness. Blending opposite text
        // colours would make the labels disappear halfway through.
        let stops = wash.map_or([window; 3], |wash| wash.colors);
        let surfaces = stops.map(|stop| stop.alpha(1.0));
        let worst = |ink| {
            surfaces
                .iter()
                .map(|&stop| super::contrast(ink, stop))
                .fold(f32::MAX, f32::min)
        };
        if (worst(Color::WHITE) > worst(Color::BLACK)) == to.dark {
            from = to;
        }
        // Stops can straddle mid-grey. Keep the direction chosen above so
        // adjusting the ink never reverses its contrast on the selected controls.
        let backgrounds = [
            surfaces[0],
            surfaces[1],
            surfaces[2],
            panel,
            from.internal_page,
            paint(from.tab_active, window),
            paint(from.address_field, window),
        ];
        from.text = super::adjust_ink(from.text, &backgrounds, 4.5, !from.dark);
        from.text_muted = super::adjust_ink(from.text_muted, &backgrounds, 4.5, !from.dark);
        from.icon = from.text_muted;
        if INCREASED_CONTRAST.get() {
            from = from.with_increased_contrast();
        }
    } else {
        from.accent = blend(from.accent, to.accent);
        from.focus = blend(from.focus, to.focus);
        from.text = blend(from.text, to.text);
        from.text_muted = blend(from.text_muted, to.text_muted);
        from.icon = blend(from.icon, to.icon);
        from.control_border = blend(from.control_border, to.control_border);
        from.address_field = blend(from.address_field, to.address_field);
        from.tab_active = blend(from.tab_active, to.tab_active);
        from.internal_page = blend(from.internal_page, to.internal_page);
        from.settings_surface = blend(from.settings_surface, to.settings_surface);
        from.settings_panel = blend(from.settings_panel, to.settings_panel);
    }
    from.overlay_panel = panel;
    from.overlay_glass = glass;
    from.window = window;
    from.wash = wash;
    from
}
