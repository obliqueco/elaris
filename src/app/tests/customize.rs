// SPDX-License-Identifier: GPL-3.0-only

//! Rebinding shortcuts and adding search engines from Settings.

use super::*;
use crate::shortcuts::Shortcut;
use elaris_core::address::SearchEngine;
use elaris_core::keybindings::Chord;
use elaris_ui::Mods;

fn chord(key: char, shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command(key),
        mods: Mods {
            cmd: true,
            shift,
            ..Mods::default()
        },
    }
}

fn plain(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

#[test]
fn a_recorded_chord_replaces_the_actions_keys() {
    let mut state = AppState::new(None);
    state.toggle_recording(Shortcut::Find);
    // Close tab has Command-W: the first press shows the conflict and changes nothing.
    assert!(state.record_key(&chord('w', false), None));
    let recorder = &state.shortcut_recorder;
    assert_eq!(recorder.recording, Some(Shortcut::Find));
    assert_eq!(
        recorder.pending,
        Some((Chord::new('w', false, false), Shortcut::Close))
    );
    assert!(recorder.problem);
    assert!(state.settings.keybindings.is_empty());

    // Pressing it again moves it.
    assert!(state.record_key(&chord('w', false), None));
    assert_eq!(state.shortcut_recorder.recording, None);
    assert_eq!(state.shortcut_recorder.pending, None);
    assert_eq!(
        state.settings.keybindings["find"],
        [Chord::new('w', false, false)]
    );
    let notice = state.shortcut_recorder.notice.clone().unwrap();
    assert!(notice.ends_with("moved here from close tab."), "{notice}");
    assert!(!state.shortcut_recorder.problem);
    assert!(state.shortcut_customized(Shortcut::Find));

    state.reset_shortcut(Shortcut::Find);
    assert!(!state.shortcut_customized(Shortcut::Find));
}

#[test]
fn chords_recorded_with_non_english_keys_survive_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let paths = storage::Paths::for_profile_root(root.path());
    let launch = || {
        let profiles = crate::profiles::Profiles::open(paths.clone()).unwrap();
        let services = profiles
            .services(elaris_core::context::ProfileId::DEFAULT)
            .unwrap();
        AppState::launch(services, None).remove(0)
    };
    // One action for each letter, with Shift for the capitals.
    let presses: Vec<_> = crate::shortcuts::command_list()
        .iter()
        .zip(['ü', 'Ü', 'é', 'É', 'ñ', 'Ñ', 'ß', 'ẞ', 'д', 'Д'])
        .map(|((_, action, _), letter)| (*action, chord(letter, letter.is_uppercase())))
        .collect();
    let mut state = launch();
    for (action, press) in &presses {
        state.toggle_recording(*action);
        assert!(state.record_key(press, None));
    }
    state.toggle_recording(Shortcut::SleepTabMenu);
    assert!(state.record_key(&plain(Key::Text("k".into())), None));
    shut_down(&mut state, &mut Tx::default());
    drop(state);

    let restarted = launch();
    assert_eq!(restarted.configuration_issue, None);
    assert_eq!(
        restarted.settings.keybindings["hibernate_tab_menu"],
        [Chord::menu_letter('k')]
    );
    for (action, press) in &presses {
        assert_eq!(
            restarted.settings.keybindings[action.name().unwrap()],
            [crate::shortcuts::chord_of(press, None).unwrap()]
        );
    }
}

#[test]
fn reserved_and_unmodified_keys_keep_listening() {
    let mut state = AppState::new(None);
    state.toggle_recording(Shortcut::NewTab);
    assert!(state.record_key(&chord('c', false), None));
    let notice = state.shortcut_recorder.notice.clone().unwrap();
    assert!(notice.ends_with("is reserved for Copy."), "{notice}");
    assert!(state.record_key(&plain(Key::Text("k".into())), None));
    assert!(
        state
            .shortcut_recorder
            .notice
            .as_ref()
            .unwrap()
            .starts_with("Hold")
    );
    assert_eq!(state.shortcut_recorder.recording, Some(Shortcut::NewTab));
    assert!(state.settings.keybindings.is_empty());

    // Nothing reaches other handlers while listening, not even Tab or Control-Tab.
    assert!(state.record_key(&plain(Key::Tab), None));
    let control_tab = KeyEvent {
        key: Key::Tab,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    };
    assert!(state.record_key(&control_tab, None));
    assert_eq!(state.shortcut_recorder.recording, Some(Shortcut::NewTab));
    assert!(state.record_key(&plain(Key::Escape), None));
    assert_eq!(state.shortcut_recorder.notice, None);
    assert_eq!(state.shortcut_recorder.recording, None);
    assert!(state.settings.keybindings.is_empty());
}

