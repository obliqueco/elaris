// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::reader::Reader;
use crate::engine::{TabUpdate, Update};
use elaris::ladybird::ReaderSnapshot;
use serde_json::json;

const URL: &str = "https://news.example/story#part-two";

fn page(private: bool) -> (Browser, FakeEngine, TabId) {
    let (mut browser, fake) = ready();
    if private {
        browser.enter_private_mode();
    }
    let id = browser.open_tab(URL).unwrap();
    browser.set_viewport_focus(true);
    browser.poll();
    let tab = browser.tab_mut(id).unwrap();
    tab.update(TabUpdate::NavigationCommitted(URL.into()));
    tab.update(TabUpdate::Loading(false));
    sent(&fake);
    (browser, fake, id)
}

fn request(browser: &mut Browser, fake: &FakeEngine, id: TabId) -> u64 {
    if !browser.can_read(id) {
        browser.check_reader(id);
        let Reader::Checking(token) = browser.tab(id).unwrap().reader else {
            panic!("expected a Reader check");
        };
        reply(fake, id, token);
        browser.poll();
        sent(fake);
    }
    browser.request_reader(id);
    sent(fake)
        .into_iter()
        .find_map(|command| match command {
            Command::View(tab, ViewCommand::RequestReader(request)) if tab == id => Some(request),
            _ => None,
        })
        .expect("request sent to the article's view")
}

fn reply(fake: &FakeEngine, id: TabId, request: u64) {
    let json = json!({
        "base": URL,
        "nodes": [{"tag":"p","children":[
            {"text":"A private paragraph of article text. ".repeat(5)}
        ]}]
    });
    let update = Update::Reader(id, request, Some(ReaderSnapshot(json.to_string())));
    assert!(!format!("{update:?}").contains("private paragraph"));
    fake.updates.send(update).unwrap();
}

#[test]
fn reader_fullscreen_request_redraws_the_restored_page_without_a_frame() {
    let (mut browser, fake, id) = page(false);
    let token = request(&mut browser, &fake, id);
    reply(&fake, id, token);
    browser.poll();
    assert!(browser.tab(id).unwrap().reading());
    sent(&fake);
    fake.updates
        .send(Update::Tab(id, TabUpdate::FullscreenAsked(true)))
        .unwrap();
    let polled = browser.poll();
    assert!(!browser.tab(id).unwrap().reading());
    assert!(polled.changed, "closing Reader needs a redraw");
    assert!(sent(&fake).contains(&view(id, ViewCommand::Visible(true))));
}

#[test]
fn reader_uses_the_same_view_and_back_restores_it_without_navigation() {
    for private in [false, true] {
        let (mut browser, fake, id) = page(private);
        let token = request(&mut browser, &fake, id);
        reply(&fake, id, token);
        browser.poll();
        let tab = browser.tab(id).unwrap();
        assert!(tab.reading() && browser.can_go_back(tab));
        assert_eq!(tab.url, URL);
        assert_eq!(tab.committed_url, URL);
        assert_eq!(browser.input_page(), None);
        let commands = sent(&fake);
        assert!(commands.contains(&view(id, ViewCommand::Visible(false))));
        assert!(commands.contains(&view(id, ViewCommand::Focus(false))));
        browser.go_back(id);
        assert_eq!(browser.input_page(), Some(id));
        assert!(!browser.tab(id).unwrap().reading());
        assert_eq!(browser.tab(id).unwrap().url, URL);
        assert_eq!(
            sent(&fake),
            [
                view(id, ViewCommand::Visible(true)),
                view(id, ViewCommand::Focus(true))
            ]
        );
    }
}

