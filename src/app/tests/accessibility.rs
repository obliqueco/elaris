// SPDX-License-Identifier: GPL-3.0-only

//! What the browser chrome tells assistive technology, swept across every surface.
//!
//! Each scene is drawn headlessly and its accessibility tree read back through
//! `Runtime::accessibility_json`. The sweep asserts the properties every surface must keep:
//! interactive nodes have names, modal surfaces are dialogs with names, and progress carries a
//! value. These are semantic checks only; they are not evidence that a screen reader reads the
//! chrome well (see `docs/accessibility.md`).

use super::*;
use crate::omnibox;
use crate::tab::TabSection;
use elaris_session::internal::InternalPage;
use elaris_ui::{Env, Runtime};
use serde_json::Value;

/// Roles a user operates, so a screen reader must be able to name them.
const INTERACTIVE: &[&str] = &[
    "button",
    "default-button",
    "check-box",
    "switch",
    "radio-button",
    "tab",
    "menu-item",
    "menu-item-check-box",
    "menu-item-radio",
    "slider",
    "combo-box",
    "list-box-option",
    "link",
    "text-input",
    "search-input",
    "multiline-text-input",
    "spin-button",
    "tree-item",
];

/// Roles that name a window-sized or blocking surface.
const SURFACES: &[&str] = &["dialog", "alert-dialog"];

fn scene(state: AppState, size: (f32, f32)) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, size, Env::new(false, 1.0));
    runtime.frame(0.0);
    runtime.settle_all();
    runtime.frame(1.0 / 60.0);
    runtime
}

fn walk<'a>(node: &'a Value, visit: &mut dyn FnMut(&'a Value)) {
    visit(node);
    for child in node["children"].as_array().into_iter().flatten() {
        walk(child, visit);
    }
}

fn is_named(node: &Value) -> bool {
    node["name"]
        .as_str()
        .is_some_and(|name| !name.trim().is_empty())
}

/// Describes every nameless interactive node and nameless dialog in `runtime`'s window.
fn problems(runtime: &Runtime<AppState>) -> Vec<String> {
    let tree = runtime.accessibility_json();
    let mut found = Vec::new();
    walk(&tree, &mut |node| {
        let role = node["role"].as_str().unwrap_or("");
        let hidden = node["states"]
            .as_array()
            .is_some_and(|states| states.iter().any(|state| state == "hidden"));
        if hidden || is_named(node) {
            return;
        }
        if INTERACTIVE.contains(&role) || SURFACES.contains(&role) {
            let key = node["key"].as_str().unwrap_or("<unkeyed>");
            found.push(format!("{role} {key} has no accessible name"));
        }
    });
    found
}

fn assert_named(label: &str, runtime: &Runtime<AppState>) {
    let found = problems(runtime);
    assert!(
        found.is_empty(),
        "{label}: {} unnamed control(s)\n{}",
        found.len(),
        found.join("\n")
    );
}

fn window(address: &str, size: (f32, f32)) -> Runtime<AppState> {
    scene(AppState::new(Some(address)), size)
}

#[test]
fn responsive_devtools_names_the_controls_and_reports_the_active_mode() {
    for size in [(1280.0, 860.0), crate::ui::WINDOW_MIN_SIZE] {
        let runtime = scene(super::settings_shots::fixture("devtools"), size);
        assert_named("Developer tools", &runtime);
        let tree = runtime.accessibility_json();
        let toggle = key_of(&tree, "devtools-responsive");
        assert_eq!(toggle["role"], "switch");
        assert!(has_state(toggle, "checked"), "{toggle}");
        for label in ["Viewport width", "Viewport height"] {
            assert!(
                nodes(&tree, "text-input")
                    .iter()
                    .any(|node| node["name"] == label),
                "{label}"
            );
        }
    }
}

#[test]
fn authentication_suggestions_and_extension_sidebars_name_their_controls() {
    for (key, name) in [
        ("http-authentication", "Sign in"),
        ("form-suggestions", "London"),
        ("extension-sidebar", "Close extension sidebar"),
        ("import-result", "Passwords: Stay in Chrome"),
        ("import-result-partial", "Open tabs: Couldn’t import"),
    ] {
        let runtime = scene(super::settings_shots::fixture(key), (1080.0, 720.0));
        assert_named(key, &runtime);
        let mut found = false;
        walk(&runtime.accessibility_json(), &mut |node| {
            found |= node["name"] == name;
        });
        assert!(found, "{key} did not expose {name}");
    }
}

