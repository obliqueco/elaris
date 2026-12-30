// SPDX-License-Identifier: GPL-3.0-only

use std::cell::OnceCell;
use std::f32::consts::{PI, TAU};

use elaris_session::spaces::{SpaceTheme, ThemeMode, ThemePoint};
use elaris_ui::{
    Anim, Color, El, Key, Phase, Pixels, Shadow, Shape, Transition, Tx, canvas, el, icon, row,
};

use super::{Change, Mixer, mixer};
use crate::ui::components::controls::icon_button_frame;
use crate::ui::icons;
use crate::ui::theme::{
    self, CUSTOMIZE_DIAL as DIAL, CUSTOMIZE_FIELD, CUSTOMIZE_SPRING as SPRING,
    CUSTOMIZE_WAVE as WAVE, Theme,
};

type Apply<S> = fn(&mut S, Change, &mut Tx);

fn shadow(blur: f32) -> Shadow {
    Shadow {
        blur,
        color: Color::BLACK.alpha(0.2),
        ..Shadow::default()
    }
}

fn swatch(mix: SpaceTheme, size: f32, theme: &Theme) -> El {
    let [first, mid, last] = mix.colors.map(theme::mix_color);
    let chip = el()
        .size(size, size)
        .radius(size / 2.0)
        .border(0.75, theme.overlay_border);
    match mix.count {
        1 => chip.fill(first),
        2 => chip.linear_gradient(2.45, [(0.0, first), (1.0, mid)]),
        _ => chip.linear_gradient(2.45, [(0.0, first), (0.5, mid), (1.0, last)]),
    }
}

pub(super) fn presets<S: 'static>(mixer: Mixer, theme: &Theme, apply: Apply<S>) -> El {
    let current = mixer.theme.unwrap_or_default();
    let mut strip = row()
        .absolute(12.0, 284.0 + theme::CUSTOMIZE_ENTRY_HEIGHT)
        .gap(3.0)
        .center_y();
    for (index, name) in mixer::PRESETS.into_iter().enumerate() {
        let preset = mixer::preset(index, current.mode);
        let count = usize::from(current.count);
        let selected =
            current.count == preset.count && current.colors[..count] == preset.colors[..count];
        let button = icon_button_frame(&format!("customize-preset-{index}"), name, 30.0, theme)
            .radius(15.0)
            .role("radio")
            .checked(selected)
            .hover_group()
            .child(swatch(preset, 23.0, theme).group_scale(1.0, 1.12))
            .on_press_tx(move |state, tx| apply(state, Change::Preset(index), tx));
        strip = strip.child(if selected {
            button.border(1.0, theme.text_muted)
        } else {
            button
        });
    }
    strip.child(
        icon_button_frame("customize-shuffle", "Surprise me", 30.0, theme)
            .child(
                icon(&icons::DICE, 18.0)
                    .color(theme.icon.alpha(0.85))
                    .rotate(if mixer.rolls.is_multiple_of(2) {
                        0.0
                    } else {
                        PI
                    })
                    .rotate_motion(SPRING),
            )
            .on_press_tx(move |state, tx| apply(state, Change::Shuffle, tx)),
    )
}

fn field_layer() -> El {
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
}

fn spectrum(theme: &Theme, dragging: bool) -> El {
    let stops: [_; 13] = std::array::from_fn(|i| {
        let point = ThemePoint {
            hue: (i as u16 * 30) % 360,
            saturation: 100,
            rgb: None,
        };
        (i as f32 / 12.0, theme::mix_color(point))
    });
    let base = theme.overlay_panel;
    field_layer()
        .conic_gradient([0.5, 0.5], 26_f32.to_radians(), stops)
        .opacity(if dragging { 0.56 } else { 0.075 })
        .child(field_layer().radial_gradient(
            [0.5, 0.5],
            theme::CUSTOMIZE_RADII,
            [(0.0, base), (1.0, base.alpha(0.0))],
        ))
}

