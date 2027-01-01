// SPDX-License-Identifier: GPL-3.0-only

//! The Spaces section of General: every Space, where Elaris starts, and their containers.

use elaris_core::context::{ContainerId, ProfileId};
use elaris_session::spaces::Space;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::{AppState, Container};
use crate::shortcuts::Shortcut;
use crate::ui::components::widgets::actions;
use crate::ui::components::{
    controls,
    menu::{Dropdown, Menu, MenuItem, Submenu},
};
use crate::ui::internal::PageContext;
use crate::ui::{icons, profiles, spaces, theme};

use super::entry::Entry;

pub(super) static SPACES: Entry = Entry::new(
    "spaces",
    "Spaces",
    "Spaces can share a profile or use separate profiles for history, bookmarks and extensions.",
)
.keywords(&[
    "accounts",
    "people",
    "users",
    "switch",
    "work",
    "personal",
    "profiles",
    "new space",
    "edit",
    "delete",
])
.when(AppState::has_spaces);

pub(super) static START_IN: Entry = Entry::new(
    "start-in",
    "Start in",
    "Choose the Space and profile to use at startup and in new windows.",
)
.keywords(&[
    "launch",
    "default space",
    "default profile",
    "last used",
    "new window",
])
.when(AppState::has_spaces);

pub(super) static SHARE_SETTINGS: Entry = Entry::new(
    "share-settings",
    "Share settings",
    "Choose which settings to share across profiles.",
)
.keywords(&[
    "sync",
    "same",
    "all profiles",
    "appearance",
    "tabs",
    "search",
    "shortcuts",
])
.when(|state| {
    state.can_share_settings()
        && state
            .browser
            .spaces()
            .all()
            .iter()
            .any(|space| space.profile != ProfileId::DEFAULT.raw())
});

pub(super) static CONTAINERS: Entry = Entry::new(
    "containers",
    "Containers",
    "Containers separate logins and site data while sharing the profile’s history and bookmarks.",
)
.keywords(&[
    "accounts",
    "site data",
    "logins",
    "profiles",
    "containers",
    "make a space",
    "delete",
])
.when(|state| !managed_containers(state).is_empty());

fn managed_containers(state: &AppState) -> Vec<Container<'_>> {
    if state.settings.containers_enabled && state.has_spaces() {
        state.containers()
    } else {
        Vec::new()
    }
}

pub(super) fn section(cx: &mut PageContext) -> El {
    let create = Button::new("New Space")
        .icon(&icons::PLUS)
        .disabled(!cx.state.can_add_space())
        .on_press_tx(|state: &mut AppState, tx| state.open_space_editor(None, tx))
        .build(&cx.kit)
        .key("space-create");
    let mut rows = Vec::new();
    if cx.state.container_editor.is_none()
        && let Some(error) = &cx.state.profile_error
    {
        rows.push(alert(cx, error.clone()));
    }
    if cx.state.settings.containers_enabled {
        for profile in cx.state.openable_profiles() {
            if let Err(error) = cx.state.containers_of(profile.id) {
                rows.push(alert(cx, format!("Could not read containers: {error}")));
            }
        }
    }
    for space in cx.state.browser.spaces().all() {
        rows.push(space_row(cx, space));
    }
    if (START_IN.visible)(cx.state) {
        let mut choices = vec![(None, "Last used".to_owned())];
        choices.extend(
            cx.state
                .start_space_choices()
                .map(|space| (Some(space.id), space.name.clone())),
        );
        let select = Dropdown::setting("settings-start-in", START_IN.title)
            .width(super::shell::shrinking_control_width(cx))
            .current(cx.state.start_space())
            .options(choices)
            .on_choose(AppState::set_start_space)
            .build(cx.state, cx.theme, cx.overlays);
        rows.push(super::row::setting(cx, &START_IN, select));
    }
    if (SHARE_SETTINGS.visible)(cx.state) {
        rows.push(super::sharing::row(cx));
    }
    let containers = managed_containers(cx.state);
    if !containers.is_empty() {
        let heading = col()
            .w_full()
            .child(
                text(CONTAINERS.title)
                    .role("heading")
                    .font(type_::TITLE)
                    .color(cx.theme.text),
            )
            .child(
                text(CONTAINERS.description)
                    .font(type_::BODY)
                    .color(cx.theme.text_muted)
                    .wrap(),
            );
        rows.push(super::row::marked(cx, CONTAINERS.key(), heading));
        rows.extend(
            containers
                .into_iter()
                .map(|container| container_row(cx, container)),
        );
    }
    super::section_content(
        SPACES.title,
        cx.theme,
        Some(super::row::target(cx, &SPACES, create)),
        super::settings_rows(cx.theme, rows),
    )
}

