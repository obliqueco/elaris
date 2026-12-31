// SPDX-License-Identifier: GPL-3.0-only

use elaris_ui::{Env, Mods, Runtime};

use super::*;
use crate::ui::{horizontal_tabs, theme};
use elaris_core::settings::{BookmarksBar, PageStyle, TabLayout};

fn runtime(state: AppState, width: f32) -> Runtime<AppState> {
    let mut runtime = Runtime::new(state, crate::ui::view, (width, 640.0), Env::new(false, 1.0));
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.frame(1.0);
    runtime
}

fn rect(runtime: &Runtime<AppState>, key: &str) -> [f32; 4] {
    runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

#[test]
fn horizontal_page_origin_matches_edge_to_edge_viewport_inset() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.page_style = PageStyle::EdgeToEdge;
    state.set_tab_layout(TabLayout::Horizontal);
    let window = runtime(state, 960.0);
    let page = rect(&window, "page-layout");

    assert_eq!(window.state.page_inset(), 0.0);
    assert_eq!(page[0], 0.0);
    assert_eq!(crate::ui::viewport::page_origin(&window.state)[0], page[0]);
}

fn center([x, y, width, height]: [f32; 4]) -> [f32; 2] {
    [x + width / 2.0, y + height / 2.0]
}

#[test]
fn overflow_reveals_the_full_active_tab_including_connected_corners() {
    for compact in [false, true] {
        let mut state = AppState::new(Some("first.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_horizontal_connected_tabs(true);
        state.set_compact_tabs(compact);
        for index in 0..32 {
            state
                .browser
                .open_tab(&format!("tab-{index}.example"))
                .unwrap();
        }
        let last = state.browser.active_tab().unwrap().id();
        let mut window = runtime(state, 720.0);
        window.update(|state, tx| {
            crate::ui::reveal_active_tab(state, tx);
        });
        settle(&mut window);
        let [left, _, width, _] = rect(&window, horizontal_tabs::SCROLL);
        let [x, _, w, _] = rect(&window, &horizontal_tabs::key(last));
        let edge = if compact {
            0.0
        } else {
            theme::ICON_BUTTON_RADIUS
        };
        assert!(
            x - edge >= left - 0.5 && x + w + edge <= left + width + 0.5,
            "compact={compact}: {x} + {w} in {left} + {width}"
        );
    }
}

#[test]
fn keyboard_selection_reveals_the_clipped_tab() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let mut last = first;
    for index in 0..24 {
        last = state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    let scroll = rect(&window, horizontal_tabs::SCROLL);
    let new_tab = rect(&window, "new-tab");
    assert!(new_tab[0] >= scroll[0] + scroll[2]);
    assert!(rect(&window, &horizontal_tabs::key(last))[0] > new_tab[0]);
    assert_eq!(
        rect(&window, &horizontal_tabs::key(first))[2],
        theme::HORIZONTAL_COMPACT_TAB
    );
    assert!(window.state.tab_drag.scroll_live().get()[1] > 0.0);

    window.update(|state, tx| {
        crate::shortcuts::dispatch(state, crate::shortcuts::Shortcut::SelectLastTab, tx);
    });
    settle(&mut window);
    let selected = rect(&window, &horizontal_tabs::key(last));
    assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(last));
    assert!(
        selected[0] >= scroll[0] - 0.5 && selected[0] + selected[2] <= scroll[0] + scroll[2] + 0.5,
        "{selected:?} {scroll:?}"
    );
    window.update(|state, tx| {
        assert!(crate::shortcuts::on_key(
            state,
            &elaris_ui::KeyEvent {
                key: elaris_ui::Key::Command('l'),
                mods: Mods {
                    cmd: true,
                    ..Mods::default()
                },
            },
            tx,
        ));
    });
    window.frame(0.0);
    assert!(window.state.omnibox.open);
    assert_eq!(window.state.omnibox.input.text, active_url(&window.state));
}

#[test]
fn overflow_menu_lists_clipped_tabs_and_reveals_the_selection() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    assert!(window.presented("tab-overflow").is_none());

    window.update(|state, _| {
        for index in 0..24 {
            state
                .browser
                .open_tab(&format!("overflow-{index}.example"))
                .unwrap();
        }
    });
    settle(&mut window);
    let strip = rect(&window, horizontal_tabs::SCROLL);
    let first_clipped = window
        .state
        .browser
        .tabs()
        .iter()
        .find(|tab| {
            let bounds = rect(&window, &horizontal_tabs::key(tab.id()));
            bounds[0] + bounds[2] > strip[0] + strip[2] + 0.5
        })
        .unwrap()
        .id();

    let [x, y] = center(rect(&window, "tab-overflow"));
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    let [x, y] = center(rect(&window, "tab-overflow-item0"));
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);

    assert_eq!(
        window.state.browser.active_tab().map(Tab::id),
        Some(first_clipped)
    );
    assert!(window.presented("tab-overflow-menu").is_none());
    let selected = rect(&window, &horizontal_tabs::key(first_clipped));
    assert!(
        selected[0] >= strip[0] - 0.5 && selected[0] + selected[2] <= strip[0] + strip[2] + 0.5,
        "{selected:?} {strip:?}"
    );

    window.set_viewport((1800.0, 640.0), 1.0);
    settle(&mut window);
    assert!(window.presented("tab-overflow").is_none());
}

