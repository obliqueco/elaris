// SPDX-License-Identifier: GPL-3.0-only

use elaris::ladybird::{ExtensionPermissions, InstalledExtension};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, GrowthSpec, ScrollSpec, Transition, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant, Dialog, IconButton, IconButtonVariant};

use super::filters::{pinned, status};
use super::{PageContext, hint, identity, note};
use crate::app::AppState;
use crate::ui::components::{rule::hairline, widgets};
use crate::ui::{EXTENSIONS_SCROLL, icons, theme};

pub(super) fn view(
    cx: &mut PageContext,
    list: &[InstalledExtension],
    items: &[&InstalledExtension],
) -> El {
    if list.is_empty() {
        let target = cx.search_target(crate::ui::DISCOVER_SEARCH);
        return widgets::list_message(
            &icons::EXTENSION,
            "No extensions installed",
            "Browse Firefox Add-ons or install an extension from a file you trust.",
            cx,
        )
        .child(
            Button::new("Discover Extensions")
                .variant(ButtonVariant::Submit)
                .on_press_tx(move |state: &mut AppState, tx| {
                    state.discover_extensions();
                    tx.focus(&target, false);
                })
                .build(&cx.kit)
                .key("extensions-browse"),
        );
    }
    let state = cx.state;
    let page = &state.extensions_page;
    if let Some(id) = &page.removing
        && let Some(item) = list
            .iter()
            .find(|item| item.id == *id && !item.removal_pending)
    {
        removal_dialog(cx, item);
    }
    if items.is_empty() {
        let filtered = page.filter != crate::app::ExtensionFilter::All;
        return widgets::list_message(
            &icons::SEARCH,
            "No matching extensions",
            if filtered {
                "Try another name or change the filter."
            } else {
                "Try part of an extension name or ID."
            },
            cx,
        )
        .child(
            cx.clear_search_button(
                if filtered {
                    "Clear Filters"
                } else {
                    "Clear Search"
                },
                crate::ui::EXTENSIONS_SEARCH,
                AppState::reset_extension_filters,
            )
            .key("extensions-reset"),
        );
    }
    let mut cards = col()
        .w_full()
        .gap(theme::PAGE_GROUP_GAP)
        .child_exit(Transition::none());
    for item in items {
        cards = cards.child(card(cx, item));
    }
    cards
}

fn card(cx: &mut PageContext, item: &InstalledExtension) -> El {
    let shown = cx.state.extensions_page.expanded.contains(&item.id);
    let mut controls = row().center_y().gap(space::S3);
    if !item.removal_pending {
        if item.enabled || cx.state.is_extension_pinned(&item.id) {
            controls = controls.child(pin(cx, item));
        }
        let id = item.id.clone();
        let enabled = item.enabled;
        controls = controls.child(cx.switch(
            &format!("extension-enabled-{id}"),
            &format!("Turn {} on or off", item.name),
            move |_| enabled,
            move |state, next, _| state.set_extension_enabled(&id, next),
        ));
    }
    let id = item.id.clone();
    let label = if shown {
        "Hide details"
    } else {
        "Show details"
    };
    let chevron = if shown {
        &icons::CHEVRON_UP
    } else {
        &icons::CHEVRON_DOWN
    };
    let disclosure = Button::new("Details")
        .icon(chevron)
        .variant(ButtonVariant::Ghost)
        .expanded(shown)
        .on_press(move |state: &mut AppState| state.toggle_extension_permissions(&id))
        .build(&cx.kit)
        .label(format!("{label} for {}", item.name))
        .key(format!("extension-permissions-{}", item.id));
    let disclosure = if shown {
        let key = format!("extension-{}", item.id);
        disclosure.on_focus_change_any(move |focused, tx| {
            if focused && tx.focus_visible() {
                tx.scroll_center_in_instant(EXTENSIONS_SCROLL, &key);
            }
        })
    } else {
        disclosure
    };
    let status_label = if item.removal_pending {
        "Removal pending"
    } else if !item.enabled {
        "Disabled"
    } else if item.can_review {
        "Review required"
    } else if !item.loaded {
        "Not running"
    } else {
        "Enabled"
    };
    let mut subtitle = format!("{status_label} · v{}", item.version);
    if item.private_browsing_allowed && !item.private_browsing_refused {
        subtitle.push_str(" · Private access");
    }
    let title = identity(cx, &item.id, &item.name, &subtitle);
    let heading = if cx.compact {
        col()
            .w_full()
            .gap(space::S2)
            .child(row().w_full().child(title))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_between()
                    .flex_wrap()
                    .child(disclosure)
                    .child(controls),
            )
    } else {
        row()
            .w_full()
            .center_y()
            .gap(space::S3)
            .child(title)
            .child(controls)
            .child(disclosure)
    };
    let surface = if shown {
        widgets::section_frame(cx.theme)
    } else {
        widgets::group(cx.theme)
    };
    let mut card = surface
        .key(format!("extension-{}", item.id))
        .role("group")
        .label(&item.name)
        .growth(GrowthSpec::default())
        .child(
            col()
                .w_full()
                .px(theme::PAGE_GROUP_PADDING)
                .py(theme::PAGE_ROW_PADDING)
                .gap(space::S2)
                .child(heading)
                .children(status(item).map(|message| notice(cx, item, message))),
        );
    if shown {
        card = card.child(details(cx, item));
    }
    card
}

