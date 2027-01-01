// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, ScrollSpec, TextStyle, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use super::{fields, icon_picker, stranded};
use crate::app::space_delete::FavouriteFate;
use crate::app::{AppState, space_actions::SpaceConfirm};
use crate::ui::components::widgets;
use crate::ui::theme::{self, Theme};

const PANEL_HEIGHT: f32 = 448.0;
pub(in crate::ui) const EDITOR_WIDTH: f32 = 320.0;

pub(super) fn panel_key(creating: bool) -> &'static str {
    if creating {
        "space-creator"
    } else {
        "space-editor"
    }
}

pub(super) fn field_height(state: &AppState) -> f32 {
    if crate::ui::window::size(state)[1] < 440.0 {
        theme::ACTION_HEIGHT
    } else {
        theme::FIELD_HEIGHT + space::S1
    }
}

pub(in crate::ui) fn view(state: &AppState, theme: &Theme) -> Option<El> {
    let editor = state.spaces_ui.editor.as_ref()?;
    let spaces = state.browser.spaces();
    let creating = state.making_space();
    let mut menus = Vec::new();
    let title = match &editor.confirm {
        Some(SpaceConfirm::Favourites { .. }) => "Keep your favourites?",
        Some(SpaceConfirm::Delete(_)) => "Delete Space?",
        Some(SpaceConfirm::Reload) => "Reload open tabs?",
        None if creating => "New Space",
        None => "Edit Space",
    };
    let kit = theme.dialog_kit();
    let well = theme.dialog_well();
    let height = field_height(state);
    let compact = height == theme::ACTION_HEIGHT && editor.confirm.is_none();
    let action_height = height.min(theme::FIELD_HEIGHT);
    let name = fields::name(theme, editor)
        .placeholder("Space Name…", theme.text_muted.alpha(0.65))
        .font(TextStyle::new(15.0, 400.0))
        .align(Align::Center)
        .align_y(Align::Center)
        .caret(theme.accent, theme.selection)
        .h(height)
        .px(space::S3)
        .radius(height / 2.0)
        .fill(well)
        .on_input_change(|state: &mut AppState, _| {
            if let Some(editor) = state.spaces_ui.editor.as_mut() {
                editor.error = None;
            }
        });
    let mut name_row = row().key("space-name-row").w_full().child(name);
    if creating && let Some(id) = spaces.next_id() {
        name_row = name_row.matched(crate::ui::sidebar::spaces::creation_match(id));
    }
    let mut body = col()
        .key("space-sections")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .gap(if compact { space::S1 } else { space::S3 })
        .pt(if compact { 0.0 } else { space::S3 + space::S2 });
    if let Some(confirm) = &editor.confirm {
        let (key, message) = match confirm {
            SpaceConfirm::Favourites { delete, .. } => {
                ("space-favourites-message", stranded::message(delete))
            }
            SpaceConfirm::Delete(delete) => ("space-delete-message", delete.message()),
            SpaceConfirm::Reload => ("space-reload-question", "Only regular and pinned tabs using different logins will reload. Pins and folders stay in place. Unsaved changes may be lost.".into()),
        };
        body = body
            .child(
                text(title)
                    .role("heading")
                    .font(theme::DIALOG_TITLE)
                    .align(Align::Center)
                    .color(theme.text)
                    .w_full(),
            )
            .child(
                text(message)
                    .key(key)
                    .font(type_::BODY)
                    .color(theme.text)
                    .wrap()
                    .w_full()
                    .px(14.0),
            );
        if let SpaceConfirm::Favourites { delete, expanded } = confirm {
            body = body.child(stranded::list(state, delete.favourites(), *expanded, theme));
        }
    } else {
        body = body
            .child(icon_picker::header(state, editor, theme, compact))
            .child(name_row)
            .child(profile_options(state, theme, &mut menus));
    }
    body = body.children(editor.error.as_ref().map(|error| {
        text(error.clone())
            .role("alert")
            .wrap()
            .w_full()
            .px(14.0)
            .mt(space::S2)
            .color(theme.danger)
    }));
    let action = |button: Button, key| {
        let mut action_kit = kit.clone();
        if key == "space-delete" {
            action_kit.c.bg_icon_button_contrast =
                theme::ink_on(theme.danger, &[action_kit.c.submit_fg], 4.5);
        }
        button
            .build(&action_kit)
            .key(key)
            .h(action_height)
            .radius(action_height / 2.0)
    };
    let (cancel, submit, key) = match &editor.confirm {
        Some(SpaceConfirm::Favourites { delete, .. }) => (
            Button::new("Cancel").on_press(AppState::cancel_delete_space),
            Button::new(stranded::action("Move", delete))
                .variant(ButtonVariant::Submit)
                .on_press_tx(|state: &mut AppState, tx| {
                    state.choose_favourite_fate(FavouriteFate::Move, tx)
                }),
            "space-favourites-move",
        ),
        Some(SpaceConfirm::Delete(delete)) => (
            Button::new("Keep").on_press(AppState::cancel_delete_space),
            Button::new(delete.button())
                .variant(ButtonVariant::Danger)
                .on_press_tx(AppState::delete_space_confirmed),
            "space-delete-confirm",
        ),
        Some(SpaceConfirm::Reload) => (
            Button::new("Leave them")
                .on_press_tx(|state: &mut AppState, tx| state.answer_space_reload(false, tx)),
            Button::new("Reload open tabs")
                .variant(ButtonVariant::Submit)
                .on_press_tx(|state: &mut AppState, tx| state.answer_space_reload(true, tx)),
            "space-reload",
        ),
        None => (
            Button::new("Discard").on_press(AppState::close_space_editor),
            Button::new(if creating { "Create" } else { "Save" })
                .variant(ButtonVariant::Submit)
                .on_press_tx(AppState::save_space_editor),
            "space-save",
        ),
    };
    let (cancel, cancel_key) = if !creating && editor.confirm.is_none() && spaces.len() > 1 {
        (
            Button::new("Delete Space")
                .variant(ButtonVariant::Submit)
                .on_press_tx(AppState::ask_delete_space),
            "space-delete",
        )
    } else {
        (cancel, "space-cancel")
    };
    let actions = if let Some(SpaceConfirm::Favourites { delete, .. }) = &editor.confirm {
        let remove = Button::new(stranded::action("Remove", delete)).on_press_tx(
            |state: &mut AppState, tx| state.choose_favourite_fate(FavouriteFate::Remove, tx),
        );
        col()
            .child(action(submit, key).w_full())
            .child(action(remove, "space-favourites-remove").w_full())
            .child(action(cancel, cancel_key).w_full())
    } else {
        row()
            .child(action(cancel, cancel_key).w(0.0).grow(1.0))
            .child(action(submit, key).w(0.0).grow(1.0))
    };
    let actions = actions
        .w_full()
        .padding(theme::DIALOG_ACTION_INSET)
        .gap(space::S2);
    let fixed = editor.confirm.is_none() && editor.closed_height.is_none() && !compact;
    if fixed {
        body = body.grow(1.0);
    }
    let panel = widgets::block_pointer(col())
        .key(panel_key(creating))
        .w_full()
        .max_w(theme.widen(EDITOR_WIDTH))
        .shrink()
        .min_h(0.0)
        .pt(theme::DIALOG_ACTION_INSET)
        .radius(theme::DIALOG_ACTION_INSET + action_height / 2.0)
        .continuous_corners()
        .fill(theme.overlay_panel)
        .border(1.0, theme.overlay_border)
        .transition(theme::overlay_reveal(state.reduced_motion()))
        .child(body.px(theme::DIALOG_ACTION_INSET))
        .child(actions);
    let panel = if fixed {
        panel.h(PANEL_HEIGHT.min(crate::ui::window::size(state)[1] - 2.0 * space::S3))
    } else {
        panel
    };
    let closed_height = editor.closed_height.filter(|_| editor.confirm.is_none());
    let layer = col()
        .key("space-editor-layer")
        .role("dialog")
        .label(title)
        .modal_tx(false, move |state: &mut AppState, tx| {
            if closed_height.is_some() && state.open_dropdown.is_none() {
                icon_picker::close(state, tx);
            } else {
                state.dismiss_space_editor();
            }
        })
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(space::S3)
        .center();
    // Grow down from the closed panel's top and let the body scroll when it reaches the footer.
    let layer = if let Some(height) = closed_height {
        let top = (crate::ui::window::size(state)[1] - height) / 2.0;
        layer.justify_start().pt(top.max(space::S3))
    } else {
        layer
    };
    Some(
        layer
            .child(
                el().key("space-editor-dismiss")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(kit.c.scrim)
                    .a11y_hidden()
                    .on_press(AppState::close_space_editor),
            )
            .child(kit.elevate(panel, &kit.elevation.overlay))
            .children(menus),
    )
}