#[test]
fn the_strip_fits_the_current_window_on_each_resize_frame() {
    for (compact, reduced) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut state = AppState::new(Some("first.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        state.set_reduce_motion(reduced);
        for i in 1..24 {
            state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
        }
        let mut window = runtime(state, 1800.0);
        assert!(window.presented("tab-overflow").is_none());
        for (width, overflow) in [(680.0, true), (1800.0, false), (720.0, true)] {
            window.set_viewport((width, 640.0), 1.0);
            window.frame(1.0 / 120.0);
            assert_eq!(
                window.presented("tab-overflow").map(|(_, opacity)| opacity),
                overflow.then_some(1.0),
                "compact={compact}, reduced={reduced}, width={width}"
            );
            let [left, _, w, _] = rect(&window, horizontal_tabs::SCROLL);
            assert!(
                w > 0.0 && left + w <= width,
                "compact={compact}, reduced={reduced}, width={width}, strip={left}+{w}"
            );
        }
    }
}

#[test]
fn pinned_extensions_give_the_compact_strip_room_on_the_first_resize_frame() {
    let mut state = AppState::new(Some("example.com"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    for i in 0..18 {
        state
            .settings
            .pinned_extensions
            .set_pinned(&format!("pin-{i}"), "Extension", true);
    }
    state.shared.publish_settings(&state.settings);
    let mut window = runtime(state, 1800.0);
    let wide = rect(&window, "horizontal-extension-pins")[2];
    window.set_viewport((680.0, 640.0), 1.25);
    window.frame(1.0 / 120.0);
    let [left, _, pins, _] = rect(&window, "horizontal-extension-pins");
    assert!(pins < wide, "{pins} was {wide}");
    assert!(left >= 0.0 && left + pins <= 680.0);
    assert!(rect(&window, "toolbar-address-bar")[2] >= theme::TOOLBAR_ADDRESS_MIN);
    window.set_viewport((1800.0, 640.0), 1.25);
    window.frame(1.0 / 120.0);
    assert_eq!(rect(&window, "horizontal-extension-pins")[2], wide);
}

/// The address field gives up its room before the active tab or the only pin leaves the strip.
#[test]
fn a_full_compact_toolbar_keeps_the_active_tab_and_a_pin_visible() {
    use elaris_core::settings::ToolbarItem::*;
    for tabs in [1, 12] {
        let mut state = AppState::new(Some("first.example"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(true);
        state.settings.hide_idle_downloads_button = false;
        state.edit_toolbar(|toolbar| {
            toolbar.start = vec![Back, Forward, Reload];
            toolbar.end = vec![
                Downloads, Bookmarks, Settings, History, Spaces, NewTab, Menu,
            ];
        });
        for i in 1..tabs {
            state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
        }
        let last = state.browser.tabs().last().unwrap().id();
        state.activate(last);
        let mut window = runtime(state, theme::WINDOW_MIN_SIZE.0);
        settle(&mut window);
        for pinned in [false, true] {
            if pinned {
                window.update(|state, _| state.set_toolbar_pin("a", "Extension a", true));
                settle(&mut window);
            }
            let inside = |key: &str, strip: &str| {
                let [left, _, width, _] = rect(&window, strip);
                let [x, _, w, _] = rect(&window, key);
                assert!(
                    w >= theme::ICON_BUTTON - 0.5 && x >= left - 0.5 && x + w <= left + width + 0.5,
                    "tabs={tabs} pinned={pinned} {key}: {x}+{w} in {left}+{width}"
                );
            };
            inside(&horizontal_tabs::key(last), horizontal_tabs::SCROLL);
            if pinned {
                inside("toolbar-pinned-extension-a", "horizontal-extension-pins");
            }
            let [x, _, w, _] = rect(&window, "toolbar-menu");
            assert!(x + w <= theme::WINDOW_MIN_SIZE.0 + 0.5, "menu {x}+{w}");
            assert!(rect(&window, "toolbar-address-bar")[2] > theme::ICON_BUTTON);
        }
    }
}

/// Leave one button’s worth of gaps and make up for window controls missing on this platform.
fn crowded_window(mut state: AppState) -> Runtime<AppState> {
    use elaris_core::settings::ToolbarItem::*;
    let tab = state.browser.active_tab().unwrap().id();
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    state.settings.hide_idle_downloads_button = false;
    state.edit_toolbar(|toolbar| {
        toolbar.start = vec![Back, Forward, Reload];
        toolbar.end = vec![
            Extensions, Downloads, Bookmarks, Settings, History, Spaces, Menu,
        ];
    });
    for i in 1..12 {
        state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
    }
    state.activate(tab);
    state.set_toolbar_pin("a", "Extension a", true);
    let mut window = runtime(state, theme::WINDOW_MIN_SIZE.0);
    let missing = ["minimize-window", "maximize-window", "close-window"]
        .iter()
        .filter(|key| window.presented(key).is_none())
        .count();
    let mut space = (missing + 1) as f32 * (theme::ICON_BUTTON + theme::NAV_GAP);
    #[cfg(target_os = "windows")]
    {
        space -= theme::CAPTION_WIDTH;
    }
    #[cfg(elaris_ui = "macos")]
    {
        let inset = theme::traffic_lights_origin().0 + theme::TrafficLights::current().width();
        window.set_titlebar_inset(inset);
        let gap = theme::HEADER_GROUP_GAP;
        space = ((space - inset) / gap).round() * gap;
    }
    window.update(|state, _| {
        state.edit_toolbar(|toolbar| {
            for area in [&mut toolbar.start, &mut toolbar.end] {
                for at in (1..area.len()).rev() {
                    if space <= 0.0 {
                        return;
                    }
                    area.insert(at, Spacer);
                    space -= theme::HEADER_GROUP_GAP;
                }
            }
        });
    });
    settle(&mut window);
    window
}

/// A field too narrow for every control keeps the URL and leaves zoom and translate to the menus.
#[test]
fn a_crowded_compact_address_field_keeps_its_url_and_controls_inside() {
    use elaris_core::permissions::PermissionKind;
    use elaris_core::settings::ToolbarItem::{NewTab, Spacer};
    let mut state = AppState::new(Some("https://example.org/"));
    state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    let tab = state.browser.active_tab().unwrap().id();
    state.change_page_zoom(tab, 10);
    state.browser.tab_mut(tab).unwrap().translation.offered = true;
    let mut window = crowded_window(state);
    let activity = ["Microphone in use", "Camera in use"];
    for (width, squeezed, used, roomy) in [
        (1600.0, false, 0, true),
        (theme::WINDOW_MIN_SIZE.0, false, 0, false),
        (theme::WINDOW_MIN_SIZE.0, true, 0, false),
        (theme::WINDOW_MIN_SIZE.0, true, 2, false),
    ] {
        window.set_viewport((width, 640.0), 1.0);
        window.update(|state, _| {
            if squeezed && !state.toolbar().contains(NewTab) {
                state.edit_toolbar(|toolbar| {
                    toolbar.end.splice(1..1, [Spacer, NewTab]);
                });
            }
            let tab = state.browser.tab_mut(tab).unwrap();
            tab.permissions_in_use[PermissionKind::Microphone.index()] = used > 0;
            tab.permissions_in_use[PermissionKind::Camera.index()] = used > 1;
        });
        // The zoom shows over the page first, then in the field.
        for _ in 0..3 {
            window.frame(theme::ZOOM_CHIP_SECONDS);
        }
        settle(&mut window);
        let [left, _, field, _] = rect(&window, "toolbar-address-bar");
        assert_eq!(field >= theme::TOOLBAR_ADDRESS_MIN, roomy, "{field}");
        for key in ["zoom-indicator", "translate-button"] {
            assert_eq!(window.presented(key).is_some(), roomy, "{key} at {width}");
        }
        // The strip's New Tab button makes room only while the toolbar has its own.
        assert_eq!(window.presented("new-tab").is_some(), !squeezed);
        if squeezed {
            let [x, _, w, _] = rect(&window, "toolbar-new-tab");
            assert!(x >= left + field && x + w <= width);
        }
        // The star leaves before the URL does.
        assert_eq!(
            window.presented("bookmark-star").is_some(),
            !squeezed,
            "field {field} at {width} with {used} active permissions"
        );
        let mut controls = vec!["site-controls"];
        if !squeezed {
            controls.push("bookmark-star");
        }
        if roomy {
            controls.extend(["translate-button", "zoom-indicator"]);
        }
        for key in controls {
            let [x, _, w, _] = rect(&window, key);
            assert!(
                x >= left && x + w <= left + field + 0.5,
                "{key} at {width}: {x}+{w} in {left}+{field}"
            );
        }
        let url = window
            .elements()
            .into_iter()
            .find(|element| {
                element.text.as_deref() == Some("example.org")
                    && element.rect[0] >= left
                    && element.rect[0] < left + field
            })
            .expect("the URL shows")
            .rect;
        let (room, right) = if squeezed {
            (theme::ICON, left + field)
        } else {
            (theme::ICON_BUTTON, rect(&window, "bookmark-star")[0])
        };
        assert!(url[2] >= room, "{url:?} at {width}, squeezed={squeezed}");
        assert!(url[0] + url[2] <= right + 0.5);
        let elements = window.elements();
        for label in &activity[..used] {
            let [x, _, w, _] = elements
                .iter()
                .find(|element| !element.exiting && element.label.as_deref() == Some(*label))
                .expect("the activity shows")
                .rect;
            assert!(
                x >= url[0] + url[2] - 0.5 && x + w <= left + field + 0.5,
                "{label}: {x}+{w} in {left}+{field}"
            );
        }
        let [x, _, w, _] = rect(&window, "toolbar-pinned-extension-a");
        let [pins, _, room, _] = rect(&window, "horizontal-extension-pins");
        assert!(x >= pins - 0.5 && x + w <= pins + room + 0.5);
        assert!(rect(&window, &horizontal_tabs::key(tab))[0] >= left + field);
    }
}

/// Active permissions and open popovers keep their place when the field is too narrow for
/// every action, even after it reaches its usual minimum width.
#[test]
fn a_crowded_container_field_keeps_the_url_and_activity_inside() {
    use elaris_core::permissions::PermissionKind;
    use elaris_core::settings::ToolbarItem::{NewTab, Spacer};
    const URL: &str = "https://example.org/";
    let root = tempfile::tempdir().unwrap();
    let _host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some(URL));
    state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    let profile = elaris_core::context::ProfileId::DEFAULT;
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.edit_container(profile, None);
    state.container_editor.as_mut().unwrap().copy_extensions = false;
    state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("Office");
    let mut tx = Tx::default();
    state.save_container(&mut tx);
    let id = state.containers_of(profile).unwrap()[0].id;
    state.open_in_container(profile, id, URL, &mut tx);
    let tab = state.browser.active_tab().unwrap().id();
    assert!(state.browser.tab(tab).unwrap().container().is_some());
    state.change_page_zoom(tab, 10);
    state.browser.tab_mut(tab).unwrap().translation.offered = true;
    let mut window = crowded_window(state);
    window.update(|state, _| {
        state.edit_toolbar(|toolbar| {
            toolbar.end.splice(1..1, [Spacer, NewTab]);
        });
    });
    let labels = ["Microphone in use", "Camera in use", "Location in use"];
    for (width, used, roomy, zoom_open) in [
        (theme::WINDOW_MIN_SIZE.0, 0, false, false),
        (theme::WINDOW_MIN_SIZE.0, 1, false, false),
        (theme::WINDOW_MIN_SIZE.0, 2, false, false),
        // Losing the strip's duplicate New Tab brings the field back to its usual minimum.
        (770.0, 2, false, false),
        (900.0, 3, false, false),
        (965.0, 3, true, false),
        (1600.0, 3, true, false),
        (770.0, 2, false, true),
    ] {
        window.set_viewport((width, 640.0), 1.0);
        window.update(|state, _| {
            if zoom_open {
                state.zoom_menu = Some((tab, crate::ui::ZoomAnchor::AddressBar));
            }
            let tab = state.browser.tab_mut(tab).unwrap();
            tab.permissions_in_use[PermissionKind::Microphone.index()] = used > 0;
            tab.permissions_in_use[PermissionKind::Camera.index()] = used > 1;
            tab.permissions_in_use[PermissionKind::Location.index()] = used > 2;
        });
        settle(&mut window);
        let [left, _, field, _] = rect(&window, "toolbar-address-bar");
        if width == 770.0 {
            assert!(
                window.presented("new-tab").is_none(),
                "field {field} at {width}"
            );
            assert!(window.presented("toolbar-new-tab").is_some());
            assert!((field - theme::TOOLBAR_ADDRESS_MIN).abs() <= theme::NAV_GAP);
        } else if width == 900.0 {
            assert!(field > theme::TOOLBAR_ADDRESS_MIN);
        }
        let right = left + field + 0.5;
        let elements = window.elements();
        let url = elements
            .iter()
            .find(|element| {
                !element.exiting
                    && element.text.as_deref() == Some("example.org")
                    && element.rect[0] >= left
                    && element.rect[0] < left + field
            })
            .expect("the URL shows")
            .rect;
        assert!(
            url[2] >= theme::ICON_BUTTON,
            "{url:?} with {used} at {width}"
        );
        assert!(url[0] + url[2] <= right);
        let [site, _, w, _] = rect(&window, "site-controls");
        assert!(site >= left && site + w <= url[0] + 0.5);
        let mut end = url[0] + url[2];
        for label in &labels[..used] {
            let [x, _, w, _] = elements
                .iter()
                .find(|element| !element.exiting && element.label.as_deref() == Some(*label))
                .expect("the activity shows")
                .rect;
            assert!(x >= end - 0.5 && x + w <= right, "{label} at {width}");
            end = x + w;
        }
        for (key, shown) in [
            ("translate-button", roomy),
            ("bookmark-star", roomy || used == 0),
            ("zoom-indicator", roomy || zoom_open),
        ] {
            assert_eq!(window.presented(key).is_some(), shown, "{key} at {width}");
            if shown {
                let [x, _, w, _] = rect(&window, key);
                assert!(x >= end - 0.5 && x + w <= right, "{key} at {width}");
                end = x + w;
            }
        }
        assert_eq!(window.presented("page-zoom-out").is_some(), zoom_open);
        assert!(rect(&window, &horizontal_tabs::key(tab))[0] >= left + field);
        // This container has no extension grants.
        assert!(window.presented("toolbar-pinned-extension-a").is_none());
    }
}

/// The zoom popover's button is not in a crowded field, so closing it focuses the page.
#[test]
fn closing_the_zoom_popover_beside_a_crowded_field_focuses_the_page() {
    for (width, focus) in [
        (theme::WINDOW_MIN_SIZE.0, crate::ui::VIEWPORT),
        (1600.0, "zoom-indicator"),
    ] {
        crate::profiles::ProfileShared::reset_test_windows();
        let mut state = AppState::new(Some("https://example.org/"));
        state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        let tab = state.browser.active_tab().unwrap().id();
        state.change_page_zoom(tab, 10);
        let mut window = crowded_window(state);
        window.set_viewport((width, 640.0), 1.0);
        window.set_full_keyboard_access(true);
        // The zoom's own notice expires first.
        for _ in 0..3 {
            window.frame(theme::ZOOM_CHIP_SECONDS);
        }
        assert!(window.state.zoom_chip.is_none());
        window.update(|state, tx| {
            state.zoom_menu = Some((tab, crate::ui::ZoomAnchor::Hud));
            tx.focus("page-zoom-out", true);
        });
        settle(&mut window);
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: Mods::default(),
        });
        settle(&mut window);
        assert!(window.state.zoom_menu.is_none());
        let focused = window.elements().into_iter().find(|el| el.focused);
        assert_eq!(focused.and_then(|el| el.key).as_deref(), Some(focus));
    }
}

#[test]
fn resizing_past_extension_pin_breakpoints_keeps_the_last_tab_visible() {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    for i in 0..18 {
        state
            .settings
            .pinned_extensions
            .set_pinned(&format!("pin-{i}"), "Extension", true);
    }
    state.shared.publish_settings(&state.settings);
    for i in 1..24 {
        state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
    }
    let last = state.browser.tabs().last().unwrap().id();
    state.activate(last);
    let mut window = runtime(state, 1800.0);
    settle(&mut window);
    for step in 0..=120 {
        let width = 1700.0 - step.min(120 - step) as f32 * 10.0;
        window.set_viewport((width, 640.0), 2.0);
        window.frame(1.0 / 120.0);
        let [left, _, w, _] = rect(&window, horizontal_tabs::SCROLL);
        let [x, _, tab, _] = rect(&window, &horizontal_tabs::key(last));
        assert!(
            x >= left - 0.5 && x + tab <= left + w + 0.5,
            "step {step}, width {width}: {x}+{tab} in {left}+{w}"
        );
    }
}

#[test]
fn a_loading_tab_keeps_the_title_width_it_learned_while_overflowing() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let first = state.browser.active_tab().unwrap().id();
    for i in 1..24 {
        state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
    }
    let mut window = runtime(state, 720.0);
    let key = horizontal_tabs::key(first);
    assert!(window.presented("tab-overflow").is_some());
    window.update(|state, _| {
        let tab = state.browser.tab_mut(first).unwrap();
        tab.loading = false;
        tab.title = "A very long page title that fills the whole tab".into();
    });
    settle(&mut window);
    assert_eq!(rect(&window, &key)[2], theme::HORIZONTAL_COMPACT_TAB);

    window.update(|state, _| {
        let tab = state.browser.tab_mut(first).unwrap();
        tab.loading = true;
        tab.title = "New".into();
    });
    window.set_viewport((5200.0, 640.0), 1.0);
    settle(&mut window);
    assert_eq!(rect(&window, &key)[2], theme::HORIZONTAL_TAB_ROOMY);
    window.update(|state, _| state.browser.tab_mut(first).unwrap().loading = false);
    settle(&mut window);
    assert_eq!(rect(&window, &key)[2], theme::HORIZONTAL_TAB_MIN);
}

#[test]
fn overflowing_split_groups_keep_the_audio_pane_and_focus_widths() {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_split_all_titles(false);
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("second.example").unwrap();
    let third = state.browser.open_tab("third.example").unwrap();
    let fourth = state.browser.open_tab("fourth.example").unwrap();
    for i in 4..32 {
        state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
    }
    for [left, right] in [[first, second], [third, fourth]] {
        state.browser.activate_tab(left);
        state.browser.place_split(right, 1);
    }
    state.browser.tab_mut(first).unwrap().muted = true;
    let mut window = runtime(state, 720.0);
    assert!(!window.state.settings.split_all_titles);
    assert_eq!(window.state.browser.splits().count(), 2);
    assert_eq!(window.state.browser.active_tab().map(Tab::id), Some(fourth));
    assert!(window.presented("tab-overflow").is_some());
    let width = |window: &Runtime<AppState>, id| rect(window, &horizontal_tabs::key(id))[2];
    assert_eq!(
        width(&window, first),
        crate::ui::split_tabs::folded_width(window.state.browser.tab(first).unwrap())
    );
    assert_eq!(width(&window, second), theme::HORIZONTAL_COMPACT_TAB);
    assert_eq!(width(&window, third), theme::SPLIT_FOLDED_PANE);
    assert_eq!(width(&window, fourth), theme::HORIZONTAL_COMPACT_TAB);
    window.update(|state, _| state.activate(third));
    settle(&mut window);
    assert_eq!(width(&window, third), theme::HORIZONTAL_COMPACT_TAB);
    assert_eq!(width(&window, fourth), theme::SPLIT_FOLDED_PANE);
}

fn check_overflow_badge(window: &Runtime<AppState>) {
    let [left, _, width, _] = rect(window, horizontal_tabs::SCROLL);
    let hidden = window
        .state
        .browser
        .shown_tabs()
        .iter()
        .filter(|tab| {
            let key = tab
                .folder()
                .filter(|&id| window.state.browser.folder(id).unwrap().collapsed)
                .map_or_else(
                    || horizontal_tabs::key(tab.id()),
                    |id| format!("folder-{}", id.raw()),
                );
            let [x, _, w, _] = window.presented(&key).unwrap().0;
            x < left - 0.5 || x + w > left + width + 0.5
        })
        .count();
    let badge = window
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("tab-overflow-count"))
        .unwrap();
    assert_eq!(badge.text, Some(format!("+{hidden}")));
}

