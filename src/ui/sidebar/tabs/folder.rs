// SPDX-License-Identifier: GPL-3.0-only

//! Folder rows in the pinned and regular lists: the header that names, opens, and drags a
//! folder, and the slot it leaves while dragged.

use elaris_ui::tok::type_;
use elaris_ui::{AnimPlayback, Color, Cycle, El, Key, Spring, el, icon, text_input};

use super::drag_handler::folder_drag_handler;
use crate::app::AppState;
use crate::app::folders::rename_key;
use crate::browser::folders::Folder;
use crate::tab::FolderId;
use crate::ui::components::controls::{current_row_title, icon_button_style, row_button_titled};
use crate::ui::icons;
use crate::ui::sidebar::folder_panel;
use crate::ui::theme::{self, Theme};

/// A folder's chosen icon, or the default folder that follows `open`. Without an open state the
/// default stays still, as in a menu row. The caller colours it.
pub(in crate::ui) fn folder_glyph(folder: &Folder, size: f32, open: Option<bool>) -> El {
    match (folder.icon, open) {
        (Some(choice), _) => icon(icons::folder_icon(choice), size),
        (None, Some(open)) => icon(&icons::FOLDER_MOTION, size)
            .icon_anim_fps(Cycle::DISPLAY_RATE)
            .icon_playback(
                AnimPlayback::play()
                    .once()
                    .reversed(!open)
                    .snap_on_mount(true)
                    .snap_on_reduced_motion(true),
            ),
        (None, None) => icon(&icons::FOLDER, size),
    }
}

pub(in crate::ui) fn folder_key(folder: FolderId) -> String {
    format!("folder-{}", folder.raw())
}

fn delete_key(folder: FolderId) -> String {
    format!("delete-{}", folder_key(folder))
}

/// The button at the end of an empty folder, shown on hover as a tab's close button is. A folder
/// holding tabs or subfolders has none, so one click never takes more than the row it is on.
fn delete_button(folder: &Folder, theme: &Theme) -> Option<El> {
    let id = folder.id;
    folder.children.is_empty().then(|| {
        icon_button_style(
            &delete_key(id),
            "Delete folder",
            &icons::CLOSE,
            theme::CLOSE_BUTTON,
            theme,
        )
        // The folder's menu deletes it from the keyboard, as a tab's menu closes the tab.
        .focusable(false)
        .no_focus_ring()
        .group_opacity(0.0, 1.0)
        .on_press_tx(move |state: &mut AppState, tx| {
            state.delete_empty_folder(id);
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
        })
    })
}

/// A folder's header: its icon, open when any child shows, and its name or name field.
/// Pressing it or Enter opens or closes the folder, empty or not; dragging it moves the whole
/// folder. A drag about to drop into the folder opens its icon.
pub(super) fn folder_header(
    state: &AppState,
    folder: &Folder,
    showing_children: bool,
    index: usize,
    count: usize,
    theme: &Theme,
) -> El {
    let id = folder.id;
    let renaming = state.renaming_folder == Some(id);
    let open = showing_children
        || (folder.children.is_empty() && !folder.collapsed)
        || state.tab_drag.drop_folder() == Some(id);
    let leading = folder_glyph(folder, theme::ICON, Some(open))
        .key(format!("{}-icon", folder_key(id)))
        .color(theme.text_muted)
        .a11y_hidden();
    #[cfg(test)]
    let leading = leading.test_id(match folder.icon {
        Some(choice) => choice.label(),
        None if open => "open",
        None => "shut",
    });
    let title = if renaming {
        name_field(state, id, theme)
    } else {
        current_row_title(&folder.name, open, theme.text_muted)
    };
    // Beside the name field it would read as a button that clears the text.
    let delete = if renaming {
        None
    } else {
        delete_button(folder, theme)
    };
    let mut header = row_button_titled(&folder_key(id), leading, &folder.name, title, theme)
        .press(Color::TRANSPARENT)
        .press_scale(1.0)
        .description_static("Folder")
        .hover_group()
        .children(delete)
        .position_in_set(index + 1, count);
    if state.tab_drag.drop_header() == Some(id) {
        header = header
            .fill(theme.tab_drop_indicator.alpha(0.28))
            .border(1.0, theme.tab_drop_indicator.alpha(0.6));
    }
    let header = header
        .expanded(!folder.collapsed)
        .on_secondary_press(move |state: &mut AppState, press, tx| {
            state.open_folder_menu(id, press);
            // The Menu key and Shift+F10 open it from the focused header; a click leaves focus be.
            if tx.focused() == Some(folder_key(id).as_str()) {
                tx.focus("sidebar-context-menu-menu", true);
            }
        })
        .on_layout_tx(move |state: &mut AppState, rect, tx| {
            if state.tab_drag.record_folder_rect(id, rect) {
                folder_panel::header_moved(state, id, tx);
            }
            tx.live_only();
        });
    let mut header = folder_panel::attach(header, id);
    if !renaming {
        header = folder_drag_handler(
            header.on_press_tx(move |state: &mut AppState, tx| {
                state.toggle_folder(id);
                tx.animated();
                tx.keep_on_screen(folder_key(id));
            }),
            id,
        );
    }
    header
}

/// The folder name field. Return or leaving it saves the name; Escape keeps the old one.
pub(in crate::ui) fn name_field(state: &AppState, folder: FolderId, theme: &Theme) -> El {
    text_input(&state.folder_name_input, type_::BODY)
        .key(rename_key(folder))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .label("Folder name")
        .on_edit(|state: &mut AppState| &mut state.folder_name_input)
        .on_input_key(|state: &mut AppState, event, _| match event.key {
            Key::Enter => {
                state.commit_folder_rename();
                true
            }
            Key::Escape => {
                state.cancel_folder_rename();
                true
            }
            _ => false,
        })
        .on_focus_change(move |state: &mut AppState, focused, _| {
            // Another folder's rename may have taken the field state as focus moved there.
            if !focused && state.renaming_folder == Some(folder) {
                state.commit_folder_rename();
            }
        })
}

/// Where a dragged folder will land, keeping the header's key so the drag goes on.
pub(super) fn folder_slot(
    folder: FolderId,
    target: bool,
    index: usize,
    count: usize,
    motion: Spring,
    theme: &Theme,
) -> El {
    let section_slot = el()
        .key(folder_key(folder))
        .w_full()
        .h(theme::ROW_HEIGHT)
        .radius(theme::ROW_RADIUS)
        .continuous_corners()
        .motion(motion)
        .position_in_set(index + 1, count);
    let slot = if target {
        section_slot.fill(theme.tab_drop_indicator).opacity(0.28)
    } else {
        section_slot
    };
    folder_drag_handler(slot, folder)
}
