// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::time::{Duration, Instant};

fn answer(browser: &mut Browser, fake: &crate::engine::FakeEngine, id: TabId, kept: bool) {
    fake.updates
        .send(crate::engine::Update::Tab(
            id,
            crate::engine::TabUpdate::Slept {
                kept,
                blockers: if kept { 0 } else { 1 << 7 },
            },
        ))
        .unwrap();
    browser.poll();
}

#[test]
fn a_sleeping_tab_closes_once_ladybird_keeps_its_state_and_restores_it_when_shown() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.poll();
    sent(&fake);

    assert!(browser.sleep_tab(second, true, false));
    assert!(!browser.sleep_tab(second, true, false));
    assert_eq!(
        sent(&fake),
        [view(
            second,
            ViewCommand::Sleep {
                memory_pressure: true,
                force: false
            }
        )]
    );
    assert!(!browser.tab(second).unwrap().asleep);
    let old = surface(&browser, second);
    old.pixels.set(1, 1, vec![255; 4]);

    answer(&mut browser, &fake, second, true);
    assert!(browser.tab(second).unwrap().asleep);
    let sleeping = surface(&browser, second);
    assert_ne!(sleeping, old);
    assert_eq!(sleeping.pixels.size(), (0, 0));
    assert_eq!(sent(&fake), [Command::Close(second)]);
    // A sleeping tab is told nothing while hidden.
    browser.set_viewport([120.0, 50.0]);
    browser.poll();
    assert_eq!(sent(&fake), [view(first, resize(120, 50, 1.0))]);

    browser.activate_tab(second);
    browser.poll();
    let commands = sent(&fake);
    assert!(commands.contains(&Command::Open(
        second,
        surface(&browser, second),
        ViewContext::DEFAULT,
        60.0.into(),
        0
    )));
    assert!(commands.contains(&view(second, resize(120, 50, 1.0))));
    assert!(commands.contains(&view(
        second,
        ViewCommand::Restore("https://example.org".into())
    )));
    assert!(!browser.tab(second).unwrap().asleep);
}

#[test]
fn a_forced_sleep_leaves_nothing_the_page_was_doing() {
    let (mut browser, fake) = ready();
    browser.open_tab("example.com").unwrap();
    let busy = browser.open_tab("example.org").unwrap();
    browser.activate_tab(busy);
    let tab = browser.tab_mut(busy).unwrap();
    tab.update(crate::engine::TabUpdate::PlayingAudio(true));
    tab.update(crate::engine::TabUpdate::WebFullscreen(true));
    tab.update(crate::engine::TabUpdate::ExternalUrl(Some(
        elaris::engine_api::ExternalUrl {
            request_id: 1,
            url: "mailto:someone@example.org".into(),
            origin: "https://example.org".into(),
            application: "Mail".into(),
            unavailable: false,
        },
    )));
    tab.update(crate::engine::TabUpdate::Passkey(
        elaris::engine_api::PasskeyPrompt::parse(
            1,
            r#"{"rp_id":"example.org","step":"pin","reason":"security_key_required","shortest":4}"#,
        ),
    ));
    assert!(tab.passkey.is_some());
    browser.activate_tab(browser.tabs()[0].id());
    browser.poll();
    sent(&fake);

    browser.force_sleep_tab(busy);
    browser.poll();
    assert_eq!(
        sent(&fake),
        [view(
            busy,
            ViewCommand::Sleep {
                memory_pressure: true,
                force: true
            }
        )]
    );
    answer(&mut browser, &fake, busy, true);
    let tab = browser.tab(busy).unwrap();
    assert!(tab.asleep);
    assert!(!tab.playing_audio && !tab.web_fullscreen);
    assert!(tab.external_url.is_none() && tab.passkey.is_none());
}

#[test]
fn a_tab_ladybird_keeps_loaded_stays_awake_and_counts_as_just_seen() {
    let (mut browser, fake) = ready();
    browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.poll();
    let later = Instant::now() + Duration::from_secs(600);
    browser.sleep_tab(second, false, false);
    assert!(browser.sleep_candidates(later).is_empty());
    sent(&fake);

    answer(&mut browser, &fake, second, false);
    assert!(!browser.tab(second).unwrap().asleep);
    assert!(sent(&fake).is_empty());
    assert!(
        browser
            .sleep_candidates(Instant::now())
            .iter()
            .all(|c| c.idle < Duration::from_secs(1))
    );
}

