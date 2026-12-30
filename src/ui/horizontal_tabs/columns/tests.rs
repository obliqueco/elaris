// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ui::horizontal_tabs::{SCROLL, key};
use elaris_core::settings::TabLayout;
use elaris_ui::{Env, Runtime, WheelEvent};

fn strip() -> Runtime<AppState> {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_horizontal_connected_tabs(true);
    for index in 1..360 {
        state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    for (i, section) in [(0, TabSection::Favourite), (1, TabSection::Pinned)] {
        let id = state.browser.tabs()[i].id();
        state.browser.move_tab_to(id, section, 0).unwrap();
    }
    state.activate(state.browser.tabs()[2].id());
    let mut window = Runtime::new(state, crate::ui::view, (820.0, 640.0), Env::default());
    window.poll = Some(crate::app::poll);
    window.check_live_only(false);
    settle(&mut window);
    window
}

fn settle(window: &mut Runtime<AppState>) {
    for _ in 0..20 {
        window.frame(0.05);
    }
}

fn check_visible(window: &Runtime<AppState>) -> Vec<TabId> {
    let [left, _, width, _] = window.presented(SCROLL).unwrap().0;
    let tabs = window.state.browser.shown_tabs();
    let mut mounted = 0;
    let visible = tabs
        .iter()
        .filter_map(|tab| {
            let [x, _, w, _] = window.presented(&key(tab.id()))?.0;
            mounted += 1;
            (x >= left - 0.5 && x + w <= left + width + 0.5).then_some(tab.id())
        })
        .collect::<Vec<_>>();
    assert!(mounted < 100, "mounted {mounted} of {}", tabs.len());
    assert!(visible.len() > 10);
    let expected = format!("+{}", tabs.len() - visible.len());
    let badge = window
        .elements()
        .into_iter()
        .find(|el| el.key.as_deref() == Some("tab-overflow-count"))
        .unwrap();
    assert_eq!(badge.text.as_deref(), Some(expected.as_str()));
    visible
}

#[test]
fn windowed_icons_remount_and_reveal_unmounted_tabs_from_keyboard_and_overflow() {
    let mut window = strip();
    let first = window.state.browser.tabs()[0].id();
    let last = window.state.browser.tabs().last().unwrap().id();
    assert!(check_visible(&window).contains(&first));
    assert!(window.presented(&key(last)).is_none());
    let stats = window.stats;
    let [x, y, w, h] = window.presented(SCROLL).unwrap().0;
    for _ in 0..24 {
        window.wheel_event(
            WheelEvent::new(-123.0, 0.0)
                .at(x + w / 2.0, y + h / 2.0)
                .precise(true),
        );
        window.frame(1.0 / 144.0);
        check_visible(&window);
    }
    assert!(window.stats.remounts > stats.remounts);
    assert_eq!(window.stats.rebuilds, stats.rebuilds);
    window.update(|state, tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::SelectLastTab, tx);
    });
    settle(&mut window);
    assert!(check_visible(&window).contains(&last));
    let [left, _, width, _] = window.presented(&key(last)).unwrap().0;
    assert!(left + width + theme::ICON_BUTTON_RADIUS <= x + w + 0.5);
    for key in ["tab-overflow", "tab-overflow-item0"] {
        let [x, y, w, h] = window.presented(key).unwrap().0;
        window.pointer_down(x + w / 2.0, y + h / 2.0);
        window.pointer_up(x + w / 2.0, y + h / 2.0);
        settle(&mut window);
    }
    assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(first));
    assert!(check_visible(&window).contains(&first));
}

