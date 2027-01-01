// SPDX-License-Identifier: GPL-3.0-only

//! System context menus on macOS and for screen readers on other supported platforms.
//!
//! A view cannot open a menu, so [`Menu::build`](super::Menu::build) queues the request and
//! [`present`], which runs where a `Tx` is at hand, shows it. Choosing a row, or dismissing the
//! menu, runs the same handlers the in-window panel would, as long as the state still has that
//! menu open. The answer can arrive after the window has closed it, or opened another.

use elaris_ui::{PopupItem, PopupMenu, Tx};
use std::cell::{Cell, RefCell};

use super::item::Select;
use super::{Close, Current, Entry};
use crate::app::AppState;

pub(crate) fn enabled(state: &AppState) -> bool {
    // Tests inspect the rendered tree unless they explicitly request a platform menu.
    cfg!(all(elaris_ui = "macos", not(test))) && elaris_ui::popup_menu_supported()
        || screen_reader_menu(state)
}

pub(super) fn screen_reader_menu(state: &AppState) -> bool {
    #[cfg(test)]
    if FORCED.get() {
        return true;
    }
    state.native_menus.screen_reader.get() && elaris_ui::popup_menu_supported()
}

struct Request {
    at: (f32, f32),
    menu: PopupMenu,
    answer: Answer,
}

/// What a platform menu does once it closes.
struct Answer {
    /// What each row does, by the position its id names.
    picks: Vec<Option<Select>>,
    close: Option<Close>,
    current: Current,
}

impl Answer {
    /// Runs the row `picked` names, or the dismissal without one, then closes the menu unless the
    /// row already did. A menu the state no longer has open does neither.
    fn deliver(self, state: &mut AppState, picked: Option<&str>, tx: &mut Tx) {
        state.native_menus.showing.set(false);
        if !(self.current)(state) {
            if picked.is_some() {
                state.toasts.show(tx, "That menu has already closed");
            }
            // Nothing is queued while a menu shows, so one opened meanwhile still waits for a poll.
            tx.wake_after(std::time::Duration::ZERO);
            return;
        }
        // As a shortcut does: a tab that takes over after a close must not wait for an entrance.
        tx.instant();
        let select = picked
            .and_then(|id| id.parse::<usize>().ok())
            .and_then(|index| self.picks.get(index).cloned().flatten());
        if let Some(select) = select {
            select(state, tx);
        }
        // A pick ends the menu as it does in the window, and so does dismissing it. The row may
        // have opened another menu in its place.
        if (self.current)(state)
            && let Some(close) = self.close
        {
            close(state);
        }
    }
}

/// One window's platform menu, from the view that queues it to the platform's answer. Every window
/// draws and polls on the same thread, so each keeps its own. The view only borrows the state,
/// hence the cells.
#[derive(Default)]
pub(crate) struct NativeMenus {
    pub(crate) screen_reader: Cell<bool>,
    pub(super) platform_picker: Option<&'static str>,
    pending: RefCell<Option<Request>>,
    /// The platform menu tracks the pointer until it closes, and the view draws meanwhile.
    showing: Cell<bool>,
    /// Polls spent waiting for the view to queue the menu of an open context menu.
    waits: Cell<u8>,
}

impl NativeMenus {
    pub(crate) fn tracking(&self, dropdown: Option<&str>) -> bool {
        self.showing.get() || (dropdown.is_some() && self.platform_picker == dropdown)
    }
}

/// How many polls wait for the view to queue a menu, in case it never does, such as for a tab
/// that is no longer shown.
const MAX_WAITS: u8 = 3;

/// Queues the menu for the window's next [`present`], unless one is already showing there.
pub(super) fn request(
    menus: &NativeMenus,
    entries: &[Entry],
    at: (f32, f32),
    close: Option<Close>,
    current: Current,
) {
    if menus.showing.get() {
        return;
    }
    let (menu, picks) = popup(entries);
    *menus.pending.borrow_mut() = Some(Request {
        at,
        menu,
        answer: Answer {
            picks,
            close,
            current,
        },
    });
}