fn profile_options(state: &AppState, theme: &Theme, menus: &mut Vec<El>) -> El {
    let editor = state.spaces_ui.editor.as_ref().unwrap();
    let height = field_height(state);
    let setting = |label| {
        row()
            .h(height)
            .w_full()
            .pl(14.0)
            .pr(space::S1)
            .center_y()
            .justify_between()
            .child(
                text(label)
                    .font(TextStyle::new(13.0, 500.0))
                    .color(theme.text)
                    .a11y_hidden(),
            )
    };
    let editing = editor.target.is_some();
    let separate = editor.profile.is_none()
        || (editing
            && !state.browser.spaces().all().iter().any(|other| {
                Some(other.id) != editor.target
                    && Some(state.browser.space_profile(other.id)) == editor.profile
            }));
    let key = "space-separate-profile";
    let switch = state
        .switch_drag
        .switch(
            &theme.dialog_kit(),
            key,
            "Separate Profile",
            separate,
            !editing,
            |state: &mut AppState, _| state.toggle_separate_profile(),
        )
        .key(key);
    let mut well = col()
        .w_full()
        .radius(height / 2.0)
        .continuous_corners()
        .fill(theme.dialog_well());
    let divider = || el().w_full().h(0.5).fill(theme.separator);
    if editor.more_options {
        let native = crate::ui::components::menu::native_menus(state);
        well = well
            .child(setting("Profile").child(fields::profile_picker(state, theme, editor, menus)))
            .child(divider())
            .child(setting("Search").child(fields::engine_picker(state, theme, native, menus)));
    } else {
        let inset = (height - theme::SWITCH_HEIGHT) / 2.0;
        well = well.child(setting("Separate Profile").pr(inset).child(switch));
        if !separate {
            well = well.child(divider()).child(
                setting("Share Profile with…")
                    .child(fields::profile_picker(state, theme, editor, menus)),
            );
        }
    }
    let mut options = col()
        .key("space-profile-options")
        .w_full()
        .gap(space::S2)
        .child(well);
    if !editor.more_options {
        options = options.child(text("When on, this Space gets its own profile with separate logins, extensions and browsing history.")
            .key("space-profile-description").w_full().px(14.0).font(TextStyle::new(11.5, 400.0).lh(16.0)).color(theme.text_muted).wrap());
    }
    options
}
