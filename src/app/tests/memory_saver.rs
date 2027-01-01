// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, TabUpdate, Update, ViewCommand};
use crate::tab::{Tab, TabSection};
use elaris_memory_saver::AwakeReason;

/// A window with an engine, showing its first tab, with a second in the background.
fn window() -> (AppState, crate::engine::FakeEngine, crate::tab::TabId) {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let background = state.browser.open_tab("https://mail.example.org/").unwrap();
    (state, fake, background)
}

#[test]
fn kept_sites_are_added_from_what_names_them_and_keep_their_tabs_awake() {
    let (mut state, _fake, background) = window();
    state
        .memory_saver
        .site_input
        .replace_text("not a site".to_owned());
    state.add_keep_awake_site();
    assert!(state.memory_saver.site_error.is_some());
    assert!(state.settings.keep_awake_sites.is_empty());

    state
        .memory_saver
        .site_input
        .replace_text("https://www.Example.org/inbox".to_owned());
    state.add_keep_awake_site();
    assert_eq!(state.settings.keep_awake_sites, ["example.org"]);
    assert!(state.memory_saver.site_error.is_none());
    assert!(state.memory_saver.site_input.text.is_empty());
    let tab = state.browser.tab(background).unwrap();
    assert!(
        state
            .awake_reasons(tab)
            .contains(&AwakeReason::KeepAwakeSite)
    );

    state.remove_keep_awake_site("example.org");
    assert!(state.settings.keep_awake_sites.is_empty());
    let tab = state.browser.tab(background).unwrap();
    assert!(
        !state
            .awake_reasons(tab)
            .contains(&AwakeReason::KeepAwakeSite)
    );
}

#[test]
fn a_tab_says_why_it_stays_awake_from_elaris_and_ladybird() {
    let (mut state, _fake, background) = window();
    {
        let tab = state.browser.tab_mut(background).unwrap();
        tab.playing_audio = true;
        tab.set_section(TabSection::Favourite);
        tab.kept_awake = vec![AwakeReason::UnsavedEdits, AwakeReason::PlayingAudio];
    }
    let tab = state.browser.tab(background).unwrap();
    assert_eq!(
        state.awake_reasons(tab),
        [
            AwakeReason::PlayingAudio,
            AwakeReason::UnsavedEdits,
            AwakeReason::Favourite
        ]
    );
    state.browser.tab_mut(background).unwrap().asleep = true;
    let tab = state.browser.tab(background).unwrap();
    assert!(state.awake_reasons(tab).is_empty());
}

#[test]
fn a_tab_using_only_the_camera_does_not_claim_the_microphone() {
    use elaris_core::permissions::PermissionKind;
    let (mut state, _fake, background) = window();
    let tab = state.browser.tab_mut(background).unwrap();
    tab.permissions_in_use[PermissionKind::Camera.index()] = true;
    let tab = state.browser.tab(background).unwrap();
    assert_eq!(state.awake_reasons(tab), [AwakeReason::UsingCamera]);
}

#[test]
fn sleeping_the_active_tab_moves_to_its_neighbour_first() {
    let (mut state, fake, background) = window();
    let active = state.browser.active_tab().unwrap().id();
    fake.commands.try_iter().count();
    state.sleep_now(active);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
    assert!(
        fake.commands.try_iter().any(|command| command
            == Command::View(
                active,
                ViewCommand::Sleep {
                    memory_pressure: true,
                    force: true
                }
            )),
        "the tab left behind is asked to sleep"
    );
}

#[test]
fn sleeping_the_last_awake_tab_shows_no_tab_without_reopening_it() {
    let (mut state, fake, background) = window();
    state.browser.tab_mut(background).unwrap().asleep = true;
    let active = state.browser.active_tab().unwrap().id();
    fake.commands.try_iter().count();
    state.sleep_now(active);
    assert!(state.browser.active_tab().is_none());
    assert_eq!(state.browser.tabs().len(), 2);
    assert!(
        fake.commands.try_iter().any(|command| command
            == Command::View(
                active,
                ViewCommand::Sleep {
                    memory_pressure: true,
                    force: true
                }
            )),
        "the tab left behind is asked to sleep"
    );

    // Once Ladybird keeps its state, the tab sleeps and nothing wakes it back up.
    fake.updates
        .send(Update::Tab(
            active,
            TabUpdate::Slept {
                kept: true,
                blockers: 0,
            },
        ))
        .unwrap();
    state.browser.poll();
    fake.updates
        .send(Update::SleepClosed(active, Some(0)))
        .unwrap();
    state.browser.poll();
    assert!(state.browser.tab(active).unwrap().asleep);
    assert!(state.browser.active_tab().is_none());
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(
        sent.contains(&Command::CloseForSleep(active)),
        "its view closes: {sent:?}"
    );
    assert!(
        !sent.iter().any(|command| matches!(
            command,
            Command::Open(id, ..) if *id == active
        )),
        "nothing reopens it: {sent:?}"
    );
}

