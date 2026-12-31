// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{TabUpdate, Update};
use crate::tab::TabSection;
use elaris::engine_api::{FileDragStage, MouseEvent, MouseKind, PinchEvent};
use elaris_ui::{GesturePhase, Key as RuneKey, KeyEvent, MagnifyEvent, Mods, PointerButton};
use std::time::{Duration, Instant};

#[test]
fn sidebar_player_prefers_playing_tabs_and_excludes_visible_panes() {
    let (mut browser, _fake) = ready();
    let [music, radio, notes] =
        ["music.test", "radio.test", "notes.test"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(notes);
    for (id, playing) in [(music, true), (radio, false)] {
        browser
            .tab_mut(id)
            .unwrap()
            .update(TabUpdate::Playback(Some(elaris::engine_api::Playback {
                artist: "Someone".into(),
                playing,
                ..Default::default()
            })));
    }
    let source = |browser: &Browser| browser.background_player().map(|(tab, _)| tab.id());
    assert_eq!(source(&browser), Some(music));
    browser.begin_split(notes, 0);
    browser.place_split(music, 1);
    browser.activate_tab(notes);
    assert_eq!(source(&browser), Some(radio));
    browser.close_tab(radio);
    assert_eq!(source(&browser), None);
    browser.activate_tab(music);
    assert_eq!(source(&browser), None);
}

/// Reports `steps` from a background tab, and says after each whether it has a player.
fn listed_players(steps: impl IntoIterator<Item = elaris::engine_api::Playback>) -> Vec<bool> {
    let (mut browser, _fake) = ready();
    let tab = browser.open_tab("sound.test").unwrap();
    let active = browser.open_tab("notes.test").unwrap();
    browser.activate_tab(active);
    let mut listed = |playback| {
        let update = TabUpdate::Playback(Some(playback));
        browser.tab_mut(tab).unwrap().update(update);
        browser.background_player().is_some()
    };
    steps.into_iter().map(&mut listed).collect()
}

/// What Ladybird reports for a page that names no artist and no other tracks.
fn sound(playing: bool, duration: Option<f64>) -> elaris::engine_api::Playback {
    elaris::engine_api::Playback {
        title: "(1) Chat".into(),
        playing,
        elapsed: duration.map(|_| 0.0),
        duration,
        ..Default::default()
    }
}

#[test]
fn a_short_sound_never_gets_a_player() {
    // A ringtone, up to where the page drops it.
    let ringtone = [(true, Some(5.4)), (false, Some(5.4)), (false, None)];
    // One whose length is unknown until it has downloaded.
    let streamed = [(true, None), (true, Some(1.2)), (false, Some(1.2))];
    for steps in [ringtone, streamed] {
        let steps = steps.map(|(playing, duration)| sound(playing, duration));
        assert_eq!(listed_players(steps), [false; 3]);
    }
}

#[test]
fn media_gets_a_player_at_once_and_keeps_it_while_paused() {
    let track = |playing| elaris::engine_api::Playback {
        next: true,
        ..sound(playing, Some(3.0))
    };
    let artist = |playing| elaris::engine_api::Playback {
        artist: "Someone".into(),
        ..sound(playing, None)
    };
    let long = |playing| sound(playing, Some(120.0));
    for steps in [
        [track(true), track(false)],
        [artist(true), artist(false)],
        [long(true), long(false)],
        // A second sound on the page leaves the position unknown.
        [long(true), sound(false, None)],
    ] {
        assert_eq!(listed_players(steps), [true; 2]);
    }
}

#[test]
fn a_live_stream_gets_a_player_once_it_plays_on() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("radio.test").unwrap();
    let active = browser.open_tab("notes.test").unwrap();
    browser.activate_tab(active);
    let report = |browser: &mut Browser, playback| {
        fake.updates
            .send(Update::Tab(tab, TabUpdate::Playback(playback)))
            .unwrap();
        browser.poll();
    };
    let deadline = |browser: &Browser| browser.tab(tab).unwrap().player_deadline().unwrap();

    // Playing again starts the wait over.
    report(&mut browser, Some(sound(true, None)));
    let due = deadline(&browser);
    let wait = Duration::from_secs(6);
    assert_eq!(browser.poll_players(due - wait, 1.0), (false, Some(wait)));
    assert_eq!(browser.poll_players(due - wait, 1.1), (false, None));
    report(&mut browser, Some(sound(false, None)));
    assert_eq!(browser.poll_players(due, 7.0), (false, None));
    report(&mut browser, Some(sound(true, None)));
    let due = deadline(&browser);
    assert_eq!(browser.poll_players(due - wait, 8.0), (false, Some(wait)));
    let early = Duration::from_millis(2);
    assert_eq!(
        browser.poll_players(due - early, 14.0),
        (false, Some(early))
    );
    assert!(browser.background_player().is_none());

    assert_eq!(browser.poll_players(due, 14.002), (true, None));
    assert!(browser.background_player().is_some());
    report(&mut browser, Some(sound(false, None)));
    assert!(browser.background_player().is_some());

    // The next page starts afresh.
    report(&mut browser, None);
    report(&mut browser, Some(sound(true, None)));
    assert!(browser.background_player().is_none());
}

