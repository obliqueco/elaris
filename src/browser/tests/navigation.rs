// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::engine::{TabUpdate, Update};
use elaris_core::context::ProfileId;

#[test]
fn web_addresses_require_http_or_https_without_credentials() {
    use crate::browser::web_address;

    for url in [
        "file:///example.txt",
        "about:blank",
        "data:text/plain,example",
        "javascript:void(0)",
        "elaris://settings",
        "example.com",
        "https://",
        "https://user@example.com/",
        "https://:pass@example.com/",
        "https://example.com/\0",
    ] {
        assert!(web_address(url).is_none(), "{url:?}");
    }
    assert_eq!(
        web_address("HTTP://EXAMPLE.COM:80").unwrap().as_str(),
        "http://example.com/"
    );
    assert!(web_address("https://example.com/").is_some());
}

#[test]
fn split_settings_reuses_the_existing_pane_without_replacing_its_neighbour() {
    let mut browser = Browser::default();
    let settings = browser.open_tab("elaris://settings").unwrap();
    browser.begin_split(settings, 0);
    browser.place_split(settings, 1);
    assert_eq!(browser.visible_tabs(), [Some(settings), None]);
    let other = browser.open_tab("example.org").unwrap();
    browser.activate_tab(other);
    let privacy = InternalRoute::parse("elaris://settings/privacy").unwrap();
    browser.navigate_internal(other, privacy.clone()).unwrap();
    assert_eq!(browser.active_tab().unwrap().id(), settings);
    assert_eq!(browser.tab(settings).unwrap().internal, Some(privacy));
    assert!(!browser.tab(other).unwrap().is_internal());
    assert_eq!(browser.visible_tabs(), [Some(settings), Some(other)]);
}

#[test]
fn settings_cannot_be_duplicated_by_open_restore_or_history() {
    let mut browser = Browser::default();
    let first = browser.open_tab("elaris://settings/privacy").unwrap();
    assert_eq!(browser.open_tab("elaris://settings").unwrap(), first);
    assert!(browser.duplicate_tab(first).is_none());
    assert!(browser.restore_tab("elaris://settings", "", true).is_err());
    browser.navigate(first, "example.org").unwrap();
    let settings = browser.open_tab("elaris://settings").unwrap();
    browser.go_back(first);
    assert_eq!(browser.active_tab().unwrap().id(), settings);
    assert!(!browser.tab(first).unwrap().is_internal());
    assert_eq!(browser.tabs().len(), 2);
}

fn zoom_commands(fake: &FakeEngine) -> Vec<Command> {
    sent(fake)
        .into_iter()
        .filter(|command| matches!(command, Command::View(_, ViewCommand::SetZoom(_))))
        .collect()
}

fn commit_zoom_test_page(browser: &mut Browser, fake: &FakeEngine, id: TabId, url: &str) {
    fake.updates
        .send(Update::Tab(id, TabUpdate::NavigationCommitted(url.into())))
        .unwrap();
    browser.poll();
}

#[test]
fn site_zoom_follows_committed_navigation_and_resets_to_the_default() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.com/other").unwrap();
    let different = browser.open_tab("example.org").unwrap();
    commit_zoom_test_page(&mut browser, &fake, first, "https://example.com/");
    commit_zoom_test_page(&mut browser, &fake, second, "https://example.com/other");
    commit_zoom_test_page(&mut browser, &fake, different, "https://example.org/");
    zoom_commands(&fake);

    assert_eq!(
        browser.change_zoom(first, 10),
        Some((ProfileId::DEFAULT, "https://example.com".into(), Some(110)))
    );
    assert_eq!(
        zoom_commands(&fake),
        [
            view(first, ViewCommand::SetZoom(110)),
            view(second, ViewCommand::SetZoom(110)),
        ]
    );
    let saved = browser.zoom_of(ProfileId::DEFAULT).sites.clone();
    browser.set_zoom_preferences(ProfileId::DEFAULT, 125, &saved);
    assert_eq!(
        zoom_commands(&fake),
        [view(different, ViewCommand::SetZoom(125))]
    );

    fake.updates
        .send(Update::Tab(
            second,
            TabUpdate::Navigation("https://example.org/new".into()),
        ))
        .unwrap();
    browser.poll();
    assert_eq!(browser.page_zoom(browser.tab(second).unwrap()), 110);
    commit_zoom_test_page(&mut browser, &fake, second, "https://example.org/new");
    assert_eq!(
        zoom_commands(&fake),
        [view(second, ViewCommand::SetZoom(125))]
    );

    assert_eq!(
        browser.change_zoom(first, 0),
        Some((ProfileId::DEFAULT, "https://example.com".into(), None))
    );
    assert_eq!(
        zoom_commands(&fake),
        [view(first, ViewCommand::SetZoom(125))]
    );
    assert_eq!(browser.page_zoom(browser.tab(first).unwrap()), 125);
}