#[test]
fn sleeping_a_split_tab_puts_the_split_away_until_one_of_its_tabs_is_shown() {
    let (mut state, fake, background) = window();
    let first = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("https://other.example/").unwrap();
    state.browser.place_split(first, 0);
    state.browser.place_split(background, 1);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
    fake.commands.try_iter().count();

    state.sleep_now(background);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(other));
    assert!(state.browser.split.is_none());
    assert_eq!(state.browser.parked_splits.len(), 1);
    state.activate(first);
    assert_eq!(
        state.browser.visible_tabs(),
        [Some(first), Some(background)]
    );
    assert!(
        fake.commands.try_iter().any(|command| command
            == Command::View(
                background,
                ViewCommand::Sleep {
                    memory_pressure: true,
                    force: true
                }
            )),
        "the tab left behind is asked to sleep"
    );
}

#[test]
fn sleeping_the_last_awake_split_puts_it_away_behind_the_blank_page() {
    let (mut state, fake, background) = window();
    let first = state.browser.active_tab().unwrap().id();
    state.browser.place_split(first, 0);
    state.browser.place_split(background, 1);
    state.activate(first);
    fake.commands.try_iter().count();

    state.sleep_now(background);
    assert_eq!(state.browser.active_tab().map(Tab::id), None);
    assert!(state.browser.split.is_none());
    assert_eq!(state.browser.parked_splits.len(), 1);
    assert!(
        fake.commands.try_iter().any(|command| command
            == Command::View(
                background,
                ViewCommand::Sleep {
                    memory_pressure: true,
                    force: true
                }
            )),
        "the tab left behind is asked to sleep"
    );
}

#[test]
fn sleeping_the_only_tab_of_an_unfinished_split_moves_to_its_neighbour() {
    let (mut state, fake, background) = window();
    let first = state.browser.active_tab().unwrap().id();
    state.browser.begin_split(first, 1);
    assert_eq!(state.browser.visible_tabs(), [None, Some(first)]);
    fake.commands.try_iter().count();

    state.sleep_now(first);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
    assert!(state.browser.split.is_none());
    assert!(
        fake.commands.try_iter().any(|command| command
            == Command::View(
                first,
                ViewCommand::Sleep {
                    memory_pressure: true,
                    force: true
                }
            )),
        "the tab left behind is asked to sleep"
    );
}

#[test]
fn sleeping_a_busy_tab_now_moves_off_it_and_sleeps_it_anyway() {
    let (mut state, fake, background) = window();
    let active = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(active).unwrap().playing_audio = true;
    fake.commands.try_iter().count();
    state.sleep_now(active);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
    assert!(fake.commands.try_iter().any(|command| command
        == Command::View(
            active,
            ViewCommand::Sleep {
                memory_pressure: true,
                force: true
            }
        )));
}

#[test]
fn sleeping_a_loaded_page_now_lets_it_ask_to_stay_first() {
    let (mut state, fake, background) = window();
    let active = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(active).unwrap().engine.pending_load = None;
    fake.commands.try_iter().count();
    state.sleep_now(active);
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(active));
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(sent.contains(&Command::PreflightClose(active)), "{sent:?}");
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::View(_, ViewCommand::Sleep { .. }))),
        "nothing sleeps before the page agrees: {sent:?}"
    );

    fake.updates
        .send(Update::CloseDecision(active, true))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());
    assert_eq!(state.browser.active_tab().map(Tab::id), Some(background));
    assert!(fake.commands.try_iter().any(|command| command
        == Command::View(
            active,
            ViewCommand::Sleep {
                memory_pressure: true,
                force: true
            }
        )));
}

