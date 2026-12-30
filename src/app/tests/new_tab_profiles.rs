// SPDX-License-Identifier: GPL-3.0-only

//! Choosing a container from the New Tab button and page menus.

use super::*;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::profiles::{ProfileInfo, ProfileState};
use elaris_ui::{Env, PointerPress, Runtime};

fn info(id: ProfileId, name: &str) -> ProfileInfo {
    ProfileInfo {
        id,
        name: name.into(),
        state: ProfileState::Active,
        color: None,
        icon: None,
    }
}

/// A window whose home space browses with the default profile, with "Work" open beside it.
fn window() -> (Runtime<AppState>, ProfileId) {
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.containers_enabled = true;
    state.settings.glass_enabled = false;
    let work = crate::profiles::other_profile_id();
    state.browser.add_profile(work, None);
    state.profile_directory = vec![info(ProfileId::DEFAULT, "Personal"), info(work, "Work")];
    let runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        Env::new(false, 1.0),
    );
    (runtime, work)
}

fn centre(
    runtime: &mut Runtime<AppState>,
    find: impl Fn(&elaris_ui::ElementInfo) -> bool,
) -> (f32, f32) {
    runtime.frame(0.0);
    let element = runtime
        .elements()
        .into_iter()
        .find(|element| !element.exiting && find(element))
        .expect("the element is rendered");
    let [x, y, w, h] = element.rect;
    (x + w / 2.0, y + h / 2.0)
}

fn press_key(runtime: &mut Runtime<AppState>, key: &str) {
    let (x, y) = centre(runtime, |element| element.key.as_deref() == Some(key));
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

fn active_owner(state: &AppState) -> (elaris_session::spaces::SpaceId, ProfileId) {
    let tab = state.browser.active_tab().expect("a tab is active");
    (tab.space(), tab.profile())
}

#[test]
fn new_tab_shortcut_on_a_foreign_blank_uses_the_spaces_container() {
    let (mut runtime, university) = window();
    let state = &mut runtime.state;
    let tx = &mut Tx::default();
    state.open_in_container(university, ContainerId::DEFAULT, "elaris://newtab", tx);
    let blank = state.browser.active_tab().unwrap().id();
    assert_eq!(state.browser.tab(blank).unwrap().profile(), university);
    state.omnibox.close();
    crate::app::open_new_tab_omnibox(state, tx);
    state
        .omnibox
        .input
        .replace_text("https://personal.example/");
    state.submit_omnibox();
    let page = state.browser.active_tab().unwrap();
    assert_ne!(page.id(), blank);
    assert_eq!(page.profile(), ProfileId::DEFAULT);
    assert_eq!(page.url, "https://personal.example/");
    assert_eq!(state.browser.tab(blank).unwrap().profile(), university);
}

#[test]
fn the_new_tab_menu_opens_a_tab_with_the_chosen_container_here() {
    let (mut runtime, work) = window();
    let (x, y) = centre(&mut runtime, |element| {
        element.key.as_deref() == Some("new-tab")
    });
    runtime.secondary_down(x, y);
    runtime.secondary_up(x, y);
    runtime.frame(0.016);
    runtime.frame(0.5);
    assert!(runtime.state.new_tab_menu_open());
    let tabs = runtime.state.browser.tabs().len();
    let (x, y) = centre(&mut runtime, |element| {
        element.label.as_deref() == Some("Work")
    });
    runtime.pointer_down(x, y);
    runtime.frame(0.0);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);

    let state = &runtime.state;
    let home = state.browser.active_space();
    assert_eq!(state.browser.tabs().len(), tabs + 1);
    assert_eq!(active_owner(state), (home, work));
    assert_eq!(state.browser.space_profile(home), ProfileId::DEFAULT);
    assert!(!state.new_tab_menu_open());
}

/// The strip's button and the toolbar's offer the same choice as the sidebar's.
#[test]
fn every_new_tab_button_offers_containers() {
    use elaris_core::settings::{TabLayout, ToolbarArea, ToolbarItem};
    for (layout, key) in [
        (TabLayout::Vertical, "new-tab"),
        (TabLayout::Horizontal, "new-tab"),
        (TabLayout::Horizontal, "toolbar-new-tab"),
        (TabLayout::Vertical, "toolbar-new-tab"),
    ] {
        let (mut runtime, _) = window();
        runtime.update(|state, _| {
            state.set_tab_layout(layout);
            state.edit_toolbar(|toolbar| {
                toolbar.place(ToolbarItem::NewTab, None, (ToolbarArea::End, 0));
            });
        });
        runtime.frame(1.0);
        let tabs = runtime.state.browser.tabs().len();
        let (x, y) = centre(&mut runtime, |element| element.key.as_deref() == Some(key));
        runtime.secondary_down(x, y);
        runtime.secondary_up(x, y);
        runtime.frame(0.016);
        assert!(runtime.state.new_tab_menu_open(), "{layout:?} {key}");

        runtime.update(|state, _| state.dismiss_context_menu());
        runtime.frame(1.0);
        press_key(&mut runtime, key);
        assert!(!runtime.state.new_tab_menu_open(), "{layout:?} {key}");
        assert_eq!(
            runtime.state.browser.tabs().len(),
            tabs + usize::from(layout == TabLayout::Horizontal)
        );
    }
}

