// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{Command, Engine, FakeEngine, TabUpdate, Update, ViewCommand};
use crate::tab::TabId;
use elaris::engine_api::{LinkClick, MouseKind, PageMenu};
use elaris_core::settings::PeekClick;
use elaris_ui::{Env, Key, KeyEvent, Mods, PointerButton, Runtime};

const PAGE: [f32; 2] = [700.0, 400.0];

fn window(private: bool) -> (Runtime<AppState>, FakeEngine, TabId) {
    let mut state = if private {
        let mut state = AppState::new(None);
        state.make_private();
        state.browser.open_tab("source.example").unwrap();
        state
    } else {
        AppState::new(Some("source.example"))
    };
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    let mut runtime = Runtime::new(
        state,
        super::site_controls::window_with_site_controls,
        (1080.0, 720.0),
        Env::new(false, 1.0),
    );
    runtime.frame(0.0);
    runtime.frame(0.016);
    fake.commands.try_iter().for_each(drop);
    (runtime, fake, tab)
}

/// Right-clicks the page. Returns the press the engine was sent, which its menu carries back.
fn right_click(runtime: &mut Runtime<AppState>, fake: &FakeEngine) -> u64 {
    runtime.secondary_down(PAGE[0], PAGE[1]);
    runtime.secondary_up(PAGE[0], PAGE[1]);
    // Rune delivers the press on the next frame; the engine answers after that.
    runtime.frame(0.05);
    let presses: Vec<_> = fake
        .commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::Mouse(event)) if event.press != 0 => Some(event.press),
            _ => None,
        })
        .collect();
    assert_eq!(presses.len(), 1, "only the press itself is numbered");
    presses[0]
}

/// Lets the window handle what the engine reports, all in one poll.
fn poll(runtime: &mut Runtime<AppState>, fake: &FakeEngine, updates: Vec<Update>) {
    for update in updates {
        fake.updates.send(update).unwrap();
    }
    runtime.update_if(|state, tx| crate::app::poll(state, 0.5, tx));
}

/// Right-clicks the page and opens the menu the engine answers with.
fn open_menu(runtime: &mut Runtime<AppState>, fake: &FakeEngine, tab: TabId, menu: PageMenu) {
    let press = right_click(runtime, fake);
    let menu = PageMenu { press, ..menu };
    fake.updates.send(Update::ContextMenu(tab, menu)).unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    for step in 1..20 {
        runtime.frame(0.1 + f64::from(step) * 0.016);
    }
    fake.commands.try_iter().for_each(drop);
}

fn labels(runtime: &Runtime<AppState>) -> Vec<String> {
    runtime
        .elements()
        .into_iter()
        .filter(|element| {
            element.role == "menuitem"
                && !element.exiting
                && element
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("page-context-menu"))
        })
        .filter_map(|element| element.label)
        .collect()
}

fn choose(runtime: &mut Runtime<AppState>, label: &str) {
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| {
            element.role.starts_with("menuitem") && element.label.as_deref() == Some(label)
        })
        .unwrap_or_else(|| panic!("no {label} in {:?}", labels(runtime)))
        .rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(1.0);
}

pub(super) fn link(url: &str) -> PageMenu {
    PageMenu {
        request: 7,
        press: 0,
        key_point: None,
        url: url.to_owned(),
        image: false,
        copyable_image: false,
        can_inspect_element: false,
        editable: false,
        selection: String::new(),
        has_highlight_range: false,
        highlight_url: None,
        media: None,
        extensions: Vec::new(),
    }
}

#[test]
fn mini_windows_take_prepared_links_and_popup_windows_but_not_regular_tabs() {
    let (mut runtime, fake, source) = window(false);
    let url = "https://login.example/";
    for update in [
        Update::MiniLink(source, url.into(), 31),
        Update::Popup(source, 32, true, true),
        Update::Popup(source, 33, true, false),
    ] {
        fake.updates.send(update).unwrap();
    }
    let polled = runtime.state.browser.poll();
    assert_eq!(polled.mini_links, [(source, url.into(), 31)]);
    assert_eq!(polled.popups, [(source, 32, true)]);
    assert_eq!(runtime.state.browser.tabs().len(), 2);
}

