// SPDX-License-Identifier: GPL-3.0-only

use crate::app::AppState;
use crate::ui::components::widgets;
use crate::ui::{
    icons, spaces,
    theme::{self, Theme},
};
use elaris_ui::{
    Align, Color, El, TextStyle, col, el, icon, row, text,
    tok::{space, type_},
};
use elaris_ui_kit::{Button, ButtonVariant};

pub(in crate::ui) fn view(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) {
    let Some(editor) = &state.container_editor else {
        return;
    };
    let kit = theme.dialog_kit();
    let editing = editor.id.is_some();
    let title = if editing {
        "Edit Container"
    } else {
        "New Container"
    };
    let compact = crate::ui::window::size(state)[1] < 440.0;
    let height = if compact {
        theme::ACTION_HEIGHT
    } else {
        theme::FIELD_HEIGHT + space::S1
    };
    let field = widgets::search_editor(
        theme,
        &editor.name,
        "container-name",
        "Container name",
        |state| &mut state.container_editor.as_mut().unwrap().name,
    )
    .on_input_change(|state: &mut AppState, _| state.profile_error = None)
    .on_submit(AppState::save_container)
    .autofocus()
    .placeholder("Container Name…", theme.text_muted.alpha(0.65))
    .font(TextStyle::new(15.0, 400.0))
    .align(Align::Center)
    .align_y(Align::Center)
    .caret(theme.accent, theme.selection)
    .h(height)
    .px(space::S3)
    .radius(height / 2.0)
    .fill(theme.dialog_well());
    let mut colors = row()
        .w_full()
        .h(height)
        .center_y()
        .justify_between()
        .px(space::S1)
        .radius(height / 2.0)
        .fill(theme.dialog_well())
        .role("radiogroup")
        .label("Container colour")
        .focus_group();
    for color in elaris_core::appearance::AccentColor::ALL {
        let selected = editor.color == color;
        let dot = el()
            .size(20.0, 20.0)
            .radius(10.0)
            .center()
            .fill(theme::accent_color(color))
            .a11y_hidden()
            .children(selected.then(|| icon(&icons::CHECK, 12.0).color(Color::WHITE)));
        let swatch = el()
            .key(format!("container-{}", color.config_key()))
            .role("radio")
            .label(color.label())
            .help(color.label())
            .focusable(true)
            .checked(selected)
            .focus_selected(selected)
            .size(height, height)
            .center()
            .radius(height / 2.0)
            .focus_ring(theme::FOCUS_WIDTH, 0.0, theme.focus)
            .hover(theme.hover)
            .press(theme.press)
            .on_press(move |state: &mut AppState| {
                if let Some(editor) = state.container_editor.as_mut() {
                    editor.color = color;
                }
            })
            .child(dot);
        colors = colors.child(swatch);
    }
    let grid = spaces::icon_picker::container_grid(state, theme);
    let body = col()
        .key("container-fields")
        .w_full()
        .gap(if compact { space::S1 } else { space::S3 })
        .px(theme::DIALOG_ACTION_INSET)
        .pt(theme::DIALOG_ACTION_INSET)
        .shrink()
        .min_h(0.0)
        .scroll(elaris_ui::ScrollSpec::default())
        .child(row().w_full().child(field))
        .child(colors)
        .children((!editing).then(|| {
            let key = "container-copy-extensions";
            let label = "Copy profile extensions";
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    text(label)
                        .font(type_::LABEL)
                        .color(theme.text)
                        .a11y_hidden(),
                )
                .child(
                    state
                        .switch_drag
                        .switch(
                            &kit,
                            key,
                            label,
                            editor.copy_extensions,
                            true,
                            |state: &mut AppState, _| {
                                if let Some(editor) = &mut state.container_editor {
                                    editor.copy_extensions = !editor.copy_extensions;
                                    state.profile_error = None;
                                }
                            },
                        )
                        .key(key),
                )
        }))
        .child(grid);
    let error = state.profile_error.as_ref().map(|error| {
        text(error.clone())
            .role("alert")
            .font(type_::LABEL)
            .color(theme.danger)
            .px(theme::DIALOG_ACTION_INSET)
            .mt(space::S2)
            .wrap()
            .w_full()
    });
    let action = |button: Button, key| {
        button
            .build(&kit)
            .key(key)
            .h(theme::FIELD_HEIGHT)
            .radius(theme::FIELD_HEIGHT / 2.0)
    };
    let actions = widgets::dialog_actions(
        &kit,
        [
            action(
                Button::new("Discard").on_press(AppState::close_container_editor),
                "container-cancel",
            ),
            action(
                Button::new(if editing { "Save" } else { "Create" })
                    .variant(ButtonVariant::Submit)
                    .on_press_tx(AppState::save_container),
                "container-save",
            ),
        ],
    );
    let panel = widgets::block_pointer(col())
        .key("container-editor")
        .role("dialog")
        .label(title)
        .w_full()
        .max_w(spaces::EDITOR_WIDTH)
        .shrink()
        .min_h(0.0)
        .radius(theme::DIALOG_ACTION_INSET + theme::FIELD_HEIGHT / 2.0)
        .continuous_corners()
        .border(1.0, theme.overlay_border)
        .fill(theme.overlay_panel)
        .transition(theme::overlay_reveal(state.reduced_motion()))
        .child(body)
        .children(error)
        .child(actions);
    overlays.push(
        el().key("container-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(kit.c.scrim)
            .a11y_hidden(),
    );
    overlays.push(
        col()
            .key("container-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .padding(space::S3)
            .center()
            .child(
                kit.elevate(panel, &kit.elevation.overlay)
                    .modal(false, AppState::close_container_editor),
            ),
    );
}
