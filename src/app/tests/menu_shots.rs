// SPDX-License-Identifier: GPL-3.0-only

//! Every right-click and button menu, for `./elaris shots --only menu-`.

use elaris::engine_api::{
    ExtensionMenu, ExtensionMenuItem, ExtensionMenuItemKind, MediaMenu, NavigationItem, PageMenu,
    Translation, TranslationItem,
};
use elaris_core::bookmarks::BookmarkId;
use elaris_ui::{PointerPress, PopupEntry, Runtime};

use super::page_menu::link;
use crate::app::AppState;
use crate::tab::{TabId, TabSection};

/// Each capture, with the submenu it opens as its menu's key and the row's title.
pub(super) const MENUS: [(&str, Option<(&str, &str)>); 43] = [
    ("menu-page", None),
    ("menu-page-style", Some(("page-context-menu", "Page Style"))),
    ("menu-page-translate", None),
    ("menu-page-selection", None),
    ("menu-page-field", None),
    ("menu-page-extensions", None),
    ("menu-link", None),
    ("menu-link-selection", None),
    ("menu-link-private", None),
    ("menu-image", None),
    ("menu-media", None),
    ("menu-media-link", None),
    ("menu-mini", None),
    ("menu-native-page", None),
    ("menu-native-bookmarks", None),
    ("menu-sidebar", None),
    (
        "menu-sidebar-layout",
        Some(("sidebar-context-menu", "Browser Layout")),
    ),
    ("menu-sidebar-horizontal", None),
    ("menu-tab", None),
    (
        "menu-tab-split",
        Some(("sidebar-context-menu", "Split View")),
    ),
    (
        "menu-tab-folder",
        Some(("sidebar-context-menu", "Move to Folder")),
    ),
    ("menu-tab-background", None),
    ("menu-tab-selected", None),
    ("menu-tab-pinned", None),
    ("menu-tab-favourite", None),
    (
        "menu-tab-split-joined",
        Some(("sidebar-context-menu", "Split View")),
    ),
    ("menu-folder", None),
    ("menu-folder-empty", None),
    (
        "menu-folder-sort",
        Some(("sidebar-context-menu", "Sort Tabs")),
    ),
    (
        "menu-folder-links",
        Some(("sidebar-context-menu", "Copy Links")),
    ),
    ("menu-space", None),
    ("menu-spaces-manage", None),
    ("menu-browser", None),
    ("menu-browser-history", Some(("toolbar-menu", "History"))),
    ("menu-browser-tools", Some(("toolbar-menu", "More Tools"))),
    ("menu-pane", None),
    ("menu-reload", None),
    ("menu-history", None),
    ("menu-bookmark-bar-link", None),
    ("menu-bookmark-bar-folder", None),
    ("menu-bookmark-folder-open", None),
    ("menu-bookmark-button", None),
    ("menu-bookmark-row", None),
];

/// What the menu opens over.
pub(super) fn route(key: &str) -> &'static str {
    match key {
        "menu-native-page" => "elaris://settings",
        "menu-native-bookmarks" | "menu-bookmark-row" => "elaris://bookmarks",
        _ => "https://garden.example/notes",
    }
}

pub(super) fn seed(state: &mut AppState, key: &str) {
    let active = state.browser.active_tab().unwrap().id();
    if !state.browser.tab(active).unwrap().is_internal() {
        state.browser.tab_mut(active).unwrap().title = "Garden notes".into();
    }
    let point = PointerPress { x: 420.0, y: 60.0 };
    let side = PointerPress { x: 60.0, y: 60.0 };
    if let Some(menu) = page(state, active, key) {
        state.page_menu.show_for_capture(active, point, menu);
        return;
    }
    match key {
        "menu-native-page" | "menu-native-bookmarks" => {
            state.page_menu.show_internal_for_capture(active, point);
        }
        "menu-sidebar" | "menu-sidebar-layout" => state.open_context_menu(None, side),
        "menu-sidebar-horizontal" => {
            state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
            state.open_context_menu(None, side);
        }
        "menu-reload" => state.reload_menu = Some((active, side)),
        "menu-history" => {
            state.browser.tab_mut(active).unwrap().navigation_items = [
                "https://garden.example/",
                "https://garden.example/seeds?sort=newest",
                "https://search.example/?q=when+to+plant+tomatoes+outside+in+a+cold+spring",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, url)| NavigationItem {
                step: -1 - index as i32,
                url: url.into(),
            })
            .collect();
            state.navigation_menu = Some((active, side));
        }
        "menu-browser" | "menu-browser-history" | "menu-browser-tools" => {
            state.open_keyed_dropdown("toolbar-menu");
        }
        "menu-space" | "menu-spaces-manage" => {
            let other = state
                .browser
                .create_space("Work", None, None, state.browser.active_profile())
                .unwrap();
            state.browser.set_space_icon(other, Some("flask".into()));
            if key == "menu-space" {
                state.spaces_ui.menu_open = true;
            } else {
                state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
                state.open_keyed_dropdown("toolbar-spaces");
            }
        }
        _ if key.starts_with("menu-bookmark") => bookmark(state, key),
        _ => tabs(state, active, key, side),
    }
}

