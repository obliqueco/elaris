// SPDX-License-Identifier: GPL-3.0-only

//! The stamp catalogue: every stamp a Passport can hold, its artwork, and how it is earned.
//!
//! A stamp's `id` is stored in Passport files, so it never changes once
//! released. Stamps a newer Elaris defines stay in a Passport an older one reads, but only
//! catalogued stamps are drawn.
//!
//! Only The Orbit is issued by the browser. Every other stamp is exclusive: the browser has no way
//! to add it to a Passport.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// The start of someone's Elaris journey.
    Journey,
    /// Standing with the project before release.
    Membership,
    /// A moment in Elaris's history the user was there for.
    Milestone,
    /// The yearly anniversary of Elaris's public release (not of an installation), numbered from 1.
    /// Each year adds a catalogue entry.
    Anniversary(u32),
    Community,
}

/// How a stamp reaches a Passport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issuance {
    /// The browser adds it when it creates the Passport.
    OnCreation,
    /// Not obtainable in the browser: nothing local can award it, so it is listed but never held.
    Exclusive,
}

/// Whether a stamp can be earned yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Open,
    /// Its moment hasn't come, such as a launch or anniversary still ahead.
    NotYet,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StampDefinition {
    pub id: &'static str,
    pub name: &'static str,
    /// What the stamp marks.
    pub description: &'static str,
    /// Who can earn it, shown while it is uncollected.
    pub eligibility: &'static str,
    /// A square PNG with transparency, drawn in its own ink.
    pub artwork: &'static [u8],
    pub category: Category,
    pub issuance: Issuance,
    pub availability: Availability,
}

impl StampDefinition {
    /// Whether the browser can never add the stamp.
    pub fn exclusive(&self) -> bool {
        self.issuance == Issuance::Exclusive
    }
}

/// The stamp every Passport starts with.
pub const THE_ORBIT: &str = "the_orbit";

/// Alpha awards remain disabled until the public release and its anniversary windows are set.
pub const PUBLIC_RELEASE: Option<u64> = None;
pub const ANNIVERSARY_WINDOWS: &[AnniversaryWindow] = &[];

/// A UTC eligibility window, inclusive at the start and exclusive at the end.
#[derive(Clone, Copy)]
pub struct AnniversaryWindow {
    pub year: u32,
    pub opens: u64,
    pub closes: u64,
}

impl AnniversaryWindow {
    pub(super) fn includes(self, release: u64, now: u64) -> bool {
        use super::card::Date;
        let release = Date::from_unix(release);
        let anniversary = Date {
            year: release.year + i64::from(self.year),
            ..release
        };
        self.year > 0
            && Date::from_unix(self.opens) >= anniversary
            && Date::from_unix(now)
                < Date {
                    year: anniversary.year + 1,
                    ..anniversary
                }
            && (self.opens..self.closes).contains(&now)
    }
}

macro_rules! artwork {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/elaris-passport-stamps/",
            $file
        ))
    };
}

/// Every stamp, in the order the Passport shows them.
pub static CATALOGUE: &[StampDefinition] = &[
    StampDefinition {
        id: "founding_100",
        name: "Founding 100",
        description: "One of the first hundred supporters on the Elaris waitlist.",
        eligibility: "For the first 100 verified waitlist supporters.",
        artwork: artwork!("04-founding-100.png"),
        category: Category::Membership,
        issuance: Issuance::Exclusive,
        availability: Availability::Open,
    },
    StampDefinition {
        id: "early_supporter",
        name: "Early Supporter",
        description: "Joined the Elaris waitlist before its public release.",
        eligibility: "For verified waitlist members who joined before public release.",
        artwork: artwork!("01-early-supporter.png"),
        category: Category::Membership,
        issuance: Issuance::Exclusive,
        availability: Availability::Open,
    },
    StampDefinition {
        id: "first_light",
        name: "First Light",
        description: "Took part in the Elaris private alpha.",
        eligibility: "For verified private alpha participants.",
        artwork: artwork!("03-first-light.png"),
        category: Category::Milestone,
        issuance: Issuance::Exclusive,
        availability: Availability::Open,
    },
    StampDefinition {
        id: "contributor",
        name: "Contributor",
        description: "Made a meaningful contribution to Elaris.",
        eligibility: "Awarded by the Elaris team for meaningful contributions.",
        artwork: artwork!("07-contributor.png"),
        category: Category::Community,
        issuance: Issuance::Exclusive,
        availability: Availability::Open,
    },
    StampDefinition {
        id: "first_orbit",
        name: "First Orbit",
        description: "Joined Elaris during its public launch.",
        eligibility: "Available during the official public launch.",
        artwork: artwork!("05-first-orbit.png"),
        category: Category::Milestone,
        issuance: Issuance::Exclusive,
        availability: Availability::NotYet,
    },
    StampDefinition {
        id: "anniversary_1",
        name: "Anniversary I",
        description: "Celebrated the first anniversary of Elaris's public release.",
        eligibility: "Available on the first anniversary of the public release.",
        artwork: artwork!("06-anniversary-1.png"),
        category: Category::Anniversary(1),
        issuance: Issuance::Exclusive,
        availability: Availability::NotYet,
    },
    StampDefinition {
        id: THE_ORBIT,
        name: "The Orbit",
        description: "The beginning of your Elaris journey.",
        eligibility: "Every Passport starts with it.",
        artwork: artwork!("02-the-orbit.png"),
        category: Category::Journey,
        issuance: Issuance::OnCreation,
        availability: Availability::Open,
    },
];

pub fn find(id: &str) -> Option<&'static StampDefinition> {
    CATALOGUE.iter().find(|stamp| stamp.id == id)
}

/// Where a stamp's position in [`CATALOGUE`] puts it; unknown stamps go last.
pub(super) fn rank(id: &str) -> usize {
    CATALOGUE
        .iter()
        .position(|stamp| stamp.id == id)
        .unwrap_or(CATALOGUE.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The width, height, bit depth and colour type a PNG's header declares.
    fn png_header(bytes: &[u8]) -> (u32, u32, u8, u8) {
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "a PNG signature");
        assert_eq!(&bytes[12..16], b"IHDR");
        let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        (word(16), word(20), bytes[24], bytes[25])
    }

    #[test]
    fn every_stamp_bundles_square_transparent_artwork() {
        for (index, stamp) in CATALOGUE.iter().enumerate() {
            assert!(
                CATALOGUE[index + 1..]
                    .iter()
                    .all(|other| other.id != stamp.id),
                "{} is listed twice",
                stamp.id
            );
            let (width, height, depth, colour) = png_header(stamp.artwork);
            assert_eq!(width, height, "{} is square", stamp.id);
            assert!(width >= 512, "{} is sharp at export size", stamp.id);
            assert_eq!((depth, colour), (8, 6), "{} is 8-bit RGBA", stamp.id);
        }
    }

    #[test]
    fn only_the_orbit_is_issued_locally() {
        for stamp in CATALOGUE {
            assert_eq!(stamp.exclusive(), stamp.id != THE_ORBIT, "{}", stamp.id);
            assert!(
                stamp
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{} is a stable snake_case id",
                stamp.id
            );
        }
    }
}