fn dots(theme: &Theme) -> El {
    thread_local! {
        static GRID: OnceCell<Pixels> = const { OnceCell::new() };
    }
    let pixels = GRID.with(|grid| {
        grid.get_or_init(|| {
            let mut pixels = vec![0; 12 * 12 * 4];
            for y in 5..7 {
                for x in 5..7 {
                    let i = (12 * y + x) * 4;
                    pixels[i..i + 4].fill(255);
                }
            }
            Pixels::from_rgba(12, 12, pixels)
        })
        .clone()
    });
    field_layer()
        .pixels_tile(&pixels, [6.0, 6.0])
        .pixels_tint(theme.text.alpha(0.16))
}

fn handle_size(index: usize, count: u8) -> f32 {
    match (index, count) {
        (0, _) => 39.0,
        (1, 3) => 24.0,
        _ => 31.0,
    }
}

fn handle<S: 'static>(index: usize, mixer: Mixer, theme: &Theme, apply: Apply<S>) -> El {
    let mix = mixer.theme.unwrap_or_default();
    let point = mix.colors[index];
    let [x, y] = mixer::position(point);
    let size = handle_size(index, mix.count);
    let motion = if mixer.dragging.is_some() {
        Anim::INSTANT
    } else {
        SPRING.into()
    };
    let handle = el()
        .key(format!("customize-color-{index}"))
        .absolute(0.0, 0.0)
        .offset(x - size / 2.0, y - size / 2.0)
        .offset_motion(motion)
        .size(size, size)
        .radius(size / 2.0)
        .scale(if mixer.dragging == Some(index) {
            1.13
        } else {
            1.0
        })
        .scale_motion(SPRING)
        .transition(Transition::scale(0.6).springs(elaris_ui::SpringPair::new(SPRING, SPRING)))
        .fill(theme::mix_color(point))
        .border(if index == 0 { 3.5 } else { 3.0 }, Color::WHITE)
        .box_shadow(shadow(5.0))
        .role("slider")
        .label(format!("Colour {}", index + 1))
        .range_value(f64::from(point.hue), 0.0, 359.0)
        .a11y_value(format!(
            "{}, {} degrees, {}% saturation",
            super::entry::code(point),
            point.hue,
            point.saturation
        ))
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 3.0, theme.focus)
        .on_focus_change(move |s, focused, tx| {
            if focused {
                apply(s, Change::Select(index), tx);
            }
        })
        .on_key(move |s, event, tx| {
            let mut next = point;
            let step = if event.mods.shift { 10 } else { 1 };
            match event.key {
                Key::Left => next.hue = (next.hue + 360 - step) % 360,
                Key::Right => next.hue = (next.hue + step) % 360,
                Key::Up => next.saturation = (next.saturation + step as u8).min(100),
                Key::Down => next.saturation = next.saturation.saturating_sub(step as u8),
                _ => return false,
            }
            apply(s, Change::Point(index, next, false), tx);
            true
        });
    if index == mixer.selected {
        handle.outline(1.5, 1.5, theme.text).paint_order(1)
    } else {
        handle
    }
}