/// Reports `on_screen` from a tab in view, leaves it, then reports `after`. Says whether the tab
/// has a player on leaving and after each later report.
fn players_after_leaving(
    on_screen: &[elaris::engine_api::Playback],
    after: &[elaris::engine_api::Playback],
) -> Vec<bool> {
    let (mut browser, _fake) = ready();
    let notes = browser.open_tab("notes.test").unwrap();
    let tab = browser.open_tab("sound.test").unwrap();
    browser.activate_tab(tab);
    let report = |browser: &mut Browser, playback: &elaris::engine_api::Playback| {
        let update = TabUpdate::Playback(Some(playback.clone()));
        browser.tab_mut(tab).unwrap().update(update);
        browser.poll_players(Instant::now(), 0.0);
    };
    for playback in on_screen {
        report(&mut browser, playback);
        assert!(browser.background_player().is_none());
    }
    browser.activate_tab(notes);
    browser.poll_players(Instant::now(), 0.0);
    let mut listed = vec![browser.background_player().is_some()];
    for playback in after {
        report(&mut browser, playback);
        listed.push(browser.background_player().is_some());
    }
    listed
}

/// A sound without labels, `elapsed` seconds into its 5.4.
fn clip(playing: bool, elapsed: f64) -> elaris::engine_api::Playback {
    elaris::engine_api::Playback {
        elapsed: Some(elapsed),
        ..sound(playing, Some(5.4))
    }
}

#[test]
fn a_clip_gets_a_player_only_if_it_played_before_the_new_tab_opened() {
    for play_first in [true, false] {
        let (mut browser, fake) = ready();
        let tab = browser.open_tab("clip.test").unwrap();
        browser.activate_tab(tab);
        let play = Update::Tab(tab, TabUpdate::Playback(Some(clip(true, 1.0))));
        let open = Update::NewTab(tab, "https://notes.test/".into(), 1, true);
        let batch = if play_first {
            [play, open]
        } else {
            [open, play]
        };
        for update in batch {
            fake.updates.send(update).unwrap();
        }
        browser.poll();
        browser.poll_players(Instant::now(), 0.0);
        assert_ne!(browser.active_tab().unwrap().id(), tab);
        assert_eq!(browser.background_player().is_some(), play_first);
    }
}

#[test]
fn a_clip_paused_in_the_same_batch_keeps_its_player_after_leaving_a_split() {
    let (mut browser, fake) = ready();
    let [notes, tab, other] =
        ["notes.test", "clip.test", "other.test"].map(|url| browser.open_tab(url).unwrap());
    browser.begin_split(notes, 0);
    browser.place_split(tab, 1);
    browser.activate_tab(notes);
    for playback in [clip(true, 1.0), clip(false, 2.0)] {
        fake.updates
            .send(Update::Tab(tab, TabUpdate::Playback(Some(playback))))
            .unwrap();
    }
    browser.poll();
    browser.poll_players(Instant::now(), 0.0);
    browser.activate_tab(other);
    let (player, playback) = browser.background_player().unwrap();
    assert_eq!(player.id(), tab);
    assert!(!playback.playing);
}

