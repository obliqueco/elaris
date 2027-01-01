// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, Side, col, el, icon, row, text, text_input};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::controls::{self, CommandHint};
use crate::ui::components::hover_highlight;
use crate::ui::components::menu::{Menu, MenuItem, Popover};
use crate::ui::components::widgets;
use crate::ui::icons;
use crate::ui::theme::{self, Theme};
use elaris_core::bookmarks::BookmarkId;

pub(super) use crate::ui::BOOKMARK_EDITOR_TITLE as EDITOR_TITLE;

/// The star in the address field, drawn like the field's other buttons and filled when the active
/// page is bookmarked. It opens the editor.
pub(in crate::ui) fn star(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) -> Option<El> {
    let tab = state
        .browser
        .active_tab()
        .filter(|tab| !tab.is_internal() && !tab.url.is_empty() && tab.url != "about:blank")?;
    let bookmarked = state.is_bookmarked(tab);
    let glyph = if bookmarked {
        &icons::STAR_FILLED
    } else {
        &icons::STAR
    };
    let frame = controls::icon_button_frame(
        "bookmark-star",
        if bookmarked {
            "Edit bookmark"
        } else {
            "Bookmark this page"
        },
        if state.horizontal_tabs() {
            theme::CLOSE_BUTTON
        } else {
            theme::ICON_BUTTON
        },
        theme,
    )
    .help(if bookmarked {
        "Edit bookmark"
    } else {
        "Bookmark this page"
    })
    .command_hint(crate::shortcuts::Shortcut::BookmarkPage);
    let frame = if state.horizontal_tabs() {
        frame
            .radius(theme::HORIZONTAL_CONTROL_RADIUS)
            .continuous_corners()
    } else {
        frame
    };
    let trigger = hover_highlight::attach(frame)
        .child(icon(glyph, theme::ICON).color(theme.icon))
        .on_press_tx(move |state: &mut AppState, tx| {
            if state.address_bookmark_editor_open() {
                state.close_bookmark_editor();
            } else {
                state.bookmark_active_tab_with_toast(tx);
            }
        });
    let body = state
        .address_bookmark_editor_open()
        .then(|| editor(state, theme, overlays));
    let mut popover = editor_popover("bookmark-editor", trigger, Align::End, body);
    if state.address_bookmark_editor_open() && crate::ui::omnibox::crowded_out(state) {
        popover = popover.focus_return(crate::ui::viewport::page_focus_key(&state.browser));
    }
    Some(popover.build(state, theme, overlays))
}

pub(super) fn editor_popover(key: &str, trigger: El, align: Align, body: Option<El>) -> Popover {
    let popover = Popover::new(key)
        .trigger(trigger)
        .title("Edit bookmark")
        .open(body.is_some())
        .placement(Side::Bottom, align)
        .on_close(|state: &mut AppState| state.save_bookmark_editor());
    match body {
        Some(body) => popover.child(body),
        None => popover,
    }
}

/// The editor's fields and buttons: the name, a link's address, its folder, Remove and Done.
pub(in crate::ui) fn editor(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) -> El {
    let Some(editor) = &state.bookmarks.editor else {
        return el();
    };
    let modal = editor.origin == crate::app::BookmarkEditorOrigin::Page;
    let kit = if modal {
        theme.dialog_kit()
    } else {
        theme.kit(theme.overlay_panel)
    };
    let id = editor.id;
    let is_link = state
        .bookmarks()
        .get(id)
        .is_some_and(|bookmark| bookmark.url().is_some());
    let mut body = col()
        .w(theme::BOOKMARK_EDITOR_WIDTH)
        .pt(theme::BOOKMARK_EDITOR_BODY_TOP_PADDING)
        .pb(theme::BOOKMARK_EDITOR_BODY_BOTTOM_PADDING)
        .gap(space::S3)
        .child(labelled(
            "Name",
            field(
                &editor.title,
                EDITOR_TITLE,
                "Name",
                |state: &mut AppState| state.bookmarks.editor.as_mut().map(|e| &mut e.title),
                theme,
            ),
            theme,
        ));
    if is_link {
        body = body.child(labelled(
            "Address",
            field(
                &editor.url,
                "bookmark-editor-url",
                "Address",
                |state: &mut AppState| state.bookmarks.editor.as_mut().map(|e| &mut e.url),
                theme,
            ),
            theme,
        ));
    }
    let fields = body
        .child(labelled(
            "Folder",
            folder_picker(state, editor.folder, id, theme, overlays),
            theme,
        ))
        .children(state.bookmarks.error.as_ref().map(|error| {
            text(error.clone())
                .font(type_::LABEL)
                .color(theme.text)
                .wrap()
                .role("alert")
        }));
    let remove = Button::new("Remove")
        .variant(if modal {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Ghost
        })
        .on_press_tx(move |state: &mut AppState, tx| state.remove_bookmark_with_toast(id, tx))
        .build(&kit)
        .key("bookmark-editor-remove");
    let done = Button::new("Done")
        .variant(ButtonVariant::Submit)
        .on_press_tx(|state: &mut AppState, tx| state.save_bookmark_editor_with_toast(tx))
        .build(&kit);
    if modal {
        col()
            .w_full()
            .shrink()
            .min_h(0.0)
            .child(widgets::dialog_fields(
                "bookmark-fields",
                fields.w_full().py(0.0),
                &kit,
            ))
            .child(widgets::dialog_actions(&kit, [remove, done]))
    } else {
        fields.child(
            row()
                .w_full()
                .gap(space::S2)
                .justify_between()
                .child(remove)
                .child(done),
        )
    }
}