fn page(state: &mut AppState, tab: TabId, key: &str) -> Option<PageMenu> {
    let plain = PageMenu {
        can_inspect_element: true,
        ..link("")
    };
    let target = PageMenu {
        can_inspect_element: true,
        ..link("https://seeds.example/tomatoes")
    };
    let media = MediaMenu {
        playing: false,
        muted: false,
        can_enter_picture_in_picture: true,
        in_picture_in_picture: false,
    };
    Some(match key {
        "menu-page" | "menu-page-style" => plain,
        "menu-page-translate" => {
            let item = |label: &str, checked| TranslationItem {
                language: "en".into(),
                label: label.into(),
                checked,
                download: false,
                enabled: true,
            };
            state.browser.tab_mut(tab).unwrap().translation = Translation {
                offered: true,
                translated: true,
                items: vec![
                    item("Translate to English", true),
                    item("Translate to French", false),
                ],
            };
            plain
        }
        "menu-page-selection" => PageMenu {
            selection: "plant the seedlings after the last frost".into(),
            has_highlight_range: true,
            highlight_url: Some("https://garden.example/notes#:~:text=plant".into()),
            ..plain
        },
        "menu-page-field" => PageMenu {
            selection: "seedlings".into(),
            editable: true,
            ..plain
        },
        "menu-page-extensions" => {
            let entry = |id, title: &str| ExtensionMenuItem {
                id,
                parent: None,
                kind: ExtensionMenuItemKind::Normal,
                title: title.into(),
                enabled: true,
                checked: false,
            };
            let extension = |name: &str, items| ExtensionMenu {
                id: name.into(),
                name: name.into(),
                items,
            };
            PageMenu {
                extensions: vec![
                    extension("Page Clipper", vec![entry(1, "Clip This Page")]),
                    extension(
                        "Key Safe",
                        vec![entry(2, "Fill Sign-in"), entry(3, "Copy Code")],
                    ),
                ],
                ..plain
            }
        }
        "menu-link" => target,
        "menu-link-selection" => PageMenu {
            selection: "tomato seeds".into(),
            ..target
        },
        "menu-link-private" => {
            state.browser.private = true;
            target
        }
        "menu-image" => PageMenu {
            image: true,
            copyable_image: true,
            ..target
        },
        "menu-media" => PageMenu {
            media: Some(media),
            ..plain
        },
        "menu-media-link" => PageMenu {
            media: Some(media),
            selection: "tomato seeds".into(),
            ..target
        },
        "menu-mini" => {
            state.mini = true;
            plain
        }
        _ => return None,
    })
}

fn bookmark(state: &mut AppState, key: &str) {
    let (folder, first) = state
        .change_bookmarks(|bookmarks| {
            let folder = bookmarks.add_folder(BookmarkId::BAR, "Garden", 0)?;
            bookmarks.add_folder(folder, "Tools", 0)?;
            for (index, title) in ["Seed calendar", "Soil guide"].into_iter().enumerate() {
                bookmarks.add_link(folder, title, "https://garden.example/", index as u64)?;
            }
            let first =
                bookmarks.add_link(BookmarkId::BAR, "Weather", "https://weather.example/", 3)?;
            bookmarks.add_link(BookmarkId::BAR, "Recipes", "https://recipes.example/", 4)?;
            Ok((folder, first))
        })
        .unwrap();
    if key.starts_with("menu-bookmark-bar") || key == "menu-bookmark-folder-open" {
        state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
        state.set_bookmarks_bar(elaris_core::settings::BookmarksBar::Always);
    }
    match key {
        "menu-bookmark-bar-link" => state.bookmarks.bar_context = Some(first),
        "menu-bookmark-bar-folder" => state.bookmarks.bar_context = Some(folder),
        "menu-bookmark-folder-open" => state.bookmarks.open_folders.push(folder),
        "menu-bookmark-button" => {
            state.settings.toolbar.start = vec![elaris_core::settings::ToolbarItem::Bookmarks];
            state.bookmarks.sidebar_menu = true;
        }
        _ => state.bookmarks.row_menu = Some(first),
    }
}

