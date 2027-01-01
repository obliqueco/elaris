// SPDX-License-Identifier: GPL-3.0-only

use crate::ui::components::menu::{
    Menu, MenuItem, SEARCH_RESULTS, Submenu, context_menu as menu_at, layout_presets,
};
use elaris_ui::tok::type_;
use elaris_ui::{El, Key, PointerPress, Tx, el, row, text_input};

use crate::app::{self, AppState, CopySource};
use crate::browser::folders::{FolderSort, Node};
use crate::shortcuts::Shortcut;
use crate::tab::{FolderId, Tab, TabId, TabSection};
use crate::ui::icons;
use crate::ui::theme::{self, Theme};

/// Opens the tab menu from a tab keyed `own_key`. The Menu key and Shift+F10 open it from the
/// focused tab, so the menu takes focus; a click leaves focus be.
pub(in crate::ui) fn open_tab_menu(
    state: &mut AppState,
    tab: TabId,
    press: PointerPress,
    own_key: &str,
    tx: &mut Tx,
) {
    state.open_context_menu(Some(tab), press);
    if tx.focused() == Some(own_key) {
        tx.focus("sidebar-context-menu-menu", true);
    }
}

pub(crate) fn context_menu(state: &AppState, theme: &Theme, layer: &mut Vec<El>) {
    let Some((tab, point)) = state.context_menu() else {
        return;
    };
    let window_height = crate::ui::window::size(state)[1];
    let opening = state.context_menu_opening();
    let mut menu = menu_at("sidebar-context-menu", el(), Some(point), window_height)
        .native(move |state| state.context_menu_opening() == opening)
        .on_close(|state: &mut AppState| state.dismiss_context_menu());
    if state.new_tab_menu_open() {
        crate::ui::profiles::container_menu(
            state,
            menu,
            CopySource::NewTab,
            elaris_session::internal::InternalPage::NewTab.address(),
        )
        .build(state, theme, layer);
        return;
    }
    if let Some(folder) = state.context_folder() {
        let menu = menu.focus_return(super::folder_key(folder));
        folder_menu(state, theme, menu, folder).build(state, theme, layer);
        return;
    }
    if let Some(tab) = tab {
        let section = state
            .browser
            .tab(tab)
            .map_or(TabSection::Regular, Tab::section);
        menu = menu.focus_return(super::tab_key(state, tab, section));
        let active = is_active(state, tab);
        let section_action = match section {
            TabSection::Favourite => ("Remove from Favourites", TabSection::Regular),
            TabSection::Pinned | TabSection::Regular => {
                ("Add to Favourites", TabSection::Favourite)
            }
        };
        let pin_action = match section {
            TabSection::Pinned => ("Unpin Tab", TabSection::Regular),
            TabSection::Favourite | TabSection::Regular => ("Pin Tab", TabSection::Pinned),
        };
        let mut actions = Vec::new();
        if !state.browser.private {
            actions.push((
                if section == TabSection::Pinned {
                    "Unpin"
                } else {
                    "Pin"
                },
                MenuItem::new(pin_action.0)
                    .icon(&icons::PIN)
                    .shortcut_if(active, Shortcut::TogglePin)
                    .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        state.move_tab_to_section_animated(tab, pin_action.1, tx);
                    }),
            ));
        }
        if let Some(muted) = state
            .browser
            .tab(tab)
            .filter(|candidate| !candidate.is_internal())
            .map(|candidate| candidate.muted)
        {
            actions.push((
                if muted { "Unmute" } else { "Mute" },
                MenuItem::new(if muted { "Unmute Tab" } else { "Mute Tab" })
                    .icon(&icons::MUTED)
                    .shortcut_if(active, Shortcut::ToggleMute)
                    .on_select(move |state: &mut AppState| {
                        state.dismiss_context_menu();
                        state.browser.toggle_muted(tab);
                    }),
            ));
        }
        actions.push((
            "Duplicate",
            MenuItem::new("Duplicate")
                .icon(&icons::DUPLICATE)
                .shortcut_if(active, Shortcut::DuplicateTab)
                .disabled(
                    state
                        .browser
                        .internal_tab(elaris_session::internal::InternalPage::Settings)
                        == Some(tab),
                )
                .on_select(move |state: &mut AppState| {
                    state.dismiss_context_menu();
                    state.duplicate(tab);
                }),
        ));
        if crate::ui::components::menu::native_menus(state) {
            for (_, item) in actions {
                menu = menu.item(item);
            }
        } else if let Some(page) = state.browser.tab(tab) {
            let style = theme.context_menu_style();
            let buttons = row()
                .items_stretch()
                .gap(style.inset)
                .h(style.row_height)
                .mb(style.inset)
                .children(
                    actions
                        .into_iter()
                        .map(|(title, item)| item.quick_button(title, style)),
                );
            let band = elaris_ui::col()
                .items_stretch()
                .child(crate::ui::components::tab_panel::menu_identity(
                    "sidebar-context-menu",
                    page,
                    theme,
                ))
                .child(buttons);
            menu = menu.min_width(theme::BROWSER_MENU_WIDTH).header(
                band,
                None,
                theme::MENU_IDENTITY_HEIGHT + style.row_height + style.inset,
            );
        }
        if state
            .splittable_selection()
            .is_some_and(|tabs| tabs.contains(&tab))
        {
            menu = menu.item(
                MenuItem::new("Split Tabs")
                    .icon(&icons::SPLIT_VIEW)
                    .on_select_tx(|state: &mut AppState, tx| {
                        state.dismiss_context_menu();
                        state.split_selected_tabs();
                        tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                        tx.animated();
                        tx.motion(theme::TAB_REORDER_MOTION);
                    }),
            );
        }
        // Replace is offered for any other address, a different fragment included.
        let left_pinned_page = state.browser.tab(tab).map(|tab| {
            tab.pinned_page()
                .is_some_and(|pinned| pinned.url != tab.url)
        });
        menu = menu
            .item(
                MenuItem::new("Reload")
                    .icon(&icons::RELOAD)
                    .shortcut_if(active, Shortcut::Reload)
                    .on_select(move |state: &mut AppState| {
                        state.dismiss_context_menu();
                        state.reload(tab);
                    }),
            )
            .item(MenuItem::new("Rename Tab").icon(&icons::EDIT).on_select_tx(
                move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.start_tab_rename(tab, tx);
                },
            ));
        menu = menu.separator();
        let bookmarkable = state
            .browser
            .tab(tab)
            .filter(|candidate| !candidate.is_internal() && !candidate.asleep);
        if let Some(page) = bookmarkable {
            let bookmarked = state.is_bookmarked(page).then(|| page.url.clone());
            menu = menu.item(
                MenuItem::new(if bookmarked.is_some() {
                    "Remove Bookmark"
                } else {
                    "Bookmark Tab"
                })
                .icon(if bookmarked.is_some() {
                    &icons::STAR_FILLED
                } else {
                    &icons::STAR
                })
                // On a bookmarked page the shortcut edits the bookmark instead.
                .shortcut_if(active && bookmarked.is_none(), Shortcut::BookmarkPage)
                .on_select_tx(move |state: &mut AppState, tx| {
                    state.dismiss_context_menu();
                    match &bookmarked {
                        Some(url) => state.remove_tab_bookmark(tab, url, tx),
                        None => state.bookmark_tab_with_toast(tab, false, tx),
                    }
                }),
            );
        }
        let targets = state.hibernate_targets(Some(tab));
        if !targets.is_empty() {
            menu = menu.item(
                MenuItem::new(if targets.len() > 1 {
                    "Hibernate Selected Tabs"
                } else {
                    "Hibernate"
                })
                .icon(&icons::BED)
                .shortcut_if(
                    active && targets == state.hibernate_targets(None),
                    Shortcut::SleepTab,
                )
                .disabled(state.browser.private || state.is_mini())
                .on_select(move |state: &mut AppState| state.hibernate(Some(tab))),
            );
        }
        if bookmarkable.is_some() || !targets.is_empty() {
            menu = menu.separator();
        }
        if let Some(page) = state.browser.tab(tab)
            && app::opens_in_containers(&page.url)
        {
            let source = CopySource::Tab(tab);
            if state.tab_container(page).is_some()
                && page
                    .pinned_page()
                    .is_none_or(|pin| app::opens_in_containers(&pin.url))
                && let Some(space) = state.browser.spaces().get(state.browser.active_space())
            {
                let id = space.id;
                let url = page.url.clone();
                menu = menu.item(
                    MenuItem::new(format!("Reload as {}", space.name))
                        .icon(&icons::RELOAD)
                        .on_select_tx(move |state: &mut AppState, tx| {
                            state.copy_address(source, &url, tx, |state, _| {
                                state.reload_as_space(tab, id)
                            });
                        }),
                );
            }
            menu = crate::ui::profiles::container_menu(state, menu, source, &page.url);
        }
        // Private windows keep no favourites or pinned tabs.
        if !state.browser.private {
            let missing_space = section_action.1 == TabSection::Favourite
                && state
                    .browser
                    .tab(tab)
                    .and_then(|tab| state.browser.last_space_of(tab.profile()))
                    .is_none();
            menu = menu.item(
                MenuItem::new(section_action.0)
                    .icon(&icons::HEART)
                    .shortcut_if(active, Shortcut::ToggleFavourite)
                    .disabled(missing_space)
                    .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        state.move_tab_to_section_animated(tab, section_action.1, tx);
                    }),
            );
        }
        if section != TabSection::Favourite {
            menu = space_submenu(state, menu, tab);
        }
        // Only the vertical sidebar draws folders.
        if section != TabSection::Favourite {
            menu = folder_items(state, theme, menu, tab, section);
        }
        if let Some(left) = left_pinned_page.filter(|_| section != TabSection::Regular) {
            menu = menu
                .item(
                    MenuItem::new("Reset Pinned Tab")
                        .icon(&icons::RETURN)
                        .shortcut_if(active, Shortcut::BackToPinnedPage)
                        .on_select(move |state: &mut AppState| {
                            state.dismiss_context_menu();
                            state.reset_pinned(tab);
                        }),
                )
                .item(
                    MenuItem::new("Replace Pinned URL with Current")
                        .icon(&icons::LINK)
                        .disabled(!left)
                        .on_select(move |state: &mut AppState| {
                            state.dismiss_context_menu();
                            if let Some(tab) = state.browser.tab_mut(tab) {
                                tab.pin_current_page();
                                state.browser.mark_session_changed();
                            }
                        }),
                );
        }
        // `split_items` always adds the Split View submenu, so the separator before Close Tab
        // never doubles against an earlier separator in any tab or window mode.
        menu = split_items(state, menu, tab);
        menu = menu
            .separator()
            .item(
                MenuItem::new("Close Tab")
                    .icon(&icons::CLOSE)
                    .shortcut_if(active, Shortcut::Close)
                    .on_select(move |state: &mut AppState| {
                        state.dismiss_context_menu();
                        state.close(tab);
                    }),
            )
            .item(
                MenuItem::new("Close Other Tabs")
                    .icon(&icons::LAYERS)
                    .shortcut_if(active, Shortcut::CloseOtherTabs)
                    .on_select(move |state: &mut AppState| {
                        state.dismiss_context_menu();
                        state.close_others(tab);
                    }),
            );
    } else {
        menu = menu.item(
            MenuItem::new("New Tab")
                .icon(&icons::PLUS)
                .shortcut_of(Shortcut::NewTab)
                .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    app::new_tab(state, tx);
                }),
        );
        menu = crate::ui::profiles::container_menu(
            state,
            menu,
            CopySource::NewTab,
            elaris_session::internal::InternalPage::NewTab.address(),
        );
        menu = new_folder_items(state, menu);
        if state.has_spaces() {
            menu = menu.item(
                MenuItem::new("New Space…")
                    .icon(&icons::SPACES)
                    .shortcut_of(Shortcut::NewSpace)
                    .disabled(!state.can_add_space())
                    .on_select_tx(|state: &mut AppState, tx| {
                        state.dismiss_context_menu();
                        state.open_space_editor(None, tx);
                    }),
            );
        }
        menu = menu
            .item(
                MenuItem::new("Open File…")
                    .icon(&icons::FOLDER)
                    .shortcut_of(Shortcut::OpenFile)
                    .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        crate::shortcuts::open_file(state, tx);
                    }),
            )
            .separator();
        menu = sidebar_side_item(state, menu);
        menu = layout_presets(state, menu, |state| state.dismiss_context_menu())
            .item(
                MenuItem::new("Customize…")
                    .icon(&icons::PALETTE)
                    .shortcut_of(Shortcut::CustomizeAppearance)
                    .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        state.open_customize();
                        tx.animated();
                    }),
            )
            .item(
                MenuItem::new("Customize Toolbar…")
                    .icon(&icons::SLIDERS)
                    .shortcut_of(Shortcut::CustomizeToolbar)
                    .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        state.open_toolbar_customize(tx);
                    }),
            )
            .separator()
            .item(
                MenuItem::new("Task Manager")
                    .icon(&icons::ACTIVITY)
                    .shortcut_of(Shortcut::OpenTaskManager)
                    .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        app::open_task_manager(state, tx);
                    }),
            )
            .item(
                MenuItem::new("Performance Inspector")
                    .icon(&icons::GAUGE)
                    .shortcut_of(Shortcut::OpenPerformanceInspector)
                    .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        app::open_performance_inspector(state, tx);
                    }),
            );
        if app::feedback::available(state) {
            menu = menu.item(
                MenuItem::new("Send Feedback")
                    .icon(&icons::FEEDBACK)
                    .on_select(|state: &mut AppState| {
                        state.dismiss_context_menu();
                        app::feedback::open(state);
                    }),
            );
        }
        menu = menu.item(
            MenuItem::new("Settings")
                .icon(&icons::SETTINGS)
                .shortcut_of(Shortcut::OpenSettings)
                .on_select_tx(|state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    app::open_settings(state, tx);
                }),
        );
    }
    menu.build(state, theme, layer);
}

