// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::split::Split;
use crate::tab::TabSection;
use elaris_core::context::ProfileId;

fn two_spaces() -> (Browser, elaris_session::spaces::SpaceId) {
    let mut browser = Browser::default();
    let work = browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    (browser, work)
}

#[test]
fn private_windows_keep_one_space() {
    let mut browser = Browser {
        private: true,
        ..Browser::default()
    };
    assert!(
        browser
            .create_space("Nope", None, None, elaris_core::context::ProfileId::DEFAULT)
            .is_none()
    );
}

/// A browser whose second space, Work, browses with a second profile.
fn space_of_other_profile() -> (Browser, elaris_session::spaces::SpaceId, ProfileId) {
    let mut browser = Browser::default();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let work = browser.create_space("Work", None, None, other).unwrap();
    (browser, work, other)
}

#[test]
fn a_private_window_of_another_profile_opens_its_pages() {
    let other = crate::profiles::other_profile_id();
    let mut browser = Browser::default();
    browser.start_in_profile(other, None);
    browser.enter_private_mode();
    let (engine, fake) = Engine::fake();
    browser.connect(engine);
    lay_out(&mut browser, [100.0, 50.0], 1.0, false);
    let tab = browser.open_tab("https://private.example/").unwrap();
    browser.poll();
    assert!(sent(&fake).iter().any(|command| matches!(
        command,
        Command::Open(id, _, context, ..)
            if *id == tab && context.key == ContextKey::Private(other)
    )));
}

#[test]
fn a_link_opened_in_split_view_keeps_its_pages_profile_and_space() {
    let (mut browser, _, other) = space_of_other_profile();
    let home = browser.active_space();
    let source = browser
        .restore_tab_into(
            "https://work.example/",
            "",
            false,
            TabSection::Regular,
            home,
            other,
        )
        .unwrap();
    browser.activate_tab(source);
    let link = browser
        .split_context_link(source, "https://link.example/".into(), 3)
        .unwrap();
    let link = browser.tab(link).unwrap();
    assert_eq!(link.profile(), other);
    assert_eq!(link.space(), home);
}

#[test]
fn a_split_keeps_the_panes_its_own_profile_allows() {
    let (mut browser, work, other) = space_of_other_profile();
    browser.set_other_split_limit(other, 4);
    browser.focus_space(work);
    let tabs = ["a.example", "b.example", "c.example", "d.example"]
        .map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(tabs[0]);
    browser.split = Split::of(&tabs, 0.5);
    let panes = |browser: &Browser| browser.splits().next().unwrap().pane_count;

    browser.set_split_view_limit(3);
    assert_eq!(panes(&browser), 4);
    browser.follow_split_limit(ProfileId::DEFAULT, other, 4);
    browser.trim_splits();
    assert_eq!(panes(&browser), 4);
    browser.follow_split_limit(other, ProfileId::DEFAULT, 2);
    browser.trim_splits();
    assert_eq!(panes(&browser), 4);
    browser.set_other_split_limit(other, 2);
    assert_eq!(panes(&browser), 2);
}

