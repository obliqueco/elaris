// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::settings::ToolbarItem;
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, HasPopup, Icon, Side, Tx, col, el, icon, row, text};

use crate::app::{self, AppState};
use crate::shortcuts::{self, Shortcut};
use crate::ui::components::controls::{self, CommandHint};
use crate::ui::components::menu::{Menu, MenuItem, Submenu, layout_tools};
use crate::ui::sidebar::header::{MAX_ZOOM, MIN_ZOOM};
use crate::ui::theme::{self, MenuStyle, Theme};
use crate::ui::{icons, spaces};

const KEY: &str = "toolbar-menu";
const MANAGE: &str = "toolbar-manage-spaces";
const SPACE: &str = "browser-menu-space";

fn close(state: &mut AppState) {
    state.open_menu_submenu = None;
    state.open_dropdown = None;
}

pub(in crate::ui) fn button(state: &AppState, theme: &Theme, up: bool, layer: &mut Vec<El>) -> El {
    let managing = state.open_dropdown == Some(MANAGE);
    let open = managing || state.open_dropdown == Some(KEY);
    let mut trigger = controls::icon_button(
        KEY,
        ToolbarItem::Menu.label(),
        &icons::MORE,
        theme::ICON_BUTTON,
        theme,
    )
    .has_popup(HasPopup::Menu)
    .on_press_tx(move |state: &mut AppState, tx| {
        close(state);
        if !open {
            state.open_keyed_dropdown(KEY);
            if tx.focused() == Some(KEY) {
                tx.focus_when_shown(
                    if state.has_spaces() {
                        "browser-menu-space-item0"
                    } else {
                        "browser-new-tab"
                    },
                    true,
                );
            }
        }
    });
    if open {
        trigger = trigger.fill(theme.hover);
    }
    let menu = Menu::new(KEY)
        .trigger(trigger)
        .focus_return(KEY)
        .open(open)
        .placement(if up { Side::Top } else { Side::Bottom }, Align::End)
        .on_close(close);
    if !open {
        return menu.build(state, theme, layer);
    }
    if managing {
        return spaces::management_menu(state, theme, menu).build(state, theme, layer);
    }
    let mut style = theme.context_menu_style();
    let compact = crate::ui::window::size(state)[1] < theme::WINDOW_MIN_SIZE.1 + space::S6 * 2.0;
    if compact {
        style.row_height = theme::MENU_ROW_HEIGHT;
        style.separator_gap = theme::MENU_SEPARATOR_GAP;
    }
    let mut flyout = Vec::new();
    let menu = menu.fixed_width(theme::BROWSER_MENU_WIDTH);
    let gap = if compact { space::S1 } else { style.inset };
    let height = if compact {
        theme::ICON_BUTTON
    } else {
        style.row_height
    };
    let actions = quick_actions(style, gap).h(height).mb(gap);
    let header_height = if state.has_spaces() {
        theme::MENU_HEADER_TILE + 2.0 * space::S1 + gap
    } else {
        0.0
    };
    let band = col()
        .items_stretch()
        .children(
            state
                .has_spaces()
                .then(|| space_header(state, style, &mut flyout).mb(gap)),
        )
        .child(actions);
    let menu = menu.header(band, None, header_height + height + gap);
    let history = Submenu::new("History")
        .icon(&icons::HISTORY)
        .item(
            MenuItem::new("Show all history")
                .shortcut_of(Shortcut::OpenHistory)
                .on_select_tx(|state, tx| {
                    close(state);
                    app::open_history(state, tx);
                }),
        )
        .item(
            action("Reopen closed tab", Shortcut::ReopenClosedTab)
                .disabled(!state.can_reopen_closed_tab()),
        )
        .separator()
        .item(action("Clear browsing data…", Shortcut::OpenClearData));
    let tools = Submenu::new("More tools")
        .icon(&icons::SLIDERS)
        .item(action("Customize Toolbar…", Shortcut::CustomizeToolbar).icon(&icons::SLIDERS))
        .item(action("Customize Appearance…", Shortcut::CustomizeAppearance).icon(&icons::PALETTE));
    let trigger = menu
        .nested(history)
        .item(action("Downloads", Shortcut::OpenDownloads).icon(&icons::DOWNLOAD))
        .item(action("Extensions", Shortcut::OpenExtensions).icon(&icons::EXTENSION))
        .separator()
        .control(
            zoom(state, style),
            theme::ICON_BUTTON + if compact { 0.0 } else { space::S1 },
        )
        .separator()
        .item(
            action("Find", Shortcut::Find)
                .icon(&icons::SEARCH)
                .disabled(state.browser.active_tab().is_none()),
        )
        .nested(layout_tools(state, tools, close))
        .separator()
        .item(action("Settings", Shortcut::OpenSettings).icon(&icons::SETTINGS))
        .build_styled(state, style, layer);
    layer.extend(flyout);
    trigger
}

fn run(command: Shortcut) -> impl Fn(&mut AppState, &mut Tx) {
    move |state, tx| {
        close(state);
        shortcuts::dispatch(state, command, tx);
    }
}

fn action(label: &str, command: Shortcut) -> MenuItem {
    MenuItem::new(label)
        .shortcut_of(command)
        .on_select_tx(run(command))
}