#[test]
fn stepping_to_the_default_removes_the_saved_zoom() {
    const SITE: &str = "https://example.com";
    let (mut browser, fake) = ready();
    let id = browser.open_tab("example.com").unwrap();
    commit_zoom_test_page(&mut browser, &fake, id, "https://example.com/");
    let removed = Some((ProfileId::DEFAULT, SITE.into(), None));

    browser.change_zoom(id, 10);
    assert_eq!(browser.change_zoom(id, -10), removed);
    let tab = browser.tab(id).unwrap();
    assert_eq!((tab.zoom_override, browser.page_zoom(tab)), (None, 100));

    // 100% is a custom zoom under another default, and the way back to that default resets it.
    browser.set_zoom_preferences(ProfileId::DEFAULT, 120, &[(SITE.into(), 100)].into());
    assert_eq!(browser.custom_zoom(browser.tab(id).unwrap()), Some(100));
    assert_eq!(
        browser.change_zoom(id, 10),
        Some((ProfileId::DEFAULT, SITE.into(), Some(110)))
    );
    assert_eq!(browser.change_zoom(id, 10), removed);

    commit_zoom_test_page(&mut browser, &fake, id, "file:///tmp/example.html");
    browser.change_zoom(id, 10);
    assert_eq!(browser.tab(id).unwrap().zoom_override, Some(130));
    browser.change_zoom(id, -10);
    assert_eq!(browser.tab(id).unwrap().zoom_override, None);
}

#[test]
fn new_views_apply_saved_zoom_and_private_windows_use_temporary_overrides() {
    let saved = [("https://example.com".into(), 130)].into();
    let (mut browser, fake) = ready();
    browser.set_zoom_preferences(ProfileId::DEFAULT, 100, &saved);
    let id = browser.open_tab("example.com").unwrap();
    zoom_commands(&fake);
    commit_zoom_test_page(&mut browser, &fake, id, "https://example.com/path");
    assert_eq!(zoom_commands(&fake), [view(id, ViewCommand::SetZoom(130))]);

    let (mut private, private_engine) = ready();
    private.set_zoom_preferences(ProfileId::DEFAULT, 100, &saved);
    private.enter_private_mode();
    let private_id = private.open_tab("example.com").unwrap();
    zoom_commands(&private_engine);
    commit_zoom_test_page(
        &mut private,
        &private_engine,
        private_id,
        "https://example.com/",
    );
    assert!(zoom_commands(&private_engine).is_empty());
    assert_eq!(private.change_zoom(private_id, 10), None);
    assert_eq!(
        zoom_commands(&private_engine),
        [view(private_id, ViewCommand::SetZoom(110))]
    );
    private.set_zoom_preferences(ProfileId::DEFAULT, 125, &saved);
    assert_eq!(private.page_zoom(private.tab(private_id).unwrap()), 110);
    assert_eq!(browser.page_zoom(browser.tab(id).unwrap()), 130);
    assert_eq!(private.change_zoom(private_id, 0), None);
    assert_eq!(private.page_zoom(private.tab(private_id).unwrap()), 125);
}

#[test]
fn promoting_a_peek_applies_saved_site_zoom() {
    let (mut browser, fake) = ready();
    browser.set_zoom_preferences(
        ProfileId::DEFAULT,
        100,
        &[("https://example.com".into(), 140)].into(),
    );
    let source = browser.open_tab("example.org").unwrap();
    assert!(browser.open_peek(source, "https://example.com/".into(), 1));
    let preview = browser.peek.as_ref().unwrap().page.id();
    commit_zoom_test_page(&mut browser, &fake, preview, "https://example.com/");
    assert!(zoom_commands(&fake).is_empty());
    assert_eq!(
        browser.promote_peek(crate::browser::peek::Destination::Tab),
        Some(preview)
    );
    assert_eq!(
        zoom_commands(&fake),
        [view(preview, ViewCommand::SetZoom(140))]
    );
}