fn alt(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    }
}

#[test]
fn recording_the_default_keys_removes_the_override() {
    let mut state = AppState::new(None);
    let first_tab = Shortcut::SelectTab(0);
    state.toggle_recording(first_tab);
    assert!(state.record_key(&chord('1', false), None));
    assert_eq!(state.shortcut_recorder.recording, None);
    assert!(state.settings.keybindings.is_empty());

    state.toggle_recording(first_tab);
    assert!(state.record_key(&chord('y', true), None));
    assert!(state.shortcut_customized(first_tab));
    state.toggle_recording(first_tab);
    assert!(state.record_key(&chord('1', false), None));
    assert!(state.settings.keybindings.is_empty());

    // Clearing an action that has no keys by default changes nothing either.
    state.clear_shortcut(Shortcut::OpenTaskManager);
    assert!(state.settings.keybindings.is_empty());

    // Zoom in shows its first default and keeps both.
    state.toggle_recording(Shortcut::ZoomIn);
    assert!(state.record_key(&chord('=', false), None));
    assert!(state.settings.keybindings.is_empty());
    state.toggle_recording(Shortcut::ZoomIn);
    assert!(state.record_key(&chord('=', true), None));
    assert!(state.shortcut_customized(Shortcut::ZoomIn));
}

#[test]
fn saved_defaults_do_not_count_as_customized() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-keyboard");
    state.shortcut_filter.text = "select tab".into();
    let one = Chord::new('1', false, false);
    let mut bindings = elaris_core::keybindings::KeyBindings::new();
    bindings.insert("select_tab_1".into(), vec![one]);
    state.settings.keybindings = bindings;
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    ui.frame(0.0);
    assert!(find(&ui, "shortcut-keys-select_tab_1").is_some());
    assert!(find(&ui, "shortcut-reset-select_tab_1").is_none());

    // Another action holding the same keys is a conflict, which Reset still clears.
    ui.update(|state, tx| {
        tx.instant();
        let bindings = &mut state.settings.keybindings;
        bindings.insert("new_tab".into(), vec![one]);
    });
    ui.frame(1.0 / 120.0);
    assert!(find(&ui, "shortcut-reset-select_tab_1").is_some());
}

#[test]
fn a_refused_key_is_explained_in_the_row_that_is_listening() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-keyboard");
    state.shortcut_filter.text = "tab positions".into();
    state.toggle_recording(Shortcut::SelectTab(0));
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    ui.frame(0.0);
    for (press, expected) in [
        (plain(Key::Text("1".into())), "Hold "),
        (chord('c', false), "reserved for Copy"),
        (chord('w', false), "already used by close tab"),
    ] {
        ui.key(press);
        ui.frame(0.0);
        let [_, y, _, h] = find(&ui, "shortcut-select_tab_1").unwrap();
        let alerts: Vec<_> = ui
            .elements()
            .into_iter()
            .filter(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(expected)))
            .map(|e| e.rect)
            .collect();
        // Said once, inside the row.
        let [[_, top, _, height]] = alerts[..] else {
            panic!("{expected}: {alerts:?}");
        };
        assert!(top >= y && top + height <= y + h, "{expected}");
    }
    ui.key(plain(Key::Escape));
    ui.frame(0.0);
    assert_eq!(ui.state.shortcut_recorder.notice, None);
}

