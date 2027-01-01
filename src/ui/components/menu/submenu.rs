// SPDX-License-Identifier: GPL-3.0-only

//! Cascading submenus for the in-window context menu. The submenu lives beside the parent
//! panel in the overlay layer so the parent's scrolling viewport cannot clip it.

use std::time::Duration;

use elaris_ui::tok::type_;
use elaris_ui::{Align, El, HasPopup, Key, KeyEvent, Side, Tx, el, icon, text};

use super::{Entry, Submenu, item::Slot, surface};
use crate::app::AppState;
use crate::ui::{
    icons,
    theme::{self, MenuStyle},
};

const SWITCH_DELAY: Duration = Duration::from_millis(50);

fn row_key(menu: &str, index: impl std::fmt::Display) -> String {
    format!("{menu}-item{index}")
}

fn panel_key(menu: &str, index: usize) -> String {
    format!("{menu}-submenu{index}")
}

fn is_open(state: &AppState, menu: &str, index: usize) -> bool {
    state
        .open_menu_submenu
        .as_ref()
        .is_some_and(|(open, row)| open == menu && *row == index)
}

/// Opens the submenu titled `title` of the drawn `menu` and returns the prefix of its row keys.
/// Rows come and go with the window's profile, so tests find them by name.
#[cfg(test)]
pub(crate) fn open_titled(
    runtime: &mut elaris_ui::Runtime<AppState>,
    menu: &str,
    title: &str,
) -> String {
    let prefix = row_key(menu, "");
    let index = runtime
        .elements()
        .into_iter()
        .filter(|element| !element.exiting && element.label.as_deref() == Some(title))
        .find_map(|element| element.key?.strip_prefix(&prefix)?.parse::<usize>().ok())
        .unwrap_or_else(|| panic!("no {title} in {menu}"));
    runtime.update(|state, _| state.open_menu_submenu = Some((menu.to_owned(), index)));
    row_key(&panel_key(menu, index), "")
}

pub(super) fn active(
    state: &AppState,
    menu: &str,
    entries: &mut [Entry],
) -> Option<(usize, Submenu)> {
    let (open, index) = state.open_menu_submenu.as_ref()?;
    if open != menu {
        return None;
    }
    match entries.get_mut(*index)? {
        Entry::Submenu(nested) => Some((
            *index,
            Submenu {
                title: nested.title.clone(),
                icon: nested.icon,
                entries: std::mem::take(&mut nested.entries),
                search: nested.search.take(),
            },
        )),
        _ => None,
    }
}

fn leave(state: &mut AppState, menu: &str, index: usize, destination: &str, tx: &mut Tx) {
    if is_open(state, menu, index) && !tx.is_hovered(destination) {
        state.open_menu_submenu = None;
        tx.animated();
    }
}

fn open(state: &mut AppState, menu: &str, index: usize, focus: bool, tx: &mut Tx) {
    if !is_open(state, menu, index) {
        state.open_menu_submenu = Some((menu.to_owned(), index));
        tx.animated();
    }
    // The panel hands focus to its search field, else its first row that can be picked.
    if focus {
        tx.focus(format!("{}-menu", panel_key(menu, index)), true);
    }
}

pub(super) fn trigger_row(
    menu: &str,
    index: usize,
    nested: &Submenu,
    slot: Slot,
    state: &AppState,
    style: MenuStyle<'_>,
) -> El {
    let theme = style.theme;
    let mut trigger = super::menu_row(style);
    if let Some(glyph) = nested.icon {
        trigger = trigger.child(
            icon(glyph, theme::MENU_ICON)
                .color(theme.icon)
                .a11y_hidden(),
        );
    } else if slot != Slot::None {
        trigger = trigger.child(el().w(theme::MENU_ICON).a11y_hidden());
    }
    let trigger = trigger
        .child(
            text(nested.title.clone())
                .font(type_::BODY)
                .color(style.text)
                .single_line()
                .a11y_hidden(),
        )
        .child(el().grow(1.0));
    bind_trigger(trigger, menu, index, nested.title(), state, style)
}

impl Submenu {
    pub(crate) fn header(
        self,
        key: &str,
        trigger: El,
        state: &AppState,
        style: MenuStyle<'_>,
        layer: &mut Vec<El>,
    ) -> El {
        let trigger = bind_trigger(trigger, key, 0, self.title(), state, style);
        if is_open(state, key, 0) {
            layer.push(panel(key, 0, self, state, style));
        }
        trigger
    }
}

fn bind_trigger(
    trigger: El,
    menu: &str,
    index: usize,
    title: &str,
    state: &AppState,
    style: MenuStyle<'_>,
) -> El {
    let theme = style.theme;
    let expanded = is_open(state, menu, index);
    let menu = menu.to_owned();
    let hover = menu.clone();
    let press = menu.clone();
    let target = format!("{}-menu", panel_key(&menu, index));
    // Crossing another trigger on the way to the open panel shouldn't switch menus.
    let mut trigger = trigger.hover_safe_corridor(target.clone());
    if !expanded && state.open_menu_submenu.is_some() {
        trigger = trigger.hover_delays(SWITCH_DELAY, Duration::ZERO);
    }
    trigger
        .key(row_key(&menu, index))
        .role("menuitem")
        .label(title)
        .has_popup(HasPopup::Menu)
        .expanded(expanded)
        .radius(style.row_radius())
        .continuous_corners()
        .fill(if expanded {
            style.hover
        } else {
            elaris_ui::Color::TRANSPARENT
        })
        .hover(style.hover)
        .press(style.press)
        .focus_highlight(style.focus)
        .focusable(true)
        .child(
            icon(&icons::CHEVRON_RIGHT, theme::MENU_ICON)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
        .on_hover_change(move |state: &mut AppState, inside, tx| {
            if inside {
                open(state, &hover, index, false, tx);
            } else {
                leave(state, &hover, index, &target, tx);
            }
        })
        .on_press_tx(move |state: &mut AppState, tx| open(state, &press, index, true, tx))
        .on_key(move |state: &mut AppState, event: &KeyEvent, tx| {
            if event.key != Key::Right {
                return false;
            }
            open(state, &menu, index, true, tx);
            true
        })
}

pub(super) fn panel(
    menu: &str,
    index: usize,
    nested: Submenu,
    state: &AppState,
    style: MenuStyle<'_>,
) -> El {
    let anchor = row_key(menu, index);
    let return_to = anchor.clone();
    let hover = menu.to_owned();
    let key = panel_key(menu, index);
    let side = Side::Right;
    super::panel(
        nested.entries,
        (None, nested.search),
        &key,
        theme::MENU_MIN_WIDTH,
        state,
        style,
        (surface::origin(side, Align::Start), side),
    )
    .anchored_fit(anchor.clone(), side, Align::Start, style.submenu_gap)
    .popup_window()
    .offset(0.0, if style.context { -style.inset } else { 0.0 })
    .hover_safe_corridor(anchor.clone())
    .on_hover_change(move |state: &mut AppState, inside, tx| {
        if !inside {
            leave(state, &hover, index, &anchor, tx);
        }
    })
    .on_key(move |state: &mut AppState, event: &KeyEvent, tx| {
        if !matches!(event.key, Key::Left | Key::Escape) {
            return false;
        }
        state.open_menu_submenu = None;
        tx.focus(&return_to, true);
        tx.animated();
        true
    })
}
