// SPDX-License-Identifier: GPL-3.0-only

use super::*;

#[test]
fn overlay_rows_start_promptly_and_skip_delays_with_reduced_motion() {
    assert_eq!(overlay_row_delay(0, false), 0.0);
    assert_eq!(overlay_row_delay(200, false), OVERLAY_ROW_MAX_DELAY);
    assert_eq!(overlay_row_delay(200, true), 0.0);
}

#[test]
fn overlay_rows_enter_from_the_trigger_and_fade_out_in_place() {
    use elaris_ui::{Side, Transition};
    for (side, direction) in [
        (Side::Top, (0.0, 1.0)),
        (Side::Bottom, (0.0, -1.0)),
        (Side::Left, (1.0, 0.0)),
        (Side::Right, (-1.0, 0.0)),
    ] {
        let transition = overlay_row_transition(false, side);
        let offset = transition.insertion.offset;
        assert!(offset.x * direction.0 + offset.y * direction.1 > 0.0);
        assert_eq!(transition.removal, Transition::opacity().removal);
        assert_eq!(overlay_row_transition(true, side), Transition::none());
    }
}

#[test]
fn page_selection_follows_the_accent() {
    let (light, dark) = page_selection_colors(Accent::Named(AccentColor::Blue));
    // Opaque on light pages, for Ladybird to make translucent; translucent on dark ones.
    assert_eq!(light >> 24, 0xff);
    assert_eq!(
        dark >> 24,
        (PAGE_SELECTION_DARK_ALPHA * 255.0).round() as u32
    );
    // Light enough that dark text stays readable through it.
    assert!(light & 0xff > 0xc0, "{light:#010x}");
    assert_ne!(
        page_selection_colors(Accent::Named(AccentColor::Pink)),
        (light, dark)
    );
}

#[test]
fn sidebar_fills_follow_window_tint() {
    for dark in [false, true] {
        let accent = AccentColor::Blue;
        let clear = palette(dark, true, 0, accent);
        let tinted = palette(dark, true, 50, accent);
        let solid = palette(dark, false, 50, accent);
        for (clear, tinted, solid) in [
            (
                clear.address_field,
                tinted.address_field,
                solid.address_field,
            ),
            (clear.tab_active, tinted.tab_active, solid.tab_active),
            (clear.tab_drag, tinted.tab_drag, solid.tab_drag),
        ] {
            assert!(0.0 < clear.a && clear.a < tinted.a && tinted.a < solid.a);
            assert_eq!(solid.a, 1.0);
        }
        assert_eq!(tinted.text.a, 1.0);
    }
}

#[test]
fn folder_colours_stand_out_on_the_sidebar_and_the_picker() {
    let custom = |hex: &str| {
        let settings = Settings {
            background_color: BackgroundColor::from_hex(hex),
            background_opacity: 100,
            glass_enabled: false,
            ..Settings::default()
        };
        resolved(&settings.look(None), false)
    };
    let themes = [false, true]
        .map(|dark| palette(dark, true, 100, AccentColor::ALL[0]))
        .into_iter()
        // Greys around where the interface turns dark, the closest a folder colour gets.
        .chain(["#b0b0b0", "#a0a0a0", "#909090", "#808080", "#d0a070"].map(custom));
    for theme in themes {
        let window = theme.window.alpha(1.0);
        let tinted = paint(theme.hover.alpha(theme.hover.a * 0.75), window);
        let panel = theme.overlay_panel;
        for color in FolderColor::ALL {
            let sidebar = theme.folder_ink(Some(color));
            let picker = theme.folder_picker_ink(Some(color));
            for (ink, surface) in [
                (sidebar, window),
                (sidebar, paint(theme.hover, window)),
                (sidebar, paint(theme.hover, tinted)),
                (picker, panel),
                (picker, paint(theme.hover, panel)),
                (picker, paint(theme.overlay_selected, panel)),
            ] {
                let ratio = contrast(ink, surface);
                let dark = theme.dark;
                assert!(ratio >= 3.0, "{color:?} (dark={dark}): {ratio:.2} < 3");
            }
        }
    }
    // The usual sidebar keeps each colour as designed.
    let light = palette(false, true, 100, AccentColor::ALL[0]);
    assert_eq!(
        light.folder_ink(Some(FolderColor::Orange)).hex(),
        folder_color(FolderColor::Orange, false).hex()
    );
}

