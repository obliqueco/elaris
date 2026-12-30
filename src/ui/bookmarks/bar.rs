// SPDX-License-Identifier: GPL-3.0-only

use elaris_core::bookmarks::{Bookmark, BookmarkId, Bookmarks};
use elaris_ui::tok::{space, type_};
use elaris_ui::{Align, El, Side, el, icon, row, text};

use super::menu::{entry, folder_items, sized_mark};
use crate::app::{self, AppState, BookmarkEditorOrigin};
use crate::ui::components::menu::{Menu, MenuItem};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

pub(in crate::ui) fn bar(state: &AppState, theme: &Theme, overlays: &mut Vec<El>) -> El {
    let bookmarks = state.bookmarks();
    let mut bar = row()
        .key("bookmarks-bar")
        .w_full()
        .h(theme::BOOKMARKS_BAR_HEIGHT)
        .px(space::S2)
        .gap(space::S1 / 2.0)
        .center_y()
        .role("toolbar")
        .label("Bookmarks bar")
        .on_secondary_press(|state: &mut AppState, press, _| state.open_context_menu(None, press));
    if state.connected_tabs() {
        bar = bar.fill(theme.opaque_tab());
    }
    let manage = button(theme, "Manage Bookmarks")
        .key("bookmarks-bar-manage")
        .help("Manage Bookmarks")
        .child(
            icon(&icons::GRID, theme::MENU_ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
        .on_press_tx(app::open_bookmarks);
    let mut items = row()
        .key("bookmarks-bar-items")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y()
        .gap(space::S1 / 2.0)
        .scroll_x()
        .scroll_edge_fade(space::S3);
    let mut incomplete = Vec::new();
    for (index, item) in bookmarks.bar().iter().enumerate() {
        let mut button = chip(state, item, theme);
        if item.missing_details() {
            incomplete.push((index, button.track_layout()));
        }
        items = items.child(if state.bookmarks.bar_context == Some(item.id) {
            context_menu(state, item, button, theme, overlays)
        } else if item.is_folder() {
            folder_menu(state, &bookmarks, item.id, button, theme, overlays)
        } else {
            button
        });
    }
    if !incomplete.is_empty() {
        let viewport = items.track_layout();
        let visible = state.bookmarks.visible_bar.clone();
        let revision = state.bookmarks_revision();
        let window = state.window_id;
        // Each button has a different width. Search the committed positions once
        // per scroll, then inspect only the links that overlap the viewport.
        items = items.on_scroll_offset(move |position| {
            let left = viewport.get()[0] + position.offset[0];
            let right = left + position.drawn[0];
            let first = incomplete.partition_point(|(_, rect)| {
                let [x, _, width, _] = rect.get();
                x + width <= left
            });
            let shown = &incomplete[first..];
            let count = shown.partition_point(|(_, rect)| rect.get()[0] < right);
            if count == 0 || right <= left {
                visible.set((revision, 0, 0));
            } else {
                let range = (revision, shown[0].0, shown[count - 1].0 + 1);
                if visible.replace(range) != range {
                    crate::engine::wake_window(window);
                }
            }
        });
    }
    let mut all = button(theme, "All Bookmarks")
        .key("bookmarks-bar-all")
        .child(
            icon(&icons::FOLDER, theme::MENU_ICON)
                .color(theme.icon)
                .a11y_hidden(),
        )
        .child(label(theme, "All Bookmarks"))
        .on_press(|state: &mut AppState| toggle_folder(state, BookmarkId::OTHER));
    if state.bookmarks.open_folders.first() == Some(&BookmarkId::OTHER)
        && !state.bookmarks.sidebar_menu
    {
        all = all.fill(theme.hover);
    }
    bar.child(manage)
        .child(items)
        .child(
            el().size(1.0, theme::HORIZONTAL_DIVIDER_HEIGHT)
                .mx(space::S1)
                .fill(theme.overlay_border)
                .a11y_hidden(),
        )
        .child(folder_menu(
            state,
            &bookmarks,
            BookmarkId::OTHER,
            all,
            theme,
            overlays,
        ))
}

fn toggle_folder(state: &mut AppState, id: BookmarkId) {
    state.omnibox.close();
    let was_sidebar = std::mem::take(&mut state.bookmarks.sidebar_menu);
    let open = &mut state.bookmarks.open_folders;
    let was_open = !was_sidebar && open.first() == Some(&id);
    open.clear();
    if !was_open {
        open.push(id);
    }
}

fn context_menu(
    state: &AppState,
    item: &Bookmark,
    trigger: El,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let id = item.id;
    let close = |state: &mut AppState| state.bookmarks.bar_context = None;
    let mut menu = Menu::new("bookmarks-bar-context")
        .context_style()
        .trigger(trigger)
        .open(true)
        .placement(Side::Bottom, Align::Start)
        .on_close(close);
    if item.is_folder() {
        menu = menu.item(
            MenuItem::new("Open All in New Tabs").on_select(move |state| {
                close(state);
                state.open_bookmark_folder(id);
            }),
        );
    } else {
        menu = menu.item(
            MenuItem::new("Open in New Tab").on_select_tx(move |state, tx| {
                close(state);
                state.open_bookmark(id, true, tx);
            }),
        );
        if let Some(url) = item.url() {
            menu = crate::ui::profiles::container_menu(
                state,
                menu,
                app::CopySource::Bookmark(id),
                url,
            );
        }
    }
    menu.separator()
        .item(MenuItem::new("Edit…").on_select_tx(move |state, tx| {
            close(state);
            app::open_bookmarks(state, tx);
            state.bookmarks.page.open_folder(BookmarkId::BAR);
            state.edit_bookmark(id, BookmarkEditorOrigin::Page);
        }))
        .item(
            MenuItem::new("Move to Other Bookmarks").on_select_tx(move |state, tx| {
                close(state);
                state.move_bookmark(id, BookmarkId::OTHER, usize::MAX);
                if let Some(error) = &state.bookmarks.error {
                    state.toasts.show(tx, error.clone());
                }
            }),
        )
        .separator()
        .item(MenuItem::new("Delete").on_select_tx(move |state, tx| {
            close(state);
            state.remove_bookmark_with_toast(id, tx);
        }))
        .build(state, theme, layer)
}

fn button(theme: &Theme, title: &str) -> El {
    row()
        .max_w(theme::BOOKMARKS_BAR_ITEM_MAX)
        .h(theme::BOOKMARKS_BAR_HEIGHT)
        .px(space::S1)
        .gap(space::S1)
        .center_y()
        .radius(theme::HORIZONTAL_TAB_RADIUS)
        .continuous_corners()
        .hover(theme.hover)
        .press(theme.press)
        .focusable(true)
        .focus_ring(theme::FOCUS_WIDTH, 1.0, theme.focus)
        .role("button")
        .label(title)
}

fn label(theme: &Theme, title: &str) -> El {
    text(title.to_owned())
        .font(type_::LABEL)
        .color(theme.text)
        .single_line()
        .truncate()
        .shrink()
}

fn chip(state: &AppState, bookmark: &Bookmark, theme: &Theme) -> El {
    let id = bookmark.id;
    let chip = button(theme, bookmark.label())
        .key(format!("bookmark-{}", id.get()))
        .help(bookmark.url().unwrap_or(bookmark.label()))
        .on_secondary_press(move |state: &mut AppState, _, _| {
            state.dismiss_context_menu();
            state.bookmarks.open_folders.clear();
            state.bookmarks.sidebar_menu = false;
            state.bookmarks.bar_context = Some(id);
        })
        .child(sized_mark(state, bookmark, theme, theme::MENU_ICON))
        .child(label(theme, bookmark.label()));
    if bookmark.is_folder() {
        chip.on_press(move |state: &mut AppState| toggle_folder(state, id))
    } else {
        chip.on_press_tx(move |state: &mut AppState, tx| state.open_bookmark(id, false, tx))
            .on_middle_press(move |state: &mut AppState, tx| state.open_bookmark(id, true, tx))
    }
}

fn folder_menu(
    state: &AppState,
    bookmarks: &Bookmarks,
    root: BookmarkId,
    trigger: El,
    theme: &Theme,
    layer: &mut Vec<El>,
) -> El {
    let open = !state.bookmarks.sidebar_menu && state.bookmarks.open_folders.first() == Some(&root);
    let all = root == BookmarkId::OTHER;
    let mut menu = Menu::new(format!("bookmark-folder-{}", root.get()))
        .trigger(trigger)
        .open(open)
        .placement(Side::Bottom, if all { Align::End } else { Align::Start })
        .fixed_width(theme::BOOKMARKS_BAR_MENU_WIDTH)
        .on_close(|state: &mut AppState| state.bookmarks.open_folders.clear());
    let stack = &state.bookmarks.open_folders;
    let shown = stack.last().copied().filter(|_| open);
    if shown == Some(BookmarkId::OTHER) {
        let [bar, other] = bookmarks.roots();
        for item in bar.children() {
            menu = menu.item(entry(state, item, theme));
        }
        if !bar.children().is_empty() && !other.children().is_empty() {
            menu = menu.separator();
        }
        for item in other.children() {
            menu = menu.item(entry(state, item, theme));
        }
        if bar.children().is_empty() && other.children().is_empty() {
            menu = menu.item(MenuItem::new("No bookmarks yet").disabled(true));
        }
        menu = menu.separator().item(
            MenuItem::new("Manage Bookmarks")
                .icon(&icons::GRID)
                .on_select_tx(|state, tx| {
                    state.bookmarks.open_folders.clear();
                    app::open_bookmarks(state, tx);
                }),
        );
    } else if let Some(folder) = shown.and_then(|id| bookmarks.get(id)) {
        let back = (stack.len() > 1).then(|| {
            if all && stack.len() == 2 {
                return "All Bookmarks".to_owned();
            }
            bookmarks
                .get(stack[stack.len() - 2])
                .map_or_else(String::new, |above| above.label().to_owned())
        });
        menu = folder_items(menu, state, folder, back, theme);
        let id = folder.id;
        menu = menu.separator().item(
            MenuItem::new("Manage This Folder")
                .icon(&icons::GRID)
                .on_select_tx(move |state, tx| {
                    state.bookmarks.open_folders.clear();
                    app::open_bookmarks(state, tx);
                    state.bookmarks.page.open_folder(id);
                }),
        );
    }
    menu.build(state, theme, layer)
}
