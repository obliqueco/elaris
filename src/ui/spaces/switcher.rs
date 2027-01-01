// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::settings::ToolbarItem;
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, Color, El, Side, el, icon, row, text};

use crate::app::AppState;
use crate::shortcuts::Shortcut;
use crate::ui::components::controls::icon_button_frame;
use crate::ui::components::menu::{Menu, MenuItem};
use crate::ui::theme::{self, Theme};
use crate::ui::{icons, spaces};

const KEY: &str = "toolbar-spaces";
const DOT: f32 = space::S2;
const PADDING: f32 = 2.0 * theme::ROW_PADDING + theme::MENU_ICON + theme::MENU_ICON_GAP;

pub(in crate::ui) fn mark(token: Option<&str>, color: Color) -> El {
    match spaces::symbol(token) {
        Some(glyph) => icon(glyph, theme::MENU_ICON).icon_one_color().color(color),
        None => el().size(DOT, DOT).radius(DOT / 2.0).fill(color),
    }
}

pub(in crate::ui) fn titlebar_width(state: &AppState, room: f32) -> f32 {
    if !state.shows_spaces() || state.toolbar().contains(ToolbarItem::Spaces) {
        return 0.0;
    }
    if !state.settings.show_space_name || room < theme::HORIZONTAL_TAB_MIN {
        return theme::ICON_BUTTON;
    }
    let active = state
        .browser
        .spaces()
        .get(state.browser.active_space())
        .unwrap();
    let name = elaris_ui::text::advance(&active.name, type_::TITLE).ceil();
    (PADDING + name).min(room).min(theme::MENU_MIN_WIDTH)
}

pub(in crate::ui) fn switcher(
    state: &AppState,
    theme: &Theme,
    layer: &mut Vec<El>,
    width: f32,
) -> El {
    let spaces = state.browser.spaces();
    let active = state.browser.active_space();
    let current = spaces.get(active).unwrap();
    let open = state.open_dropdown == Some(KEY);
    let mut trigger = icon_button_frame(
        KEY,
        &format!("Switch space: {}", current.name),
        theme::ICON_BUTTON,
        theme,
    )
    .w(width)
    .continuous_corners()
    .role("button")
    .on_press_tx(move |state: &mut AppState, tx| {
        if open {
            state.open_dropdown = None;
        } else {
            state.open_keyed_dropdown(KEY);
            let index = state.browser.spaces().index_of(active).unwrap_or_default();
            tx.focus_when_shown(format!("{KEY}-item{index}"), false);
        }
    });
    if open {
        trigger = trigger.fill(theme.hover);
    }
    let symbol = mark(current.icon.as_deref(), theme.text)
        .key("toolbar-space-mark")
        .a11y_hidden();
    let trigger = if width == theme::ICON_BUTTON {
        trigger.child(symbol)
    } else {
        trigger.child(
            row()
                .center_y()
                .gap(theme::MENU_ICON_GAP)
                .a11y_hidden()
                .child(symbol)
                .child(
                    text(current.name.clone())
                        .font(type_::TITLE)
                        .color(theme.text)
                        .single_line()
                        .w(width - PADDING)
                        .truncate(),
                ),
        )
    };
    let menu = Menu::new(KEY)
        .trigger(trigger)
        .focus_return(KEY)
        .placement(Side::Bottom, Align::End)
        .open(open)
        .on_close(|state: &mut AppState| state.open_dropdown = None);
    let menu = if open {
        let label = spaces
            .all()
            .iter()
            .map(|space| elaris_ui::text::advance(&space.name, type_::BODY))
            .fold(0.0, f32::max)
            .ceil()
            .min(theme::HORIZONTAL_TAB_MAX);
        let inset = theme::MENU_INSET + theme::MENU_ROW_PADDING;
        let width = label + 2.0 * (inset + theme::MENU_ICON + theme::MENU_ICON_GAP);
        management_menu(
            state,
            theme,
            menu.min_width(width.max(theme.widen(theme::MENU_MIN_WIDTH))),
        )
    } else {
        menu
    };
    menu.build(state, theme, layer)
}

pub(in crate::ui) fn space_items(
    state: &AppState,
    symbol: impl Fn(Option<&str>) -> El,
) -> impl Iterator<Item = MenuItem> {
    let active = state.browser.active_space();
    state.browser.spaces().all().iter().map(move |space| {
        let id = space.id;
        MenuItem::new(space.name.clone())
            .label_limit(theme::HORIZONTAL_TAB_MAX)
            .checked_before_icon(id == active)
            .lead(symbol(space.icon.as_deref()))
            .on_select_tx(move |state, tx| {
                state.open_dropdown = None;
                state.open_menu_submenu = None;
                state.switch_space(id, tx);
            })
    })
}

pub(in crate::ui) fn management_menu(state: &AppState, theme: &Theme, menu: Menu) -> Menu {
    let spaces = state.browser.spaces();
    let active = state.browser.active_space();
    let menu = space_items(state, |token| mark(token, theme.icon)).fold(menu, Menu::item);
    let mover = |label, icon, shortcut, step| {
        MenuItem::new(label)
            .icon(icon)
            .shortcut_of(shortcut)
            .disabled(state.neighbour_space(step).is_none())
            .on_select_tx(move |state, tx| {
                state.open_dropdown = None;
                state.move_space(active, step, tx);
            })
    };
    menu.separator()
        .item(
            MenuItem::new("Edit This Space…")
                .icon(&icons::EDIT)
                .shortcut_of(Shortcut::EditSpace)
                .on_select_tx(move |state, tx| {
                    state.open_dropdown = None;
                    state.open_space_editor(Some(active), tx);
                }),
        )
        .item(mover(
            "Move Earlier",
            &icons::CHEVRON_UP,
            Shortcut::MoveSpaceLeft,
            -1,
        ))
        .item(mover(
            "Move Later",
            &icons::CHEVRON_DOWN,
            Shortcut::MoveSpaceRight,
            1,
        ))
        .item(
            MenuItem::new("New Space…")
                .icon(&icons::SPACES)
                .shortcut_of(Shortcut::NewSpace)
                .disabled(!state.can_add_space())
                .on_select_tx(|state, tx| {
                    state.open_dropdown = None;
                    state.open_space_editor(None, tx);
                }),
        )
        .separator()
        .item(
            MenuItem::new("Delete This Space…")
                .icon(&icons::TRASH)
                .disabled(spaces.len() == 1)
                .on_select_tx(move |state, tx| {
                    state.open_dropdown = None;
                    state.open_space_editor(Some(active), tx);
                    state.ask_delete_space(tx);
                }),
        )
}