#[test]
fn resizing_keeps_a_visible_selection_on_screen_at_each_step() {
    for index in [180, 359] {
        let mut window = strip();
        window.set_viewport((1160.0, 640.0), 1.25);
        let selected = window.state.browser.tabs()[index].id();
        window.update(|state, _| {
            let [a, b] = [6, 7].map(|i| state.browser.tabs()[i].id());
            state.browser.create_folder(&[a, b], "Work").unwrap();
            state.activate(selected);
        });
        settle(&mut window);
        assert!(check_visible(&window).contains(&selected));
        for step in 1..=30 {
            let width = 1160.0 - step as f32 * 14.0;
            window.set_viewport((width, 640.0), 1.25);
            window.frame(1.0 / 144.0);
            let [left, _, w, _] = window.presented(SCROLL).unwrap().0;
            let [x, _, tab, _] = window.presented(&key(selected)).unwrap().0;
            assert!(
                x >= left - 0.5 && x + tab + theme::ICON_BUTTON_RADIUS <= left + w + 0.5,
                "index {index}, step {step}: {x}+{tab} in {left}+{w}"
            );
            assert!(check_visible(&window).contains(&selected));
        }
    }
}

#[test]
fn resizing_does_not_undo_a_manual_scroll_away_from_the_selection() {
    for simultaneous in [false, true] {
        let mut window = strip();
        let selected = window.state.browser.tabs()[180].id();
        window.update(|state, _| state.activate(selected));
        settle(&mut window);
        assert!(check_visible(&window).contains(&selected));
        let offset = |window: &Runtime<AppState>| window.state.tab_drag.scroll_live().get()[0];
        let before = offset(&window);
        let [x, y, w, h] = window.presented(SCROLL).unwrap().0;
        window.wheel_event(
            WheelEvent::new(240.0, 0.0)
                .at(x + w / 2.0, y + h / 2.0)
                .precise(true),
        );
        if !simultaneous {
            settle(&mut window);
            assert!(!check_visible(&window).contains(&selected));
        }
        window.set_viewport((740.0, 640.0), 1.0);
        settle(&mut window);
        assert!(!check_visible(&window).contains(&selected));
        assert!(
            (offset(&window) - (before - 240.0)).abs() < 1.0,
            "simultaneous={simultaneous}"
        );
    }
}

#[test]
fn four_digit_overflow_counts_fit_as_the_strip_scrolls() {
    let mut window = strip();
    window.set_system_reduced_motion(true);
    // Keep the same tab capacity on Windows, where the native caption occupies a wider strip.
    let mut width = theme::WINDOW_MIN_SIZE.0;
    if cfg!(target_os = "windows") {
        width += elaris_ui::Titlebar::CAPTION_BUTTON_WIDTH;
    }
    window.set_viewport((width, 395.0), 2.0);
    window.update(|state, _| {
        for _ in state.browser.tabs().len()..1018 {
            state.browser.open_tab("tab.example").unwrap();
        }
    });
    settle(&mut window);
    let [x, y, w, h] = window.presented(SCROLL).unwrap().0;
    let [_, _, width, _] = window.presented("tab-overflow-count").unwrap().0;
    let before = window.stats.rebuilds;
    for _ in 0..12 {
        window.wheel_event(
            WheelEvent::new(-7.0, 0.0)
                .at(x + w / 2.0, y + h / 2.0)
                .precise(true),
        );
        window.frame(1.0 / 144.0);
        let visible = check_visible(&window);
        let hidden = window.state.browser.tabs().len() - visible.len();
        assert!(hidden >= 1000, "the badge must still have four digits");
        let count = format!("+{hidden}");
        let style = elaris_ui::tok::type_::LABEL.features("'tnum' 1");
        assert!(
            elaris_ui::text::advance(&count, style) <= width + 0.5,
            "{count} in {width}pt"
        );
    }
    assert_eq!(window.stats.rebuilds, before);
}

