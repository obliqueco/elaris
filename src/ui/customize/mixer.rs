// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::settings::Settings;
use elaris_session::spaces::{SpaceTheme, ThemeMode, ThemePoint};
use std::hash::{BuildHasher, RandomState};

use crate::ui::theme::{CUSTOMIZE_FIELD, CUSTOMIZE_RADII};

pub(super) const PRESETS: [&str; 7] = [
    "Cloud", "Peach", "Sherbet", "Spring", "Pool", "Sorbet", "Aurora",
];

pub(super) fn preset(index: usize, mode: ThemeMode) -> SpaceTheme {
    let (start, end, intensity) = match index {
        0 => ((217, 22), (269, 38), 30),
        1 => ((343, 69), (24, 74), 64),
        2 => ((12, 75), (55, 59), 58),
        3 => ((145, 64), (187, 73), 64),
        4 => ((187, 68), (234, 77), 68),
        6 => ((276, 75), (213, 78), 73),
        _ => {
            return SpaceTheme {
                mode,
                ..SpaceTheme::default()
            };
        }
    };
    SpaceTheme {
        colors: [start, end, end].map(|(hue, saturation)| ThemePoint {
            hue,
            saturation,
            rgb: None,
        }),
        count: if index == 0 { 1 } else { 2 },
        intensity,
        mode,
        ..SpaceTheme::default()
    }
}

fn hue_delta(from: u16, to: u16) -> i32 {
    (i32::from(to) - i32::from(from) + 180).rem_euclid(360) - 180
}

fn rotate(hue: u16, degrees: i32) -> u16 {
    (i32::from(hue) + degrees).rem_euclid(360) as u16
}

fn between(first: ThemePoint, last: ThemePoint) -> ThemePoint {
    let arc = hue_delta(first.hue, last.hue);
    ThemePoint {
        hue: rotate(first.hue, arc / 2),
        saturation: if arc.abs() > 120 {
            18
        } else if first.saturation.min(last.saturation) < 45 {
            76
        } else {
            32
        },
        rgb: None,
    }
}

const HUE_PAIRS: [(u16, u16); 10] = [
    (344, 32),
    (20, 313),
    (148, 207),
    (175, 239),
    (199, 266),
    (221, 151),
    (236, 315),
    (264, 189),
    (282, 358),
    (311, 19),
];

fn shuffled_colors(previous: u16, seed: u64) -> [ThemePoint; 3] {
    let mut index = seed as usize % HUE_PAIRS.len();
    if hue_delta(previous, HUE_PAIRS[index].0).abs() <= 20 {
        index = (index + HUE_PAIRS.len() / 2) % HUE_PAIRS.len();
    }
    let (from, to) = HUE_PAIRS[index];
    let shift = ((seed >> 8) % 13) as i32 - 6;
    let first = ThemePoint {
        hue: rotate(from, shift),
        saturation: 67 + ((seed >> 16) % 11) as u8,
        rgb: None,
    };
    let last = ThemePoint {
        hue: rotate(to, shift),
        saturation: 65 + ((seed >> 24) % 13) as u8,
        rgb: None,
    };
    [first, between(first, last), last]
}

const ROTATION: f32 = 26.0;

pub(super) fn position(point: ThemePoint) -> [f32; 2] {
    let (sin, cos) = (f32::from(point.hue) + ROTATION).to_radians().sin_cos();
    let radius = f32::from(point.saturation) / 100.0;
    [
        CUSTOMIZE_FIELD[0] / 2.0 + CUSTOMIZE_RADII[0] * radius * sin,
        CUSTOMIZE_FIELD[1] / 2.0 - CUSTOMIZE_RADII[1] * radius * cos,
    ]
}

