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
fn page_menu_ends_with_view_page_source_then_inspect_element() {
    let (mut runtime, fake, tab) = window(false);
    let mut menu = link("");
    menu.can_inspect_element = true;
    open_menu(&mut runtime, &fake, tab, menu);
    let rows = labels(&runtime);
    assert!(
        rows.ends_with(&["View Page Source".into(), "Inspect Element".into()]),
        "{rows:?}"
    );
}

#[test]
fn inspect_element_opens_devtools_at_the_page_menu_target() {
    let (mut runtime, fake, tab) = window(false);
    let mut menu = link("https://target.example/a");
    menu.can_inspect_element = true;
    open_menu(&mut runtime, &fake, tab, menu);
    choose(&mut runtime, "Inspect Element");
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::View(id, ViewCommand::DevTools(0, elaris::engine_api::devtools::Command::Open { context: true })) if id == tab
    )));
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

/// A native menu stays up while the window moves on, so its choice can arrive for a link that is no
/// longer the one on screen.
#[test]
fn a_link_is_copied_only_while_its_own_menu_is_open_over_its_page() {
    use crate::app::CopySource;
    const TARGET: &str = "https://target.example/a";
    let copies = |request: u64, change: &dyn Fn(&mut AppState)| {
        let (mut runtime, fake, tab) = window(false);
        open_menu(&mut runtime, &fake, tab, link(TARGET));
        change(&mut runtime.state);
        let open = runtime.state.page_menu.open();
        let source = CopySource::Link { tab, request };
        let mut copied = false;
        runtime.update(|state, tx| {
            state.copy_address(source, TARGET, tx, |_, _| copied = true);
        });
        let state = &runtime.state;
        assert_eq!(state.page_menu.open(), open);
        assert_eq!(state.toasts.shown.is_empty(), copied);
        copied
    };
    assert!(copies(7, &|_| {}));
    assert!(!copies(6, &|_| {}), "a newer menu is open");
    assert!(!copies(7, &AppState::dismiss_page_menu));
    assert!(!copies(7, &|state| state.omnibox.open = true));
    assert!(!copies(7, &|state| {
        let other = state.browser.open_tab("another.example").unwrap();
        state.browser.activate_tab(other);
    }));
}

/// The answer of a platform menu can arrive once another menu has taken its place. Neither its
/// rows nor its dismissal may touch that one.
#[test]
fn a_native_page_menu_answers_only_for_itself() {
    use crate::ui::components::menu::queued_native;
    let root = tempfile::tempdir().unwrap();
    let paths = crate::storage::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let services = host.services(elaris_core::context::ProfileId::DEFAULT);
    let _lease = services.unwrap().lease();
    let (mut runtime, fake, tab) = window(false);
    runtime.state.settings.containers_enabled = true;
    let opens = |fake: &FakeEngine, request| {
        fake.commands.try_iter().any(|command| {
            command
                == Command::View(
                    tab,
                    ViewCommand::OpenContext {
                        request,
                        new_tab: true,
                    },
                )
        })
    };

    for answer in [Some("Open Link in New Tab"), Some("New Container…"), None] {
        open_menu(&mut runtime, &fake, tab, link("https://target.example/a"));
        let stale = queued_native(&mut runtime);
        runtime.update(|state, _| state.dismiss_page_menu());
        runtime.frame(1.0);
        let newer = PageMenu {
            request: 8,
            ..link("https://newer.example/")
        };
        open_menu(&mut runtime, &fake, tab, newer);
        runtime.state.toasts.shown.clear();

        runtime.update(|state, tx| stale.answer(state, answer, tx));
        assert!(!opens(&fake, 7), "{answer:?}");
        let state = &runtime.state;
        assert!(state.page_menu_answers(tab, 8), "{answer:?}");
        assert!(state.container_editor.is_none(), "{answer:?}");
        assert_eq!(state.toasts.shown.is_empty(), answer.is_none());

        // The newer menu still answers for itself.
        let current = queued_native(&mut runtime);
        runtime.update(|state, tx| current.answer(state, answer, tx));
        assert_eq!(opens(&fake, 8), answer == Some("Open Link in New Tab"));
        let state = &mut runtime.state;
        assert!(!state.page_menu.open(), "{answer:?}");
        let editing = state.container_editor.is_some();
        assert_eq!(editing, answer == Some("New Container…"));
        runtime.update(|state, _| state.close_container_editor());
        runtime.frame(1.0);
    }
    crate::app::unregister_window(runtime.state.window_id);
}

/// The link belongs to the document it was on, so a reload of the same address ends its menu too.
#[test]
fn a_navigation_ends_the_menu_of_the_page_it_leaves() {
    use crate::app::CopySource;
    const TARGET: &str = "https://target.example/a";
    let committed =
        |tab, url: &str| Update::Tab(tab, TabUpdate::NavigationCommitted(url.to_owned()));
    let copies = |runtime: &mut Runtime<AppState>, tab| {
        let mut copied = false;
        runtime.update(|state, tx| {
            let source = CopySource::Link { tab, request: 7 };
            state.copy_address(source, TARGET, tx, |_, _| copied = true);
        });
        copied
    };

    for reload in [true, false] {
        let (mut runtime, fake, tab) = window(false);
        let here = runtime.state.browser.tab(tab).unwrap().url.clone();
        poll(&mut runtime, &fake, vec![committed(tab, &here)]);
        open_menu(&mut runtime, &fake, tab, link(TARGET));
        assert!(copies(&mut runtime, tab));
        let to = if reload {
            here
        } else {
            "https://next.example/".to_owned()
        };
        poll(&mut runtime, &fake, vec![committed(tab, &to)]);
        assert!(!runtime.state.page_menu.open(), "{to}");
        assert!(!copies(&mut runtime, tab), "{to}");
    }

    // The press was on the page that left, whether its menu arrives after the commit, in the
    // same poll or later, or just before it.
    let (mut runtime, fake, tab) = window(false);
    for order in ["menu later", "commit first", "menu first"] {
        let press = right_click(&mut runtime, &fake);
        let menu = PageMenu {
            press,
            ..link(TARGET)
        };
        let menu = Update::ContextMenu(tab, menu);
        let commit = committed(tab, "https://next.example/");
        let polls = match order {
            "menu later" => vec![vec![commit], vec![menu]],
            "commit first" => vec![vec![commit, menu]],
            _ => vec![vec![menu, commit]],
        };
        for updates in polls {
            poll(&mut runtime, &fake, updates);
        }
        assert!(!runtime.state.page_menu.open(), "{order}");
        assert!(!copies(&mut runtime, tab), "{order}");
    }

    // Another tab's page is no part of it.
    let other = runtime.state.browser.open_tab("other.example").unwrap();
    open_menu(&mut runtime, &fake, tab, link(TARGET));
    poll(
        &mut runtime,
        &fake,
        vec![committed(other, "https://next.example/")],
    );
    assert!(runtime.state.page_menu.open());
    assert!(copies(&mut runtime, tab));
}

