// SPDX-License-Identifier: GPL-3.0-only

//! Profiles: each has its own history, bookmarks, downloads, settings and website data.

use elaris_core::context::ProfileId;
use elaris_core::profiles::{ProfileInfo, ProfileState};
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, col, row, text};
use elaris_ui_kit::{Button, ButtonVariant};

use crate::app::AppState;
use crate::ui::components::widgets::actions;
use crate::ui::components::{
    controls,
    menu::{Menu, MenuItem},
};
use crate::ui::internal::PageContext;
use crate::ui::{icons, profiles, theme};

use super::captioned_section;
use super::entry::Entry;

pub(super) static PROFILES: Entry = Entry::new(
    "profiles",
    "Profiles",
    "Profiles keep history, bookmarks, site data and, unless you share them, settings separate. They share passkeys and system credentials.",
)
.keywords(&["accounts", "people", "users", "switch", "work", "personal", "containers", "sign-ins"]);

pub(super) static SHARE_SETTINGS: Entry = Entry::new(
    "share-settings",
    "Share settings across profiles",
    "Choose settings for every profile to use. Each profile's own come back when you turn this off.",
)
.keywords(&["sync", "same", "all profiles", "appearance", "tabs", "search", "shortcuts"])
.when(AppState::can_share_settings);

pub(super) static ASK_NEW_TAB_PROFILE: Entry = Entry::new(
    "ask-new-tab-profile",
    "Ask which profile to use for each new tab",
    "Clicking New Tab lists your profiles. The shortcut keeps a named container or uses the space’s profile.",
)
.keywords(&["new tab", "container", "profile", "menu"]);

pub(super) static PROFILE_TABS_IN_OWN_SPACE: Entry = Entry::new(
    "profile-tabs-in-own-space",
    "Open tabs of another profile in that profile's space",
    "A new tab in another profile goes to the space that profile last used, if it has one.",
)
.keywords(&["new tab", "container", "profile", "space", "move"]);