pub(super) fn point(x: f32, y: f32) -> ThemePoint {
    let dx = (x - CUSTOMIZE_FIELD[0] / 2.0) / CUSTOMIZE_RADII[0];
    let dy = (y - CUSTOMIZE_FIELD[1] / 2.0) / CUSTOMIZE_RADII[1];
    ThemePoint {
        hue: (dx.atan2(-dy).to_degrees() - ROTATION)
            .round()
            .rem_euclid(360.0) as u16,
        saturation: (dx.hypot(dy).min(1.0) * 100.0).round() as u8,
        rgb: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    Preset(usize),
    Mode(ThemeMode),
    Add,
    Remove,
    Shuffle,
    Select(usize),
    Exact([u8; 3]),
    RestoreEntry(Option<SpaceTheme>),
    Point(usize, ThemePoint, bool),
    Intensity(u8),
    Noise(u8),
    PreviewNoise(u8),
    FinishNoise,
    Reset,
    Cancel,
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mixer {
    pub(crate) theme: Option<SpaceTheme>,
    pub(crate) grain_preview: Option<(bool, u8)>,
    pub(super) selected: usize,
    pub(super) dragging: Option<usize>,
    pub(super) rolls: u32,
}

impl Mixer {
    pub(crate) fn new(theme: Option<SpaceTheme>) -> Self {
        Self {
            theme,
            ..Self::default()
        }
    }

    /// Returns the profile grain to save. Pointer motion previews it only in this window.
    pub(crate) fn apply(&mut self, change: Change, settings: &Settings) -> Option<(bool, u8)> {
        let preview = self.grain_preview.take();
        let (enabled, grain) = preview.unwrap_or((settings.grain_enabled, settings.grain));
        if let Change::Noise(value) | Change::PreviewNoise(value) = change
            && self.theme.is_none_or(|mix| mix.noise_only)
        {
            self.theme = None;
            let next = if value == 0 {
                (false, grain)
            } else {
                (true, value.min(100))
            };
            if matches!(change, Change::PreviewNoise(_)) {
                self.grain_preview = Some(next);
                return None;
            }
            return Some(next);
        }
        let mut mix = self.theme.unwrap_or_default();
        if self.theme.is_none() && enabled {
            mix.noise = grain;
        }
        mix.noise_only = false;
        self.dragging = None;
        match change {
            Change::Preset(i) => {
                self.selected = 0;
                mix = SpaceTheme {
                    noise: mix.noise,
                    ..preset(i, mix.mode)
                }
            }
            Change::Mode(mode) => mix.mode = mode,
            Change::Select(index) => {
                self.selected = index;
                return preview;
            }
            Change::Exact(rgb) => {
                let hsv = elaris_ui_kit::Hsv::from_srgb8(rgb);
                mix.colors[self.selected] = ThemePoint {
                    hue: hsv.h.round() as u16 % 360,
                    saturation: (hsv.s * 100.0).round() as u8,
                    rgb: Some(rgb),
                };
            }
            Change::RestoreEntry(original) => {
                self.theme = original;
                return preview;
            }
            Change::Point(index, point, down) => {
                self.selected = index;
                self.dragging = down.then_some(index);
                let previous = mix.colors[index];
                if point.hue == previous.hue && point.saturation == previous.saturation {
                    return preview;
                }
                mix.colors[index] = ThemePoint { rgb: None, ..point };
            }
            Change::Intensity(value) => mix.intensity = value.min(100),
            Change::Noise(value) | Change::PreviewNoise(value) => mix.noise = value.min(100),
            Change::Add => {
                let first = mix.colors[0];
                match mix.count {
                    1 => {
                        mix.colors[1] = ThemePoint {
                            hue: rotate(first.hue, if first.hue < 90 { -64 } else { 64 }),
                            saturation: 68,
                            rgb: None,
                        }
                    }
                    2 => {
                        mix.colors[2] = mix.colors[1];
                        mix.colors[1] = between(first, mix.colors[2]);
                        if self.selected == 1 {
                            self.selected = 2;
                        }
                    }
                    _ => return preview,
                }
                mix.count += 1;
            }
            Change::Remove => {
                if mix.count == 3 {
                    mix.colors[1] = mix.colors[2];
                }
                mix.count = mix.count.saturating_sub(1).max(1);
                self.selected = self.selected.min(usize::from(mix.count) - 1);
            }
            Change::Shuffle => {
                self.selected = 0;
                let seed = RandomState::new().hash_one(self.rolls);
                mix.colors = shuffled_colors(mix.colors[0].hue, seed);
                mix.count = 3;
                mix.intensity = 59 + ((seed >> 32) % 12) as u8;
                self.rolls = self.rolls.wrapping_add(1);
            }
            Change::Reset => {
                self.selected = 0;
                self.theme = None;
                return preview;
            }
            Change::FinishNoise | Change::Close => return preview,
            Change::Cancel => return None,
        }
        self.theme = Some(mix);
        preview
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_colours_keep_their_value_when_the_wheel_position_is_ambiguous() {
        let settings = Settings::default();
        let mut mixer = Mixer::new(Some(preset(2, ThemeMode::Auto)));
        mixer.apply(Change::Select(1), &settings);
        for grey in [0, 1, 128, 255] {
            mixer.apply(Change::Exact([grey; 3]), &settings);
            let point = mixer.theme.unwrap().colors[1];
            assert_eq!(point.rgb, Some([grey; 3]));
            assert_eq!(position(point), CUSTOMIZE_FIELD.map(|d| d / 2.0));
        }
        mixer.apply(Change::Exact([255, 0, 1]), &settings);
        let red = mixer.theme.unwrap().colors[1];
        assert_eq!((red.hue, red.saturation), (0, 100));
        for (change, index) in [(Change::Add, 2), (Change::Remove, 1)] {
            mixer.apply(change, &settings);
            assert_eq!(mixer.selected, index);
            assert_eq!(mixer.theme.unwrap().colors[index], red);
        }
        for change in [Change::Shuffle, Change::Preset(0), Change::Reset] {
            mixer.apply(Change::Exact([1, 2, 3]), &settings);
            mixer.apply(change, &settings);
            assert_eq!(mixer.selected, 0);
            assert!(
                mixer
                    .theme
                    .unwrap_or_default()
                    .colors
                    .iter()
                    .all(|p| p.rgb.is_none())
            );
        }
    }

    #[test]
    fn shuffle_varies_the_palette_but_keeps_each_roll_on_a_short_arc() {
        for (i, &(hue, _)) in HUE_PAIRS.iter().enumerate() {
            for previous in [hue, 0, 90, 359] {
                for seed in [i as u64, u64::MAX - i as u64] {
                    let [first, mid, last] = shuffled_colors(previous, seed);
                    assert!(hue_delta(previous, first.hue).abs() >= 14);
                    let arc = hue_delta(first.hue, last.hue);
                    assert!((40..=80).contains(&arc.abs()));
                    assert_eq!(hue_delta(first.hue, mid.hue), arc / 2);
                    assert!(mid.saturation < first.saturation.min(last.saturation));
                }
            }
        }
    }

    #[test]
    fn adding_a_third_colour_crosses_red_instead_of_jumping_to_green() {
        let mut mixer = Mixer::new(Some(preset(1, ThemeMode::Dark)));
        let pair = mixer.theme.unwrap();
        mixer.apply(Change::Add, &Settings::default());
        let [first, mid, last] = mixer.theme.unwrap().colors;
        assert_eq!([first, last], pair.colors[..2]);
        assert!(mid.hue < 10 || mid.hue > 350);
        mixer.apply(Change::Remove, &Settings::default());
        assert_eq!(mixer.theme, Some(pair));
    }
}
