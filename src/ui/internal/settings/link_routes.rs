// SPDX-License-Identifier: GPL-3.0-only

use super::{
    layout::{LINK_ROUTES, WEBSITE_RULES},
    row::setting,
    shell::control_width,
};
use crate::app::AppState;
use crate::ui::components::menu::Dropdown;
use crate::ui::internal::PageContext;
use crate::ui::theme;
use elaris_ui::tok::{space, type_};
use elaris_ui::{El, Key, col, row, text, text_input};
use elaris_ui_kit::{Button, ButtonVariant};

fn destinations(state: &AppState) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Mini window".to_owned()))
        .chain(
            state
                .browser
                .spaces()
                .all()
                .iter()
                .map(|s| (s.name.clone(), s.name.clone())),
        )
        .collect()
}

pub(super) fn rows(cx: &mut PageContext) -> Vec<El> {
    let state = cx.state;
    let theme = cx.theme;
    let options = destinations(state);
    let default = state.default_link_space();
    let current = if options.iter().any(|(value, _)| *value == default) {
        default
    } else {
        String::new()
    };
    let picker = Dropdown::setting("route-default", LINK_ROUTES.title)
        .width(control_width(cx))
        .options(options)
        .current(current)
        .on_choose(AppState::set_default_link_space)
        .build(state, theme, cx.overlays);
    let mut rows = vec![setting(cx, &LINK_ROUTES, picker)];
    let add = if state.route_editor.open {
        elaris_ui::el()
    } else {
        Button::new("Add rule")
            .variant(ButtonVariant::Neutral)
            .on_press_tx(|state: &mut AppState, tx| state.edit_link_route(None, tx))
            .build(&cx.kit)
            .key("route-add")
    };
    rows.push(setting(cx, &WEBSITE_RULES, add));
    if state.route_editor.open {
        rows.push(editor(cx));
    }
    for (i, (host, space)) in state
        .settings
        .link_routes
        .iter()
        .filter(|(key, _)| key != "*")
        .enumerate()
    {
        let (site, scope) = if let Some(domain) = host.strip_prefix("*.") {
            (domain, "Subdomains only")
        } else if let Some(domain) = host.strip_prefix('.') {
            (domain, "Site and subdomains")
        } else {
            (host.as_str(), "This site only")
        };
        let name = if space.is_empty() {
            "Mini window".to_owned()
        } else if state
            .browser
            .spaces()
            .all()
            .iter()
            .any(|s| s.name == *space)
        {
            space.clone()
        } else {
            format!("Mini window ({space} unavailable)")
        };
        let summary = col()
            .min_w(0.0)
            .gap(space::S1)
            .child(
                text(site)
                    .font(type_::BODY)
                    .color(theme.text)
                    .single_line()
                    .help(site),
            )
            .child(
                text(format!("{scope} → {name}"))
                    .font(type_::BODY)
                    .color(theme.text_muted)
                    .wrap(),
            );
        let (up, edit, remove) = (host.clone(), host.clone(), host.clone());
        let actions = row()
            .center_y()
            .gap(space::S1)
            .children((i > 0).then(|| {
                Button::new("Move Up")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |state: &mut AppState| state.move_route_up(&up))
                    .build(&cx.kit)
                    .label(format!("Move the rule for {site} up"))
            }))
            .child(
                Button::new("Edit")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(move |state: &mut AppState, tx| {
                        state.edit_link_route(Some(&edit), tx)
                    })
                    .build(&cx.kit)
                    .label(format!("Edit the rule for {site}")),
            )
            .child(
                Button::new("Remove")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(move |state: &mut AppState, tx| state.remove_route(&remove, tx))
                    .build(&cx.kit)
                    .label(format!("Remove the rule for {site}")),
            );
        let rule = if cx.compact {
            col().gap(space::S2).child(summary.w_full()).child(actions)
        } else {
            row()
                .center_y()
                .gap(space::S2)
                .child(summary.grow(1.0))
                .child(actions)
        };
        rows.push(rule.key(format!("route-{host}")).w_full());
    }
    rows
}

fn editor(cx: &mut PageContext) -> El {
    let state = cx.state;
    let theme = cx.theme;
    let draft = &state.route_editor;
    let field = text_input(&draft.input, type_::BODY)
        .key("route-host")
        .label("Website")
        .placeholder("Enter a domain or paste a link", theme.text_muted)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .on_edit(|state: &mut AppState| &mut state.route_editor.input)
        .on_input_key(|state: &mut AppState, event, tx| {
            match event.key {
                Key::Enter if state.route_pattern().is_ok() => state.save_link_route(),
                Key::Escape => state.route_editor = Default::default(),
                _ => return false,
            }
            tx.focus("route-add", true);
            true
        });
    let field = row()
        .w_full()
        .center_y()
        .h(theme::FIELD_HEIGHT)
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .fill(theme.address_field)
        .border(1.0, theme.control_border)
        .focus_within_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .child(field);
    let scope = Dropdown::setting("route-scope", "Match websites")
        .options([
            ("", "This site only"),
            (".", "Site and subdomains"),
            ("*.", "Subdomains only"),
        ])
        .current(draft.scope)
        .on_choose(|state, value| state.route_editor.scope = value)
        .build(state, theme, cx.overlays);
    let destination = Dropdown::setting("route-space", "Open in")
        .options(destinations(state))
        .current(draft.space.clone())
        .on_choose(|state, space| state.route_editor.space = space)
        .build(state, theme, cx.overlays);
    let label = |s: &str| text(s).font(type_::BODY).color(theme.text);
    let choices = if cx.compact {
        col()
            .gap(space::S2)
            .child(scope)
            .child(label("Open in"))
            .child(destination)
    } else {
        row()
            .center_y()
            .gap(space::S3)
            .child(scope)
            .child(label("Open in"))
            .child(destination)
    };
    let pattern = state.route_pattern();
    let hint = if draft.input.text.trim().is_empty() {
        None
    } else {
        Some(match &pattern {
            Err(error) => label(error).wrap().role("alert"),
            Ok(key) => {
                let host = key.trim_start_matches(['*', '.']);
                let target = if draft.space.is_empty() {
                    "Mini window"
                } else {
                    &draft.space
                };
                let example = match draft.scope {
                    "." => format!("{host} and sites like docs.{host}"),
                    "*." => format!("Sites like docs.{host}, but not {host}"),
                    _ => host.to_owned(),
                };
                label(&format!("{example} → {target}"))
                    .color(theme.text_muted)
                    .wrap()
            }
        })
    };
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Neutral)
        .on_press_tx(|state: &mut AppState, tx| {
            state.route_editor = Default::default();
            tx.focus("route-add", true);
        })
        .build(&cx.kit);
    let save = Button::new(if draft.original.is_some() {
        "Save Changes"
    } else {
        "Save Rule"
    })
    .disabled(pattern.is_err())
    .on_press_tx(|state: &mut AppState, tx| {
        state.save_link_route();
        tx.focus("route-add", true);
    })
    .build(&cx.kit)
    .key("route-save");
    col()
        .w_full()
        .gap(space::S3)
        .child(label(if draft.original.is_some() {
            "Edit website rule"
        } else {
            "New website rule"
        }))
        .child(field)
        .child(choices)
        .children(hint)
        .child(
            row()
                .w_full()
                .center_y()
                .justify_end()
                .gap(space::S2)
                .child(cancel)
                .child(save),
        )
}