#[test]
fn transferring_tabs_keeps_file_zoom_and_reconciles_the_destination_default() {
    let (engine, fake) = Engine::fake();
    let mut source = Browser::default();
    let mut destination = Browser::default();
    source.connect(engine.clone());
    destination.connect(engine);
    destination.set_zoom_preferences(
        ProfileId::DEFAULT,
        125,
        &[("https://example.com".into(), 125)].into(),
    );

    let file = source.open_tab("about:blank").unwrap();
    commit_zoom_test_page(&mut source, &fake, file, "file:///tmp/example.html");
    assert_eq!(source.change_zoom(file, 10), None);
    zoom_commands(&fake);
    source
        .transfer_tab(&mut destination, file, crate::tab::TabSection::Regular, 0)
        .unwrap();
    assert_eq!(destination.page_zoom(destination.tab(file).unwrap()), 110);
    assert!(zoom_commands(&fake).is_empty());

    let site = source.open_tab("example.com").unwrap();
    commit_zoom_test_page(&mut source, &fake, site, "https://example.com/");
    let mut buffer = source.transfer_buffer();
    source
        .transfer_tab(&mut buffer, site, crate::tab::TabSection::Regular, 0)
        .unwrap();
    assert!(zoom_commands(&fake).is_empty());
    buffer
        .transfer_tab(&mut destination, site, crate::tab::TabSection::Regular, 0)
        .unwrap();
    assert_eq!(
        zoom_commands(&fake),
        [view(site, ViewCommand::SetZoom(125))]
    );
}

#[test]
fn internal_tabs_never_open_ladybird_views_and_close_like_other_tabs() {
    let (mut browser, fake) = connected();
    let settings = browser.open_tab("elaris://settings").unwrap();
    let tab = browser
        .tab(settings)
        .expect("native settings tab is present");
    assert!(tab.is_internal());
    assert_eq!(tab.title, "Settings");
    assert_eq!(tab.engine.pending_load, None);
    browser.poll();
    assert!(
        sent(&fake).is_empty(),
        "native pages never create engine views"
    );

    let website = browser.open_tab("example.com").unwrap();
    assert!(matches!(sent(&fake).as_slice(), [Command::Open(id, _, _, _, _)] if *id == website));
    browser.close_tab(settings);
    assert!(browser.tab(settings).is_none());
    assert_eq!(browser.active_tab().map(Tab::id), Some(website));
    assert!(
        sent(&fake).is_empty(),
        "closing a native page sends no engine command"
    );
}

#[test]
fn navigation_and_history_go_to_the_tab_named() {
    let (mut browser, fake) = ready();
    let first = browser.open_tab("example.com").unwrap();
    let second = browser.open_tab("example.org").unwrap();
    browser.poll();
    sent(&fake);

    browser.navigate(second, "ladybird.org").unwrap();
    browser.reload(first);
    browser.go_back(second);
    browser.go_forward(first);
    assert_eq!(
        sent(&fake),
        [
            view(second, ViewCommand::Load("https://ladybird.org".into())),
            view(first, ViewCommand::Reload),
            view(second, ViewCommand::Traverse(-1)),
            view(first, ViewCommand::Traverse(1)),
        ]
    );
    assert_eq!(browser.tab(second).unwrap().url, "https://ladybird.org");
    assert_eq!(browser.tab(first).unwrap().url, "https://example.com");
}

#[test]
fn navigation_between_websites_and_native_pages_opens_and_closes_views() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    sent(&fake);

    browser
        .navigate_internal(tab, InternalRoute::Page(InternalPage::Settings))
        .unwrap();
    assert!(browser.tab(tab).unwrap().is_internal());
    assert_eq!(sent(&fake), [Command::Close(tab)]);

    browser.navigate(tab, "example.org").unwrap();
    assert!(!browser.tab(tab).unwrap().is_internal());
    assert_eq!(
        sent(&fake),
        [Command::Open(
            tab,
            surface(&browser, tab),
            ViewContext::DEFAULT,
            60.0.into(),
            0
        )]
    );
    browser.poll();
    assert!(sent(&fake).contains(&view(tab, ViewCommand::Load("https://example.org".into()))));
}

#[test]
fn only_committed_navigation_updates_are_reported_for_history() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("example.com").unwrap();
    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::Navigation("https://provisional.example/".into()),
        ))
        .unwrap();
    assert!(browser.poll().committed.is_empty());

    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::NavigationCommitted("https://committed.example/".into()),
        ))
        .unwrap();
    let polled = browser.poll();
    assert_eq!(
        polled.committed,
        [(
            tab,
            elaris_core::context::ProfileId::DEFAULT,
            "https://committed.example/".into(),
            String::new()
        )]
    );
    assert_eq!(
        browser.tab(tab).unwrap().committed_url,
        "https://committed.example/"
    );
}