#[test]
fn a_link_opens_in_another_window_split_view_or_peek_and_saves() {
    let (mut runtime, fake, tab) = window(false);
    open_menu(&mut runtime, &fake, tab, link("https://target.example/a"));
    assert_eq!(
        labels(&runtime),
        [
            "Open Link in New Tab",
            "Open Link in New Window",
            "Open Link in Split View",
            "Open Link in Incognito Window",
            "Open Link in Mini Window",
            "Peek Link",
            "Save Link As…",
            "Copy Link Address",
        ]
    );

    choose(&mut runtime, "Peek Link");
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(sent.contains(&Command::View(tab, ViewCommand::PeekContext(7))));
    // Ladybird answers as it does a Shift click, and Peek opens.
    fake.updates
        .send(Update::Peek(tab, "https://target.example/a".into(), 9))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 1.1, tx));
    runtime.frame(1.1);
    assert!(runtime.state.browser.peek.is_some());
}

/// The new tab loads the bare address: the source page never prepares the link for it, which would
/// send its referrer and opener along.
#[test]
fn a_link_opens_in_another_profile_without_the_page_it_was_on() {
    use elaris_core::context::{ContainerId, ContextKey, ProfileId};
    use elaris_core::profiles::{ProfileInfo, ProfileState};
    const TARGET: &str = "https://target.example/a";
    let work = crate::profiles::other_profile_id();
    for (url, offered) in [
        (TARGET, true),
        ("https://user:secret@target.example/a", false),
        ("file:///tmp/a.html", false),
    ] {
        let (mut runtime, fake, tab) = window(false);
        let state = &mut runtime.state;
        state.settings.containers_enabled = true;
        state.profile_directory = [(ProfileId::DEFAULT, "Personal"), (work, "Work")]
            .map(|(id, name)| ProfileInfo {
                id,
                name: name.into(),
                state: ProfileState::Active,
                color: None,
                icon: None,
            })
            .to_vec();
        state.browser.add_profile(work, None);
        // A tab of Work, so the window keeps that profile open.
        let space = state.browser.active_space();
        state
            .browser
            .restore_tab_into(
                "https://work.example/",
                "Work page",
                true,
                crate::tab::TabSection::Regular,
                space,
                work,
            )
            .unwrap();
        let source_url = state.browser.tab(tab).unwrap().url.clone();
        open_menu(&mut runtime, &fake, tab, link(url));
        assert_eq!(
            labels(&runtime).contains(&"Open in".to_owned()),
            offered,
            "{url}"
        );
        if !offered {
            continue;
        }

        crate::ui::components::menu::open_submenu(&mut runtime, "page-context-menu", "Open in");
        runtime.frame(0.5);
        runtime.frame(0.9);
        choose(&mut runtime, "Work");
        let browser = &runtime.state.browser;
        let opened = browser.active_tab().unwrap();
        assert_ne!(opened.id(), tab);
        assert_eq!((opened.url.as_str(), opened.profile()), (TARGET, work));
        assert_eq!(browser.tab(tab).unwrap().url, source_url);
        assert_eq!(browser.tab(tab).unwrap().profile(), ProfileId::DEFAULT);
        let sent: Vec<_> = fake.commands.try_iter().collect();
        assert!(sent.iter().any(|command| matches!(
            command,
            Command::Open(page, _, context, ..)
                if *page == opened.id()
                    && context.key == ContextKey::Persistent(work, ContainerId::DEFAULT)
        )));
        assert!(!sent.iter().any(|command| matches!(
            command,
            Command::View(
                _,
                ViewCommand::OpenContext { .. } | ViewCommand::LoadPrepared { .. }
            )
        )));
    }
}