fn alert(cx: &PageContext, error: String) -> El {
    text(error)
        .role("alert")
        .font(type_::BODY)
        .color(cx.theme.danger)
        .wrap()
}

fn name(cx: &PageContext, name: &str) -> El {
    text(name.to_owned())
        .font(type_::BODY)
        .color(cx.theme.text)
        .single_line()
        .truncate()
        .min_w(0.0)
}

fn space_row(cx: &mut PageContext, space: &Space) -> El {
    let id = space.id;
    let spaces = cx.state.browser.spaces();
    let only = spaces.len() == 1;
    let sharing = cx
        .state
        .browser
        .space_container_key(id)
        .and_then(|(profile, container)| cx.state.container_info(profile, container))
        .map(|info| format!("{} {}", info.label, info.kind()));
    let key = format!("space-row-{}-actions", id.raw());
    let trigger = controls::icon_button(
        &key,
        &format!("Actions for {}", space.name),
        &icons::MORE,
        theme::ICON_BUTTON,
        cx.theme,
    )
    .on_press_tx({
        let first = format!("{key}-menu-item0");
        move |state: &mut AppState, tx| {
            state.space_actions_menu = Some(id);
            tx.focus_when_shown(first.clone(), true);
        }
    });
    let mut menu = Menu::new(format!("{key}-menu"))
        .trigger(trigger)
        .focus_return(key)
        .placement(elaris_ui::Side::Bottom, elaris_ui::Align::End)
        .open(cx.state.space_actions_menu == Some(id))
        .on_close(|state: &mut AppState| state.space_actions_menu = None)
        .item(
            MenuItem::new("Edit Space…")
                .icon(&icons::EDIT)
                .shortcut_if(id == cx.state.browser.active_space(), Shortcut::EditSpace)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.space_actions_menu = None;
                    state.open_space_editor(Some(id), tx);
                }),
        )
        .item(
            MenuItem::new("Open in New Window")
                .icon(&icons::OPEN)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.space_actions_menu = None;
                    state.open_space_window(id, tx);
                }),
        );
    if cx.state.settings.containers_enabled
        && let Some((profile, current)) = cx.state.browser.space_container_key(id)
    {
        let mut choices = Submenu::new("Container").icon(&icons::PERSON);
        for info in cx
            .state
            .containers()
            .into_iter()
            .filter(|info| info.profile == profile)
        {
            let container = info.container;
            choices = choices.item(
                MenuItem::new(info.menu_label(profile))
                    .checked(container == current)
                    .on_select_tx(move |state: &mut AppState, tx| {
                        state.space_actions_menu = None;
                        if state.settings.containers_enabled
                            && state.browser.space_container_key(id) == Some((profile, current))
                        {
                            state.open_space_editor(Some(id), tx);
                            state.pick_space_container(container);
                            state.save_space_editor(tx);
                        }
                    }),
            );
        }
        choices = choices
            .separator()
            .item(
                MenuItem::new("New Container…").on_select(move |state: &mut AppState| {
                    state.space_actions_menu = None;
                    state.edit_container(profile, None);
                }),
            );
        menu = menu.nested(choices);
    }
    let menu = menu
        .separator()
        .item(
            MenuItem::new("Delete Space…")
                .icon(&icons::TRASH)
                .disabled(only)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.space_actions_menu = None;
                    state.open_space_editor(Some(id), tx);
                    state.ask_delete_space(tx);
                }),
        )
        .build(cx.state, cx.theme, cx.overlays);
    let muted = |label: String| {
        text(label)
            .font(type_::LABEL)
            .color(cx.theme.text_muted)
            .single_line()
            .truncate()
            .min_w(0.0)
    };
    let current = id == cx.state.browser.active_space();
    let status = || {
        text("This Space")
            .font(type_::LABEL)
            .color(cx.theme.text_muted)
            .wrap()
    };
    row()
        .key(format!("space-row-{}", id.raw()))
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(
            row()
                .size(theme::MENU_ICON, theme::MENU_ICON)
                .center()
                .a11y_hidden()
                .child(spaces::mark(space.icon.as_deref(), cx.theme.icon)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(name(cx, &space.name))
                .children(sharing.map(muted))
                .children((current && cx.narrow()).then(status)),
        )
        .children((current && !cx.narrow()).then(status))
        .child(menu)
}

