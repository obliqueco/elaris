// SPDX-License-Identifier: GPL-3.0-only

//! How the centred omnibox comes and goes: quickly, reversibly, and with its glass blurring the
//! page all the way.

use super::*;
use crate::browser::shortcuts::{Shortcut, dispatch};
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::render::Kind;
use elaris_ui::{Env, Key, KeyEvent, Mods, Runtime, WindowBackdrop};

const FRAME: f64 = 1.0 / 120.0;
const PANEL: &str = "omnibox-panel";
const DIM: &str = "omnibox-dim";
const HIGHLIGHT: &str = "omnibox-highlight";

fn window(glass: bool) -> Runtime<AppState> {
    let mut state = AppState::new(Some("https://one.example/"));
    state
        .change_bookmarks(|bookmarks| {
            for (index, name) in ["Train times", "Trail maps", "Travel notes", "Tram museum"]
                .into_iter()
                .enumerate()
            {
                let url = format!("https://{index}.example/");
                bookmarks.add_link(BookmarkId::BAR, name, &url, index as u64)?;
            }
            Ok(())
        })
        .unwrap();
    motion_window(state, glass)
}

fn motion_window(mut state: AppState, glass: bool) -> Runtime<AppState> {
    state.settings.glass_enabled = glass;
    let mut window = Runtime::new(state, crate::ui::view, (1000.0, 700.0), Env::new(true, 1.0));
    window.set_window_backdrop_supported(WindowBackdrop::Blur, glass);
    window.set_system_reduced_transparency(!glass);
    window.frame(0.0);
    window.frame(1.0);
    window
}

fn toggle(window: &mut Runtime<AppState>) {
    window.update(|state, tx| dispatch(state, Shortcut::NewTab, tx));
}

fn key(window: &mut Runtime<AppState>, key: Key) {
    window.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
}

fn settle(window: &mut Runtime<AppState>) {
    for _ in 0..60 {
        window.frame(FRAME);
    }
}

fn opacity(window: &Runtime<AppState>, key: &str) -> Option<f32> {
    window.presented(key).map(|shown| shown.1)
}

#[test]
fn the_new_tab_panel_fades_in_and_hears_the_first_key() {
    let mut window = window(false);
    toggle(&mut window);
    key(&mut window, Key::Text("tr".into()));
    window.frame(FRAME);
    assert_eq!(window.state.omnibox.input.text, "tr");
    let first = opacity(&window, PANEL).unwrap();
    assert!((0.4..1.0).contains(&first), "{first}");
    for _ in 0..12 {
        window.frame(FRAME);
    }
    assert!(
        opacity(&window, PANEL).unwrap() > 0.9,
        "a tenth of a second is enough"
    );
    settle(&mut window);
    assert_eq!(opacity(&window, PANEL), Some(1.0));
    assert_eq!(opacity(&window, DIM), Some(1.0));
    key(&mut window, Key::Escape);
    settle(&mut window);
    assert_eq!(opacity(&window, PANEL), None);
    assert_eq!(opacity(&window, DIM), None);
}

#[test]
fn reversing_the_new_tab_panel_halfway_never_jumps() {
    for close_with_escape in [false, true] {
        let mut window = window(false);
        toggle(&mut window);
        window.frame(FRAME);
        let mut last = opacity(&window, PANEL).unwrap();
        for step in 0..40 {
            match step {
                4 if close_with_escape => key(&mut window, Key::Escape),
                4 | 8 => toggle(&mut window),
                _ => {}
            }
            window.frame(FRAME);
            let now = opacity(&window, PANEL).expect("the panel stays while it turns around");
            assert!((now - last).abs() < 0.2, "{last} to {now} at {step}");
            last = now;
        }
        settle(&mut window);
        assert_eq!(opacity(&window, PANEL), Some(1.0));
    }
}

#[test]
fn reduce_motion_shows_and_removes_the_new_tab_panel_at_once() {
    let mut window = window(false);
    window.set_system_reduced_motion(true);
    toggle(&mut window);
    window.frame(FRAME);
    assert_eq!(opacity(&window, PANEL), Some(1.0));
    assert_eq!(opacity(&window, DIM), Some(1.0));
    key(&mut window, Key::Escape);
    window.frame(FRAME);
    assert_eq!(opacity(&window, PANEL).unwrap_or(0.0), 0.0);
    assert_eq!(opacity(&window, DIM).unwrap_or(0.0), 0.0);
}