#[test]
fn the_overflow_badge_tracks_a_split_switch_without_rebuilding_the_view_twice() {
    use elaris_ui::{Cx, El};
    use std::cell::Cell;

    thread_local! {
        static BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn counted(state: &AppState, cx: &mut Cx<AppState>) -> El {
        BUILDS.set(BUILDS.get() + 1);
        crate::ui::view(state, cx)
    }

    let mut state = super::screen_costs::screen("tabs-switch-40");
    state.set_tab_layout(TabLayout::Horizontal);
    let ids: Vec<_> = state.browser.shown_tabs().iter().map(Tab::id).collect();
    for &[left, right] in ids.as_chunks::<2>().0 {
        state.browser.activate_tab(left);
        state.browser.place_split(right, 1);
    }
    state.activate(ids[0]);
    let mut window = Runtime::new(state, counted, (820.0, 640.0), Env::new(false, 1.25));
    window.poll = Some(crate::app::poll);
    window.check_live_only(false);
    settle(&mut window);
    for next in [ids[7], ids[34], ids[0]] {
        BUILDS.set(0);
        window.update(|state, tx| {
            state.activate(next);
            tx.instant();
        });
        window.frame(1.0 / 144.0);
        assert_eq!(BUILDS.get(), 1);
        check_overflow_badge(&window);
        settle(&mut window);
    }
}

#[test]
fn the_overflow_count_and_menu_follow_a_collapsed_folder_during_scroll() {
    let mut state = super::screen_costs::screen("tabs-switch-40");
    state.set_tab_layout(TabLayout::Horizontal);
    let tabs: Vec<_> = state.browser.shown_tabs().iter().map(Tab::id).collect();
    let folder = state.browser.create_folder(&tabs[1..5], "Work").unwrap();
    state.toggle_folder(folder);
    state.activate(tabs[0]);
    let mut window = runtime(state, 760.0);
    window.check_live_only(false);
    settle(&mut window);
    let [x, y] = center(rect(&window, horizontal_tabs::SCROLL));
    let before = window.stats.rebuilds;
    for step in 0..=10 {
        if step != 0 {
            window.wheel_event(
                elaris_ui::WheelEvent::new(-35.0, 0.0)
                    .at(x, y)
                    .precise(true),
            );
            window.frame(1.0 / 120.0);
        }
        check_overflow_badge(&window);
    }
    assert_eq!(window.stats.rebuilds, before);
    click(&mut window, "tab-overflow");
    click(&mut window, "tab-overflow-item2");
    assert_eq!(
        window.state.browser.active_tab().map(Tab::id),
        Some(tabs[1])
    );
}

#[test]
fn tabs_share_the_strip_down_to_square_icons_before_overflow() {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 640.0);
    // Native window controls leave different amounts of room on each platform.
    // Measure the strip's available room before adding tabs, rather than assuming
    // a titlebar without Linux window controls.
    let [_, _, scroll_width, _] = rect(&window, horizontal_tabs::SCROLL);
    let [_, _, drag_width, _] = rect(&window, "horizontal-window-drag");
    let [_, _, regular_width, _] = rect(&window, "horizontal-regular");
    let available = scroll_width + drag_width - theme::ROW_PADDING;
    let section_chrome = scroll_width - regular_width;
    let last_fitting = (2..=20)
        .rev()
        .find(|&count| {
            section_chrome
                + count as f32 * theme::HORIZONTAL_COMPACT_TAB
                + (count - 1) as f32 * theme::TAB_GAP
                <= available + 0.5
        })
        .expect("several square tabs fit");
    assert!(last_fitting < 20, "the test also needs to reach overflow");
    for count in 2..=20 {
        window.update(|state, _| {
            state
                .browser
                .open_tab(&format!("tab-{count}.example"))
                .unwrap();
        });
        settle(&mut window);
        let [left, _, width, _] = rect(&window, horizontal_tabs::SCROLL);
        let overflow = window.presented("tab-overflow").is_some();
        assert_eq!(overflow, count > last_fitting, "{count} tabs at 640px");
        for tab in window.state.browser.tabs() {
            let [x, _, w, h] = rect(&window, &horizontal_tabs::key(tab.id()));
            assert!(w >= h - 0.5, "{count}: {w} x {h}");
            if !overflow {
                assert!(
                    x >= left - 0.5 && x + w <= left + width + 0.5,
                    "{count}: {x} + {w} in {left} + {width}"
                );
            } else {
                assert_eq!(w, h);
            }
        }
        if count == last_fitting {
            let id = window.state.browser.tabs()[0].id();
            let tile = rect(&window, &horizontal_tabs::key(id));
            let [x, y] = center(tile);
            window.pointer_move(x, y);
            settle(&mut window);
            assert_eq!(rect(&window, &horizontal_tabs::key(id)), tile);
            assert!(window.presented("tab-overflow").is_none());
            window.update(|state, tx| state.start_tab_rename(id, tx));
            settle(&mut window);
            assert!(window.presented("tab-name-card").is_some());
            window.update(|state, _| state.cancel_tab_rename());
        }
    }
}

#[test]
fn tabs_compress_before_overflow_and_the_strip_does_not_scroll() {
    let mut state = AppState::new(Some("one.example"));
    for index in 0..5 {
        state
            .browser
            .open_tab(&format!(
                "a-long-title-for-tab-{index}-that-needs-room.example"
            ))
            .unwrap();
    }
    state.set_tab_layout(TabLayout::Horizontal);
    let window = runtime(state, 960.0);
    let widths: Vec<_> = window
        .state
        .browser
        .tabs()
        .iter()
        .map(|tab| rect(&window, &horizontal_tabs::key(tab.id()))[2])
        .collect();
    assert!(
        widths
            .iter()
            .all(|width| *width > theme::HORIZONTAL_TAB_MIN)
    );
    assert!(
        widths
            .iter()
            .any(|width| *width < theme::HORIZONTAL_TAB_MAX)
    );
    assert!(window.presented("tab-overflow").is_none());
    assert_eq!(window.state.tab_drag.scroll_live().get(), [0.0, 0.0]);
}

/// A horizontal window with a finished tab for each title, the first one active.
fn titled_window(titles: &[&str], width: f32) -> (Runtime<AppState>, Vec<TabId>) {
    let mut state = AppState::new(Some("first.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    for index in 1..titles.len() {
        state
            .browser
            .open_tab(&format!("tab-{index}.example"))
            .unwrap();
    }
    let ids: Vec<_> = state.browser.tabs().iter().map(Tab::id).collect();
    for (&id, &title) in ids.iter().zip(titles) {
        let tab = state.browser.tab_mut(id).unwrap();
        tab.title = title.into();
        tab.loading = false;
    }
    state.activate(ids[0]);
    let mut window = runtime(state, width);
    settle(&mut window);
    (window, ids)
}

#[test]
fn a_tab_dragged_out_of_the_window_leaves_no_gap_until_it_returns() {
    check_horizontal_drag_return(None);
    check_horizontal_drag_return(Some(AppState::new(None).window_id));
}

fn check_horizontal_drag_return(destination: Option<u64>) {
    let (mut window, tabs) = titled_window(&["Same width"; 3], 960.0);
    let shown = |window: &Runtime<AppState>, id| {
        window
            .presented(&horizontal_tabs::key(id))
            .map(|(rect, _)| rect)
    };
    let settle = |window: &mut Runtime<AppState>| {
        for _ in 0..90 {
            window.frame(1.0 / 60.0);
        }
    };
    settle(&mut window);
    let [middle, last] = [1, 2].map(|index| shown(&window, tabs[index]).unwrap());
    let new_tab = rect(&window, "new-tab")[0];
    let [x, y] = center(middle);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move(x + 20.0, y);
    window.frame(1.0 / 60.0);
    assert!(window.state.tab_drag.is_dragging());

    if let Some(id) = destination {
        // A headless pointer has no desktop coordinates. Supply the hit and poll once
        // so the native button state cannot expire the simulated hover on macOS.
        window.poll = None;
        assert!(cross_window_drag::track(
            &window.state,
            tabs[1],
            false,
            Some((id, [x, y])),
            false
        ));
        window.update_if(cross_window_drag::poll);
    } else {
        window.pointer_move(x + 20.0, -1.0);
    }
    settle(&mut window);
    assert!(window.state.tab_drag.is_dragging());
    assert!((shown(&window, tabs[2]).unwrap()[0] - middle[0]).abs() < 0.5);
    let closed = new_tab - rect(&window, "new-tab")[0];
    assert!(
        (closed - middle[2] - theme::TAB_GAP).abs() < 0.5,
        "the strip closed by {closed}px for a {}px tab",
        middle[2]
    );

    // The last tab now occupies the middle slot. Return before its midpoint.
    window.pointer_move(x - 20.0, y);
    window.frame(1.0 / 60.0);
    assert!(!cross_window_drag::shows_elsewhere(window.state.window_id));
    window.poll = Some(crate::app::poll);
    settle(&mut window);
    assert!(window.state.tab_drag.is_dragging());
    assert!((shown(&window, tabs[2]).unwrap()[0] - last[0]).abs() < 0.5);
    window.pointer_up(x - 20.0, y);
    settle(&mut window);
    assert!(!window.state.tab_drag.is_dragging());
    let order: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(order, tabs);
    assert!((shown(&window, tabs[1]).unwrap()[2] - middle[2]).abs() < 0.5);
}

#[test]
fn releasing_a_horizontal_tab_just_past_the_right_window_edge_keeps_its_place() {
    let width = 960.0;
    let (mut window, tabs) = titled_window(&["Same width"; 3], width);
    let [x, y] = center(rect(&window, &horizontal_tabs::key(tabs[1])));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.0);
    window.pointer_move(width + 1.0, y);
    window.frame(1.0 / 60.0);
    assert!(window.state.tab_drag.is_dragging());

    window.pointer_up(width + 1.0, y);
    settle(&mut window);
    assert!(!window.state.tab_drag.is_dragging());
    let order: Vec<_> = window.state.browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(order, tabs);
}

fn tab_widths(window: &Runtime<AppState>) -> Vec<f32> {
    let tabs = window.state.browser.tabs();
    tabs.iter()
        .map(|tab| rect(window, &horizontal_tabs::key(tab.id()))[2])
        .collect()
}