#[test]
fn a_second_sleep_request_for_the_tab_being_asked_is_dropped() {
    let (mut state, fake, _) = window();
    let active = state.browser.active_tab().unwrap().id();
    state.browser.tab_mut(active).unwrap().engine.pending_load = None;
    fake.commands.try_iter().count();

    state.sleep_now(active);
    state.sleep_now(active);
    fake.updates
        .send(Update::CloseDecision(active, false))
        .unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, &mut Tx::default());

    assert_eq!(
        fake.commands
            .try_iter()
            .filter(|command| *command == Command::PreflightClose(active))
            .count(),
        1,
        "choosing Stay does not ask again"
    );
}

#[test]
fn private_mini_and_internal_tabs_do_not_sleep_now() {
    let (mut state, fake, background) = window();
    fake.commands.try_iter().count();

    // Asking twice, or for a tab Ladybird has not answered about, asks once.
    state.sleep_now(background);
    state.sleep_now(background);
    assert_eq!(
        fake.commands
            .try_iter()
            .filter(|command| matches!(
                command,
                Command::View(id, ViewCommand::Sleep { .. }) if *id == background
            ))
            .count(),
        1
    );

    // Private and mini windows keep every tab loaded.
    state.browser.private = true;
    let other = state.browser.open_tab("https://example.net/").unwrap();
    fake.commands.try_iter().count();
    state.sleep_now(other);
    assert!(fake.commands.try_iter().next().is_none());
    state.browser.private = false;
    state.mini = true;
    state.sleep_now(other);
    assert!(fake.commands.try_iter().next().is_none());
    state.mini = false;

    // Internal pages never sleep.
    let settings = state.browser.open_tab("elaris://settings").unwrap();
    state.sleep_now(settings);
    assert!(!state.browser.tab(settings).unwrap().engine.sleep_requested);
    assert!(fake.commands.try_iter().next().is_none());

    // Without an engine there is nothing to ask, so the tab stays put.
    let mut engineless = AppState::new(Some("https://example.com/"));
    let only = engineless.browser.active_tab().unwrap().id();
    engineless.sleep_now(only);
    assert_eq!(engineless.browser.active_tab().map(Tab::id), Some(only));
}

#[test]
fn the_memory_a_sleeping_tab_held_counts_as_freed() {
    let (mut state, fake, background) = window();
    let (bytes, tabs) = crate::app::memory_saver_freed();
    state.sleep_now(background);
    fake.updates
        .send(Update::Tab(
            background,
            TabUpdate::Slept {
                kept: true,
                blockers: 0,
            },
        ))
        .unwrap();
    state.browser.poll();
    let memory = state.browser.engine().unwrap().tab_memory();
    memory.record([(background.raw(), 300)].into());
    let mut closed = Update::SleepClosed(background, Some(0));
    memory.reported(&mut closed);
    fake.updates.send(closed).unwrap();
    // Another window refreshes Task Manager before this one polls the close.
    memory.reported(&mut Update::Processes(TabId::next(), Ok(Vec::new())));
    let polled = state.browser.poll();
    assert_eq!(polled.slept, [300]);
    crate::app::memory_saver::note_tab_memory(&polled);
    let (freed_bytes, freed_tabs) = crate::app::memory_saver_freed();
    assert!(freed_bytes >= bytes + 300);
    assert!(freed_tabs > tabs);
}

#[test]
fn memory_saver_shares_one_measurement_only_for_sleep_candidates() {
    let (engine, fake) = crate::engine::Engine::fake();
    let mut windows: Vec<_> = (0..4)
        .map(|_| {
            let mut state = AppState::new(Some("https://active.example/"));
            state.browser.connect(engine.clone());
            state
        })
        .collect();
    let requests = |windows: &mut [AppState]| {
        fake.commands.try_iter().count();
        for state in windows {
            state.memory_saver.check_now();
            state.poll_memory_saver(&mut Tx::default());
        }
        fake.commands.try_iter().count()
    };
    let active = requests(&mut windows);
    for state in &mut windows {
        let id = state.browser.open_tab("https://idle.example/").unwrap();
        let tab = state.browser.tab_mut(id).unwrap();
        tab.engine.pending_load = None;
        tab.loading = false;
        tab.playing_audio = true;
    }
    let playing = requests(&mut windows);
    for state in &mut windows {
        let id = state.browser.tabs().last().unwrap().id();
        state.browser.tab_mut(id).unwrap().playing_audio = false;
    }
    let idle = requests(&mut windows);
    assert_eq!((active, playing, idle), (0, 0, 1));
}