#[test]
fn sleep_handoff_picks_the_nearest_awake_neighbour() {
    let (mut browser, _fake) = ready();
    let [a, b, c] =
        ["a.example", "b.example", "c.example"].map(|address| browser.open_tab(address).unwrap());
    // After the tab, else the nearest one before it, as when closing a tab.
    assert_eq!(browser.awake_neighbour(b), Some(c));
    assert_eq!(browser.awake_neighbour(c), Some(b));
    assert_eq!(browser.awake_neighbour(a), Some(b));

    // Asleep tabs and ones already asked to sleep are skipped.
    browser.tab_mut(a).unwrap().asleep = true;
    assert_eq!(browser.awake_neighbour(b), Some(c));
    browser.sleep_tab(c, false, false);
    let settings = browser.open_tab("elaris://settings").unwrap();
    assert_eq!(browser.awake_neighbour(b), Some(settings));

    // Internal pages count as awake: they never sleep.
    let (mut lone, _fake) = ready();
    let only = lone.open_tab("only.example").unwrap();
    lone.tab_mut(only).unwrap().asleep = true;
    assert_eq!(lone.awake_neighbour(only), None);
    assert_eq!(lone.awake_neighbour(TabId::from_raw(u64::MAX)), None);
}

#[test]
fn showing_no_tab_keeps_every_tab_and_their_recent_order() {
    let (mut browser, _fake) = ready();
    let [a, b] = ["a.example", "b.example"].map(|address| browser.open_tab(address).unwrap());
    browser.activate_tab(b);
    let recent = browser.recent_tabs();
    browser.show_no_tab();
    assert!(browser.active_tab().is_none());
    assert!(browser.split.is_none());
    assert_eq!(
        browser.tabs().iter().map(Tab::id).collect::<Vec<_>>(),
        [a, b]
    );
    assert_eq!(browser.recent_tabs(), recent);
}

#[test]
fn a_sleeping_tab_that_closes_forgets_its_kept_state() {
    let (mut browser, fake) = ready();
    browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.poll();
    browser.sleep_tab(second, false, false);
    answer(&mut browser, &fake, second, true);
    sent(&fake);
    browser.close_tab(second);
    assert_eq!(sent(&fake), [Command::ForgetSleep(second)]);
}

#[test]
fn only_idle_background_tabs_doing_nothing_may_sleep() {
    let (mut browser, _fake) = ready();
    let active = browser.open_tab("example.com").unwrap();
    let quiet = browser.open_tab("example.org").unwrap();
    let playing = browser.open_tab("example.net").unwrap();
    browser.poll();
    browser.tab_mut(playing).unwrap().playing_audio = true;

    let later = Instant::now() + Duration::from_secs(60);
    let candidates = browser.sleep_candidates(later);
    let ids: Vec<_> = candidates.iter().map(|candidate| candidate.id).collect();
    assert_eq!(ids, [quiet, playing]);
    assert!(!ids.contains(&active));
    assert!(!candidates[0].busy && candidates[1].busy);
    assert!(candidates[0].idle >= Duration::from_secs(60));

    browser.sleep_tab(quiet, false, false);
    assert_eq!(browser.sleep_candidates(later).len(), 1);
}

#[test]
fn private_windows_never_sleep_tabs() {
    let (mut browser, _fake) = ready();
    browser.private = true;
    browser.open_tab("example.com").unwrap();
    browser.open_tab("example.org").unwrap();
    browser.poll();
    assert!(browser.sleep_candidates(Instant::now()).is_empty());
}

#[test]
fn a_tab_with_an_open_popup_stays_awake_until_the_popup_closes() {
    let (mut browser, _fake) = ready();
    let opener = browser.open_tab("example.com").unwrap();
    browser.open_tab("example.org").unwrap();
    browser.insert_popup(opener, 1, false);
    browser.poll();
    let busy = |browser: &Browser| {
        browser
            .sleep_candidates(Instant::now())
            .iter()
            .find(|candidate| candidate.id == opener)
            .unwrap()
            .busy
    };
    browser.activate_tab(browser.tabs()[1].id());
    assert!(busy(&browser));
    let popup = browser.tabs().last().unwrap().id();
    browser.close_tab(popup);
    assert!(!busy(&browser));
}