const LONG_TITLE: &str = "How to repair a wooden garden bench at home, step by step - Example";

#[test]
fn long_titles_use_free_room_up_to_a_limit_and_leave_some_to_drag_the_window() {
    let search = "garden benches - Example Search";
    let (window, _) = titled_window(&["Me", search, LONG_TITLE], 1600.0);
    let widths = tab_widths(&window);
    assert_eq!(widths[0], theme::HORIZONTAL_TAB_MIN);
    assert!(widths[1] > theme::HORIZONTAL_TAB_MAX, "{widths:?}");
    assert_eq!(widths[2], theme::HORIZONTAL_TAB_ROOMY);

    let mut last = theme::HORIZONTAL_TAB_ROOMY;
    for count in 1..=30 {
        let (window, _) = titled_window(&vec![LONG_TITLE; count], 1280.0);
        let width = tab_widths(&window)[0];
        assert!(width <= last, "{count} tabs: {width} after {last}");
        last = width;
        if width > theme::HORIZONTAL_TAB_MAX {
            let empty = rect(&window, "horizontal-window-drag")[2];
            assert!(
                empty >= theme::HORIZONTAL_DRAG_ROOM - 0.5,
                "{count} tabs leave {empty}"
            );
        }
    }
    assert!(last < theme::HORIZONTAL_TAB_MIN);
}

#[test]
fn short_titles_stay_whole_while_long_ones_give_way() {
    let mut titles = vec![LONG_TITLE; 8];
    titles.insert(0, "Weather");
    let (mut window, _) = titled_window(&titles, 5200.0);
    let whole = tab_widths(&window)[0];
    assert!(whole > theme::HORIZONTAL_TAB_MIN);
    window.set_viewport((1500.0, 640.0), 1.0);
    settle(&mut window);
    let widths = tab_widths(&window);
    assert_eq!(widths[0], whole);
    assert!(widths[1] < theme::HORIZONTAL_TAB_MAX, "{widths:?}");
}

#[test]
fn the_next_close_button_lands_under_the_pointer_until_it_leaves_the_strip() {
    let titles = [
        "News",
        LONG_TITLE,
        "garden benches - Example Search",
        "Example Mail Inbox",
        LONG_TITLE,
        "Weather",
        LONG_TITLE,
    ];
    for width in [900.0, 1300.0, 5200.0] {
        let (mut window, ids) = titled_window(&titles, width);
        let close = |id: TabId| format!("close-{}", id.raw());
        let [x, y] = center(rect(&window, &close(ids[1])));
        window.pointer_move(x, y);
        settle(&mut window);
        for &id in &ids[1..=4] {
            let [left, _] = center(rect(&window, &close(id)));
            assert!((left - x).abs() < 0.5, "{width}: {id:?} at {left}, {x}");
            window.pointer_down(x, y);
            window.pointer_up(x, y);
            settle(&mut window);
            assert!(window.state.browser.tab(id).is_none());
        }
        window.pointer_move(x, 400.0);
        settle(&mut window);
        let (fresh, _) = titled_window(&["News", "Weather", LONG_TITLE], width);
        assert_eq!(tab_widths(&window), tab_widths(&fresh), "{width}");
    }
}

#[test]
fn closing_a_split_anchor_targets_the_tab_that_moves_into_its_place() {
    for chip in [false, true] {
        let titles = [LONG_TITLE, "Me", "Garden bench projects", "Go"];
        let (mut window, ids) = titled_window(&titles, 1600.0);
        window.update(|state, _| {
            state.set_split_all_titles(true);
            if chip {
                state.browser.create_folder(&ids[1..2], "Home").unwrap();
            }
            state.place_split_tab(ids[3], 1);
        });
        settle(&mut window);
        assert_eq!(tab_widths(&window), [320.0, 96.0, 222.0, 96.0]);
        let close = |id: TabId| format!("close-{}", id.raw());
        let [x, y] = center(rect(&window, &close(ids[0])));
        assert!(rect(&window, &close(ids[3]))[0] < rect(&window, &close(ids[1]))[0]);
        click(&mut window, &close(ids[0]));
        assert!(window.state.browser.tab(ids[0]).is_none());
        assert!(window.state.browser.splits().next().is_none());
        if chip {
            assert_eq!(tab_widths(&window), [96.0, 222.0, 96.0]);
            continue;
        }
        assert_eq!(tab_widths(&window), [320.0, 222.0, 96.0]);
        let [next_x, next_y] = center(rect(&window, &close(ids[1])));
        assert!((next_x - x).abs() <= theme::SPLIT_INSET + 0.5);
        assert_eq!(next_y, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        assert!(window.state.browser.tab(ids[1]).is_none());
        assert!(window.state.browser.tab(ids[2]).is_some());
        assert!(window.state.browser.tab(ids[3]).is_some());
    }
}

#[test]
fn closing_a_reversed_split_anchor_does_not_transfer_width_past_a_chip() {
    let titles = [LONG_TITLE, "Me", "Go", "Garden benches - Example Search!"];
    let (mut window, ids) = titled_window(&titles, 1600.0);
    window.update(|state, _| {
        state.set_split_all_titles(true);
        state.browser.create_folder(&ids[1..2], LONG_TITLE).unwrap();
        state.place_split_tab(ids[3], 0);
    });
    settle(&mut window);
    assert_eq!(tab_widths(&window), [320.0, 96.0, 96.0, 298.0]);
    let close = |id: TabId| format!("close-{}", id.raw());
    let [x, y] = center(rect(&window, &close(ids[0])));
    assert!(rect(&window, &close(ids[3]))[0] < x);
    click(&mut window, &close(ids[0]));
    assert!(window.state.browser.tab(ids[0]).is_none());
    assert_eq!(tab_widths(&window), [96.0, 96.0, 298.0]);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(window.state.browser.tabs().len(), 3);
}

#[test]
fn closing_out_of_a_folder_targets_the_next_tab_unless_a_chip_intervenes() {
    for chip in [false, true] {
        let titles = ["News", LONG_TITLE, "Me", "Garden bench projects"];
        let (mut window, ids) = titled_window(&titles, 1600.0);
        window.update(|state, _| {
            state.browser.create_folder(&ids[..2], "Work").unwrap();
            if chip {
                state.browser.create_folder(&ids[2..3], "Home").unwrap();
            }
        });
        settle(&mut window);
        assert_eq!(tab_widths(&window)[1..], [320.0, 96.0, 222.0]);
        let close = |id: TabId| format!("close-{}", id.raw());
        let [x, y] = center(rect(&window, &close(ids[1])));
        click(&mut window, &close(ids[1]));
        assert!(window.state.browser.tab(ids[1]).is_none());
        if chip {
            assert_eq!(tab_widths(&window)[1], theme::HORIZONTAL_TAB_MIN);
            continue;
        }
        assert_eq!(center(rect(&window, &close(ids[2]))), [x, y]);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        assert!(window.state.browser.tab(ids[2]).is_none());
        assert!(window.state.browser.tab(ids[3]).is_some());
    }
}

#[test]
fn held_widths_regrow_smoothly_or_at_once_under_reduced_motion() {
    for reduced in [false, true] {
        let (mut window, ids) = titled_window(&[LONG_TITLE; 8], 1300.0);
        window.update(|state, _| state.set_reduce_motion(reduced));
        let [x, y] = center(rect(&window, &format!("close-{}", ids[1].raw())));
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        let shown = |window: &Runtime<AppState>| {
            let (rect, _) = window.presented(&horizontal_tabs::key(ids[0])).unwrap();
            rect[2]
        };
        let held = shown(&window);
        window.pointer_move(x, 400.0);
        window.frame(1.0 / 120.0);
        window.frame(1.0 / 120.0);
        let early = shown(&window);
        settle(&mut window);
        let regrown = shown(&window);
        assert!(regrown > held + 1.0, "{held} to {regrown}");
        if reduced {
            assert_eq!(early, regrown);
        } else {
            assert!(early < regrown - 1.0, "{held}, {early}, {regrown}");
        }
    }
}

#[test]
fn a_last_tab_that_stays_open_when_closed_keeps_the_held_widths() {
    let (mut window, ids) = titled_window(&[LONG_TITLE; 9], 1300.0);
    window.update(|state, _| {
        state
            .browser
            .move_tab_to(ids[8], TabSection::Pinned, 0)
            .unwrap();
    });
    settle(&mut window);
    let width = |window: &Runtime<AppState>| rect(window, &horizontal_tabs::key(ids[0]))[2];
    let held = width(&window);
    let [x, y] = center(rect(&window, &format!("close-{}", ids[1].raw())));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(width(&window), held);

    let [x, y] = center(rect(&window, &horizontal_tabs::key(ids[8])));
    window.pointer_move(x, y);
    window.button_down(x, y, elaris_ui::PointerButton::Middle);
    window.button_up(x, y, elaris_ui::PointerButton::Middle);
    settle(&mut window);
    assert!(window.state.browser.tab(ids[8]).is_some());
    assert_eq!(width(&window), held);
    window.pointer_move(x, 400.0);
    settle(&mut window);
    assert!(width(&window) > held);
}

#[test]
fn held_wide_tabs_leave_room_to_drag_after_a_resize() {
    let (mut window, ids) = titled_window(&[LONG_TITLE; 3], 1600.0);
    click(&mut window, &format!("close-{}", ids[0].raw()));
    assert_eq!(tab_widths(&window), [320.0; 2]);

    // Leave 660px for the two tabs, accounting for platform window controls.
    let drag = rect(&window, "horizontal-window-drag")[2];
    let width = 1600.0 - drag + theme::ROW_PADDING + 20.0;
    window.set_viewport((width, 640.0), 1.0);
    settle(&mut window);
    assert!(rect(&window, "horizontal-window-drag")[2] >= theme::HORIZONTAL_DRAG_ROOM - 0.5);
    let (fresh, _) = titled_window(&[LONG_TITLE; 2], width);
    assert_eq!(tab_widths(&window), tab_widths(&fresh));
}

#[test]
fn resizing_through_overflow_releases_held_widths() {
    let (mut window, ids) = titled_window(&[LONG_TITLE; 16], 1800.0);
    let held = tab_widths(&window)[0];
    click(&mut window, &format!("close-{}", ids[0].raw()));
    assert_eq!(tab_widths(&window), [held; 15]);
    window.set_viewport((480.0, 640.0), 1.0);
    settle(&mut window);
    assert!(window.presented("tab-overflow").is_some());
    window.set_viewport((1800.0, 640.0), 1.0);
    settle(&mut window);
    assert!(tab_widths(&window)[0] > held);
}

#[test]
fn a_new_tab_or_a_narrower_window_lets_go_of_held_widths() {
    let close_second = || {
        let (mut window, ids) = titled_window(&[LONG_TITLE; 8], 1300.0);
        let [x, y] = center(rect(&window, &format!("close-{}", ids[1].raw())));
        let before = tab_widths(&window)[0];
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        assert_eq!(tab_widths(&window), vec![before; 7]);
        window
    };
    let mut window = close_second();
    window.set_viewport((700.0, 640.0), 1.0);
    settle(&mut window);
    let (fresh, _) = titled_window(&[LONG_TITLE; 7], 700.0);
    assert_eq!(tab_widths(&window), tab_widths(&fresh));

    let mut window = close_second();
    window.update(|state, _| {
        let id = state.browser.open_tab("new.example").unwrap();
        let tab = state.browser.tab_mut(id).unwrap();
        tab.title = "New".into();
        tab.loading = false;
    });
    settle(&mut window);
    let mut titles = vec![LONG_TITLE; 7];
    titles.push("New");
    let (fresh, _) = titled_window(&titles, 1300.0);
    assert_eq!(tab_widths(&window), tab_widths(&fresh));
}

#[test]
fn url_bar_edits_in_place_and_anchors_results_below_the_toolbar() {
    let mut state = AppState::new(Some("one.example"));
    let id = state.browser.active_tab().unwrap().id();
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    let bar = rect(&window, "toolbar-address-bar");
    let launcher = rect(&window, "omnibox-launcher");
    let site = rect(&window, "site-controls");
    assert!(site[0] + site[2] <= launcher[0]);
    let [x, y] = center(launcher);
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.frame(0.05);
    let pressed_launcher = rect(&window, "omnibox-launcher");
    assert_eq!(
        pressed_launcher, launcher,
        "the toolbar field must not sink"
    );
    assert_eq!(rect(&window, "toolbar-address-bar"), bar);
    window.pointer_up(x, y);
    window.frame(1.0 / 60.0);
    assert!(window.state.omnibox.open);
    assert_eq!(window.state.omnibox.input.text, "https://one.example");
    window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));

    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("example.org".into()),
        mods: Mods::default(),
    });
    window.frame(1.0 / 60.0);
    settle(&mut window);
    assert_eq!(window.state.omnibox.input.text, "example.org");
    let results = rect(&window, "address-suggestions");
    assert_eq!([results[0], results[2]], [bar[0], bar[2]]);
    // The suggestions hang flush from the borderless field.
    assert_eq!(results[1], bar[1] + bar[3]);
    let first_result = rect(&window, "omnibox-result-0");
    assert_eq!(first_result[0] - results[0], first_result[1] - results[1]);
    assert!(window.presented("omnibox-panel").is_none());

    assert!(window.presented("site-controls").is_none());
    assert!(window.presented("search-engine-button").is_none());
    let editor = rect(&window, "omnibox-input");
    let icon = rect(&window, "address-leading-icon");
    assert_eq!(icon[0], bar[0] + theme::TOOLBAR_EDIT_PADDING);
    assert_eq!(editor[0], icon[0] + theme::ICON + theme::ROW_GAP);
    assert_eq!(window.state.omnibox.input.text, "example.org");
    window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));

    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: Mods::default(),
    });
    window.frame(1.0 / 60.0);
    assert!(!window.state.omnibox.open);
    assert_eq!(window.state.browser.active_tab().unwrap().id(), id);
    assert_eq!(active_url(&window.state), "https://example.org");
    assert!(window.presented("site-controls").is_some());
}

