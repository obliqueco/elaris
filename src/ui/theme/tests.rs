// SPDX-License-Identifier: GPL-3.0-only

use super::*;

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

#[cfg(target_os = "linux")]
#[test]
fn wayland_tabs_stay_readable_even_when_the_compositor_skips_blur() {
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

    follow_compositor_blur(true);
    for dark in [true, false] {
        let mut last_alpha = 0.0;
        for tint_opacity in 0..=100 {
            let settings = Settings {
                glass_enabled: true,
                tint_opacity,
                ..Settings::default()
            };
            let t = for_settings(&settings, dark);
            let desktop = if dark { Color::WHITE } else { Color::BLACK };
            for window in [paint(t.window, desktop), srgb_over(t.window, desktop)] {
                check_rows(&t, window, paint);
                check_rows(&t, window, srgb_over);
            }
            assert!(t.window.a > last_alpha);
            last_alpha = t.window.a;
        }
    }
    follow_compositor_blur(false);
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
fn window_glass_does_not_change_control_tints() {
    let mut settings = Settings {
        glass_enabled: true,
        tint_opacity: 20,
        ..Settings::default()
    };
    let on = for_settings(&settings, true);
    settings.glass_enabled = false;
    let off = for_settings(&settings, true);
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