#[test]
fn a_clip_left_on_screen_keeps_its_player_until_it_ends() {
    let steps = [clip(true, 3.0), clip(false, 3.0), clip(true, 3.0)];
    let listed = players_after_leaving(&[clip(true, 1.0)], &steps);
    assert_eq!(listed, [true; 4], "playing, paused partway and playing on");
    for end in [clip(false, 5.4), sound(false, None)] {
        let listed = players_after_leaving(&[clip(true, 1.0)], &[end, clip(true, 0.0)]);
        assert_eq!(
            listed,
            [true, false, false],
            "gone, and not back for the next"
        );
    }
    let listed = players_after_leaving(&[clip(true, 1.0), clip(false, 5.4)], &[]);
    assert_eq!(listed, [false], "ended before the tab was left");
    // Its length arrives once it has downloaded.
    let listed = players_after_leaving(&[sound(true, None)], &[clip(true, 1.0), clip(false, 5.4)]);
    assert_eq!(listed, [true, true, false]);
    let listed = players_after_leaving(
        &[sound(true, None)],
        &[sound(false, None), clip(false, 1.0)],
    );
    assert_eq!(listed, [true; 3], "its length arrives while paused");
}

#[test]
fn a_second_sound_does_not_take_over_the_first_ones_player() {
    // Paused partway, with another sound starting beside it.
    let listed = players_after_leaving(&[clip(true, 1.0)], &[clip(false, 2.0), sound(true, None)]);
    assert_eq!(listed, [true, true, false]);
    // One that started on screen before Ladybird let go of the last goes when it stops.
    let second = [clip(true, 0.0), sound(false, None), sound(true, None)];
    let listed = players_after_leaving(&second, &[sound(true, None), sound(false, None)]);
    assert_eq!(listed, [true, true, false]);
}

#[test]
fn a_live_stream_left_on_screen_has_a_player_at_once() {
    let steps = [sound(false, None), sound(true, None)];
    assert_eq!(
        players_after_leaving(&[sound(true, None)], &steps),
        [true; 3]
    );
    // A ring after the page dropped the stream is something else.
    let listed =
        players_after_leaving(&[sound(true, None)], &[sound(false, None), clip(true, 0.0)]);
    assert_eq!(listed, [true, true, false]);
}