#[test]
fn compact_tabs_fold_the_toolbar_into_the_tab_strip() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    let runtime = runtime(state, 1000.0);
    assert!(runtime.presented("horizontal-navigation").is_none());
    let strip = rect(&runtime, "horizontal-tab-strip");
    let address = rect(&runtime, "toolbar-address-bar");
    assert!(address[1] >= strip[1] && address[1] + address[3] <= strip[1] + strip[3]);
    // The address bar leads at its full width, and the tabs follow it.
    assert_eq!(address[2], theme::COMPACT_ADDRESS_WIDTH);
    assert!(address[0] + address[2] <= rect(&runtime, "horizontal-tab-sections")[0]);
    assert_eq!(
        crate::ui::viewport::page_origin(&runtime.state)[1],
        theme::HORIZONTAL_STRIP_HEIGHT
    );
    let page = rect(&runtime, "page-layout");
    assert_eq!(page[1], strip[1] + strip[3]);
    assert_eq!(page[0], theme::HORIZONTAL_VIEWPORT_INSET);
    assert_eq!(page[1] + page[3], 640.0 - theme::HORIZONTAL_VIEWPORT_INSET);
}

fn click(runtime: &mut Runtime<AppState>, key: &str) {
    let [x, y] = center(rect(runtime, key));
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    settle(runtime);
}

#[test]
fn horizontal_bookmarks_bar_toggles_from_chrome_and_keyboard() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    let before = rect(&window, "page-layout")[1];
    assert!(window.presented("bookmarks-bar").is_none());
    let toggle = |window: &mut Runtime<AppState>| {
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Command('b'),
            mods: Mods {
                cmd: true,
                alt: true,
                shift: true,
                ..Mods::default()
            },
        });
        settle(window);
    };
    for (key, label) in [
        ("horizontal-tab-strip", "Always Show"),
        ("bookmarks-bar", "Always Hide"),
    ] {
        let [x, y] = center(rect(&window, key));
        window.secondary_down(x, y);
        window.secondary_up(x, y);
        settle(&mut window);
        crate::ui::components::menu::open_submenu(
            &mut window,
            "sidebar-context-menu",
            "Show Bookmarks Bar",
        );
        settle(&mut window);
        let item = window
            .elements()
            .into_iter()
            .find(|item| item.role == "menuitemcheckbox" && item.label.as_deref() == Some(label))
            .expect(label);
        click(&mut window, &item.key.unwrap());
        if key == "horizontal-tab-strip" {
            let bar = rect(&window, "bookmarks-bar");
            assert_eq!(bar[3], theme::BOOKMARKS_BAR_HEIGHT);
            assert_eq!(rect(&window, "page-layout")[1], bar[1] + bar[3]);
            assert_eq!(
                crate::ui::viewport::page_origin(&window.state)[1],
                rect(&window, "page-layout")[1]
            );
        }
    }
    assert!(window.presented("bookmarks-bar").is_none());
    assert_eq!(rect(&window, "page-layout")[1], before);
    window.update(|state, _| {
        state.set_compact_tabs(true);
        state.bookmark_active_tab();
        state.close_bookmark_editor();
    });
    toggle(&mut window);
    let id = window.state.bookmarks().bar()[0].id;
    assert!(
        window
            .presented(&format!("bookmark-{}", id.get()))
            .is_some()
    );
    toggle(&mut window);
    assert!(window.presented("bookmarks-bar").is_none());
    window.update(|state, _| state.set_tab_layout(TabLayout::Vertical));
    toggle(&mut window);
    assert_eq!(window.state.settings.bookmarks_bar, BookmarksBar::Hidden);
}

#[test]
fn new_tab_only_bookmarks_bar_follows_selection_and_navigation() {
    let mut state = AppState::new(Some("elaris://settings/layout"));
    state.set_tab_layout(TabLayout::Horizontal);
    let settings = state.browser.active_tab().unwrap().id();
    let mut window = runtime(state, 960.0);
    window.update(|_, tx| tx.scroll_into_view("setting-bookmarks-bar"));
    settle(&mut window);
    let [x, y] = center(
        window
            .presented("setting-bookmarks-bar/segment1")
            .unwrap()
            .0,
    );
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    assert_eq!(window.state.settings.bookmarks_bar, BookmarksBar::NewTab);
    assert!(window.presented("bookmarks-bar").is_none());
    let without_bar = rect(&window, "page-layout")[1];

    window.update(crate::app::new_tab);
    settle(&mut window);
    let new_tab = window.state.browser.active_tab().unwrap().id();
    for (tab, visible) in [(new_tab, true), (settings, false), (new_tab, true)] {
        window.update(|state, _| state.browser.activate_tab(tab));
        settle(&mut window);
        assert_eq!(window.presented("bookmarks-bar").is_some(), visible);
        assert!(window.state.bookmarks.open_folders.is_empty());
        assert_eq!(
            crate::ui::viewport::page_origin(&window.state)[1],
            rect(&window, "page-layout")[1]
        );
        if visible {
            click(&mut window, "bookmarks-bar-all");
            assert!(!window.state.bookmarks.open_folders.is_empty());
        }
    }
    window.update(|state, _| {
        state
            .browser
            .navigate(new_tab, "https://example.org/")
            .unwrap()
    });
    settle(&mut window);
    assert!(window.presented("bookmarks-bar").is_none());
    assert!(window.state.bookmarks.open_folders.is_empty());
    assert_eq!(rect(&window, "page-layout")[1], without_bar);
    assert_eq!(window.state.settings.bookmarks_bar, BookmarksBar::NewTab);
}

#[test]
fn native_bookmarks_bar_menu_can_limit_the_bar_to_new_tabs() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.toggle_bookmarks_bar();
    let id = state
        .bookmarks()
        .add_link(
            elaris_core::bookmarks::BookmarkId::BAR,
            "Docs",
            "https://docs.example/",
            0,
        )
        .unwrap();
    let mut window = runtime(state, 960.0);
    window.poll = None;
    window.update(|state, _| {
        state.open_context_menu(None, elaris_ui::PointerPress { x: 380.0, y: 15.0 });
    });
    let menu = crate::ui::components::menu::queued_native(&mut window);
    window.poll = Some(crate::app::poll);
    window.update(|state, tx| menu.answer(state, Some("Only Show on New Tab Page"), tx));
    settle(&mut window);
    assert_eq!(window.state.settings.bookmarks_bar, BookmarksBar::NewTab);
    assert!(window.presented("bookmarks-bar").is_none());
    window.update(crate::app::new_tab);
    settle(&mut window);
    assert!(window.presented("bookmarks-bar").is_some());
    assert!(window.state.omnibox.open);
    click(&mut window, &format!("bookmark-{}", id.get()));
    assert_eq!(active_url(&window.state), "https://docs.example/");
    assert!(!window.state.omnibox.open);
    assert!(window.presented("bookmarks-bar").is_none());
}