fn tabs(state: &mut AppState, active: TabId, key: &str, point: PointerPress) {
    let mut open = |title: &str| {
        let url = format!("https://{}.example/", title.to_lowercase());
        let id = state.browser.open_tab(&url).unwrap();
        state.browser.tab_mut(id).unwrap().title = title.into();
        id
    };
    let [other, filed, recipes, maps] = ["Seeds", "Weather", "Recipes", "Maps"].map(&mut open);
    let folder = state.browser.create_folder(&[filed], "Reading").unwrap();
    state.browser.create_folder(&[recipes], "Cooking").unwrap();
    state.browser.activate_tab(active);
    let target = match key {
        "menu-pane" => {
            state.browser.split = crate::browser::split::Split::of(&[active, other], 0.5);
            state.pane_menu = Some(active);
            return;
        }
        "menu-folder-empty" => {
            let empty = state
                .browser
                .create_empty_folder(TabSection::Regular, None, "Ideas")
                .unwrap();
            return state.open_folder_menu(empty, point);
        }
        "menu-tab-split-joined" => {
            state.browser.split = crate::browser::split::Split::of(&[active, other], 0.5);
            active
        }
        "menu-folder" | "menu-folder-sort" | "menu-folder-links" => {
            return state.open_folder_menu(folder, point);
        }
        "menu-tab-background" => other,
        "menu-tab-selected" => {
            state.tab_selection = vec![active, other, maps];
            active
        }
        "menu-tab-pinned" | "menu-tab-favourite" => {
            let section = if key == "menu-tab-pinned" {
                TabSection::Pinned
            } else {
                TabSection::Favourite
            };
            state.browser.move_tab_to(active, section, 0).unwrap();
            active
        }
        _ => active,
    };
    state.open_context_menu(Some(target), point);
}

/// Opens the submenu the capture shows.
pub(super) fn open_submenu(runtime: &mut Runtime<AppState>, key: &str) {
    let submenu = MENUS.iter().find(|(menu, _)| *menu == key);
    if let Some((_, Some((menu, title)))) = submenu {
        runtime.frame(0.0);
        runtime.frame(0.2);
        crate::ui::components::menu::open_submenu(runtime, menu, title);
    }
}

fn window(key: &str) -> Runtime<AppState> {
    let shared = crate::profiles::ProfileShared::detached();
    let mut state = AppState::new_in(&shared, Some(route(key)));
    seed(&mut state, key);
    Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 860.0),
        elaris_ui::Env::new(false, 1.0),
    )
}

/// The menu as macOS gets it, which also covers the symbol each icon maps to.
fn native(key: &str) -> Vec<PopupEntry> {
    crate::ui::components::menu::queued_native(&mut window(key)).entries()
}

#[test]
fn every_row_of_a_context_menu_has_an_icon() {
    for (key, submenu) in MENUS {
        // Translate's heading and choices have ticks in place of icons.
        let own = [
            "menu-page",
            "menu-link",
            "menu-image",
            "menu-media",
            "menu-native",
        ]
        .iter()
        .chain(&["menu-sidebar", "menu-tab", "menu-folder", "menu-reload"])
        .any(|kind| key.starts_with(kind));
        if !own || submenu.is_some() || key == "menu-page-translate" {
            continue;
        }
        let entries = native(key);
        assert!(!entries.is_empty(), "{key}");
        for entry in entries {
            if let PopupEntry::Item(item) = entry {
                assert!(item.symbol_name().is_some(), "{key}: {}", item.title());
            }
        }
    }
}

#[test]
fn dividers_only_come_between_rows() {
    for (key, _) in MENUS {
        let mut runtime = window(key);
        runtime.frame(0.0);
        open_submenu(&mut runtime, key);
        let elements = runtime.elements();
        let divider = |key: &str| {
            key.rsplit_once("-sep")
                .is_some_and(|(_, index)| index.parse::<u32>().is_ok())
        };
        let found = elements
            .iter()
            .any(|element| element.key.as_deref().is_some_and(divider));
        assert!(
            found || ["menu-reload", "menu-history"].contains(&key),
            "{key}"
        );
        for (at, element) in elements.iter().enumerate() {
            if !element.key.as_deref().is_some_and(divider) {
                continue;
            }
            let siblings: Vec<_> = elements
                .iter()
                .enumerate()
                .filter(|(_, other)| other.parent == element.parent)
                .collect();
            let place = siblings.iter().position(|(index, _)| *index == at).unwrap();
            for beside in [place.checked_sub(1), Some(place + 1)] {
                let row = beside.and_then(|beside| siblings.get(beside));
                assert!(
                    row.is_some_and(|(_, row)| !row.key.as_deref().is_some_and(divider)),
                    "{key}: {:?}",
                    element.key
                );
            }
        }
    }
}