#[test]
fn new_tab_page_respects_container_choices_and_extension_overrides() {
    use crate::shortcuts::{Shortcut, dispatch};
    use elaris_core::settings::NewTabTarget;

    let (mut runtime, work) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    runtime.state.browser.connect(engine);
    fake.updates.send(new_tab_bindings()).unwrap();
    runtime.state.browser.poll();
    runtime.state.set_new_tab_opens(NewTabTarget::Page);
    let home = runtime.state.browser.active_space();
    runtime.update(|state, tx| {
        state.open_in_container(work, ContainerId::DEFAULT, "elaris://newtab", tx);
    });
    assert_eq!(active_owner(&runtime.state), (home, work));
    assert_eq!(active_url(&runtime.state), "elaris://newtab");
    runtime.update(|state, tx| dispatch(state, Shortcut::NewTab, tx));
    assert_eq!(active_owner(&runtime.state), (home, ProfileId::DEFAULT));
    assert_eq!(active_url(&runtime.state), EXTENSION_PAGE);
    assert!(!runtime.state.omnibox.open);
}

#[test]
fn new_tab_in_lists_each_container_once_and_keeps_the_current_space() {
    let (mut runtime, work) = window();
    let home = runtime.state.browser.active_space();
    runtime
        .state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    runtime.update(|state, _| state.open_context_menu(None, PointerPress { x: 120.0, y: 160.0 }));
    super::settle(&mut runtime);
    let rows = crate::ui::components::menu::open_submenu(
        &mut runtime,
        "sidebar-context-menu",
        "New Tab in",
    );
    super::settle(&mut runtime);
    let choices: Vec<_> = runtime
        .elements()
        .into_iter()
        .filter(|e| e.label.as_deref() == Some("Work"))
        .filter_map(|e| e.key.filter(|key| key.starts_with(&rows)))
        .collect();
    assert_eq!(choices.len(), 1);
    press_key(&mut runtime, &choices[0]);
    assert_eq!(active_owner(&runtime.state), (home, work));
}

#[test]
fn disabling_containers_keeps_the_standard_menus_available() {
    let (mut runtime, _) = window();
    runtime.state.set_containers_enabled(false);
    let tab = runtime.state.browser.active_tab().unwrap().id();
    open_tab_menu(&mut runtime, tab);
    assert!(offers(&runtime, "Close Tab"));
    assert!(!offers(&runtime, "Open in"));
    runtime.update(|state, tx| {
        state.dismiss_context_menu();
        crate::app::open_new_tab_menu(state, PointerPress { x: 40.0, y: 200.0 }, tx);
    });
    runtime.frame(1.0);
    assert!(!runtime.state.new_tab_menu_open());
    assert!(offers(&runtime, "New Tab"));
    assert!(!offers(&runtime, "New Tab in"));
}

#[test]
fn one_container_still_offers_to_create_another() {
    let root = tempfile::tempdir().unwrap();
    let _host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let mut state = AppState::new(Some("elaris://newtab"));
    state.settings.containers_enabled = true;
    let mut runtime = Runtime::new(state, crate::ui::view, (1280.0, 800.0), Env::default());
    runtime.update(|state, tx| {
        crate::app::open_new_tab_menu(state, PointerPress { x: 40.0, y: 200.0 }, tx)
    });
    runtime.frame(1.0);
    assert!(runtime.state.new_tab_menu_open());
    assert!(
        runtime
            .elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("New Container…"))
    );
    crate::app::unregister_window(runtime.state.window_id);
}

#[test]
fn only_a_tab_outside_its_spaces_container_shows_the_container_icon() {
    use elaris_core::settings::TabLayout;
    container_icons_in(TabLayout::Vertical, |id| format!("tab-{}", id.raw()));
    container_icons_in(TabLayout::Horizontal, crate::ui::horizontal_tabs::key);
}

fn container_icons_in(
    layout: elaris_core::settings::TabLayout,
    row_key: impl Fn(crate::tab::TabId) -> String,
) {
    use crate::tab::TabSection;
    let (mut runtime, work) = window();
    runtime.update(|state, _| state.set_tab_layout(layout));
    let browser = &mut runtime.state.browser;
    let space = browser.active_space();
    let own = browser
        .restore_tab_into(
            "https://own.example/",
            "Own",
            true,
            TabSection::Regular,
            space,
            ProfileId::DEFAULT,
        )
        .unwrap();
    let foreign = browser
        .restore_tab_into(
            "https://work.example/",
            "Work page",
            true,
            TabSection::Regular,
            space,
            work,
        )
        .unwrap();
    let favourite = browser
        .restore_tab_into(
            "https://saved.example/",
            "Saved",
            true,
            TabSection::Favourite,
            space,
            work,
        )
        .unwrap();
    runtime.frame(0.0);
    let elements = runtime.elements();
    let badged = |id: crate::tab::TabId| {
        let key = format!("tab-container-{}", id.raw());
        elements
            .iter()
            .any(|element| !element.exiting && element.key.as_deref() == Some(key.as_str()))
    };
    assert!(badged(foreign));
    assert!(!badged(own));
    assert!(!badged(favourite));
    let label = |id: crate::tab::TabId| {
        let key = row_key(id);
        elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key.as_str()))
            .and_then(|element| element.label.clone())
    };
    assert_eq!(label(foreign).as_deref(), Some("Work page, Work profile"));
    assert_eq!(label(own).as_deref(), Some("Own"));
}

