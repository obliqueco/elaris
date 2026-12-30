// SPDX-License-Identifier: GPL-3.0-only

//! What a window costs the GPU beyond its one pass. A layer is a texture of its own and at least
//! one more pass, on every frame that shows it.

use elaris_core::settings::AddressBarPosition;
use elaris_ui::render::Kind;
use elaris_ui::{Env, Runtime};

use super::screen_costs::{act, drive, screen};
use super::*;

/// The most layers a frame of a screen may take, by its name in `screen_costs`. Raise a number only
/// for a picture that can't do without the layer, and lower it when a change takes one away.
const SCREENS: &[(&str, usize)] = &[
    ("tabs-hover-60", 0),
    ("tabs-scroll-60", 0),
    ("tabs-bounce-60", 1),
    ("tabs-loading-60", 0),
    ("asleep-hover-60", 3),
    ("asleep-scroll-60", 0),
    ("omnibox-typing-60", 1),
    ("settings-scroll", 3),
    ("settings-hover", 2),
    ("settings-bounce", 2),
    ("bookmarks-scroll-200", 1),
    ("bookmarks-hover-200", 0),
    ("bookmarks-bounce-200", 0),
    ("bookmarks-typing-200", 0),
    ("downloads-scroll-200", 1),
    ("downloads-hover-200", 0),
    ("downloads-bounce-200", 0),
];
/// The same for what happens once, up to when it has settled.
const ACTIONS: &[(&str, usize)] = &[
    ("tabs-switch-60", 0),
    ("tabs-open-60", 0),
    ("tabs-folder", 0),
    // The panel fades as one picture. At rest it takes none.
    ("omnibox-open-60", 1),
    ("pages-switch", 1),
];

fn window(state: AppState) -> Runtime<AppState> {
    let mut window = Runtime::new(state, crate::ui::view, (1200.0, 760.0), Env::new(true, 2.0));
    window.poll = Some(crate::app::poll);
    window.frame(0.0);
    window.frame(1.0);
    window
}

fn layers(window: &Runtime<AppState>) -> usize {
    window
        .instances
        .iter()
        .filter(|draw| draw.kind() == Some(Kind::Layer))
        .count()
}

/// The most layers any of the next `frames` shows.
fn most_layers(window: &mut Runtime<AppState>, frames: usize) -> usize {
    let shown = (0..frames).map(|_| {
        window.frame(1.0 / 60.0);
        layers(window)
    });
    shown.max().unwrap_or(0)
}

#[test]
fn switching_tabs_shows_the_new_page_on_the_first_frame() {
    for (name, key) in [
        ("tabs-switch-60", crate::ui::VIEWPORT),
        ("pages-switch", "settings"),
    ] {
        let mut window = window(screen(name));
        window.update(|state, _| act(name, state, 0));
        window.frame(1.0 / 60.0);
        assert_eq!(window.presented(key).unwrap().1, 1.0, "{name}: {key}");
    }
}

#[test]
fn opening_the_omnibox_shows_the_editor_and_results_on_the_first_frame() {
    for position in AddressBarPosition::ALL {
        let mut state = screen("omnibox-open-60");
        state.set_address_bar(position);
        let mut window = window(state);
        window.update(|state, _| {
            state.open_omnibox(crate::omnibox::Mode::New);
            state.omnibox.input.replace_text("exa");
        });
        window.frame(1.0 / 60.0);
        for key in [
            "omnibox-input",
            crate::ui::OMNIBOX_RESULTS,
            "omnibox-result-0",
        ] {
            let shown = window.presented(key).unwrap().1;
            if position == AddressBarPosition::Toolbar {
                assert_eq!(shown, 1.0, "{position:?}: {key}");
            } else {
                // The centred panel fades in from part visible, so it is legible at once.
                assert!(shown >= 0.4, "{position:?}: {key} at {shown}");
            }
        }
        if position == AddressBarPosition::Toolbar {
            assert!(window.presented("omnibox-launcher").is_none());
            window.update(|state, _| state.omnibox.close());
            window.frame(1.0 / 60.0);
            assert!(window.presented("omnibox-input").is_none());
            assert_eq!(window.presented("omnibox-launcher").unwrap().1, 1.0);
        }
    }
}