#[test]
fn all_bookmarks_keeps_imports_off_the_row_and_moves_items_without_copying() {
    use elaris_bookmark_import::{Import, Node, merge};
    use elaris_core::bookmarks::BookmarkId;

    fn choose(window: &mut Runtime<AppState>, label: &str) {
        let key = window
            .elements()
            .into_iter()
            .find(|item| {
                !item.exiting && item.role == "menuitem" && item.label.as_deref() == Some(label)
            })
            .and_then(|item| item.key)
            .expect(label);
        click(window, &key);
    }

    let mut state = AppState::new(Some("https://example.com/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.toggle_bookmarks_bar();
    let data = Import {
        bar: vec![Node {
            title: "Imported link".into(),
            url: Some("https://import.example/".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    state
        .change_bookmarks(|tree| merge(tree, data, "Chrome", 1))
        .unwrap();
    let imported = state.bookmarks().roots()[1].children()[0].id;
    let mut window = runtime(state, 960.0);
    let all = rect(&window, "bookmarks-bar-all");
    assert!(all[0] + all[2] >= 950.0);
    assert!(window.state.bookmarks().bar().is_empty());
    assert!(
        window
            .presented(&format!("bookmark-{}", imported.get()))
            .is_none()
    );
    click(&mut window, "bookmarks-bar-all");
    let panel = rect(
        &window,
        &format!("bookmark-folder-{}-menu", BookmarkId::OTHER.get()),
    );
    assert_eq!(panel[2], theme::BOOKMARKS_BAR_MENU_WIDTH);
    assert_eq!(panel[0] + panel[2], all[0] + all[2]);
    choose(&mut window, "Imported from Chrome");
    choose(&mut window, "Imported link");
    assert!(window.state.bookmarks.open_folders.is_empty());
    assert_eq!(active_url(&window.state), "https://import.example/");

    click(&mut window, "bookmarks-bar-all");
    choose(&mut window, "Imported from Chrome");
    choose(&mut window, "Manage This Folder");
    assert_eq!(window.state.bookmarks.page.folder, imported);
    click(
        &mut window,
        &format!("bookmarks-folder-{}", BookmarkId::OTHER.get()),
    );
    click(&mut window, &format!("bookmarks-more-{}", imported.get()));
    choose(&mut window, "Move to Bookmarks Bar");
    assert_eq!(window.state.bookmarks().bar()[0].id, imported);
    let key = format!("bookmark-{}", imported.get());
    let [x, y] = center(rect(&window, &key));
    window.secondary_down(x, y);
    window.secondary_up(x, y);
    settle(&mut window);
    choose(&mut window, "Move to Other Bookmarks");
    assert!(window.presented(&key).is_none());
    let tree = window.state.bookmarks();
    assert_eq!(tree.parent(imported), Some((BookmarkId::OTHER, 0)));
    assert_eq!(
        tree.get(imported).unwrap().children()[0].label(),
        "Imported link"
    );
}

#[test]
fn horizontal_address_controls_have_even_insets_and_stay_aligned_on_focus() {
    let mut state = AppState::new(Some("https://example.org"));
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    let [x, y, w, h] = rect(&window, "toolbar-address-bar");
    let site = rect(&window, "site-controls");
    let star = rect(&window, "bookmark-star");
    let inset = (h - theme::CLOSE_BUTTON) / 2.0;
    assert_eq!(
        site,
        [
            x + inset,
            y + inset,
            theme::CLOSE_BUTTON,
            theme::CLOSE_BUTTON
        ]
    );
    assert_eq!(star, [x + w - inset - site[2], site[1], site[2], site[3]]);
    let text = rect(&window, "omnibox-launcher")[0];
    assert_eq!(text, site[0] + site[2] + 6.0);
    click(&mut window, "toolbar-address-bar");
    assert_eq!(
        rect(&window, "address-leading-icon")[1] + theme::ICON / 2.0,
        y + h / 2.0
    );
    assert_eq!(rect(&window, "omnibox-input")[0], text);
}

#[test]
fn empty_window_and_new_tab_share_the_blank_internal_page() {
    let mut state = AppState::new(None);
    state.set_tab_layout(TabLayout::Horizontal);
    let mut window = runtime(state, 960.0);
    assert!(window.state.browser.tabs().is_empty());
    for count in 0..=1 {
        if count == 1 {
            window.update(crate::app::new_tab);
            settle(&mut window);
            window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
        }
        assert_eq!(window.state.browser.tabs().len(), count);
        assert_eq!(rect(&window, "new-tab-page"), rect(&window, "viewport"));
        for key in ["ui-only-mode", "page-pixels-surface", "page-native-surface"] {
            assert!(window.presented(key).is_none(), "{key} with {count} tabs");
        }
    }
}

#[test]
fn horizontal_new_tab_takes_input_without_a_second_click() {
    let profile = crate::profiles::ProfileShared::detached();
    profile.publish_settings(&elaris_core::settings::Settings {
        tab_layout: TabLayout::Horizontal,
        ..Default::default()
    });
    let mut window = runtime(AppState::new_in(&profile, None), 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    for action in ["startup", "new-tab", "toolbar-address-bar"] {
        if action != "startup" {
            click(&mut window, action);
        }
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input"), "{action}"));
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Text("hello".into()),
            mods: Mods::default(),
        });
        window.frame(0.016);
        assert_eq!(window.state.omnibox.input.text, "hello", "{action}");
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Escape,
            mods: Mods::default(),
        });
        settle(&mut window);
    }
}

#[test]
fn horizontal_address_accepts_typing_before_pointer_release() {
    for compact in [false, true] {
        let mut state = AppState::new(Some("https://example.org"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        let mut window = runtime(state, 960.0);
        let [x, y] = center(rect(&window, "toolbar-address-bar"));
        window.pointer_move(x, y);
        window.pointer_down(x, y);
        window.frame(0.0);
        window.key(elaris_ui::KeyEvent {
            key: elaris_ui::Key::Text("a".into()),
            mods: Mods::default(),
        });
        window.frame(0.0);
        assert_eq!(window.state.omnibox.input.text, "a");
        window.pointer_up(x, y);
        settle(&mut window);
        assert_eq!(window.state.omnibox.input.text, "a");
    }
}

#[test]
fn horizontal_shortcuts_edit_the_field_without_a_second_panel() {
    use crate::shortcuts::{Shortcut, dispatch};
    for compact in [false, true] {
        for shortcut in [Shortcut::NewTab, Shortcut::FocusOmnibox] {
            let expected_tabs = if shortcut == Shortcut::NewTab { 2 } else { 1 };
            let mut state = AppState::new(Some("one.example"));
            state.set_tab_layout(TabLayout::Horizontal);
            state.set_compact_tabs(compact);
            let mut window = runtime(state, 960.0);
            window.update(|state, tx| dispatch(state, shortcut, tx));
            settle(&mut window);
            assert!(window.presented("address-leading-icon").is_some());
            assert!(window.presented("address-suggestions").is_none());
            window.key(elaris_ui::KeyEvent {
                key: elaris_ui::Key::Text("hi".into()),
                mods: Mods::default(),
            });
            for width in [960.0, 640.0, 1280.0] {
                window.set_viewport((width, 480.0), 1.0);
                settle(&mut window);
                let [x, y, w, h] = rect(&window, "toolbar-address-bar");
                let result = rect(&window, "address-suggestions");
                assert_eq!(
                    [result[0], result[1], result[2]].map(f32::round),
                    [x, y + h, w].map(f32::round)
                );
                assert!(w > 0.0 && x >= 0.0 && x + w <= width);
                assert!(window.presented("omnibox-panel").is_none());
                assert!(window.presented("omnibox-input-row").is_none());
                assert_eq!(window.state.browser.tabs().len(), expected_tabs);
                assert!(
                    !window
                        .state
                        .suggestions()
                        .iter()
                        .any(|s| matches!(s.action, crate::omnibox::Action::ToggleSidebar))
                );
            }
            window.key(elaris_ui::KeyEvent {
                key: elaris_ui::Key::Escape,
                mods: Mods::default(),
            });
            settle(&mut window);
            assert!(window.presented("address-suggestions").is_none());
            assert_eq!(window.state.browser.tabs().len(), expected_tabs);
        }
    }
}

#[test]
fn horizontal_startup_and_rapid_shortcuts_keep_real_new_tabs_at_the_end() {
    use elaris_core::settings::{NewTabPosition, Settings};
    let profile = crate::profiles::ProfileShared::detached();
    profile.publish_settings(&Settings {
        tab_layout: TabLayout::Horizontal,
        new_tab_position: NewTabPosition::Top,
        close_window_with_last_tab: false,
        ..Settings::default()
    });
    let state = AppState::new_in(&profile, None);
    let start = state.browser.active_tab().expect("startup New Tab");
    assert_eq!(start.label(), "New Tab");
    let first = start.id();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    assert!(window.state.omnibox.open);
    assert!(window.presented("omnibox-input").is_some());
    let key = |letter| elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command(letter),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    for count in 2..=12 {
        window.key(key('t'));
        window.frame(0.016);
        let tabs = window.state.browser.tabs();
        assert_eq!(tabs.len(), count);
        assert_eq!(tabs[0].id(), first);
        assert_eq!(
            tabs.last().unwrap().id(),
            window.state.browser.active_tab().unwrap().id()
        );
        assert_eq!(tabs.last().unwrap().label(), "New Tab");
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }
    for count in (1..12).rev() {
        window.key(key('w'));
        window.frame(0.016);
        assert_eq!(window.state.browser.tabs().len(), count);
        window.update(|_, tx| assert_eq!(tx.focused(), Some("omnibox-input")));
    }
    assert_eq!(window.state.browser.active_tab().unwrap().id(), first);
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Text("example.org".into()),
        mods: Mods::default(),
    });
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Enter,
        mods: Mods::default(),
    });
    window.frame(0.016);
    assert_eq!(window.state.browser.tabs().len(), 1);
    assert_eq!(
        window.state.browser.active_tab().unwrap().url,
        "https://example.org"
    );
    window.key(key('w'));
    window.frame(0.016);
    assert_eq!(
        window.state.browser.active_tab().unwrap().label(),
        "New Tab"
    );
    assert_eq!(window.state.settings.new_tab_position, NewTabPosition::Top);
    let supplied = AppState::new_in(&profile, Some("https://example.org/"));
    assert_eq!(supplied.browser.tabs().len(), 1);
    assert_eq!(
        supplied.browser.active_tab().unwrap().url,
        "https://example.org/"
    );
}

#[test]
fn connected_tabs_join_only_the_active_tab_to_the_toolbar() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    let mut window = runtime(state, 960.0);
    let page = rect(&window, "page-layout");
    assert!(window.presented("connected-tab-base").is_none());
    window.update(|state, _| state.set_horizontal_connected_tabs(true));
    for id in [first, second] {
        window.update(|state, _| {
            state.browser.activate_tab(id);
        });
        settle(&mut window);
        let tab = rect(&window, &horizontal_tabs::key(id));
        let base = rect(&window, "connected-tab-base");
        assert_eq!([base[0], base[2]], [tab[0], tab[2]]);
        assert_eq!(base[1] + base[3], rect(&window, "horizontal-navigation")[1]);
        let nav = rect(&window, "horizontal-navigation");
        let field = rect(&window, "toolbar-address-bar");
        assert_eq!(field[1] - nav[1], theme::NAV_GAP);
        assert_eq!(nav[1] + nav[3] - field[1] - field[3], theme::NAV_GAP);
        let top = nav[1] + nav[3];
        assert_eq!(rect(&window, "page-layout"), [0.0, top, 960.0, 640.0 - top]);
        assert_eq!(crate::ui::viewport::page_origin(&window.state), [0.0, top]);
        assert_eq!(window.state.page_radius(), 0.0);
        assert_eq!(window.state.settings.page_style, PageStyle::Card);
    }
    window.update(|state, _| state.set_compact_tabs(true));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_none());
    window.update(|state, _| state.set_compact_tabs(false));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_some());
    window.update(|state, _| state.set_horizontal_connected_tabs(false));
    settle(&mut window);
    assert!(window.presented("connected-tab-base").is_none());
    assert_eq!(rect(&window, "page-layout"), page);
}

#[test]
fn empty_horizontal_header_does_not_double_the_bottom_padding() {
    let mut state = AppState::new(Some("one.example"));
    state.set_layout_preset(elaris_core::settings::LayoutPresetId::Dynamic);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.close_tab(id);
    let mut window = runtime(state, 960.0);
    settle(&mut window);
    let field = rect(&window, "toolbar-address-bar");
    let page = rect(&window, "page-layout");
    assert!(field[2] > theme::COMPACT_ADDRESS_WIDTH);
    assert_eq!(page[1] - field[1] - field[3], field[1]);
    assert_eq!(page[1], theme::HORIZONTAL_STRIP_HEIGHT);
    assert_eq!(page[..2], crate::ui::viewport::page_origin(&window.state));
    assert_eq!(page[0], theme::HORIZONTAL_VIEWPORT_INSET);
}

#[test]
fn compact_empty_windows_ignore_the_strip_preference_until_tabs_move_back() {
    let mut state = AppState::new(Some("one.example"));
    state.set_layout_preset(elaris_core::settings::LayoutPresetId::Horizontal);
    state.set_compact_tabs(true);
    let id = state.browser.active_tab().unwrap().id();
    state.browser.close_tab(id);
    let mut window = runtime(state, 960.0);
    settle(&mut window);
    assert!(window.presented("horizontal-tab-strip").is_none());
    assert!(rect(&window, "toolbar-address-bar")[2] > theme::COMPACT_ADDRESS_WIDTH);
    window.update(|state, _| state.set_compact_tabs(false));
    settle(&mut window);
    assert!(window.presented("horizontal-tab-strip").is_some());
}