/// Icon-only tabs keep their controls and name the container without an extra button.
#[test]
fn folded_and_pinned_tabs_keep_the_container_in_their_spoken_name() {
    use crate::tab::{TabId, TabSection};
    use elaris_core::settings::TabLayout;
    let shown = |runtime: &mut Runtime<AppState>, key: String| {
        runtime.frame(0.0);
        runtime.frame(1.0);
        runtime
            .elements()
            .into_iter()
            .find(|element| !element.exiting && element.key.as_deref() == Some(key.as_str()))
    };
    let badge = |id: TabId| format!("tab-container-{}", id.raw());
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        let (mut runtime, work) = window();
        let state = &mut runtime.state;
        state.set_tab_layout(layout);
        state.set_horizontal_full_pinned_tabs(false);
        state.settings.split_all_titles = false;
        let space = state.browser.active_space();
        let [own, foreign, alone] = [
            ("https://own.example/", ProfileId::DEFAULT),
            ("https://work.example/", work),
            ("https://alone.example/", work),
        ]
        .map(|(url, profile)| {
            state
                .browser
                .restore_tab_into(url, "Page", false, TabSection::Regular, space, profile)
                .unwrap()
        });
        state.browser.activate_tab(own);
        state.place_split_tab(foreign, 1);
        state.browser.activate_tab(own);
        state.browser.toggle_muted(foreign);

        assert!(shown(&mut runtime, badge(own)).is_none(), "{layout:?}");
        assert!(shown(&mut runtime, badge(foreign)).is_none(), "{layout:?}");
        for button in ["close", "audio"] {
            assert!(shown(&mut runtime, format!("{button}-{}", foreign.raw())).is_some());
        }
        if layout == TabLayout::Vertical {
            continue;
        }

        runtime.update(|state, _| {
            for id in [own, foreign, alone] {
                state
                    .browser
                    .move_tab_to(id, TabSection::Pinned, 0)
                    .unwrap();
            }
        });
        for active in [own, foreign] {
            runtime.update(|state, _| {
                state.browser.activate_tab(active);
            });
            assert!(shown(&mut runtime, badge(own)).is_none());
            assert!(shown(&mut runtime, badge(foreign)).is_none());
            assert!(shown(&mut runtime, badge(alone)).is_none());
        }
        let label = shown(&mut runtime, crate::ui::horizontal_tabs::key(alone))
            .and_then(|element| element.label);
        assert_eq!(label.as_deref(), Some("Page, Work profile"));
    }
}

#[test]
fn the_hidden_tabs_menu_names_the_profile_of_a_tab_of_another() {
    use crate::tab::TabSection;
    use elaris_core::settings::TabLayout;
    let (mut runtime, work) = window();
    runtime.update(|state, _| {
        state.set_tab_layout(TabLayout::Horizontal);
        let space = state.browser.active_space();
        // More than fit the window even as square icons.
        let count = (1280.0 / crate::ui::theme::HORIZONTAL_COMPACT_TAB) as usize + 1;
        for index in 0..count {
            state
                .browser
                .restore_tab_into(
                    &format!("https://work-{index}.example/"),
                    "Work page",
                    true,
                    TabSection::Regular,
                    space,
                    work,
                )
                .unwrap();
        }
    });
    runtime.frame(0.0);
    runtime.frame(1.0);
    press_key(&mut runtime, "tab-overflow");
    runtime.frame(1.0);
    assert!(runtime.elements().iter().any(|element| {
        element
            .key
            .as_deref()
            .is_some_and(|key| key.starts_with("tab-overflow-item"))
            && element.label.as_deref() == Some("Work page, Work profile")
    }));
}

/// Opens a regular tab of `profile` at `url` in the space on screen and shows it.
fn open_page(state: &mut AppState, url: &str, profile: ProfileId) -> crate::tab::TabId {
    use crate::tab::TabSection;
    let space = state.browser.active_space();
    let tab = state
        .browser
        .restore_tab_into(url, "Page", false, TabSection::Regular, space, profile)
        .unwrap();
    state.activate(tab);
    tab
}

fn open_tab_menu(runtime: &mut Runtime<AppState>, tab: crate::tab::TabId) {
    runtime.update(|state, _| {
        state.open_context_menu(Some(tab), PointerPress { x: 120.0, y: 160.0 });
    });
    runtime.frame(0.016);
    runtime.frame(0.5);
}

fn offers(runtime: &Runtime<AppState>, label: &str) -> bool {
    runtime
        .elements()
        .iter()
        .any(|element| !element.exiting && element.label.as_deref() == Some(label))
}