fn pin(cx: &PageContext, item: &InstalledExtension) -> El {
    let horizontal = cx.state.horizontal_tabs();
    let pinned = pinned(cx.state, item);
    let label = if pinned {
        "Unpin"
    } else if horizontal {
        "Pin to toolbar"
    } else {
        "Pin to address bar"
    };
    let id = item.id.clone();
    let name = item.name.clone();
    IconButton::new(if pinned {
        &icons::PIN_FILLED
    } else {
        &icons::PIN
    })
    .variant(if pinned {
        IconButtonVariant::Neutral
    } else {
        IconButtonVariant::GhostMuted
    })
    .label(format!("{label}: {}", item.name))
    .help(label)
    .pressed(pinned)
    .on_press_tx(move |state: &mut AppState, tx| {
        if pinned {
            state.set_extension_pinned(&id, false);
        } else {
            state.set_address_pin(&id, &name, true);
            crate::ui::toolbar::reveal_extension_pin(&id, tx);
        }
    })
    .build(&cx.kit)
    .key(format!("extension-pin-{}", item.id))
}

fn notice(cx: &PageContext, item: &InstalledExtension, message: &str) -> El {
    let copy = hint(cx.theme, message);
    let mut line = if cx.compact { col() } else { row().center_y() };
    line = line
        .w_full()
        .gap(space::S2)
        .padding(space::S2)
        .radius(theme::MENU_ITEM_RADIUS)
        .fill(cx.theme.overlay_control)
        .child(if cx.compact {
            copy
        } else {
            col().grow(1.0).min_w(0.0).child(copy)
        });
    if item.can_review && !item.removal_pending {
        let id = item.id.clone();
        line = line.child(
            Button::new("Review")
                .variant(ButtonVariant::Submit)
                .on_press(move |state: &mut AppState| state.review_extension(&id))
                .build(&cx.kit)
                .label(format!("Review {}", item.name))
                .key(format!("extension-review-{}", item.id)),
        );
    }
    line
}

fn details(cx: &mut PageContext, item: &InstalledExtension) -> El {
    let theme = cx.theme;
    let show_containers = !item.removal_pending && cx.state.settings.containers_enabled;
    let groups = match item.permissions.as_deref() {
        None => vec![note("Permissions couldn’t be read.", theme)],
        Some([]) => vec![note("This extension requests no permissions.", theme)],
        Some(groups) => groups
            .iter()
            .map(|group| permission_group(group, cx))
            .collect(),
    };
    let permissions = col()
        .w_full()
        .gap(space::S3)
        .child(
            text("Permissions")
                .font(theme::PAGE_SECTION_TITLE)
                .role("heading")
                .color(theme.text),
        )
        .children(groups);
    let mut body = widgets::group(theme)
        .px(theme::PAGE_GROUP_PADDING)
        .py(theme::PAGE_ROW_PADDING)
        .gap(space::S3)
        .key(format!("extension-permissions-list-{}", item.id))
        .children((!item.removal_pending).then(|| private_access(cx, item)))
        .children((!item.removal_pending).then(|| hairline(theme.separator)))
        .children(show_containers.then(|| works_in(cx, item)))
        .children(show_containers.then(|| hairline(theme.separator)))
        .child(permissions)
        .child(
            text(format!("ID: {}", item.id))
                .font(type_::LABEL)
                .color(theme.text_muted)
                .wrap_anywhere()
                .selectable(true),
        );
    if !item.removal_pending {
        let mut actions = row().w_full().center_y().justify_between();
        if item.has_options && item.enabled && !item.can_review {
            let id = item.id.clone();
            actions = actions.child(
                Button::new("Options")
                    .icon(&icons::SETTINGS)
                    .on_press(move |state: &mut AppState| state.open_extension_options(&id))
                    .build(&cx.kit)
                    .label(format!("Options for {}", item.name))
                    .key(format!("extension-options-{}", item.id)),
            );
        } else {
            actions = actions.justify_end();
        }
        let id = item.id.clone();
        let danger = theme.danger;
        body = body.child(hairline(theme.separator)).child(
            actions.child(
                Button::new("Remove…")
                    .variant(ButtonVariant::Ghost)
                    .label_with(move |style, _| text("Remove…").font(style).color(danger))
                    .on_press(move |state: &mut AppState| {
                        state.extensions_page.removing = Some(id.clone())
                    })
                    .build(&cx.kit)
                    .label(format!("Remove {}…", item.name))
                    .key(format!("extension-remove-{}", item.id)),
            ),
        );
    }
    body
}