#[test]
fn site_containers_name_their_tabs_editor_settings_and_menus() {
    let size = (1080.0, 720.0);
    let assert_names = |label: &str, runtime: &Runtime<AppState>, expected: &[(&str, &str)]| {
        assert_named(label, runtime);
        let tree = runtime.accessibility_json();
        for (role, name) in expected {
            let named = nodes(&tree, role);
            assert!(
                named.iter().any(|node| node["name"] == *name),
                "{label} has no {role} named {name}: {named:?}"
            );
        }
    };
    let work_tab = ("tab", "Inbox (12) – Mail, Work container");
    for (key, expected) in [
        ("containers-tabs", &[work_tab][..]),
        (
            "containers-horizontal",
            &[("tab", "Pull requests, Work container")],
        ),
        (
            "containers-editor",
            &[
                ("dialog", "New Container"),
                ("text-input", "Container name"),
                ("radio-group", "Container colour"),
                ("radio-button", "Blue"),
                ("button", "Create"),
            ],
        ),
        (
            "containers-settings",
            &[
                ("button", "Make a Space from Work"),
                ("button", "Delete Work container"),
            ],
        ),
    ] {
        let runtime = scene(super::settings_shots::fixture(key), size);
        assert_names(key, &runtime, expected);
    }

    for (on_tab, trigger) in [(true, "Open in"), (false, "New Tab in")] {
        let mut state = super::settings_shots::fixture("containers-tabs");
        let tab = state.browser.active_tab().unwrap().id();
        let point = elaris_ui::PointerPress { x: 120.0, y: 160.0 };
        state.open_context_menu(on_tab.then_some(tab), point);
        let mut runtime = scene(state, size);
        let key = runtime
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some(trigger))
            .and_then(|element| element.key)
            .unwrap_or_else(|| panic!("{trigger} is not drawn"));
        runtime.update(|_, tx| tx.focus(key, true));
        runtime.frame(1.0 / 60.0);
        press(&mut runtime, elaris_ui::Key::Right, false);
        settle(&mut runtime);
        assert_names(
            trigger,
            &runtime,
            &[("menu-item", trigger), ("menu-item", "New Container…")],
        );
        let tree = runtime.accessibility_json();
        let current = if on_tab { "Work" } else { "No Container" };
        for name in ["No Container", "Personal", "Work"] {
            let mut found = false;
            walk(&tree, &mut |node| {
                found |= node["name"] == name
                    && node["role"]
                        .as_str()
                        .is_some_and(|role| role.starts_with("menu-item"));
            });
            assert_eq!(found, name != current, "{trigger} choice {name}");
        }
    }
}

#[test]
fn deleting_a_space_names_its_favourites_and_every_choice() {
    for (key, count, listed, extra) in [
        ("spaces-delete-favourites-few", 2, 2, None),
        (
            "spaces-delete-favourites",
            8,
            3,
            Some("Show 5 more favourites"),
        ),
        ("spaces-delete-favourites-all", 8, 8, None),
    ] {
        let runtime = scene(super::settings_shots::fixture(key), (1080.0, 720.0));
        assert_named(key, &runtime);
        let tree = runtime.accessibility_json();
        let dialog = key_of(&tree, "space-editor-layer");
        assert_eq!(dialog["name"], "Keep your favourites?");
        let mut names: Vec<String> = nodes(dialog, "button")
            .iter()
            .filter_map(|node| node["name"].as_str().map(str::to_owned))
            .collect();
        names.retain(|name| !name.is_empty());
        for name in [
            format!("Move {count} favourites"),
            format!("Remove {count} favourites"),
            "Cancel".to_owned(),
        ]
        .into_iter()
        .chain(extra.map(str::to_owned))
        {
            assert!(names.contains(&name), "{key} has no {name}: {names:?}");
        }
        let shown = runtime
            .elements()
            .iter()
            .filter(|element| {
                element.key.as_deref().is_some_and(|key| {
                    key.strip_prefix("space-favourite-")
                        .is_some_and(|id| id.parse::<u64>().is_ok())
                })
            })
            .count();
        assert_eq!(shown, listed, "{key}");
    }
}

#[test]
fn stranded_favourites_name_an_untitled_internal_pin_by_its_route() {
    let mut state = super::settings_shots::fixture("spaces-delete-favourites-few");
    let id = state
        .browser
        .favourites_stranded_by(state.browser.active_space())[0];
    let tab = state.browser.tab_mut(id).unwrap();
    tab.set_pinned_page(Some(elaris_session::PinnedPage {
        url: InternalPage::Settings.address().into(),
        title: String::new(),
        favicon: None,
        landing: None,
    }));
    let runtime = scene(state, (1080.0, 720.0));
    let tree = runtime.accessibility_json();
    let row = key_of(&tree, &format!("space-favourite-{}", id.raw()));
    assert_eq!(row["name"], InternalPage::Settings.title());
}

#[test]
fn new_tab_button_offers_containers_without_space_destinations() {
    let mut state = super::settings_shots::fixture("containers-new-tab-menu");
    state.open_new_tab_menu(elaris_ui::PointerPress { x: 100.0, y: 120.0 });
    let runtime = scene(state, (1280.0, 800.0));
    assert_named("New Tab destinations", &runtime);
    let tree = runtime.accessibility_json();
    let items = nodes(&tree, "menu-item");
    assert!(items.iter().any(|node| node["name"] == "Work"));
    assert!(!items.iter().any(|node| node["name"] == "University"));
}