/// Whether the shortcuts that act on the active tab act on `tab`.
fn is_active(state: &AppState, tab: TabId) -> bool {
    state.browser.active_tab().map(Tab::id) == Some(tab)
}

fn split_items(state: &AppState, menu: Menu, tab: TabId) -> Menu {
    let mut sub = Submenu::new("Split View").icon(&icons::SPLIT_VIEW);
    for (left, label, glyph) in [
        (true, "Split Left", &icons::BACK),
        (false, "Split Right", &icons::FORWARD),
    ] {
        sub = sub.item(MenuItem::new(label).icon(glyph).on_select_tx(
            move |state: &mut AppState, tx| {
                state.dismiss_context_menu();
                state.dismiss_find();
                if state.split_to_side(tab, left) {
                    tx.focus(crate::ui::viewport::PICKER, false);
                } else {
                    tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                }
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
            },
        ));
    }
    if let Some(split) = state.browser.splits().find(|split| split.contains(tab)) {
        // The shortcut ends the active tab's split, whichever of its tabs the menu is for.
        let shown = split.tabs().any(|tab| is_active(state, tab));
        sub = sub
            .separator()
            .item(MenuItem::new("Swap Panes").icon(&icons::SWAP).on_select_tx(
                move |state: &mut AppState, tx| {
                    state.dismiss_context_menu();
                    state.browser.swap_split_of(tab);
                    tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                    tx.animated();
                },
            ))
            .item(
                MenuItem::new("Remove Pane")
                    .icon(&icons::CLOSE)
                    .shortcut_if(is_active(state, tab), Shortcut::RemovePane)
                    .on_select_tx(move |state: &mut AppState, tx| {
                        state.dismiss_context_menu();
                        state.remove_split_pane(tab, tx);
                        tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                        tx.animated();
                    }),
            )
            .item(
                MenuItem::new("Exit Split View")
                    .icon(&icons::SPLIT_VIEW)
                    .shortcut_if(shown, Shortcut::ExitSplit)
                    .on_select_tx(move |state: &mut AppState, tx| {
                        state.dismiss_context_menu();
                        state.exit_split_of(tab, tx);
                        tx.focus(crate::ui::viewport::focus_key(&state.browser), false);
                        tx.animated();
                    }),
            );
    }
    menu.nested(sub)
}