#[test]
fn a_muted_tab_stays_muted_after_it_sleeps_and_wakes() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.poll();
    sent(&fake);

    browser.toggle_muted(second);
    assert_eq!(sent(&fake), [view(second, ViewCommand::SetMuted(true))]);
    assert!(browser.sleep_tab(second, true, false));
    answer(&mut browser, &fake, second, true);
    sent(&fake);

    browser.activate_tab(second);
    browser.poll();
    assert!(sent(&fake).contains(&view(second, ViewCommand::SetMuted(true))));
    assert!(browser.tab(second).unwrap().muted);

    browser.toggle_muted(second);
    assert_eq!(sent(&fake), [view(second, ViewCommand::SetMuted(false))]);
    assert!(!browser.tab(second).unwrap().muted);
    assert!(!browser.tab(first).unwrap().muted);
}

#[test]
fn abandoning_a_pending_sleep_forgets_saved_state() {
    for action in 0..4 {
        let (mut browser, fake) = ready();
        browser.open_tab("example.com").unwrap();
        let id = browser.open_tab("example.org").unwrap();
        browser.poll();
        browser.sleep_tab(id, false, false);
        fake.updates
            .send(crate::engine::Update::Tab(
                id,
                crate::engine::TabUpdate::Slept {
                    kept: true,
                    blockers: 0,
                },
            ))
            .unwrap();
        sent(&fake);
        match action {
            0 => browser.close_tab(id),
            1 => browser.close_window_views(),
            2 => browser
                .navigate_internal(id, InternalRoute::Page(InternalPage::Settings))
                .unwrap(),
            _ => {
                browser.engine.as_ref().unwrap().fake_restart();
                browser.poll();
            }
        }
        let commands = sent(&fake);
        assert!(
            commands.contains(&Command::ForgetSleep(id)),
            "action {action}"
        );
        if action < 3 {
            assert!(
                commands
                    .iter()
                    .position(|command| *command == Command::Close(id))
                    .unwrap()
                    < commands
                        .iter()
                        .position(|command| *command == Command::ForgetSleep(id))
                        .unwrap()
            );
        }
    }
}

#[test]
fn sleeping_releases_the_accessibility_graft_and_waking_requests_a_fresh_tree() {
    use crate::engine::{TabUpdate, Update};
    use elaris::engine_api::{AccessibilityEvent, AccessibilityNode};
    use elaris_ui::accesskit::NodeId;

    let (mut browser, fake) = ready();
    browser.open_tab("active.example").unwrap();
    let id = browser.open_tab("sleep.example").unwrap();
    browser.poll();
    browser.set_accessibility(true);
    sent(&fake);
    let tree = crate::page_accessibility::tree_id(id.raw());
    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::Accessibility(AccessibilityEvent::Tree {
                seq: 1,
                nodes: vec![AccessibilityNode {
                    id: 1,
                    role: "document".into(),
                    focused: true,
                    ..Default::default()
                }],
            }),
        ))
        .unwrap();
    browser.poll();
    let changes = browser.take_accessibility_changes();
    assert_eq!(changes.updates[0].focus, NodeId(1));
    assert_eq!(browser.accessibility_tree(id), Some(tree));

    assert!(browser.sleep_tab(id, true, false));
    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::Slept {
                kept: true,
                blockers: 0,
            },
        ))
        .unwrap();
    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::Accessibility(AccessibilityEvent::Tree {
                seq: 2,
                nodes: vec![AccessibilityNode {
                    id: 4,
                    role: "document".into(),
                    focused: true,
                    ..Default::default()
                }],
            }),
        ))
        .unwrap();
    browser.poll();
    let changes = browser.take_accessibility_changes();
    assert_eq!(changes.removed, [tree]);
    assert!(changes.updates.is_empty());
    assert_eq!(browser.accessibility_tree(id), None);
    assert!(browser.tab(id).unwrap().accessibility_events.is_empty());
    sent(&fake);

    browser.activate_tab(id);
    browser.poll();
    assert!(sent(&fake).contains(&view(id, ViewCommand::SetAccessibility(true))));
    assert!(browser.take_accessibility_changes().updates.is_empty());
    fake.updates
        .send(Update::Tab(
            id,
            TabUpdate::Accessibility(AccessibilityEvent::Tree {
                seq: 3,
                nodes: vec![AccessibilityNode {
                    id: 9,
                    role: "document".into(),
                    focused: true,
                    ..Default::default()
                }],
            }),
        ))
        .unwrap();
    browser.poll();
    let changes = browser.take_accessibility_changes();
    assert!(changes.removed.is_empty());
    assert_eq!(changes.updates[0].focus, NodeId(9));
    assert!(changes.updates[0].tree.is_some());
    assert_eq!(browser.accessibility_tree(id), Some(tree));
}