#[test]
fn media_in_a_split_pane_counts_as_on_screen() {
    let (mut browser, _fake) = ready();
    let [notes, clip_tab, other] =
        ["notes.test", "clip.test", "other.test"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(notes);
    browser.begin_split(notes, 0);
    browser.place_split(clip_tab, 1);
    browser.activate_tab(notes);
    let update = TabUpdate::Playback(Some(clip(true, 1.0)));
    browser.tab_mut(clip_tab).unwrap().update(update);
    browser.poll_players(Instant::now(), 0.0);
    assert!(browser.background_player().is_none());
    browser.activate_tab(other);
    assert!(browser.background_player().is_some());
}

#[test]
fn a_pending_player_follows_its_tab_between_windows() {
    let (mut source, fake) = ready();
    let mut target = Browser::default();
    target.connect(source.engine.clone().unwrap());
    let tab = source.open_tab("radio.test").unwrap();
    let active = source.open_tab("notes.test").unwrap();
    source.activate_tab(active);
    let update = TabUpdate::Playback(Some(sound(true, None)));
    fake.updates.send(Update::Tab(tab, update)).unwrap();
    source.poll();
    let due = source.tab(tab).unwrap().player_deadline().unwrap();
    let wait = Duration::from_secs(3);
    assert_eq!(source.poll_players(due - wait, 20.0), (false, Some(wait)));
    source
        .hand_over_tab(&mut target, tab, TabSection::Regular, 0)
        .unwrap();
    assert_eq!(target.poll_players(due - wait, 1.0), (false, Some(wait)));
    assert!(target.tab(tab).unwrap().player().is_none());
    assert_eq!(source.poll_players(due, 23.0), (false, None));
    assert_eq!(target.poll_players(due, 4.0), (true, None));
    assert!(target.tab(tab).unwrap().player().is_some());
}

#[test]
fn closing_the_active_tab_activates_its_neighbour() {
    let (mut browser, _fake) = ready();
    let [a, b, c] = ["a.com", "b.com", "c.com"].map(|a| browser.open_tab(a).unwrap());
    browser.activate_tab(b);

    // An inactive tab closes without changing which one is active.
    browser.close_tab(a);
    assert_eq!(browser.active_tab().map(Tab::id), Some(b));

    // The active one hands over to the tab after it, or before it when it was last.
    browser.close_tab(b);
    assert_eq!(browser.active_tab().map(Tab::id), Some(c));
    let d = browser.open_tab("d.com").unwrap();
    browser.activate_tab(d);
    browser.close_tab(d);
    assert_eq!(browser.active_tab().map(Tab::id), Some(c));
    browser.close_tab(c);
    assert!(browser.active_tab().is_none());
}

#[test]
fn closing_a_tab_still_opens_a_deferred_regular_neighbour() {
    let (mut browser, _fake) = ready();
    let current = browser.open_tab("current.example").unwrap();
    let regular = browser.restore_tab("saved.example", "Saved", true).unwrap();
    browser.close_tab(current);
    assert_eq!(browser.active_tab().map(Tab::id), Some(regular));
    assert!(browser.tab(regular).unwrap().engine.opened);
}

#[test]
fn finds_the_tab_beside_another_wrapping_around() {
    let (mut browser, _fake) = ready();
    let [a, b, c] = ["a.com", "b.com", "c.com"].map(|a| browser.open_tab(a).unwrap());
    assert_eq!(browser.tab_beside(a, 1), Some(b));
    assert_eq!(browser.tab_beside(c, 1), Some(a));
    assert_eq!(browser.tab_beside(a, -1), Some(c));
    browser.close_tab(b);
    assert_eq!(browser.tab_beside(b, 1), None);
}

#[test]
fn file_drags_reach_only_the_visible_page_in_device_pixels() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let hidden = browser.open_tab("example.org").unwrap();
    browser.poll();
    sent(&fake);

    browser.note_scale(2.0, 1.0);
    let paths = vec![std::path::PathBuf::from("/tmp/a.png")];
    browser.file_drag_page(
        hidden,
        FileDragStage::Start,
        [1.0, 2.0],
        Mods::default(),
        paths.clone(),
    );
    browser.file_drag_page(
        first,
        FileDragStage::Start,
        [1.0, 2.0],
        Mods::default(),
        paths.clone(),
    );
    let sent = sent(&fake);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(matches!(
        &sent[0],
        Command::View(id, ViewCommand::FileDrag { stage: FileDragStage::Start, point: [2, 4], paths: sent_paths, .. })
            if *id == first && *sent_paths == paths
    ));
}

#[test]
fn input_goes_only_to_the_active_tab_in_device_pixels() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    browser.open_tab("example.org").unwrap();
    browser.poll();
    sent(&fake);

    browser.note_scale(2.0, 1.0);
    browser.drag_pointer(
        MouseKind::Down,
        [1.0, 2.0],
        PointerButton::Primary,
        Mods::default(),
        1,
    );
    let enter = KeyEvent {
        key: RuneKey::Enter,
        mods: Mods::default(),
    };
    assert!(browser.key(&enter, true, false, None));
    assert!(browser.key(&enter, false, false, None));
    let shortcut = KeyEvent {
        key: RuneKey::Command('q'),
        mods: Mods::default(),
    };
    assert!(!browser.key(&shortcut, true, false, None));
    let sent = sent(&fake);
    assert_eq!(sent.len(), 3);
    assert!(matches!(
        sent[0],
        Command::View(id, ViewCommand::Mouse(MouseEvent { x: 2, y: 4, .. })) if id == first
    ));
    assert!(
        sent[1..]
            .iter()
            .all(|c| matches!(c, Command::View(id, ViewCommand::Key(_)) if *id == first))
    );
}

