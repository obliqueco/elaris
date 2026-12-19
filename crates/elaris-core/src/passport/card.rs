// SPDX-License-Identifier: GPL-3.0-only

//! The public face of a Passport: what the card shows and what an exported image contains, and the
//! collection the expanded view lists.
//!
//! The interface draws only a [`Card`], so the identifier can't reach the screen or a shared image.

use super::stamps::{self, Availability, StampDefinition};
use super::{Appearance, Passport};

/// The most stamps the compact card shows; the expanded view lists them all.
pub const CARD_STAMPS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    /// Small capitals under the name, earned from its stamps and never chosen.
    pub designation: &'static str,
    /// The release the Passport was created in, such as `ALPHA`.
    pub edition: String,
    pub joined: Date,
    pub appearance: Appearance,
    /// In catalogue order.
    pub stamps: Vec<CardStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardStamp {
    pub definition: &'static StampDefinition,
    /// When it was recorded or issued.
    pub earned: Date,
    pub placement: Placement,
}

/// Where a stamp sits, as if pressed by hand: a tilt and a nudge from its slot. Derived from the
/// stamp's id alone, so it's the same on every redraw, in exports and after restarts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Clockwise radians.
    pub rotate: f32,
    /// Points at the card's base width, scaled with it.
    pub dx: f32,
    pub dy: f32,
}

/// Every stamp leans at least this far, and at most [`MAX_TILT`], either way: a hand-pressed stamp is
/// never straight.
pub const MIN_TILT: f32 = 0.12;
pub const MAX_TILT: f32 = 0.38;
pub const MAX_NUDGE_X: f32 = 3.0;
/// Stamps sit at uneven heights, as successive impressions do.
pub const MAX_NUDGE_Y: f32 = 7.0;

impl Placement {
    pub fn of(id: &str) -> Self {
        // FNV-1a: stable across runs and platforms, unlike the standard library's hashers.
        let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        // Three independent values in -1..=1 from the hash's bits.
        let unit = |shift: u32| ((hash >> shift) & 0xffff) as f32 / 32_767.5 - 1.0;
        Self {
            rotate: {
                let lean = unit(0);
                lean.signum() * (MIN_TILT + lean.abs() * (MAX_TILT - MIN_TILT))
            },
            dx: unit(16) * MAX_NUDGE_X,
            dy: unit(32) * MAX_NUDGE_Y,
        }
    }
}

impl Card {
    /// The stamps the compact card has room for.
    pub fn featured(&self) -> &[CardStamp] {
        &self.stamps[..self.stamps.len().min(CARD_STAMPS)]
    }

    /// How many stamps the compact card leaves out.
    pub fn more(&self) -> usize {
        self.stamps.len().saturating_sub(CARD_STAMPS)
    }
}

/// A catalogue stamp's place in someone's collection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Collected {
    Yes(CardStamp),
    No,
    /// Its moment hasn't come.
    NotYetAvailable,
}

impl Passport {
    /// The card: The Orbit and the other stamps this browser awarded. Exclusive stamps can't be
    /// held, so a record of one in the file is never drawn.
    pub fn card(&self) -> Card {
        let awarded = self
            .stamps
            .iter()
            .filter_map(|stamp| {
                let definition = stamps::find(&stamp.id).filter(|stamp| !stamp.exclusive())?;
                Some((definition, stamp.awarded))
            })
            .chain(self.anniversaries.iter().filter_map(|held| {
                let definition = stamps::find(&held.id)?;
                matches!(definition.category, stamps::Category::Anniversary(_))
                    .then_some((definition, held.awarded))
            }));
        let mut held: Vec<CardStamp> = awarded
            .map(|(definition, at)| CardStamp {
                definition,
                earned: Date::from_unix(at),
                placement: Placement::of(definition.id),
            })
            .collect();
        held.sort_by_key(|stamp| stamps::rank(stamp.definition.id));
        let has = |id: &str| held.iter().any(|stamp| stamp.definition.id == id);
        let designation = if has("founding_100") {
            "Founding member"
        } else if has("early_supporter") {
            "Early supporter"
        } else if has("contributor") {
            "Contributor"
        } else if has("first_light") {
            "Alpha member"
        } else {
            "Member"
        };
        Card {
            name: self.display_name().to_owned(),
            designation,
            edition: edition(&self.created.app_version),
            joined: Date::from_unix(self.created.at),
            appearance: self.appearance,
            stamps: held,
        }
    }

    /// Every catalogue stamp and whether this Passport holds it.
    pub fn collection(&self) -> Vec<(&'static StampDefinition, Collected)> {
        let card = self.card();
        stamps::CATALOGUE
            .iter()
            .map(|definition| {
                let held = card
                    .stamps
                    .iter()
                    .find(|stamp| stamp.definition.id == definition.id);
                let state = match held {
                    Some(stamp) => Collected::Yes(*stamp),
                    None if definition.availability == Availability::NotYet => {
                        Collected::NotYetAvailable
                    }
                    None => Collected::No,
                };
                (definition, state)
            })
            .collect()
    }
}

/// The release a version belongs to, for the card's edition label.
fn edition(version: &str) -> String {
    let prerelease = version
        .split_once('-')
        .and_then(|(_, tag)| tag.split(['.', '+']).next())
        .filter(|tag| !tag.is_empty());
    match prerelease {
        Some(tag) => tag.to_uppercase(),
        None => format!("EDITION {}", version.split('.').next().unwrap_or("1")),
    }
}

/// A calendar date in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// The UTC date of a time in seconds since the Unix epoch.
    pub fn from_unix(seconds: u64) -> Self {
        // Howard Hinnant's days-to-civil algorithm.
        let days = (seconds / 86_400) as i64 + 719_468;
        let era = days.div_euclid(146_097);
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        } as u32;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self { year, month, day }
    }

    /// Such as `29 November 2026`.
    pub fn long(self) -> String {
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        format!(
            "{} {} {}",
            self.day,
            MONTHS[(self.month.clamp(1, 12) - 1) as usize],
            self.year
        )
    }
}