/// Moves the sidebar between the window's edges without a trip to Settings.
fn sidebar_side_item(state: &AppState, menu: Menu) -> Menu {
    if state.horizontal_tabs() {
        return menu;
    }
    let side = state.settings.sidebar_side.opposite();
    menu.item(
        MenuItem::new(format!("Move Sidebar {}", side.label()))
            .icon(&icons::SIDEBAR)
            .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                state.dismiss_context_menu();
                state.set_sidebar_side(side);
                tx.animated();
                tx.motion(theme::SIDEBAR_TOGGLE);
            }),
    )
}

/// What a "Move to" submenu moves.
#[derive(Clone, Copy)]
enum Moving {
    Tab(TabId),
    Folder(FolderId),
}

/// The search field of a long "Move to" list.
const MOVE_SEARCH: &str = "sidebar-move-search";

/// The "Move to" submenu: "Top Level" for a nested folder, then the section's folders in sidebar
/// order, indented by depth and drawn with their own icon and colour. Where it is now shows ticked
/// and can't be picked; a folder is never offered itself or what it holds. A long list gains a
/// search field, and a search lists its matches flat with each one's parent path. `None` when
/// nothing could be picked.
fn move_to(
    state: &AppState,
    theme: &Theme,
    section: TabSection,
    moving: Moving,
) -> Option<Submenu> {
    let (title, current, top_level) = match moving {
        Moving::Tab(tab) => (
            "Move to Folder",
            state.browser.tab(tab).and_then(Tab::folder),
            false,
        ),
        Moving::Folder(folder) => {
            let parent = state.browser.parent_of(Node::Folder(folder));
            ("Move to", parent, parent.is_some())
        }
    };
    let offered: Vec<(FolderId, usize)> = state
        .browser
        .section_folders(section)
        .into_iter()
        .filter(|(target, _)| match moving {
            Moving::Tab(_) => true,
            Moving::Folder(folder) => {
                Some(*target) == current
                    || state.browser.can_move_folder_into(folder, Some(*target))
            }
        })
        .collect();
    if !top_level && offered.iter().all(|(target, _)| Some(*target) == current) {
        return None;
    }
    let place = move |label: String, target: Option<FolderId>| {
        MenuItem::new(label).on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
            state.dismiss_context_menu();
            match (moving, target) {
                (Moving::Tab(tab), Some(target)) => state.move_tab_into_folder(tab, target),
                (Moving::Tab(tab), None) => state.move_tab_out_of_folder(tab),
                (Moving::Folder(folder), target) => state.move_folder_into(folder, target),
            }
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
        })
    };
    let mut submenu = Submenu::new(title).icon(&icons::FOLDER);
    let searchable = offered.len() as f32 > theme::MENU_SEARCH_ROWS;
    let needle = state.folder_move_search.text.trim().to_lowercase();
    if searchable {
        submenu = submenu.search(move_search(state, theme));
    }
    if top_level && needle.is_empty() {
        submenu = submenu
            .item(place("Top Level".to_owned(), None).icon(&icons::FOLDER))
            .separator();
    }
    for (target, depth) in offered {
        let Some(found) = state.browser.folder(target) else {
            continue;
        };
        let glyph = super::folder_glyph(found, theme::MENU_ICON, None)
            .key(format!("move-to-{}", target.raw()))
            .color(theme.text_muted);
        #[cfg(test)]
        let glyph = glyph.test_id(format!(
            "{} {}",
            found.icon.map_or("folder", |icon| icon.label()),
            found.color.map_or("default", |color| color.label())
        ));
        let mut item = place(found.name.clone(), Some(target)).lead(glyph);
        if needle.is_empty() {
            item = item.indent(depth - 1);
        } else if found.name.to_lowercase().contains(&needle) {
            let path = state.browser.folder_ancestors(target);
            if !path.is_empty() {
                item = item.hint(
                    path.into_iter()
                        .rev()
                        .filter_map(|id| state.browser.folder(id))
                        .map(|parent| parent.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" / "),
                );
            }
        } else {
            continue;
        }
        if Some(target) == current {
            item = item.checked(true).disabled(true);
        }
        submenu = submenu.item(item);
    }
    Some(submenu)
}

