// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_session::spaces::{SpaceTheme, ThemeMode, ThemePoint};

#[test]
fn sorbet_swatches_and_wash_follow_only_the_active_points() {
    let settings = Settings::default();
    let mut mix = SpaceTheme::default();
    assert_eq!(
        mix.colors.map(|point| mix_color(point).hex()),
        ["#5095fbff", "#c291edff", "#fb7250ff"]
    );
    let theme = |mix| for_mix(&settings, mix, false);
    let three = theme(mix);
    let [blue, lilac, peach] = three.wash.unwrap().colors;
    assert_ne!(blue, lilac);
    assert_ne!(lilac, peach);
    mix.count = 2;
    let two = theme(mix);
    assert_eq!(two.wash.unwrap().colors[2], lilac);
    mix.colors[2] = mix.colors[0];
    assert_eq!(theme(mix).digest(), two.digest());
    mix.count = 1;
    assert_eq!(theme(mix).wash.unwrap().colors, [blue; 3]);
    let mut changed = SpaceTheme::default();
    changed.colors[1].hue = 100;
    assert_ne!(theme(changed).digest(), three.digest());
}

#[test]
fn space_mode_changes_chrome_and_internal_pages_but_not_the_web_backing() {
    let settings = Settings::default();
    for system_dark in [false, true] {
        let draw = |mode| {
            for_mix(
                &settings,
                SpaceTheme {
                    mode,
                    ..Default::default()
                },
                system_dark,
            )
        };
        let light = draw(ThemeMode::Light);
        let dark = draw(ThemeMode::Dark);
        assert!(dark.dark && !light.dark);
        assert_eq!(draw(ThemeMode::Auto).dark, system_dark);
        assert_eq!(dark.web_page(), light.web_page());
        assert_eq!(dark.web_page(), for_settings(&settings, system_dark).page);
        assert!(contrast(dark.text, dark.page) >= 4.5);
        assert!(contrast(light.text, light.page) >= 4.5);
        assert!(dark.internal_page.luminance() < light.internal_page.luminance());
        assert!(dark.settings_panel.luminance() < light.settings_panel.luminance());
    }
}

#[test]
fn equal_strength_washes_keep_even_lightness_around_the_wheel() {
    let settings = Settings::default();
    for dark in [false, true] {
        let mut lightest = 0.0_f32;
        let mut darkest = 1.0_f32;
        for hue in (0..360).step_by(10) {
            let mix = SpaceTheme {
                colors: [ThemePoint {
                    hue,
                    saturation: 80,
                }; 3],
                intensity: 70,
                ..Default::default()
            };
            let wash = for_mix(&settings, mix, dark).wash.unwrap();
            let [lightness, a, b, _] = wash.colors[0].to_oklab();
            lightest = lightest.max(lightness);
            darkest = darkest.min(lightness);
            assert!((0.04..0.09).contains(&a.hypot(b)), "{dark} {hue}");
            let [_, home_a, home_b, _] = wash.home[0].to_oklab();
            assert!(home_a.hypot(home_b) < a.hypot(b));
        }
        assert!(lightest - darkest < 0.02, "{dark}: {darkest}..{lightest}");
    }
}

struct SystemPrefsGuard;

impl Drop for SystemPrefsGuard {
    fn drop(&mut self) {
        SRGB_DESKTOP.set(false);
        follow_compositor_blur(false);
        follow_system_contrast(false);
    }
}