#[test]
fn bookmark_menus_open_the_saved_address_with_the_chosen_container() {
    const URL: &str = "https://bookmark.example/";
    for bar in [true, false] {
        let (mut runtime, work) = window();
        let state = &mut runtime.state;
        open_page(state, URL, ProfileId::DEFAULT);
        state.bookmark_active_tab();
        state.close_bookmark_editor();
        let id = state.bookmarks().bar()[0].id;
        let menu = if bar {
            state.set_tab_layout(elaris_core::settings::TabLayout::Horizontal);
            state.set_bookmarks_bar(elaris_core::settings::BookmarksBar::Always);
            state.bookmarks.bar_context = Some(id);
            "bookmarks-bar-context".to_owned()
        } else {
            crate::app::open_bookmarks(state, &mut Tx::default());
            state.bookmarks.row_menu = Some(id);
            format!("bookmarks-menu-{}", id.get())
        };
        super::settle(&mut runtime);
        let rows = crate::ui::components::menu::open_submenu(&mut runtime, &menu, "Open in");
        runtime.frame(1.0);
        press_key(&mut runtime, &format!("{rows}0"));
        let copy = runtime.state.browser.active_tab().unwrap();
        assert_eq!((copy.url.as_str(), copy.profile()), (URL, work));
        assert!(runtime.state.bookmarks.row_menu.is_none());
        assert!(runtime.state.bookmarks.bar_context.is_none());
    }
}

#[test]
fn open_in_copies_the_address_and_leaves_the_tab_and_its_split() {
    use crate::tab::TabSection;
    use elaris_core::settings::TabLayout;
    const URL: &str = "https://shop.example/basket?item=1#top";
    for layout in [TabLayout::Vertical, TabLayout::Horizontal] {
        let (mut runtime, work) = window();
        let state = &mut runtime.state;
        state.set_tab_layout(layout);
        let beside = open_page(state, "https://beside.example/", work);
        let source = open_page(state, URL, ProfileId::DEFAULT);
        state.place_split_tab(beside, 1);
        state.activate(source);
        let home = state.browser.active_space();
        let split = *state.browser.splits().next().expect("the tabs are split");
        let tabs = state.browser.tabs().len();

        open_tab_menu(&mut runtime, source);
        let rows = crate::ui::components::menu::open_submenu(
            &mut runtime,
            "sidebar-context-menu",
            "Open in",
        );
        runtime.frame(0.516);
        runtime.frame(1.0);
        let row = |element: &elaris_ui::ElementInfo, name: &str| {
            element
                .key
                .as_deref()
                .is_some_and(|key| key.starts_with(&rows))
                && element.label.as_deref() == Some(name)
        };
        let elements = runtime.elements();
        let own = elements.iter().find(|element| row(element, "No Container"));
        assert!(own.is_none());
        let (x, y) = centre(&mut runtime, |element| row(element, "Work"));
        runtime.pointer_down(x, y);
        runtime.frame(0.0);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);

        let state = &runtime.state;
        assert!(state.context_menu().is_none(), "{layout:?}");
        assert_eq!(state.browser.tabs().len(), tabs + 1, "{layout:?}");
        let copy = state.browser.active_tab().unwrap();
        assert!(![source, beside].contains(&copy.id()), "{layout:?}");
        assert_eq!(copy.url, URL);
        assert_eq!((copy.space(), copy.profile()), (home, work));
        assert_eq!(copy.section(), TabSection::Regular);
        assert!(copy.container().is_none());
        assert!(!copy.can_go_back);

        let original = state.browser.tab(source).unwrap();
        assert_eq!(original.url, URL);
        assert_eq!(
            (original.space(), original.profile()),
            (home, ProfileId::DEFAULT)
        );
        assert_eq!(state.browser.space_profile(home), ProfileId::DEFAULT);
        assert!(
            state.browser.splits().any(|kept| *kept == split),
            "{layout:?}: the split keeps its panes and proportions"
        );
    }
}

/// From a tab of another profile, its space's own profile is as much a choice as any.
#[test]
fn opening_elsewhere_changes_space_only_when_chosen() {
    const URL: &str = "https://shop.example/";
    let (mut runtime, work) = window();
    let home = runtime.state.browser.active_space();
    let office = runtime
        .state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    let source = open_page(&mut runtime.state, URL, work);

    runtime.update(|state, tx| {
        state.open_in_container(ProfileId::DEFAULT, ContainerId::DEFAULT, URL, tx)
    });
    assert_eq!(active_owner(&runtime.state), (home, ProfileId::DEFAULT));

    runtime.update(|state, tx| {
        state.open_in_space(office, URL, tx);
    });
    assert_eq!(runtime.state.browser.active_space(), office);
    assert_eq!(active_owner(&runtime.state), (office, work));
    let source = runtime.state.browser.tab(source).unwrap();
    assert_eq!((source.space(), source.profile()), (home, work));
}

#[test]
fn open_in_refuses_an_unsafe_address_or_a_stale_choice() {
    const URL: &str = "https://shop.example/";
    let refused = |url: &str, change: &dyn Fn(&mut AppState, crate::tab::TabId)| {
        let (mut runtime, work) = window();
        let state = &mut runtime.state;
        let home = state.browser.active_space();
        state
            .browser
            .create_space("Office", None, None, work)
            .unwrap();
        let source = open_page(state, URL, ProfileId::DEFAULT);
        change(state, source);
        let tabs = state.browser.tabs().len();
        runtime.update(|state, tx| {
            state.copy_address(CopySource::Tab(source), URL, tx, |state, tx| {
                state.open_in_container(work, ContainerId::DEFAULT, url, tx);
            })
        });
        let state = &runtime.state;
        assert_eq!(state.browser.tabs().len(), tabs, "{url}");
        assert_eq!(state.browser.active_space(), home, "{url}");
        assert!(!state.toasts.shown.is_empty());
    };
    for url in [
        "https://user:secret@shop.example/",
        "https://user@shop.example/",
        "https://shop.example/\n",
        "file:///etc/hostname",
        "elaris://settings",
        "about:blank",
        "javascript:alert(1)",
        "data:text/html,hello",
        "blob:https://shop.example/1",
        "moz-extension://00000000-0000-4000-8000-000000000001/tab.html",
        "shop.example",
        "",
    ] {
        refused(url, &|_, _| {});
    }
    for gone in [ProfileState::Creating, ProfileState::Deleting] {
        refused(URL, &|state, _| state.profile_directory[1].state = gone);
    }
    refused(URL, &|state, _| state.profile_directory.truncate(1));
    refused(URL, &|state, source| {
        state.browser.close_tab(source);
    });
    refused(URL, &|state, _| state.mini = true);
}