#[test]
fn extensions_name_the_actions_on_each_surface() {
    for (key, name) in [
        (
            "page-extensions",
            "Allow Bitwarden Password Manager in private windows",
        ),
        ("page-extensions-list", "Review Focus Mode"),
        ("page-extensions-filter", "Needs attention"),
        ("page-extensions-discover", "Add uBlock Origin to Elaris"),
        ("page-extensions-warning", "Before you install extensions"),
        ("page-extensions-removal", "Remove extension?"),
        (
            "horizontal-extensions",
            "Show details for Bitwarden Password Manager",
        ),
        ("extension-opening", "Opening Example extension…"),
        ("extension-popup", "Example extension"),
    ] {
        let runtime = scene(super::settings_shots::fixture(key), (1080.0, 720.0));
        assert_named(key, &runtime);
        let mut found = false;
        walk(&runtime.accessibility_json(), &mut |node| {
            found |= node["name"] == name
        });
        assert!(found, "{key} did not expose {name}");
    }
}

#[test]
fn the_browser_window_names_every_control() {
    for size in [(1280.0, 800.0), (700.0, 640.0)] {
        let mut state = AppState::new(Some("example.com"));
        for address in ["example.org", "example.net"] {
            state.browser.open_tab(address).unwrap();
        }
        let mut runtime = scene(state, size);
        assert_named(&format!("window {size:?}"), &runtime);
        runtime.update(|state, _| {
            state.open_omnibox(omnibox::Mode::New);
            state.omnibox.input.replace_text("example");
            assert!(!state.suggestions().is_empty());
        });
        settle(&mut runtime);
        assert!(runtime.find("omnibox-input").is_some());
        assert_named(&format!("omnibox {size:?}"), &runtime);
    }
}

#[test]
fn tab_search_names_its_dialog_field_and_options() {
    let mut runtime = window("example.com", (960.0, 640.0));
    runtime.update(crate::ui::tab_switcher::search);
    settle(&mut runtime);
    assert_named("tab search", &runtime);
    let tree = runtime.accessibility_json();
    let dialog = key_of(&tree, "quick-tab-switcher");
    assert_eq!(dialog["role"], "dialog");
    assert_eq!(
        key_of(dialog, "tab-search-input")["name"],
        "Search open tabs"
    );
    assert_eq!(nodes(dialog, "list-box-option").len(), 1);
}

#[test]
fn tab_search_exposes_selection_as_state_when_moving_between_results() {
    let mut state = AppState::new(Some("first.example"));
    state.browser.open_tab("second.example").unwrap();
    let mut runtime = scene(state, (960.0, 640.0));
    runtime.update(crate::ui::tab_switcher::search);
    let check = |runtime: &mut Runtime<AppState>, selected: usize| {
        settle(runtime);
        let tree = runtime.accessibility_json();
        let options = nodes(key_of(&tree, "quick-tab-switcher"), "list-box-option");
        assert_eq!(options.len(), 2);
        assert_eq!(
            key_of(&tree, "tab-search-input")["activeDescendant"],
            options[selected]["key"]
        );
        for (index, option) in options.iter().enumerate() {
            assert_eq!(has_state(option, "selected"), index == selected, "{option}");
            assert_eq!(
                has_state(option, "unselected"),
                index != selected,
                "{option}"
            );
        }
    };
    check(&mut runtime, 0);
    runtime.key(elaris_ui::Key::Down.into());
    check(&mut runtime, 1);
}

#[test]
fn the_tab_name_field_and_card_are_named() {
    for section in [TabSection::Regular, TabSection::Favourite] {
        let mut state = AppState::new(Some("example.com"));
        let tab = state.browser.open_tab("example.org").unwrap();
        state.browser.move_tab_to(tab, section, 0).unwrap();
        let mut runtime = scene(state, (1280.0, 800.0));
        runtime.update(|state, tx| state.start_tab_rename(tab, tx));
        runtime.frame(1.0);
        assert!(
            runtime
                .find(&crate::app::tab_rename::rename_key(tab))
                .is_some()
        );
        assert_named(&format!("tab name in {section:?}"), &runtime);
    }
}

#[test]
fn every_settings_category_names_its_controls() {
    let mut runtime = window(InternalPage::Settings.address(), (1280.0, 800.0));
    let navigation: Vec<String> = {
        let tree = runtime.accessibility_json();
        let mut keys = Vec::new();
        walk(&tree, &mut |node| {
            if let Some(key) = node["key"].as_str()
                && key.starts_with("settings-")
                && key.ends_with("-nav")
            {
                keys.push(key.to_owned());
            }
        });
        keys
    };
    assert!(
        navigation.len() > 3,
        "settings navigation was not found: {navigation:?}"
    );
    for key in navigation {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(&key))
            .unwrap_or_else(|| panic!("{key} is not drawn"))
            .rect;
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(1.0);
        runtime.settle_all();
        assert_named(&key, &runtime);
    }
}

#[test]
fn internal_pages_name_their_controls() {
    for page in [
        InternalPage::NewTab,
        InternalPage::Gallery,
        InternalPage::History,
        InternalPage::Bookmarks,
    ] {
        assert_named(page.address(), &window(page.address(), (1280.0, 800.0)));
    }
}

fn nodes<'a>(tree: &'a Value, role: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    walk(tree, &mut |node| {
        if node["role"] == role {
            found.push(node);
        }
    });
    found
}

fn has_state(node: &Value, state: &str) -> bool {
    node["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|s| s == state))
}

fn key_of<'a>(tree: &'a Value, key: &str) -> &'a Value {
    let mut found = None;
    walk(tree, &mut |node| {
        if node["key"] == key {
            found = Some(node);
        }
    });
    found.unwrap_or_else(|| panic!("no node keyed {key:?}"))
}

