// SPDX-License-Identifier: GPL-3.0-only

use elaris::ladybird::{ExtensionPermissions, InstalledExtension};
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, GrowthSpec, ScrollSpec, Transition, col, el, row, text};
use elaris_ui_kit::{Button, ButtonVariant, Dialog, IconButton, IconButtonVariant};

use super::filters::status;
use super::{PageContext, hint, identity, note, panel};
use crate::app::AppState;
use crate::ui::components::{rule::hairline, widgets};
use crate::ui::{EXTENSIONS_SCROLL, icons, theme};

pub(super) fn view(
    cx: &mut PageContext,
    list: &[InstalledExtension],
    items: &[&InstalledExtension],
) -> El {
    if list.is_empty() {
        return panel(cx.theme)
            .py(theme::PAGE_SECTION_GAP)
            .center()
            .child(widgets::message(
                &icons::EXTENSION,
                "No extensions installed",
                "Browse Firefox Add-ons or install a trusted file.",
                cx.theme,
            ))
            .child(
                row().center().child(
                    Button::new("Discover extensions")
                        .variant(ButtonVariant::Submit)
                        .on_press_tx(|state: &mut AppState, tx| {
                            state.discover_extensions();
                            tx.focus(crate::ui::DISCOVER_SEARCH, false);
                        })
                        .build(&cx.kit)
                        .key("extensions-browse"),
                ),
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
        return panel(cx.theme)
            .center()
            .pb(theme::PAGE_SECTION_GAP)
            .child(widgets::message(
                &icons::SEARCH,
                "No matching extensions",
                "Try another name or change the filter.",
                cx.theme,
            ))
            .child(
                Button::new("Clear filters")
                    .on_press_tx(AppState::reset_extension_filters)
                    .build(&cx.kit)
                    .key("extensions-reset"),
            );
    }
    let mut cards = col().w_full().gap(space::S3).child_exit(Transition::none());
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
    let mut card = panel(cx.theme)
        .key(format!("extension-{}", item.id))
        .role("group")
        .label(&item.name)
        .growth(GrowthSpec::default())
        .child(
            col()
                .w_full()
                .padding(theme::PAGE_GROUP_PADDING)
                .gap(space::S2)
                .child(heading)
                .children(status(item).map(|message| notice(cx, item, message))),
        );
    if shown {
        card = card
            .child(widgets::separator(cx.theme))
            .child(details(cx, item));
    }
    card
}

fn pin(cx: &PageContext, item: &InstalledExtension) -> El {
    let horizontal = cx.state.horizontal_tabs();
    let pinned = !item.enabled
        || if horizontal {
            cx.state.is_extension_pinned(&item.id)
        } else {
            cx.state.pinned_extensions().in_address_bar(&item.id)
        };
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
    .on_press(move |state: &mut AppState| {
        if pinned {
            state.set_extension_pinned(&id, false);
        } else {
            state.set_address_pin(&id, &name, true);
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
    let mut body = col()
        .w_full()
        .padding(theme::PAGE_GROUP_PADDING)
        .gap(space::S3)
        .key(format!("extension-permissions-list-{}", item.id))
        .children((!item.removal_pending).then(|| private_access(cx, item)))
        .children((!item.removal_pending).then(|| hairline(theme.separator)))
        .child(permissions)
        .child(
            text(format!("ID: {}", item.id))
                .font(type_::LABEL)
                .color(theme.text_muted)
                .wrap()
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
    widgets::inline_preference(
        cx,
        "Allow in private windows",
        "This extension may see and change what you do in private windows.",
        switch,
    )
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
        .scroll(ScrollSpec { stick_bottom: false })
        .gap(space::S3)
        .child(row().w_full().child(identity(cx, &item.id, &item.name, &item.id)))
        .child(note("This will delete the extension and its saved data from this browser. This can’t be undone.", cx.theme));
    let actions = row()
        .w_full()
        .justify_end()
        .gap(space::S2)
        .child(
            Button::new("Cancel")
                .on_press(cancel)
                .build(&kit)
                .key("extensions-cancel-removal")
                .autofocus(),
        )
        .child(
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
                .gap(space::S3)
                .px(theme::DIALOG_INSET)
                .pb(theme::DIALOG_INSET)
                .child(message)
                .child(actions),
        )
        .build(&kit, cx.overlays);
}