#[test]
fn provisional_titles_do_not_update_the_previous_history_entry() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("example.com").unwrap();
    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::NavigationCommitted("https://example.com/".into()),
        ))
        .unwrap();
    browser.poll();

    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::Navigation("https://iana.org/domains/reserved".into()),
        ))
        .unwrap();
    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::Title("IANA-managed Reserved Domains".into()),
        ))
        .unwrap();
    assert!(browser.poll().titles.is_empty());

    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::NavigationCommitted("https://iana.org/domains/reserved".into()),
        ))
        .unwrap();
    browser.poll();
    fake.updates
        .send(Update::Tab(
            tab,
            TabUpdate::Title("IANA-managed Reserved Domains".into()),
        ))
        .unwrap();
    assert_eq!(
        browser.poll().titles,
        [(
            elaris_core::context::ProfileId::DEFAULT,
            "https://iana.org/domains/reserved".into(),
            "IANA-managed Reserved Domains".into()
        )]
    );
}

#[test]
fn restored_internal_tabs_stay_native_and_do_not_record_history() {
    let (mut browser, fake) = connected();
    let settings = browser
        .restore_tab("elaris://settings", "Old title", true)
        .unwrap();
    let website = browser
        .restore_tab("https://example.com/", "Example", true)
        .unwrap();
    browser.activate_tab(settings);
    assert_eq!(browser.tab(settings).unwrap().title, "Settings");
    assert_eq!(
        browser.tab(settings).unwrap().internal,
        Some(InternalRoute::Page(InternalPage::Settings))
    );

    fake.updates
        .send(Update::Tab(
            settings,
            crate::engine::TabUpdate::NavigationCommitted("elaris://settings".into()),
        ))
        .unwrap();
    assert!(browser.poll().committed.is_empty());
    assert!(browser.tab(website).unwrap().engine.deferred_load);
    assert!(
        sent(&fake).is_empty(),
        "unselected restored pages stay unopened"
    );
}

#[test]
fn searches_ordinary_text_and_rejects_unsupported_schemes() {
    let (mut browser, fake) = ready();
    let tab = browser.open_tab("example.com").unwrap();
    assert!(matches!(
        browser.open_tab("ftp://example.com"),
        Err(Error::Address(_))
    ));
    browser.navigate(tab, "two words").unwrap();
    assert_eq!(
        browser.tab(tab).unwrap().url,
        "https://www.google.com/search?q=two%20words"
    );
    assert!(matches!(
        browser.navigate(tab, "ftp://example.com"),
        Err(Error::Address(_))
    ));
    browser.close_tab(tab);
    assert_eq!(
        browser.navigate(tab, "example.org"),
        Err(Error::NoSuchTab(tab))
    );
    assert_eq!(browser.tabs().len(), 0);
    // Only the one tab opened and closed; nothing else reached the engine.
    assert_eq!(
        sent(&fake).last(),
        Some(&Command::Close(tab)),
        "a closed tab takes no commands"
    );
}

#[test]
fn website_navigation_cannot_open_privileged_internal_pages() {
    let (mut browser, fake) = ready();
    let website = browser.open_tab("example.com").unwrap();
    browser.poll();
    sent(&fake);

    assert!(browser.navigate(website, "elaris://settings").is_err());
    fake.updates
        .send(Update::Tab(
            website,
            TabUpdate::NavigationCommitted("elaris://settings".into()),
        ))
        .unwrap();
    let result = browser.poll();
    assert!(result.committed.is_empty());
    assert_eq!(browser.tab(website).unwrap().url, "https://example.com");
    assert!(!browser.tab(website).unwrap().is_internal());
}

#[test]
fn a_reload_restarts_the_loading_bar() {
    let (mut browser, fake) = ready();
    let id = browser.open_tab("example.com").unwrap();
    for loading in [true, false] {
        fake.updates
            .send(Update::Tab(id, TabUpdate::Loading(loading)))
            .unwrap();
    }
    browser.poll();
    assert!(browser.tab(id).unwrap().load_progress.done());

    for reload in [Browser::reload, Browser::reload_bypassing_cache] {
        reload(&mut browser, id);
        fake.updates
            .send(Update::Tab(id, TabUpdate::Loading(true)))
            .unwrap();
        browser.poll();
        let progress = browser.tab(id).unwrap().load_progress;
        assert!(progress.value > 0.0 && !progress.done(), "{progress:?}");
        fake.updates
            .send(Update::Tab(id, TabUpdate::Loading(false)))
            .unwrap();
        browser.poll();
    }
}