#[test]
fn the_sidebar_exposes_tabs_in_a_tablist_with_the_active_one_selected() {
    let mut state = AppState::new(Some("example.com"));
    state.browser.open_tab("example.org").unwrap();
    let active = state.browser.active_tab().unwrap().id();
    let runtime = scene(state, (1280.0, 800.0));
    let tree = runtime.accessibility_json();

    let lists = nodes(&tree, "tab-list");
    assert!(lists.iter().any(|list| list["name"] == "Tabs"), "{lists:?}");
    let tabs = nodes(&tree, "tab");
    assert_eq!(tabs.len(), 2);
    for tab in &tabs {
        let selected = tab["key"] == format!("tab-{}", active.raw());
        assert_eq!(has_state(tab, "selected"), selected, "{tab}");
    }
    assert_eq!(tabs[1]["position"], 2);
}

#[test]
fn horizontal_tabs_expose_offscreen_folders_and_split_panes_to_assistive_clients() {
    use crate::ui::horizontal_tabs::key;
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
    let first = state.browser.tabs()[0].id();
    for _ in 1..120 {
        state.browser.open_tab("tab.example").unwrap();
    }
    let [a, b] = [118, 119].map(|i| state.browser.tabs()[i].id());
    let folder = state.browser.create_folder(&[a, b], "Work").unwrap();
    state.browser.begin_split(a, 0);
    state.browser.place_split(b, 1);
    state.activate(first);
    let mut runtime = scene(state, (820.0, 640.0));
    assert!(runtime.presented(&key(b)).is_none());
    runtime.update(|state, _| state.browser.set_accessibility(true));
    runtime.frame(1.0);
    let tree = runtime.accessibility_json();
    assert_eq!(
        key_of(&tree, &format!("folder-{}", folder.raw()))["name"],
        "Work"
    );
    for id in [a, b] {
        let pane = key_of(&tree, &key(id));
        assert_eq!(pane["role"], "tab");
        assert!(is_named(pane));
    }
    assert!(has_state(key_of(&tree, &key(first)), "selected"));
    runtime.update(|state, _| state.browser.set_accessibility(false));
    runtime.frame(1.0);
    assert!(runtime.presented(&key(b)).is_none());
}

#[test]
fn the_folder_picker_is_a_named_dialog_of_radio_groups() {
    use elaris_session::folder_style::{FolderColor, FolderIcon};
    let mut state = AppState::new(Some("example.com"));
    let tab = state.browser.active_tab().unwrap().id();
    let folder = state.browser.create_folder(&[tab], "Work").unwrap();
    state
        .browser
        .set_folder_icon(folder, Some(FolderIcon::Code));
    state
        .browser
        .set_folder_color(folder, Some(FolderColor::Teal));
    state.folder_style_picker = Some((folder, elaris_ui::PointerPress { x: 120.0, y: 160.0 }));
    let runtime = scene(state, (1280.0, 800.0));
    assert_named("folder picker", &runtime);
    let tree = runtime.accessibility_json();
    let dialog = key_of(&tree, "folder-style-menu");
    assert_eq!(dialog["role"], "dialog");
    assert_eq!(dialog["name"], "Customize \u{201c}Work\u{201d}");
    let groups = nodes(dialog, "radio-group");
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[0]["name"], "Icon");
    let radios = nodes(dialog, "radio-button");
    assert_eq!(radios.len(), FolderIcon::ALL.len() + 1);
    let checked: Vec<_> = radios
        .iter()
        .filter(|radio| has_state(radio, "checked"))
        .map(|radio| radio["name"].as_str().unwrap())
        .collect();
    assert_eq!(checked, ["Code"]);
}

#[test]
fn the_shared_settings_dialog_names_its_checkboxes_and_actions() {
    use elaris_core::shared_settings::SettingsGroup;
    let mut state = AppState::new(Some(InternalPage::Settings.address()));
    let dir = tempfile::tempdir().unwrap();
    let registry = elaris_core::profiles::ProfileRegistry::open(
        elaris_core::paths::Paths::for_profile_root(dir.path()),
    )
    .unwrap();
    let work = registry.create("Work").unwrap();
    state.profile_directory = registry.list().unwrap();
    state.browser.add_profile(work, None);
    state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let groups = SettingsGroup::ALL.into_iter();
    state.sharing_editor = Some(groups.filter(|g| *g != SettingsGroup::Search).collect());
    let runtime = scene(state, (1280.0, 800.0));
    assert_named("shared settings", &runtime);
    let tree = runtime.accessibility_json();
    let dialogs = nodes(&tree, "dialog");
    assert_eq!(dialogs.len(), 1, "{dialogs:?}");
    assert_eq!(dialogs[0]["name"], "Shared settings");
    let boxes: Vec<_> = nodes(dialogs[0], "check-box")
        .into_iter()
        .map(|node| (node["name"].as_str().unwrap(), has_state(node, "checked")))
        .collect();
    assert_eq!(
        boxes,
        [
            ("Appearance", true),
            ("Tabs & sidebar", true),
            ("Search", false),
            ("Performance", true),
            ("Keyboard shortcuts", true),
        ]
    );
    for (key, name) in [
        ("shared-settings-all", "Select all"),
        ("shared-settings-cancel", "Cancel"),
        ("shared-settings-save", "Save"),
    ] {
        let button = key_of(dialogs[0], key);
        assert_eq!(button["name"], name);
        let role = button["role"].as_str().unwrap();
        assert!(["button", "default-button"].contains(&role), "{button}");
    }
}