#[test]
fn page_and_sidebar_menus_keep_to_three_dividers() {
    for key in ["menu-page", "menu-sidebar"] {
        let groups = native(key);
        let groups: Vec<_> = groups
            .split(|entry| matches!(entry, PopupEntry::Separator))
            .map(<[PopupEntry]>::len)
            .collect();
        assert!(groups.len() <= 4, "{key}: {groups:?}");
        assert!(groups.iter().all(|rows| *rows > 1), "{key}: {groups:?}");
    }
}

fn row_hint(runtime: &mut Runtime<AppState>, title: &str) -> Option<String> {
    runtime.frame(0.0);
    let elements = runtime.elements();
    let row = elements
        .iter()
        .position(|row| row.role == "menuitem" && row.label.as_deref() == Some(title));
    assert!(row.is_some(), "{title}");
    elements
        .iter()
        .filter(|child| child.parent == row)
        .filter_map(|child| child.text.clone())
        .find(|text| text != title)
}

#[test]
fn link_rows_show_the_click_that_opens_them() {
    use elaris_core::settings::PeekClick;
    let [ctrl, shift, alt, mini] = if cfg!(target_os = "macos") {
        ["⌘Click", "⇧Click", "⌥Click", "⌥⌘Click"]
    } else {
        ["Ctrl+Click", "Shift+Click", "Alt+Click", "Ctrl+Alt+Click"]
    };
    for (setting, window_click, peek_click) in [
        (PeekClick::Shift, None, Some(shift)),
        (PeekClick::Alt, Some(shift), Some(alt)),
        (PeekClick::Off, Some(shift), None),
    ] {
        let mut runtime = window("menu-link");
        runtime.state.browser.peek_click = setting;
        let mut media = window("menu-media-link");
        media.state.browser.peek_click = setting;
        for (title, click) in [
            ("Open Link in New Tab", Some(ctrl)),
            ("Open Link in New Window", window_click),
            ("Open Link in Mini Window", Some(mini)),
            ("Peek Link", peek_click),
        ] {
            let hint = row_hint(&mut runtime, title);
            assert_eq!(hint.as_deref(), click, "{setting:?}: {title}");
            assert_eq!(row_hint(&mut media, title), None, "{setting:?}: {title}");
        }
    }
}

#[test]
fn page_menu_rows_show_the_keys_that_run_them() {
    use crate::shortcuts::{Shortcut, chord_label, reserved_chord};
    let hint = |key: &str, title: &str| row_hint(&mut window(key), title);
    for (title, shortcut) in [
        ("Reload Without Cache", Shortcut::ReloadBypassingCache),
        ("Bookmark Page", Shortcut::BookmarkPage),
        ("View Page Source", Shortcut::ViewSource),
    ] {
        assert_eq!(hint("menu-page", title), shortcut.hint(), "{title}");
    }
    for title in ["Cut", "Copy", "Paste", "Select All"] {
        let keys = reserved_chord(title).map(chord_label);
        assert!(keys.is_some());
        assert_eq!(hint("menu-page-field", title), keys, "{title}");
    }
    // The system opens an address that isn't a page, whichever keys are held.
    let mut mail = window("menu-link");
    mail.update(|state, _| {
        let tab = state.browser.active_tab().unwrap().id();
        let point = PointerPress { x: 420.0, y: 60.0 };
        state
            .page_menu
            .show_for_capture(tab, point, link("mailto:hello@garden.example"));
    });
    assert_eq!(row_hint(&mut mail, "Open Link in New Tab"), None);
    // The Developer Tools key doesn't pick the element under the pointer.
    assert_eq!(hint("menu-page", "Inspect Element"), None);
}

#[test]
fn navigation_buttons_fit_a_wide_interface_font() {
    const FONT: &[u8] = include_bytes!("../../../crates/elaris-ui/assets/IBMPlexMono-Regular.ttf");
    let mut runtime = window("menu-page");
    runtime.add_font(FONT);
    runtime.update(|state, tx| {
        state.settings.font = "IBM Plex Mono".into();
        state.sync_font(tx);
    });
    for step in 0..40 {
        runtime.frame(f64::from(step) * 0.016);
    }
    let width = |label: &str| {
        runtime
            .elements()
            .into_iter()
            .find(|element| {
                element.key.as_deref() == Some(&format!("page-context-menu-nav-{label}"))
            })
            .unwrap()
            .rect[2]
    };
    let [back, forward, reload] = ["Back", "Forward", "Reload"].map(width);
    assert!((back - forward).abs() < 0.5 && (reload - forward).abs() < 0.5);
    // Seven 0.6 em letters at the body size, the icon, its gap and some air at each end.
    let text = 7.0 * 0.6 * elaris_ui::tok::type_::BODY.size;
    assert!(forward >= text + 14.0 + 8.0 + 2.0 * 8.0 - 1.0, "{forward}");
}
