// SPDX-License-Identifier: GPL-3.0-only

use std::io;

use super::card::{Collected, Date, Placement};
use super::stamps::THE_ORBIT;
use super::*;

fn passport(created: u64) -> Passport {
    Passport::new(PassportId::generate(), created, env!("CARGO_PKG_VERSION"))
}

fn drawn(passport: &Passport) -> Vec<&'static str> {
    passport
        .card()
        .stamps
        .iter()
        .map(|stamp| stamp.definition.id)
        .collect()
}

#[test]
fn a_new_passport_is_anonymous_and_holds_the_orbit() {
    let passport = passport(100);
    assert_eq!(passport.display_name(), DEFAULT_NAME);
    assert_eq!(passport.created().at, 100);
    assert_eq!(passport.created().source, OriginSource::Local);
    assert_eq!(passport.local_stamps().len(), 1);
    assert_eq!(passport.local_stamps()[0].id, THE_ORBIT);
    assert_eq!(passport.local_stamps()[0].awarded, 100);
    let card = passport.card();
    assert_eq!(drawn(&passport), [THE_ORBIT]);
    assert_eq!(card.designation, "Member");
}

#[test]
fn identifiers_are_random_canonical_uuids() {
    let first = PassportId::generate();
    let second = PassportId::generate();
    assert_ne!(first, second);
    for id in [&first, &second] {
        assert_eq!(PassportId::parse(id.as_str()).as_ref(), Some(id));
        assert_eq!(&id.as_str()[14..15], "4", "version 4");
        assert!(matches!(&id.as_str()[19..20], "8" | "9" | "a" | "b"));
    }
    assert!(PassportId::parse("not-a-uuid").is_none());
    assert!(PassportId::parse("6F9619FF-8B86-D011-B42D-00C04FC964FF").is_none());
}