#[test]
fn mouse_side_buttons_reach_the_page_for_ladybird_to_traverse() {
    use elaris::engine_api::button;

    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    sent(&fake);

    for (side, bit) in [
        (PointerButton::Back, button::BACKWARD),
        (PointerButton::Forward, button::FORWARD),
    ] {
        for kind in [MouseKind::Down, MouseKind::Up] {
            browser.drag_pointer(kind, [1.0, 2.0], side, Mods::default(), 1);
        }
        let sent = sent(&fake);
        let [
            Command::View(down_tab, ViewCommand::Mouse(down)),
            Command::View(up_tab, ViewCommand::Mouse(up)),
        ] = sent.as_slice()
        else {
            panic!("{side:?} sent {sent:?}");
        };
        assert_eq!((*down_tab, *up_tab), (tab, tab));
        assert_eq!(
            (down.kind, down.button, down.buttons),
            (MouseKind::Down, bit, bit)
        );
        assert_eq!((up.kind, up.button, up.buttons), (MouseKind::Up, bit, 0));
    }
}

#[test]
fn moves_tabs_in_both_directions_without_replacing_their_pages() {
    let (mut browser, fake) = connected();
    let [a, b, c, d] = ["a.example", "b.example", "c.example", "d.example"]
        .map(|address| browser.open_tab(address).unwrap());
    browser.activate_tab(c);
    let surfaces = [a, b, c, d].map(|id| (id, surface(&browser, id)));
    sent(&fake);

    browser.move_tab(d, 0).unwrap();
    assert_eq!(
        browser.tabs().iter().map(Tab::id).collect::<Vec<_>>(),
        [d, a, b, c]
    );
    browser.move_tab(d, 3).unwrap();
    assert_eq!(
        browser.tabs().iter().map(Tab::id).collect::<Vec<_>>(),
        [a, b, c, d]
    );
    browser.move_tab(a, 3).unwrap();
    assert_eq!(
        browser.tabs().iter().map(Tab::id).collect::<Vec<_>>(),
        [b, c, d, a]
    );
    browser.move_tab(a, 3).unwrap();

    assert_eq!(browser.active_tab().map(Tab::id), Some(c));
    for (id, old_surface) in surfaces {
        assert_eq!(surface(&browser, id), old_surface);
    }
    assert!(
        sent(&fake).is_empty(),
        "reordering sends no engine commands"
    );
    assert_eq!(browser.tab_beside(c, 1), Some(d));
    assert_eq!(browser.tab_beside(c, -1), Some(b));
}

#[test]
fn private_windows_keep_no_favourites_or_pinned_tabs() {
    let mut browser = Browser {
        private: true,
        ..Default::default()
    };
    let tab = browser.open_tab("a.example").unwrap();
    for section in [TabSection::Favourite, TabSection::Pinned] {
        assert_eq!(
            browser.move_tab_to(tab, section, 0),
            Err(Error::PrivateSection)
        );
    }
    assert_eq!(
        browser.tab(tab).map(Tab::section),
        Some(TabSection::Regular)
    );
}

#[test]
fn tab_ids_are_never_reused() {
    let (mut browser, _fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    browser.close_tab(first);
    let second = browser.open_tab("example.com").unwrap();
    assert_ne!(first, second);
    assert!(browser.tab(first).is_none());
    browser.activate_tab(first);
    assert_eq!(browser.active_tab().map(Tab::id), Some(second));
}

#[test]
fn updates_reach_only_their_own_tab_and_never_a_closed_one() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    let send = |id, update| fake.updates.send(Update::Tab(id, update)).unwrap();
    send(first, TabUpdate::Title("First".into()));
    send(second, TabUpdate::Title("Second".into()));
    send(second, TabUpdate::Loading(true));
    assert!(browser.poll().changed);
    assert_eq!(browser.tab(first).unwrap().title, "First");
    assert!(!browser.tab(first).unwrap().loading);
    assert_eq!(browser.tab(second).unwrap().title, "Second");
    assert!(browser.tab(second).unwrap().loading);

    browser.close_tab(second);
    send(second, TabUpdate::Title("Late".into()));
    assert!(!browser.poll().changed);
    assert_eq!(browser.tab(first).unwrap().title, "First");
}