/// Asks for Reader View on `tab` and returns the article the engine answers with.
fn article(runtime: &mut Runtime<AppState>, fake: &FakeEngine, tab: TabId) -> Update {
    let page = runtime.state.browser.tab_mut(tab).unwrap();
    page.engine.pending_load = None;
    page.update(TabUpdate::NavigationCommitted(
        "https://example.com/".into(),
    ));
    page.update(TabUpdate::Loading(false));
    page.reader = crate::browser::reader::Reader::Ready;
    runtime.state.browser.request_reader(tab);
    let token = fake.commands.try_iter().find_map(|command| match command {
        Command::View(_, ViewCommand::RequestReader(token)) => Some(token),
        _ => None,
    });
    let text = "A long paragraph in a story. ".repeat(20);
    let snapshot = serde_json::json!({"base":"https://example.com/", "nodes":[
        {"tag":"p","children":[{"text":text}]}
    ]});
    let snapshot = elaris::ladybird::ReaderSnapshot(snapshot.to_string());
    Update::Reader(tab, token.unwrap(), Some(snapshot))
}

/// Reader View covers the page, so a menu of that page must not open over it, stay open or act.
#[test]
fn reader_view_ends_the_menu_of_the_page_it_covers() {
    let target = || link("https://target.example/a");
    for order in ["menu open", "menu later", "menu first", "reader first"] {
        let (mut runtime, fake, tab) = window(false);
        let polls = if order == "menu open" {
            open_menu(&mut runtime, &fake, tab, target());
            assert!(runtime.state.page_menu_answers(tab, 7));
            vec![vec![article(&mut runtime, &fake, tab)]]
        } else {
            let press = right_click(&mut runtime, &fake);
            let menu = Update::ContextMenu(tab, PageMenu { press, ..target() });
            let reader = article(&mut runtime, &fake, tab);
            match order {
                "menu later" => vec![vec![reader], vec![menu]],
                "menu first" => vec![vec![menu, reader]],
                _ => vec![vec![reader, menu]],
            }
        };
        for updates in polls {
            poll(&mut runtime, &fake, updates);
        }
        assert!(runtime.state.browser.tab(tab).unwrap().reading(), "{order}");
        assert!(!runtime.state.page_menu.open(), "{order}");
        assert!(!runtime.state.page_menu.belongs_to(tab), "{order}");
    }

    // A row can be chosen once Reader View is open but before the window has closed the menu.
    let (mut runtime, fake, tab) = window(false);
    open_menu(&mut runtime, &fake, tab, target());
    let reader = article(&mut runtime, &fake, tab);
    fake.updates.send(reader).unwrap();
    runtime.state.browser.poll();
    assert!(!runtime.state.page_menu_answers(tab, 7));
    choose(&mut runtime, "Open Link in New Tab");
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::View(_, ViewCommand::OpenContext { .. })))
    );
}

/// Both menus keep the command in place, and neither offers it while it could only fail.
#[test]
fn reader_view_uses_the_same_article_check_in_both_menus() {
    fn enabled(
        runtime: &mut Runtime<AppState>,
        fake: &FakeEngine,
        tab: TabId,
        content: &str,
    ) -> [bool; 2] {
        let find = |runtime: &Runtime<AppState>, role: &str| {
            let mut all = runtime.elements().into_iter();
            all.find(|element| {
                !element.exiting
                    && element.role == role
                    && element.label.as_deref() == Some("Show Reader View")
            })
            .unwrap_or_else(|| panic!("no {role} in {:?}", labels(runtime)))
            .focusable
        };
        open_menu(runtime, fake, tab, link(""));
        if let crate::browser::reader::Reader::Checking(request) =
            runtime.state.browser.tab(tab).unwrap().reader
        {
            assert!(!find(runtime, "menuitem"));
            let json =
                serde_json::json!({"base":"https://example.com/", "nodes":[{"text":content}]});
            let snapshot = elaris::ladybird::ReaderSnapshot(json.to_string());
            poll(
                runtime,
                fake,
                vec![Update::Reader(tab, request, Some(snapshot))],
            );
            runtime.frame(0.6);
        }
        let page = find(runtime, "menuitem");
        choose(runtime, "Show Reader View");
        let asked = fake.commands.try_iter().any(|command| {
            matches!(command, Command::View(_, ViewCommand::RequestReader(id)) if id != 0)
        });
        assert_eq!(asked, page);
        runtime.update(move |state, _| {
            state.browser.exit_reader(tab);
            state.dismiss_context_menu();
            state.site_permissions_open = true;
        });
        for step in 1..20 {
            runtime.frame(2.0 + f64::from(step) * 0.016);
        }
        let site = find(runtime, "button");
        runtime.update(|state, _| state.site_permissions_open = false);
        for step in 1..20 {
            runtime.frame(3.0 + f64::from(step) * 0.016);
        }
        [page, site]
    }

    let (mut runtime, fake, tab) = window(false);
    // Still loading.
    assert_eq!(enabled(&mut runtime, &fake, tab, "short"), [false; 2]);

    let Update::Reader(_, token, _) = article(&mut runtime, &fake, tab) else {
        unreachable!()
    };
    let nothing = elaris::ladybird::ReaderSnapshot(String::new());
    poll(
        &mut runtime,
        &fake,
        vec![Update::Reader(tab, token, Some(nothing))],
    );
    assert_eq!(enabled(&mut runtime, &fake, tab, "short"), [false; 2]);

    // Neither menu, a click nor a key press changes the page.
    runtime.pointer_down(PAGE[0], PAGE[1]);
    runtime.pointer_up(PAGE[0], PAGE[1]);
    runtime.key(KeyEvent {
        key: Key::Text("j".into()),
        mods: Default::default(),
    });
    runtime.frame(4.0);
    assert_eq!(enabled(&mut runtime, &fake, tab, "short"), [false; 2]);

    let page = runtime.state.browser.tab_mut(tab).unwrap();
    page.update(TabUpdate::Loading(true));
    page.update(TabUpdate::Loading(false));
    assert_eq!(
        enabled(&mut runtime, &fake, tab, &"New article. ".repeat(100)),
        [true; 2]
    );
    assert_eq!(enabled(&mut runtime, &fake, tab, "short"), [false; 2]);
}

/// A busy page can answer a right-click after the next one has landed, at the same place in the same
/// tab. Requests 7 and 8 stand for the menus of the first and the second.
#[test]
fn a_page_menu_opens_only_for_the_newest_press() {
    for order in [
        vec![vec![7], vec![8]],
        vec![vec![8], vec![7]],
        vec![vec![7, 8]],
        vec![vec![8, 7]],
    ] {
        let (mut runtime, fake, tab) = window(false);
        let first = right_click(&mut runtime, &fake);
        let second = right_click(&mut runtime, &fake);
        assert_ne!(first, second);
        for requests in &order {
            let answer = |request: &u64| {
                let menu = PageMenu {
                    request: *request,
                    press: if *request == 7 { first } else { second },
                    ..link("https://target.example/a")
                };
                Update::ContextMenu(tab, menu)
            };
            poll(&mut runtime, &fake, requests.iter().map(answer).collect());
            if *requests == [7] && order[0] == [7] {
                assert!(!runtime.state.page_menu.open(), "{order:?}");
            }
        }
        assert!(runtime.state.page_menu_answers(tab, 8), "{order:?}");
    }
}