/// The answer of a platform menu can arrive once another menu has taken its place, even one of the
/// same tab at the same point.
#[test]
fn a_native_tab_menu_answers_only_for_itself() {
    use crate::ui::components::menu::queued_native;
    let (mut runtime, work) = window();
    let first = open_page(
        &mut runtime.state,
        "https://first.example/",
        ProfileId::DEFAULT,
    );
    let second = open_page(
        &mut runtime.state,
        "https://second.example/",
        ProfileId::DEFAULT,
    );
    for newer in [first, second] {
        for answer in [Some("Work"), None] {
            open_tab_menu(&mut runtime, first);
            let stale = queued_native(&mut runtime);
            runtime.update(|state, _| state.dismiss_context_menu());
            open_tab_menu(&mut runtime, newer);
            let tabs = runtime.state.browser.tabs().len();
            runtime.update(|state, tx| stale.answer(state, answer, tx));
            let open = runtime.state.context_menu().and_then(|(tab, _)| tab);
            assert_eq!(open, Some(newer), "{answer:?}");
            assert_eq!(runtime.state.browser.tabs().len(), tabs);

            let current = queued_native(&mut runtime);
            runtime.update(|state, tx| current.answer(state, answer, tx));
            assert!(runtime.state.context_menu().is_none());
            let opened = runtime.state.browser.tabs().len() - tabs;
            assert_eq!(opened, usize::from(answer.is_some()));
            if answer.is_some() {
                assert_eq!(active_owner(&runtime.state).1, work);
            }
        }
    }
}

/// Every window draws and polls on one thread, and their menus can be at the same opening count.
#[test]
fn each_window_shows_and_answers_its_own_native_menu() {
    use crate::ui::components::menu::{native_row, with_native};
    let poll = |runtime: &mut Runtime<AppState>| {
        runtime.update(|state, tx| {
            crate::app::poll(state, 0.0, tx);
        });
    };
    let tabs = |runtime: &Runtime<AppState>| runtime.state.browser.tabs().len();
    let (mut first, _) = window();
    let (mut second, _) = window();
    let [first_tab, second_tab] = [&mut first, &mut second].map(|runtime| {
        open_page(
            &mut runtime.state,
            "https://site.example/",
            ProfileId::DEFAULT,
        )
    });

    with_native(|| {
        // The first window has queued its menu. The second has opened one that it has yet to draw.
        open_tab_menu(&mut first, first_tab);
        second.update(|state, tx| {
            state.open_context_menu(Some(second_tab), PointerPress { x: 120.0, y: 160.0 });
            crate::app::poll(state, 0.0, tx);
        });
        let opening = first.state.context_menu_opening();
        assert!(opening.is_some());
        assert_eq!(second.state.context_menu_opening(), opening);
        assert!(second.popup_menu().is_none());
        poll(&mut first);
        assert!(first.popup_menu().is_some());

        // A menu on screen in one window does not hold up the other's.
        second.frame(1.0);
        poll(&mut second);
        assert!(second.popup_menu().is_some());
    });

    second.resolve_popup(None).unwrap();
    assert!(second.state.context_menu().is_none());
    assert!(first.state.context_menu().is_some());
    let before = [tabs(&first), tabs(&second)];
    let menu = first.popup_menu().expect("the first menu still shows");
    let row = native_row(menu, "Duplicate").unwrap().to_owned();
    first.resolve_popup(Some(&row)).unwrap();
    assert!(first.state.context_menu().is_none());
    assert_eq!([tabs(&first), tabs(&second)], [before[0] + 1, before[1]]);
}

/// A native menu stays up while its tab loads another page or closes.
#[test]
fn a_tab_menu_copies_a_background_tab_but_not_a_page_it_has_left() {
    use crate::app::CopySource;
    const URL: &str = "https://shop.example/";
    let copies = |change: &dyn Fn(&mut AppState, crate::tab::TabId)| {
        let (mut runtime, work) = window();
        let tab = open_page(&mut runtime.state, URL, ProfileId::DEFAULT);
        open_page(&mut runtime.state, "https://front.example/", work);
        open_tab_menu(&mut runtime, tab);
        change(&mut runtime.state, tab);
        let tabs = runtime.state.browser.tabs().len();
        runtime.update(|state, tx| {
            state.copy_address(CopySource::Tab(tab), URL, tx, |state, tx| {
                state.open_in_container(work, ContainerId::DEFAULT, URL, tx)
            });
        });
        let state = &runtime.state;
        let copied = state.browser.tabs().len() > tabs;
        assert_eq!(state.context_menu().is_none(), copied);
        assert_eq!(state.toasts.shown.is_empty(), copied);
        copied
    };
    assert!(copies(&|_, _| {}));
    assert!(!copies(&|state, tab| {
        state.browser.tab_mut(tab).unwrap().url = "https://shop.example/paid".into();
    }));
    assert!(!copies(&|state, tab| {
        state.browser.close_tab(tab);
    }));
}