/// Neither a local file nor the sign-in details in an address leave the container they are in.
#[test]
fn only_web_links_without_sign_in_details_open_in_a_container() {
    use elaris_core::context::{ContainerId, ProfileId};
    for (url, offered) in [
        ("https://target.example/a", true),
        ("https://user:secret@target.example/a", false),
        ("https://user@target.example/a", false),
        ("file:///tmp/a.html", false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::storage::Paths::for_profile_root(root.path());
        let host = crate::profiles::host(paths).unwrap();
        let home = ProfileId::DEFAULT;
        let lease = host.services(home).unwrap().lease();
        let container = lease.create_container("Mail", "blue").unwrap();
        let (mut runtime, fake, tab) = window(false);
        runtime.state.settings.containers_enabled = true;
        open_menu(&mut runtime, &fake, tab, link(url));
        let rows = labels(&runtime);
        let offers = |label: &str| rows.iter().any(|row| row == label);
        assert_eq!(offers("Open in"), offered, "{url}");
        assert!(offers("Open Link in New Tab"), "{url}");
        assert_eq!(offers("Save Link As…"), url.starts_with("https:"), "{url}");

        for id in [ContainerId::DEFAULT, container] {
            let before = runtime.state.browser.tabs().len();
            runtime.update(|state, tx| state.open_in_container(home, id, url, tx));
            let state = &runtime.state;
            let opened = state.browser.tabs().len() - before;
            assert_eq!(opened, usize::from(offered), "{url}");
            if !offered {
                assert_eq!(state.browser.active_tab().unwrap().id(), tab);
                assert_eq!(
                    state.toasts.shown.last().unwrap().toast.message,
                    "Could not open this page with the selected container"
                );
            }
        }
        let new_tab = elaris_session::internal::InternalPage::NewTab.address();
        runtime.update(|state, tx| state.open_in_container(home, container, new_tab, tx));
        let opened = runtime.state.browser.active_tab().unwrap();
        assert_eq!(opened.url, new_tab);
        assert_eq!(opened.container_id(), container);
        crate::app::unregister_window(runtime.state.window_id);
    }
}

fn key_menu(tab: TabId) -> Update {
    let menu = PageMenu {
        key_point: Some([60, 90]),
        ..link("https://target.example/a")
    };
    Update::ContextMenu(tab, menu)
}

#[test]
fn a_menu_key_replaces_a_pending_right_click() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    let press = right_click(&mut runtime, &fake);
    let pointer = PageMenu {
        press,
        ..link("https://target.example/b")
    };
    if cfg!(target_os = "macos") {
        press_key(&mut runtime, Key::ContextMenu);
    } else {
        runtime.key(KeyEvent {
            key: Key::Function(10),
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        runtime.frame(0.3);
    }
    poll(&mut runtime, &fake, vec![Update::ContextMenu(tab, pointer)]);
    assert!(!runtime.state.page_menu.open());
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(runtime.state.page_menu_answers(tab, 7));
}

/// Gives the active page the keyboard. Returns its rect in the window.
fn focus_page(runtime: &mut Runtime<AppState>) -> [f32; 4] {
    let key = crate::ui::viewport::page_focus_key(&runtime.state.browser);
    runtime.update(|_, tx| tx.focus(key, false));
    runtime.frame(0.25);
    let page = runtime.elements().into_iter();
    let mut page = page.filter(|element| element.key.as_deref() == Some(key));
    page.next().unwrap().rect
}

fn press_key(runtime: &mut Runtime<AppState>, key: Key) {
    let mods = Mods::default();
    runtime.key(KeyEvent { key, mods });
    runtime.frame(0.3);
}

/// What the engine is told to do with a link clicked with `mods` held.
fn link_click(
    runtime: &mut Runtime<AppState>,
    fake: &FakeEngine,
    tab: TabId,
    mods: Mods,
) -> LinkClick {
    fake.commands.try_iter().for_each(drop);
    runtime.update(|state, _| {
        for kind in [MouseKind::Down, MouseKind::Up] {
            let point = [20.0, 20.0];
            let button = PointerButton::Primary;
            state.browser.drag_page(tab, kind, point, button, mods, 1);
        }
    });
    let events = fake
        .commands
        .try_iter()
        .filter_map(|command| match command {
            Command::View(_, ViewCommand::Mouse(event)) => Some(event),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [press, release] = events[..] else {
        panic!("expected a press and a release: {events:?}");
    };
    // The page is told the keys that were really held.
    assert_eq!(release.modifiers, crate::input::modifiers(mods));
    assert_eq!(press.link_click, LinkClick::Engine);
    release.link_click
}

#[test]
fn a_choice_made_in_another_window_applies_from_the_next_click() {
    let (mut runtime, fake, tab) = window(false);
    let mut settings = runtime.state.settings.clone();
    settings.peek_click = PeekClick::Off;
    settings.switch_to_link_tabs = true;
    runtime.state.shared.publish_settings(&settings);
    poll(&mut runtime, &fake, vec![]);
    assert!(runtime.state.browser.switch_to_link_tabs);
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    assert_eq!(
        link_click(&mut runtime, &fake, tab, shift),
        LinkClick::Window
    );
}

#[test]
fn a_private_window_keeps_links_private_and_saves_nothing() {
    let (mut runtime, fake, tab) = window(true);
    open_menu(&mut runtime, &fake, tab, link("https://target.example/a"));
    let labels = labels(&runtime);
    assert!(
        labels
            .iter()
            .any(|label| label == "Open Link in New Window")
    );
    assert!(
        !labels
            .iter()
            .any(|label| label == "Open Link in Incognito Window")
    );
    assert!(!labels.iter().any(|label| label == "Save Link As…"));
}

#[test]
fn a_native_highlight_cannot_copy_after_navigation_or_over_a_newer_menu() {
    use crate::ui::components::menu::queued_native;
    for navigate in [false, true] {
        let (mut runtime, fake, tab) = window(false);
        let clipboard = elaris_ui::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        let menu = PageMenu {
            has_highlight_range: true,
            highlight_url: Some("https://source.example/#:~:text=old".into()),
            ..link("https://target.example/")
        };
        open_menu(&mut runtime, &fake, tab, menu);
        let stale = queued_native(&mut runtime);
        if navigate {
            let commit = TabUpdate::NavigationCommitted("https://next.example/".into());
            poll(&mut runtime, &fake, vec![Update::Tab(tab, commit)]);
        } else {
            runtime.update(|state, _| state.dismiss_page_menu());
            runtime.frame(1.0);
            open_menu(
                &mut runtime,
                &fake,
                tab,
                PageMenu {
                    request: 8,
                    ..link("")
                },
            );
        }
        runtime.update(|state, tx| stale.answer(state, Some("Copy Link to Highlight"), tx));
        runtime.frame(1.1);
        assert!(clipboard.text().is_none());
        assert_eq!(runtime.state.page_menu_answers(tab, 8), !navigate);
    }
}

#[test]
fn closing_history_drops_entries_and_rejects_replies_from_older_menus() {
    let (mut runtime, fake, id) = window(false);
    let point = elaris_ui::PointerPress { x: 100.0, y: 100.0 };
    let items = || {
        vec![elaris::engine_api::NavigationItem {
            step: 1,
            url: "https://old.example".into(),
        }]
    };
    let mut request = 0;
    runtime.update(|state, _| {
        request = state.browser.tab_mut(id).unwrap().clear_navigation_items();
        state.navigation_menu = Some((id, point));
    });
    fake.updates
        .send(Update::Tab(
            id,
            crate::engine::TabUpdate::NavigationItems {
                request,
                items: items(),
            },
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 1.0, tx));
    assert_eq!(
        runtime
            .state
            .browser
            .tab(id)
            .unwrap()
            .navigation_items
            .len(),
        1
    );
    runtime.update(|state, _| state.dismiss_navigation_menu());
    let tab = runtime.state.browser.tab(id).unwrap();
    assert_eq!(tab.navigation_items.capacity(), 0);
    // A late reply to the closed menu keeps nothing.
    fake.updates
        .send(Update::Tab(
            id,
            crate::engine::TabUpdate::NavigationItems {
                request,
                items: items(),
            },
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 1.05, tx));
    assert!(
        runtime
            .state
            .browser
            .tab(id)
            .unwrap()
            .navigation_items
            .is_empty()
    );

    runtime.update(|state, _| {
        state.browser.tab_mut(id).unwrap().clear_navigation_items();
        state.navigation_menu = Some((id, point));
    });
    fake.updates
        .send(Update::Tab(
            id,
            crate::engine::TabUpdate::NavigationItems {
                request,
                items: items(),
            },
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 1.1, tx));
    assert!(
        runtime
            .state
            .browser
            .tab(id)
            .unwrap()
            .navigation_items
            .is_empty()
    );
    let request = runtime.state.browser.tab(id).unwrap().navigation_request;
    fake.updates
        .send(Update::Tab(
            id,
            crate::engine::TabUpdate::NavigationItems {
                request,
                items: items(),
            },
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 1.2, tx));
    assert_eq!(
        runtime
            .state
            .browser
            .tab(id)
            .unwrap()
            .navigation_items
            .len(),
        1
    );
}