/// A blur only reaches what is drawn in its own layer. An early version of this fade wrapped the
/// panel, which left the glass blurring nothing until the fade ended.
#[cfg(target_os = "linux")]
#[test]
fn the_glass_samples_the_window_in_every_frame_of_the_fade() {
    let mut window = window(true);
    let mut fading = 0;
    for step in 0..80 {
        match step {
            0 => toggle(&mut window),
            40 => key(&mut window, Key::Escape),
            _ => {}
        }
        window.frame(FRAME);
        let Some(([_, _, width, _], shown)) = window.presented(PANEL) else {
            assert!(step >= 40, "missing at {step}");
            continue;
        };
        if shown < 0.01 {
            continue;
        }
        fading += usize::from(shown < 0.99);
        let mut depth = 0;
        let mut blurs = Vec::new();
        for draw in &window.instances {
            match draw.kind() {
                Some(Kind::Layer) => depth += 1,
                Some(Kind::LayerEnd) => depth -= 1,
                Some(Kind::BackdropBlur) if (draw.rect[2] - width).abs() < 2.0 => {
                    blurs.push(depth);
                }
                _ => {}
            }
        }
        assert_eq!(blurs, [0], "frame {step}, {shown} visible");
    }
    assert!(fading > 10, "only {fading} frames were part way");
}

#[test]
fn the_new_tab_panel_does_not_cut_off_its_own_shadow() {
    let mut window = window(false);
    toggle(&mut window);
    settle(&mut window);
    let [x, y, width, height] = window.presented(PANEL).unwrap().0;
    let reach = window
        .instances
        .iter()
        .filter(|draw| draw.kind() == Some(Kind::Shadow) && (draw.rect[2] - width).abs() < 100.0)
        .filter(|draw| draw.clip[0] < x && draw.clip[1] < y)
        .filter(|draw| draw.clip[2] > x + width && draw.clip[3] > y + height)
        .count();
    assert_eq!(reach, crate::ui::theme::OMNIBOX_DEPTH.len());
}

#[test]
fn the_dim_covers_the_window_during_fade_and_resize() {
    let mut window = window(false);
    toggle(&mut window);
    for size in [(1000.0, 700.0), (800.0, 600.0)] {
        window.set_viewport(size, 1.0);
        window.frame(FRAME);
        let elements = window.elements();
        let find = |key| {
            elements
                .iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
        };
        let dim = find(DIM);
        assert_eq!(dim.radius, 0.0);
        assert_eq!(dim.rect, find("window").rect);
        let place = find("omnibox-place");
        assert!(place.clips);
        assert_eq!(place.rect, dim.rect);
    }
}

#[test]
fn only_new_tab_mode_uses_the_stronger_dim() {
    use crate::ui::theme;

    for shortcut in [
        Shortcut::NewTab,
        Shortcut::FocusOmnibox,
        Shortcut::SearchBookmarks,
        Shortcut::OpenPeek,
    ] {
        let mut window = window(false);
        window.update(|state, tx| dispatch(state, shortcut, tx));
        settle(&mut window);
        let elements = window.elements();
        let dim = elements.iter().find(|el| el.key.as_deref() == Some(DIM));
        let expected = if shortcut == Shortcut::NewTab {
            theme::OMNIBOX_SCRIM_DARK
        } else {
            theme::for_window(&window.state, true).overlay_scrim.a
        };
        assert_eq!(dim.unwrap().fill.a, expected, "{shortcut:?}");
    }
}

#[test]
fn increased_contrast_gives_the_new_tab_panel_its_full_border() {
    let mut window = window(false);
    toggle(&mut window);
    settle(&mut window);
    let edge = |window: &Runtime<AppState>| {
        let elements = window.elements();
        let panel = elements.iter().find(|el| el.key.as_deref() == Some(PANEL));
        panel.unwrap().border_color.unwrap().a
    };
    let lit = edge(&window);
    window.set_system_increased_contrast(true);
    settle(&mut window);
    let full = edge(&window);
    assert!(lit < 0.5 && full > 0.5, "{lit} to {full}");
}

