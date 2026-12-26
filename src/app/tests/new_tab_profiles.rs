// SPDX-License-Identifier: GPL-3.0-only

//! The New Tab button's choice of profile, and where a tab of another profile goes.

use super::*;
use elaris_core::context::ProfileId;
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

fn press_new_tab_button(runtime: &mut Runtime<AppState>) {
    press_key(runtime, "new-tab");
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
fn the_new_tab_menu_opens_a_tab_in_the_chosen_profile_in_this_space() {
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
        element.label.as_deref() == Some("New Tab in Work")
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

#[test]
fn asking_for_a_profile_turns_a_click_on_new_tab_into_the_menu() {
    let (mut runtime, _) = window();
    let tabs = runtime.state.browser.tabs().len();
    press_new_tab_button(&mut runtime);
    assert_eq!(runtime.state.browser.tabs().len(), tabs);
    assert!(runtime.state.omnibox.open);
    runtime.state.omnibox.close();

    runtime.update(|state, _| state.set_ask_new_tab_profile(true));
    press_new_tab_button(&mut runtime);
    assert!(runtime.state.new_tab_menu_open());
    assert_eq!(runtime.state.browser.tabs().len(), tabs);

    // The shortcut never asks.
    runtime.update(|state, tx| {
        state.dismiss_context_menu();
        crate::app::new_tab(state, tx);
    });
    assert_eq!(runtime.state.browser.tabs().len(), tabs + 1);
    assert_eq!(active_owner(&runtime.state).1, ProfileId::DEFAULT);
}

/// The strip's button and the toolbar's offer the same choice as the sidebar's.
#[test]
fn every_new_tab_button_offers_the_profiles() {
    use elaris_core::settings::{TabLayout, ToolbarArea, ToolbarItem};
    for (layout, key) in [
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

        runtime.update(|state, _| {
            state.dismiss_context_menu();
            state.set_ask_new_tab_profile(true);
        });
        runtime.frame(1.0);
        press_key(&mut runtime, key);
        assert!(runtime.state.new_tab_menu_open(), "{layout:?} {key}");
        assert_eq!(runtime.state.browser.tabs().len(), tabs);
    }
}

#[test]
fn a_tab_of_another_profile_goes_to_that_profiles_space_only_when_set() {
    let (mut runtime, work) = window();
    let home = runtime.state.browser.active_space();
    let office = runtime
        .state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();

    runtime.update(|state, tx| state.new_tab_in_profile(work, tx));
    assert_eq!(active_owner(&runtime.state), (home, work));

    runtime.update(|state, tx| {
        state.set_profile_tabs_in_own_space(true);
        state.new_tab_in_profile(work, tx);
    });
    assert_eq!(runtime.state.browser.active_space(), office);
    assert_eq!(active_owner(&runtime.state), (office, work));

    // A profile with no space of its own keeps the tab where it was asked for.
    runtime.update(|state, tx| state.new_tab_in_profile(ProfileId::DEFAULT, tx));
    assert_eq!(runtime.state.browser.active_space(), home);
    runtime.update(|state, tx| {
        state.browser.set_space_profile(home, work);
        state.new_tab_in_profile(ProfileId::DEFAULT, tx);
    });
    assert_eq!(active_owner(&runtime.state).1, ProfileId::DEFAULT);
}

#[test]
fn a_window_with_one_profile_keeps_the_sidebar_menu_on_new_tab() {
    let (mut runtime, _) = window();
    runtime.state.profile_directory.truncate(1);
    runtime.update(|state, tx| {
        crate::app::open_new_tab_menu(state, PointerPress { x: 40.0, y: 200.0 }, tx);
    });
    assert!(runtime.state.context_menu().is_some());
    assert!(!runtime.state.new_tab_menu_open());
}

#[test]
fn only_a_tab_of_another_profile_than_its_space_shows_its_owner_badge() {
    use elaris_core::settings::TabLayout;
    owner_badges_in(TabLayout::Vertical, |id| format!("tab-{}", id.raw()));
    owner_badges_in(TabLayout::Horizontal, crate::ui::horizontal_tabs::key);
}

fn owner_badges_in(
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
        let key = format!("tab-profile-{}", id.raw());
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

/// A folded pane and a pinned tab shown as its icon keep the badge, clear of their buttons.
#[test]
fn a_tab_shown_as_its_icon_keeps_its_owner_badge() {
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
    let badge = |id: TabId| format!("tab-profile-{}", id.raw());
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
        let mark = shown(&mut runtime, badge(foreign)).expect("a folded pane is badged");
        for button in ["close", "audio"] {
            let button = shown(&mut runtime, format!("{button}-{}", foreign.raw())).unwrap();
            let ([x, _, w, _], [left, ..]) = (mark.rect, button.rect);
            assert!(x + w <= left, "{layout:?}: {mark:?} {button:?}");
        }
        if layout == TabLayout::Vertical {
            continue;
        }

        for id in [own, foreign, alone] {
            let browser = &mut runtime.state.browser;
            browser.move_tab_to(id, TabSection::Pinned, 0).unwrap();
        }
        for active in [own, foreign] {
            runtime.state.browser.activate_tab(active);
            assert!(shown(&mut runtime, badge(own)).is_none());
            assert!(shown(&mut runtime, badge(foreign)).is_some());
            assert!(shown(&mut runtime, badge(alone)).is_some());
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

        state.new_tab_in_profile(ProfileId::DEFAULT, &mut tx);
        assert_eq!(state.browser.active_tab().unwrap().url, EXTENSION_PAGE);
        assert_eq!(active_owner(state), (space, ProfileId::DEFAULT));
        assert!(!state.omnibox.open);

        state.new_tab_in_profile(work, &mut tx);
        assert!(state.browser.active_tab().unwrap().is_internal());
        assert_eq!(active_owner(state), (space, work));
        assert_eq!(awaiting(state), [startup]);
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
        state.new_tab_in_profile(work, &mut tx);
        assert_eq!(awaiting(state), [startup]);

        state.new_tab_in_profile(ProfileId::DEFAULT, &mut tx);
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
        state.new_tab_in_profile(profile, &mut tx);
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
    state.new_tab_in_profile(ProfileId::DEFAULT, &mut tx);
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
        state.new_tab_in_profile(ProfileId::DEFAULT, &mut tx);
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