fn space_header(state: &AppState, style: MenuStyle<'_>, layer: &mut Vec<El>) -> El {
    let current = state
        .browser
        .spaces()
        .get(state.browser.active_space())
        .unwrap();
    let theme = style.theme;
    let glyph = |token: Option<&str>| spaces::symbol(token).unwrap_or(&icons::SPACES);
    let count = state.browser.space_tab_count(current.id);
    let caption = if count == 1 {
        "1 tab".to_owned()
    } else {
        format!("{count} tabs")
    };
    let tile = el()
        .size(theme::MENU_HEADER_TILE, theme::MENU_HEADER_TILE)
        .radius(style.row_radius() - space::S1)
        .continuous_corners()
        .center()
        .fill(theme.accent.alpha(0.14))
        .child(icon(glyph(current.icon.as_deref()), theme::MENU_HEADER_ICON).color(theme.accent));
    let name = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(current.name.clone())
                .font(type_::TITLE)
                .color(style.text)
                .single_line()
                .truncate(),
        )
        .child(
            text(caption)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .single_line(),
        );
    let trigger = row()
        .center_y()
        .gap(style.row_padding)
        .padding(space::S1)
        .pr(style.row_padding)
        .child(tile.a11y_hidden())
        .child(name.a11y_hidden());
    Submenu::new(format!("Switch space: {}", current.name))
        .items(spaces::space_items(state, |token| {
            icon(glyph(token), theme::MENU_ICON).color(theme.icon)
        }))
        .separator()
        .item(
            MenuItem::new("New space")
                .icon(&icons::PLUS_SQUARE)
                .disabled(!state.can_add_space())
                .on_select_tx(run(Shortcut::NewSpace)),
        )
        .item(
            MenuItem::new("Edit this space")
                .icon(&icons::EDIT)
                .on_select_tx(run(Shortcut::EditSpace)),
        )
        .item(
            MenuItem::new("Manage spaces")
                .icon(&icons::SPACES)
                .on_select_tx(|state, tx| {
                    close(state);
                    state.open_keyed_dropdown(MANAGE);
                    tx.focus_when_shown("toolbar-menu-menu", true);
                }),
        )
        .header(SPACE, trigger, state, style, layer)
}

fn control(base: El, style: MenuStyle<'_>) -> El {
    let theme = style.theme;
    base.role("button")
        .center()
        .radius(style.row_radius())
        .continuous_corners()
        .fill(theme.overlay_control)
        .hover(style.hover)
        .press(style.press)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
}

fn quick_actions(style: MenuStyle<'_>, gap: f32) -> El {
    let button = |key: &str, title: &'static str, label: &str, glyph: &'static Icon, command| {
        crate::ui::components::menu::quick_button(title, glyph, style)
            .key(key)
            .label(label)
            .command_hint(command)
            .on_press_tx(run(command))
    };
    row()
        .items_stretch()
        .gap(gap)
        .child(button(
            "browser-new-tab",
            "New tab",
            "New tab",
            &icons::PLUS_SQUARE,
            Shortcut::NewTab,
        ))
        .child(button(
            "browser-window",
            "Window",
            "New window",
            &icons::WINDOW,
            Shortcut::NewWindow,
        ))
        .child(button(
            "browser-private",
            "Private",
            "New private window",
            &icons::SHIELD,
            Shortcut::NewPrivateWindow,
        ))
}

fn zoom(state: &AppState, style: MenuStyle<'_>) -> El {
    let theme = style.theme;
    let tab = state.browser.page_zoom_target();
    let value = tab.map_or(state.settings.page_zoom, |tab| state.browser.page_zoom(tab));
    let button = |key: &str, label: &str, glyph: &'static Icon| {
        controls::icon_button(key, label, glyph, theme::ICON_BUTTON, theme)
            .radius(style.row_radius())
            .continuous_corners()
    };
    let step = |button: El, command, enabled: bool| {
        let button = button.command_hint(command);
        if enabled {
            button.on_press_tx(move |state, tx| shortcuts::dispatch(state, command, tx))
        } else {
            button
                .role("button")
                .disabled(true)
                .opacity(theme.disabled_opacity)
        }
    };
    let stepper = row()
        .center_y()
        .radius(style.row_radius())
        .continuous_corners()
        .fill(theme.overlay_control)
        .child(step(
            button("browser-zoom-out", "Zoom out", &icons::MINIMIZE),
            Shortcut::ZoomOut,
            tab.is_some() && value > MIN_ZOOM,
        ))
        .child(step(
            control(row(), style)
                .h(theme::ICON_BUTTON)
                .key("browser-zoom-reset")
                .label(format!("Zoom {value}%, reset zoom"))
                .fill(elaris_ui::Color::TRANSPARENT)
                .w(theme::ZOOM_VALUE_MIN_WIDTH)
                .child(
                    text(format!("{value}%"))
                        .font(type_::TITLE)
                        .color(style.text)
                        .single_line()
                        .a11y_hidden(),
                ),
            Shortcut::ResetZoom,
            tab.is_some(),
        ))
        .child(step(
            button("browser-zoom-in", "Zoom in", &icons::PLUS),
            Shortcut::ZoomIn,
            tab.is_some() && value < MAX_ZOOM,
        ));
    row()
        .pl(style.row_padding)
        .center_y()
        .gap(style.row_padding)
        .child(
            icon(&icons::ZOOM, theme::MENU_ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
        .child(
            text("Zoom")
                .font(style.label_font())
                .color(style.text)
                .single_line(),
        )
        .child(el().grow(1.0))
        .child(
            row().gap(style.inset).child(stepper).child(
                control(row(), style)
                    .key("browser-fullscreen")
                    .label("Toggle full screen")
                    .help("Toggle full screen")
                    .size(theme::ICON_BUTTON, theme::ICON_BUTTON)
                    .child(
                        icon(&icons::FULLSCREEN, theme::MENU_ICON)
                            .color(theme.icon)
                            .a11y_hidden(),
                    )
                    .on_press_tx(|state, tx| {
                        close(state);
                        tx.toggle_full_screen();
                    }),
            ),
        )
}