#[test]
fn horizontal_layout_switch_preserves_pinned_folders_favourites_and_toolbar() {
    use elaris_core::settings::{LayoutPresetId, ToolbarItem};
    let mut state = AppState::new(Some("one.example"));
    let active = state.browser.active_tab().unwrap().id();
    let fav = state.browser.open_tab("mail.example").unwrap();
    let pin = state.browser.open_tab("work.example").unwrap();
    state
        .browser
        .move_tab_to(fav, TabSection::Favourite, 0)
        .unwrap();
    state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let folder = state.browser.create_folder(&[pin], "Work").unwrap();
    state.browser.activate_tab(active);
    let vertical = state.settings.toolbar.clone();
    state.set_layout_preset(LayoutPresetId::Horizontal);
    state.edit_toolbar(|bar| bar.start.push(ToolbarItem::History));
    state
        .settings
        .pinned_extensions
        .set_pinned("sample", "Sample", true);
    state.shared.publish_settings(&state.settings);
    let mut window = runtime(state, 1022.0);
    settle(&mut window);
    assert_eq!(rect(&window, "page-layout"), [4.0, 66.0, 1014.0, 570.0]);
    let group = rect(&window, "horizontal-extensions");
    assert!(window.state.settings.pinned_extensions.is_pinned("sample"));
    let extension = rect(&window, "toolbar-pinned-extension-sample");
    let manage = rect(&window, "manage-extensions");
    assert_eq!(group[0], extension[0]);
    assert_eq!(extension[0] + extension[2], manage[0]);
    assert_eq!(manage[0] + manage[2], group[0] + group[2]);
    let chip = format!("folder-{}", folder.raw());
    assert!(rect(&window, &chip)[0] < rect(&window, &horizontal_tabs::key(pin))[0]);
    click(&mut window, &chip);
    assert!(window.state.browser.folder(folder).unwrap().collapsed);
    assert!(window.presented(&horizontal_tabs::key(pin)).is_none());
    assert_eq!(
        rect(&window, &horizontal_tabs::key(fav))[2],
        theme::HORIZONTAL_COMPACT_TAB
    );
    window.update(|state, _| state.set_layout_preset(LayoutPresetId::Vertical));
    settle(&mut window);
    assert_eq!(window.state.toolbar(), &vertical);
    assert!(window.presented("horizontal-tab-strip").is_none());
    window.update(|state, _| state.set_layout_preset(LayoutPresetId::Horizontal));
    settle(&mut window);
    assert!(window.state.toolbar().contains(ToolbarItem::History));
    assert_eq!(window.state.browser.active_tab().unwrap().id(), active);
    assert_eq!(
        window.state.browser.tab(pin).unwrap().folder(),
        Some(folder)
    );
    assert!(window.state.browser.folder(folder).unwrap().collapsed);
}

#[test]
fn horizontal_extensions_group_address_pins_and_anchor_popups_to_the_launcher() {
    use crate::engine::{Engine, Update};
    for from_pin in [true, false] {
        let mut state = AppState::new(Some("https://example.org/"));
        state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        let source = state.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(source).unwrap().extensions =
            Some(vec![std::sync::Arc::new(crate::tab::TabExtensionButton {
                serial: 7,
                id: "sample".into(),
                name: "Sample".into(),
                enabled: true,
                icon: None,
            })]);
        state.set_address_pin("sample", "Sample", true);
        state.set_tab_layout(TabLayout::Horizontal);
        let mut window = runtime(state, 1080.0);
        settle(&mut window);
        let pin = "toolbar-pinned-extension-sample";
        let puzzle = "manage-extensions";
        let field = rect(&window, "toolbar-address-bar");
        assert!(rect(&window, pin)[0] >= field[0] + field[2]);
        assert_eq!(
            rect(&window, pin)[0] + theme::ICON_BUTTON,
            rect(&window, puzzle)[0]
        );
        assert!(
            window
                .state
                .settings
                .pinned_extensions
                .in_address_bar("sample")
        );
        if from_pin {
            click(&mut window, pin);
        } else {
            click(&mut window, puzzle);
            assert!(window.presented("toolbar-extensions-menu").is_some());
            click(&mut window, "extensions-pin-sample");
            assert!(!window.state.is_extension_pinned("sample"));
            click(&mut window, "extensions-pin-sample");
            assert!(window.state.is_extension_pinned("sample"));
            click(&mut window, "extensions-run-sample");
            assert!(window.state.open_dropdown.is_none());
        }
        assert!(fake.commands.try_iter().any(|cmd| matches!(cmd,
            crate::engine::Command::View(id, crate::engine::ViewCommand::Extension(elaris::ladybird::ExtensionCommand::Click(7))) if id == source)));
        fake.updates
            .send(Update::ExtensionPopup(source, 73, "Sample".into()))
            .unwrap();
        settle(&mut window);
        let page = window.state.browser.input_page().unwrap();
        fake.updates
            .send(Update::ExtensionSize(page, [260, 240]))
            .unwrap();
        settle(&mut window);
        let popup = rect(&window, "extension-popover");
        let anchor = rect(&window, if from_pin { pin } else { puzzle });
        assert_eq!(popup[0] + popup[2], anchor[0] + anchor[2]);
        assert!(popup[1] >= anchor[1] + anchor[3]);
    }
}

#[test]
fn extensions_menu_appears_as_one_surface_and_waits_for_current_actions() {
    use crate::engine::{Engine, TabUpdate, Update};
    let mut state = super::settings_shots::fixture("horizontal-extensions");
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().extensions = None;
    state.open_dropdown = None;
    let mut window = runtime(state, 1080.0);
    click(
        &mut window,
        "toolbar-pinned-extension-bitwarden@example.com",
    );
    assert_eq!(window.state.browser.active_tab().unwrap().id(), tab);
    let [x, y] = center(rect(&window, "manage-extensions"));
    window.pointer_move(x, y);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(0.016);
    let panel = "toolbar-extensions-menu";
    let opacity = |window: &Runtime<AppState>, key: &str| {
        window
            .elements()
            .iter()
            .find(|el| el.key.as_deref() == Some(key))
            .unwrap()
            .opacity
    };
    assert!(opacity(&window, panel) < 1.0);
    assert!(
        window
            .find("extensions-run-bitwarden@example.com")
            .is_none()
    );
    for _ in 0..4 {
        window.frame(0.016);
    }
    let middle = opacity(&window, panel);
    assert!(middle > 0.0 && middle < 1.0);
    assert_eq!(middle, opacity(&window, "extensions-manage"));
    for _ in 0..5 {
        window.frame(0.016);
    }
    assert_eq!(opacity(&window, panel), 1.0);
    fake.updates
        .send(Update::Tab(tab, TabUpdate::Extension(None)))
        .unwrap();
    window.frame(0.016);
    assert!(
        window
            .find("extensions-run-bitwarden@example.com")
            .is_some()
    );
    assert_eq!(opacity(&window, panel), 1.0);
}

#[test]
fn many_tabs_and_extensions_leave_room_for_the_page_and_search() {
    for compact in [true, false] {
        let mut state = AppState::new(Some("one.example"));
        state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        for i in 0..48 {
            state
                .browser
                .open_tab(&format!("https://very-long-tab-title.example/{i}"))
                .unwrap();
        }
        for i in 0..32 {
            state.settings.pinned_extensions.set_pinned(
                &format!("extension-{i}"),
                "Extension",
                true,
            );
        }
        state.shared.publish_settings(&state.settings);
        let mut window = runtime(state, 640.0);
        for width in [640.0, 720.0, 1022.0, 1440.0, 640.0] {
            window.set_viewport((width, 480.0), 1.25);
            settle(&mut window);
            assert!(
                window
                    .presented("toolbar-pinned-extension-extension-0")
                    .is_some()
            );
            for key in [
                "toolbar-address-bar",
                "manage-extensions",
                "toolbar-menu",
                "tab-overflow",
                "new-tab",
                horizontal_tabs::SCROLL,
            ] {
                let [x, _, w, _] = rect(&window, key);
                assert!(
                    w > 0.0 && x >= 0.0 && x + w <= width + 0.5,
                    "compact={compact} {width} {key}: {x}+{w}"
                );
            }
            let field_width = rect(&window, "toolbar-address-bar")[2];
            assert!(
                field_width >= theme::TOOLBAR_ADDRESS_MIN,
                "compact={compact} {width} field={field_width}"
            );
        }
        let [x, y] = center(rect(&window, "horizontal-extension-pins"));
        window.wheel_xy(x, y, -10_000.0, 0.0);
        settle(&mut window);
        let [left, _, width, _] = rect(&window, "toolbar-pinned-extension-extension-31");
        assert_eq!(left + width, rect(&window, "manage-extensions")[0]);
    }
}

#[test]
fn clicking_a_pane_of_a_split_in_the_strip_activates_that_pane() {
    let mut state = AppState::new(Some("one.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("two.example").unwrap();
    state.browser.activate_tab(first);
    state.place_split_tab(second, 1);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_horizontal_full_pinned_tabs(false);
    let mut window = runtime(state, 960.0);
    let active = |window: &Runtime<AppState>| window.state.browser.active_tab().unwrap().id();
    assert_eq!(active(&window), second);

    click(&mut window, &horizontal_tabs::key(first));
    assert_eq!(active(&window), first);

    window.update(|state, _| {
        for id in [first, second] {
            state
                .browser
                .move_tab_to(id, TabSection::Pinned, 0)
                .unwrap();
        }
    });
    settle(&mut window);
    let capsule = rect(&window, &crate::ui::split_tabs::group_key(first));
    assert!(capsule[2] < 2.0 * theme::HORIZONTAL_TAB_MIN, "{capsule:?}");
    click(&mut window, &horizontal_tabs::key(second));
    assert_eq!(active(&window), second);
}

fn press_close(window: &mut Runtime<AppState>) {
    window.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('w'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    window.frame(0.016);
}

#[test]
fn closing_the_last_horizontal_tab_closes_the_window() {
    let mut state = AppState::new(Some("one.example"));
    state.settings.confirm_quit = false;
    state.set_tab_layout(TabLayout::Horizontal);
    state.browser.open_tab("two.example").unwrap();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);

    press_close(&mut window);
    assert_eq!(window.state.browser.tabs().len(), 1);
    assert!(window.shell_request.is_none(), "another tab is still open");

    press_close(&mut window);
    assert!(window.shell_request.is_some());
}

#[test]
fn closing_the_last_horizontal_tab_can_open_a_new_tab_instead() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_close_window_with_last_tab(false);
    let closed = state.browser.active_tab().unwrap().id();
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);

    press_close(&mut window);
    assert!(window.shell_request.is_none());
    let [tab] = window.state.browser.tabs() else {
        panic!("one New Tab replaces the closed tab");
    };
    assert_ne!(tab.id(), closed);
    assert!(tab.internal.as_ref().unwrap().is_new_tab());
}

#[test]
fn the_last_horizontal_tab_waits_for_its_page_before_closing_the_window() {
    use crate::engine::{Engine, Update};
    for approved in [false, true] {
        let mut state = AppState::new(Some("one.example"));
        state.settings.confirm_quit = false;
        state.set_tab_layout(TabLayout::Horizontal);
        let tab = state.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        let mut window = runtime(state, 960.0);

        window.update(|state, _| state.close(tab));
        window.frame(0.016);
        assert!(window.shell_request.is_none(), "the page has not answered");

        fake.updates
            .send(Update::CloseDecision(tab, approved))
            .unwrap();
        window.frame(0.016);
        assert_eq!(window.shell_request.is_some(), approved);
        assert!(window.state.browser.tab(tab).is_some());
    }
}

#[test]
fn tabs_in_another_space_keep_the_window_open() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    let here = state.browser.active_tab().unwrap().id();
    let other = state.browser.open_tab("two.example").unwrap();
    let space = state
        .browser
        .create_space(
            "Other",
            None,
            None,
            elaris_core::context::ProfileId::DEFAULT,
        )
        .unwrap();
    state.browser.move_tab_to_space(other, space);
    state.browser.activate_tab(here);
    let mut window = runtime(state, 960.0);

    window.update(|state, _| state.close(here));
    window.frame(0.016);
    assert!(window.shell_request.is_none());
    assert!(window.state.browser.tab(other).is_some());
}