/// A key opens the menu where a right-click at the point the engine gave would open it.
#[test]
fn a_key_opens_the_menu_where_the_engine_placed_it() {
    let menu_rect = |runtime: &mut Runtime<AppState>| {
        for step in 1..20 {
            runtime.frame(1.0 + f64::from(step) * 0.016);
        }
        assert!(!labels(runtime).is_empty());
        let menu = runtime.elements().into_iter();
        let mut menu = menu.filter(|element| element.role == "menu" && !element.exiting);
        menu.next().unwrap().rect
    };
    for (display, percent, split) in [
        (1.0, 100, false),
        (2.0, 100, false),
        (1.5, 100, true),
        (1.25, 80, true),
    ] {
        let (mut runtime, fake, tab) = window(false);
        if split {
            let other = runtime.state.browser.open_tab("other.example").unwrap();
            runtime.state.browser.split = crate::browser::split::Split::of(&[other, tab], 0.5);
            runtime.state.activate(tab);
        }
        runtime.set_viewport(runtime.window_viewport(), display);
        runtime.update(|state, _| state.set_ui_scale(percent));
        let scale = display * (f32::from(percent) / 100.0);
        runtime.frame(0.2);
        runtime.frame(0.2);
        let page = focus_page(&mut runtime);
        assert_eq!(runtime.state.browser.scale(), scale);
        fake.commands.try_iter().for_each(drop);

        press_key(&mut runtime, Key::ContextMenu);
        assert!(fake.commands.try_iter().any(|command| matches!(
            command,
            Command::View(id, ViewCommand::Key(key))
                if id == tab && key.pressed && key.key == elaris::engine_api::Key::ContextMenu
        )));
        let point = [60.0, 90.0];
        let menu = PageMenu {
            key_point: Some(point.map(|at| (at * scale) as i32)),
            ..link("https://target.example/a")
        };
        poll(&mut runtime, &fake, vec![Update::ContextMenu(tab, menu)]);
        assert!(runtime.state.page_menu_answers(tab, 7), "{scale} {split}");
        let opened = menu_rect(&mut runtime);

        // The arrows move through the menu, and Escape gives the page its keyboard back.
        assert_eq!(focused_label(&runtime), "Open Link in New Tab");
        press_key(&mut runtime, Key::Down);
        assert_eq!(focused_label(&runtime), "Open Link in New Window");
        press_key(&mut runtime, Key::Escape);
        runtime.frame(2.0);
        assert!(!runtime.state.page_menu.open());
        assert_eq!(focused_label(&runtime), "Web page");
        fake.commands.try_iter().for_each(drop);
        runtime.secondary_down(page[0] + point[0], page[1] + point[1]);
        runtime.secondary_up(page[0] + point[0], page[1] + point[1]);
        runtime.frame(2.1);
        let press = fake.commands.try_iter().find_map(|command| match command {
            Command::View(_, ViewCommand::Mouse(event)) if event.press != 0 => Some(event.press),
            _ => None,
        });
        let menu = PageMenu {
            press: press.unwrap(),
            ..link("https://target.example/a")
        };
        poll(&mut runtime, &fake, vec![Update::ContextMenu(tab, menu)]);
        assert_eq!(menu_rect(&mut runtime), opened, "{scale} {split}");
        assert_eq!(focused_label(&runtime), "Web page");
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
fn a_keyboard_menu_follows_the_scrolled_responsive_preview() {
    let (mut runtime, fake, tab) = window(false);
    runtime.set_system_reduced_motion(true);
    runtime.update(|s, _| {
        s.browser.toggle_devtools(tab, false);
        let preview = &mut s.browser.devtools_mut(tab).unwrap().responsive;
        preview.enabled = true;
        preview.density = Some(2);
        preview.zoom = Some(150);
    });
    focus_page(&mut runtime);
    runtime.update(|_, tx| tx.scroll_to_instant("responsive-stage", 20., 80.));
    runtime.frame(0.26);
    let [x, y, ..] = runtime.presented("responsive-frame").unwrap().0;
    press_key(&mut runtime, Key::ContextMenu);
    let menu = PageMenu {
        key_point: Some([120, 240]),
        ..link("https://target.example/a")
    };
    poll(&mut runtime, &fake, vec![Update::ContextMenu(tab, menu)]);
    runtime.frame(0.51);
    let rect = runtime.presented("page-context-menu-menu").unwrap().0;
    assert_eq!(rect[..2], [x + 90., y + 180.]);
}

#[test]
fn a_right_click_supersedes_a_key_even_if_the_page_cancels_the_click() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    press_key(&mut runtime, Key::ContextMenu);
    let press = right_click(&mut runtime, &fake);
    runtime.repeat_key(KeyEvent {
        key: Key::ContextMenu,
        mods: Mods::default(),
    });
    runtime.frame(0.3);
    assert!(fake.commands.try_iter().any(|command| matches!(
        command,
        Command::View(id, ViewCommand::Key(key))
            if id == tab && key.repeat && key.key == elaris::engine_api::Key::ContextMenu
    )));
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(!runtime.state.page_menu.open());

    // If the page does answer, only the pointer's menu can open.
    let pointer = PageMenu {
        press,
        request: 8,
        ..link("https://target.example/b")
    };
    let answer = Update::ContextMenu(tab, pointer);
    poll(&mut runtime, &fake, vec![answer, key_menu(tab)]);
    assert!(runtime.state.page_menu_answers(tab, 8));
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

#[test]
fn dismissing_a_pending_key_menu_discards_its_reply() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    press_key(&mut runtime, Key::ContextMenu);
    assert!(runtime.state.page_menu.belongs_to(tab));
    runtime.state.dismiss_page_menu();
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(!runtime.state.page_menu.open());
}

#[test]
fn a_late_key_menu_stays_closed_once_the_page_loses_the_keyboard() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    press_key(&mut runtime, Key::ContextMenu);
    runtime.update(|_, tx| tx.blur());
    runtime.frame(0.3);
    assert!(!runtime.state.page_menu.belongs_to(tab));

    focus_page(&mut runtime);
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(!runtime.state.page_menu.open());
    press_key(&mut runtime, Key::ContextMenu);
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(runtime.state.page_menu.open());
}

