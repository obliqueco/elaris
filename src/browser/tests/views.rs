// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::Update;
use std::sync::Arc;

#[test]
fn restored_background_tabs_load_only_when_selected() {
    let (mut browser, fake) = connected();
    let first = browser
        .restore_tab("https://one.example/", "One", true)
        .unwrap();
    let second = browser
        .restore_tab("https://two.example/", "Two", false)
        .unwrap();
    browser.activate_tab(second);
    lay_out(&mut browser, [100.0, 50.0], 1.0, false);

    browser.poll();
    let commands = sent(&fake);
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, Command::Open(id, ..) if *id == first)),
        "a restored background page does not open until selected"
    );
    assert!(commands.contains(&Command::Open(
        second,
        surface(&browser, second),
        ViewContext::DEFAULT,
        60.0.into(),
        0
    )));
    assert!(!commands.iter().any(|command| {
        matches!(command, Command::View(id, ViewCommand::Load(_)) if *id == first)
    }));
    assert!(commands.contains(&view(
        second,
        ViewCommand::Load("https://two.example/".into())
    )));

    browser.activate_tab(first);
    browser.poll();
    let commands = sent(&fake);
    assert!(commands.contains(&Command::Open(
        first,
        surface(&browser, first),
        ViewContext::DEFAULT,
        60.0.into(),
        0
    )));
    assert!(commands.contains(&view(
        first,
        ViewCommand::Load("https://one.example/".into())
    )));
}

#[test]
fn thumbnails_follow_stable_pane_ids_and_reject_late_navigation_frames() {
    use crate::engine::{TabUpdate, Thumbnail};

    let (mut browser, fake) = ready();
    let left = browser.open_tab("one.example").unwrap();
    let right = browser.open_tab("two.example").unwrap();
    browser.place_split(right, 1);
    browser.poll();
    sent(&fake);

    let left_pixels = Arc::new(elaris_ui::Pixels::new());
    let right_pixels = Arc::new(elaris_ui::Pixels::new());
    let thumbnail = |browser: &Browser, id, pixels| {
        let source = surface(browser, id).preview_source;
        Thumbnail {
            revision: source.revision(),
            source,
            pixels: Arc::downgrade(pixels),
        }
    };

    let left_old = thumbnail(&browser, left, &left_pixels);
    fake.updates
        .send(Update::Thumbnail(
            left,
            thumbnail(&browser, left, &left_pixels),
        ))
        .unwrap();
    fake.updates
        .send(Update::Thumbnail(
            right,
            thumbnail(&browser, right, &right_pixels),
        ))
        .unwrap();
    browser.poll();
    assert!(Arc::ptr_eq(&browser.thumbnail(left).unwrap(), &left_pixels));
    assert!(Arc::ptr_eq(
        &browser.thumbnail(right).unwrap(),
        &right_pixels
    ));
    assert_eq!(browser.focused_side(), 1);
    assert!(sent(&fake).is_empty());

    browser.navigate(left, "three.example").unwrap();
    assert!(browser.thumbnail(left).is_none());
    fake.updates
        .send(Update::Thumbnail(left, left_old))
        .unwrap();
    browser.poll();
    assert!(browser.thumbnail(left).is_none());
    assert!(browser.thumbnail(right).is_some());

    fake.updates
        .send(Update::Thumbnail(
            left,
            thumbnail(&browser, left, &left_pixels),
        ))
        .unwrap();
    browser.poll();
    assert!(browser.thumbnail(left).is_some());
    fake.updates
        .send(Update::Tab(
            left,
            TabUpdate::NavigationCommitted("https://four.example".into()),
        ))
        .unwrap();
    browser.poll();
    assert!(browser.thumbnail(left).is_none());
    browser.close_tab(right);
    assert!(browser.thumbnail(right).is_none());
}