#[cfg(target_os = "macos")]
#[test]
fn option_still_types_and_an_alt_only_override_can_be_cleared_or_reset() {
    let mut state = AppState::new(None);
    state
        .settings
        .keybindings
        .insert("find".into(), vec![Chord::alt('1', false)]);
    state.claim_keybindings();
    let find = chord('f', false);
    let tx = Tx::default();
    assert_eq!(crate::shortcuts::shortcut(&find, &tx), Some(Shortcut::Find));
    let option = alt(Key::Text("¡".into()));
    assert_eq!(crate::shortcuts::chord_of(&option, Some('1')), None);
    state.clear_shortcut(Shortcut::Find);
    assert!(state.settings.keybindings["find"].is_empty());
    assert_eq!(crate::shortcuts::shortcut(&find, &tx), None);
    state.reset_shortcut(Shortcut::Find);
    assert!(!state.settings.keybindings.contains_key("find"));
    assert_eq!(crate::shortcuts::shortcut(&find, &tx), Some(Shortcut::Find));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn recording_shifted_alt_uses_the_layout_key() {
    let mut state = AppState::new(Some("elaris://settings/keyboard"));
    state.toggle_recording(Shortcut::NewTab);
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    ui.frame(0.0);
    let mut press = alt(Key::Text("!".into()));
    press.mods.shift = true;
    ui.key_with(press, elaris_ui::PhysicalKeyCode::Digit1, Some('1'));
    ui.frame(0.0);
    assert_eq!(
        ui.state.settings.keybindings["new_tab"],
        [Chord::alt('1', true)]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn alt_chords_record_run_and_leave_typing_alone() {
    let mut state = AppState::new(None);
    let press = alt(Key::Text("1".into()));
    assert_eq!(crate::shortcuts::shortcut(&press, &Tx::default()), None);
    state.toggle_recording(Shortcut::SelectTab(0));
    assert!(state.record_key(&press, None));
    assert_eq!(
        state.settings.keybindings["select_tab_1"],
        [Chord::alt('1', false)]
    );
    assert_eq!(
        crate::shortcuts::shortcut(&press, &Tx::default()),
        Some(Shortcut::SelectTab(0))
    );
    // AltGr reports the character it types and no Alt.
    for typed in ["1", "@", "€", "ł"] {
        let typed = plain(Key::Text(typed.into()));
        assert_eq!(crate::shortcuts::chord_of(&typed, Some('1')), None);
    }

    // A letter from another layout is kept as typed.
    for (typed, key) in [("ü", 'ü'), ("ı", 'ı'), ("и", 'и')] {
        state.toggle_recording(Shortcut::Find);
        assert!(state.record_key(&alt(Key::Text(typed.into())), None));
        assert_eq!(state.settings.keybindings["find"], [Chord::alt(key, false)]);
    }

    let mut shifted = alt(Key::Text("2".into()));
    shifted.mods.shift = true;
    assert_eq!(
        crate::shortcuts::chord_of(&shifted, Some('é')),
        Some(Chord::alt('é', true))
    );
    assert_eq!(crate::shortcuts::chord_of(&shifted, Some(' ')), None);

    // Back and forward in a page, the window menu and the window switcher stay as they are.
    state.toggle_recording(Shortcut::NewTab);
    for (key, reason) in [
        (Key::Left, "That key can’t be used."),
        (Key::Right, "That key can’t be used."),
        (Key::Function(4), "That key can’t be used."),
        (Key::Text(" ".into()), "That key can’t be used."),
        (Key::Tab, "Alt+Tab is reserved"),
    ] {
        assert!(state.record_key(&alt(key), None));
        let notice = state.shortcut_recorder.notice.clone().unwrap();
        assert!(notice.starts_with(reason), "{notice}");
    }
    assert!(!state.settings.keybindings.contains_key("new_tab"));
}

#[test]
fn backspace_removes_the_keys_and_reset_all_restores_them() {
    let mut state = AppState::new(None);
    state.toggle_recording(Shortcut::CopyAddress);
    assert!(state.record_key(&plain(Key::Backspace), None));
    assert!(state.settings.keybindings["copy_address"].is_empty());
    state.toggle_recording(Shortcut::NewTab);
    state.toggle_recording(Shortcut::NewTab);
    assert_eq!(state.shortcut_recorder.recording, None);

    state.reset_all_shortcuts();
    assert!(state.settings.keybindings.is_empty());
}

#[test]
fn the_form_adds_engines_and_removing_the_chosen_one_falls_back() {
    let mut state = AppState::new(None);
    state.search_engine_form.name.text = "Kagi".into();
    state.search_engine_form.url.text = "kagi.com/?q=%s".into();
    state.add_search_engine();
    assert!(state.search_engine_form.error.is_some());
    assert!(state.settings.custom_search_engines.is_empty());

    state.search_engine_form.url.text = "https://kagi.com/?q=%s".into();
    state.add_search_engine();
    assert_eq!(state.search_engine_form.error, None);
    assert!(state.search_engine_form.name.text.is_empty());
    assert_eq!(state.settings.custom_search_engines[0].key(), "kagi");

    state.set_search_engine(SearchEngine::Custom(0));
    state.remove_search_engine(0);
    assert!(state.settings.custom_search_engines.is_empty());
    assert_eq!(state.settings.search_engine, SearchEngine::default());
}

#[test]
fn a_keyword_draft_does_not_outlive_its_engine() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(None),
        crate::ui::view,
        (960.0, 640.0),
        elaris_ui::Env::new(false, 1.0),
    );
    let add = |state: &mut AppState, url: &str| {
        state
            .settings
            .add_custom_search_engine("Kagi", url, "k")
            .unwrap();
    };
    add(&mut runtime.state, "https://kagi.com/?q=%s");
    runtime.state.edit_search_keyword(SearchEngine::Custom(0));
    runtime.state.keyword_form.input.replace_text("draft");
    runtime.update(|state, tx| state.remove_search_engine_with_toast(0, tx));
    assert_eq!(runtime.state.keyword_form.engine, None);

    // Another window removes Kagi and adds another engine under its name while the draft is open.
    add(&mut runtime.state, "https://kagi.com/?q=%s");
    runtime.state.edit_search_keyword(SearchEngine::Custom(0));
    runtime.state.keyword_form.input.replace_text("draft");
    runtime.state.settings.remove_custom_search_engine(0);
    add(&mut runtime.state, "https://example.com/?q=%s");
    runtime.update(AppState::save_search_keyword);
    assert_eq!(runtime.state.keyword_form.engine, None);
    assert_eq!(
        runtime
            .state
            .settings
            .search_keyword(SearchEngine::Custom(0)),
        Some("k")
    );
}

/// Where the element with `key` is, if it is showing.
fn find(runtime: &elaris_ui::Runtime<AppState>, key: &str) -> Option<[f32; 4]> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .map(|element| element.rect)
}

