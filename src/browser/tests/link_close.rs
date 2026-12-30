// SPDX-License-Identifier: GPL-3.0-only

//! Which tab shows after one a page opened closes.

use super::*;
use crate::browser::peek::Destination;
use crate::engine::{TabUpdate, Update};
use crate::tab::TabSection;

/// A tab whose page has the links, with another tab after it, so that tab, not the source, is the
/// neighbour of whatever the source opens.
fn source_and_other() -> (Browser, FakeEngine, TabId, TabId) {
    let (mut browser, fake) = ready();
    let source = browser.open_tab("https://source.example/").unwrap();
    let other = browser.open_tab("https://other.example/").unwrap();
    browser.activate_tab(source);
    browser.poll();
    (browser, fake, source, other)
}

/// The tab `update` opens.
fn opened(browser: &mut Browser, fake: &FakeEngine, update: Update) -> TabId {
    let before: Vec<_> = browser.tabs().iter().map(Tab::id).collect();
    fake.updates.send(update).unwrap();
    browser.poll();
    browser
        .tabs()
        .iter()
        .map(Tab::id)
        .find(|id| !before.contains(id))
        .unwrap()
}

fn open_link(browser: &mut Browser, fake: &FakeEngine, source: TabId, activate: bool) -> TabId {
    let url = "https://link.example/".into();
    opened(browser, fake, Update::NewTab(source, url, 1, activate))
}

fn active(browser: &Browser) -> Option<TabId> {
    browser.active_tab().map(Tab::id)
}

#[test]
fn closing_a_link_tab_returns_to_a_regular_or_favourite_source() {
    for section in [
        TabSection::Regular,
        TabSection::Pinned,
        TabSection::Favourite,
    ] {
        let (mut browser, fake, source, _) = source_and_other();
        browser.move_tab_to(source, section, 0).unwrap();
        let link = open_link(&mut browser, &fake, source, true);
        assert_eq!(active(&browser), Some(link));
        // Browsing on in the new tab makes Back stay in it, but closing still returns.
        browser.tab_mut(link).unwrap().update(TabUpdate::History {
            back: true,
            forward: false,
        });

        browser.close_tab(link);
        assert_eq!(active(&browser), Some(source), "{section:?}");
    }
}

#[test]
fn closing_a_link_tab_skips_a_hibernated_source() {
    let (mut browser, fake, source, other) = source_and_other();
    browser
        .move_tab_to(source, TabSection::Favourite, 0)
        .unwrap();
    let link = open_link(&mut browser, &fake, source, true);
    browser.reset_to_pinned_page(source, true).unwrap();

    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
    assert!(browser.tab(source).unwrap().asleep);
}

#[test]
fn closing_a_popup_returns_to_its_opener_however_it_closes() {
    for by_page in [false, true] {
        let (mut browser, fake, source, _) = source_and_other();
        let popup = opened(&mut browser, &fake, Update::Popup(source, 1, true, false));
        assert_eq!(active(&browser), Some(popup));
        assert!(
            !browser.can_go_back(browser.tab(popup).unwrap()),
            "Back never closes a popup"
        );
        if by_page {
            fake.updates.send(Update::PopupClosed(popup)).unwrap();
            browser.poll();
        } else {
            browser.close_tab(popup);
        }
        assert_eq!(active(&browser), Some(source));
    }
}

#[test]
fn closing_a_tab_kept_from_peek_returns_to_its_source() {
    let (mut browser, fake, source, _) = source_and_other();
    fake.updates
        .send(Update::Peek(source, "https://link.example/".into(), 1))
        .unwrap();
    browser.poll();
    let link = browser.promote_peek(Destination::Tab).unwrap();
    assert_eq!(active(&browser), Some(link));
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
}

#[test]
fn a_chain_of_links_closes_back_to_where_it_began() {
    let (mut browser, fake, source, _) = source_and_other();
    let first = open_link(&mut browser, &fake, source, true);
    let second = open_link(&mut browser, &fake, first, true);
    browser.close_tab(second);
    assert_eq!(active(&browser), Some(first));
    browser.close_tab(first);
    assert_eq!(active(&browser), Some(source));
}

#[test]
fn a_link_whose_source_closed_first_hands_over_to_its_neighbour() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    browser.close_tab(source);
    assert_eq!(active(&browser), Some(link), "an inactive tab closed");
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
}

#[test]
fn closing_a_link_tab_stays_in_its_space_when_the_source_moved_out() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    let home = browser.active_space();
    let work = browser
        .create_space("Work", None, None, browser.active_profile())
        .unwrap();
    assert!(browser.move_tab_to_space(source, work));
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
    assert_eq!(browser.active_space(), home);
}

#[test]
fn a_favourite_source_counts_only_where_the_space_shows_it() {
    for separate in [false, true] {
        let (mut browser, fake, source, other) = source_and_other();
        browser
            .move_tab_to(source, TabSection::Favourite, 0)
            .unwrap();
        browser.set_separate_favourites(separate);
        let link = open_link(&mut browser, &fake, source, true);
        let work = browser
            .create_space("Work", None, None, browser.active_profile())
            .unwrap();
        for tab in [other, link] {
            assert!(browser.move_tab_to_space(tab, work));
        }
        browser.activate_tab(source);
        browser.activate_tab(link);
        assert_eq!(browser.active_space(), work);

        browser.close_tab(link);
        let expected = if separate { other } else { source };
        assert_eq!(active(&browser), Some(expected), "separate: {separate}");
        assert_eq!(browser.active_space(), work);
    }
}