#[test]
fn reactivating_the_window_before_the_first_reply_discards_the_key_menu() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    press_key(&mut runtime, Key::ContextMenu);
    assert!(runtime.state.page_menu.belongs_to(tab));
    for focused in [false, true] {
        runtime.window_focus(focused);
        runtime.update(|state, tx| crate::app::on_window_focus(state, focused, tx));
    }
    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(runtime.state.browser.page_focused());
    assert!(!runtime.state.page_menu.open());
}

#[test]
fn losing_page_focus_preserves_a_pending_right_click() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    let press = right_click(&mut runtime, &fake);
    runtime.update(|_, tx| tx.blur());
    runtime.frame(0.3);
    let pointer = PageMenu {
        press,
        ..link("https://target.example/b")
    };
    poll(&mut runtime, &fake, vec![Update::ContextMenu(tab, pointer)]);
    assert!(runtime.state.page_menu_answers(tab, 7));
}

#[test]
fn a_late_key_menu_stays_closed_in_an_inactive_window() {
    let (mut runtime, fake, tab) = window(false);
    focus_page(&mut runtime);
    press_key(&mut runtime, Key::ContextMenu);
    runtime.window_focus(false);
    runtime.update(|state, tx| crate::app::on_window_focus(state, false, tx));
    runtime.frame(0.3);
    assert_eq!(focused_label(&runtime), "Web page");

    poll(&mut runtime, &fake, vec![key_menu(tab)]);
    assert!(!runtime.state.browser.page_focused());
    assert!(!runtime.state.page_menu.open());
}

/// The menu takes the keyboard, so the page can miss the release of the F10 that opened it.
#[test]
fn f10_is_released_as_the_key_it_was_last_pressed_as() {
    let (mut runtime, fake, _) = window(false);
    focus_page(&mut runtime);
    fake.commands.try_iter().for_each(drop);
    let mut f10 = |shift, pressed| {
        let mods = Mods {
            shift,
            ..Mods::default()
        };
        let key = Key::Function(10);
        let code = Some(elaris_ui::PhysicalKeyCode::F10);
        let event = KeyEvent { key, mods };
        assert!(runtime.state.browser.key(&event, pressed, false, code));
        fake.commands.try_iter().find_map(|command| match command {
            Command::View(_, ViewCommand::Key(key)) => Some(key.key),
            _ => None,
        })
    };
    f10(true, true);
    let pressed = f10(false, true);
    assert_eq!(pressed, Some(elaris::engine_api::Key::Function(10)));
    assert_eq!(f10(false, false), pressed);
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

fn focused_label(runtime: &Runtime<AppState>) -> String {
    let focused = runtime.elements().into_iter().find(|it| it.focused);
    focused.and_then(|it| it.label).unwrap_or_default()
}

fn press_key(runtime: &mut Runtime<AppState>, key: Key) {
    let mods = Mods::default();
    runtime.key(KeyEvent { key, mods });
    runtime.frame(0.3);
}

#[test]
fn a_menu_for_another_press_or_tab_leaves_the_pending_press_waiting() {
    let (mut runtime, fake, tab) = window(false);
    let other = runtime.state.browser.open_tab("other.example").unwrap();
    let menu = |press, request| PageMenu {
        request,
        press,
        ..link("https://target.example/a")
    };

    // The page left after the first press, and its menu arrives once the next page has its own.
    let left = right_click(&mut runtime, &fake);
    let commit = TabUpdate::NavigationCommitted("https://next.example/".into());
    poll(&mut runtime, &fake, vec![Update::Tab(tab, commit)]);
    let press = right_click(&mut runtime, &fake);
    // 0 is a menu whose press the engine cannot tell.
    for stale in [left, 0] {
        let late = Update::ContextMenu(tab, menu(stale, 7));
        poll(&mut runtime, &fake, vec![late]);
        assert!(!runtime.state.page_menu.open(), "{stale}");
    }
    assert!(!runtime.state.page_menu.receive(other, menu(press, 7)));
    let answer = Update::ContextMenu(tab, menu(press, 8));
    poll(&mut runtime, &fake, vec![answer]);
    assert!(runtime.state.page_menu_answers(tab, 8));

    // Each press opens a menu once, and the next press opens another.
    runtime.state.dismiss_page_menu();
    let again = Update::ContextMenu(tab, menu(press, 8));
    poll(&mut runtime, &fake, vec![again]);
    assert!(!runtime.state.page_menu.open());
    open_menu(&mut runtime, &fake, tab, menu(0, 9));
    assert!(runtime.state.page_menu_answers(tab, 9));
}

#[test]
fn visible_background_links_do_not_need_a_switch_toast() {
    let (mut runtime, fake, source) = window(false);
    fake.updates
        .send(Update::NewTab(
            source,
            "https://target.example/".into(),
            1,
            false,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    runtime.frame(0.11);
    runtime.update_if(|state, tx| crate::app::poll(state, 0.12, tx));
    assert_eq!(runtime.state.browser.tabs().len(), 2);
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), source);
    assert!(runtime.state.toasts.shown.is_empty());
}

#[test]
fn switching_to_link_tabs_swaps_which_clicks_open_in_front() {
    for (switch, activate) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut runtime, fake, source) = window(false);
        runtime.update(|state, _| state.set_switch_to_link_tabs(switch));
        let update = Update::NewTab(source, "https://target.example/".into(), 1, activate);
        poll(&mut runtime, &fake, vec![update]);
        assert_eq!(runtime.state.browser.tabs().len(), 2);
        let in_front = runtime.state.browser.active_tab().unwrap().id() != source;
        assert_eq!(in_front, switch != activate, "{switch} {activate}");
    }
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
fn the_chosen_click_previews_links_from_the_next_click() {
    let (mut runtime, fake, tab) = window(false);
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    for (choice, with_shift, with_alt) in [
        (PeekClick::Shift, LinkClick::Peek, LinkClick::Engine),
        (PeekClick::Alt, LinkClick::Window, LinkClick::Peek),
        (PeekClick::Off, LinkClick::Window, LinkClick::Engine),
    ] {
        runtime.update(|state, _| state.set_peek_click(choice));
        poll(&mut runtime, &fake, vec![]);
        let mut click = |mods| link_click(&mut runtime, &fake, tab, mods);
        assert_eq!(click(shift), with_shift, "{choice:?}");
        assert_eq!(click(alt), with_alt, "{choice:?}");
        // Every other click stays the engine's: plain, new tab, new tab in front, mini window.
        for (cmd, shift, alt) in [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (true, false, true),
            (false, true, true),
        ] {
            let mods = Mods {
                cmd,
                shift,
                alt,
                ..Mods::default()
            };
            assert_eq!(click(mods), LinkClick::Engine, "{choice:?} {mods:?}");
        }
    }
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
fn a_link_clicked_to_open_in_a_window_does_not_preview() {
    let (mut runtime, fake, tab) = window(false);
    let url = "https://target.example/a";
    fake.updates
        .send(Update::WindowLink(tab, url.into(), 9))
        .unwrap();
    let polled = runtime.state.browser.poll();
    assert_eq!(polled.window_links, [(tab, url.to_owned(), 9)]);
    assert!(runtime.state.browser.peek.is_none());
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| command == Command::View(tab, ViewCommand::DiscardPrepared(9)))
    );
    fake.updates
        .send(Update::WindowLink(tab, "javascript:void(0)".into(), 10))
        .unwrap();
    assert!(runtime.state.browser.poll().window_links.is_empty());
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::View(tab, ViewCommand::DiscardPrepared(10)))
    );
}