#[test]
fn holding_a_conflicting_chord_does_not_confirm_reassignment() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-keyboard");
    state.toggle_recording(Shortcut::NewTab);
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.frame(0.0);
    runtime.key(chord('w', false));
    runtime.frame(0.0);
    assert!(runtime.state.shortcut_recorder.pending.is_some());
    runtime.repeat_key(chord('w', false));
    runtime.frame(0.0);
    assert!(runtime.state.settings.keybindings.is_empty());
    assert!(runtime.state.shortcut_recorder.pending.is_some());
    runtime.key(chord('w', false));
    runtime.frame(0.0);
    assert_eq!(
        runtime.state.settings.keybindings["new_tab"],
        [Chord::new('w', false, false)]
    );
}

#[test]
fn keyboard_settings_can_transfer_control_tab_and_restore_the_switcher() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-keyboard");
    state.shortcut_filter.text = "recent tabs".into();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
    runtime.frame(0.0);
    assert!(find(&runtime, "shortcut-keys-cycle_recent_tab").is_some());
    let [x, y, w, h] = find(&runtime, "shortcut-keys-cycle_recent_tab_back").unwrap();
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.0);
    let tab = || KeyEvent {
        key: Key::Tab,
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    };
    runtime.key(tab());
    runtime.frame(0.0);
    assert!(runtime.state.shortcut_recorder.pending.is_some());
    runtime.key(tab());
    runtime.frame(0.0);
    assert_eq!(
        crate::shortcuts::shortcut(&tab(), &Tx::default()),
        Some(Shortcut::CycleRecentTabBack)
    );
    assert!(runtime.state.tab_switcher.is_none());
    runtime.state.reset_shortcut(Shortcut::CycleRecentTabBack);
    assert_eq!(
        crate::shortcuts::shortcut(&tab(), &Tx::default()),
        Some(Shortcut::CycleRecentTab)
    );
}