#[test]
fn trackpad_pinches_zoom_the_page_and_ctrl_wheel_stays_a_wheel() {
    let (mut browser, fake) = ready();
    let id = browser.open_tab("example.com").unwrap();
    browser.poll();
    sent(&fake);

    browser.note_scale(2.0, 1.0);
    for (delta, phase) in [
        (0.0, GesturePhase::Began),
        (0.1, GesturePhase::Moved),
        (0.2, GesturePhase::Moved),
        (0.0, GesturePhase::Ended),
    ] {
        let pinch = MagnifyEvent::new(delta).at(3.0, 4.0).phase(phase);
        browser.pinch_page(id, pinch, Mods::default());
    }
    let mut wheel = MagnifyEvent::new(0.5);
    wheel.wheel = true;
    browser.pinch_page(id, wheel, Mods::default());

    let sent = sent(&fake);
    let continues: Vec<_> = sent
        .iter()
        .filter_map(|command| match command {
            Command::View(
                to,
                ViewCommand::Pinch(PinchEvent {
                    x: 6,
                    y: 8,
                    continues,
                    ..
                }),
            ) if *to == id => Some(*continues),
            _ => None,
        })
        .collect();
    assert_eq!(continues, [false, true]);
    assert!(sent.iter().any(|command| matches!(
        command,
        Command::View(_, ViewCommand::Mouse(MouseEvent { kind: MouseKind::Wheel, wheel, .. }))
            if wheel.1 < 0.0
    )));
}

/// Ctrl + wheel zooms the page a step per notch, as Ctrl + and Ctrl - do, in both directions and
/// for a precise scroll once it has moved a notch's worth.
#[test]
fn ctrl_wheel_notches_become_page_zoom_steps() {
    let (mut browser, _fake) = ready();
    // Line notches arrive as `1.2^ticks - 1` with their ticks.
    let notch = |ticks: f32| {
        MagnifyEvent::new(1.2_f32.powf(ticks) - 1.0)
            .wheel(true)
            .ticks(ticks)
    };
    // A precise scroll arrives as `dy / 200`.
    let precise = |dy: f32| MagnifyEvent::new(dy / 200.0).wheel(true);
    assert_eq!(browser.wheel_zoom_step(notch(1.0)), Some(10));
    assert_eq!(browser.wheel_zoom_step(notch(-1.0)), Some(-10));
    assert_eq!(browser.wheel_zoom_step(notch(2.0)), Some(20));

    // 80 precise points are two notches, however the scroll is split up.
    assert_eq!(browser.wheel_zoom_step(precise(80.0)), Some(20));
    let steps: Vec<_> = (0..8)
        .map(|_| browser.wheel_zoom_step(precise(10.0)))
        .collect();
    assert_eq!(
        steps,
        [None, None, None, Some(10), None, None, None, Some(10)]
    );

    // Turning back drops what the other direction had gathered.
    assert_eq!(browser.wheel_zoom_step(precise(10.0)), None);
    assert_eq!(browser.wheel_zoom_step(notch(-1.0)), Some(-10));

    // So does switching tabs: half a notch on one tab does not finish a step on the next.
    let first = browser.open_tab("first.example").expect("tab");
    let other = browser.open_tab("other.example").expect("tab");
    browser.activate_tab(first);
    assert_eq!(browser.wheel_zoom_step(precise(20.0)), None);
    browser.activate_tab(other);
    assert_eq!(browser.wheel_zoom_step(precise(20.0)), None);
}

