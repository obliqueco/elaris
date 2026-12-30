// SPDX-License-Identifier: GPL-3.0-only

use crate::app::{self, AppState};
use crate::ui::components::{controls, identity, menu::Popover, widgets};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, ScrollSpec, Side, col, el, icon, row, text};

pub(super) fn trigger(state: &AppState, theme: &Theme, layer: &mut Vec<El>) -> El {
    let open = state.open_dropdown == Some("toolbar-extensions");
    let button = controls::icon_button(
        "manage-extensions",
        "Extensions",
        &icons::EXTENSION,
        theme::ICON_BUTTON,
        theme,
    )
    .on_press(|state: &mut AppState| {
        if state.open_dropdown == Some("toolbar-extensions") {
            state.open_dropdown = None;
        } else {
            state.open_toolbar_extensions();
        }
    });
    let mut popover = Popover::new("toolbar-extensions")
        .label("Extensions")
        .quick()
        .trigger(if open {
            button.fill(theme.press)
        } else {
            button
        })
        .placement(Side::Bottom, Align::End)
        .open(open)
        .on_close_anywhere(|state: &mut AppState| state.open_dropdown = None);
    if open {
        popover = popover.child(panel(state, theme));
    }
    popover.build(state, theme, layer)
}

fn panel(state: &AppState, theme: &Theme) -> El {
    let mut entries = Vec::new();
    let waiting = state.extension_actions_loading();
    if state.extension_actions_allowed()
        && let Some(tab) = state.browser.active_tab().filter(|tab| !tab.is_internal())
    {
        for button in state.browser.extension_buttons(tab) {
            entries.push((
                button.id.as_str(),
                button.name.as_str(),
                button.enabled.then_some(button.serial),
            ));
        }
    }
    let manage = state.extension_controls_allowed();
    if manage && !waiting {
        for item in state
            .extensions_page
            .list
            .iter()
            .flatten()
            .filter(|item| item.enabled && !item.removal_pending)
        {
            entries.push((item.id.as_str(), item.name.as_str(), None));
        }
    }
    let entries = state
        .pinned_extensions()
        .menu_order(entries, |entry| entry.0, |entry| entry.1);
    let mut list = col()
        .key("extensions-menu-list")
        .w_full()
        .gap(space::S1)
        .max_h(
            (state.split_rect[3] - 4.0 * theme::ROW_HEIGHT)
                .clamp(theme::ROW_HEIGHT * 2.0, theme::ROW_HEIGHT * 10.0),
        )
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if entries.is_empty() {
        let message = if !state.extension_actions_allowed() {
            "No extension is turned on for this container."
        } else if state.browser.engine_error().is_some() {
            "Couldn’t load extensions."
        } else if waiting {
            "Loading extensions…"
        } else if !state.browser.engine_ready() && !cfg!(feature = "ladybird-bridge") {
            "Extensions require a build with Ladybird."
        } else if state.browser.private {
            "No extensions are available on this private tab."
        } else if state.extensions_page.load_error.is_some() {
            "Couldn’t load extensions."
        } else if state.extensions_page.list.is_none() && state.extensions_manageable() {
            "Loading extensions…"
        } else {
            "No enabled extensions. Manage extensions to add or enable one."
        };
        list = list.child(
            text(message)
                .font(type_::BODY)
                .color(theme.text_muted)
                .padding(space::S2)
                .wrap(),
        );
    }
    for available in [true, false] {
        let mut group = entries
            .iter()
            .filter(|entry| entry.2.is_some() == available)
            .peekable();
        if group.peek().is_none() {
            continue;
        }
        if !available {
            list = list.child(
                text("Unavailable on this page")
                    .font(type_::SECTION)
                    .color(theme.text_muted)
                    .px(space::S2)
                    .mt(space::S2)
                    .role("heading"),
            );
        }
        for &(id, name, serial) in group {
            list = list.child(extension_row(state, theme, id, name, serial));
        }
    }
    let close = controls::icon_button(
        "extensions-close",
        "Close",
        &icons::CLOSE,
        theme::ICON_BUTTON,
        theme,
    )
    .on_press(|state: &mut AppState| state.open_dropdown = None);
    let mut body = col()
        .w(328.0)
        .padding(theme::MENU_INSET)
        .gap(space::S1)
        .child(
            row()
                .w_full()
                .center_y()
                .pl(space::S2)
                .child(
                    text("Extensions")
                        .font(theme::PAGE_SECTION_TITLE)
                        .color(theme.text)
                        .role("heading")
                        .grow(1.0),
                )
                .child(close),
        )
        .child(list);
    if manage {
        body = body.child(widgets::separator(theme)).child(
            controls::row_button(
                "extensions-manage",
                icon(&icons::SETTINGS, theme::ICON).color(theme.icon),
                "Manage extensions",
                theme.text,
                theme,
            )
            .child(
                icon(&icons::CHEVRON_RIGHT, theme::MENU_ICON)
                    .color(theme.icon)
                    .a11y_hidden(),
            )
            .on_press_tx(|state: &mut AppState, tx| {
                state.open_dropdown = None;
                app::open_extensions(state, tx);
            }),
        );
    }
    body
}

