// SPDX-License-Identifier: GPL-3.0-only

//! The icon and colour a user can give a tab folder. Both are names, never pixels or RGB: the
//! interface draws each icon and picks each colour's light and dark value itself.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FolderIcon {
    Work,
    Code,
    Book,
    Globe,
    Star,
    Heart,
    Music,
    Shopping,
    Game,
    School,
    Home,
}

impl FolderIcon {
    /// Every icon, in the order a picker shows them.
    pub const ALL: [Self; 11] = [
        Self::Work,
        Self::Code,
        Self::Book,
        Self::Globe,
        Self::Star,
        Self::Heart,
        Self::Music,
        Self::Shopping,
        Self::Game,
        Self::School,
        Self::Home,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Work => "Work",
            Self::Code => "Code",
            Self::Book => "Book",
            Self::Globe => "Globe",
            Self::Star => "Star",
            Self::Heart => "Heart",
            Self::Music => "Music",
            Self::Shopping => "Shopping",
            Self::Game => "Game",
            Self::School => "School",
            Self::Home => "Home",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FolderColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
}

impl FolderColor {
    /// Every colour, in the order a picker shows them.
    pub const ALL: [Self; 8] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Teal => "Teal",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
        }
    }
}