#[test]
fn open_in_skips_containers_being_deleted() {
    const TITLE: &str = "Open in";
    let (mut runtime, _) = window();
    let new_tab = runtime.state.browser.active_tab().unwrap().id();
    let page = open_page(
        &mut runtime.state,
        "https://shop.example/",
        ProfileId::DEFAULT,
    );
    open_tab_menu(&mut runtime, page);
    assert!(offers(&runtime, TITLE));
    open_tab_menu(&mut runtime, new_tab);
    assert!(offers(&runtime, TITLE));

    runtime.state.profile_directory[1].state = ProfileState::Deleting;
    open_tab_menu(&mut runtime, page);
    assert!(!offers(&runtime, TITLE));
}

#[test]
fn a_private_window_neither_offers_nor_takes_open_in() {
    const URL: &str = "https://shop.example/";
    let work = crate::profiles::other_profile_id();
    let mut state = AppState::new_private_window_with_url(URL);
    state.settings.glass_enabled = false;
    state.profile_directory = vec![info(ProfileId::DEFAULT, "Personal"), info(work, "Work")];
    let tab = state.browser.active_tab().unwrap().id();
    let mut runtime = Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        Env::new(false, 1.0),
    );
    open_tab_menu(&mut runtime, tab);
    assert!(!offers(&runtime, "Open in"));
    for profile in [ProfileId::DEFAULT, work] {
        runtime.update(|state, tx| state.open_in_container(profile, ContainerId::DEFAULT, URL, tx));
        assert_eq!(runtime.state.browser.tabs().len(), 1);
    }
}

/// Reopening a closed tab, or duplicating one, keeps the profile it browsed with, even in a
/// space of another.
#[test]
fn a_reopened_or_duplicated_tab_keeps_its_profile() {
    use crate::tab::TabSection;
    let (mut runtime, work) = window();
    let state = &mut runtime.state;
    let space = state.browser.active_space();
    let foreign = state
        .browser
        .restore_tab_into(
            "https://work.example/",
            "Work page",
            false,
            TabSection::Regular,
            space,
            work,
        )
        .unwrap();
    state.duplicate(foreign);
    assert_eq!(active_owner(state), (space, work));

    state.close(foreign);
    let reopened = state.reopen_recently_closed(0).expect("the tab reopens");
    assert_eq!(state.browser.tab(reopened).unwrap().profile(), work);
    assert_eq!(state.browser.tab(reopened).unwrap().space(), space);
}

const EXTENSION_PAGE: &str = "moz-extension://00000000-0000-4000-8000-000000000001/tab.html";

/// The New Tabs an extension's page may still replace.
fn awaiting(state: &AppState) -> Vec<crate::tab::TabId> {
    state
        .browser
        .tabs()
        .iter()
        .filter(|tab| tab.extension_page_wait != crate::tab::ExtensionPageWait::None)
        .map(crate::tab::Tab::id)
        .collect()
}

/// The New Tab the window started on, which waits too: it opened before any engine.
fn startup_tab(state: &AppState) -> crate::tab::TabId {
    let id = state.browser.active_tab().unwrap().id();
    assert_eq!(awaiting(state), [id]);
    id
}

fn new_tab_bindings() -> crate::engine::Update {
    crate::engine::Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
        new_tab: Some(EXTENSION_PAGE.into()),
        ..Default::default()
    })
}

/// The default profile's New Tab opens on the extension's page wherever it is picked, and no other
/// profile's does.
#[test]
fn a_picked_default_profile_opens_the_extension_new_tab_in_any_space() {
    let (mut runtime, work) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    let state = &mut runtime.state;
    let startup = startup_tab(state);
    state.browser.connect(engine);
    fake.updates.send(new_tab_bindings()).unwrap();
    state.browser.poll();
    let space = state.browser.active_space();
    let mut tx = Tx::default();
    for space_profile in [ProfileId::DEFAULT, work] {
        state.browser.set_space_profile(space, space_profile);

        state.open_in_container(
            ProfileId::DEFAULT,
            ContainerId::DEFAULT,
            "elaris://newtab",
            &mut tx,
        );
        assert_eq!(state.browser.active_tab().unwrap().url, EXTENSION_PAGE);
        assert_eq!(active_owner(state), (space, ProfileId::DEFAULT));
        assert!(!state.omnibox.open);

        state.open_in_container(work, ContainerId::DEFAULT, "elaris://newtab", &mut tx);
        assert!(state.browser.active_tab().unwrap().is_internal());
        assert_eq!(active_owner(state), (space, work));
        assert_eq!(awaiting(state), [startup]);
    }
}