#[test]
fn the_window_has_landmarks_and_dimmed_navigation_keeps_its_role() {
    let mut runtime = window("example.com", (1280.0, 800.0));
    let tree = runtime.accessibility_json();
    assert_eq!(key_of(&tree, "sidebar")["role"], "navigation");
    assert_eq!(key_of(&tree, "header")["role"], "toolbar");
    for key in ["back", "forward"] {
        let button = key_of(&tree, key);
        assert_eq!(button["role"], "button", "{key}");
        assert!(has_state(button, "disabled"), "{key}");
    }
    runtime.update(|state, tx| state.open_find(tx));
    runtime.frame(1.0);
    assert_named("find bar", &runtime);
}

fn press(runtime: &mut Runtime<AppState>, key: elaris_ui::Key, shift: bool) {
    runtime.key(elaris_ui::KeyEvent {
        key,
        mods: elaris_ui::Mods {
            shift,
            ..elaris_ui::Mods::default()
        },
    });
    runtime.frame(1.0 / 60.0);
}

fn focused_key(runtime: &Runtime<AppState>) -> Option<String> {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .and_then(|element| element.key)
}

#[test]
fn f6_cycles_focus_between_tabs_toolbar_and_page() {
    let mut state = AppState::new(Some("example.com"));
    state.browser.open_tab("example.org").unwrap();
    let active = state.browser.active_tab().unwrap().id();
    let mut runtime = scene(state, (1280.0, 800.0));
    runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
    // Linux and Windows always Tab through every control; macOS does with Keyboard Navigation on.
    runtime.set_full_keyboard_access(true);
    let tab = format!("tab-{}", active.raw());
    let f6 = elaris_ui::Key::Function(6);

    runtime
        .update(|state, tx| tx.focus(crate::ui::viewport::page_focus_key(&state.browser), false));
    runtime.frame(1.0 / 60.0);
    assert_eq!(
        focused_key(&runtime).as_deref(),
        Some(crate::ui::viewport::page_focus_key(&runtime.state.browser)),
        "the page starts focused"
    );

    press(&mut runtime, f6.clone(), false);
    assert_eq!(focused_key(&runtime).as_deref(), Some("reload"));
    press(&mut runtime, f6.clone(), false);
    assert_eq!(focused_key(&runtime).as_deref(), Some(tab.as_str()));
    press(&mut runtime, f6.clone(), false);
    assert_eq!(
        focused_key(&runtime).as_deref(),
        Some(crate::ui::viewport::page_focus_key(&runtime.state.browser)),
        "the cycle wraps back to the page"
    );
    press(&mut runtime, f6, true);
    assert_eq!(
        focused_key(&runtime).as_deref(),
        Some(tab.as_str()),
        "Shift+F6 goes the other way"
    );
}

#[test]
fn f6_reaches_an_offscreen_tab_and_a_favourite() {
    use crate::browser::folders::IncomingTab;

    let mut state = AppState::new(Some("https://one.example/"));
    let first = state.browser.active_tab().unwrap().id();
    state.browser.append_deferred_tabs(
        (1..160)
            .map(|i| {
                IncomingTab::fixture(
                    TabSection::Regular,
                    &format!("https://one.example/{i}"),
                    &format!("Tab {i}"),
                    "",
                )
            })
            .collect(),
    );
    let mut runtime = scene(state, (960.0, 640.0));
    runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
    runtime.set_full_keyboard_access(true);
    let tab = format!("tab-{}", first.raw());
    runtime.update(|_, tx| {
        tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6);
        tx.focus("reload", true);
    });
    runtime.frame(1.0);
    assert!(runtime.presented(&tab).is_none());
    press(&mut runtime, elaris_ui::Key::Function(6), false);
    runtime.frame(1.0);
    runtime.frame(0.0);
    assert_eq!(focused_key(&runtime).as_deref(), Some(tab.as_str()));
    assert!(runtime.state.tab_drag.row_in_view(first));
    let tree = runtime.accessibility_json();
    let node = key_of(&tree, &tab);
    assert_eq!(node["position"], 1);
    assert_eq!(key_of(&tree, "regular-rows")["setSize"], 160);

    runtime.update(|state, tx| {
        state
            .browser
            .move_tab_to(first, TabSection::Favourite, 0)
            .unwrap();
        tx.focus("reload", true);
    });
    runtime.frame(1.0);
    press(&mut runtime, elaris_ui::Key::Function(6), false);
    assert_eq!(
        focused_key(&runtime),
        Some(format!("favourite-{}", first.raw()))
    );
}