#[test]
fn old_replies_cannot_reopen_reader_after_switch_reload_or_cancel() {
    let (mut browser, fake, id) = page(false);
    let first = request(&mut browser, &fake, id);
    let other = browser.open_tab("https://other.example").unwrap();
    browser.activate_tab(other);
    browser.activate_tab(id);
    reply(&fake, id, first);
    browser.poll();
    assert!(matches!(browser.tab(id).unwrap().reader, Reader::Ready));

    let second = request(&mut browser, &fake, id);
    fake.updates
        .send(Update::Tab(id, TabUpdate::NavigationCommitted(URL.into())))
        .unwrap();
    reply(&fake, id, second);
    browser.poll();
    assert!(matches!(browser.tab(id).unwrap().reader, Reader::Off));

    let third = request(&mut browser, &fake, id);
    assert!(browser.exit_reader(id));
    let fourth = request(&mut browser, &fake, id);
    reply(&fake, id, third);
    browser.poll();
    assert!(matches!(browser.tab(id).unwrap().reader, Reader::Pending(n) if n == fourth));
    reply(&fake, id, fourth);
    browser.poll();
    assert!(browser.tab(id).unwrap().reading());
    browser.navigate(id, "https://news.example/next").unwrap();
    assert!(!browser.tab(id).unwrap().reading());
    assert!(!browser.can_read(id));
}

#[test]
fn page_navigation_reveals_the_original_view_and_reader_zoom_does_not_follow_it() {
    let (mut browser, fake, id) = page(false);
    let token = request(&mut browser, &fake, id);
    reply(&fake, id, token);
    browser.poll();
    sent(&fake);
    let zoom = browser.page_zoom(browser.tab(id).unwrap());
    assert!(browser.change_zoom(id, 10).is_none());
    assert!(matches!(
        &browser.tab(id).unwrap().reader,
        Reader::Open(article) if article.size == 21
    ));
    assert!(sent(&fake).is_empty());
    fake.updates
        .send(Update::Tab(id, TabUpdate::Loading(true)))
        .unwrap();
    browser.poll();
    assert!(sent(&fake).contains(&view(id, ViewCommand::Visible(true))));
    assert_eq!(browser.input_page(), Some(id));
    assert_eq!(browser.page_zoom(browser.tab(id).unwrap()), zoom);
}

#[test]
fn unavailable_reader_leaves_the_page_visible_and_skips_known_non_articles() {
    let (mut browser, fake, id) = page(false);
    let token = request(&mut browser, &fake, id);
    fake.updates
        .send(Update::Reader(
            id,
            token,
            Some(ReaderSnapshot(String::new())),
        ))
        .unwrap();
    assert_eq!(browser.poll().reader_unavailable.unwrap().0, id);
    assert_eq!(browser.input_page(), Some(id));
    assert_eq!(browser.tab(id).unwrap().url, URL);
    assert!(sent(&fake).is_empty());
    assert!(matches!(
        browser.tab(id).unwrap().reader,
        Reader::Unavailable
    ));
    browser.request_reader(id);
    assert!(!browser.exit_reader(id) && sent(&fake).is_empty());
    for update in [
        TabUpdate::Navigation("https://news.example/story#part-three".into()),
        TabUpdate::NavigationCommitted(URL.into()),
        TabUpdate::Loading(true),
    ] {
        let tab = browser.tab_mut(id).unwrap();
        tab.reader = Reader::Unavailable;
        tab.update(update);
        assert!(matches!(tab.reader, Reader::Off));
    }
    let tab = browser.tab_mut(id).unwrap();
    tab.update(TabUpdate::NavigationCommitted(URL.into()));
    tab.update(TabUpdate::Loading(false));
    assert!(browser.can_check_reader(id));
    browser.tab_mut(id).unwrap().update(TabUpdate::LoadError(
        "Elaris Shields blocked this page.".into(),
    ));
    assert!(!browser.can_check_reader(id));
    for url in [
        "https://example.com/paper.PDF?download=0",
        "file:///index.html",
        "about:blank",
    ] {
        browser
            .tab_mut(id)
            .unwrap()
            .update(TabUpdate::NavigationCommitted(url.into()));
        assert!(!browser.can_check_reader(id));
    }
}
