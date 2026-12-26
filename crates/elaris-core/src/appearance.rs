// SPDX-License-Identifier: GPL-3.0-only

//! Colour and material choices that shape the browser window.

/// The material behind the window when glass is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassStyle {
    /// The popover vibrancy material.
    Frosted,
    /// The Liquid Glass material on macOS 26 and later.
    #[default]
    Liquid,
}

impl GlassStyle {
    /// Every style, in the order the settings page shows them.
    pub const ALL: [Self; 2] = [Self::Frosted, Self::Liquid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Frosted => "Frosted",
            Self::Liquid => "Liquid",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Frosted => "frosted",
            Self::Liquid => "liquid",
        }
    }

    pub fn from_config_key(value: &str) -> Option<Self> {
        match value {
            "frosted" => Some(Self::Frosted),
            "liquid" => Some(Self::Liquid),
            _ => None,
        }
    }
}
/// The interface accent used for focus, selection and emphasized controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentColor {
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Gray,
}

impl AccentColor {
    /// Every available accent, in the order the settings page shows them.
    pub const ALL: [Self; 6] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Green,
        Self::Gray,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Orange => "Orange",
            Self::Green => "Green",
            Self::Gray => "Gray",
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Green => "green",
            Self::Gray => "gray",
        }
    }

    pub fn from_config_key(value: &str) -> Option<Self> {
        match value {
            "blue" => Some(Self::Blue),
            "purple" => Some(Self::Purple),
            "pink" => Some(Self::Pink),
            "orange" => Some(Self::Orange),
            "green" => Some(Self::Green),
            "gray" => Some(Self::Gray),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Named(AccentColor),
    Desktop([u8; 3]),
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_styles_round_trip_through_config_keys() {
        for style in GlassStyle::ALL {
            assert_eq!(GlassStyle::from_config_key(style.config_key()), Some(style));
        }
        assert_eq!(GlassStyle::default(), GlassStyle::Liquid);
        assert_eq!(GlassStyle::from_config_key("clear"), None);
    }
    #[test]
    fn accent_colors_have_unique_config_keys_and_labels() {
        let accents = AccentColor::ALL;
        for (index, accent) in accents.into_iter().enumerate() {
            assert_eq!(
                AccentColor::from_config_key(accent.config_key()),
                Some(accent)
            );
            assert!(!accent.label().is_empty());
            assert!(!accents[index + 1..].contains(&accent));
        }
        assert_eq!(AccentColor::default(), AccentColor::Blue);
        assert_eq!(AccentColor::from_config_key("invalid"), None);
    }
}