#[test]
fn dragging_a_remounted_tab_preserves_the_press_and_reorders_the_correct_icons() {
    let mut window = strip();
    let active = window.state.browser.tabs()[205].id();
    window.update(|state, _| {
        let [a, b] = [3, 4].map(|i| state.browser.tabs()[i].id());
        state.browser.create_folder(&[a, b], "Group").unwrap();
        state.activate(active);
    });
    settle(&mut window);
    let visible = check_visible(&window);
    assert!(visible.contains(&active));
    let (id, target) = (visible[2], visible[7]);
    let [x, y, w, h] = window.presented(&key(id)).unwrap().0;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    let [left, _, width, _] = window.presented(&key(target)).unwrap().0;
    let end = left + width;
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move((x + end) / 2.0, y);
    window.frame(0.016);
    window.pointer_move(end, y);
    window.frame(0.016);
    assert!(window.state.tab_drag.is_dragging());
    window.pointer_up(end, y);
    settle(&mut window);
    let tabs = window.state.browser.shown_tabs();
    let slot = |id| tabs.iter().position(|tab| tab.id() == id).unwrap();
    assert_eq!(slot(id), slot(target) + 1);
    assert!(check_visible(&window).contains(&id));
}

#[test]
fn keyboard_focus_continues_past_the_first_mounted_icons() {
    use elaris_ui::{Key, KeyEvent, Mods};

    let mut window = strip();
    window.set_full_keyboard_access(true);
    window.set_system_reduced_motion(true);
    let first = window.state.browser.tabs()[2].id();
    let end = window.state.browser.tabs()[54].id();
    assert!(window.presented(&key(end)).is_none());
    window.update(|state, tx| {
        let [a, b, c, d] = [16, 17, 32, 33].map(|i| state.browser.tabs()[i].id());
        state.browser.create_folder(&[a, b], "Group").unwrap();
        state.browser.begin_split(c, 0);
        state.browser.place_split(d, 1);
        state.activate(first);
        tx.focus(key(first), true);
    });
    settle(&mut window);
    let mut next = 3;
    for _ in 0..110 {
        window.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        window.frame(1.0 / 60.0);
        let Some(focused) = window
            .elements()
            .into_iter()
            .find(|el| el.focused && el.role == "tab")
        else {
            continue;
        };
        let expected = window.state.browser.tabs()[next].id();
        assert_eq!(focused.key, Some(key(expected)));
        if expected == end {
            break;
        }
        next += 1;
    }
    settle(&mut window);
    let focused = window
        .elements()
        .into_iter()
        .find(|el| el.focused)
        .and_then(|el| el.key);
    assert_eq!(focused, Some(key(end)));
    assert!(check_visible(&window).contains(&end));
}

#[test]
fn switching_between_icons_folders_and_splits_keeps_reveal_targets() {
    let mut window = strip();
    window.check_live_only(true);
    let [a, b, c, other] = [180, 181, 182, 250].map(|i| window.state.browser.tabs()[i].id());
    window.update(|state, _| {
        let folder = state.browser.create_folder(&[a, b, c], "Group").unwrap();
        state.browser.set_folder_collapsed(folder, true);
        state.activate(other);
    });
    settle(&mut window);
    assert!(window.presented(&key(a)).is_none());
    assert!(check_visible(&window).contains(&other));
    let [x, _, w, _] = window.presented(SCROLL).unwrap().0;
    let [left, _, width, _] = window.presented(&key(other)).unwrap().0;
    assert!(left >= x - 0.5 && left + width <= x + w + 0.5);
    window.update(|state, _| {
        let folder = state.browser.tab(a).unwrap().folder().unwrap();
        state.browser.ungroup_folder(folder);
        state.activate(b);
    });
    settle(&mut window);
    assert!(check_visible(&window).contains(&b));
    window.update(|state, _| state.place_split_tab(c, 1));
    settle(&mut window);
    for id in [b, c] {
        let [left, _, width, _] = window.presented(&key(id)).unwrap().0;
        assert!(left >= x - 0.5 && left + width <= x + w + 0.5);
    }
    window.update(|state, _| state.activate(other));
    settle(&mut window);
    assert!(window.presented(&key(c)).is_none());
    window.update(|state, _| state.activate(c));
    settle(&mut window);
    let visible = check_visible(&window);
    assert!(visible.contains(&b) && visible.contains(&c));
    assert!(window.live_only_warnings().is_empty());
}