#[test]
fn floating_icon_buttons_remain_legible_over_web_content() {
    for dark in [false, true] {
        let theme = palette(dark, true, 100, AccentColor::ALL[0]);
        assert_eq!(theme.overlay_panel.a, 1.0);
        assert!(contrast(theme.control_border, theme.overlay_panel) >= 3.0);
        for state in [Color::TRANSPARENT, theme.hover, theme.press] {
            assert!(contrast(theme.icon, paint(state, theme.overlay_panel)) >= 4.5);
        }
    }
}

#[test]
fn kit_labels_and_focus_are_readable_on_derived_surfaces() {
    for dark in [false, true] {
        for accent in AccentColor::ALL {
            let theme = palette(dark, true, 100, accent);
            for base in [theme.settings_surface, theme.overlay_panel] {
                let kit = theme.kit(base);
                for surface in [kit.c.bg_base, kit.c.surface_raised, kit.c.bg_button_neutral] {
                    for state in [Color::TRANSPARENT, kit.c.hover, kit.c.pressed] {
                        let background = paint(state, surface);
                        assert!(contrast(kit.c.text_base, background) >= 4.5);
                        assert!(contrast(kit.c.text_faint, background) >= 4.5);
                        assert!(contrast(kit.c.icon_muted, background) >= 3.0);
                        let ratio = contrast(kit.c.border_focus, background);
                        assert!(
                            ratio >= 3.0,
                            "kit focus for {accent:?} (dark={dark}): {ratio:.2} < 3"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn address_and_favourite_wells_sit_below_the_current_tab() {
    for dark in [false, true] {
        for accent in AccentColor::ALL {
            let t = palette(dark, false, 100, accent);
            let well = t.address_field.luminance();
            let window = t.window.luminance();
            let active = t.tab_active.luminance();
            assert!(well < active);
            assert_eq!(
                well > window,
                dark,
                "only dark wells are lighter than the rail"
            );
        }
    }
}

/// A theme's own look with glass off, so the window is opaque to measure against.
fn solid(spec: &elaris_core::theme::ThemeSpec, system_dark: bool) -> Theme {
    let mut look = Look::new(&Settings::default(), spec);
    look.glass_enabled = false;
    for_look(&look, system_dark)
}

#[test]
fn every_preset_keeps_chrome_readable_in_either_system_appearance() {
    for (id, spec) in elaris_core::theme::presets::all() {
        for system_dark in [false, true] {
            let t = solid(spec, system_dark);
            assert_eq!(t.window.a, 1.0);
            for (role, base) in [
                ("window", t.window),
                ("active tab", t.tab_active),
                ("address field", t.address_field),
            ] {
                let base = paint(base, t.window);
                for treatment in [Color::TRANSPARENT, t.hover, t.press] {
                    let background = paint(treatment, base);
                    for (name, foreground, minimum) in [
                        ("text", t.text, 4.5),
                        ("muted text", t.text_muted, 4.5),
                        ("icon", t.icon, 3.0),
                        ("focus", t.focus, 3.0),
                    ] {
                        let ratio = contrast(foreground, background);
                        assert!(
                            ratio >= minimum,
                            "{id} {role} {name} (system dark {system_dark}): {ratio:.2}"
                        );
                    }
                }
            }
            if let Some(to) = t.window_to {
                for name_and_color in [("text", t.text), ("muted", t.text_muted)] {
                    assert!(contrast(name_and_color.1, to) >= 4.5, "{id} gradient end");
                }
            }
        }
    }
}

#[test]
fn a_theme_decides_light_or_dark_whatever_the_system_says() {
    use elaris_core::theme::Mode;
    for (id, spec) in elaris_core::theme::presets::all() {
        for system_dark in [false, true] {
            let want = match spec.mode {
                Some(Mode::Dark) => Some(true),
                Some(Mode::Light) => Some(false),
                _ => None,
            };
            assert_eq!(
                want.unwrap_or(system_dark),
                solid(spec, system_dark).dark,
                "{id}"
            );
        }
    }
}

#[test]
fn a_custom_accent_and_pinned_colours_reach_the_theme_and_contrast_still_wins() {
    use elaris_core::theme::{Accent, Rgba, ThemeSpec};
    let mut spec = ThemeSpec {
        accent: Some(Accent::Custom(Rgba::rgb(0x12, 0xab, 0x56))),
        ..ThemeSpec::default()
    };
    spec.overrides
        .insert("text_muted".into(), Rgba::rgb(0x10, 0x10, 0x10));
    spec.overrides
        .insert("tab_active".into(), Rgba::parse("#ff000080").unwrap());
    let t = solid(&spec, true);
    assert_eq!(t.text_muted, color_of(Rgba::rgb(0x10, 0x10, 0x10)));
    assert!((t.tab_active.a - 0.5).abs() < 0.01);
    assert!(t.accent.to_oklab()[1].hypot(t.accent.to_oklab()[2]) > 0.05);
    assert_ne!(
        t.accent,
        solid(&ThemeSpec::default(), true).accent,
        "the custom accent replaces the blue"
    );
    // Increase Contrast beats a pinned colour: muted copy takes the text colour.
    follow_system_contrast(true);
    let strong = solid(&spec, true);
    follow_system_contrast(false);
    assert_eq!(strong.text_muted, strong.text.alpha(1.0));
}

#[test]
fn a_theme_files_colour_is_read_as_srgb() {
    // The file writes CSS-style hex; the interface's colours are linear, so #4b5575 must not be
    // handed over as 0.29 linear, which would paint far lighter than the user asked for.
    let rgba = Rgba::parse("#4b5575").unwrap();
    assert_eq!(color_of(rgba), elaris_ui::color::hex("#4b5575").unwrap());
}

#[test]
fn a_gradient_theme_fades_the_window_and_a_plain_one_does_not() {
    let presets = elaris_core::theme::presets::all();
    let spec = |id: &str| {
        presets
            .iter()
            .find(|(known, _)| *known == id)
            .unwrap()
            .1
            .clone()
    };
    let aurora = solid(&spec("aurora"), true);
    let to = aurora.window_to.expect("aurora fades");
    assert_ne!(to, aurora.window);
    assert!(solid(&spec("graphite"), true).window_to.is_none());
    assert!(solid(&spec("elaris"), true).window_to.is_none());
}

#[test]
fn chrome_contrast_in_both_appearances() {
    for dark in [false, true] {
        for accent in AccentColor::ALL {
            let t = palette(dark, true, 100, accent);
            for (role, base) in [
                ("sidebar and inactive tabs", t.window),
                ("active tabs", t.tab_active),
                ("dragged tabs", t.tab_drag),
                ("address launcher", t.address_field),
                ("native pages", t.page),
                ("settings groups", t.settings_surface),
                ("overlay input and status", t.overlay_panel),
                (
                    "selected overlay row",
                    paint(t.overlay_selected, t.overlay_panel),
                ),
            ] {
                assert_eq!(t.window.a, 1.0, "{role} must have a stable backdrop");
                // Fields stay translucent over glass; they read against the window below.
                let base = paint(base, t.window);
                for treatment in [Color::TRANSPARENT, t.hover, t.press] {
                    let background = paint(treatment, base);
                    for (foreground, minimum) in [
                        (t.text, 4.5),
                        (t.text_muted, 4.5),
                        (t.icon, 3.0),
                        (t.focus, 3.0),
                    ] {
                        let ratio = contrast(foreground, background);
                        assert!(
                            ratio >= minimum,
                            "{role} (accent={accent:?}, dark={dark}): {ratio:.2} < {minimum}"
                        );
                    }
                }
            }
            assert!(contrast(t.text, t.selection) >= 4.5);
            assert!(contrast(t.tab_drop_indicator, t.window) >= 3.0);
            for background in [t.address_field, t.window, t.settings_surface] {
                assert!(contrast(t.control_border, background) >= 3.0);
            }
        }
    }
}

#[test]
fn increased_contrast_meets_enhanced_ratios_on_every_surface() {
    for dark in [false, true] {
        for accent in AccentColor::ALL {
            let normal = palette(dark, true, 100, accent);
            let t = palette(dark, true, 100, accent).with_increased_contrast();
            for background in [
                t.window,
                t.tab_active,
                t.address_field,
                t.page,
                t.settings_surface,
                t.overlay_panel,
            ] {
                let base = paint(background, t.window);
                for foreground in [t.text, t.text_muted, t.icon] {
                    let ratio = contrast(foreground, base);
                    assert!(ratio >= 7.0, "copy (dark={dark}): {ratio:.2} < 7");
                }
                for (name, foreground) in [
                    ("focus ring", t.focus),
                    ("control border", t.control_border),
                    ("overlay border", t.overlay_border),
                ] {
                    let ratio = contrast(foreground, base);
                    assert!(ratio >= 4.5, "{name} (dark={dark}): {ratio:.2} < 4.5");
                }
                let ratio = contrast(t.separator, base);
                assert!(ratio >= 3.0, "separator (dark={dark}): {ratio:.2} < 3");
            }
            // Only strokes and copy change; the surfaces keep the identity.
            assert_eq!(t.window, normal.window);
            assert_eq!(t.accent, normal.accent);
            assert_eq!(t.tab_active, normal.tab_active);
        }
    }
}

#[test]
fn themes_follow_the_systems_contrast_preference() {
    let settings = Settings::default();
    follow_system_contrast(false);
    let normal = for_settings(&settings, false);
    follow_system_contrast(true);
    let increased = for_settings(&settings, false);
    follow_system_contrast(false);
    assert_ne!(normal.text_muted, normal.text);
    assert_eq!(increased.text_muted, increased.text);
    assert_ne!(normal.control_border, increased.control_border);
}

#[cfg(elaris_ui = "linux")]
#[test]
fn wayland_tint_softens_the_backdrop_without_an_opaque_maximum() {
    let mut settings = Settings {
        glass_enabled: true,
        tint_opacity: 0,
        ..Settings::default()
    };
    follow_compositor_blur(true);
    assert_eq!(window_alpha(&settings.look(None)), 0.0);
    settings.tint_opacity = Settings::default().tint_opacity;
    assert!(window_alpha(&settings.look(None)) > 0.25);
    settings.tint_opacity = 100;
    assert!((window_alpha(&settings.look(None)) - WAYLAND_MAX_TINT).abs() < f32::EPSILON);
    follow_compositor_blur(false);
    assert_eq!(window_alpha(&settings.look(None)), 1.0);
}

#[test]
fn glass_shows_through_the_tint_where_the_system_blurs() {
    let settings = Settings {
        glass_enabled: true,
        tint_opacity: 20,
        ..Settings::default()
    };
    let mac = cfg!(elaris_ui = "macos");
    for blur in [false, true] {
        follow_compositor_blur(blur);
        let glass_on = mac || blur;
        assert_eq!(glass(&settings.look(None)), glass_on);
        assert_eq!(for_settings(&settings, true).window.a == 1.0, !glass_on);
    }
    follow_compositor_blur(false);
    let off = Settings {
        glass_enabled: false,
        ..settings
    };
    follow_compositor_blur(true);
    assert!(!glass(&off.look(None)), "the setting still turns glass off");
    follow_compositor_blur(false);
}

#[test]
fn default_theme_follows_the_system_appearance() {
    let settings = Settings::default();
    for system_dark in [false, true] {
        assert_eq!(for_settings(&settings, system_dark).dark, system_dark);
    }
}
