// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::Update;

fn image() -> elaris::engine_api::Favicon {
    elaris::engine_api::Favicon {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
    }
}

#[test]
fn a_text_copy_drops_an_image_from_the_same_update_batch() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    fake.updates
        .send(Update::ContextImage(tab, image()))
        .unwrap();
    fake.updates
        .send(Update::Clipboard(tab, "copied".into()))
        .unwrap();

    let polled = browser.poll();

    assert_eq!(polled.clipboard.as_deref(), Some("copied"));
    assert!(
        polled.clipboard_image.is_none(),
        "the older image must not replace the newer text"
    );
}

#[test]
fn an_image_after_a_text_copy_is_kept() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    fake.updates
        .send(Update::Clipboard(tab, "copied".into()))
        .unwrap();
    fake.updates
        .send(Update::ContextImage(tab, image()))
        .unwrap();

    let polled = browser.poll();

    assert_eq!(polled.clipboard.as_deref(), Some("copied"));
    assert!(
        polled.clipboard_image.is_some(),
        "a newer image must still win over the text"
    );
}