/// The search field above a long "Move to" list.
fn move_search(state: &AppState, theme: &Theme) -> El {
    let input = text_input(&state.folder_move_search, type_::BODY)
        .key(MOVE_SEARCH)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(theme.text)
        .caret(theme.text, theme.selection)
        .no_focus_ring()
        .placeholder("Search folders", theme.text_muted)
        .label("Search folders")
        .on_edit(|state: &mut AppState| &mut state.folder_move_search)
        .on_input_key(|_: &mut AppState, event, tx| {
            if event.key != Key::Down {
                return false;
            }
            tx.focus(SEARCH_RESULTS, true);
            true
        });
    row()
        .h(theme::FIELD_HEIGHT)
        .min_h(theme::FIELD_HEIGHT)
        .center_y()
        .px(theme::FIELD_PADDING)
        .radius(theme::FIELD_RADIUS)
        .continuous_corners()
        .fill(theme.overlay_control)
        .child(input)
}

/// Puts the tab, with its split, in a new folder, into another folder of its section, or out of
/// its folder.
fn folder_items(
    state: &AppState,
    theme: &Theme,
    menu: Menu,
    tab: TabId,
    section: TabSection,
) -> Menu {
    let current = state.browser.tab(tab).and_then(Tab::folder);
    // The folder shortcuts do nothing in a window without spaces.
    let same = is_active(state, tab) && state.has_spaces();
    let mut menu = menu.item(
        MenuItem::new("New Folder with Tab")
            .icon(&icons::FOLDER_PLUS)
            .shortcut_if(same, Shortcut::FolderWithTab)
            .disabled(current.is_some_and(|folder| !state.browser.can_add_subfolder(folder)))
            .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                state.dismiss_context_menu();
                state.new_folder_with_tab(tab, tx);
                tx.animated();
                tx.motion(theme::TAB_REORDER_MOTION);
            }),
    );
    if let Some(places) = move_to(state, theme, section, Moving::Tab(tab)) {
        menu = menu.nested(places);
    }
    if current.is_some() {
        menu = menu.item(
            MenuItem::new("Remove from Folder")
                .icon(&icons::FOLDER_MINUS)
                .shortcut_if(same, Shortcut::RemoveFromFolder)
                .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.move_tab_out_of_folder(tab);
                    tx.animated();
                    tx.motion(theme::TAB_REORDER_MOTION);
                }),
        );
    }
    menu
}