fn container_row(cx: &PageContext, info: Container) -> El {
    let Container {
        profile, container, ..
    } = info;
    let id = format!("container-{}-{}", profile.raw(), container.raw());
    let title = row()
        .center_y()
        .gap(space::S2)
        .min_w(cx.theme.widen(110.0))
        .grow(1.0)
        .child(profiles::container_icon(info, cx.theme))
        .child(name(cx, info.label).help(info.label.to_owned()).grow(1.0));
    let line = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .flex_wrap()
        .child(title);
    if cx.state.container_delete == Some((profile, container)) {
        return col()
            .key(id)
            .w_full()
            .gap(space::S2)
            .child(line)
            .child(delete_confirmation(cx, info));
    }
    let line = line.key(id.clone());
    let actions = row().gap(space::S2).flex_wrap().child(
        Button::new("Edit…")
            .on_press(move |state: &mut AppState| state.edit_existing_container(profile, container))
            .build(&cx.kit)
            .key(format!("{id}-edit"))
            .label(format!("Edit {} {}", info.label, info.kind())),
    );
    if info.space.is_some() {
        return line.child(actions);
    }
    let original = (profile, container) == (ProfileId::DEFAULT, ContainerId::DEFAULT);
    let delete = (!original).then(|| {
        Button::new("Delete…")
            .variant(ButtonVariant::Neutral)
            .on_press_tx(move |state: &mut AppState, tx| {
                state.profile_error = None;
                state.container_delete = Some((profile, container));
                tx.focus_when_shown("container-delete-cancel", true);
            })
            .build(&cx.kit)
            .key(format!("{id}-delete"))
            .label(format!("Delete {} {}", info.label, info.kind()))
    });
    line.child(
        actions
            .child(
                Button::new("Make a Space")
                    .variant(ButtonVariant::Neutral)
                    .disabled(!cx.state.can_add_space())
                    .on_press_tx(move |state: &mut AppState, tx| {
                        state.make_space(profile, container, tx)
                    })
                    .build(&cx.kit)
                    .key(format!("{id}-make-space"))
                    .label(format!("Make a Space from {}", info.label)),
            )
            .children(delete),
    )
}

/// Says what deleting removes, and what it does not, before it can happen.
fn delete_confirmation(cx: &PageContext, info: Container) -> El {
    let data = if info.container == ContainerId::DEFAULT {
        "logins, site data, history, bookmarks and settings"
    } else {
        "logins and site data"
    };
    col()
        .w_full()
        .gap(space::S2)
        .child(
            text(format!(
                "Delete “{}”? Its {data} are erased. Downloaded files and passkeys stay.",
                info.label
            ))
            .font(type_::BODY)
            .color(cx.theme.text)
            .wrap(),
        )
        .child(
            actions([
                Button::new(if info.container == ContainerId::DEFAULT {
                    "Erase Profile"
                } else {
                    "Erase Container"
                })
                .variant(ButtonVariant::Danger)
                .on_press_tx(AppState::delete_container)
                .build(&cx.kit)
                .key("container-delete-confirm"),
                Button::new("Cancel")
                    .variant(ButtonVariant::Neutral)
                    .on_press(|state: &mut AppState| state.container_delete = None)
                    .build(&cx.kit)
                    .key("container-delete-cancel"),
            ])
            .flex_wrap(),
        )
}