#[test]
fn pressing_the_horizontal_address_shows_the_selected_url_immediately() {
    let mut state = AppState::new(Some("https://example.org/"));
    state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
    let mut window = window(state);
    let [x, y, w, h] = window.presented("omnibox-launcher").unwrap().0;
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.frame(1.0 / 60.0);
    assert_eq!(window.presented("omnibox-input").unwrap().1, 1.0);
    assert_eq!(window.presented("address-leading-icon").unwrap().1, 1.0);
    assert!(window.presented("site-controls").is_none());
    let input = &window.state.omnibox.input;
    assert_eq!(input.range(), (0, input.text.len()));
}

#[test]
fn the_compact_launcher_reveals_the_editor_with_the_panel() {
    for reduced in [false, true] {
        let mut state = AppState::new(Some("https://example.org/"));
        state.set_address_bar(AddressBarPosition::CompactToolbar);
        state.set_reduce_motion(reduced);
        let mut window = window(state);
        window.update(crate::app::open_from_launcher);
        window.frame(1.0 / 60.0);
        let panel = window.presented("omnibox-panel").unwrap().1;
        assert_eq!(window.presented("omnibox-input").unwrap().1, panel);
        if reduced {
            assert_eq!(panel, 1.0);
        } else {
            assert!(panel > 0.0 && panel < 1.0);
        }
    }
}

#[test]
fn opening_downloads_shows_the_header_on_the_first_frame() {
    let mut window = window(AppState::new(None));
    window.update(crate::ui::toggle_downloads);
    window.frame(1.0 / 60.0);
    assert_eq!(window.presented("downloads-header").unwrap().1, 1.0);
}

#[test]
fn a_loading_page_takes_a_layer_only_while_its_bar_fades() {
    for position in AddressBarPosition::ALL {
        let mut state = AppState::new(Some("https://example.org/"));
        state.set_address_bar(position);
        let tab = state.browser.active_tab().unwrap().id();
        let mut window = window(state);
        let (quiet, draws) = (layers(&window), window.instances.len());
        let reach = |window: &mut Runtime<AppState>, progress: f32| {
            window.update(|state, _| {
                state.browser.tab_mut(tab).unwrap().load_progress.value = progress;
            });
        };
        // It fades in and out as one picture, since its lights lie over each other.
        reach(&mut window, 0.1);
        let arriving = most_layers(&mut window, 60);
        assert!(arriving <= quiet + 1, "{position:?}: {arriving}");
        for progress in [0.1, 0.35, 0.6, 0.8] {
            reach(&mut window, progress);
            // Longer than one sweep of the pulse.
            let loading = most_layers(&mut window, 90);
            assert_eq!(loading, quiet, "{position:?} at {progress}");
            assert!(
                window.instances.len() >= draws + 8,
                "{position:?} at {progress}: the bar and its lights are drawn"
            );
        }
        reach(&mut window, 1.0);
        let leaving = most_layers(&mut window, 120);
        assert!(leaving <= quiet + 1, "{position:?}: {leaving}");
        assert_eq!(
            (layers(&window), window.instances.len()),
            (quiet, draws),
            "{position:?}: once it is gone"
        );
    }
}

/// Fails for every one of `most` that takes more layers than it says. `shown` counts them.
fn assert_most(most: &[(&str, usize)], shown: impl Fn(&str, &mut Runtime<AppState>) -> usize) {
    let mut over = String::new();
    for &(name, most) in most {
        let mut window = window(screen(name));
        let shown = shown(name, &mut window);
        if shown > most {
            over += &format!("{name} takes {shown} layers, not {most} at most\n");
        }
    }
    assert!(over.is_empty(), "{over}");
}

#[test]
fn no_screen_takes_more_layers_than_its_picture_needs() {
    assert_most(SCREENS, |name, window| {
        let shown = (0..60).map(|frame| {
            drive(name, window, frame);
            most_layers(window, 1)
        });
        shown.max().unwrap()
    });
}

#[test]
fn nothing_that_happens_once_takes_more_layers_than_its_picture_needs() {
    assert_most(ACTIONS, |name, window| {
        // There and back.
        let shown = (0..2).map(|round| {
            window.update(|state, _| act(name, state, round));
            most_layers(window, 45)
        });
        shown.max().unwrap()
    });
}
