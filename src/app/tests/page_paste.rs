// SPDX-License-Identifier: GPL-3.0-only

//! Paste chords typed in a web page: every representation reaches the page, unless only plain text was asked for.

use super::page_undo::{primary, send, window};
use super::*;
use crate::engine::{Command, FakeEngine, ViewCommand};
use elaris::engine_api::{Edit, PastedContent};
use elaris_ui::{ClipboardContent, ClipboardImage, Key, PhysicalKeyCode};

/// The pastes the page received.
fn pastes(fake: &FakeEngine) -> Vec<PastedContent> {
    fake.commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::Edit(Edit::Paste(content))) => Some(content),
            _ => None,
        })
        .collect()
}

/// Presses the paste chord with `shift`, then lets the clipboard read land.
fn press_paste(runtime: &mut elaris_ui::Runtime<AppState>, shift: bool) {
    send(
        runtime,
        PhysicalKeyCode::KeyV,
        Key::Command('v'),
        primary(shift),
        true,
        false,
    );
    for step in 0..5 {
        runtime.frame(0.3 + f64::from(step) * 0.016);
    }
}

#[test]
fn paste_sends_text_html_and_image_to_the_page() {
    let (mut runtime, fake) = window();
    let clipboard = elaris_ui::clipboard::memory();
    runtime.use_clipboard(&clipboard);
    let image = ClipboardImage::from_rgba(1, 1, &[255, 0, 0, 255]).unwrap();
    clipboard.set_content(
        ClipboardContent::new("plain")
            .with_html("<b>rich</b>")
            .with_image(image.clone()),
    );

    press_paste(&mut runtime, false);

    assert_eq!(
        pastes(&fake),
        [PastedContent {
            text: "plain".into(),
            html: Some("<b>rich</b>".into()),
            png: Some(image.png().to_vec()),
            plain_text_only: false,
        }]
    );
}

#[test]
fn shift_paste_sends_only_the_plain_text() {
    let (mut runtime, fake) = window();
    let clipboard = elaris_ui::clipboard::memory();
    runtime.use_clipboard(&clipboard);
    let image = ClipboardImage::from_rgba(1, 1, &[255, 0, 0, 255]).unwrap();
    clipboard.set_content(
        ClipboardContent::new("plain")
            .with_html("<b>rich</b>")
            .with_image(image),
    );

    press_paste(&mut runtime, true);

    assert_eq!(
        pastes(&fake),
        [PastedContent {
            text: "plain".into(),
            html: None,
            png: None,
            plain_text_only: true,
        }]
    );
}

#[test]
fn an_image_alone_is_pasted() {
    let (mut runtime, fake) = window();
    let clipboard = elaris_ui::clipboard::memory();
    runtime.use_clipboard(&clipboard);
    let image = ClipboardImage::from_rgba(1, 1, &[0, 0, 255, 255]).unwrap();
    clipboard.set_content(ClipboardContent::new("").with_image(image.clone()));

    press_paste(&mut runtime, false);

    let pasted = pastes(&fake);
    assert_eq!(pasted.len(), 1, "{pasted:?}");
    assert_eq!(pasted[0].png.as_deref(), Some(image.png()));
}