#[test]
fn internal_pages_have_their_own_back_and_forward_without_the_engine() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("elaris://history").unwrap();
    for address in ["elaris://settings/privacy", "elaris://settings/about"] {
        let route = InternalRoute::parse(address).unwrap();
        browser.navigate_internal(tab, route).unwrap();
    }
    let shown = |browser: &Browser| browser.tab(tab).unwrap().url.clone();
    assert_eq!(shown(&browser), "elaris://settings/about");
    assert!(browser.tab(tab).unwrap().can_go_back);
    assert!(!browser.tab(tab).unwrap().can_go_forward);

    browser.go_back(tab);
    browser.go_back(tab);
    assert_eq!(shown(&browser), "elaris://history");
    assert!(!browser.tab(tab).unwrap().can_go_back);
    browser.go_back(tab);
    assert_eq!(
        shown(&browser),
        "elaris://history",
        "nothing before the first page"
    );

    browser.go_forward(tab);
    assert_eq!(shown(&browser), "elaris://settings/privacy");
    // Going somewhere new drops the pages Forward would have returned to.
    browser
        .navigate_internal(tab, InternalRoute::Page(InternalPage::Bookmarks))
        .unwrap();
    assert!(!browser.tab(tab).unwrap().can_go_forward);
    // Showing the page already shown adds nothing to go back through.
    browser
        .navigate_internal(tab, InternalRoute::Page(InternalPage::Bookmarks))
        .unwrap();
    browser.go_back(tab);
    assert_eq!(shown(&browser), "elaris://settings/privacy");
    assert!(
        sent(&fake)
            .iter()
            .all(|command| !matches!(command, Command::View(..))),
        "stepping through native pages sends the engine nothing"
    );
}

#[test]
fn a_deep_link_opens_its_section_and_a_bad_one_is_not_found() {
    let (mut browser, _) = ready();
    let privacy = browser.open_tab("elaris://settings/privacy").unwrap();
    let route = browser.tab(privacy).unwrap().internal.clone().unwrap();
    assert_eq!(route.section(), Some("privacy"));
    assert_eq!(browser.tab(privacy).unwrap().title, "Settings");

    let bad = browser.open_tab("elaris://settings/nope").unwrap();
    assert!(matches!(
        browser.tab(bad).unwrap().internal,
        Some(InternalRoute::NotFound(_))
    ));
}

#[test]
fn web_content_cannot_reach_internal_pages_through_sections_titles_or_new_tabs() {
    let (mut browser, fake) = ready();
    let website = browser.open_tab("example.com").unwrap();
    browser.poll();
    sent(&fake);
    let tabs_before = browser.tabs().len();

    for update in [
        TabUpdate::Navigation("elaris://settings/privacy".into()),
        TabUpdate::NavigationCommitted("elaris://downloads?q=secret".into()),
        TabUpdate::Title("Settings".into()),
    ] {
        fake.updates.send(Update::Tab(website, update)).unwrap();
    }
    // A page may ask for a new tab at any internal address, deep links included.
    fake.updates
        .send(Update::NewTab(
            website,
            "elaris://settings/about".into(),
            1,
            true,
        ))
        .unwrap();
    browser.poll();

    let tab = browser.tab(website).unwrap();
    assert!(
        !tab.is_internal(),
        "a page titled Settings is still a website"
    );
    assert_eq!(tab.title, "Settings");
    assert_eq!(tab.url, "https://example.com");
    assert_eq!(browser.tabs().len(), tabs_before, "no internal tab opened");
}

#[test]
fn moving_between_internal_pages_keeps_the_tabs_own_state() {
    let (mut browser, _) = ready();
    let tab = browser.open_tab("elaris://settings").unwrap();
    {
        let tab = browser.tab_mut(tab).unwrap();
        tab.muted = true;
        tab.zoom_override = Some(150);
    }
    browser
        .navigate_internal(
            tab,
            InternalRoute::parse("elaris://settings/privacy").unwrap(),
        )
        .unwrap();
    let tab = browser.tab(tab).unwrap();
    assert!(tab.muted && tab.zoom_override == Some(150));
}