pub(super) fn field<S: 'static>(mixer: Mixer, theme: &Theme, apply: Apply<S>) -> El {
    let mix = mixer.theme.unwrap_or_default();
    let [width, height] = CUSTOMIZE_FIELD;
    let count = usize::from(mix.count);
    let mut field = el()
        .key("customize-field")
        .size(width, height)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(
            theme
                .overlay_panel
                .mix(theme.text, if theme.dark { 0.018 } else { 0.075 }),
        )
        .child(spectrum(theme, mixer.dragging.is_some()));
    let drag_surface = el()
        .absolute(0.0, 0.0)
        .size(width, height)
        .cursor(if mixer.dragging.is_some() {
            elaris_ui::Cursor::Grabbing
        } else {
            elaris_ui::Cursor::Grab
        })
        .help("Drag to mix colours. Right-click to restore the default background.")
        .on_secondary_press(move |s, _, tx| apply(s, Change::Reset, tx))
        .on_drag(move |state, drag, tx| {
            if drag.escaped() {
                apply(state, Change::Cancel, tx);
                return;
            }
            let distance = |i| {
                let [x, y] = mixer::position(mix.colors[i]);
                (x - drag.x).hypot(y - drag.y)
            };
            let hit = |i| distance(i) <= handle_size(i, mix.count) / 2.0;
            if drag.phase == Phase::Down {
                drag.data = (0..count)
                    .filter(|&i| hit(i))
                    .max_by_key(|&i| i == mixer.selected)
                    .or_else(|| (0..count).min_by_key(|&i| (distance(i) * 100.0) as u32))
                    .unwrap_or_default() as f32;
            }
            let index = drag.data as usize;
            let selecting = drag.dx == 0.0 && drag.dy == 0.0 && hit(index);
            let next = if drag.cancelled() || selecting {
                mix.colors[index]
            } else {
                mixer::point(drag.x, drag.y)
            };
            apply(
                state,
                Change::Point(index, next, drag.phase != Phase::Up),
                tx,
            );
            tx.instant();
        });
    for (i, &point) in mix.colors[..count].iter().enumerate() {
        let [x, y] = mixer::position(point);
        let color = theme::mix_color(point);
        field = field.child(
            field_layer()
                .key(format!("customize-bloom-{i}"))
                .radial_gradient(
                    [x / width, y / height],
                    106.0,
                    [(0.0, color.alpha(0.63)), (1.0, color.alpha(0.0))],
                ),
        );
    }
    field = field.child(dots(theme)).child(
        el().absolute(0.0, 0.0)
            .size(width, height)
            .children((0..count).map(|i| handle(i, mixer, theme, apply))),
    );
    let mut modes = row().absolute(88.0, 7.0).gap(5.0);
    for (mode, label, glyph) in [
        (ThemeMode::Light, "Light", Some(&icons::SUN)),
        (ThemeMode::Auto, "System", None),
        (ThemeMode::Dark, "Dark", Some(&icons::MOON)),
    ] {
        let selected = mode == mix.mode;
        let color = if selected {
            theme.text
        } else {
            theme.text.alpha(0.66)
        };
        let button = icon_button_frame(&format!("customize-{label}"), label, 30.0, theme)
            .role("radio")
            .checked(selected)
            .radius(10.0)
            .child(if let Some(glyph) = glyph {
                icon(glyph, 16.0).color(color)
            } else {
                el().size(14.0, 14.0)
                    .radius(7.0)
                    .clip_rounded(7.0)
                    .border(1.3, color)
                    .child(el().absolute(7.0, 0.0).size(7.0, 14.0).fill(color))
            })
            .on_press_tx(move |s, tx| apply(s, Change::Mode(mode), tx));
        modes = modes.child(if selected {
            button.fill(theme.overlay_panel).box_shadow(shadow(2.0))
        } else {
            button
        });
    }
    let mut count_row = row().absolute(106.0, 226.0).gap(4.0);
    for (key, label, glyph, change, disabled) in [
        (
            "customize-minus",
            "Remove a colour",
            &icons::MINIMIZE,
            Change::Remove,
            count == 1,
        ),
        (
            "customize-plus",
            "Add a colour",
            &icons::PLUS,
            Change::Add,
            count == 3,
        ),
    ] {
        count_row = count_row.child(
            icon_button_frame(key, label, 30.0, theme)
                .child(icon(glyph, 17.0).color(theme.icon))
                .on_press_tx(move |s, tx| apply(s, change, tx))
                .disabled(disabled)
                .opacity(if disabled {
                    theme.disabled_opacity
                } else {
                    1.0
                }),
        );
    }
    field.child(drag_surface).child(modes).child(count_row)
}

fn percent<S: 'static>(
    control: El,
    value: u8,
    theme: &Theme,
    edit: impl Fn(&mut S, u8, &mut Tx) + Copy + 'static,
) -> El {
    control
        .role("slider")
        .range_value(f64::from(value), 0.0, 100.0)
        .range_step(1.0)
        .a11y_value(format!("{value}%"))
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .on_step(move |s, steps, tx| {
            let delta = if tx.mods().shift { steps * 10 } else { steps };
            edit(s, (i32::from(value) + delta).clamp(0, 100) as u8, tx)
        })
        .on_step_limit(move |s, end, tx| edit(s, if end { 100 } else { 0 }, tx))
        .on_set_value(move |s, v, tx| edit(s, v.round() as u8, tx))
}