/// Turned on for another container, an extension's page opens there and in no other.
#[test]
fn a_new_tab_opens_the_page_of_an_extension_turned_on_for_its_container() {
    use elaris_core::context::{ContainerId, ContextKey};
    const WORK_PAGE: &str = "moz-extension://00000000-0000-4000-8000-000000000002/tab.html";
    let (mut runtime, work) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    let state = &mut runtime.state;
    state.browser.connect(engine);
    let bindings = crate::engine::Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
        sessions: vec![elaris::ladybird::SessionBindings {
            container: Some(ContextKey::Persistent(work, ContainerId::DEFAULT)),
            new_tab: Some(WORK_PAGE.into()),
            new_tab_owner: Some("tabs".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    fake.updates.send(bindings).unwrap();
    state.browser.poll();
    state
        .browser
        .extension_access
        .set("tabs", work, ContainerId::DEFAULT, true);
    let space = state.browser.active_space();
    let mut tx = Tx::default();
    state.open_in_container(work, ContainerId::DEFAULT, "elaris://newtab", &mut tx);
    assert_eq!(state.browser.active_tab().unwrap().url, WORK_PAGE);
    assert_eq!(active_owner(state), (space, work));
    // Revoking one grant wins over a stale binding even while another grant remains.
    state
        .browser
        .extension_access
        .set("other", work, ContainerId::DEFAULT, true);
    state
        .browser
        .extension_access
        .set("tabs", work, ContainerId::DEFAULT, false);
    state.open_in_container(work, ContainerId::DEFAULT, "elaris://newtab", &mut tx);
    assert!(state.browser.active_tab().unwrap().is_internal());
    state.open_in_container(
        ProfileId::DEFAULT,
        ContainerId::DEFAULT,
        "elaris://newtab",
        &mut tx,
    );
    assert!(state.browser.active_tab().unwrap().is_internal());
}

#[test]
fn a_new_window_uses_an_already_running_containers_override_without_losing_its_owner() {
    use elaris_core::context::ContextKey;
    let root = tempfile::tempdir().unwrap();
    let host =
        crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path())).unwrap();
    let profile = ProfileId::DEFAULT;
    let university = host
        .services(profile)
        .unwrap()
        .lease()
        .create_container("University", "blue")
        .unwrap();
    let (engine, fake) = crate::engine::Engine::fake();
    fake.updates
        .send(crate::engine::Update::ExtensionBindings(
            elaris::ladybird::ExtensionBindings {
                sessions: vec![elaris::ladybird::SessionBindings {
                    container: Some(ContextKey::Persistent(profile, university)),
                    new_tab: Some(EXTENSION_PAGE.into()),
                    new_tab_owner: Some("tabs".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ))
        .unwrap();
    engine.updates_for(Vec::new, true);
    for typed in [false, true] {
        let mut state = AppState::new(None);
        state.change_extension_access(|access| access.set("tabs", profile, university, true));
        state.sync_extension_access();
        let space = state.browser.active_space();
        state
            .browser
            .set_space_container(space, Some(university.raw()));
        let mut tx = Tx::default();
        crate::app::new_tab(&mut state, &mut tx);
        if typed {
            state.omnibox.input.replace_text("query");
        }
        state.browser.connect(engine.clone());
        assert_eq!(state.finish_pending_new_tab(), !typed);
        let tab = state.browser.active_tab().unwrap();
        assert_eq!(tab.container_id(), university);
        assert_eq!(tab.is_internal(), typed);
        if !typed {
            assert_eq!(tab.url, EXTENSION_PAGE);
        }
        crate::app::unregister_window(state.window_id);
    }
}

#[test]
fn a_picked_default_profile_waits_for_the_extension_new_tab_in_any_space() {
    for foreign in [false, true] {
        let (mut runtime, work) = window();
        let (engine, fake) = crate::engine::Engine::fake();
        let state = &mut runtime.state;
        let startup = startup_tab(state);
        state.browser.connect(engine);
        let space = state.browser.active_space();
        if foreign {
            state.browser.set_space_profile(space, work);
        }
        let mut tx = Tx::default();
        state.open_in_container(work, ContainerId::DEFAULT, "elaris://newtab", &mut tx);
        assert_eq!(awaiting(state), [startup]);

        state.open_in_container(
            ProfileId::DEFAULT,
            ContainerId::DEFAULT,
            "elaris://newtab",
            &mut tx,
        );
        let tab = state.browser.active_tab().unwrap();
        let id = tab.id();
        assert!(tab.is_internal());
        crate::app::poll(state, 0.0, &mut tx);
        assert!(state.browser.active_tab().unwrap().is_internal());

        fake.updates.send(new_tab_bindings()).unwrap();
        crate::app::poll(state, 0.0, &mut tx);
        let tab = state.browser.active_tab().unwrap();
        assert_eq!((tab.id(), tab.url.as_str()), (id, EXTENSION_PAGE));
        assert_eq!(active_owner(state), (space, ProfileId::DEFAULT));
        assert!(!state.omnibox.open);
        assert_eq!(awaiting(state), [startup]);
    }
}

/// Every New Tab of the default profile left waiting gets the extension's page when it is next
/// shown, keeping its name and place. The tabs of other profiles keep their own page.
#[test]
fn new_tabs_left_waiting_open_the_extension_page_once_shown() {
    let (mut runtime, work) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    let state = &mut runtime.state;
    let startup = startup_tab(state);
    state.browser.connect(engine);
    let space = state.browser.active_space();
    state.browser.set_space_profile(space, work);
    let mut tx = Tx::default();
    let mut open = |state: &mut AppState, profile| {
        state.open_in_container(profile, ContainerId::DEFAULT, "elaris://newtab", &mut tx);
        state.browser.active_tab().unwrap().id()
    };
    let first = open(state, ProfileId::DEFAULT);
    let second = open(state, ProfileId::DEFAULT);
    let other = open(state, work);
    state.browser.rename_tab(first, "Mine");

    let mut tx = Tx::default();
    fake.updates.send(new_tab_bindings()).unwrap();
    crate::app::poll(state, 0.0, &mut tx);
    // Typed in the tab on screen, not in the ones waiting.
    state.omnibox.input.replace_text("query");
    crate::app::poll(state, 0.0, &mut tx);
    assert!(state.browser.tab(other).unwrap().is_internal());
    // In sidebar order, where a New Tab goes on top.
    assert_eq!(awaiting(state), [second, first, startup]);

    for id in [first, second, startup] {
        assert!(state.browser.tab(id).unwrap().is_internal());
        state.browser.activate_tab(id);
        crate::app::poll(state, 0.0, &mut tx);
        let tab = state.browser.active_tab().unwrap();
        assert_eq!((tab.id(), tab.url.as_str()), (id, EXTENSION_PAGE));
        assert_eq!(active_owner(state), (space, ProfileId::DEFAULT));
        assert!(!state.omnibox.open);
    }
    let named = state.browser.tab(first).unwrap();
    assert_eq!(named.custom_title(), Some("Mine"));
    assert_eq!(state.browser.tab(second).unwrap().custom_title(), None);
    assert!(awaiting(state).is_empty());
}

/// Once the engine first names no page, an extension installed later never takes over a New Tab
/// that was off screen then.
#[test]
fn a_hidden_new_tab_ignores_an_extension_installed_after_the_first_answer() {
    let (mut runtime, _) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    let state = &mut runtime.state;
    let hidden = startup_tab(state);
    state.browser.connect(engine);
    let mut tx = Tx::default();
    state.open_in_container(
        ProfileId::DEFAULT,
        ContainerId::DEFAULT,
        "elaris://newtab",
        &mut tx,
    );
    let first = crate::engine::Update::ExtensionBindings(Default::default());
    fake.updates.send(first).unwrap();
    crate::app::poll(state, 0.0, &mut tx);
    assert_eq!(awaiting(state), [hidden]);

    fake.updates.send(new_tab_bindings()).unwrap();
    crate::app::poll(state, 0.0, &mut tx);
    state.browser.activate_tab(hidden);
    crate::app::poll(state, 0.0, &mut tx);
    assert!(state.browser.tab(hidden).unwrap().is_internal());
    assert!(awaiting(state).is_empty());
}

/// A window opened after an extension was installed still starts on its page.
#[test]
fn a_window_opened_after_an_installation_starts_on_the_extension_page() {
    let (engine, fake) = crate::engine::Engine::fake();
    let (mut earlier, _) = window();
    earlier.state.browser.connect(engine.clone());
    for bindings in [
        crate::engine::Update::ExtensionBindings(Default::default()),
        new_tab_bindings(),
    ] {
        fake.updates.send(bindings).unwrap();
        earlier.state.browser.poll();
    }

    let (mut runtime, _) = window();
    let state = &mut runtime.state;
    let startup = startup_tab(state);
    state.browser.connect(engine);
    crate::app::poll(state, 0.0, &mut Tx::default());
    assert_eq!(state.browser.tab(startup).unwrap().url, EXTENSION_PAGE);
}

#[test]
fn a_waiting_new_tab_that_was_used_or_closed_keeps_its_own_page() {
    let (mut runtime, _) = window();
    let (engine, fake) = crate::engine::Engine::fake();
    let state = &mut runtime.state;
    let startup = startup_tab(state);
    state.browser.connect(engine);
    let mut tx = Tx::default();
    let mut open = |state: &mut AppState| {
        state.open_in_container(
            ProfileId::DEFAULT,
            ContainerId::DEFAULT,
            "elaris://newtab",
            &mut tx,
        );
        state.browser.active_tab().unwrap().id()
    };
    let typed = open(state);
    state.omnibox.input.replace_text("query");
    crate::app::poll(state, 0.0, &mut Tx::default());
    let navigated = open(state);
    let address = "https://site.example/";
    state.browser.navigate(navigated, address).unwrap();
    let closed = open(state);
    state.close(closed);

    fake.updates.send(new_tab_bindings()).unwrap();
    for id in [typed, navigated] {
        state.browser.activate_tab(id);
        crate::app::poll(state, 0.0, &mut Tx::default());
    }
    assert!(state.browser.tab(typed).unwrap().is_internal());
    assert_eq!(state.browser.tab(navigated).unwrap().url, address);
    assert!(state.browser.tab(closed).is_none());
    assert_eq!(awaiting(state), [startup]);
}

#[test]
fn a_private_new_tab_never_waits_for_the_extension_page() {
    let mut state = AppState::new_private_window();
    crate::app::new_tab(&mut state, &mut Tx::default());
    assert!(state.browser.active_tab().unwrap().is_internal());
    assert!(awaiting(&state).is_empty());
}