#[test]
fn placing_and_restoring_a_split_follow_its_own_profiles_pane_limit() {
    let (mut browser, work, other) = space_of_other_profile();
    browser.set_split_view_limit(2);
    browser.set_other_split_limit(other, 3);
    browser.focus_space(work);
    let tabs = ["a.example", "b.example", "c.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(tabs[0]);
    browser.split = Split::of(&tabs[..2], 0.5);
    let panes = |browser: &Browser| browser.splits().next().map(|split| split.pane_count);
    assert_eq!(browser.link_side(tabs[0]), 2);
    browser.place_split(tabs[2], 2);
    assert_eq!(panes(&browser), Some(3));
    assert!(!browser.add_split_pane(false));

    let folder = browser.create_folder(&tabs, "Folder").unwrap();
    let snapshot = browser.snapshot_folder(folder).unwrap();
    for tab in tabs {
        browser.close_tab(tab);
    }
    assert_eq!(panes(&browser), None);
    browser.build_folder(&snapshot).unwrap();
    assert_eq!(panes(&browser), Some(3));

    // The other way round, a stricter profile holds in a window that allows more.
    browser.set_split_view_limit(4);
    browser.set_other_split_limit(other, 2);
    assert_eq!(panes(&browser), Some(2));
    browser.build_folder(&snapshot).unwrap();
    assert!(browser.splits().all(|split| split.pane_count == 2));
}

#[test]
fn a_foreign_favourite_needs_a_destination_and_cannot_stay_selected_when_hidden() {
    let (mut browser, work, other) = space_of_other_profile();
    let home = browser.spaces().first();
    browser.focus_space(work);
    let tab = browser.open_tab("https://work.example/").unwrap();
    browser.move_tab_to_space(tab, home);
    browser.focus_space(home);
    browser.activate_tab(tab);
    browser.move_tab_to(tab, TabSection::Favourite, 0).unwrap();
    assert!(browser.active_tab().is_none());
    browser.focus_space(work);
    assert_eq!(browser.shown_tabs()[0].id(), tab);
    browser.move_tab_to(tab, TabSection::Regular, 0).unwrap();
    browser.set_space_profile(work, ProfileId::DEFAULT);
    assert_eq!(browser.tab(tab).unwrap().profile(), other);
    assert!(browser.move_tab_to(tab, TabSection::Favourite, 0).is_err());
    assert!(browser.shows(browser.tab(tab).unwrap()));
}

#[test]
fn a_tab_moving_to_a_space_of_another_profile_keeps_its_view_and_owner() {
    let (mut browser, fake) = super::connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let work = browser.create_space("Work", None, None, other).unwrap();
    let tab = browser.open_tab("https://a.example/page").unwrap();
    browser.poll();
    super::sent(&fake);
    assert!(browser.move_tab_to_space(tab, work));
    let moved = browser.tab(tab).unwrap();
    assert_eq!(moved.space(), work);
    assert_eq!(moved.profile(), ProfileId::DEFAULT);
    assert!(
        !super::sent(&fake)
            .iter()
            .any(|command| matches!(command, Command::Close(_) | Command::Open(..))),
        "the live view moves as it is"
    );
}

#[test]
fn a_space_holds_tabs_of_several_profiles() {
    let (mut browser, work, other) = space_of_other_profile();
    let home = browser.open_tab("https://home.example/").unwrap();
    assert!(browser.move_tab_to_space(home, work));
    browser.focus_space(work);
    let own = browser.open_tab("https://work.example/").unwrap();
    let shown: Vec<_> = browser.shown_tabs().iter().map(Tab::id).collect();
    assert_eq!(shown, [home, own]);
    assert_eq!(browser.tab(own).unwrap().profile(), other);
    assert!(browser.differs_from_space(browser.tab(home).unwrap()));
    assert!(!browser.differs_from_space(browser.tab(own).unwrap()));
}

#[test]
fn changing_a_space_profile_leaves_its_tabs_alone() {
    let (mut browser, _, other) = space_of_other_profile();
    let first = browser.spaces().first();
    let web = browser.open_tab("https://a.example/").unwrap();
    browser.set_space_profile(first, other);
    assert_eq!(browser.active_profile(), other);
    assert_eq!(browser.tab(web).unwrap().profile(), ProfileId::DEFAULT);
    assert_eq!(browser.active_tab().map(Tab::id), Some(web));
    let fresh = browser.open_tab("https://b.example/").unwrap();
    assert_eq!(browser.tab(fresh).unwrap().profile(), other);
}

#[test]
fn other_profiles_favourites_stay_behind_every_tab_after_a_relayout() {
    let (mut browser, work, other) = space_of_other_profile();
    browser.focus_space(work);
    let theirs = browser.open_tab("https://theirs.example/").unwrap();
    browser
        .move_tab_to(theirs, TabSection::Favourite, 0)
        .unwrap();
    browser.focus_space(browser.spaces().first());
    let ours = browser.open_tab("https://ours.example/").unwrap();
    browser.move_tab_to(ours, TabSection::Favourite, 0).unwrap();
    browser.open_tab("https://regular.example/").unwrap();
    let order: Vec<_> = browser.tabs().iter().map(Tab::id).collect();
    assert_eq!(order.first(), Some(&ours));
    assert_eq!(order.last(), Some(&theirs));
    assert_eq!(browser.tab(theirs).unwrap().profile(), other);
}

/// A mini link with no window to open in falls back to this.
#[test]
fn a_prepared_link_opens_in_its_pages_space_and_profile() {
    let (mut browser, fake) = super::connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let work = browser.create_space("Work", None, None, other).unwrap();
    browser.focus_space(work);
    let source = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(browser.spaces().first());
    super::sent(&fake);

    let link = browser
        .insert_prepared(source, "https://link.example/".into(), 9, true)
        .unwrap();
    let tab = browser.tab(link).unwrap();
    assert_eq!((tab.space(), tab.profile()), (work, other));
    assert_eq!(browser.active_tab().unwrap().id(), link);
    let load = ViewCommand::LoadPrepared { source, request: 9 };
    assert!(super::sent(&fake).contains(&view(link, load)));
}

#[test]
fn each_profile_paces_its_own_pages_to_the_display() {
    let (mut browser, fake) = super::connected();
    let ours = browser.open_tab("https://home.example/").unwrap();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let work = browser.create_space("Work", None, None, other).unwrap();
    browser.focus_space(work);
    let theirs = browser.open_tab("https://work.example/").unwrap();
    super::sent(&fake);
    browser.set_display(165.0.into());
    let sent = super::sent(&fake);
    assert!(sent.contains(&Command::SetDisplay(vec![ours], 165.0.into())));
    assert!(sent.contains(&Command::SetDisplay(vec![theirs], 165.0.into())));
}

#[test]
fn a_popup_browses_with_its_openers_profile_not_its_spaces() {
    let (mut browser, _work, other) = space_of_other_profile();
    let space = browser.active_space();
    let opener = browser
        .restore_tab_into(
            "https://a.example/",
            "",
            false,
            TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    browser.insert_popup(opener, 1, false);
    let popup = browser.tabs().last().unwrap();
    assert_ne!(popup.id(), opener);
    assert_eq!((popup.space(), popup.profile()), (space, other));
}

#[test]
fn a_profile_is_let_go_once_no_space_or_tab_uses_it() {
    let (mut browser, work, other) = space_of_other_profile();
    let home = browser.spaces().first();
    let tab = browser
        .restore_tab_into(
            "https://work.example/",
            "",
            true,
            TabSection::Regular,
            home,
            other,
        )
        .unwrap();
    browser.set_space_profile(work, ProfileId::DEFAULT);
    assert!(
        browser
            .retire_unused_profiles(|profile| profile == ProfileId::DEFAULT)
            .is_empty(),
        "a Work tab still uses it"
    );
    browser.close_tab(tab);
    assert_eq!(
        browser.retire_unused_profiles(|profile| profile == ProfileId::DEFAULT),
        [other]
    );
    assert_eq!(browser.profile_by_raw(other.raw()), None);
}

#[test]
fn the_last_space_of_a_profile_names_the_favourites_it_alone_shows() {
    let (mut browser, work, other) = space_of_other_profile();
    let home = browser.spaces().first();
    let mail = browser
        .restore_tab_into(
            "https://work.example/",
            "Work mail",
            true,
            TabSection::Favourite,
            work,
            other,
        )
        .unwrap();
    assert_eq!(browser.favourites_stranded_by(work), [mail]);
    assert!(browser.favourites_stranded_by(home).is_empty());

    let second = browser.create_space("Work 2", None, None, other).unwrap();
    assert!(browser.favourites_stranded_by(work).is_empty());
    assert!(browser.favourites_stranded_by(second).is_empty());
}

/// Opens `url` in the active space and makes it a favourite there.
fn favourite(browser: &mut Browser, url: &str) -> TabId {
    let tab = browser.open_tab(url).unwrap();
    let last = browser.section_tabs(TabSection::Favourite).count();
    browser
        .move_tab_to(tab, TabSection::Favourite, last)
        .unwrap();
    tab
}

fn favourites_shown(browser: &Browser) -> Vec<TabId> {
    browser
        .section_tabs(TabSection::Favourite)
        .map(Tab::id)
        .collect()
}

#[test]
fn separate_favourites_never_leave_their_profile() {
    let (mut browser, work, other) = space_of_other_profile();
    let home = browser.spaces().first();
    let ours = favourite(&mut browser, "https://ours.example/");
    browser.focus_space(work);
    let theirs = favourite(&mut browser, "https://theirs.example/");
    browser.focus_space(home);
    browser.set_separate_favourites(true);
    let kept = |browser: &Browser, tab| browser.tab(tab).unwrap().favourite_space();
    assert_eq!(kept(&browser, ours), Some(home));
    assert_eq!(kept(&browser, theirs), Some(work));

    // Its space takes another profile, so it moves to one that still has its own.
    let spare = browser.create_space("Spare", None, None, other).unwrap();
    browser.set_space_profile(work, ProfileId::DEFAULT);
    assert_eq!(kept(&browser, theirs), Some(spare));
    browser.focus_space(work);
    assert!(favourites_shown(&browser).is_empty());
    browser.focus_space(spare);
    assert_eq!(favourites_shown(&browser), [theirs]);
}

#[test]
fn favourites_wait_hidden_until_a_space_takes_their_profile_again() {
    for separate in [true, false] {
        let mut browser = Browser::default();
        let other = crate::profiles::other_profile_id();
        browser.add_profile(other, None);
        browser.set_separate_favourites(separate);
        let home = browser.active_space();
        let own = browser.open_tab("https://own.example/").unwrap();
        let ours = favourite(&mut browser, "https://ours.example/");
        browser.activate_tab(ours);

        browser.set_space_profile(home, other);
        assert!(favourites_shown(&browser).is_empty());
        assert_eq!(browser.active_tab().map(Tab::id), Some(own));
        assert_eq!(browser.tab(ours).unwrap().profile(), ProfileId::DEFAULT);
        browser.activate_tab(ours);
        assert_eq!(browser.active_tab().map(Tab::id), Some(own));
        assert!(browser.duplicate_tab(ours).is_none());
        let theirs = favourite(&mut browser, "https://theirs.example/");
        assert_eq!(favourites_shown(&browser), [theirs]);
        assert!(
            browser
                .retire_unused_profiles(|profile| profile == other)
                .is_empty(),
            "the hidden favourite still uses its profile"
        );

        browser.set_space_profile(home, ProfileId::DEFAULT);
        assert_eq!(favourites_shown(&browser), [ours]);
        browser.set_space_profile(home, other);
        assert_eq!(favourites_shown(&browser), [theirs]);
    }
}

#[test]
fn a_shared_favourite_remembers_its_space_through_another_profile() {
    let (mut browser, _) = two_spaces();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let home = browser.active_space();
    browser.set_separate_favourites(true);
    let tab = favourite(&mut browser, "https://home.example/");
    browser.set_separate_favourites(false);
    browser.set_space_profile(home, other);
    browser.set_space_profile(home, ProfileId::DEFAULT);
    browser.set_separate_favourites(true);
    assert_eq!(browser.tab(tab).unwrap().favourite_space(), Some(home));
}

#[test]
fn changing_a_space_profile_parks_a_split_with_a_favourite_it_hides() {
    let (mut browser, _, other) = space_of_other_profile();
    let home = browser.spaces().first();
    browser
        .create_space("Second", None, None, ProfileId::DEFAULT)
        .unwrap();
    let tab = favourite(&mut browser, "https://fav.example/");
    let own = browser.open_tab("https://own.example/").unwrap();
    browser.split = Split::of(&[own, tab], 0.5);
    browser.activate_tab(own);
    browser.set_space_profile(home, other);
    assert!(browser.split.is_none());
    assert_eq!(browser.parked_splits.len(), 1);
    assert_eq!(browser.active_tab().map(Tab::id), Some(own));
}