/// Shows the menu this window queued, unless `state` closed it since. Rows lead to their handlers;
/// dismissing the menu closes it.
///
/// A menu opens from state, and the view only queues it after this poll. `open` says one is
/// waiting, so the poll asks to run again once the view has drawn, rather than on the next input.
pub(crate) fn present(state: &AppState, tx: &mut Tx, open: bool) {
    let menus = &state.native_menus;
    if !enabled(state) {
        menus.pending.take();
        menus.waits.set(0);
        return;
    }
    let queued = menus.pending.take();
    let Some(request) = queued.filter(|request| (request.answer.current)(state)) else {
        if !open {
            menus.waits.set(0);
        } else if !menus.showing.get() && menus.waits.get() < MAX_WAITS {
            menus.waits.set(menus.waits.get() + 1);
            tx.wake_after(std::time::Duration::ZERO);
        }
        return;
    };
    menus.waits.set(0);
    menus.showing.set(true);
    let Request {
        at,
        mut menu,
        mut answer,
    } = request;
    for (action, chord) in crate::shortcuts::native_menu_bindings(state, tx) {
        let key = super::item::key_equivalent(chord);
        let primary =
            !chord.menu && !chord.control && !chord.alt_only && chord.function_number().is_none();
        let mods = elaris_ui::Mods {
            cmd: primary,
            logo: primary && cfg!(target_os = "macos"),
            ctrl: chord.control || (primary && !cfg!(target_os = "macos")),
            alt: chord.option,
            shift: chord.shift,
        };
        if menu.entries().iter().any(|entry| {
            matches!(entry,
                elaris_ui::PopupEntry::Item(row) if row.hidden_key() == Some((chord.key, mods))
                    || (key.is_some() && row.key_equivalent_shortcut() == key.as_ref())
            )
        }) {
            continue;
        }
        let id = answer.picks.len().to_string();
        menu = menu.item(
            PopupItem::new(id, crate::shortcuts::title(action))
                .hidden_key_equivalent(chord.key, mods),
        );
        answer.picks.push(Some(std::rc::Rc::new(move |state, tx| {
            crate::shortcuts::dispatch(state, action, tx);
        })));
    }
    tx.popup_menu(
        menu,
        at,
        move |state: &mut AppState, picked, tx: &mut Tx| answer.deliver(state, picked, tx),
    );
}

#[cfg(test)]
thread_local! {
    static FORCED: Cell<bool> = const { Cell::new(false) };
}

/// A platform menu the view queued, which a test answers in the platform's place.
#[cfg(test)]
pub(crate) struct QueuedMenu {
    menu: PopupMenu,
    answer: Answer,
}

/// Runs `body` with context menus going to the platform.
#[cfg(test)]
pub(crate) fn forced<T>(body: impl FnOnce() -> T) -> T {
    FORCED.set(true);
    let result = body();
    FORCED.set(false);
    result
}

/// The menu the window queues for the platform as it draws with one open. It takes the menu before
/// a poll could show it.
#[cfg(test)]
pub(crate) fn queued(runtime: &mut elaris_ui::Runtime<AppState>) -> QueuedMenu {
    forced(|| {
        runtime.update(|_, _| {});
        runtime.frame(1.0);
    });
    let queued = runtime.state.native_menus.pending.take();
    let Request { menu, answer, .. } = queued.expect("the view queues a menu");
    QueuedMenu { menu, answer }
}

/// The id of the enabled row titled `title`, in a submenu too.
#[cfg(test)]
pub(crate) fn row_id<'a>(menu: &'a PopupMenu, title: &str) -> Option<&'a str> {
    use elaris_ui::PopupEntry;
    menu.entries().iter().find_map(|entry| match entry {
        PopupEntry::Item(row) if row.title() == title && row.is_enabled() => Some(row.id()),
        PopupEntry::Submenu { menu, .. } => row_id(menu, title),
        _ => None,
    })
}

#[cfg(test)]
impl QueuedMenu {
    /// Chooses the row titled `title`, in a submenu too, or dismisses the menu without one.
    pub(crate) fn answer(self, state: &mut AppState, title: Option<&str>, tx: &mut Tx) {
        let picked = title.map(|title| {
            row_id(&self.menu, title).unwrap_or_else(|| panic!("no {title} in {:?}", self.menu))
        });
        self.answer.deliver(state, picked, tx);
    }
}

/// The rows as a platform menu: each row's id is its position, which `picks` answers. Group
/// labels have no native form, so they show as disabled rows, and stray separators are dropped.
fn popup(entries: &[Entry]) -> (PopupMenu, Vec<Option<Select>>) {
    let mut menu = PopupMenu::new();
    let mut picks = Vec::with_capacity(entries.len());
    append_entries(entries, &mut menu, &mut picks);
    (menu, picks)
}

