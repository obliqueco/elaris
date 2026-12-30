// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{
    El, Key, ScrollSpec, col, el, row, text,
    tok::{radius, space, type_},
};

use super::focus_key;
use crate::{
    app::AppState,
    tab::{Tab, TabId, TabSection},
    ui::{
        components::tab_panel::{ROW, TabRows, tab_panel},
        theme::{self, Theme},
    },
};

pub(crate) const PICKER: &str = "split-tab-picker";
const RESULTS: &str = "split-picker-results";
/// The narrowest pane whose picker footer fits its key hints; narrower ones show only buttons.
const HINTS_WIDTH: f32 = 440.0;

fn choice_key(id: TabId) -> String {
    format!("split-choice-{}", id.raw())
}

pub(super) fn view(state: &AppState, theme: &Theme, side: usize) -> El {
    let tabs: Vec<_> = state.split_candidates().collect();
    let mut list = col()
        .key(RESULTS)
        .shrink()
        .w_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let selected = state
        .split_selection
        .filter(|&id| tabs.iter().any(|tab| tab.id() == id));
    let count = tabs.len();
    let mut groups = 0;
    for group in tabs.chunk_by(|a, b| a.section() == b.section()) {
        groups += 1;
        let (name, key) = match group[0].section() {
            TabSection::Favourite => ("Favourites", "split-favourites"),
            TabSection::Pinned => ("Pinned tabs", "split-pinned"),
            TabSection::Regular => ("Tabs", "split-regular"),
        };
        let ids: Vec<_> = group.iter().map(|tab| tab.id()).collect();
        let choices = TabRows {
            key,
            tabs: &ids,
            selected,
            full_address: false,
            option_key: choice_key,
        }
        .build(state, theme, move |entry, tab| {
            let id = tab.id();
            entry
                .on_pointer_move_local(move |state: &mut AppState, _, tx| {
                    if state.split_selection == Some(id) {
                        tx.live_only();
                    } else {
                        state.split_selection = Some(id);
                    }
                })
                .on_press_tx(move |state: &mut AppState, tx| {
                    state.place_split_tab(id, side);
                    tx.focus(focus_key(&state.browser), false);
                })
        });
        list = list
            .child(
                text(name)
                    .font(type_::LABEL)
                    .color(theme.text_muted)
                    .px(space::S3)
                    .h(theme::ROW_HEIGHT / 2.0),
            )
            .child(choices);
    }
    let key = if state.split_picker_side() == Some(side) {
        PICKER.to_owned()
    } else {
        format!("{PICKER}-{side}")
    };
    let mut panel = tab_panel(&key, theme)
        .min_h(0.0)
        .shrink()
        .gap(space::S2)
        .focusable(true)
        .no_focus_ring()
        .label("Choose a tab for Split View")
        .on_key(move |state: &mut AppState, event, tx| {
            match event.key {
                Key::Escape => {
                    state.browser.cancel_split_picker(side);
                    tx.focus(focus_key(&state.browser), false);
                    tx.animated();
                }
                Key::Up | Key::Down | Key::Home | Key::End => {
                    let tabs: Vec<_> = state.split_candidates().map(Tab::id).collect();
                    if !tabs.is_empty() {
                        let last = tabs.len() - 1;
                        let current = tabs
                            .iter()
                            .position(|&id| state.split_selection == Some(id));
                        let index = match event.key {
                            Key::Home => 0,
                            Key::End => last,
                            Key::Up => current.map_or(last, |i| i.saturating_sub(1)),
                            _ => current.map_or(0, |i| (i + 1).min(last)),
                        };
                        tx.scroll_into_view_in(RESULTS, choice_key(tabs[index]));
                        state.split_selection = Some(tabs[index]);
                    }
                }
                Key::Enter => {
                    if tx.key_repeat() {
                        return true;
                    }
                    if let Some(id) = state.split_selection {
                        if !state.split_candidates().any(|tab| tab.id() == id) {
                            return true;
                        }
                        state.place_split_tab(id, side);
                        tx.focus(focus_key(&state.browser), false);
                    } else if state.split_candidates().next().is_none() {
                        crate::app::new_tab(state, tx);
                    }
                }
                _ => return false,
            }
            true
        });
    if let Some(selected) = selected {
        panel = panel.active_descendant(choice_key(selected));
    }
    if count > 0 {
        let height =
            (count as f32 * ROW + groups as f32 * (theme::ROW_HEIGHT / 2.0)).min(6.0 * ROW);
        panel = panel.child(list.h(height));
    }
    let caps = |keys: &[&str]| {
        crate::ui::components::keycap::keycaps(
            theme,
            &keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>(),
        )
    };
    let button = |label: &str, color, keys: Option<&[&str]>| {
        row()
            .gap(space::S2)
            .center_y()
            .px(space::S3)
            .py(space::S2)
            .radius(radius::MD)
            .hover(theme.hover)
            .child(text(label).font(type_::LABEL).color(color))
            .children(keys.map(caps))
    };
    let hints = state
        .browser
        .displayed_split()
        .is_some_and(|split| split.pane_rect(state.split_rect, side)[2] >= HINTS_WIDTH);
    // Enter places the selected tab, or opens a new one when there is nothing to choose.
    let mut footer = row()
        .w_full()
        .gap(space::S2)
        .center_y()
        .child(
            button(
                "New Tab",
                theme.text,
                (hints && count == 0 && state.split_selection.is_none()).then_some(&["Enter"][..]),
            )
            .on_press_tx(crate::app::new_tab),
        )
        .child(
            button("Cancel", theme.text_muted, hints.then_some(&["Esc"][..])).on_press_tx(
                move |state: &mut AppState, tx| {
                    state.browser.cancel_split_picker(side);
                    tx.focus(focus_key(&state.browser), false);
                    tx.animated();
                },
            ),
        );
    if hints && selected.is_some() {
        footer = footer.child(el().grow(1.0)).child(
            row()
                .gap(space::S2)
                .center_y()
                .px(space::S3)
                .child(caps(&["Enter"]))
                .child(text("to place").font(type_::LABEL).color(theme.text_muted)),
        );
    }
    let panel = panel.child(footer);
    col()
        .w_full()
        .h_full()
        .min_w(0.0)
        .padding(space::S3)
        .center()
        .child(panel)
}