pub(super) fn wave<S: 'static>(mix: SpaceTheme, theme: &Theme, apply: Apply<S>) -> El {
    let value = mix.intensity;
    let at = 7.5 + (WAVE - 15.0) * f32::from(value) / 100.0;
    let points: Vec<_> = (0..=188)
        .map(|i| {
            let t = i as f32 / 188.0;
            [
                4.0 + 188.0 * t,
                20.0 - (t * TAU * 5.0).sin() * (1.2 + 9.0 * t),
            ]
        })
        .collect();
    let filled = points[..at.round() as usize - 3].to_vec();
    let shape = Shape::new()
        .stroke(
            points,
            3.5,
            theme
                .overlay_panel
                .mix(theme.text, if theme.dark { 0.035 } else { 0.15 }),
        )
        .stroke(
            filled,
            3.5,
            theme
                .text_muted
                .mix(theme.overlay_panel, if theme.dark { 0.05 } else { 0.15 }),
        );
    let label = "Tint and blur";
    let control = canvas(shape)
        .key("customize-intensity")
        .cursor(elaris_ui::Cursor::ResizeEw)
        .label(label)
        .help(label)
        .absolute(17.0, 326.0 + theme::CUSTOMIZE_ENTRY_HEIGHT)
        .size(WAVE, 40.0)
        .child(
            el().key("customize-intensity-thumb")
                .absolute(at - 7.5, 4.0)
                .size(15.0, 32.0)
                .radius(7.5)
                .fill(Color::WHITE)
                .box_shadow(shadow(4.0)),
        )
        .on_drag(move |s, d, tx| {
            if d.escaped() {
                apply(s, Change::Cancel, tx);
                return;
            }
            let fraction = ((d.x - 7.5) / (WAVE - 15.0)).clamp(0.0, 1.0);
            apply(s, Change::Intensity((fraction * 100.0).round() as u8), tx);
            tx.instant();
        });
    percent(control, value, theme, move |s, v, tx| {
        apply(s, Change::Intensity(v), tx)
    })
}

fn dial_point(t: f32) -> [f32; 2] {
    let (sin, cos) = ((t - 0.5) * 1.5 * PI).sin_cos();
    [DIAL / 2.0 + 19.0 * sin, DIAL / 2.0 - 19.0 * cos]
}

pub(super) fn noise<S: 'static>(value: u8, theme: &Theme, apply: Apply<S>) -> El {
    let fraction = f32::from(value) / 100.0;
    let mut shape = Shape::new();
    for i in 0..=18 {
        let [x, y] = dial_point(i as f32 / 18.0);
        shape = shape.rounded_rect(
            [x - 1.4, y - 1.4, 2.8, 2.8],
            1.4,
            theme.text.alpha(0.13 + i as f32 * 0.024),
        );
    }
    let [x, y] = dial_point(fraction);
    let control = canvas(shape)
        .key("customize-noise")
        .cursor(elaris_ui::Cursor::Grab)
        .label("Noise")
        .help("Noise")
        .absolute(231.0, 324.0 + theme::CUSTOMIZE_ENTRY_HEIGHT)
        .size(DIAL, DIAL)
        .radius(DIAL / 2.0)
        .child(
            el().absolute(7.0, 7.0)
                .size(30.0, 30.0)
                .radius(15.0)
                .clip_rounded(15.0)
                .fill(theme.text.alpha(0.09))
                .child(
                    crate::ui::components::grain::layer(true, 100, 2.0)
                        .key("customize-noise-grain")
                        .opacity(0.015 + fraction * 0.17),
                ),
        )
        .child(
            el().key("customize-noise-thumb")
                .absolute(x - 4.5, y - 4.5)
                .size(9.0, 9.0)
                .radius(4.5)
                .fill(Color::WHITE)
                .box_shadow(shadow(3.0)),
        )
        .on_drag(move |s, d, tx| {
            if d.escaped() {
                apply(s, Change::Cancel, tx);
                return;
            }
            let dx = d.x - DIAL / 2.0;
            let dy = DIAL / 2.0 - d.y;
            if !d.cancelled() && dx.hypot(dy) >= 3.0 {
                let fraction = (0.5 + dx.atan2(dy) / (1.5 * PI)).clamp(0.0, 1.0);
                apply(
                    s,
                    Change::PreviewNoise((fraction * 100.0).round() as u8),
                    tx,
                );
            }
            if d.phase == Phase::Up {
                apply(s, Change::FinishNoise, tx);
            }
            tx.instant();
        });
    percent(control, value, theme, move |s, v, tx| {
        apply(s, Change::Noise(v), tx)
    })
}
