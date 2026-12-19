// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::storage::{Paths, Storage};
use elaris_core::passport::stamps::THE_ORBIT;
use elaris_core::passport::{Artwork, DEFAULT_NAME, Palette, Passport, PassportId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_PROFILE: AtomicU64 = AtomicU64::new(1);

/// A temporary profile directory, removed when dropped.
struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let id = NEXT_PROFILE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("elaris-passport-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn file(&self) -> PathBuf {
        self.0.join("passport.json")
    }

    fn paths(&self) -> Paths {
        let root = &self.0;
        Paths {
            application_dir: root.clone(),
            profile_dir: root.join("profile"),
            history_file: root.join("history.sqlite"),
            session_file: root.join("session.json"),
            download_history_file: root.join("downloads.json"),
            bookmarks_file: root.join("bookmarks.toml"),
            passport_file: self.file(),
            config_file: root.join("config.toml"),
        }
    }

    /// A window as a launch of this profile opens it.
    fn launch(&self) -> AppState {
        let mut state = AppState::new(None);
        state.storage = Some(Arc::new(Storage::open(self.paths()).unwrap()));
        state.load_passport_from_storage();
        state
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Lets the window's pending saves reach the disk, as quitting does.
fn quit(state: AppState) {
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
}

fn on_disk(path: &Path) -> Passport {
    Passport::load(path).unwrap().expect("a saved Passport")
}

#[test]
fn the_first_launch_creates_a_passport_and_later_launches_keep_it() {
    let profile = Profile::new();
    assert!(!profile.file().exists());
    let first = profile.launch();
    let created = first.passport_snapshot();
    assert_eq!(created.display_name(), DEFAULT_NAME);
    assert_eq!(on_disk(&profile.file()).id(), created.id(), "saved at once");
    quit(first);

    let second = profile.launch();
    let reopened = second.passport_snapshot();
    assert_eq!(reopened.id(), created.id());
    assert_eq!(reopened.created(), created.created());
    quit(second);
}

#[test]
fn customisation_is_previewed_then_persists_across_restarts() {
    let profile = Profile::new();
    let mut state = profile.launch();
    state.open_passport_editor();
    state
        .passport_name_input()
        .replace_text("  Ada   Lovelace ".to_owned());
    state.preview_passport_palette(Palette::Nocturne);
    state.preview_passport_artwork(Artwork::Orbit);

    let preview = state.passport_preview().expect("the editor is open");
    assert_eq!(preview.name, "Ada Lovelace");
    assert_eq!(preview.appearance.palette, Palette::Nocturne);
    assert_eq!(
        state.passport_card().name,
        DEFAULT_NAME,
        "nothing is saved until the editor is"
    );

    state.save_passport_editor();
    assert!(state.passport.editor.is_none());
    assert_eq!(state.passport_card().name, "Ada Lovelace");
    quit(state);

    let restarted = profile.launch();
    let card = restarted.passport_card();
    assert_eq!(card.name, "Ada Lovelace");
    assert_eq!(card.appearance.palette, Palette::Nocturne);
    assert_eq!(card.appearance.artwork, Artwork::Orbit);
    quit(restarted);
}

#[test]
fn cancelling_the_editor_discards_its_changes() {
    let mut state = AppState::new(None);
    state.open_passport_editor();
    state
        .passport_name_input()
        .replace_text("Someone".to_owned());
    state.preview_passport_palette(Palette::Ember);
    state.cancel_passport_editor();
    let card = state.passport_card();
    assert_eq!(card.name, DEFAULT_NAME);
    assert_eq!(card.appearance.palette, Palette::default());
}

#[test]
fn an_unreadable_passport_is_kept_aside_and_the_browser_still_starts() {
    let profile = Profile::new();
    std::fs::write(profile.file(), "{\"version\": 1, \"id\": ").unwrap();
    let state = profile.launch();
    assert!(state.passport_editable());
    assert_eq!(
        std::fs::read_to_string(profile.0.join("passport.unreadable.json")).unwrap(),
        "{\"version\": 1, \"id\": ",
        "the damaged file is kept for recovery"
    );
    assert_eq!(
        on_disk(&profile.file()).id(),
        state.passport_snapshot().id()
    );
    quit(state);
}

#[test]
fn a_passport_from_a_newer_elaris_is_left_untouched() {
    let profile = Profile::new();
    let mut newer: serde_json::Value =
        serde_json::from_str(&Passport::new(PassportId::generate(), 1, "9.0.0").encode()).unwrap();
    newer["version"] = 99.into();
    let text = newer.to_string();
    std::fs::write(profile.file(), &text).unwrap();

    let mut state = profile.launch();
    assert!(!state.passport_editable());
    state.open_passport_editor();
    assert!(state.passport.editor.is_none());
    quit(state);
    assert_eq!(std::fs::read_to_string(profile.file()).unwrap(), text);
}

#[test]
fn private_windows_neither_change_the_passport_nor_earn_stamps() {
    let regular = AppState::new(None);
    let mut private = AppState::new_private_window();
    private.share_passport_with(&regular);
    let before = regular.passport_snapshot();

    assert!(!private.passport_editable());
    private.open_passport_editor();
    assert!(private.passport.editor.is_none());
    private.save_passport_editor();
    assert_eq!(regular.passport_snapshot(), before);

    // The private window still shows the same Passport.
    assert_eq!(private.passport_card(), regular.passport_card());
}

#[test]
fn the_orbit_is_pressed_on_only_when_the_passport_is_new() {
    let profile = Profile::new();
    let first = profile.launch();
    assert_eq!(first.fresh_stamps(), [THE_ORBIT], "new this launch");
    let card = first.passport_card();
    let drawn: Vec<&str> = card
        .stamps
        .iter()
        .map(|stamp| stamp.definition.id)
        .collect();
    assert_eq!(drawn, [THE_ORBIT], "the only stamp a new Passport has");
    quit(first);

    let second = profile.launch();
    assert!(
        second.fresh_stamps().is_empty(),
        "not replayed on later launches"
    );
    assert_eq!(second.passport_card().stamps.len(), 1);
    quit(second);
}

#[test]
fn exclusive_stamps_in_the_file_never_reach_the_card() {
    let profile = Profile::new();
    let first = profile.launch();
    quit(first);
    let mut text: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.file()).unwrap()).unwrap();
    text["stamps"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "id": "founding_100", "awarded": 1 }));
    std::fs::write(profile.file(), text.to_string()).unwrap();

    let state = profile.launch();
    let drawn: Vec<&str> = state
        .passport_card()
        .stamps
        .iter()
        .map(|stamp| stamp.definition.id)
        .collect();
    assert_eq!(drawn, [THE_ORBIT]);
    quit(state);
}