/// "Move to Space", listing every space with the tab's own checked, for a window with more than
/// one.
fn space_submenu(state: &AppState, menu: Menu, tab: TabId) -> Menu {
    if !state.shows_spaces() {
        return menu;
    }
    let spaces = state.browser.spaces();
    let current = state.browser.tab(tab).map(Tab::space);
    let mut list = Submenu::new("Move to Space").icon(&icons::SPACES);
    for space in spaces.all() {
        let id = space.id;
        let mut item = MenuItem::new(space.name.clone());
        for (step, shortcut) in [
            (-1, Shortcut::MoveTabPreviousSpace),
            (1, Shortcut::MoveTabNextSpace),
        ] {
            let beside = state.neighbour_space(step) == Some(id);
            item = item.shortcut_if(is_active(state, tab) && beside, shortcut);
        }
        list = list.item(item.checked(Some(id) == current).on_select_tx(
            move |state: &mut AppState, tx: &mut Tx| {
                state.dismiss_context_menu();
                state.move_tab_to_space(tab, id, tx);
            },
        ));
    }
    menu.nested(list)
}

/// Adds an empty folder to a section's root from the sidebar's empty space.
fn new_folder_items(state: &AppState, menu: Menu) -> Menu {
    let mut sections = vec![("New Folder", &icons::FOLDER_PLUS, TabSection::Regular)];
    // Private windows keep no pinned tabs.
    if !state.browser.private {
        sections.push(("New Pinned Folder", &icons::PIN, TabSection::Pinned));
    }
    sections
        .into_iter()
        .fold(menu, |menu, (label, icon, section)| {
            menu.item(
                MenuItem::new(label)
                    .icon(icon)
                    .shortcut_if(
                        section == TabSection::Regular && state.has_spaces(),
                        Shortcut::NewFolder,
                    )
                    .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                        state.dismiss_context_menu();
                        state.new_empty_folder(section, None, tx);
                        tx.animated();
                        tx.motion(theme::TAB_REORDER_MOTION);
                    }),
            )
        })
}