pub(super) fn profiles(cx: &mut PageContext) -> El {
    let create = Button::new("New Profile")
        .icon(&icons::PLUS)
        .on_press(|state: &mut AppState| state.edit_profile(None))
        .build(&cx.kit)
        .key("profile-create");
    let mut rows = Vec::new();
    if !cx.state.profile_editor
        && let Some(error) = &cx.state.profile_error
    {
        rows.push(
            text(error.clone())
                .role("alert")
                .font(type_::BODY)
                .color(cx.theme.danger)
                .wrap(),
        );
    }
    for profile in cx.state.profile_list() {
        rows.push(profile_row(cx, profile));
    }
    if (SHARE_SETTINGS.visible)(cx.state) {
        rows.push(super::sharing::row(cx));
    }
    let profile = cx.state.window_profile();
    if !cx.state.browser.private && cx.state.browser.profile_lease(profile).is_some() {
        rows.push(
            row()
                .w_full()
                .center_y()
                .gap(space::S2)
                .flex_wrap()
                .child(
                    text("Site containers")
                        .font(type_::TITLE)
                        .color(cx.theme.text)
                        .grow(1.0),
                )
                .child(
                    Button::new("New Container")
                        .icon(&icons::PLUS)
                        .on_press(move |state: &mut AppState| state.edit_container(profile))
                        .build(&cx.kit)
                        .key("container-create"),
                ),
        );
        rows.push(text("Use separate sign-ins and site data in this profile. Right-click a tab or link and choose Open in Container to open a copy.")
            .font(type_::BODY).color(cx.theme.text_muted).wrap());
        match cx.state.containers_of(profile) {
            Err(error) => rows.push(
                text(format!("Could not read containers: {error}"))
                    .role("alert")
                    .color(cx.theme.danger)
                    .wrap(),
            ),
            Ok(entries) => {
                for info in entries {
                    let id = info.id;
                    let confirm = cx.state.container_delete == Some((profile, id));
                    let mut line = row()
                        .w_full()
                        .center_y()
                        .gap(space::S2)
                        .child(profiles::container_dot(info))
                        .child(
                            text(info.name.clone())
                                .font(type_::BODY)
                                .color(cx.theme.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        );
                    if !confirm {
                        line = line.child(
                            Button::new("Delete…")
                                .variant(ButtonVariant::Neutral)
                                .on_press(move |state: &mut AppState| {
                                    state.container_delete = Some((profile, id))
                                })
                                .build(&cx.kit)
                                .key(format!("delete-container-{}", id.raw()))
                                .label(format!("Delete {} container", info.name)),
                        );
                    }
                    rows.push(line);
                    if confirm {
                        rows.push(text(format!("Delete “{}” and permanently erase its cookies, cache and site data? Shared history and downloaded files will remain.", info.name))
                        .font(type_::BODY).color(cx.theme.text).wrap());
                        rows.push(
                            actions([
                                Button::new("Delete Container")
                                    .variant(ButtonVariant::Danger)
                                    .on_press_tx(move |state: &mut AppState, tx| {
                                        state.delete_container(profile, id, tx)
                                    })
                                    .build(&cx.kit),
                                Button::new("Cancel")
                                    .variant(ButtonVariant::Neutral)
                                    .on_press(|state: &mut AppState| state.container_delete = None)
                                    .build(&cx.kit),
                            ])
                            .flex_wrap(),
                        );
                    }
                }
            }
        }
    }
    rows.extend(super::general::profile_switch(cx));
    rows.push(super::row::preference(
        cx,
        &ASK_NEW_TAB_PROFILE,
        |state| state.app_setting(|settings| settings.ask_new_tab_profile),
        AppState::set_ask_new_tab_profile,
    ));
    rows.push(super::row::preference(
        cx,
        &PROFILE_TABS_IN_OWN_SPACE,
        |state| state.app_setting(|settings| settings.profile_tabs_in_own_space),
        AppState::set_profile_tabs_in_own_space,
    ));
    captioned_section(cx, "Profiles", &PROFILES, None, Some(create), rows)
}

fn profile_row(cx: &mut PageContext, profile: &ProfileInfo) -> El {
    let id = profile.id;
    let current = id == cx.state.window_profile();
    let active = profile.state == ProfileState::Active;
    let opened = cx.state.profile_has_windows(id);
    let key = format!("profile-actions-{}", id.raw());
    let trigger = controls::icon_button(
        &key,
        &format!("Actions for {}", profile.name),
        &icons::MORE,
        theme::ICON_BUTTON,
        cx.theme,
    )
    .on_press_tx(move |state: &mut AppState, tx| {
        state.profile_actions_menu = Some(id);
        tx.focus_when_shown(format!("profile-actions-{}-menu-item0", id.raw()), true);
    });
    let mut menu = Menu::new(format!("{key}-menu"))
        .trigger(trigger)
        .focus_return(key)
        .placement(elaris_ui::Side::Bottom, elaris_ui::Align::End)
        .open(cx.state.profile_actions_menu == Some(id))
        .on_close(|state: &mut AppState| state.profile_actions_menu = None)
        .item(MenuItem::new("Edit Profile…").disabled(!active).on_select(
            move |state: &mut AppState| {
                if let Some(profile) = state.profile_list().iter().find(|p| p.id == id).cloned() {
                    state.edit_profile(Some(profile));
                }
            },
        ));
    if active {
        menu = menu.item(
            MenuItem::new("Open in New Window")
                .on_select(move |state: &mut AppState| state.open_profile_window(id)),
        );
    }
    if id != ProfileId::DEFAULT && !current {
        menu = menu
            .separator()
            .item(MenuItem::new("Delete Profile…").on_select_tx(
                move |state: &mut AppState, tx| {
                    state.ask_delete_profile(id);
                    tx.scroll_into_view("profile-delete-confirm");
                },
            ));
    }
    let menu = menu.build(cx.state, cx.theme, cx.overlays);
    let status = if !active {
        Some("Not ready")
    } else if current {
        Some("This space")
    } else if id == ProfileId::DEFAULT {
        Some("Default")
    } else {
        None
    };
    let name = text(profile.name.clone())
        .font(type_::BODY)
        .color(cx.theme.text)
        .single_line()
        .truncate()
        .min_w(0.0);
    let switch = (!current && active).then(|| {
        Button::new("Switch")
            .variant(ButtonVariant::GhostMuted)
            .on_press_tx(move |state: &mut AppState, tx| state.switch_to_profile(id, tx))
            .build(&cx.kit)
    });
    let line = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(profiles::badge(
            profile,
            opened && !current,
            cx.theme,
            cx.reduced_motion,
        ));
    let status = status.map(|label| text(label).font(type_::LABEL).color(cx.theme.text_muted));
    let mut column = col()
        .key(format!("profile-{}", id.raw()))
        .w_full()
        .gap(space::S2)
        .transition(theme::overlay_row_transition(
            cx.reduced_motion,
            elaris_ui::Side::Bottom,
        ))
        .animated_changes();
    column = if cx.narrow() {
        let copy = col().grow(1.0).min_w(0.0).child(name).children(status);
        column.child(line.child(copy).child(menu)).children(switch)
    } else {
        column.child(
            line.child(name.grow(1.0))
                .children(status)
                .children(switch)
                .child(menu),
        )
    };
    if cx.state.profile_delete_confirm == Some(id) {
        column = column.child(delete_confirmation(cx, profile));
    }
    column
}

/// Says what deleting removes, and what it does not, before it can happen.
fn delete_confirmation(cx: &PageContext, profile: &ProfileInfo) -> El {
    let id = profile.id;
    col()
        .key("profile-delete-confirm")
        .transition(theme::overlay_row_transition(
            cx.reduced_motion,
            elaris_ui::Side::Bottom,
        ))
        .animated_changes()
        .w_full()
        .gap(space::S2)
        .child(
            text(format!(
                "Delete “{}”? Its history, bookmarks, cookies, site data and \
                 settings will be permanently deleted. Downloaded files, passkeys and \
                 system credentials will remain.",
                profile.name
            ))
            .font(type_::BODY)
            .color(cx.theme.text)
            .wrap(),
        )
        .child(
            actions([
                Button::new("Delete Profile")
                    .variant(ButtonVariant::Danger)
                    .on_press_tx(move |state: &mut AppState, tx| {
                        state.confirm_delete_profile(id, tx)
                    })
                    .build(&cx.kit)
                    .key("profile-delete"),
                Button::new("Cancel")
                    .variant(ButtonVariant::Neutral)
                    .on_press(AppState::cancel_delete_profile)
                    .build(&cx.kit),
            ])
            .flex_wrap(),
        )
}
