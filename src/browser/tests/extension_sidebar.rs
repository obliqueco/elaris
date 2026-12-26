// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::Update;

#[test]
fn replacing_a_focused_sidebar_hands_off_focus_and_keeps_its_updates() {
    let (mut browser, fake) = ready();
    browser.set_viewport_focus(true);
    let source = browser.open_tab("example.com").unwrap();
    browser.poll();
    browser.open_extension_sidebar(source, 1, "First".into());
    let old = browser.extension_sidebar.as_ref().unwrap().page.id();
    browser.focus_extension_sidebar(true);
    browser.poll();
    assert!(sent(&fake).contains(&view(old, ViewCommand::Focus(true))));
    browser.open_extension_sidebar(source, 2, "Next".into());
    let commands = sent(&fake);
    let release = commands
        .iter()
        .position(|c| *c == view(old, ViewCommand::Focus(false)));
    let focus = commands
        .iter()
        .position(|c| *c == view(source, ViewCommand::Focus(true)));
    assert!(matches!((release, focus), (Some(a), Some(b)) if a < b));
    fake.updates
        .send(Update::Tab(
            old,
            crate::engine::TabUpdate::Title("Hidden".into()),
        ))
        .unwrap();
    browser.poll();
    assert_eq!(browser.hidden_sidebars[0].page.title, "Hidden");
    assert!(sent(&fake).is_empty());
}

#[test]
fn sidebar_keeps_its_view_when_resized_and_across_tabs() {
    let (mut browser, fake) = ready();
    let source = browser.open_tab("https://example.com").unwrap();
    browser.poll();
    fake.updates
        .send(Update::ExtensionSidebarOpen(source, 9, "Fixture".into()))
        .unwrap();
    browser.poll();
    let id = browser.extension_sidebar.as_ref().unwrap().page.id();
    assert!(
        sent(&fake).iter().any(
            |c| matches!(c, Command::AdoptExtensionSidebar {request: 9, tab, ..} if *tab == id)
        )
    );
    assert!(browser.tab(id).is_none());
    browser.focus_extension_sidebar(true);
    assert_eq!(browser.input_page(), Some(id));
    browser.resize_extension_sidebar(360.0);
    browser.layout_extension_sidebar(id, [640.0, 40.0, 360.0, 540.0]);
    assert!(sent(&fake).contains(&view(id, resize(360, 540, 1.0))));
    let next = browser.open_tab("https://example.org").unwrap();
    browser.activate_tab(next);
    browser.close_tab(source);
    assert_eq!(browser.input_page(), Some(next));
    assert_eq!(browser.extension_sidebar.as_ref().unwrap().page.id(), id);
    fake.updates
        .send(Update::ExtensionSidebarVisibility(id, false))
        .unwrap();
    browser.poll();
    assert!(!browser.extension_sidebar.as_ref().unwrap().visible);
    fake.updates
        .send(Update::ExtensionSidebarClosed(id))
        .unwrap();
    browser.poll();
    assert!(browser.extension_sidebar.is_none());
    assert!(sent(&fake).contains(&Command::Close(id)));
}
