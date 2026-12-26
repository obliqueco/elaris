// SPDX-License-Identifier: GPL-3.0-only

//! The switch that has every profile share settings, and the dialog that picks which.

use elaris_core::shared_settings::SettingsGroup;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Icon, ScrollSpec, col, el, icon, row as line, text};
use elaris_ui_kit::{Button, ButtonVariant, Checkbox, CheckboxColors, Dialog, headless};

use crate::app::AppState;
use crate::ui::components::{controls, widgets};
use crate::ui::internal::PageContext;
use crate::ui::{icons, theme};

use super::profiles::SHARE_SETTINGS;
use super::row::marked;

pub(super) fn row(cx: &mut PageContext) -> El {
    if cx.state.sharing_editor.is_some() {
        dialog(cx);
    }
    let shared = cx.state.shared_groups();
    let on = !shared.is_empty();
    let switch = cx.switch(
        SHARE_SETTINGS.id,
        SHARE_SETTINGS.title,
        |state| !state.shared_groups().is_empty(),
        |state, on, _| {
            if on {
                state.edit_sharing();
            } else {
                state.stop_sharing();
            }
        },
    );
    let description = if on {
        let labels: Vec<_> = shared.into_iter().map(SettingsGroup::label).collect();
        format!(
            "All profiles use the same settings for: {}. Changes apply everywhere. Turn off to restore individual settings.",
            labels.join(", ")
        )
    } else {
        SHARE_SETTINGS.description.to_owned()
    };
    let edit = on.then(|| {
        Button::new("Edit…")
            .variant(ButtonVariant::Neutral)
            .on_press(AppState::edit_sharing)
            .build(&cx.kit)
            .key("share-settings-edit")
            .label("Edit shared settings")
    });
    let row = widgets::switch_setting(cx, SHARE_SETTINGS.title, &description, switch);
    marked(
        cx,
        SHARE_SETTINGS.key(),
        col()
            .w_full()
            .items_start()
            .gap(space::S2)
            .child(row)
            .children(edit),
    )
}

fn dialog(cx: &mut PageContext) {
    let Some(groups) = &cx.state.sharing_editor else {
        return;
    };
    let mut kit = cx.theme.dialog_kit();
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: kit.c.bg_accent,
        border: kit.c.bg_accent,
        mark: kit.c.submit_fg,
    });
    let note = |copy: String| {
        text(copy)
            .font(type_::BODY)
            .color(cx.theme.text_muted)
            .wrap()
            .w_full()
    };
    let whose = cx
        .state
        .window_profile_info()
        .map_or("this profile".to_owned(), |profile| profile.name.clone());
    let start = if cx.state.shared_groups().is_empty() {
        format!("Start with {whose}’s settings. Changes in any profile will apply to all.")
    } else {
        format!(
            "Newly shared settings start with {whose}’s. Changes in any profile will apply to all."
        )
    };
    let choices = SettingsGroup::ALL
        .into_iter()
        .enumerate()
        .map(|(index, group)| {
            let on = groups.contains(&group);
            let content = line()
                .key(format!("shared-group-{}", group.key()))
                .w_full()
                .min_h(theme::ACTION_HEIGHT)
                .px(space::S2)
                .gap(space::S3)
                .center_y()
                .radius(theme::FIELD_RADIUS)
                .hover(cx.theme.hover)
                .focus_ring(theme::FOCUS_WIDTH, 0.0, cx.theme.focus)
                .child(
                    icon(glyph(group), theme::ICON)
                        .color(cx.theme.icon)
                        .a11y_hidden(),
                )
                .child(
                    text(group.label())
                        .font(theme::PAGE_ROW_TITLE)
                        .color(cx.theme.text)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
                // The row is the checkbox; this only draws it.
                .child(
                    el().child(Checkbox::new(on).build(&kit).focusable(false))
                        .inert()
                        .a11y_hidden(),
                );
            let row = headless::Checkbox::new(on, content)
                .label(group.label())
                .on_toggle(move |state: &mut AppState| state.toggle_shared_group(group))
                .build();
            if index == 0 { row.autofocus() } else { row }
        });
    let body = col()
        .w_full()
        .gap(space::S3)
        .shrink()
        .min_h(0.0)
        .px(theme::DIALOG_INSET)
        .scroll(ScrollSpec::default())
        .child(note(start))
        // The rows' hover reaches past the text, which stays on the dialog's edge.
        .child(col().w_full().children(choices))
        .child(note(
            "Sign-ins, bookmarks, history and privacy settings stay separate.".to_owned(),
        ));
    let buttons = line()
        .w_full()
        .gap(space::S2)
        .padding(theme::DIALOG_INSET)
        .child(
            controls::settings_button("Cancel")
                .on_press(AppState::close_sharing_editor)
                .build(&kit)
                .key("shared-settings-cancel")
                .w(0.0)
                .grow(1.0),
        )
        .child(
            Button::new("Save")
                .variant(ButtonVariant::Submit)
                .disabled(groups.is_empty())
                .on_press(AppState::save_sharing)
                .build(&kit)
                .key("shared-settings-save")
                .w(0.0)
                .grow(1.0),
        );
    let all = text("Select all")
        .font(type_::BODY)
        .color(cx.theme.accent)
        .role("button")
        .key("shared-settings-all")
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, space::S1, cx.theme.focus)
        .on_press(AppState::select_all_shared_groups);
    Dialog::new("shared-settings", "Shared settings")
        .open(true)
        .fit()
        .close_button(false)
        .width(theme::PAGE_DIALOG_WIDTH)
        .on_close(AppState::close_sharing_editor)
        .action(all)
        .child(body)
        .child(buttons)
        .build(&kit, cx.overlays);
}

fn glyph(group: SettingsGroup) -> &'static Icon {
    match group {
        SettingsGroup::Appearance => &icons::PALETTE,
        SettingsGroup::Tabs => &icons::SIDEBAR,
        SettingsGroup::Search => &icons::SEARCH,
        SettingsGroup::Performance => &icons::ACTIVITY,
        SettingsGroup::Keyboard => &icons::KEYBOARD,
    }
}