fn extension_row(state: &AppState, theme: &Theme, id: &str, name: &str, serial: Option<u64>) -> El {
    let size = theme::ICON + space::S1;
    let image = state.pinned_extension_icon(id).map_or_else(
        || identity::monogram(name, size, theme),
        |pixels| el().size(size, size).pixels(pixels).a11y_hidden(),
    );
    let title = text(name)
        .font(type_::BODY)
        .color(if serial.is_some() {
            theme.text
        } else {
            theme.text_muted
        })
        .min_w(0.0)
        .wrap()
        .max_lines(2);
    let action =
        controls::row_button_titled(&format!("extensions-run-{id}"), image, name, title, theme)
            .h_fit()
            .min_h(theme::ROW_HEIGHT + space::S1)
            .py(space::S1)
            .help(name)
            .w(0.0)
            .min_w(0.0)
            .grow(1.0);
    let action = if let Some(serial) = serial {
        let id = id.to_owned();
        action.on_press(move |state: &mut AppState| {
            state.open_dropdown = None;
            state.run_toolbar_extension(&id, serial, false);
        })
    } else {
        action
            .disabled(true)
            .help(format!("{name} is unavailable on this page"))
    };
    let line = row().w_full().center_y().child(action);
    if !state.extension_controls_allowed() {
        return line;
    }
    let pinned = state.is_extension_pinned(id);
    let pin_label = if pinned {
        let in_address_bar = !state.horizontal_tabs()
            && state.app_setting(|settings| settings.pinned_extensions.in_address_bar(id));
        let place = if in_address_bar {
            "address bar"
        } else {
            "toolbar"
        };
        format!("Unpin {name} from {place}")
    } else {
        format!("Pin {name} to toolbar")
    };
    let pin = controls::icon_button_frame(
        &format!("extensions-pin-{id}"),
        &pin_label,
        theme::ICON_BUTTON,
        theme,
    )
    .checked(pinned)
    .child(
        icon(
            if pinned {
                &icons::PIN_FILLED
            } else {
                &icons::PIN
            },
            theme::ICON,
        )
        .color(if pinned {
            theme.window_accent_ink()
        } else {
            theme.icon
        })
        .a11y_hidden(),
    );
    let pin_id = id.to_owned();
    let name = name.to_owned();
    let more = controls::icon_button(
        &format!("extensions-details-{id}"),
        &format!("Show details for {name}"),
        &icons::INFO,
        theme::ICON_BUTTON,
        theme,
    );
    let id = id.to_owned();
    line.child(pin.on_press_tx(move |state: &mut AppState, tx| {
        state.set_toolbar_pin(&pin_id, &name, !pinned);
        if !pinned {
            super::reveal_extension_pin(&pin_id, tx);
        }
    }))
    .child(more.on_press_tx(move |state: &mut AppState, tx| {
        state.open_dropdown = None;
        state.show_extension_details(&id, tx);
    }))
}