fn labelled(label: &str, control: El, theme: &Theme) -> El {
    col()
        .w_full()
        .gap(space::S1)
        .child(
            text(label.to_owned())
                .font(type_::LABEL)
                .color(theme.text_muted)
                .a11y_hidden(),
        )
        .child(control)
}

fn field(
    input: &elaris_ui::TextEdit,
    key: &'static str,
    label: &'static str,
    edit: fn(&mut AppState) -> Option<&mut elaris_ui::TextEdit>,
    theme: &Theme,
) -> El {
    row()
        .w_full()
        .h(theme::BOOKMARK_EDITOR_FIELD_HEIGHT)
        .center_y()
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .fill(theme.address_field)
        .border(1.0, theme.control_border)
        .focus_within_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(
            text_input(input, type_::BODY)
                .key(key)
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(theme.text)
                .caret(theme.text, theme.selection)
                .no_focus_ring()
                .label(label)
                .try_on_edit(edit)
                .on_input_key(|state: &mut AppState, event, tx| {
                    if event.key == elaris_ui::Key::Enter {
                        state.save_bookmark_editor_with_toast(tx);
                        true
                    } else {
                        false
                    }
                }),
        )
}

/// A field naming the chosen folder, whose menu lists every folder, indented by depth. A folder
/// being edited can't go inside itself, so it and its subfolders are left out.
fn folder_picker(
    state: &AppState,
    current: BookmarkId,
    editing: BookmarkId,
    theme: &Theme,
    overlays: &mut Vec<El>,
) -> El {
    let bookmarks = state.bookmarks();
    let open = state
        .bookmarks
        .editor
        .as_ref()
        .is_some_and(|editor| editor.folder_menu_open);
    let name = bookmarks
        .get(current)
        .map_or_else(String::new, |folder| folder.label().to_owned());
    let field = row()
        .key("bookmark-editor-folder-field")
        .w_full()
        .h(theme::BOOKMARK_EDITOR_FIELD_HEIGHT)
        .px(theme::FIELD_PADDING)
        .gap(theme::MENU_ICON_GAP)
        .center_y()
        .radius(theme::FIELD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.control_border)
        .hover(theme.hover)
        .press(theme.press)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .role("combobox")
        .label("Folder")
        .child(glyph(&icons::FOLDER, theme))
        .child(
            text(name)
                .font(type_::BODY)
                .color(theme.text)
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .truncate()
                .a11y_hidden(),
        )
        .child(glyph(&icons::CHEVRON_DOWN, theme))
        .on_press(|state: &mut AppState| {
            if let Some(editor) = &mut state.bookmarks.editor {
                editor.folder_menu_open = !editor.folder_menu_open;
            }
        });
    let mut menu = Menu::new("bookmark-editor-folder")
        .trigger(field)
        .open(open)
        .min_width(theme::BOOKMARK_EDITOR_WIDTH)
        .on_close(|state: &mut AppState| {
            if let Some(editor) = &mut state.bookmarks.editor {
                editor.folder_menu_open = false;
            }
        });
    if !open {
        drop(bookmarks);
        return menu.build(state, theme, overlays);
    }
    for (depth, folder) in bookmarks.folders_excluding(Some(editing)) {
        let id = folder.id;
        let indent = "    ".repeat(depth);
        menu = menu.item(
            MenuItem::new(format!("{indent}{}", folder.label()))
                .checked(id == current)
                .on_select(move |state: &mut AppState| {
                    if let Some(editor) = &mut state.bookmarks.editor {
                        editor.folder = id;
                        editor.folder_menu_open = false;
                    }
                }),
        );
    }
    drop(bookmarks);
    menu.build(state, theme, overlays)
}

fn glyph(glyph: &'static elaris_ui::Icon, theme: &Theme) -> El {
    icon(glyph, theme::ICON).color(theme.icon).a11y_hidden()
}