fn append_entries(entries: &[Entry], menu: &mut PopupMenu, picks: &mut Vec<Option<Select>>) {
    // A separator waits for the row after it, so none leads, trails or doubles.
    let mut separator_due = false;
    let mut after_row = false;
    for entry in entries {
        let row = match entry {
            Entry::Control(..) => continue,
            Entry::Item(item) => {
                let row = item.popup_item(picks.len().to_string());
                picks.push(item.selection());
                Some(row)
            }
            Entry::Label(label, _) => {
                let row = PopupItem::new(picks.len().to_string(), label.clone()).enabled(false);
                picks.push(None);
                Some(row)
            }
            Entry::Submenu(nested) => {
                let mut submenu = PopupMenu::new();
                append_entries(nested.entries(), &mut submenu, picks);
                if std::mem::take(&mut separator_due) {
                    *menu = std::mem::take(menu).separator();
                }
                *menu = std::mem::take(menu).submenu(nested.title().to_owned(), submenu);
                after_row = true;
                continue;
            }
            Entry::Separator => {
                separator_due = after_row;
                continue;
            }
        };
        let Some(row) = row else { continue };
        if std::mem::take(&mut separator_due) {
            *menu = std::mem::take(menu).separator();
        }
        *menu = std::mem::take(menu).item(row);
        after_row = true;
    }
}

#[cfg(test)]
mod tests {
    use elaris_ui::PopupEntry;

    use super::*;
    use crate::ui::components::menu::MenuItem;

    fn item(label: &str) -> Entry {
        Entry::Item(Box::new(MenuItem::new(label).on_select(|_| {})))
    }

    #[test]
    fn rows_become_native_items_with_positional_ids() {
        let entries = [
            Entry::Separator,
            item("Open"),
            Entry::Separator,
            Entry::Separator,
            Entry::Label("Translate".into(), 0),
            Entry::Item(Box::new(MenuItem::new("Off").checked(true).disabled(true))),
            Entry::Separator,
        ];
        let (menu, picks) = popup(&entries);
        let rows: Vec<_> = menu
            .entries()
            .iter()
            .map(|entry| match entry {
                PopupEntry::Item(row) => Some((
                    row.id().to_owned(),
                    row.title().to_owned(),
                    row.is_enabled(),
                    row.is_checked(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            rows,
            [
                Some(("0".into(), "Open".into(), true, false)),
                None,
                Some(("1".into(), "Translate".into(), false, false)),
                Some(("2".into(), "Off".into(), false, true)),
            ]
        );
        // Only an enabled row with a handler answers a pick.
        assert_eq!(
            picks.iter().map(Option::is_some).collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn shortcut_binding_becomes_a_native_key_equivalent() {
        let entries = [Entry::Item(Box::new(
            MenuItem::new("Normal Reload").shortcut_of(crate::shortcuts::Shortcut::Reload),
        ))];
        let (menu, _) = popup(&entries);
        let Some(PopupEntry::Item(item)) = menu.entries().first() else {
            panic!("expected a reload item");
        };
        let expected: elaris_ui::Shortcut = "mod+r".parse().unwrap();
        assert_eq!(item.key_equivalent_shortcut(), Some(&expected));
    }

    #[test]
    fn every_default_binding_has_a_native_key_equivalent() {
        for (_, shortcut, title) in crate::shortcuts::settings_list() {
            let entries = [Entry::Item(Box::new(
                MenuItem::new(title.as_str()).shortcut_of(*shortcut),
            ))];
            let (menu, _) = popup(&entries);
            let Some(PopupEntry::Item(item)) = menu.entries().first() else {
                panic!("expected an item for {title}");
            };
            assert_eq!(
                item.key_equivalent_shortcut().is_some(),
                shortcut.binding().is_some(),
                "{title}"
            );
        }
    }

    #[test]
    fn semantic_icons_become_native_sf_symbols() {
        let entries = [Entry::Item(Box::new(
            MenuItem::new("Open in New Tab").icon(&crate::ui::icons::OPEN_TAB),
        ))];
        let (menu, _) = popup(&entries);
        let Some(PopupEntry::Item(item)) = menu.entries().first() else {
            panic!("expected an open item");
        };
        assert_eq!(
            item.symbol_name(),
            Some("rectangle.portrait.and.arrow.forward")
        );
    }

    #[test]
    fn hint_follows_the_native_title() {
        let entries = [Entry::Item(Box::new(
            MenuItem::new("Delete Folder").hint("2 tabs"),
        ))];
        let (menu, _) = popup(&entries);
        let Some(PopupEntry::Item(item)) = menu.entries().first() else {
            panic!("expected a delete item");
        };
        assert_eq!(item.title(), "Delete Folder (2 tabs)");
    }
}