#[test]
fn shortcut_rows_update_both_ends_of_a_pending_reassignment() {
    let state = AppState::new(Some("elaris://settings/keyboard"));
    let mut ui = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    let field = |ui: &elaris_ui::Runtime<AppState>, key: &str| {
        let item = ui
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap();
        (item.label.unwrap(), item.border_color)
    };
    let new = "shortcut-keys-new_tab";
    let close = "shortcut-keys-close_tab";
    ui.frame(0.0);
    let original = (field(&ui, new), field(&ui, close));
    ui.update(|state, tx| {
        tx.instant();
        state.toggle_recording(Shortcut::NewTab);
    });
    ui.frame(1.0 / 120.0);
    assert_eq!(field(&ui, new).0, "New tab: Press keys…");
    assert_eq!(field(&ui, close), original.1);
    ui.update(|state, tx| {
        tx.instant();
        assert!(state.record_key(&chord('w', false), None));
    });
    ui.frame(1.0 / 120.0);
    let pending = field(&ui, new);
    let owner = field(&ui, close);
    assert_eq!(pending.0, original.1.0.replace("Close tab:", "New tab:"));
    assert_eq!(pending.1, owner.1);
    assert_ne!(owner.1, original.1.1);
    ui.update(|state, tx| {
        tx.instant();
        state.stop_recording();
    });
    ui.frame(1.0 / 120.0);
    assert_eq!((field(&ui, new), field(&ui, close)), original);
}

#[test]
fn the_keyboard_page_records_a_chord_before_it_runs_as_a_shortcut() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-keyboard");
    let tabs = state.browser.tabs().len();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let [x, y, width, height] = find(&runtime, "shortcut-keys-new_tab").expect("New tab's keys");
    runtime.pointer_down(x + width / 2.0, y + height / 2.0);
    runtime.pointer_up(x + width / 2.0, y + height / 2.0);
    runtime.frame(0.0);
    assert_eq!(
        runtime.state.shortcut_recorder.recording,
        Some(Shortcut::NewTab)
    );

    // Command-W would close the tab. While recording it only shows the conflict with Close tab,
    // and a second press moves it to New Tab.
    runtime.key(chord('w', false));
    runtime.frame(0.0);
    assert_eq!(runtime.state.browser.tabs().len(), tabs);
    assert!(runtime.state.settings.keybindings.is_empty());
    assert!(runtime.state.shortcut_recorder.pending.is_some());
    runtime.key(chord('w', false));
    runtime.frame(0.0);
    assert_eq!(runtime.state.browser.tabs().len(), tabs);
    assert_eq!(
        runtime.state.settings.keybindings["new_tab"],
        [Chord::new('w', false, false)]
    );
    assert_eq!(runtime.state.shortcut_recorder.recording, None);
    assert!(find(&runtime, "shortcut-reset-new_tab").is_some());
}

#[test]
fn the_search_page_keeps_custom_engines_visible_while_adding_another() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-search");
    state
        .settings
        .add_custom_search_engine("Kagi", "https://kagi.com/?q=%s", "")
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(find(&runtime, "search-engine-url").is_none());
    let [x, y, w, h] = find(&runtime, "search-engine-toggle").unwrap();
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.0);
    runtime.frame(1.0);
    for key in [
        "search-keyword-edit-kagi",
        "search-engine-remove-kagi",
        "search-engine-url",
    ] {
        assert!(find(&runtime, key).is_some(), "{key}");
    }
    runtime.update(|_, tx| assert_eq!(tx.focused(), Some("search-engine-name")));
}