#[test]
fn a_press_while_peek_link_is_pending_still_previews() {
    let url = "https://target.example/a";
    let (mut runtime, fake, tab) = window(false);
    runtime.update(|state, _| state.set_peek_click(PeekClick::Off));
    open_menu(&mut runtime, &fake, tab, link(url));
    choose(&mut runtime, "Peek Link");
    // The engine has not answered the menu yet when the page is clicked again.
    link_click(&mut runtime, &fake, tab, Mods::default());
    fake.updates.send(Update::Peek(tab, url.into(), 9)).unwrap();
    let polled = runtime.state.browser.poll();
    assert!(polled.window_links.is_empty());
    assert!(runtime.state.browser.peek.is_some());
}

#[test]
fn offscreen_background_links_still_offer_a_switch() {
    let (mut runtime, fake, source) = window(false);
    runtime.update(|state, _| {
        for _ in 0..40 {
            state.browser.open_tab("another.example").unwrap();
        }
        state.activate(source);
    });
    runtime.frame(0.05);
    fake.updates
        .send(Update::NewTab(
            source,
            "https://target.example/".into(),
            1,
            false,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    runtime.frame(0.11);
    runtime.update_if(|state, tx| crate::app::poll(state, 0.12, tx));
    assert_eq!(runtime.state.toasts.shown.len(), 1);
}

#[test]
fn back_from_a_link_checks_for_unsaved_changes_before_returning_to_source() {
    let (mut runtime, fake, source) = window(false);
    fake.updates
        .send(Update::NewTab(
            source,
            "https://target.example/".into(),
            1,
            true,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    let child = runtime.state.browser.active_tab().unwrap().id();
    assert_ne!(source, child);
    for (index, allow) in [false, true].into_iter().enumerate() {
        let clock = 0.2 + index as f64;
        runtime.update(|state, _| {
            assert!(
                state
                    .browser
                    .can_go_back(state.browser.active_tab().unwrap())
            );
            state.browser.go_back(child);
        });
        runtime.update_if(|state, tx| crate::app::poll(state, clock, tx));
        assert!(
            fake.commands
                .try_iter()
                .any(|command| command == Command::PreflightClose(child))
        );
        fake.updates
            .send(Update::CloseDecision(child, allow))
            .unwrap();
        runtime.update_if(|state, tx| crate::app::poll(state, clock + 0.1, tx));
        assert_eq!(
            runtime.state.browser.active_tab().unwrap().id(),
            if allow { source } else { child }
        );
        assert_eq!(runtime.state.browser.tab(child).is_none(), allow);
    }
}

#[test]
fn page_history_takes_priority_and_back_does_not_close_an_orphan() {
    let (mut runtime, fake, source) = window(false);
    fake.updates
        .send(Update::NewTab(
            source,
            "https://target.example/".into(),
            1,
            true,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    runtime.update(|state, _| {
        let browser = &mut state.browser;
        let child = browser.active_tab().unwrap().id();
        browser
            .tab_mut(child)
            .unwrap()
            .update(crate::engine::TabUpdate::History {
                back: true,
                forward: false,
            });
        browser.go_back(child);
        assert!(browser.take_link_back().is_none());
        browser.close_tab(source);
        browser
            .tab_mut(child)
            .unwrap()
            .update(crate::engine::TabUpdate::History {
                back: false,
                forward: true,
            });
        assert!(!browser.can_go_back(browser.tab(child).unwrap()));
    });
}

#[test]
fn only_background_links_show_a_toast_that_switches_tabs() {
    let (mut runtime, fake, source) = window(false);
    runtime.update(|state, _| state.sidebar.collapsed = true);
    let url = "https://target.example/";
    fake.updates
        .send(Update::NewTab(source, url.into(), 1, false))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.1, tx));
    assert_eq!(runtime.state.browser.active_tab().unwrap().id(), source);
    for step in 1..20 {
        runtime.frame(0.1 + f64::from(step) * 0.016);
    }
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.label.as_deref() == Some("New background tab opened!"))
        .unwrap()
        .rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    runtime.frame(0.5);
    let active = runtime.state.browser.active_tab().unwrap();
    assert_eq!(active.url, url);
    assert!(runtime.state.toasts.shown.is_empty());

    fake.updates
        .send(Update::NewTab(
            active.id(),
            "https://next.example/".into(),
            2,
            true,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, 0.6, tx));
    assert_eq!(
        runtime.state.browser.active_tab().unwrap().url,
        "https://next.example/"
    );
    assert!(runtime.state.toasts.shown.is_empty());
}

/// Presses `key`, with Shift when `shift`, and lets the window draw it.
fn press(runtime: &mut Runtime<AppState>, key: elaris_ui::Key, shift: bool, clock: &mut f64) {
    runtime.key(elaris_ui::KeyEvent {
        key,
        mods: elaris_ui::Mods {
            shift,
            ..elaris_ui::Mods::default()
        },
    });
    *clock += 0.016;
    runtime.frame(*clock);
}

fn focused(runtime: &mut Runtime<AppState>) -> Option<String> {
    let mut key = None;
    runtime.update(|_, tx| key = tx.focused().map(str::to_owned));
    key
}

/// Shift-Tabs back from the window's first control, as the page keeps Tab, until a toast takes focus. `None`
/// once focus is stuck in the page.
fn tab_to_toast(runtime: &mut Runtime<AppState>, clock: &mut f64) -> Option<String> {
    runtime.update(|_, tx| tx.focus("toggle-sidebar", true));
    runtime.frame(*clock);
    for _ in 0..20 {
        press(runtime, elaris_ui::Key::Tab, true, clock);
        if let Some(key) = focused(runtime).filter(|key| key.starts_with("toast-")) {
            return Some(key);
        }
    }
    None
}

#[test]
fn the_switch_toast_takes_tab_space_and_return_but_status_toasts_do_not() {
    let (mut runtime, fake, source) = window(false);
    runtime.update(|state, _| state.sidebar.collapsed = true);
    let mut clock = 0.1;
    let open = |runtime: &mut Runtime<AppState>, n: u64, clock: f64| {
        fake.updates
            .send(Update::NewTab(
                source,
                format!("https://target{n}.example/"),
                n,
                false,
            ))
            .unwrap();
        runtime.update_if(|state, tx| crate::app::poll(state, clock, tx));
    };

    // A switch toast hidden behind three newer status toasts is no Tab stop.
    open(&mut runtime, 1, clock);
    runtime.update(|state, tx| {
        for n in 0..3 {
            state.toasts.show(tx, format!("status {n}"));
        }
    });
    runtime.frame(clock);
    assert_eq!(tab_to_toast(&mut runtime, &mut clock), None);

    // One peeking out behind a status toast is, and focusing it spreads the stack.
    runtime.update(|state, _| state.toasts.shown.clear());
    open(&mut runtime, 2, clock);
    runtime.update(|state, tx| state.toasts.show(tx, "Copied address"));
    runtime.frame(clock);
    let switch = runtime.state.toasts.shown[0].id;
    assert_eq!(
        tab_to_toast(&mut runtime, &mut clock),
        Some(format!("toast-{switch}"))
    );
    assert!(runtime.state.toasts.held());

    press(
        &mut runtime,
        elaris_ui::Key::Text(" ".into()),
        false,
        &mut clock,
    );
    assert_eq!(
        runtime.state.browser.active_tab().unwrap().url,
        "https://target2.example/"
    );
    assert_eq!(runtime.state.toasts.shown.len(), 1);
    assert_eq!(
        focused(&mut runtime).as_deref(),
        Some(crate::ui::viewport::page_focus_key(&runtime.state.browser))
    );
    assert!(!runtime.state.toasts.focused);

    // Return presses it too, once.
    runtime.update(|state, _| state.toasts.shown.clear());
    open(&mut runtime, 3, clock);
    runtime.frame(clock);
    assert!(tab_to_toast(&mut runtime, &mut clock).is_some());
    press(&mut runtime, elaris_ui::Key::Enter, false, &mut clock);
    press(&mut runtime, elaris_ui::Key::Enter, false, &mut clock);
    assert_eq!(
        runtime.state.browser.active_tab().unwrap().url,
        "https://target3.example/"
    );
    assert!(runtime.state.toasts.shown.is_empty());
    assert!(!runtime.state.toasts.focused);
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
fn save_is_offered_only_for_addresses_that_download() {
    for (url, image, saves) in [
        ("https://target.example/a", false, true),
        ("HTTP://target.example/a.png", true, true),
        ("mailto:someone@example.com", false, false),
        ("file:///tmp/a.pdf", false, false),
        ("data:image/png;base64,AAAA", true, false),
        ("blob:https://target.example/1", true, false),
    ] {
        let (mut runtime, fake, tab) = window(false);
        let menu = PageMenu {
            image,
            copyable_image: image,
            ..link(url)
        };
        open_menu(&mut runtime, &fake, tab, menu);
        let labels = labels(&runtime);
        assert!(labels.iter().any(|label| label.starts_with("Copy")));
        assert_eq!(
            labels.iter().any(|label| label.starts_with("Save ")),
            saves,
            "{url}: {labels:?}"
        );
    }
}

#[test]
fn links_that_only_work_in_their_page_stay_there() {
    for url in [
        "javascript:alert(1)",
        "elaris://settings",
        "mailto:someone@example.com",
    ] {
        let (mut runtime, fake, tab) = window(false);
        open_menu(&mut runtime, &fake, tab, link(url));
        let labels = labels(&runtime);
        for elsewhere in [
            "Open Link in New Window",
            "Open Link in Split View",
            "Open Link in Incognito Window",
            "Open Link in Mini Window",
            "Peek Link",
        ] {
            assert!(
                !labels.iter().any(|label| label == elsewhere),
                "{url}: {elsewhere}"
            );
        }
    }
}

#[test]
fn a_link_opens_beside_its_page_in_split_view() {
    let (mut runtime, fake, tab) = window(false);
    open_menu(&mut runtime, &fake, tab, link("https://target.example/a"));
    choose(&mut runtime, "Open Link in Split View");

    let browser = &runtime.state.browser;
    let split = browser.split.expect("a split view opens");
    let new = split.panes[1].expect("the link fills the second pane");
    // Keys go to the link's pane, which is now the active one.
    assert_eq!(browser.active_tab().unwrap().id(), new);
    assert!(runtime.elements().iter().any(|element| {
        element.focused && element.key.as_deref() == Some(crate::ui::viewport::focus_key(browser))
    }));
    assert_eq!(split.panes[0], Some(tab));
    assert_eq!(browser.tab(new).unwrap().url, "https://target.example/a");
    let sent: Vec<_> = fake.commands.try_iter().collect();
    // The new tab loads the navigation Ladybird prepared, keeping its referrer.
    let prepare = sent
        .iter()
        .position(|command| *command == Command::View(tab, ViewCommand::PrepareContext(7)))
        .expect("the page keeps the link for the new tab");
    let load = sent
        .iter()
        .position(|command| {
            *command
                == Command::View(
                    new,
                    ViewCommand::LoadPrepared {
                        source: tab,
                        request: 7,
                    },
                )
        })
        .expect("the new tab loads the kept link");
    assert!(prepare < load);
}

#[test]
fn copy_has_the_page_copy_its_selection_as_the_shortcut_does() {
    let selected_link = PageMenu {
        has_highlight_range: true,
        ..link("https://target.example/")
    };
    let page = PageMenu {
        selection: "Two paragraphs on one line".to_owned(),
        ..link("")
    };
    for menu in [
        PageMenu {
            editable: true,
            ..page.clone()
        },
        page,
        PageMenu {
            highlight_url: Some("https://user:secret@source.example/#:~:text=private".into()),
            ..selected_link.clone()
        },
        selected_link,
    ] {
        let (mut runtime, fake, tab) = window(false);
        let clipboard = elaris_ui::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        open_menu(&mut runtime, &fake, tab, menu);
        assert!(
            !labels(&runtime)
                .iter()
                .any(|label| label == "Copy Link to Highlight")
        );
        choose(&mut runtime, "Copy");
        let copies = fake
            .commands
            .try_iter()
            .filter(|command| {
                matches!(command, Command::View(id, ViewCommand::Edit(elaris::engine_api::Edit::Copy)) if *id == tab)
            })
            .count();
        assert_eq!(copies, 1);
        assert!(
            clipboard.text().is_none(),
            "the page's own copy is the only one"
        );
    }
}

#[test]
fn selected_text_searches_in_a_new_tab() {
    let (mut runtime, fake, tab) = window(false);
    let mut menu = link("");
    menu.selection = "  Rust\n  programming   language for everyone  ".to_owned();
    open_menu(&mut runtime, &fake, tab, menu);
    let label = "Search Google for \u{201c}Rust programming languag…\u{201d}";
    assert!(
        labels(&runtime).iter().any(|item| item == label),
        "{:?}",
        labels(&runtime)
    );

    choose(&mut runtime, label);
    let active = runtime.state.browser.active_tab().unwrap();
    assert_ne!(active.id(), tab);
    assert_eq!(
        active.url,
        "https://www.google.com/search?q=Rust%20programming%20language%20for%20everyone"
    );
}

#[test]
fn a_highlight_copies_the_engine_range_on_the_document_even_during_a_pending_load() {
    for (target, selection) in [("", "own"), ("https://target.example/b", "")] {
        let (mut runtime, fake, tab) = window(false);
        let clipboard = elaris_ui::clipboard::memory();
        runtime.use_clipboard(&clipboard);
        let page = "https://source.example/a?q=1&utm_source=x#part:~:custom=value";
        poll(
            &mut runtime,
            &fake,
            vec![Update::Tab(
                tab,
                TabUpdate::NavigationCommitted(page.into()),
            )],
        );
        runtime
            .state
            .browser
            .navigate(tab, "https://next.example/")
            .unwrap();
        let menu = PageMenu {
            selection: selection.into(),
            has_highlight_range: true,
            highlight_url: Some(format!("{page}&text=before-,brown")),
            ..link(target)
        };
        open_menu(&mut runtime, &fake, tab, menu);
        choose(&mut runtime, "Copy Link to Highlight");
        assert_eq!(
            clipboard.text().as_deref().map(String::as_str),
            Some("https://source.example/a?q=1#part:~:custom=value&text=before-,brown")
        );
        assert!(runtime.state.toasts.shown.is_empty());
    }
}

#[test]
fn a_highlight_needs_a_shareable_engine_result_even_for_noneditable_text() {
    for url in [
        None,
        Some("https://user:secret@source.example/a#:~:text=private"),
        Some("https://user@source.example/a#:~:text=private"),
        Some("about:blank#:~:text=private"),
    ] {
        let (mut runtime, fake, tab) = window(false);
        let menu = PageMenu {
            selection: "private".into(),
            has_highlight_range: url.is_some(),
            highlight_url: url.map(str::to_owned),
            ..link("")
        };
        open_menu(&mut runtime, &fake, tab, menu);
        let rows = labels(&runtime);
        assert!(rows.iter().any(|row| row == "Copy"));
        assert!(
            !rows.iter().any(|row| row == "Copy Link to Highlight"),
            "{url:?}"
        );
    }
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
fn a_link_to_a_highlight_that_is_not_copied_says_so() {
    let (mut runtime, fake, tab) = window(false);
    let clipboard = elaris_ui::clipboard::memory();
    clipboard.fail_writes(Some("busy"));
    runtime.use_clipboard(&clipboard);
    let mut menu = link("");
    menu.selection = "text".to_owned();
    menu.has_highlight_range = true;
    menu.highlight_url = Some("https://source.example/#:~:text=before-,text".into());
    open_menu(&mut runtime, &fake, tab, menu);
    choose(&mut runtime, "Copy Link to Highlight");
    runtime.frame(1.1);
    assert_eq!(runtime.state.toasts.shown.len(), 1);
}

#[test]
fn the_page_menu_bookmarks_the_page_and_removes_the_bookmark() {
    let (mut runtime, fake, tab) = window(false);
    open_menu(&mut runtime, &fake, tab, link(""));
    choose(&mut runtime, "Bookmark Page");
    let url = runtime.state.browser.tab(tab).unwrap().url.clone();
    assert!(runtime.state.bookmarks().find_url(&url).is_some());

    open_menu(&mut runtime, &fake, tab, link(""));
    choose(&mut runtime, "Remove Bookmark");
    assert!(runtime.state.bookmarks().find_url(&url).is_none());
}

#[test]
fn copy_image_copies_the_image_the_menu_was_opened_on() {
    let (mut runtime, fake, tab) = window(false);
    let clipboard = elaris_ui::clipboard::memory();
    runtime.use_clipboard(&clipboard);
    let mut menu = link("https://target.example/cat.png");
    menu.image = true;
    // Without the engine's pixels there is nothing to copy.
    open_menu(&mut runtime, &fake, tab, menu.clone());
    assert!(!labels(&runtime).iter().any(|label| label == "Copy Image"));
    runtime.update(|state, _| state.dismiss_page_menu());
    for step in 0..20 {
        runtime.frame(1.0 + f64::from(step) * 0.016);
    }

    menu.copyable_image = true;
    open_menu(&mut runtime, &fake, tab, menu);
    choose(&mut runtime, "Copy Image");
    assert!(
        fake.commands
            .try_iter()
            .any(|command| command == Command::View(tab, ViewCommand::CopyContextImage(7)))
    );

    // Two pixels, red then translucent blue, as the engine answers.
    let image = elaris::engine_api::Favicon {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
    };
    fake.updates.send(Update::ContextImage(tab, image)).unwrap();
    let mut clock = 2.0;
    for _ in 0..200 {
        runtime.update_if(|state, tx| crate::app::poll(state, clock, tx));
        runtime.frame(clock);
        if clipboard
            .content()
            .is_some_and(|content| content.image().is_some())
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        clock += 0.016;
    }
    let copied = clipboard.content().expect("the image is on the clipboard");
    assert_eq!(
        copied.image().map(elaris_ui::ClipboardImage::size),
        Some((2, 1))
    );
    assert!(runtime.state.copying_image.is_none());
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

#[test]
fn a_switch_toast_for_a_closed_tab_offers_no_switch() {
    let (mut runtime, fake, source) = window(false);
    runtime.update(|state, _| state.sidebar.collapsed = true);
    let mut clock = 0.1;
    fake.updates
        .send(Update::NewTab(
            source,
            "https://gone.example/".to_owned(),
            1,
            false,
        ))
        .unwrap();
    runtime.update_if(|state, tx| crate::app::poll(state, clock, tx));
    runtime.frame(clock);
    let id = runtime.state.toasts.shown[0].id;
    let toast = |runtime: &Runtime<AppState>| {
        runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(format!("toast-{id}").as_str()))
            .unwrap()
    };
    assert_eq!(toast(&runtime).role, "button");

    let gone = runtime.state.toasts.shown[0].toast.switch_to.unwrap();
    runtime.update(|state, _| {
        state.browser.close_tab(gone);
    });
    clock += 0.016;
    runtime.frame(clock);
    assert_eq!(toast(&runtime).role, "status");
    assert_eq!(tab_to_toast(&mut runtime, &mut clock), None);
}

/// Opens the page menu's Page Style submenu and presses `label` in it.
fn choose_page_style(runtime: &mut Runtime<AppState>, label: &str) {
    for (index, label) in ["Page Style", label].into_iter().enumerate() {
        let [x, y, w, h] = runtime
            .elements()
            .into_iter()
            .find(|element| !element.exiting && element.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no {label} in {:?}", labels(runtime)))
            .rect;
        runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        for step in 1..30 {
            runtime.frame(1.0 + index as f64 + f64::from(step) * 0.016);
        }
        runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        runtime.frame(1.5 + index as f64);
    }
}

#[test]
fn the_page_menu_changes_the_page_style_on_a_website() {
    use elaris_core::settings::PageStyle;
    let (mut runtime, fake, tab) = window(false);
    open_menu(&mut runtime, &fake, tab, link(""));
    choose_page_style(&mut runtime, "Edge to edge");
    assert_eq!(runtime.state.settings.page_style, PageStyle::EdgeToEdge);
    assert_eq!(runtime.state.page_inset(), 0.0);
    assert!(!runtime.state.page_menu.open());
    assert!(runtime.state.open_menu_submenu.is_none());
}

#[test]
fn the_page_menu_changes_the_page_style_on_an_internal_page() {
    use elaris_core::settings::PageStyle;
    let mut runtime = Runtime::new(
        AppState::new(Some("elaris://history")),
        crate::ui::view,
        (1080.0, 720.0),
        Env::new(false, 1.0),
    );
    runtime.update(|state, _| state.settings.page_style = PageStyle::EdgeToEdge);
    runtime.frame(0.0);
    let [x, y, ..] = runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("viewport"))
        .expect("internal page viewport")
        .rect;
    runtime.secondary_down(x + 12.0, y + 2.0);
    runtime.secondary_up(x + 12.0, y + 2.0);
    for step in 1..20 {
        runtime.frame(f64::from(step) * 0.016);
    }
    choose_page_style(&mut runtime, "As a card");
    assert_eq!(runtime.state.settings.page_style, PageStyle::Card);
    assert!(!runtime.state.page_menu.open());
}

#[test]
fn connected_tabs_disable_the_page_menus_page_styles() {
    use elaris_core::settings::{PageStyle, TabLayout};
    let (mut runtime, fake, tab) = window(false);
    runtime.update(|state, _| {
        state.settings.tab_layout = TabLayout::Horizontal;
        state.settings.horizontal_connected_tabs = true;
    });
    assert!(runtime.state.connected_tabs());
    runtime.frame(0.02);
    runtime.frame(0.04);
    open_menu(&mut runtime, &fake, tab, link(""));
    choose_page_style(&mut runtime, "As a card");
    assert_eq!(runtime.state.page_style(), PageStyle::EdgeToEdge);
    assert!(runtime.state.page_menu.open());
}

#[test]
fn an_extension_item_in_the_page_menu_clicks_through_to_the_extension() {
    use elaris::engine_api::{ExtensionMenu, ExtensionMenuItem, ExtensionMenuItemKind};
    let (mut runtime, fake, tab) = window(false);
    let mut menu = link("https://target.example/a");
    menu.url.clear();
    menu.extensions = vec![ExtensionMenu {
        id: "blocker".to_owned(),
        name: "Blocker".to_owned(),
        items: vec![ExtensionMenuItem {
            id: 41,
            parent: None,
            kind: ExtensionMenuItemKind::Normal,
            title: "Block element…".to_owned(),
            enabled: true,
            checked: false,
        }],
    }];
    open_menu(&mut runtime, &fake, tab, menu);
    assert!(labels(&runtime).contains(&"Block element…".to_owned()));
    choose(&mut runtime, "Block element…");
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert!(sent.contains(&Command::View(tab, ViewCommand::ExtensionMenuItem(41))));
}

#[test]
fn native_page_menu_wakes_after_a_delayed_reader_check() {
    use crate::browser::reader::Reader;
    use crate::ui::components::menu::with_native;

    for answered in [true, false] {
        let (mut runtime, fake, tab) = window(false);
        let page = runtime.state.browser.tab_mut(tab).unwrap();
        page.engine.pending_load = None;
        page.update(TabUpdate::NavigationCommitted(
            "https://example.com/".into(),
        ));
        page.update(TabUpdate::Loading(false));
        with_native(|| {
            let press = right_click(&mut runtime, &fake);
            let menu = PageMenu { press, ..link("") };
            fake.updates.send(Update::ContextMenu(tab, menu)).unwrap();
            runtime.poll = Some(crate::app::poll);
            runtime.frame(0.016);
            let Reader::Checking(request) = runtime.state.browser.tab(tab).unwrap().reader else {
                panic!("missing Reader check");
            };
            // Longer than the three polls normally allowed for a platform menu.
            for _ in 0..4 {
                runtime.frame(0.016);
            }
            let deadline = runtime.state.page_menu.reader_deadline.unwrap();
            assert!(runtime.wake_deadline().is_some_and(|due| due <= deadline));
            if answered {
                let empty = elaris::ladybird::ReaderSnapshot(String::new());
                fake.updates
                    .send(Update::Reader(tab, request, Some(empty)))
                    .unwrap();
            }
            runtime.frame(if answered { 0.016 } else { 0.040 });
            assert!(runtime.state.page_menu.reader_deadline.is_none());
            assert!(crate::ui::reader::action(&runtime.state).is_none());
            if runtime.popup_menu().is_none() {
                assert!(
                    runtime
                        .wake_deadline()
                        .is_some_and(|due| due <= deadline + 0.005),
                    "no wake to present the native menu"
                );
                runtime.frame(0.001);
            }
            let popup = runtime
                .popup_menu()
                .expect("popup presented without more input");
            let row = crate::ui::components::menu::native_row;
            assert!(row(popup, "Reload").is_some());
            assert!(row(popup, "Show Reader View").is_none());
        });
    }
}

#[test]
fn reader_stays_disabled_until_an_open_menu_checks_the_finished_load() {
    for site in [false, true] {
        let (mut runtime, fake, tab) = window(false);
        let page = runtime.state.browser.tab_mut(tab).unwrap();
        page.engine.pending_load = None;
        page.update(TabUpdate::NavigationCommitted(
            "https://example.com/".into(),
        ));
        page.update(TabUpdate::Loading(true));
        if site {
            runtime.update(|state, _| {
                state.site_permissions_open = true;
                state.browser.check_reader(tab);
            });
        } else {
            open_menu(&mut runtime, &fake, tab, link(""));
        }
        let action = |runtime: &Runtime<AppState>| crate::ui::reader::action(&runtime.state);
        assert!(action(&runtime).is_none());
        poll(
            &mut runtime,
            &fake,
            vec![Update::Tab(tab, TabUpdate::Loading(false))],
        );
        assert!(
            action(&runtime).is_none(),
            "unchecked Reader enabled, site={site}"
        );
        let request = fake
            .commands
            .try_iter()
            .find_map(|command| match command {
                Command::View(_, ViewCommand::RequestReader(token)) => Some(token),
                _ => None,
            })
            .expect("the open menu checks once loading ends");
        let json = serde_json::json!({"base":"https://example.com/","nodes":[{"text":"A paragraph of article text. ".repeat(10)}]});
        let snapshot = elaris::ladybird::ReaderSnapshot(json.to_string());
        poll(
            &mut runtime,
            &fake,
            vec![Update::Reader(tab, request, Some(snapshot))],
        );
        assert_eq!(action(&runtime), Some((tab, "Show Reader View")));
        assert!(
            !fake
                .commands
                .try_iter()
                .any(|command| matches!(command, Command::View(_, ViewCommand::RequestReader(_))))
        );
    }
}
