// SPDX-License-Identifier: GPL-3.0-only

//! How a Passport card looks: its palette, artwork and the choice of both.

use serde::{Deserialize, Serialize};

/// The artwork's colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    #[default]
    Lagoon,
    Dusk,
    Ember,
    Glacier,
    Meadow,
    Nocturne,
}

impl Palette {
    pub const ALL: [Self; 6] = [
        Self::Lagoon,
        Self::Dusk,
        Self::Ember,
        Self::Glacier,
        Self::Meadow,
        Self::Nocturne,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lagoon => "Lagoon",
            Self::Dusk => "Dusk",
            Self::Ember => "Ember",
            Self::Glacier => "Glacier",
            Self::Meadow => "Meadow",
            Self::Nocturne => "Nocturne",
        }
    }
}

/// The artwork's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Artwork {
    #[default]
    Arch,
    Orbit,
    Horizon,
}

impl Artwork {
    pub const ALL: [Self; 3] = [Self::Arch, Self::Orbit, Self::Horizon];

    pub fn label(self) -> &'static str {
        match self {
            Self::Arch => "Arch",
            Self::Orbit => "Orbit",
            Self::Horizon => "Horizon",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    pub palette: Palette,
    #[serde(default)]
    pub artwork: Artwork,
}