#[test]
fn the_search_page_edits_keywords_and_explains_a_refused_one() {
    let mut state = AppState::new(Some("elaris://settings"));
    state.show_settings_category("settings-search");
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 1400.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    let click = |runtime: &mut elaris_ui::Runtime<AppState>, key: &str| {
        let [x, y, width, height] = find(runtime, key).expect(key);
        runtime.pointer_down(x + width / 2.0, y + height / 2.0);
        runtime.pointer_up(x + width / 2.0, y + height / 2.0);
        runtime.frame(0.0);
    };
    let assert_focus = |runtime: &mut elaris_ui::Runtime<AppState>, key: &str| {
        runtime.update(|_, tx| assert_eq!(tx.focused(), Some(key)));
    };
    const EDIT: &str = "search-keyword-edit-google";
    const INPUT: &str = "search-keyword-input";
    click(&mut runtime, EDIT);
    assert_focus(&mut runtime, INPUT);
    assert_eq!(runtime.state.keyword_form.input.text, "@g");
    runtime.state.keyword_form.input.replace_text("@b");
    runtime.key(plain(Key::Enter));
    runtime.frame(0.0);
    assert_eq!(
        runtime.state.keyword_form.error.as_deref(),
        Some("The keyword @b is already used by Bing.")
    );
    assert_focus(&mut runtime, INPUT);
    click(&mut runtime, "search-keyword-save");
    assert_focus(&mut runtime, INPUT);

    runtime.state.keyword_form.input.replace_text("goo");
    click(&mut runtime, "search-keyword-save");
    assert_focus(&mut runtime, EDIT);
    assert_eq!(runtime.state.keyword_form.engine, None);
    assert_eq!(
        runtime.state.settings.engine_for_keyword("goo"),
        Some(SearchEngine::Google)
    );

    click(&mut runtime, EDIT);
    click(&mut runtime, "search-keyword-cancel");
    assert_focus(&mut runtime, EDIT);

    click(&mut runtime, EDIT);
    runtime.state.keyword_form.input.replace_text("g2");
    runtime.key(plain(Key::Enter));
    runtime.frame(0.0);
    assert_focus(&mut runtime, EDIT);
    assert_eq!(
        runtime.state.settings.engine_for_keyword("g2"),
        Some(SearchEngine::Google)
    );
}

#[test]
fn conflicting_config_keys_are_reported_on_their_rows() {
    let mut state = AppState::new(Some("elaris://settings"));
    let config = elaris_core::config::parse(
        "[keybindings]\nfind = \"mod+c\"\nnew_tab = \"mod+k\"\nreload = \"mod+k\"\n",
    )
    .unwrap();
    state.settings.keybindings = config.settings.keybindings;
    let conflicts = crate::shortcuts::conflicts(&state.settings.keybindings);
    let on = |shortcut| {
        conflicts
            .iter()
            .any(|conflict| conflict.shortcut == Some(shortcut))
    };
    assert!(on(Shortcut::Find));
    assert!(on(Shortcut::Reload));
    assert!(!on(Shortcut::NewTab));

    // The page still draws every row, conflicting ones included.
    state.show_settings_category("settings-keyboard");
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    assert!(find(&runtime, "shortcut-keys-find").is_some());
    assert!(find(&runtime, "shortcut-reset-find").is_some());
}

#[test]
fn the_hibernate_menu_letter_can_be_changed_and_cleared_independently() {
    let mut state = AppState::new(Some("example.com"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let active = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("https://other.example/").unwrap();
    let letter = |s: &str| plain(Key::Text(s.to_owned()));
    let press = |state: &mut AppState, s: &str| {
        crate::shortcuts::capture(state, &letter(s), &mut Tx::default())
    };
    state.toggle_recording(Shortcut::SleepTabMenu);
    state.record_key(&chord('s', false), None);
    assert!(state.shortcut_recorder.problem);
    state.record_key(&letter("j"), None);
    assert_eq!(
        state.settings.keybindings["hibernate_tab_menu"],
        [Chord::menu_letter('j')]
    );
    assert!(!press(&mut state, "j"));
    state.open_context_menu(Some(other), elaris_ui::PointerPress { x: 20., y: 20. });
    assert!(!press(&mut state, "z"));
    state.open_menu_submenu = Some(("sidebar-context-menu".to_owned(), 0));
    assert!(!press(&mut state, "j"));
    state.open_menu_submenu = None;
    assert!(press(&mut state, "j"));
    assert!(state.browser.tab(other).unwrap().engine.sleep_requested);
    assert_eq!(state.browser.active_tab().unwrap().id(), active);

    state.clear_shortcut(Shortcut::SleepTabMenu);
    state.open_context_menu(Some(active), elaris_ui::PointerPress { x: 20., y: 20. });
    assert!(!press(&mut state, "j"));
    assert!(!press(&mut state, "z"));
    state.reset_shortcut(Shortcut::SleepTabMenu);
    assert!(press(&mut state, "z"));
}