#[test]
fn a_passport_survives_a_round_trip_through_its_file() {
    let directory = std::env::temp_dir().join(format!("elaris-passport-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("passport.json");
    assert_eq!(Passport::load(&path).unwrap(), None);

    let mut original = passport(100);
    original.set_display_name("Ada Lovelace", 200);
    original.set_appearance(
        Appearance {
            palette: Palette::Dusk,
            artwork: Artwork::Orbit,
        },
        300,
    );
    std::fs::write(&path, original.encode()).unwrap();

    let restored = Passport::load(&path).unwrap().unwrap();
    assert_eq!(restored, original);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn names_are_cleaned_and_empty_names_restore_the_default() {
    let mut passport = passport(1);
    assert!(passport.set_display_name("  Ada \t\n  Lovelace  ", 2));
    assert_eq!(passport.display_name(), "Ada Lovelace");
    assert_eq!(passport.modified(), 2);
    assert!(!passport.set_display_name("Ada Lovelace", 3), "unchanged");
    passport.set_display_name("Wolfeschlegelsteinhausenbergerdorff the Elder", 4);
    assert_eq!(passport.display_name().chars().count(), NAME_LIMIT);
    passport.set_display_name("名前がとても長いユーザー🙂", 5);
    assert_eq!(passport.display_name(), "名前がとても長いユーザー🙂");
    assert!(passport.set_display_name("   ", 6));
    assert_eq!(passport.display_name(), DEFAULT_NAME);
}

#[test]
fn appearance_changes_are_recorded() {
    let mut passport = passport(1);
    let appearance = Appearance {
        palette: Palette::Ember,
        artwork: Artwork::Horizon,
    };
    assert!(passport.set_appearance(appearance, 9));
    assert!(!passport.set_appearance(appearance, 10));
    assert_eq!(passport.modified(), 9);
    assert_eq!(passport.card().appearance, appearance);
}

#[test]
fn records_of_exclusive_stamps_are_never_drawn() {
    // Someone edits their own file to claim exclusive stamps: accepted, but never drawn.
    let mut text: serde_json::Value = serde_json::from_str(&passport(1).encode()).unwrap();
    text["stamps"] = serde_json::json!([
        { "id": "founding_100", "awarded": 1 },
        { "id": "first_light", "awarded": 1 },
    ]);
    let edited = Passport::decode(&text.to_string()).unwrap();
    assert_eq!(drawn(&edited), [THE_ORBIT]);
    assert_eq!(edited.card().designation, "Member");
}

#[test]
fn format_1_passports_migrate_as_plain_records() {
    let id = PassportId::generate();
    let legacy = format!(
        r#"{{"version":1,"id":"{}","display_name":"Ada","created":{{"at":5,"source":"local","app_version":"0.1.0-alpha.3"}},
        "modified":9,"appearance":{{"palette":"nocturne","artwork":"orbit"}},
        "stamps":[{{"id":"first-light","awarded":6,"source":"local"}},
                  {{"id":"early-supporter","awarded":7,"source":"account","entitlement":{{"key_id":"k","payload":"p","signature":"s"}}}}]}}"#,
        id.as_str()
    );
    let passport = Passport::decode(&legacy).unwrap();
    assert_eq!(passport.id(), &id);
    assert_eq!(passport.display_name(), "Ada");
    assert_eq!(passport.created().at, 5);
    assert_eq!(passport.appearance().palette, Palette::Nocturne);
    let ids: Vec<&str> = passport
        .local_stamps()
        .iter()
        .map(|stamp| stamp.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [THE_ORBIT, "first_light", "early_supporter"],
        "kept as local records"
    );
    assert_eq!(drawn(&passport), [THE_ORBIT]);
    assert!(passport.encode().contains("\"version\": 2"));
}

#[test]
fn newer_and_unversioned_formats_are_refused() {
    let mut text: serde_json::Value = serde_json::from_str(&passport(1).encode()).unwrap();
    text["version"] = (SCHEMA_VERSION + 1).into();
    let error = Passport::decode(&text.to_string()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    text.as_object_mut().unwrap().remove("version");
    let error = Passport::decode(&text.to_string()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn unknown_stamps_are_kept_and_the_orbit_is_restored() {
    let id = PassportId::generate();
    let minimal = format!(
        r#"{{"version":2,"id":"{}","created":{{"at":5,"source":"local","app_version":"1.0.0"}},"modified":5,
        "stamps":[{{"id":"from_the_future","awarded":6}}]}}"#,
        id.as_str()
    );
    let passport = Passport::decode(&minimal).unwrap();
    assert_eq!(passport.appearance(), Appearance::default());
    assert!(
        passport
            .local_stamps()
            .iter()
            .any(|stamp| stamp.id == "from_the_future")
    );
    assert_eq!(drawn(&passport), [THE_ORBIT]);
    assert_eq!(passport.card().edition, "EDITION 1");
}

#[test]
fn corrupted_files_are_errors_not_panics() {
    for text in [
        "",
        "{",
        "null",
        "[]",
        r#"{"version":2}"#,
        r#"{"version":2,"id":"nope","created":{"at":1,"source":"local","app_version":""},"modified":1}"#,
        "\u{0}\u{1}garbage",
    ] {
        let error = Passport::decode(text).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{text:?}");
    }
}

#[test]
fn the_card_carries_nothing_private() {
    let mut passport = passport(1_780_000_000);
    passport.set_display_name("Ada", 2);

    let card = passport.card();
    let shown = format!("{card:?}");
    assert!(
        !shown.contains(passport.id().as_str()),
        "the card leaks the identifier"
    );
    assert_eq!(card.name, "Ada");
    assert_eq!(card.edition, "ALPHA");
    assert_eq!(card.joined.year, 2026);
}

#[test]
fn stamp_placement_is_deterministic_and_restrained() {
    for stamp in stamps::CATALOGUE {
        let placement = Placement::of(stamp.id);
        assert_eq!(placement, Placement::of(stamp.id));
        let tilt = placement.rotate.abs();
        assert!(
            (card::MIN_TILT..=card::MAX_TILT).contains(&tilt),
            "{}",
            stamp.id
        );
        assert!(placement.dx.abs() <= card::MAX_NUDGE_X);
        assert!(placement.dy.abs() <= card::MAX_NUDGE_Y);
    }
    assert_eq!(
        Placement::of(THE_ORBIT),
        passport(1).card().stamps[0].placement
    );
    let distinct: std::collections::HashSet<u32> = stamps::CATALOGUE
        .iter()
        .map(|stamp| Placement::of(stamp.id).rotate.to_bits())
        .collect();
    assert_eq!(
        distinct.len(),
        stamps::CATALOGUE.len(),
        "each sits its own way"
    );
}

#[test]
fn the_compact_card_features_a_few_stamps() {
    let mut card = passport(1).card();
    let stamp = card.stamps[0];
    card.stamps = vec![stamp; card::CARD_STAMPS + 1];
    assert_eq!(card.featured().len(), card::CARD_STAMPS);
    assert_eq!(card.more(), 1);
}

#[test]
fn the_collection_reports_every_stamps_state() {
    let passport = passport(1);
    for (definition, state) in passport.collection() {
        let expected = match definition.id {
            THE_ORBIT => "collected",
            "first_orbit" | "anniversary_1" => "not yet",
            _ => "not collected",
        };
        let actual = match state {
            Collected::Yes(_) => "collected",
            Collected::NotYetAvailable => "not yet",
            Collected::No => "not collected",
        };
        assert_eq!(actual, expected, "{}", definition.id);
    }
}

#[test]
fn dates() {
    assert_eq!(
        Date::from_unix(0),
        Date {
            year: 1970,
            month: 1,
            day: 1
        }
    );
    assert_eq!(Date::from_unix(1_795_910_400).long(), "29 November 2026");
    assert_eq!(Date::from_unix(951_782_400).long(), "29 February 2000");
}

#[test]
fn offline_anniversaries_require_a_release_and_a_valid_window() {
    use stamps::AnniversaryWindow;
    const YEAR: u64 = 365 * 86_400;
    let mut passport = passport(0);
    let window = AnniversaryWindow {
        year: 1,
        opens: YEAR,
        closes: YEAR + 86_400,
    };
    let early = AnniversaryWindow {
        opens: YEAR - 1,
        ..window
    };
    assert!(
        passport
            .award_anniversaries(YEAR, None, &[window])
            .is_empty()
    );
    assert!(passport.award_anniversaries(YEAR, Some(0), &[]).is_empty());
    assert!(
        passport
            .award_anniversaries(YEAR, Some(0), &[early])
            .is_empty()
    );
    assert!(
        passport
            .award_anniversaries(YEAR - 1, Some(0), &[window])
            .is_empty()
    );
    assert!(
        passport
            .award_anniversaries(window.closes, Some(0), &[window])
            .is_empty()
    );
    assert_eq!(
        passport.award_anniversaries(YEAR, Some(0), &[window, window]),
        ["anniversary_1"]
    );
    assert!(
        passport
            .award_anniversaries(YEAR + 1, Some(0), &[window])
            .is_empty()
    );
}

#[test]
fn the_card_ignores_legacy_anniversaries_and_exclusive_stamps() {
    let mut value = serde_json::to_value(passport(0)).unwrap();
    value["stamps"] = serde_json::json!([
        {"id":"anniversary_1","awarded":0},
        {"id":"contributor","awarded":0},
    ]);
    let passport = Passport::decode(&value.to_string()).unwrap();
    assert_eq!(drawn(&passport), [THE_ORBIT]);
}
