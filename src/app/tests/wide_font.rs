// SPDX-License-Identifier: GPL-3.0-only

//! The interface keeps its own words whole in a font much wider than Inter, such as a monospace.
//!
//! Every surface `./elaris shots` draws is laid out in both fonts. A text that reads whole in
//! Inter must not be cut short, clipped or pushed out of its control in the wide one, unless it is
//! something a person or a website named: those shorten in any font.

use super::settings_shots::{cases, stage};
use super::*;
use std::collections::BTreeMap;

/// A monospace as wide as the ones people pick, from the repository so every machine has it.
pub(super) const BYTES: &[u8] =
    include_bytes!("../../../crates/elaris-ui/assets/IBMPlexMono-Regular.ttf");
const FAMILY: &str = "IBM Plex Mono";

/// What is wrong with a text that doesn't show whole, or `None`.
fn fault(
    elements: &[elaris_ui::ElementInfo],
    element: &elaris_ui::ElementInfo,
) -> Option<&'static str> {
    let [width, height] = element.text_size?;
    let [x, _, w, h] = element.rect;
    if element.text_cut {
        return Some("cut short");
    }
    if width * element.scale > w - element.inset[0] - element.inset[2] + 1.0 {
        return Some("wider than its place");
    }
    if height * element.scale > h + 1.0 {
        return Some("taller than its place");
    }
    // Content beyond a sideways scroller's edge is a scroll away.
    let mut parent = element.parent;
    while let Some(index) = parent {
        let outer = &elements[index];
        let [px, _, pw, _] = outer.rect;
        if outer.scroll_axes[0] {
            return None;
        }
        if x < px - 1.0 || x + w > px + pw + 1.0 {
            return Some("outside its parent");
        }
        parent = outer.parent;
    }
    None
}

/// Each faulty text by its path without the ids a run numbers its elements with.
fn faults(runtime: &elaris_ui::Runtime<AppState>) -> BTreeMap<(String, String), &'static str> {
    let elements = runtime.elements();
    elements
        .iter()
        .filter(|element| !element.exiting && element.opacity > 0.1)
        .filter_map(|element| {
            let text = element
                .text
                .as_ref()
                .filter(|text| !text.trim().is_empty())?;
            let path = element.path.replace(|c: char| c.is_ascii_digit(), "");
            Some(((path, text.clone()), fault(&elements, element)?))
        })
        .collect()
}

/// Checks one of [`SHARDS`] even shares of the surfaces, so the test runner spreads them.
fn check(shard: usize) {
    let mut problems = Vec::new();
    // Settings says what sleeping tabs freed once any has, counted for the whole process. Count one
    // here, so what is checked doesn't depend on which tests ran before.
    crate::app::memory_saver::note_tab_memory(&crate::browser::Polled {
        slept: vec![300],
        ..Default::default()
    });
    for (key, size_name, size) in cases(shard, SHARDS) {
        let look = |font| {
            let (runtime, _) = stage(key, size_name, size, true, 1.0, font)?;
            let found = faults(&runtime);
            if runtime.state.is_mini() {
                crate::app::unregister_window(runtime.state.window_id);
            }
            Some(found)
        };
        let Some(wide) = look(Some(FAMILY)) else {
            continue;
        };
        if wide.is_empty() {
            continue;
        }
        let normal = look(None).unwrap_or_default();
        for ((path, text), fault) in wide {
            if !normal.contains_key(&(path.clone(), text.clone()))
                && !named_elsewhere(&path, &text)
                && !out_of_room(key, size_name, &path)
            {
                problems.push(format!(
                    "{key} ({size_name}): {text:?} is {fault}, at {path}"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Whether the element shows a name, address or sample that may shorten in any font.
fn named_elsewhere(path: &str, text: &str) -> bool {
    const NAMES: [&str; 10] = [
        "tab-line-/",
        "split-tab-group-/",
        "history-open:",
        "page-download-details-/",
        "split-choice-/",
        "omnibox-launcher/",
        "pane-drop-preview/",
        "gallery-row-/",
        // A song and its artist.
        "/player-source",
        // Two page titles in a picture of a window about as wide as a button.
        "sketch-title-",
    ];
    // The gallery shows what its controls do with text that is too long.
    const SAMPLES: [&str; 2] = [
        "https://example.com/an/address/with/no/spaces/",
        "A very long page title that keeps going",
    ];
    NAMES.iter().any(|name| path.contains(name))
        || SAMPLES.iter().any(|sample| text.starts_with(sample))
}

/// Rows too narrow for a wide font whatever yields first, by surface and part of the path.
/// The wide window has room for both.
fn out_of_room(key: &str, size_name: &str, path: &str) -> bool {
    size_name != "wide"
        && [
            // A command's name beside three keycaps, in a list as wide as the address bar.
            ("commands-inline", "omnibox-result-/"),
            // A submenu beside its menu in a window that barely holds both.
            ("context-menu-split", "sidebar-context-menu-submenu-item/"),
        ]
        .iter()
        .any(|(surface, part)| key == *surface && path.contains(part))
}

const SHARDS: usize = 4;

#[test]
fn labels_read_whole_in_a_wide_font_1() {
    check(0);
}

#[test]
fn labels_read_whole_in_a_wide_font_2() {
    check(1);
}

#[test]
fn labels_read_whole_in_a_wide_font_3() {
    check(2);
}

#[test]
fn labels_read_whole_in_a_wide_font_4() {
    check(3);
}
