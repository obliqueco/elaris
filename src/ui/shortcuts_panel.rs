// SPDX-License-Identifier: GPL-3.0-only

//! The keyboard shortcut cheatsheet, presented on the shared omnibox panel surface.

use elaris_ui::tok::{space, type_};
use elaris_ui::{Cx, El, Key, ScrollSpec, col, row, text};

use super::components::anchored_panel::{AnchoredPanel, move_selection};
use super::components::{controls, keycap::keycaps};
use crate::app::AppState;
use crate::shortcuts;
use crate::ui::theme::{self, Theme};

pub(crate) fn toggle(state: &mut AppState, tx: &mut elaris_ui::Tx) {
    state.shortcut_cheatsheet_open = !state.shortcut_cheatsheet_open;
    if state.shortcut_cheatsheet_open {
        state.downloads_open = false;
        state.omnibox.close();
        state.shortcut_cheatsheet_selected = 0;
    }
    tx.animated();
}

fn close(state: &mut AppState, tx: &mut elaris_ui::Tx) {
    state.shortcut_cheatsheet_open = false;
    tx.focus(super::viewport::focus_key(&state.browser), false);
}

pub(crate) fn view(
    state: &AppState,
    cx: &mut Cx<AppState>,
    theme: &Theme,
    frontmost: bool,
) -> Option<El> {
    if !state.shortcut_cheatsheet_open {
        return None;
    }
    let list = shortcuts::command_list();
    let anchor = AnchoredPanel::new(state, cx, "shortcuts-panel", frontmost);
    let panel = anchor
        .surface(theme)
        .modal_tx(true, |state: &mut AppState, tx| close(state, tx))
        .focusable(true)
        .autofocus()
        .on_key(on_key)
        .role("dialog")
        .label("Keyboard shortcuts")
        .active_descendant(format!(
            "shortcut-row-{}",
            state.shortcut_cheatsheet_selected
        ))
        .child(
            row()
                .key("shortcuts-header")
                .w_full()
                .h(theme::DOWNLOADS_HEADER_HEIGHT)
                .px(theme::ROW_PADDING)
                .center_y()
                .child(
                    text("Keyboard shortcuts")
                        .font(theme::OMNIBOX_INPUT_TEXT)
                        .color(theme.text),
                ),
        )
        .child(
            col()
                .key("shortcuts-list")
                .role("listbox")
                .label("Commands")
                .w_full()
                .max_h(anchor.list_limit(theme::DOWNLOADS_HEADER_HEIGHT))
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children({
                    let mut rows = Vec::new();
                    let mut previous = None;
                    for (index, (group, shortcut, title)) in list.iter().enumerate() {
                        if previous != Some(*group) {
                            rows.push(
                                row()
                                    .key(format!("shortcuts-group-{group}"))
                                    .h(theme::OMNIBOX_LABEL_HEIGHT)
                                    .pl(theme::ROW_PADDING)
                                    .center_y()
                                    .child(text(*group).font(type_::LABEL).color(theme.text_muted)),
                            );
                            previous = Some(*group);
                        }
                        let action = *shortcut;
                        let caps = action.keycaps();
                        let label = match &caps {
                            Some(keys) => format!("{title}, {}", keys.join(" ")),
                            None => title.clone(),
                        };
                        rows.push(
                            controls::result_row(
                                theme,
                                state.shortcut_cheatsheet_selected == index,
                                theme::ROW_RADIUS,
                            )
                            .key(format!("shortcut-row-{index}"))
                            .h(theme::OMNIBOX_ROW_HEIGHT)
                            .px(theme::ROW_PADDING)
                            .gap(space::S3)
                            .press(theme.press)
                            .role("option")
                            .position_in_set(index + 1, list.len())
                            .label(label)
                            // As in the omnibox, only a pointer that moves picks a row.
                            .on_pointer_move_local(move |state: &mut AppState, _, tx| {
                                if state.shortcut_cheatsheet_selected != index {
                                    state.shortcut_cheatsheet_selected = index;
                                    tx.animated();
                                } else {
                                    tx.live_only();
                                }
                            })
                            .on_press_tx(move |state: &mut AppState, tx| run(state, action, tx))
                            .child(
                                text(title)
                                    .font(type_::BODY)
                                    .color(theme.text)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .single_line()
                                    .truncate(),
                            )
                            .children(caps.map(|keys| keycaps(theme, &keys))),
                        );
                    }
                    rows
                }),
        );
    Some(anchor.wrap(cx, theme, "shortcuts-scrim", panel))
}

fn on_key(state: &mut AppState, event: &elaris_ui::KeyEvent, tx: &mut elaris_ui::Tx) -> bool {
    if tx.key_repeat() && matches!(event.key, Key::Enter | Key::Escape) {
        return true;
    }
    let rows = shortcuts::command_list();
    if let Some(next) = move_selection(event, Some(state.shortcut_cheatsheet_selected), rows.len())
    {
        state.shortcut_cheatsheet_selected = next;
        tx.scroll_into_view_in("shortcuts-list", format!("shortcut-row-{next}"));
        tx.animated();
        return true;
    }
    match event.key {
        Key::Escape => {
            close(state, tx);
            true
        }
        Key::Enter => {
            if let Some((_, action, _)) = rows.get(state.shortcut_cheatsheet_selected) {
                run(state, *action, tx);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

fn run(state: &mut AppState, action: shortcuts::Shortcut, tx: &mut elaris_ui::Tx) {
    if action != shortcuts::Shortcut::OpenShortcutCheatsheet {
        close(state, tx);
    }
    shortcuts::dispatch(state, action, tx);
}