#[test]
fn a_parked_split_across_spaces_reveals_its_visible_tab_alone() {
    let mut window = strip();
    let [favourite, first, target] = [0, 2, 180].map(|i| window.state.browser.tabs()[i].id());
    window.update(|state, _| {
        let browser = &mut state.browser;
        let other = browser
            .create_space("Work", None, None, browser.active_profile())
            .unwrap();
        browser.begin_split(favourite, 0);
        browser.place_split(target, 1);
        browser.focus_space(other);
        browser
            .move_tab_to(favourite, TabSection::Regular, 0)
            .unwrap();
        state.activate(first);
    });
    settle(&mut window);
    assert!(window.presented(&key(target)).is_none());
    window.update(|state, _| state.activate(target));
    settle(&mut window);
    assert!(check_visible(&window).contains(&target));
    assert!(window.presented(&key(favourite)).is_none());
}

#[test]
fn a_split_wider_than_the_strip_reveals_the_selected_pane_and_keeps_it_on_resize() {
    let mut window = strip();
    window.set_system_reduced_motion(true);
    let ids: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    let panes = &ids[180..208];
    window.update(|state, _| {
        state.browser.set_split_view_limit(panes.len());
        state.browser.begin_split(panes[0], 0);
        for (index, &id) in panes.iter().enumerate().skip(1) {
            state.browser.place_split(id, index);
        }
        state.activate(ids[2]);
    });
    settle(&mut window);
    assert!(window.presented(&key(panes[0])).is_none());
    let last = *panes.last().unwrap();
    for id in [panes[0], last] {
        window.update(|state, _| state.activate(id));
        settle(&mut window);
        assert!(check_visible(&window).contains(&id));
    }
    window.set_viewport((theme::WINDOW_MIN_SIZE.0, 640.0), 1.0);
    settle(&mut window);
    assert!(check_visible(&window).contains(&last));
}

#[test]
fn renaming_an_unmounted_folder_reveals_its_chip_and_focuses_the_field() {
    let mut window = strip();
    let id = window.state.browser.tabs()[230].id();
    window.update(|state, _| {
        state.browser.create_folder(&[id], "Work").unwrap();
    });
    settle(&mut window);
    let folder = window.state.browser.tab(id).unwrap().folder().unwrap();
    let chip = crate::ui::sidebar::tabs::folder_key(folder);
    assert!(window.presented(&chip).is_none());
    window.update(|state, tx| state.start_folder_rename(folder, tx));
    settle(&mut window);
    let [x, _, w, _] = window.presented(&chip).unwrap().0;
    let [left, _, width, _] = window.presented(SCROLL).unwrap().0;
    assert!(x >= left - 0.5 && x + w <= left + width + 0.5);
    let focused = window
        .elements()
        .into_iter()
        .find(|el| el.focused)
        .and_then(|el| el.key);
    assert_eq!(focused, Some(format!("folder-name-{}", folder.raw())));
}

#[test]
#[ignore = "manual horizontal strip rebuild timing"]
fn mixed_strip_construction() {
    use super::super::folders::BUILT;
    for split in [false, true] {
        let mut window = strip();
        window.set_system_reduced_motion(true);
        window.update(|state, _| {
            let [a, b] = [6, 7].map(|i| state.browser.tabs()[i].id());
            if split {
                state.browser.begin_split(a, 0);
                state.browser.place_split(b, 1);
            } else {
                state.browser.create_folder(&[a, b], "Group").unwrap();
            }
        });
        settle(&mut window);
        let mut times = Vec::new();
        let before = window.stats.rebuilds;
        BUILT.set(0);
        for _ in 0..31 {
            let start = std::time::Instant::now();
            window.update(|_, _| {});
            window.frame(1.0 / 60.0);
            times.push(start.elapsed());
        }
        times.sort_unstable();
        let rebuilds = window.stats.rebuilds - before;
        let case = if split { "split" } else { "folder" };
        eprintln!(
            "{case}: {rebuilds} rebuilds, {} holders, median {:?}",
            BUILT.get(),
            times[15]
        );
    }
}