#[test]
fn visiting_another_space_and_back_keeps_the_way_back_to_a_shared_favourite() {
    let (mut browser, fake, source, other) = source_and_other();
    browser
        .move_tab_to(source, TabSection::Favourite, 0)
        .unwrap();
    let home = browser.active_space();
    let work = browser
        .create_space("Work", None, None, browser.active_profile())
        .unwrap();
    // The other space was left on the favourite too, so it shows it again.
    browser.focus_space(work);
    browser.activate_tab(source);
    browser.focus_space(home);
    browser.activate_tab(source);
    let link = open_link(&mut browser, &fake, source, true);
    browser.focus_space(work);
    assert_eq!(active(&browser), Some(source));
    browser.focus_space(home);
    assert_eq!(active(&browser), Some(link));

    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
    // The space is now on the favourite, and comes back on it.
    browser.focus_space(work);
    browser.focus_space(home);
    assert_eq!(active(&browser), Some(source));

    // A tab the other space shows instead was used in between, so the neighbour takes over.
    let link = open_link(&mut browser, &fake, source, true);
    browser.focus_space(work);
    let theirs = browser.open_tab("https://work.example/").unwrap();
    browser.activate_tab(theirs);
    browser.focus_space(home);
    assert_eq!(active(&browser), Some(link));
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
}

#[test]
fn switching_away_and_back_before_closing_hands_over_to_the_neighbour() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    browser.activate_tab(other);
    browser.activate_tab(link);
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
}

#[test]
fn a_background_link_returns_only_when_visited_straight_from_its_source() {
    for detour in [false, true] {
        let (mut browser, fake, source, other) = source_and_other();
        let link = open_link(&mut browser, &fake, source, false);
        assert_eq!(active(&browser), Some(source));
        if detour {
            browser.activate_tab(other);
        }
        browser.activate_tab(link);
        browser.close_tab(link);
        let expected = if detour { other } else { source };
        assert_eq!(active(&browser), Some(expected), "detour: {detour}");
    }
}

#[test]
fn closing_an_inactive_link_tab_keeps_the_active_one() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    browser.activate_tab(other);
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
}

#[test]
fn closing_a_link_pane_stays_in_its_split() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    browser.begin_split(other, 0);
    browser.place_split(link, 1);
    browser.activate_tab(source);
    browser.activate_tab(link);
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other), "the pane left takes over");
}

#[test]
fn closing_a_link_pane_focuses_its_source_in_the_same_split() {
    let (mut browser, _fake, source, other) = source_and_other();
    browser.set_split_view_limit(3);
    browser.begin_split(source, 0);
    browser.place_split(other, 1);
    browser.activate_tab(source);
    let link = browser
        .split_context_link(source, "https://link.example/".into(), 1)
        .unwrap();
    assert_eq!(
        browser.split.unwrap().panes(),
        [Some(source), Some(other), Some(link)]
    );
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
    assert_eq!(browser.visible_tabs(), [Some(source), Some(other)]);
}

#[test]
fn a_source_focused_in_its_split_still_returns_to_the_tab_that_opened_it() {
    let (mut browser, fake, first, other) = source_and_other();
    browser.set_split_view_limit(3);
    let source = open_link(&mut browser, &fake, first, true);
    browser.split = crate::browser::split::Split::of(&[source, other], 0.5);
    let link = browser
        .split_context_link(source, "https://link.example/".into(), 2)
        .unwrap();
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
    browser.exit_split(Some(source));
    browser.close_tab(source);
    assert_eq!(active(&browser), Some(first));
}

#[test]
fn a_link_tab_that_moved_on_to_an_internal_page_still_returns() {
    let (mut browser, fake, source, _) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    let history = InternalRoute::parse("elaris://history").unwrap();
    browser.navigate_internal(link, history).unwrap();
    assert!(browser.tab(link).unwrap().is_internal());
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
}

#[test]
fn closing_a_link_opened_in_split_returns_to_its_source_once_the_split_ends() {
    let (mut browser, _fake, source, _) = source_and_other();
    let link = browser
        .split_context_link(source, "https://link.example/".into(), 1)
        .unwrap();
    browser.exit_split(Some(link));
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
}

#[test]
fn closing_a_link_tab_brings_back_the_split_its_source_is_in() {
    let (mut browser, fake, source, other) = source_and_other();
    browser.begin_split(other, 0);
    browser.place_split(source, 1);
    let link = open_link(&mut browser, &fake, source, true);
    assert_eq!(browser.visible_tabs(), [Some(link), None]);
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(source));
    assert_eq!(browser.visible_tabs(), [Some(other), Some(source)]);
}

#[test]
fn moving_a_link_tab_to_another_window_shows_its_neighbour() {
    let (mut browser, fake, source, other) = source_and_other();
    let link = open_link(&mut browser, &fake, source, true);
    let mut window = Browser::default();
    window.connect(browser.engine.clone().unwrap());
    browser
        .transfer_tab(&mut window, link, TabSection::Regular, 0)
        .unwrap();
    assert_eq!(active(&browser), Some(other));
    assert_eq!(active(&window), Some(link));
    // The tab forgets its source with the window it left.
    window
        .transfer_tab(&mut browser, link, TabSection::Regular, 2)
        .unwrap();
    browser.activate_tab(source);
    browser.activate_tab(link);
    browser.close_tab(link);
    assert_eq!(active(&browser), Some(other));
}