#[test]
fn mixed_chrome_stays_legible_at_the_edges_of_the_wheel() {
    let settings = Settings::default();
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let contrast_modes: &[bool] = if cfg!(elaris_ui = "macos") {
        &[false, true]
    } else {
        &[true]
    };
    for &increased_contrast in contrast_modes {
        follow_system_contrast(increased_contrast);
        for (dark, srgb, intensity) in [false, true]
            .into_iter()
            .flat_map(|dark| {
                [false, true].map(|srgb| [1, 50, 100].map(|intensity| (dark, srgb, intensity)))
            })
            .flatten()
        {
            SRGB_DESKTOP.set(srgb);
            for hue in (0..360).step_by(10) {
                let mix = SpaceTheme {
                    colors: [0, 95, 200].map(|offset| ThemePoint {
                        hue: (hue + offset) % 360,
                        saturation: 100,
                    }),
                    mode: if dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    intensity,
                    ..Default::default()
                };
                let theme = for_mix(&settings, mix, !dark);
                for stop in theme.wash.unwrap().colors {
                    let background = if dark && !srgb {
                        paint(stop, Color::WHITE)
                    } else {
                        srgb_over(stop, if dark { Color::WHITE } else { Color::BLACK })
                    };
                    for layer in [Color::TRANSPARENT, theme.address_field, theme.tab_active] {
                        let bg = paint(theme.press, paint(layer, background));
                        for (ink, minimum) in [
                            (theme.text, 4.5),
                            (theme.text_muted, 4.5),
                            (theme.accent, 3.0),
                            (theme.focus, 3.0),
                        ] {
                            assert!(
                                contrast(ink, bg) >= minimum,
                                "increased={increased_contrast}, dark={dark}, srgb={srgb}, intensity={intensity}, hue={hue}, {ink:?} on {bg:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_mix_ranges_from_clear_glass_to_nearly_solid() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let alpha = |intensity, glass| {
        let mix = SpaceTheme {
            intensity,
            glass,
            ..Default::default()
        };
        for_mix(&Settings::default(), mix, true).window.a
    };
    let steps: Vec<_> = (0..=100).map(|strength| alpha(strength, true)).collect();
    assert!(steps[0] < 0.2, "{}", steps[0]);
    assert!((steps[100] - 0.95).abs() < 1e-5);
    for pair in steps.windows(2) {
        // Every step shows, and none jumps.
        assert!((0.003..0.03).contains(&(pair[1] - pair[0])), "{pair:?}");
    }
    // Mixes at 50% and above look as they did before the range grew.
    for (strength, alpha) in steps.iter().enumerate().skip(50) {
        let before = 0.55 + 0.40 * strength as f32 / 100.0;
        assert!((alpha - before).abs() < 1e-5, "{strength}");
    }
    for strength in [0, 50, 100] {
        assert_eq!(alpha(strength, false), 1.0);
    }
}

#[cfg(elaris_ui = "linux")]
#[test]
fn wayland_mix_stays_translucent_with_legible_stops() {
    let settings = Settings::default();
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    follow_system_contrast(false);
    for srgb in [false, true] {
        SRGB_DESKTOP.set(srgb);
        for dark in [false, true] {
            for system_dark in [false, true] {
                let mode = if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                };
                let default_mix = SpaceTheme {
                    mode,
                    ..Default::default()
                };
                let default_theme = for_mix(&settings, default_mix, system_dark);
                let expected_default = 0.55 + 0.40 * (f32::from(default_mix.intensity) / 100.0);
                assert!(
                    (default_theme.window.a - expected_default).abs() < 1e-5,
                    "srgb={srgb}, dark={dark}, system_dark={system_dark}, alpha={}",
                    default_theme.window.a
                );

                let full_mix = SpaceTheme {
                    colors: [0, 95, 200].map(|hue| ThemePoint {
                        hue,
                        saturation: 100,
                    }),
                    mode,
                    intensity: 100,
                    ..Default::default()
                };
                let full_theme = for_mix(&settings, full_mix, system_dark);
                assert!(
                    (full_theme.window.a - 0.95).abs() < 1e-5,
                    "srgb={srgb}, dark={dark}, system_dark={system_dark}, alpha={}",
                    full_theme.window.a
                );
                for stop in full_theme.wash.unwrap().colors {
                    let background = stop.alpha(1.0);
                    for layer in [
                        Color::TRANSPARENT,
                        full_theme.address_field,
                        full_theme.tab_active,
                    ] {
                        let bg = paint(full_theme.press, paint(layer, background));
                        for (ink, minimum) in [
                            (full_theme.text, 4.5),
                            (full_theme.text_muted, 4.5),
                            (full_theme.accent, 3.0),
                            (full_theme.focus, 3.0),
                        ] {
                            assert!(
                                contrast(ink, bg) >= minimum,
                                "srgb={srgb}, dark={dark}, system_dark={system_dark}, {ink:?} on {bg:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn selected_page_rows_keep_notes_metrics_and_actions_readable() {
    for dark in [false, true] {
        let t = palette(dark, true, 100);
        let surface = paint(t.settings_surface, paint(t.internal_page, t.window));
        let selected = paint(t.overlay_selected, surface);
        for background in [selected, paint(t.hover, selected)] {
            for (ink, minimum) in [
                (t.text, 4.5),
                (t.text_muted, 4.5),
                (t.icon, 3.0),
                (t.focus, 3.0),
            ] {
                let ratio = contrast(ink, background);
                assert!(ratio >= minimum, "{dark}: {ratio} < {minimum}");
            }
        }
    }
}

#[test]
fn private_labels_and_find_status_keep_text_contrast() {
    for dark in [false, true] {
        let t = solid(dark);
        assert!(contrast(t.window_accent_ink(), t.window) >= 4.5);
    }
    for page in [Color::BLACK, Color::WHITE] {
        let surface = paint(find_surface().alpha(FIND_GLASS_ALPHA), page);
        assert!(contrast(find_secondary_ink(), surface) >= 4.5);
    }
}

#[test]
fn sleeping_tabs_keep_both_lines_readable_in_the_panel_and_sidebar() {
    for dark in [false, true] {
        let t = palette(dark, true, 100);
        for background in [t.window, t.overlay_panel, t.settings_surface] {
            for ink in [t.text, t.text_muted] {
                let ratio = contrast(ink.alpha(ink.a * ASLEEP_OPACITY), background);
                assert!(ratio >= 4.5, "{dark}: {ratio}");
            }
        }
    }
}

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
}

#[test]
fn sidebar_fills_follow_window_tint() {
    for dark in [false, true] {
        let clear = palette(dark, true, 0);
        let tinted = palette(dark, true, 50);
        let solid = palette(dark, false, 50);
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
    let themes = [false, true].map(|dark| palette(dark, true, 100));
    for theme in themes {
        let window = theme.window.alpha(1.0);
        let tinted = paint(theme.hover.alpha(theme.hover.a * 0.75), window);
        let panel = theme.overlay_panel;
        let sidebar = theme.text_muted;
        let picker = theme.text_muted;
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
            assert!(ratio >= 3.0, "(dark={dark}): {ratio:.2} < 3");
        }
    }
}

#[test]
fn floating_icon_buttons_remain_legible_over_web_content() {
    for dark in [false, true] {
        let theme = palette(dark, true, 100);
        assert_eq!(theme.overlay_panel.a, 1.0);
        assert!(contrast(theme.control_border, theme.overlay_panel) >= 3.0);
        for state in [Color::TRANSPARENT, theme.hover, theme.press] {
            assert!(contrast(theme.icon, paint(state, theme.overlay_panel)) >= 4.5);
        }
    }
}

#[test]
fn segmented_labels_stay_readable_on_the_track_and_selection() {
    for dark in [false, true] {
        let theme = palette(dark, true, 100);
        for base in [theme.settings_surface, theme.overlay_panel] {
            let kit = theme.kit(base);
            let look = kit.metrics.segmented_look.unwrap();
            assert!(contrast(kit.c.text_base, look.selection) >= 4.5);
            assert!(contrast(kit.c.text_muted, look.track) >= 4.5);
            assert!(look.selection.luminance() > look.track.luminance());
        }
    }
}

#[test]
fn kit_labels_and_focus_are_readable_on_derived_surfaces() {
    for dark in [false, true] {
        let theme = palette(dark, true, 100);
        for base in [theme.settings_surface, theme.overlay_panel] {
            let kit = theme.kit(base);
            for surface in [kit.c.bg_base, kit.c.surface_raised, kit.c.bg_button_neutral] {
                for state in [Color::TRANSPARENT, kit.c.hover, kit.c.pressed] {
                    let background = paint(state, surface);
                    assert!(contrast(kit.c.text_base, background) >= 4.5);
                    assert!(contrast(kit.c.text_faint, background) >= 4.5);
                    assert!(contrast(kit.c.icon_muted, background) >= 3.0);
                    let ratio = contrast(kit.c.border_focus, background);
                    assert!(ratio >= 3.0, "kit focus (dark={dark}): {ratio:.2} < 3");
                }
            }
        }
    }
}

#[test]
fn address_and_favourite_wells_sit_below_the_current_tab() {
    for dark in [false, true] {
        let t = palette(dark, false, 100);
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

/// A theme's own look with glass off, so the window is opaque to measure against.
fn solid(system_dark: bool) -> Theme {
    for_settings(
        &Settings {
            glass_enabled: false,
            ..Settings::default()
        },
        system_dark,
    )
}

#[test]
fn chrome_stays_readable_in_either_system_appearance() {
    for system_dark in [false, true] {
        let t = solid(system_dark);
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
                        "{role} {name} (system dark {system_dark}): {ratio:.2}"
                    );
                }
            }
        }
    }
}

#[test]
fn chrome_contrast_in_both_appearances() {
    for dark in [false, true] {
        let t = palette(dark, true, 100);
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
                        "{role} (dark={dark}): {ratio:.2} < {minimum}"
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

#[test]
fn increased_contrast_meets_enhanced_ratios_on_every_surface() {
    for dark in [false, true] {
        let normal = palette(dark, true, 100);
        let t = palette(dark, true, 100).with_increased_contrast();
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
fn wayland_tabs_stay_readable_with_increased_contrast_without_blur() {
    fn check_rows(t: &Theme, window: Color, blend: fn(Color, Color) -> Color) {
        for state in [Color::TRANSPARENT, t.hover, t.press] {
            let inactive = blend(state, window);
            let active = blend(state, blend(t.tab_active, window));
            for (ink, background, minimum) in [
                (t.text_muted, inactive, 4.5),
                (t.text_muted.alpha(ASLEEP_OPACITY), inactive, 4.5),
                (t.text, active, 4.5),
                (t.icon, inactive, 3.0),
                (t.focus, inactive, 3.0),
            ] {
                let ratio = contrast(blend(ink, background), background);
                assert!(
                    ratio >= minimum,
                    "{ink:?} on {background:?}: {ratio:.2} < {minimum}"
                );
            }
        }
    }

    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    follow_system_contrast(true);
    for (dark, srgb) in [(true, true), (true, false), (false, true), (false, false)] {
        SRGB_DESKTOP.set(srgb);
        let mut last_alpha = 0.0;
        for tint_opacity in 0..=100 {
            let settings = Settings {
                glass_enabled: true,
                tint_opacity,
                ..Settings::default()
            };
            let t = for_settings(&settings, dark);
            let desktop = if dark { Color::WHITE } else { Color::BLACK };
            // Only a desktop known to blend in sRGB is spared the linear case.
            let linear = (!srgb).then(|| paint(t.window, desktop));
            for window in linear.into_iter().chain([srgb_over(t.window, desktop)]) {
                check_rows(&t, window, paint);
                check_rows(&t, window, srgb_over);
            }
            assert!(t.window.a > last_alpha);
            last_alpha = t.window.a;
        }
    }
}

#[cfg(elaris_ui = "linux")]
#[test]
fn wayland_tint_spans_clear_glass_to_frosted_without_inverting_ink() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    follow_system_contrast(false);
    for srgb in [false, true] {
        SRGB_DESKTOP.set(srgb);
        for dark in [true, false] {
            let solid = for_settings(
                &Settings {
                    glass_enabled: false,
                    ..Settings::default()
                },
                dark,
            );
            let mut last_alpha: Option<f32> = None;
            for tint_opacity in 0..=100 {
                let settings = Settings {
                    glass_enabled: true,
                    tint_opacity,
                    ..Settings::default()
                };
                let t = for_settings(&settings, dark);
                if let Some(prev) = last_alpha {
                    assert!(
                        t.window.a > prev,
                        "srgb={srgb}, dark={dark}, tint={tint_opacity}: {} <= {prev}",
                        t.window.a
                    );
                }
                last_alpha = Some(t.window.a);
                assert_eq!(t.text_muted, solid.text_muted);
                assert_eq!(t.focus, solid.focus);
            }
            let alpha_at = |tint_opacity| {
                for_settings(
                    &Settings {
                        glass_enabled: true,
                        tint_opacity,
                        ..Settings::default()
                    },
                    dark,
                )
                .window
                .a
            };
            assert_eq!(alpha_at(0), 0.0);
            assert!((alpha_at(20) - 0.306).abs() < 1e-5);
            assert!((alpha_at(100) - 0.85).abs() < 1e-5);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn wayland_starts_solid_and_restores_frosted_when_blur_returns() {
    let mut settings = Settings::default();
    follow_compositor_blur(true);
    let solid = for_settings(&settings, true);
    assert_eq!(solid.window.a, 1.0);
    settings.glass_enabled = true;
    let frosted = for_settings(&settings, true);
    assert!(frosted.window.a < 1.0);
    follow_compositor_blur(false);
    assert_eq!(for_settings(&settings, true).digest(), solid.digest());
    follow_compositor_blur(true);
    assert_eq!(for_settings(&settings, true).digest(), frosted.digest());
    follow_compositor_blur(false);
}

#[cfg(elaris_ui = "macos")]
#[test]
fn window_glass_does_not_change_light_control_tints() {
    let mut settings = Settings {
        glass_enabled: true,
        tint_opacity: 20,
        ..Settings::default()
    };
    let on = for_settings(&settings, false);
    settings.glass_enabled = false;
    let off = for_settings(&settings, false);
    assert!(on.window.a < off.window.a);
    assert_eq!(off.window.a, 1.0);
    assert_eq!(on.address_field, off.address_field);
    assert_eq!(on.tab_active, off.tab_active);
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
        assert_eq!(glass(&settings), glass_on);
        assert_eq!(for_settings(&settings, true).window.a == 1.0, !glass_on);
    }
    follow_compositor_blur(false);
    let off = Settings {
        glass_enabled: false,
        ..settings
    };
    follow_compositor_blur(true);
    assert!(!glass(&off), "the setting still turns glass off");
    follow_compositor_blur(false);
}

#[test]
fn default_theme_follows_the_system_appearance() {
    let settings = Settings::default();
    for system_dark in [false, true] {
        assert_eq!(for_settings(&settings, system_dark).dark, system_dark);
    }
}

#[test]
fn a_dark_page_selects_in_the_accent_the_window_shows() {
    let (_, dark) = page_selection_colors(Accent::Named(AccentColor::Blue));
    // The same sRGB colour the window draws the accent in, as `#rrggbb`.
    let shown = &accent_color(AccentColor::Blue).hex()[1..7];
    assert_eq!(format!("{:06x}", dark & 0x00ff_ffff), shown);
}

#[test]
fn accent_choices_update_focus_and_selection_without_changing_the_window() {
    let mut settings = Settings::default();
    for dark in [false, true] {
        let initial = for_settings(&Settings::default(), dark);
        for accent in AccentColor::ALL {
            settings.set_accent_color(accent);
            let theme = for_settings(&settings, dark);
            assert_eq!(theme.window, initial.window);
            assert_eq!(theme.focus, accent_focus_color(Accent::Named(accent), dark));
            assert_eq!(theme.accent, theme.focus);
            assert_eq!(
                theme.selection == initial.selection,
                accent == AccentColor::Blue
            );
            assert!(contrast(theme.focus, theme.window) >= 3.0);
        }
    }
    let (_, dark) = page_selection_colors(Accent::Desktop([0x3b, 0x82, 0xf6]));
    assert_eq!(dark & 0x00ffffff, 0x003b82f6);
}

fn assert_menu_contrast(theme: &Theme) {
    let backdrop = if theme.dark {
        Color::WHITE
    } else {
        Color::BLACK
    };
    for style in [theme.menu_style(false), theme.context_menu_style()] {
        assert_eq!(style.hover, theme.accent.alpha(style.hover.a));
        assert!(style.press.a > style.hover.a);
        let tick = style.accent_ink();
        let check = |bg| {
            for (name, ink, minimum) in [
                ("text", style.text, 4.5),
                ("icon", theme.icon, 3.0),
                ("leading tick or chevron", theme.text_muted, 3.0),
                ("accent tick", tick, 3.0),
            ] {
                let ratio = contrast(ink, bg);
                assert!(
                    ratio >= minimum,
                    "menu {name} on {} with accent {}: {ratio}",
                    bg.hex(),
                    theme.accent.hex()
                );
            }
        };
        for over in [paint as fn(Color, Color) -> Color, srgb_over] {
            let frosted = over(theme.menu_glass(style.panel), backdrop);
            for surface in [style.panel, frosted] {
                // Submenu triggers keep their fill while the child panel is open.
                for base in [surface, over(style.hover, surface)] {
                    let focused = over(style.focus, base);
                    for bg in [
                        base,
                        focused,
                        over(style.hover, base),
                        over(style.hover, focused),
                    ] {
                        check(bg);
                        check(over(style.press, bg));
                    }
                }
            }
        }
    }
}

#[test]
fn menu_surface_and_row_states_follow_theme_with_readable_contrast() {
    let mut settings = Settings::default();
    for dark in [false, true] {
        for accent in AccentColor::ALL {
            settings.set_accent_color(accent);
            assert_menu_contrast(&for_settings(&settings, dark));
        }
        for (hue, saturation, intensity) in [(220, 80, 80), (60, 100, 0), (207, 100, 100)] {
            let mix = SpaceTheme {
                colors: [ThemePoint { hue, saturation }; 3],
                count: 1,
                intensity,
                mode: if dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                ..Default::default()
            };
            assert_menu_contrast(&for_mix(&settings, mix, dark));
        }
    }
}

#[test]
fn a_digest_tells_themes_apart_by_every_part() {
    let theme = palette(false, true, 50);
    assert_eq!(theme.digest(), theme.clone().digest());
    let changes: [fn(&mut Theme); 5] = [
        |theme| theme.dark = !theme.dark,
        |theme| theme.window = theme.text,
        |theme| std::mem::swap(&mut theme.hover, &mut theme.press),
        |theme| theme.overlay_control_hover = theme.text,
        |theme| theme.disabled_opacity += 0.1,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut changed = theme.clone();
        change(&mut changed);
        assert_ne!(changed.digest(), theme.digest(), "change {index}");
    }
}

fn space_theme(hue: u16, saturation: u8, intensity: u8, dark: bool) -> Theme {
    let mix = SpaceTheme {
        colors: [ThemePoint { hue, saturation }; 3],
        count: 1,
        intensity,
        mode: if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        ..Default::default()
    };
    for_mix(&Settings::default(), mix, dark)
}

#[test]
fn menus_and_panels_share_a_colour_that_stays_tinted_at_every_strength() {
    let chroma = |color: Color| {
        let [_, a, b, _] = color.to_oklab();
        a.hypot(b)
    };
    for dark in [false, true] {
        let plain = palette(dark, true, 100);
        for theme in [&plain, &space_theme(216, 81, 80, dark)] {
            for style in [theme.menu_style(false), theme.context_menu_style()] {
                assert_eq!(style.panel, theme.overlay_panel);
            }
        }
        for hue in (0..360).step_by(30) {
            let [faint, medium, strong] =
                [0, 50, 100].map(|strength| space_theme(hue, 100, strength, dark).overlay_panel);
            let case = format!("hue {hue}, dark {dark}");
            let grey = space_theme(hue, 0, 0, dark).overlay_panel;
            assert!(chroma(plain.overlay_panel) < chroma(faint), "{case}");
            let strong_grey = space_theme(hue, 0, 100, dark).overlay_panel;
            assert_eq!(grey, strong_grey, "{case}");
            assert!(chroma(grey) * 1.8 < chroma(faint), "{case}");
            assert!(chroma(faint) < chroma(medium), "{case}");
            assert!(chroma(medium) < chroma(strong), "{case}");
            let shift = (faint.to_oklab()[0] - strong.to_oklab()[0]).abs();
            assert!(shift < 0.06, "{case}: lightness moved {shift}");
        }
    }
}

#[test]
fn only_a_chosen_accent_tints_menus_panels_and_settings() {
    let surfaces = |theme: &Theme| {
        [
            theme.internal_page,
            theme.settings_surface,
            theme.settings_panel,
            theme.overlay_panel,
            theme.overlay_glass,
            theme.overlay_header,
        ]
    };
    let chroma = |color: Color| {
        let [_, a, b, _] = color.to_oklab();
        a.hypot(b)
    };
    let mut state = crate::app::AppState::new(None);
    for dark in [false, true] {
        state.settings = Settings::default();
        let neutral = for_window(&state, dark);
        #[cfg(target_os = "linux")]
        {
            state.settings.desktop_accent = Some([200, 40, 120]);
            assert_eq!(surfaces(&for_window(&state, dark)), surfaces(&neutral));
        }
        for accent in AccentColor::ALL {
            state.settings.set_accent_color(accent);
            let theme = for_window(&state, dark);
            assert_eq!(theme.window, neutral.window, "{accent:?}");
            if accent == AccentColor::Gray {
                assert_eq!(surfaces(&theme), surfaces(&neutral));
                continue;
            }
            let minimum = if dark { 0.02 } else { 0.004 };
            for (surface, plain) in surfaces(&theme).into_iter().zip(surfaces(&neutral)) {
                assert!(chroma(surface) > minimum, "{accent:?}, dark {dark}");
                assert_eq!(surface.a, plain.a);
            }
        }
    }
}

#[test]
fn panel_content_stays_readable_in_every_space_theme() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let mut failures = Vec::new();
    let mut check = |theme: Theme, case: String| {
        let theme = theme.for_panel();
        let backdrop = if theme.dark {
            Color::WHITE
        } else {
            Color::BLACK
        };
        let mut require = |name: &str, ink, background, minimum| {
            let ratio = contrast(ink, background);
            if ratio < minimum {
                failures.push(format!(
                    "{case}: {name} on {} {ratio:.2} < {minimum}",
                    background.hex()
                ));
            }
        };
        for over in [paint as fn(Color, Color) -> Color, srgb_over] {
            let states = |base| {
                let hovered = over(theme.hover, base);
                [base, hovered, over(theme.press, hovered)]
            };
            let frosted = over(theme.menu_glass(theme.overlay_panel), backdrop);
            for panel in [theme.overlay_panel, frosted] {
                for row in states(panel) {
                    require("row text", theme.text, row, 4.5);
                    require("row value", theme.text_muted, row, 4.5);
                    require("focus ring", theme.focus, row, 3.0);
                    let well = over(theme.overlay_control, row);
                    require("icon badge", theme.icon, well, 3.0);
                    for (name, ink) in [("accent", theme.accent), ("danger", theme.danger)] {
                        require(name, ink, over(ink.alpha(BADGE_TINT), row), 3.0);
                    }
                }
                let card = over(theme.overlay_control, panel);
                for button in states(card) {
                    require("button text", theme.text, button, 4.5);
                    require("button icon", theme.icon, button, 3.0);
                }
                require("card note", theme.text_muted, card, 4.5);
                require("card warning", theme.danger, card, 3.0);
                let well = over(theme.overlay_control, card);
                require("inactive shields badge", theme.icon, well, 3.0);
            }
        }
    };
    for increased in [false, true] {
        follow_system_contrast(increased);
        for dark in [false, true] {
            let case = format!("dark {dark}, increased contrast {increased}");
            for accent in AccentColor::ALL {
                let mut settings = Settings::default();
                settings.set_accent_color(accent);
                check(for_settings(&settings, dark), format!("{accent:?}, {case}"));
            }
            for hue in (0..360).step_by(15) {
                for saturation in [0, 50, 100] {
                    for strength in [0, 50, 100] {
                        check(
                            space_theme(hue, saturation, strength, dark),
                            format!("hue {hue}, {saturation}% at {strength}%, {case}"),
                        );
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn increased_contrast_keeps_menus_and_panels_solid() {
    let _guard = SystemPrefsGuard;
    let mut state = crate::app::AppState::new(None);
    state.settings.glass_enabled = true;
    for theme in [None, Some(SpaceTheme::default())] {
        state.set_space_theme(theme);
        for increased in [false, true] {
            follow_compositor_blur(true);
            follow_system_contrast(increased);
            assert_eq!(menu_panel_glass(&state), !increased);
            assert_eq!(window_panel_glass(&state), !increased);
        }
    }
}

fn frosted(tint_opacity: u8, dark: bool) -> Theme {
    for_settings(
        &Settings {
            glass_enabled: true,
            tint_opacity,
            ..Settings::default()
        },
        dark,
    )
}

#[test]
fn dark_glass_fills_lighten_the_backdrop_without_greying_it() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let encoded = |color: Color| [color.r, color.g, color.b].map(elaris_ui::color::srgb_encode);
    for tint in [0, 15, 37, 60, 100] {
        let t = frosted(tint, true);
        for wallpaper in ["#226b9c", "#e15f3c", "#1ea896", "#783cbe", "#0a0c16"] {
            let window = srgb_over(t.window, elaris_ui::color::hex(wallpaper).unwrap());
            let mut last = window;
            // Each step is lighter than the one before, in every channel.
            for fill in [t.address_field, t.tab_drag, t.tab_active] {
                let shown = srgb_over(fill, window);
                for (lit, below) in encoded(shown).into_iter().zip(encoded(last)) {
                    assert!(lit > below, "{wallpaper} at {tint}: {shown:?} on {last:?}");
                }
                last = shown;
            }
            // The current tab's title is at least as clear as those of the tabs beside it.
            assert!(contrast(t.text, last) >= contrast(t.text_muted, window));
        }
    }
}

// macOS also draws its own glass material behind the tint, which these colours can't model.
#[cfg(elaris_ui = "linux")]
#[test]
fn dark_glass_labels_stay_readable_over_dark_and_mid_wallpapers() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    // Lightening alone can't keep labels readable over bright wallpapers at low opacity.
    for (tint, wallpaper) in [
        (15, "#0a0c16"),
        (15, "#226b9c"),
        (37, "#1ea896"),
        (60, "#e15f3c"),
        (100, "#fdcb47"),
    ] {
        let t = frosted(tint, true);
        assert_eq!(t.tab_text(false, false), t.text_muted);
        assert_eq!(t.tab_text(false, true), t.control_muted());
        assert_ne!(t.control_muted(), t.text);
        let window = srgb_over(t.window, elaris_ui::color::hex(wallpaper).unwrap());
        for fill in [t.address_field, t.tab_drag, t.tab_active] {
            let shown = srgb_over(fill, window);
            for (ink, minimum) in [(t.text, 4.5), (t.control_muted(), 4.5), (t.icon, 3.0)] {
                let ratio = contrast(ink, shown);
                assert!(ratio >= minimum, "{wallpaper} at {tint}: {ink:?} = {ratio}");
            }
        }
        // The field must not vanish into a dark window.
        assert!(contrast(srgb_over(t.address_field, window), window) >= 1.02);
    }
}

#[cfg(elaris_ui = "linux")]
#[test]
fn address_zoom_strengthens_its_label_only_on_glass() {
    use crate::ui::sidebar::header::zoom_indicator;
    use elaris_ui::{Env, Runtime};

    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let t = frosted(15, true);
    for (connected, ink) in [(false, t.control_muted()), (true, t.text_muted)] {
        let mut state = crate::app::AppState::new(Some("https://example.org"));
        state.settings.tab_layout = elaris_core::settings::TabLayout::Horizontal;
        state.settings.compact_tabs = false;
        state.settings.horizontal_connected_tabs = connected;
        let id = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(id).unwrap().zoom_override = Some(125);
        let mut ui = Runtime::new(
            state,
            |state, _| zoom_indicator(state, &frosted(15, true), &mut Vec::new()).unwrap(),
            (200.0, 40.0),
            Env::new(true, 1.0),
        );
        ui.frame(0.0);
        let label = ui
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("125%"))
            .unwrap();
        assert_eq!(label.text_color, Some(ink));
    }
}

#[test]
fn a_toolbar_over_a_page_keeps_its_grey_under_glass() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let mut state = crate::app::AppState::new(Some("https://example.com/"));
    state.settings.glass_enabled = true;
    state.settings.tint_opacity = 20;
    let page = elaris_ui::color::hex("#2563eb").unwrap();
    let toolbar = toolbar_theme(&state, page);
    assert!(toolbar.dark);
    assert_eq!(toolbar.address_field.alpha(1.0), dark_field());
    assert_eq!(toolbar.control_muted(), toolbar.text_muted);
    assert_ne!(
        toolbar.address_field,
        for_window(&state, true).address_field
    );
}

#[test]
fn only_dark_glass_uses_the_translucent_highlights() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let glass = frosted(20, true);
    assert!(glass.lifts_glass());
    assert!(!frosted(20, false).lifts_glass());
    let is_white = |t: &Theme| t.address_field.alpha(1.0) == Color::WHITE;
    assert!(is_white(&glass));
    let greys = solid(true);
    // Opaque and carried surfaces keep a grey, never the white itself.
    assert_eq!(glass.opaque_field(), greys.address_field.alpha(1.0));
    assert_eq!(glass.opaque_tab(), greys.tab_active.alpha(1.0));
    assert_eq!(glass.carried(glass.tab_drag), glass.opaque_field());

    assert!(!is_white(&greys));
    assert_eq!(greys.carried(greys.tab_drag), greys.tab_drag);
    REDUCED_TRANSPARENCY.set(true);
    let reduced = frosted(20, true);
    REDUCED_TRANSPARENCY.set(false);
    assert_eq!(reduced.address_field, dark_field());
    assert_eq!(reduced.tab_active, dark_tab());
    follow_system_contrast(true);
    let increased = frosted(20, true);
    let expected = tinted(
        true,
        increased.window.a,
        true,
        Accent::Named(AccentColor::Blue),
    );
    assert_eq!(increased.address_field, expected.address_field);
    assert_eq!(increased.tab_active, expected.tab_active);
    assert_eq!(increased.tab_drag, expected.tab_drag);
}

#[test]
fn dark_glass_drag_titles_stay_readable_over_white() {
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let t = frosted(60, true);
    for over in [paint as fn(Color, Color) -> Color, srgb_over] {
        let drag = over(t.carried(t.tab_drag), Color::WHITE);
        let active = over(t.carried(t.tab_active), Color::WHITE);
        let pane = over(t.address_field, active);
        for background in [drag, active, pane] {
            for ink in [t.text, t.text_muted] {
                let ratio = contrast(ink, background);
                assert!(ratio >= 4.5, "{ink:?} on {background:?}: {ratio}");
            }
        }
    }
}

fn swipe_themes(intensity: u8) -> [Theme; 2] {
    [ThemeMode::Dark, ThemeMode::Light].map(|mode| {
        for_mix(
            &Settings::default(),
            SpaceTheme {
                mode,
                intensity,
                glass: false,
                ..Default::default()
            },
            false,
        )
    })
}

#[test]
fn swipe_ink_stays_legible_between_opposite_space_modes() {
    let _guard = SystemPrefsGuard;
    for increased in [false, true] {
        follow_system_contrast(increased);
        let [dark, light] = swipe_themes(0);
        for step in 1..20 {
            let blended = mix::blend(dark.clone(), light.clone(), step as f32 / 20.0);
            for stop in blended.wash.unwrap().colors {
                for ink in [blended.text, blended.text_muted] {
                    let ratio = contrast(ink, stop);
                    assert!(
                        ratio >= 4.5,
                        "step={step} increased={increased} ratio={ratio}"
                    );
                }
            }
        }
    }
}

#[test]
fn floating_sidebar_glass_follows_the_space_colour_during_a_swipe() {
    let theme = |hue| {
        for_mix(
            &Settings::default(),
            SpaceTheme {
                count: 1,
                colors: [ThemePoint {
                    hue,
                    saturation: 100,
                }; 3],
                intensity: 100,
                ..Default::default()
            },
            true,
        )
    };
    let start = theme(20);
    let end = theme(240);
    let middle = mix::blend(start.clone(), end.clone(), 0.5);
    for endpoint in [start, end] {
        assert_ne!(middle.overlay_panel, endpoint.overlay_panel);
        assert_ne!(middle.overlay_glass, endpoint.overlay_glass);
    }
}

#[test]
fn swipe_controls_keep_readable_ink_when_the_gradient_crosses_mid_grey() {
    let _guard = SystemPrefsGuard;
    for increased in [false, true] {
        follow_system_contrast(increased);
        let [dark, light] = swipe_themes(68);
        for (start, end) in [(&dark, &light), (&light, &dark)] {
            for step in 1..100 {
                let t = mix::blend(start.clone(), end.clone(), step as f32 / 100.0);
                for ink in [t.text, t.text_muted] {
                    for surface in [
                        t.internal_page,
                        paint(t.tab_active, t.window),
                        paint(t.address_field, t.window),
                    ] {
                        let ratio = contrast(ink, surface);
                        assert!(
                            ratio >= 4.5,
                            "step {step}, {} on {}: {ratio}",
                            ink.hex(),
                            surface.hex()
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn floating_sidebar_surfaces_blend_across_the_ink_switch() {
    use elaris_ui::Animatable;
    let [dark, light] = swipe_themes(0);
    for (start, end) in [(&dark, &light), (&light, &dark)] {
        for progress in [0.45, 0.5, 0.55] {
            let t = mix::blend(start.clone(), end.clone(), progress);
            assert_eq!(
                t.overlay_panel,
                start.overlay_panel.lerp(end.overlay_panel, progress)
            );
            assert_eq!(
                t.overlay_glass,
                start.overlay_glass.lerp(end.overlay_glass, progress)
            );
        }
    }
}

#[test]
fn swipe_to_transparent_glass_keeps_panel_labels_readable() {
    use elaris_ui::Animatable;
    let _guard = SystemPrefsGuard;
    follow_compositor_blur(true);
    let [dark, _] = swipe_themes(0);
    let light = for_mix(
        &Settings::default(),
        SpaceTheme {
            mode: ThemeMode::Light,
            intensity: 0,
            glass: true,
            ..Default::default()
        },
        false,
    );
    for (start, end, progress) in [(&dark, &light, 0.75), (&light, &dark, 0.25)] {
        let t = mix::blend(start.clone(), end.clone(), progress);
        let release = start.overlay_glass.lerp(end.overlay_glass, progress);
        assert_eq!(
            t.overlay_glass, release,
            "the tint jumps when the spring is caught"
        );
        for ink in [t.text, t.text_muted] {
            let ratio = contrast(ink, t.overlay_panel);
            assert!(ratio >= 4.5, "progress {progress}: {ratio}");
        }
    }
}