fn private_access(cx: &mut PageContext, item: &InstalledExtension) -> El {
    if item.private_browsing_refused {
        return hint(cx.theme, "This extension can’t run in private windows.");
    }
    let id = item.id.clone();
    let allowed = item.private_browsing_allowed;
    let switch = cx.switch(
        &format!("extension-private-{id}"),
        &format!("Allow {} in private windows", item.name),
        move |_| allowed,
        move |state, next, _| state.set_extension_private_browsing_allowed(&id, next),
    );
    widgets::switch_setting(
        cx,
        "Allow in private windows",
        "This extension may read and change pages you visit in private windows.",
        switch,
    )
}

/// The containers this extension runs in, with a switch for each but the ordinary one.
fn works_in(cx: &mut PageContext, item: &InstalledExtension) -> El {
    let theme = cx.theme;
    let mut section = col()
        .w_full()
        .gap(space::S3)
        .key(format!("extension-works-in-{}", item.id))
        .child(
            text("Works in")
                .font(theme::PAGE_SECTION_TITLE)
                .role("heading")
                .color(theme.text),
        );
    let containers = cx.state.containers();
    let revision = cx.state.extensions_page.list_revision;
    let others = containers.len() > 1;
    for container in containers {
        let site = container.key();
        if site == (ProfileId::DEFAULT, ContainerId::DEFAULT) {
            let always = text("Always allowed")
                .font(type_::BODY)
                .color(theme.text_muted);
            let label = widgets::row_title(container.label, theme)
                .grow(1.0)
                .min_w(0.0)
                .wrap();
            section = section.child(widgets::inline_setting(cx, label, always));
            continue;
        }
        let label = container.label;
        let on = cx.state.extension_works_in(&item.id, site);
        let id = item.id.clone();
        let switch = cx.switch(
            &format!(
                "extension-works-in-{id}-{}-{}",
                container.profile.raw(),
                container.container.raw()
            ),
            &format!("Use {} in {label}", item.name),
            move |_| on,
            move |state, next, _| {
                if state.extensions_page.list_revision == revision {
                    state.set_extension_works_in(&id, site, next);
                }
            },
        );
        section = section.child(widgets::switch_setting(cx, label, "", switch));
    }
    section.child(hint(
        theme,
        if others {
            "Each container keeps its own extension data, so you may need to log in to the \
             extension again. Reload open pages after you turn access on. Turning it off stops \
             the extension there at once, but pages it already changed stay that way until you \
             reload them."
        } else {
            "Containers you add appear here."
        },
    ))
}

fn permission_group(group: &ExtensionPermissions, cx: &PageContext) -> El {
    let title = text(&group.heading)
        .font(type_::TITLE)
        .color(cx.theme.text)
        .wrap();
    let lines = col()
        .gap(space::S1)
        .children(group.lines.iter().map(|line| {
            row()
                .w_full()
                .gap(space::S2)
                .child(
                    el().size(space::S1, space::S1)
                        .mt(space::S2)
                        .radius(space::S1)
                        .fill(cx.theme.icon),
                )
                .child(col().grow(1.0).min_w(0.0).child(note(line, cx.theme)))
        }));
    if cx.compact {
        col()
            .w_full()
            .gap(space::S1)
            .child(title)
            .child(lines.w_full())
    } else {
        row()
            .w_full()
            .gap(space::S3)
            .child(title.w(theme::PAGE_LIST_MIN_WIDTH))
            .child(lines.min_w(0.0).grow(1.0))
    }
}

fn removal_dialog(cx: &mut PageContext, item: &InstalledExtension) {
    let kit = cx.theme.dialog_kit();
    let cancel = |state: &mut AppState| state.extensions_page.removing = None;
    let id = item.id.clone();
    let message = col()
        .w_full()
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(space::S3)
        .child(
            row()
                .w_full()
                .child(identity(cx, &item.id, &item.name, &item.id)),
        )
        .child(note(
            "This deletes the extension and its saved data from Elaris. You can’t undo this.",
            cx.theme,
        ));
    let actions = widgets::dialog_actions(
        &kit,
        [
            Button::new("Cancel")
                .on_press(cancel)
                .build(&kit)
                .key("extensions-cancel-removal")
                .autofocus(),
            Button::new("Remove")
                .variant(ButtonVariant::Danger)
                .on_press(move |state: &mut AppState| {
                    if state
                        .extensions_page
                        .removing
                        .take_if(|target| target == &id)
                        .is_some()
                    {
                        state.remove_extension(&id);
                    }
                })
                .build(&kit)
                .key("extensions-confirm-removal"),
        ],
    );
    Dialog::new("extensions-remove", "Remove extension?")
        .open(true)
        .fit()
        .width(theme::PAGE_DIALOG_WIDTH)
        .click_outside(false)
        .on_close(cancel)
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.0)
                .px(theme::DIALOG_INSET)
                .child(message),
        )
        .child(actions)
        .build(&kit, cx.overlays);
}