#[test]
fn horizontal_spaces_switch_reorder_and_open_the_editor() {
    let mut state = AppState::new(Some("one.example"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_show_tab_strip_when_empty(false);
    let first = state.browser.active_space();
    let second = state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.browser.set_space_icon(second, Some("flask".into()));
    let mut window = runtime(state, 960.0);
    let dot = rect(&window, "toolbar-space-mark")[2];
    assert!(dot > 0.0 && dot < theme::MENU_ICON);
    let choose = |window: &mut Runtime<AppState>, name: &str| {
        click(window, "toolbar-spaces");
        let item = window
            .elements()
            .into_iter()
            .find(|item| item.role.starts_with("menuitem") && item.label.as_deref() == Some(name))
            .unwrap();
        assert!(item.focusable, "{name}");
        click(window, item.key.as_deref().unwrap());
        assert!(window.state.open_dropdown.is_none());
    };
    choose(&mut window, "Work");
    assert_eq!(window.state.browser.active_space(), second);
    assert_eq!(rect(&window, "toolbar-space-mark")[2], theme::MENU_ICON);
    assert!(window.presented("horizontal-tab-strip").is_none());
    choose(&mut window, "Move earlier");
    assert_eq!(window.state.browser.spaces().first(), second);
    click(&mut window, "toolbar-spaces");
    let earlier = window
        .elements()
        .into_iter()
        .find(|item| item.role == "menuitem" && item.label.as_deref() == Some("Move earlier"))
        .unwrap();
    assert!(!earlier.focusable);
    assert!(rect(&window, "toolbar-spaces-0-tick")[0] < rect(&window, "toolbar-spaces-0-slot")[0]);
    click(&mut window, "toolbar-spaces-item0");
    assert!(window.state.open_dropdown.is_none());
    choose(&mut window, "Move later");
    assert_eq!(window.state.browser.spaces().first(), first);
    choose(&mut window, "Edit this space");
    assert_eq!(
        window.state.spaces_ui.editor.as_ref().unwrap().target,
        Some(second)
    );
    click(&mut window, "space-save");
    choose(&mut window, "New space");
    assert!(window.state.making_space());
    click(&mut window, "space-cancel");
    choose(&mut window, "Delete this space");
    assert!(
        window
            .state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .confirm
            .is_some()
    );
    assert_eq!(window.state.browser.spaces().len(), 2);
}

#[test]
fn horizontal_spaces_fit_before_window_controls_even_with_a_long_name() {
    for (compact, empty) in [(false, false), (true, false), (false, true)] {
        let mut state = AppState::new(Some("one.example"));
        state
            .browser
            .create_space("Work", None, None, state.browser.active_profile())
            .unwrap();
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_compact_tabs(compact);
        state.set_show_tab_strip_when_empty(false);
        state
            .browser
            .rename_space(state.browser.active_space(), &"W".repeat(60));
        if empty {
            state.discard_startup_tab();
        } else {
            for i in 0..48 {
                state.browser.open_tab(&format!("tab-{i}.example")).unwrap();
            }
        }
        let mut window = runtime(state, 960.0);
        for width in [1280.0, theme::WINDOW_MIN_SIZE.0, 640.0] {
            window.set_viewport((width, 480.0), 1.0);
            settle(&mut window);
            let [x, y, w, h] = rect(&window, "toolbar-spaces");
            let controls = ["minimize-window", "maximize-window", "close-window"]
                .into_iter()
                .filter_map(|key| window.presented(key).map(|(rect, _)| rect[0]))
                .fold(width, f32::min);
            assert!(w >= theme::ICON_BUTTON && x + w <= controls - theme::NAV_GAP + 0.5);
            let before = if compact || empty {
                "toolbar-menu"
            } else {
                "tab-overflow"
            };
            let [left, _, size, _] = rect(&window, before);
            assert!(left + size <= x);
            click(&mut window, "toolbar-spaces");
            let [mx, my, mw, _] = rect(&window, "toolbar-spaces-menu");
            assert!(
                my >= y + h && mx >= 0.0 && mx + mw <= x + w + 0.5,
                "{width}, compact={compact}, empty={empty}: menu {mx}+{mw} at {my}, trigger {x}+{w} at {y}+{h}, controls {controls}"
            );
            click(&mut window, "toolbar-spaces-item0");
        }
    }
}

#[test]
fn horizontal_spaces_respect_private_windows_and_custom_toolbar_placement() {
    let mut private = AppState::new_private_window_with_url("https://example.com/");
    private.set_tab_layout(TabLayout::Horizontal);
    assert!(
        runtime(private, 960.0)
            .presented("toolbar-spaces")
            .is_none()
    );

    let mut state = AppState::new(Some("one.example"));
    state
        .browser
        .create_space("Work", None, None, state.browser.active_profile())
        .unwrap();
    state.set_tab_layout(TabLayout::Horizontal);
    state
        .settings
        .horizontal_toolbar
        .start
        .push(elaris_core::settings::ToolbarItem::Spaces);
    let window = runtime(state, 960.0);
    let buttons: Vec<_> = window
        .elements()
        .into_iter()
        .filter(|item| item.key.as_deref() == Some("toolbar-spaces"))
        .collect();
    assert_eq!(buttons.len(), 1);
    assert!(buttons[0].rect[1] >= theme::HORIZONTAL_STRIP_HEIGHT);
}

#[test]
fn making_a_space_opens_the_creator_in_a_dialog() {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.sidebar.collapsed = true;
    let mut window = runtime(state, 960.0);
    window.on_key = Some(crate::shortcuts::on_key);
    let new_space = || elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('n'),
        mods: Mods {
            cmd: true,
            alt: true,
            ..Default::default()
        },
    };
    let plain = |key| elaris_ui::KeyEvent {
        key,
        mods: Mods::default(),
    };

    let within = |[x, y, w, h]: [f32; 4], [left, top, width, height]: [f32; 4]| {
        x >= left - 0.5
            && y >= top - 0.5
            && x + w <= left + width + 0.5
            && y + h <= top + height + 0.5
    };
    for size in [theme::WINDOW_MIN_SIZE, theme::WINDOW_SIZE, (2560.0, 1440.0)] {
        window.set_viewport(size, 1.0);
        settle(&mut window);
        window.key(new_space());
        settle(&mut window);
        let panel = rect(&window, "space-creator");
        assert!(
            within(panel, [0.0, 0.0, size.0, size.1]),
            "{size:?} {panel:?}"
        );
        for key in ["space-name", "space-save", "space-cancel"] {
            let bounds = rect(&window, key);
            assert!(within(bounds, panel), "{size:?} {key} {bounds:?} {panel:?}");
        }
        assert!(
            window.state.sidebar.collapsed,
            "the vertical layout's sidebar is left as it was"
        );
        let [x, y] = center(rect(&window, "space-cancel"));
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        settle(&mut window);
        assert!(!window.state.making_space(), "{size:?}");
    }

    window.key(new_space());
    settle(&mut window);
    window.key(plain(elaris_ui::Key::Escape));
    settle(&mut window);
    assert!(!window.state.making_space());
    assert!(window.presented("space-creator").is_none());

    window.key(new_space());
    settle(&mut window);
    window.key(plain(elaris_ui::Key::Text("Reading".into())));
    window.key(plain(elaris_ui::Key::Enter));
    settle(&mut window);
    assert!(!window.state.making_space());
    let browser = &window.state.browser;
    let made = browser.spaces().get(browser.active_space()).unwrap();
    assert_eq!(made.name, "Reading");
}

#[test]
fn the_close_badge_of_every_icon_in_the_strip_grows_under_the_pointer() {
    use elaris_core::settings::PinnedClose;
    let mut state = AppState::new(Some("tab-0.example"));
    let first = state.browser.active_tab().unwrap().id();
    let second = state.browser.open_tab("tab-1.example").unwrap();
    for index in 2..24 {
        let url = format!("tab-{index}.example");
        state.browser.open_tab(&url).unwrap();
    }
    let open = |state: &mut AppState, section| {
        let id = state.browser.open_tab("icon.example").unwrap();
        state.browser.move_tab_to(id, section, 0).unwrap();
        id
    };
    let favourite = open(&mut state, TabSection::Favourite);
    let pinned = open(&mut state, TabSection::Pinned);
    state.browser.activate_tab(first);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_horizontal_full_pinned_tabs(false);
    state.set_pinned_close(PinnedClose::Close);
    let mut window = runtime(state, 760.0);
    settle(&mut window);
    let badge = |window: &Runtime<AppState>, id: TabId| {
        let key = format!("close-{}", id.raw());
        let elements = window.elements();
        let found = elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key.as_str()));
        found.unwrap().scale
    };
    // The regular tabs share so little room that they are icons too.
    for (id, name) in [
        (favourite, "favourite"),
        (pinned, "pinned"),
        (second, "regular"),
    ] {
        assert!(badge(&window, id) < 0.7, "{name} at rest");
        let [x, y] = center(rect(&window, &horizontal_tabs::key(id)));
        window.pointer_move(x, y);
        settle(&mut window);
        let scale = badge(&window, id);
        assert!(scale > 0.99, "{name} under the pointer: {scale}");
        window.pointer_move(380.0, 400.0);
        settle(&mut window);
        assert!(badge(&window, id) < 0.7, "{name} once the pointer left");
    }
}

#[test]
fn bookmarks_bar_fetches_missing_icons_only_when_scrolled_into_view() {
    use elaris_core::bookmarks::{BookmarkId, Favicon};

    let mut state = AppState::new(Some("https://unrelated.test/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_bookmarks_bar(BookmarksBar::Always);
    let url = "https://last.test/";
    let last = {
        let mut tree = state.bookmarks();
        for i in 0..32 {
            tree.add_link(
                BookmarkId::BAR,
                "Saved page",
                &format!("https://saved.test/{i}"),
                0,
            )
            .unwrap();
        }
        let icon = Favicon::new(1, 1, &[7; 4]).unwrap();
        tree.fill_details_from(|_| Some((None, Some(&icon))));
        tree.add_link(BookmarkId::BAR, "Last", url, 0).unwrap()
    };
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let mut window = runtime(state, 720.0);
    let key = format!("bookmark-{}", last.get());
    let [x, _, width, _] = rect(&window, "bookmarks-bar-items");
    assert!(rect(&window, &key)[0] >= x + width);
    assert_eq!(
        window.state.browser.fetch_urls().collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    window.update(|_, tx| tx.scroll_into_view(key.clone()));
    settle(&mut window);
    assert!(rect(&window, &key)[0] < x + width);
    assert_eq!(window.state.browser.fetch_urls().collect::<Vec<_>>(), [url]);
}

#[test]
fn switching_bookmark_lists_fetches_visible_links_even_when_ids_match() {
    use elaris_core::bookmarks::BookmarkId;
    let mut state = AppState::new(Some("https://unrelated.test/"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_bookmarks_bar(BookmarksBar::Always);
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let second = crate::app::bookmarks::new_list(false);
    let first_id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Page", "https://first.test/", 1)
        .unwrap();
    let second_id = second
        .lock()
        .add_link(BookmarkId::BAR, "Page", "https://second.test/", 1)
        .unwrap();
    assert_eq!(first_id, second_id);
    let mut window = runtime(state, 720.0);
    assert_eq!(
        window.state.browser.fetch_urls().next(),
        Some("https://first.test/")
    );
    window.update(move |state, _| {
        state.release_bookmark_fetches();
        state.browser.cancel_fetches();
        state.bookmarks.switch_list(second);
    });
    settle(&mut window);
    assert_eq!(
        window.state.browser.fetch_urls().next(),
        Some("https://second.test/")
    );
}

#[test]
#[ignore = "Synthetic bookmark bar scroll frames, run with --nocapture"]
fn bookmark_bar_frame_cost() {
    use elaris_core::bookmarks::BookmarkId;
    use std::time::Instant;

    for count in [20, 10_000] {
        let mut state = AppState::new(Some("https://unrelated.test/"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_bookmarks_bar(BookmarksBar::Always);
        {
            let mut tree = state.bookmarks();
            for i in 0..count {
                tree.add_link(
                    BookmarkId::BAR,
                    "Saved page",
                    &format!("https://saved.test/{i}"),
                    1,
                )
                .unwrap();
            }
        }
        let (engine, _fake) = crate::engine::Engine::fake();
        state.browser.connect(engine);
        let mut window = runtime(state, 720.0);
        let [x, y] = center(rect(&window, "bookmarks-bar-items"));
        let mut samples = Vec::new();
        for _ in 0..21 {
            let start = Instant::now();
            window.wheel_xy(x, y, -32.0, 0.0);
            window.frame(1.0 / 60.0);
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        eprintln!(
            "{count} incomplete links: median scroll frame {:?}",
            samples[10]
        );
    }
}