#[test]
fn opening_the_editor_closes_the_share_dialog() {
    let mut state = AppState::new(None);
    state.open_passport_share();
    assert!(state.passport.sharing);
    state.open_passport_editor();
    assert!(!state.passport.sharing);
    assert!(state.passport.editor.is_some());
    state.open_passport_share();
    assert!(state.passport.editor.is_none());
}

#[test]
fn an_anniversary_is_saved_once_and_private_windows_cannot_award_it() {
    use elaris_core::passport::stamps::AnniversaryWindow;
    const YEAR: u64 = 365 * 86_400;
    let windows = [AnniversaryWindow {
        year: 1,
        opens: YEAR,
        closes: YEAR + 86_400,
    }];
    let profile = Profile::new();
    let mut state = profile.launch();
    let passport_id = state.local_passport_id();
    let mut private = AppState::new_private_window();
    private.share_passport_with(&state);
    assert!(!private.award_passport_anniversaries(YEAR, 0, &windows));
    assert_eq!(state.passport_card().stamps.len(), 1);
    assert!(state.award_passport_anniversaries(YEAR, 0, &windows));
    assert!(state.fresh_stamps().contains(&"anniversary_1"));
    quit(state);

    let mut restarted = profile.launch();
    assert_eq!(restarted.local_passport_id(), passport_id);
    assert_eq!(
        restarted.passport_card().stamps[0].definition.id,
        "anniversary_1"
    );
    assert!(!restarted.award_passport_anniversaries(YEAR + 1, 0, &windows));
    assert!(restarted.fresh_stamps().is_empty());
}

#[test]
fn the_alpha_settings_offer_only_edit_and_share_with_a_stamp_tooltip() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category(crate::ui::internal::SETTINGS_ABOUT);
    crate::ui::passport::card::wait_for_artwork(&state.passport_card()).unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1120.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let elements = runtime.elements();
    let get = |key| {
        elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
    };
    assert!(get("passport-edit").is_some());
    assert!(get("passport-share").is_some());
    assert!(get("passport-view").is_none());
    let tooltip = get("passport-stamp-the_orbit")
        .unwrap()
        .help
        .as_deref()
        .unwrap();
    assert!(tooltip.contains("The Orbit") && tooltip.contains("Collected"));
}

#[test]
fn about_shows_its_version_while_passport_is_loading() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category(crate::ui::internal::SETTINGS_ABOUT);
    state.set_passport_loading();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1120.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let has = |runtime: &elaris_ui::Runtime<AppState>, key| {
        runtime
            .elements()
            .iter()
            .any(|element| element.key.as_deref() == Some(key))
    };
    assert!(has(&runtime, "about-version"));
    assert!(has(&runtime, "passport-loading"));
    assert!(!has(&runtime, "passport-card"));

    let ready = Profile::new();
    runtime.update(|state, _| {
        state.storage = Some(Arc::new(Storage::open(ready.paths()).unwrap()));
        state.load_passport_from_storage();
        crate::ui::passport::card::wait_for_artwork(&state.passport_card()).unwrap();
    });
    runtime.frame(0.1);
    assert!(has(&runtime, "about-version"));
    assert!(has(&runtime, "passport-card"));
}