fn web_history(browser: &mut Browser, fake: &FakeEngine, id: TabId, back: bool, forward: bool) {
    fake.updates
        .send(Update::Tab(id, TabUpdate::History { back, forward }))
        .unwrap();
    browser.poll();
}

#[test]
fn back_from_the_first_website_returns_to_the_internal_page_and_forward_loads_it_again() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("elaris://history").unwrap();
    browser.navigate(tab, "example.com").unwrap();
    browser.poll();
    sent(&fake);
    web_history(&mut browser, &fake, tab, false, false);
    assert!(!browser.tab(tab).unwrap().is_internal());
    assert!(
        browser.tab(tab).unwrap().can_go_back,
        "the page it came from"
    );
    assert!(!browser.tab(tab).unwrap().can_go_forward);

    // With an earlier website entry, Back is Ladybird's.
    web_history(&mut browser, &fake, tab, true, false);
    browser.go_back(tab);
    assert!(matches!(
        sent(&fake).as_slice(),
        [Command::View(_, ViewCommand::Traverse(-1))]
    ));
    assert!(!browser.tab(tab).unwrap().is_internal());

    // At the first entry, Back is the internal page and the view closes.
    web_history(&mut browser, &fake, tab, false, true);
    browser.go_back(tab);
    let commands = sent(&fake);
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Close(id) if *id == tab))
    );
    let shown = browser.tab(tab).unwrap();
    assert_eq!(shown.url, "elaris://history");
    assert!(shown.is_internal() && !shown.can_go_back && shown.can_go_forward);

    browser.go_forward(tab);
    let shown = browser.tab(tab).unwrap();
    assert!(!shown.is_internal());
    assert_eq!(shown.url, "https://example.com");
    assert!(shown.can_go_back);
}

#[test]
fn a_new_internal_page_ends_the_website_forward_would_have_returned_to() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("elaris://history").unwrap();
    browser.navigate(tab, "example.com").unwrap();
    browser.poll();
    web_history(&mut browser, &fake, tab, false, false);
    browser.go_back(tab);
    assert!(browser.tab(tab).unwrap().can_go_forward);
    browser
        .navigate_internal(tab, InternalRoute::Page(InternalPage::Bookmarks))
        .unwrap();
    assert!(!browser.tab(tab).unwrap().can_go_forward);
    browser.go_back(tab);
    assert_eq!(browser.tab(tab).unwrap().url, "elaris://history");
}

#[test]
fn a_website_opened_from_a_trusted_internal_page_in_a_new_tab_has_nothing_to_go_back_to() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("example.com").unwrap();
    browser.poll();
    web_history(&mut browser, &fake, tab, false, false);
    assert!(!browser.tab(tab).unwrap().can_go_back);
}

#[test]
fn leaving_a_website_for_an_internal_page_keeps_earlier_internal_entries() {
    let (mut browser, fake) = connected();
    let tab = browser.open_tab("elaris://history").unwrap();
    browser.navigate(tab, "example.com").unwrap();
    browser.poll();
    web_history(&mut browser, &fake, tab, true, false);
    browser
        .navigate_internal(tab, InternalRoute::Page(InternalPage::Downloads))
        .unwrap();
    assert!(browser.tab(tab).unwrap().can_go_back);
    browser.go_back(tab);
    assert_eq!(browser.tab(tab).unwrap().url, "elaris://history");
}

#[test]
fn a_tab_zooms_by_its_own_profiles_preferences_wherever_it_is() {
    let (mut browser, fake) = ready();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let site = || [("https://example.com".into(), 150)].into();
    browser.set_zoom_preferences(other, 100, &site());
    let space = browser.active_space();
    let mine = browser.open_tab("example.com").unwrap();
    let theirs = browser
        .restore_tab_into(
            "example.com",
            "",
            false,
            crate::tab::TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    commit_zoom_test_page(&mut browser, &fake, mine, "https://example.com/");
    commit_zoom_test_page(&mut browser, &fake, theirs, "https://example.com/");
    assert_eq!(browser.page_zoom(browser.tab(mine).unwrap()), 100);
    assert_eq!(browser.page_zoom(browser.tab(theirs).unwrap()), 150);

    zoom_commands(&fake);
    let change = browser.change_zoom(theirs, 10);
    assert_eq!(
        change,
        Some((other, "https://example.com".into(), Some(160)))
    );
    assert_eq!(
        zoom_commands(&fake),
        [view(theirs, ViewCommand::SetZoom(160))]
    );
    assert_eq!(browser.page_zoom(browser.tab(mine).unwrap()), 100);
}