/// Runs a folder action from the folder menu, with the sidebar's reorder motion.
fn folder_action(
    label: &'static str,
    action: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
        state.dismiss_context_menu();
        action(state, tx);
        tx.animated();
        tx.motion(theme::TAB_REORDER_MOTION);
    })
}

/// The menu of a folder's header: add to it, change it, move it, act on its tabs, or end it.
/// No shortcut acts on a folder, so its rows show none.
/// Ungroup keeps its tabs; Delete closes them, and says how many.
fn folder_menu(state: &AppState, theme: &Theme, menu: Menu, folder: FolderId) -> Menu {
    let Some(found) = state.browser.folder(folder) else {
        return menu;
    };
    let section = found.section;
    let empty = state.browser.folder_tabs(folder).next().is_none();
    let mut menu = menu;
    if section == TabSection::Regular {
        menu = menu.item(
            MenuItem::new("New Tab in Folder")
                .icon(&icons::PLUS)
                .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.new_tab_in_folder(folder, tx);
                }),
        );
    }
    menu = menu
        .item(
            folder_action("New Subfolder", move |state, tx| {
                state.new_empty_folder(section, Some(folder), tx);
            })
            .icon(&icons::FOLDER_PLUS)
            .disabled(!state.browser.can_add_subfolder(folder)),
        )
        .separator()
        .item(MenuItem::new("Rename").icon(&icons::EDIT).on_select_tx(
            move |state: &mut AppState, tx: &mut Tx| {
                state.dismiss_context_menu();
                state.start_folder_rename(folder, tx);
            },
        ))
        .item(
            MenuItem::new("Customize…")
                .icon(&icons::PALETTE)
                .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                    crate::ui::folder_style::open(state, folder, tx);
                }),
        )
        .item(
            MenuItem::new("Duplicate")
                .icon(&icons::DUPLICATE)
                .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.duplicate_folder(folder, tx);
                    tx.animated();
                    tx.motion(theme::TAB_REORDER_MOTION);
                }),
        );
    if let Some(places) = move_to(state, theme, section, Moving::Folder(folder)) {
        menu = menu.nested(places);
    }
    if !empty {
        menu = menu.nested(
            Submenu::new("Sort Tabs")
                .icon(&icons::SORT)
                .item(
                    folder_action("By Site", move |state, _| {
                        state.sort_folder(folder, FolderSort::Site);
                    })
                    .icon(&icons::GLOBE),
                )
                .item(
                    folder_action("By Title", move |state, _| {
                        state.sort_folder(folder, FolderSort::Title);
                    })
                    .icon(&icons::TITLE),
                ),
        );
    }
    if !empty {
        menu = menu.separator();
    }
    if state.has_folder_links(folder) {
        let copies = [
            ("Copy Links", &icons::LINK, false),
            ("Copy as Markdown", &icons::CODE, true),
        ]
        .map(|(label, glyph, markdown)| {
            MenuItem::new(label).icon(glyph).on_select_tx(
                move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.copy_folder_links(folder, markdown, tx);
                },
            )
        });
        menu = menu.nested(Submenu::new("Copy Links").icon(&icons::LINK).items(copies));
    }
    if !empty {
        menu = menu.item(
            MenuItem::new("Hibernate Tabs")
                .icon(&icons::BED)
                .disabled(state.browser.private || state.folder_unload_targets(folder).is_empty())
                .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
                    state.dismiss_context_menu();
                    state.unload_folder(folder);
                    tx.animated();
                }),
        );
    }
    menu = menu.separator().item(
        folder_action("Ungroup Folder", move |state, _| {
            state.ungroup_folder(folder);
        })
        .icon(&icons::FOLDER_MINUS),
    );
    let delete = MenuItem::new("Delete Folder")
        .icon(&icons::TRASH)
        .on_select_tx(move |state: &mut AppState, tx: &mut Tx| {
            state.dismiss_context_menu();
            state.ask_delete_folder(folder, tx);
            tx.animated();
            tx.motion(theme::TAB_REORDER_MOTION);
        });
    let delete = match state.folder_close_targets(folder).len() {
        0 => delete,
        1 => delete.hint("1 tab"),
        count => delete.hint(format!("{count} tabs")),
    };
    menu.item(delete)
}
