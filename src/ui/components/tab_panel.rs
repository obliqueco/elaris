// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use elaris_ui::tok::{radius, space, type_};
use elaris_ui::{El, GrowthSpec, OverscrollBehavior, ScrollSpec, col, el, icon, row, text};

use crate::app::AppState;
use crate::tab::{Tab, TabId};
use crate::ui::theme::{self, Theme};

pub(in crate::ui) const ROW: f32 = 46.0;
const WIDTH: f32 = 384.0;
const INLINE_ROWS: usize = 16;

pub(in crate::ui) fn tab_panel(key: &str, theme: &Theme) -> El {
    crate::ui::components::surface::popover(col(), radius::LG, theme.overlay_panel, theme)
        .key(key)
        .w_full()
        .max_w(WIDTH)
        .padding(space::S2)
}

pub(in crate::ui) fn menu_identity(key: &str, tab: &Tab, theme: &Theme) -> El {
    let (title, address) = tab_labels(tab);
    let mut labels = col().min_w(0.0).grow(1.0).child(
        text(title)
            .font(theme::MENU_HEADER_TITLE)
            .color(theme.text)
            .single_line()
            .truncate(),
    );
    if !address.is_empty() && address != title {
        labels = labels.child(
            text(address)
                .font(type_::LABEL.lh(theme::MENU_ADDRESS_LINE))
                .color(theme.text_muted)
                .single_line()
                .truncate(),
        );
    }
    row()
        .key(format!("{key}-identity"))
        .h(theme::MENU_IDENTITY_HEIGHT)
        .padding(theme::MENU_HEADER_PADDING)
        .gap(theme::MENU_ROW_PADDING)
        .center_y()
        .a11y_hidden()
        .child(
            el().size(theme::MENU_HEADER_TILE, theme::MENU_HEADER_TILE)
                .center()
                .radius(theme::MENU_ITEM_RADIUS)
                .continuous_corners()
                .fill(theme.overlay_control)
                .child(tab_symbol(tab, theme::MENU_HEADER_ICON, theme)),
        )
        .child(labels)
}

pub(in crate::ui) fn tab_filter(query: &str) -> impl Fn(&Tab) -> bool {
    let query = query.trim().to_lowercase();
    move |tab| {
        query.is_empty()
            || tab.display_title().to_lowercase().contains(&query)
            || (tab.display_title() != tab.title && tab.title.to_lowercase().contains(&query))
            || tab.url.to_lowercase().contains(&query)
    }
}

pub(in crate::ui) struct TabRows<'a> {
    pub key: &'static str,
    pub tabs: &'a [TabId],
    pub selected: Option<TabId>,
    pub full_address: bool,
    pub option_key: fn(TabId) -> String,
}

impl TabRows<'_> {
    pub(in crate::ui) fn search_results(
        self,
        state: &AppState,
        theme: &Theme,
        empty_key: &str,
        attach: impl Fn(El, &Tab) -> El + 'static,
    ) -> El {
        let empty = self.tabs.is_empty();
        let mut items = self.build(state, theme, attach);
        if empty {
            items = items.child(
                row()
                    .key(empty_key)
                    .w_full()
                    .h(ROW)
                    .px(space::S3)
                    .center_y()
                    .child(
                        text("No matching tabs")
                            .font(type_::LABEL)
                            .color(theme.text_muted),
                    ),
            );
        }
        col()
            .w_full()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .overscroll_behavior_y(OverscrollBehavior::Contain)
            .role("listbox")
            .child(items)
    }

    pub(in crate::ui) fn build(
        self,
        state: &AppState,
        theme: &Theme,
        attach: impl Fn(El, &Tab) -> El + 'static,
    ) -> El {
        let Self {
            key,
            tabs,
            selected,
            full_address,
            option_key,
        } = self;
        let count = tabs.len();
        let items = col().key(key).w_full();
        let row = move |state: &AppState, id: TabId, theme: &Theme| {
            let Some(tab) = state.browser.tab(id) else {
                return el();
            };
            attach(
                tab_entry(tab, selected == Some(id), full_address, theme),
                tab,
            )
        };
        if count <= INLINE_ROWS {
            return items.children(tabs.iter().enumerate().map(|(index, &id)| {
                row(state, id, theme)
                    .key(option_key(id))
                    .position_in_set(index + 1, count)
            }));
        }
        let theme = theme.clone();
        let entries: Rc<[TabId]> = tabs.into();
        let keys = Rc::clone(&entries);
        let current = selected.and_then(|id| entries.iter().position(|&tab| tab == id));
        items
            .growth(GrowthSpec::default())
            .virtual_rows(
                count,
                ROW,
                move |_: &AppState, i| option_key(keys[i]).into(),
                move |state: &AppState, i| row(state, entries[i], &theme),
            )
            .virtual_rows_version(tabs)
            .virtual_overscan(theme::LIST_OVERSCAN, theme::LIST_REMOUNT_EDGE)
            .virtual_keep_row(current)
    }
}

/// A tab's title, falling back to its address, and the address shown beneath it.
pub(in crate::ui) fn tab_labels(tab: &Tab) -> (&str, &str) {
    let address = if tab.is_internal() {
        &tab.url
    } else {
        elaris_core::address::host_for_address(&tab.url)
    };
    let title = if !tab.display_title().trim().is_empty() {
        tab.display_title()
    } else if address.is_empty() {
        "Untitled tab"
    } else {
        address
    };
    (title, address)
}

/// A tab's favicon, or the glyph of its internal page.
pub(in crate::ui) fn tab_symbol(tab: &Tab, size: f32, theme: &Theme) -> El {
    let glyph = crate::ui::internal::page_icon(tab.internal.as_ref());
    tab.favicon.as_ref().map_or_else(
        || icon(glyph, size).color(theme.icon),
        |pixels| el().size(size, size).pixels(pixels),
    )
}

fn tab_entry(tab: &Tab, selected: bool, full_address: bool, theme: &Theme) -> El {
    let (title, address) = tab_labels(tab);
    let address = if full_address {
        tab.display_address().unwrap_or(address)
    } else {
        address
    };
    let symbol = tab_symbol(tab, 18.0, theme);
    let mut labels = col().min_w(0.0).grow(1.0).child(
        text(title)
            .font(theme::row_type(selected))
            .color(theme.text)
            .single_line()
            .truncate(),
    );
    if !address.is_empty() && address != title {
        labels = labels.child(
            text(address)
                .font(type_::LABEL)
                .color(theme.text_muted)
                .single_line()
                .truncate(),
        );
    }
    crate::ui::components::controls::result_row(theme, selected, radius::MD)
        .h(ROW)
        .min_h(ROW)
        .px(space::S3)
        .gap(space::S3)
        .role("option")
        .label(title)
        .checked(selected)
        .preserve_focus_on_press(true)
        .child(symbol)
        .child(labels)
}
