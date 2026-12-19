// SPDX-License-Identifier: GPL-3.0-only

//! Elaris Passport: a personal membership card kept on this device, with the stamps it collects.
//!
//! A Passport is created on first launch with a random identifier and needs no network or
//! personal details. Local data is not a security boundary: Elaris is open source, and someone who
//! edits their own Passport only changes what their browser shows. The browser records The Orbit at
//! creation and anniversary stamps; exclusive stamps are catalogued but can't be added.
//!
//! - [`stamps`]: the catalogue and its artwork.
//! - [`card`]: the public face of a Passport, which is all the interface draws or exports.
//!
//! See `docs/passport.md` for the security boundary.

mod appearance;
pub mod card;
mod id;
pub mod stamps;

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use appearance::{Appearance, Artwork, Palette};
pub use id::{PassportId, now};

/// The file's format. A newer one is not read, so it is never overwritten with less.
pub const SCHEMA_VERSION: u32 = 2;
/// What the card calls someone before they choose a name.
pub const DEFAULT_NAME: &str = "Explorer";
/// The longest display name, in characters.
pub const NAME_LIMIT: usize = 32;

/// Where a Passport began. Recorded once and kept, so the original date and what vouches for it
/// survive any later change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub source: OriginSource,
    /// The Elaris version that created it.
    pub app_version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginSource {
    /// This device's clock, which nothing checks.
    Local,
}

/// A stamp the browser recorded itself. Unofficial by nature: proof of nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalStamp {
    /// A [`stamps::StampDefinition::id`].
    pub id: String,
    /// Seconds since the Unix epoch, by this device's clock.
    pub awarded: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passport {
    version: u32,
    id: PassportId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    created: Origin,
    /// When the owner last changed the name or appearance, in seconds since the Unix epoch.
    modified: u64,
    #[serde(default)]
    appearance: Appearance,
    #[serde(default)]
    stamps: Vec<LocalStamp>,
    /// Offline anniversary awards, separate from legacy stamp records and signed grants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    anniversaries: Vec<LocalStamp>,
}

impl Passport {
    /// A new Passport, created at `now` by `app_version`, holding The Orbit.
    pub fn new(id: PassportId, now: u64, app_version: &str) -> Self {
        let mut passport = Self {
            version: SCHEMA_VERSION,
            id,
            display_name: None,
            created: Origin {
                at: now,
                source: OriginSource::Local,
                app_version: app_version.to_owned(),
            },
            modified: now,
            appearance: Appearance::default(),
            stamps: Vec::new(),
            anniversaries: Vec::new(),
        };
        passport.normalize();
        passport
    }

    pub fn id(&self) -> &PassportId {
        &self.id
    }

    pub fn created(&self) -> &Origin {
        &self.created
    }

    pub fn modified(&self) -> u64 {
        self.modified
    }

    /// The chosen name, or [`DEFAULT_NAME`].
    pub fn display_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(DEFAULT_NAME)
    }

    /// Whether the owner has chosen a name.
    pub fn has_name(&self) -> bool {
        self.display_name.is_some()
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// Records the configured anniversaries eligible on this device, once per stamp.
    pub fn award_anniversaries(
        &mut self,
        now: u64,
        release: Option<u64>,
        windows: &[stamps::AnniversaryWindow],
    ) -> Vec<&'static str> {
        let Some(release) = release else {
            return Vec::new();
        };
        let mut awarded = Vec::new();
        for window in windows
            .iter()
            .filter(|window| window.includes(release, now))
        {
            let Some(stamp) = stamps::CATALOGUE
                .iter()
                .find(|stamp| stamp.category == stamps::Category::Anniversary(window.year))
            else {
                continue;
            };
            if !self.anniversaries.iter().any(|held| held.id == stamp.id) {
                self.anniversaries.push(LocalStamp {
                    id: stamp.id.into(),
                    awarded: now,
                });
                awarded.push(stamp.id);
            }
        }
        awarded
    }

    pub fn local_stamps(&self) -> &[LocalStamp] {
        &self.stamps
    }

    /// Sets the display name; an empty one restores the default. Reports whether it changed.
    pub fn set_display_name(&mut self, name: &str, now: u64) -> bool {
        let name = clean_name(name);
        if self.display_name == name {
            return false;
        }
        self.display_name = name;
        self.modified = now;
        true
    }

    /// Reports whether it changed.
    pub fn set_appearance(&mut self, appearance: Appearance, now: u64) -> bool {
        if self.appearance == appearance {
            return false;
        }
        self.appearance = appearance;
        self.modified = now;
        true
    }

    /// The file's contents.
    pub fn encode(&self) -> String {
        serde_json::to_string_pretty(self).expect("a Passport always serializes")
    }

    /// Reads a Passport file, bringing an older format up to date.
    pub fn decode(text: &str) -> io::Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(invalid)?;
        let mut passport: Self = serde_json::from_value(migrate(value)?).map_err(invalid)?;
        passport.normalize();
        Ok(passport)
    }

    /// Reads the Passport at `path`, or none if there isn't one yet.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::decode(&text).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Restores what every Passport has and repairs what a hand-edited file could get wrong: The
    /// Orbit from its creation, a name that breaks the rules, a stamp listed twice.
    fn normalize(&mut self) {
        self.display_name = self.display_name.as_deref().and_then(clean_name);
        if !self
            .stamps
            .iter()
            .any(|stamp| stamp.id == stamps::THE_ORBIT)
        {
            self.stamps.push(LocalStamp {
                id: stamps::THE_ORBIT.to_owned(),
                awarded: self.created.at,
            });
        }
        self.stamps.sort_by_key(|stamp| stamp.awarded);
        let mut seen = std::collections::HashSet::new();
        self.stamps.retain(|stamp| seen.insert(stamp.id.clone()));
        seen.clear();
        self.anniversaries
            .retain(|stamp| seen.insert(stamp.id.clone()));
    }
}

/// A name with surrounding and repeated spaces and control characters removed, cut to
/// [`NAME_LIMIT`] characters; none if nothing is left.
pub fn clean_name(name: &str) -> Option<String> {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let joined: String = words.join(" ").chars().take(NAME_LIMIT).collect();
    let trimmed = joined.trim_end();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Brings a decoded file to [`SCHEMA_VERSION`], one format at a time, so files from every release
/// stay readable.
fn migrate(mut value: serde_json::Value) -> io::Result<serde_json::Value> {
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| invalid("the Passport has no version"))?;
    if version > u64::from(SCHEMA_VERSION) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the Passport is from a newer Elaris (format {version})"),
        ));
    }
    if version < 1 {
        return Err(invalid(format!("unknown Passport format {version}")));
    }
    if version == 1 {
        migrate_from_1(&mut value);
    }
    value["version"] = SCHEMA_VERSION.into();
    Ok(value)
}

/// Format 1, from development builds: stamps used hyphenated ids, carried a source and an opaque
/// entitlement. Every record becomes a plain local record.
fn migrate_from_1(value: &mut serde_json::Value) {
    if let Some(stamps) = value
        .get_mut("stamps")
        .and_then(serde_json::Value::as_array_mut)
    {
        for stamp in stamps.iter_mut() {
            let id = stamp.get("id").and_then(serde_json::Value::as_str);
            let awarded = stamp.get("awarded").cloned();
            if let (Some(id), Some(awarded)) = (id, awarded) {
                *stamp = serde_json::json!({ "id": id.replace('-', "_"), "awarded": awarded });
            }
        }
    }
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests;