#[test]
fn the_list_grows_at_once_and_shrinks_smoothly() {
    let mut window = window(false);
    toggle(&mut window);
    settle(&mut window);
    let height = |window: &Runtime<AppState>| window.presented(PANEL).unwrap().0[3];
    let empty = height(&window);
    key(&mut window, Key::Text("tra".into()));
    window.frame(FRAME);
    let grown = height(&window);
    assert!(grown > empty + 100.0, "{empty} to {grown}");
    settle(&mut window);
    assert_eq!(height(&window), grown, "a longer list has its room at once");

    key(&mut window, Key::Text("m".into()));
    window.frame(FRAME);
    let shrinking = height(&window);
    assert!(
        window
            .presented(&format!(
                "omnibox-result-{}",
                window.state.suggestions().len()
            ))
            .is_none(),
        "rows that no longer match go at once"
    );
    settle(&mut window);
    let settled = height(&window);
    assert!(settled < grown, "{grown} to {settled}");
    assert!(
        shrinking > settled && shrinking <= grown,
        "{grown}, {shrinking}, {settled}"
    );
}

#[test]
fn switching_to_bookmarks_gives_the_list_its_full_height_at_once() {
    check_bookmark_round_trip(window(false));
}

#[test]
fn leaving_empty_bookmarks_eases_away_the_status_row() {
    let state = AppState::new(Some("https://one.example/"));
    check_bookmark_round_trip(motion_window(state, false));
}

fn check_bookmark_round_trip(mut window: Runtime<AppState>) {
    toggle(&mut window);
    settle(&mut window);
    let height = |window: &Runtime<AppState>| window.presented(PANEL).unwrap().0[3];
    let empty = height(&window);
    key(&mut window, Key::Tab);
    window.frame(FRAME);
    let first = height(&window);
    assert!(first > empty, "{empty} to {first}");
    settle(&mut window);
    assert_eq!(height(&window), first);

    key(&mut window, Key::Tab);
    window.frame(FRAME);
    assert!(height(&window) > empty);
    settle(&mut window);
    assert_eq!(height(&window), empty);
}

#[test]
fn one_highlight_moves_between_the_rows() {
    for reduced in [false, true] {
        let mut window = window(false);
        window.set_system_reduced_motion(reduced);
        toggle(&mut window);
        settle(&mut window);
        key(&mut window, Key::Text("tra".into()));
        settle(&mut window);
        let top = |window: &Runtime<AppState>, key: &str| window.presented(key).unwrap().0[1];
        let from = top(&window, HIGHLIGHT);
        assert_eq!(from, top(&window, "omnibox-result-0"));
        key(&mut window, Key::Down);
        window.frame(FRAME);
        let to = top(&window, "omnibox-result-1");
        let moving = top(&window, HIGHLIGHT);
        if reduced {
            assert_eq!(moving, to);
        } else {
            assert!(moving > from && moving < to, "{from}, {moving}, {to}");
        }
        settle(&mut window);
        assert_eq!(top(&window, HIGHLIGHT), to);
    }
}

/// AppKit draws the panel's glass itself, at its full size and strength, for as long as the panel
/// is open. Resizing it would rebuild its swapchain in every frame.
#[cfg(target_os = "macos")]
#[test]
fn liquid_glass_stays_native_while_the_new_tab_panel_slides_in() {
    let mut window = window(true);
    toggle(&mut window);
    let mut size = None;
    let mut tops = Vec::new();
    for _ in 0..40 {
        window.frame(FRAME);
        let [_, y, width, height] = window.presented(PANEL).unwrap().0;
        assert_eq!(*size.get_or_insert([width, height]), [width, height]);
        assert!(window.system_materials().iter().any(|material| {
            material.material == elaris_ui::SystemMaterial::Glass
                && (material.rect[2] - width).abs() < 0.5
        }));
        tops.push(y);
    }
    assert!(tops.first() < tops.last(), "{tops:?}");
    let height = |window: &Runtime<AppState>| window.presented(PANEL).unwrap().0[3];
    key(&mut window, Key::Text("tra".into()));
    settle(&mut window);
    let grown = height(&window);
    key(&mut window, Key::Text("m".into()));
    window.frame(FRAME);
    let shrunk = height(&window);
    assert!(shrunk < grown, "{grown} to {shrunk}");
    settle(&mut window);
    assert_eq!(height(&window), shrunk, "native glass changes size once");
    key(&mut window, Key::Escape);
    window.frame(FRAME);
    assert_eq!(opacity(&window, PANEL).unwrap_or(0.0), 0.0);
    assert!(opacity(&window, DIM).unwrap() > 0.0, "the dim still fades");
}