#[test]
fn f6_uses_the_visible_header_of_a_hidden_tab_without_opening_its_folders() {
    let mut state = AppState::new(Some("example.com"));
    let active = state.browser.active_tab().unwrap().id();
    let outer = state.browser.create_folder(&[active], "Outer").unwrap();
    let inner = state
        .browser
        .create_empty_folder(TabSection::Regular, Some(outer), "Inner")
        .unwrap();
    state.move_tab_into_folder(active, inner);
    state.browser.set_folder_collapsed(inner, true);
    state.browser.set_folder_collapsed(outer, true);
    let mut runtime = scene(state, (960.0, 640.0));
    runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
    runtime.set_full_keyboard_access(true);
    for folder in [outer, inner] {
        runtime.update(|_, tx| tx.focus("reload", true));
        runtime.frame(1.0);
        press(&mut runtime, elaris_ui::Key::Function(6), false);
        runtime.frame(1.0);
        assert_eq!(
            focused_key(&runtime),
            Some(format!("folder-{}", folder.raw()))
        );
        assert!(runtime.state.browser.folder(folder).unwrap().collapsed);
        assert!(
            runtime
                .presented(&format!("tab-{}", active.raw()))
                .is_none()
        );
        press(&mut runtime, elaris_ui::Key::Function(6), false);
        assert_eq!(
            focused_key(&runtime).as_deref(),
            Some(crate::ui::viewport::page_focus_key(&runtime.state.browser))
        );
        runtime.update(|state, _| state.toggle_folder(folder));
        runtime.frame(1.0);
    }
}

#[test]
fn arrow_keys_reach_pinned_tab_actions_and_f6_leaves_them_for_the_page() {
    use elaris_ui::Key;

    let mut state = AppState::new(Some("https://home.example/"));
    let active = state.browser.active_tab().unwrap().id();
    state
        .browser
        .move_tab_to(active, TabSection::Pinned, 0)
        .unwrap();
    let tab = state.browser.tab_mut(active).unwrap();
    tab.url = "https://away.example/".into();
    tab.playing_audio = true;
    let mut runtime = scene(state, (960.0, 640.0));
    runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
    runtime.set_full_keyboard_access(true);
    for (key, prefix) in [(Key::Down, "audio"), (Key::Up, "pinned-back")] {
        runtime.update(|_, tx| tx.focus(format!("tab-{}", active.raw()), true));
        runtime.frame(1.0);
        press(&mut runtime, key, false);
        assert_eq!(
            focused_key(&runtime),
            Some(format!("{prefix}-{}", active.raw()))
        );
        press(&mut runtime, Key::Function(6), false);
        assert_eq!(
            focused_key(&runtime).as_deref(),
            Some(crate::ui::viewport::page_focus_key(&runtime.state.browser))
        );
    }
}

#[test]
fn f6_leaves_focus_and_sidebar_scroll_alone_behind_a_panel() {
    use crate::shortcuts::{Shortcut, dispatch};

    for (shortcut, panel) in [
        (Shortcut::OpenDownloads, "downloads-panel"),
        (Shortcut::OpenShortcutCheatsheet, "shortcuts-panel"),
    ] {
        let mut state = AppState::new(Some("example.com"));
        let first = state.browser.active_tab().unwrap().id();
        for i in 1..25 {
            state.browser.open_tab(&format!("example.com/{i}")).unwrap();
        }
        state.browser.activate_tab(first);
        let mut runtime = scene(state, (960.0, 640.0));
        runtime.set_on_key_capture(Some(crate::ui::focus_regions::capture));
        runtime.set_full_keyboard_access(true);
        runtime.update(|_, tx| tx.scroll_to_instant("tabs-scroll", 0.0, 1.0e6));
        runtime.frame(1.0);
        runtime.update(move |state, tx| dispatch(state, shortcut, tx));
        runtime.frame(1.0);
        let scroll = runtime.state.tab_drag.scroll_live();
        let position = scroll.get();
        assert!(!runtime.state.tab_drag.row_in_view(first));
        assert_eq!(focused_key(&runtime).as_deref(), Some(panel));
        for backward in [false, true] {
            press(&mut runtime, elaris_ui::Key::Function(6), backward);
            runtime.frame(1.0);
            assert_eq!(focused_key(&runtime).as_deref(), Some(panel));
            assert_eq!(scroll.get(), position, "{panel}, shift={backward}");
        }
    }
}

#[test]
fn f6_skips_a_hidden_sidebar() {
    let mut state = AppState::new(Some("example.com"));
    state.sidebar.collapsed = true;
    let runtime = scene(state, (1280.0, 800.0));
    assert!(
        !crate::ui::focus_regions::regions_for_test(&runtime.state)
            .iter()
            .any(|key| key.starts_with("tab-"))
    );
}

