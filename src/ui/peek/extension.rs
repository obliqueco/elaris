// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::settings::ToolbarItem;
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, Side, el, row, text};
use elaris_ui_kit::Loader;

use super::input;
use crate::app::AppState;
use crate::browser::peek::ExtensionPopup;
use crate::tab::Tab;
use crate::ui::components::{surface, widgets};
use crate::ui::{theme, viewport};

fn anchor(state: &AppState) -> (String, Align) {
    let horizontal = state.horizontal_tabs();
    let align = if horizontal {
        Align::End
    } else {
        Align::Center
    };
    if let Some(id) = state.extension_popup_pin() {
        (format!("toolbar-pinned-extension-{id}"), align)
    } else if horizontal && state.toolbar().contains(ToolbarItem::Extensions) {
        ("manage-extensions".into(), Align::End)
    } else {
        ("site-controls".into(), Align::Center)
    }
}

pub(super) fn panel(
    state: &AppState,
    page: &Tab,
    popup: &ExtensionPopup,
    theme: &theme::Theme,
    reduced: bool,
) -> El {
    let (anchor, align) = anchor(state);
    let panel = surface::popover(el(), theme::MENU_RADIUS, theme.overlay_panel, theme)
        .anchored_fit(anchor, Side::Bottom, align, theme::MENU_GAP);
    let panel = surface::quick_reveal(panel, reduced);
    if page.surface.graphics_error() {
        return panel.role("alert").child(
            text("GPU rendering unavailable. Check your Vulkan driver and restart Elaris.")
                .font(type_::BODY)
                .color(theme.text)
                .wrap(),
        );
    }
    if !popup.ready {
        let label = format!("Opening {}…", popup.name);
        return panel
            .key("extension-opening")
            .role("status")
            .label(&label)
            .inert()
            .child(
                row()
                    .center_y()
                    .gap(space::S2)
                    .padding(space::S3)
                    .max_w(theme::PAGE_MIN_WIDTH)
                    .child(
                        Loader::new()
                            .color(theme.accent)
                            .build(&theme.kit(theme.overlay_panel)),
                    )
                    .child(
                        text(label)
                            .font(type_::BODY)
                            .color(theme.text)
                            .shrink()
                            .truncate(),
                    ),
            );
    }
    let id = page.id();
    let [_, _, room_w, room_h] = state.split_rect;
    let [width, height] = popup.size([room_w, room_h], state.browser.ui_zoom());
    let content = input::webpage(id)
        .label(popup.name.clone())
        .on_screen_layout_tx(move |state: &mut AppState, rect, tx| {
            state.browser.layout_extension_popup(id, rect);
            if state.form_picker.is_none() {
                tx.live_only();
            }
        });
    let content = if page.page_covered {
        content.inert().a11y_hidden()
    } else {
        viewport::page_hover(
            viewport::page_surface(content, &page.surface, theme),
            page,
            theme,
        )
        .children(viewport::ime_cursor(state, page, "popup-ime-caret"))
    };
    let card = el()
        .size(width, height)
        .fill(theme.web_page())
        .radius(theme::MENU_ITEM_RADIUS)
        .continuous_corners()
        .clip_rounded(theme::MENU_ITEM_RADIUS)
        .child(content);
    widgets::block_pointer(panel)
        .key("extension-popover")
        .role("dialog")
        .label(popup.name.clone())
        .padding(theme::MENU_INSET)
        .child(card)
}