#[test]
fn a_menu_link_opens_beside_its_page_and_never_replaces_it_in_a_full_split() {
    let (mut browser, fake) = ready();
    let [a, b] = ["a.example", "b.example"].map(|address| browser.open_tab(address).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    sent(&fake);

    // A full two-pane split keeps the page and replaces its neighbour.
    let link = browser
        .split_context_link(a, "https://link.example/".into(), 3)
        .unwrap();
    let panes = browser.split.unwrap();
    assert_eq!(panes.panes(), [Some(a), Some(link)]);
    let sent = sent(&fake);
    assert!(sent.contains(&view(a, ViewCommand::PrepareContext(3))));
    assert!(sent.contains(&view(
        link,
        ViewCommand::LoadPrepared {
            source: a,
            request: 3
        }
    )));

    // From the right-hand pane, the link takes the left one.
    let other = browser
        .split_context_link(link, "https://other.example/".into(), 4)
        .unwrap();
    assert_eq!(browser.split.unwrap().panes(), [Some(other), Some(link)]);
}

#[test]
fn a_menu_link_from_a_page_outside_the_split_starts_a_split_of_its_own() {
    let (mut browser, fake) = ready();
    let [a, b, c] =
        ["a.example", "b.example", "c.example"].map(|address| browser.open_tab(address).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    browser.activate_tab(c);
    sent(&fake);

    let link = browser
        .split_context_link(c, "https://link.example/".into(), 5)
        .unwrap();
    assert_eq!(browser.split.unwrap().panes(), [Some(c), Some(link)]);
}

#[test]
fn a_menu_link_never_opens_a_native_page_in_split_view() {
    let (mut browser, fake) = ready();
    let page = browser.open_tab("a.example").unwrap();
    let settings = browser.open_tab("elaris://settings").unwrap();
    sent(&fake);

    assert_eq!(
        browser.split_context_link(page, "elaris://settings".into(), 6),
        None
    );
    assert_eq!(
        browser.split_context_link(settings, "https://link.example/".into(), 7),
        None
    );
    assert!(browser.split.is_none());
    assert!(sent(&fake).is_empty());
}

#[test]
fn switching_tabs_leaves_page_fullscreen_before_the_engine_replies() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    fake.updates
        .send(Update::Tab(first, TabUpdate::WebFullscreen(true)))
        .unwrap();
    browser.poll();
    assert_eq!(browser.fullscreen_tab().map(Tab::id), Some(first));
    sent(&fake);

    browser.activate_tab(second);
    assert!(sent(&fake).contains(&view(first, ViewCommand::ExitWebFullscreen)));
    browser.activate_tab(first);

    assert!(browser.fullscreen_tab().is_none());
}

#[test]
fn ui_scale_changes_viewport_and_input_pixels_but_keeps_desktop_density_and_site_zoom() {
    let (mut browser, fake) = ready();
    let id = browser.open_tab("example.com").unwrap();
    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::NavigationCommitted("https://example.com/".into()),
        ))
        .unwrap();
    browser.poll();
    browser.change_zoom(id, 10);
    sent(&fake);

    // A UI point is 1.0625 pixels on a 125% desktop with an 85% interface.
    browser.note_scale(1.25, 0.85);
    browser.set_viewport([800.0, 400.0]);
    browser.layout_page_origin(Some(0), [80.0, 40.0, 680.0, 340.0]);
    browser.drag_pointer(
        MouseKind::Down,
        [160.0, 80.0],
        PointerButton::Primary,
        Mods::default(),
        1,
    );
    let commands = sent(&fake);
    assert!(commands.contains(&view(id, resize(850, 425, 1.25))));
    assert!(commands.contains(&view(id, ViewCommand::ScreenOrigin([100, 50]))));
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::View(_, ViewCommand::Mouse(MouseEvent { x: 170, y: 85, .. }))
    )));
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, Command::View(_, ViewCommand::SetZoom(_))))
    );
    assert_eq!(browser.page_zoom(browser.active_tab().unwrap()), 110);
}