#[test]
fn tab_reaches_the_whole_chrome_with_one_stop_for_the_tab_list() {
    let mut state = AppState::new(Some("example.com"));
    for address in ["example.org", "example.net"] {
        state.browser.open_tab(address).unwrap();
    }
    let mut runtime = scene(state, (1280.0, 800.0));
    runtime.set_full_keyboard_access(true);
    let mut visited = Vec::new();
    for _ in 0..20 {
        press(&mut runtime, elaris_ui::Key::Tab, false);
        let key = focused_key(&runtime).expect("Tab always lands somewhere");
        if visited.contains(&key) {
            break;
        }
        visited.push(key);
    }
    for control in [
        "omnibox-launcher",
        "new-tab",
        "downloads-button",
        "toolbar-menu",
        "toggle-sidebar",
        "reload",
    ] {
        assert!(
            visited.iter().any(|key| key == control),
            "{control} in {visited:?}"
        );
    }
    // Tab follows the screen: the browser controls, then the tabs, then the page.
    let at = |key: &str| visited.iter().position(|k| k == key);
    let first_tab = visited.iter().position(|key| key.starts_with("tab-"));
    assert!(
        at("toggle-sidebar") < at("reload") && at("reload") < first_tab,
        "browser controls come before the tabs: {visited:?}"
    );
    assert!(
        first_tab < at(crate::ui::VIEWPORT),
        "the tabs come before the page: {visited:?}"
    );
    let tabs = visited.iter().filter(|key| key.starts_with("tab-")).count();
    assert_eq!(tabs, 1, "the tab list is one stop: {visited:?}");
    assert!(
        !visited.iter().any(|key| key.starts_with("close-")),
        "close buttons are not stops: {visited:?}"
    );
}

#[test]
fn the_window_follows_the_systems_increased_contrast() {
    let settings = elaris_core::settings::Settings::default();
    let mut runtime = scene(AppState::new(Some("example.com")), (1280.0, 800.0));
    let muted_matches_text = || {
        let theme = crate::ui::theme::for_settings(&settings, false);
        theme.text_muted == theme.text
    };
    assert!(!muted_matches_text());
    runtime.set_system_increased_contrast(true);
    runtime.frame(1.0 / 60.0);
    assert!(
        muted_matches_text(),
        "the view records the preference for the themes it builds"
    );
    runtime.set_system_increased_contrast(false);
    runtime.frame(1.0 / 60.0);
    assert!(!muted_matches_text());
}

// The counter is drawn only where the engine can search, so this runs with `ladybird-bridge`.
#[cfg(feature = "ladybird-bridge")]
#[test]
fn the_find_count_is_a_polite_live_region_with_a_spoken_name() {
    let mut runtime = window("example.com", (1280.0, 800.0));
    runtime.update(|state, tx| state.open_find(tx));
    let id = runtime.state.browser.active_tab().unwrap().id();
    let find = &mut runtime.state.browser.tab_mut(id).unwrap().find;
    find.query = "match".into();
    find.result = Some(crate::engine::FindResult {
        current_match_index: 2,
        total_match_count: Some(12),
    });
    runtime.update(|_, tx| tx.animated());
    runtime.frame(1.0);
    let tree = runtime.accessibility_json();
    let count = key_of(&tree, "find-result-count");
    assert!(has_state(count, "live-polite"), "{count}");
    assert!(is_named(count), "{count}");
}

#[test]
fn sidebar_context_menu_fits_a_short_window_and_queues_native_commands() {
    let mut state = AppState::new(Some("example.com"));
    state.open_context_menu(None, elaris_ui::PointerPress { x: 100.0, y: 30.0 });
    let mut runtime = scene(state, (900.0, 800.0));
    let [_, _, _, height] = runtime.presented("sidebar-context-menu-menu").unwrap().0;
    assert!(height <= 450.0, "sidebar menu height {height}");
    assert!(runtime.presented("sidebar-context-menu-item0").is_some());

    let menu = crate::ui::components::menu::queued_native(&mut runtime);
    runtime.update(|state, tx| menu.answer(state, Some("Customize Toolbar…"), tx));
    assert!(runtime.state.context_menu().is_none());
    assert!(runtime.state.toolbar_customize.is_some());
}

#[test]
fn custom_menu_dismisses_on_escape_and_window_deactivation() {
    let mut runtime = scene(AppState::new(Some("example.com")), (900.0, 620.0));
    runtime.set_full_keyboard_access(true);
    runtime.update(|_, tx| tx.focus("toolbar-menu", true));
    runtime.frame(1.0 / 60.0);
    press(&mut runtime, elaris_ui::Key::Enter, false);
    runtime.settle_all();
    assert_eq!(runtime.state.open_dropdown, Some("toolbar-menu"));
    assert_named("browser menu", &runtime);
    press(&mut runtime, elaris_ui::Key::Escape, false);
    runtime.settle_all();
    assert_eq!(runtime.state.open_dropdown, None);
    assert_eq!(focused_key(&runtime).as_deref(), Some("toolbar-menu"));

    press(&mut runtime, elaris_ui::Key::Enter, false);
    runtime.settle_all();
    assert_eq!(runtime.state.open_dropdown, Some("toolbar-menu"));
    crate::ui::components::menu::open_submenu(&mut runtime, "toolbar-menu", "More Tools");
    crate::ui::components::menu::with_native(|| {
        runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
    });
    runtime.settle_all();
    assert!(runtime.state.open_menu_submenu.is_none());
    assert!(runtime.state.open_dropdown.is_none());
}

#[test]
fn dismissing_the_omnibox_returns_focus_to_the_page() {
    let mut runtime = scene(AppState::new(Some("example.com")), (1280.0, 800.0));
    runtime.on_key = Some(crate::shortcuts::on_key);
    runtime.set_full_keyboard_access(true);
    runtime.update(|_, tx| tx.focus("toolbar-menu", true));
    runtime.frame(1.0 / 60.0);

    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('l'),
        mods: elaris_ui::Mods {
            cmd: true,
            ..elaris_ui::Mods::default()
        },
    });
    runtime.frame(1.0 / 60.0);
    runtime.settle_all();
    assert!(runtime.state.omnibox.open);
    assert_eq!(focused_key(&runtime).as_deref(), Some("omnibox-input"));

    // As in other browsers' address bars, Escape hands the keyboard to the page, not back to the
    // control that held it before.
    press(&mut runtime, elaris_ui::Key::Escape, false);
    runtime.settle_all();
    assert!(!runtime.state.omnibox.open);
    assert_eq!(
        focused_key(&runtime).as_deref(),
        Some(crate::ui::viewport::page_focus_key(&runtime.state.browser))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn package_update_toast_announces_politely_and_dismisses_by_keyboard_and_pointer() {
    use crate::platform::linux::package_update::{Status, with_test_status};

    for horizontal in [false, true] {
        let mut state = AppState::new(Some("example.com"));
        if horizontal {
            state.settings.tab_layout = elaris_core::settings::TabLayout::Horizontal;
        } else {
            state.sidebar.collapsed = true;
        }
        let mut runtime = scene(state, (1280.0, 800.0));
        runtime.set_full_keyboard_access(true);

        with_test_status(Status::RestartRequired, || {
            runtime.update(|state, tx| {
                assert!(state.sync_package_update_toast(true, tx));
                // Calling sync again while already displayed is a no-op.
                assert!(!state.sync_package_update_toast(true, tx));
            })
        });
        runtime.frame(1.0 / 60.0);
        runtime.settle_all();
        runtime.frame(2.0 / 60.0);

        assert_named("Linux package update toast", &runtime);
        let tree = runtime.accessibility_json();
        let announced = nodes(&tree, "status").into_iter().any(|node| {
            node["name"].as_str().is_some_and(|name| {
                name.contains("Elaris needs a restart")
                    && name.contains("Restarting closes private windows.")
            }) && has_state(node, "live-polite")
        });
        assert!(announced, "expected polite announcement in {tree}");

        let buttons = nodes(&tree, "button");
        assert!(
            buttons
                .iter()
                .any(|node| node["name"] == "Elaris needs a restart"),
            "{buttons:?}"
        );
        assert!(
            buttons.iter().any(|node| node["name"] == "Restart"),
            "{buttons:?}"
        );

        let toast_id = runtime
            .state
            .package_update_toast
            .expect("tracked package update toast");
        let toast_key = format!("toast-{toast_id}");
        if horizontal {
            // Keyboard dismissal via focus + Return on the toast card.
            runtime.update(|_, tx| tx.focus(toast_key.clone(), true));
            runtime.frame(3.0 / 60.0);
            press(&mut runtime, elaris_ui::Key::Enter, false);
            runtime.frame(4.0 / 60.0);
        } else {
            let card = runtime
                .elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(toast_key.as_str()))
                .expect("package update toast element");
            let [x, y, _, height] = card.rect;
            // Click the left side of the card body (away from the Restart button) to dismiss it.
            runtime.pointer_down(x + 12.0, y + height / 2.0);
            runtime.pointer_up(x + 12.0, y + height / 2.0);
            runtime.frame(3.0 / 60.0);
        }
        assert!(runtime.state.package_update_toast.is_none());
        assert!(runtime.state.toasts.shown.is_empty());
    }

    let mut mini = AppState::new(Some("example.com"));
    mini.mini = true;
    with_test_status(Status::RestartRequired, || {
        assert!(!mini.sync_package_update_toast(true, &mut elaris_ui::Tx::default()));
    });
}

#[cfg(all(
    target_os = "linux",
    not(all(feature = "update-preview", debug_assertions))
))]
#[test]
fn package_update_about_and_sidebar_are_accessible_at_standard_and_minimum_sizes() {
    use crate::platform::linux::package_update::{Status, with_test_status};

    for size in [(1180.0, 760.0), crate::ui::WINDOW_MIN_SIZE] {
        with_test_status(Status::RestartRequired, || {
            let runtime = scene(AppState::new(Some("elaris://about")), size);
            assert_named("Linux package update About", &runtime);
            let tree = runtime.accessibility_json();
            let restart_buttons = nodes(&tree, "button")
                .into_iter()
                .filter(|node| node["name"] == "Restart Elaris")
                .count();
            assert_eq!(restart_buttons, 2, "sidebar + About buttons in {tree}");
            let serialized = tree.to_string();
            assert!(
                serialized.contains("Restarting closes private windows."),
                "{serialized}"
            );
            assert!(!serialized.contains("Download Elaris"), "{serialized}");
            assert!(
                !serialized.contains("Automatically check for updates"),
                "{serialized}"
            );
        });
        with_test_status(Status::Restarting, || {
            let runtime = scene(AppState::new(Some("elaris://about")), size);
            assert_named("Linux package update restarting", &runtime);
            let serialized = runtime.accessibility_json().to_string();
            assert!(serialized.contains("Restarting…"), "{serialized}");
            assert!(!serialized.contains("Restart Elaris"), "{serialized}");
        });
    }
}
