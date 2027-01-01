// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::browser::split::Split;
use crate::tab::TabSection;
use elaris_core::context::ProfileId;

fn urls(browser: &Browser) -> Vec<String> {
    browser
        .shown_tabs()
        .iter()
        .map(|tab| tab.url.clone())
        .collect()
}

fn two_spaces() -> (Browser, elaris_session::spaces::SpaceId) {
    let mut browser = Browser::default();
    let work = browser
        .create_space("Work", None, None, elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    (browser, work)
}

#[test]
fn each_space_shows_only_its_own_tabs() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    browser.open_tab("https://work.example/").unwrap();
    assert_eq!(urls(&browser), ["https://work.example/"]);
    assert_eq!(browser.tabs().len(), 2);
    browser.focus_space(browser.spaces().first());
    assert_eq!(urls(&browser), ["https://home.example/"]);
}

#[test]
fn a_space_remembers_the_tab_it_showed() {
    let (mut browser, work) = two_spaces();
    let first = browser.open_tab("https://a.example/").unwrap();
    let second = browser.open_tab("https://b.example/").unwrap();
    browser.activate_tab(second);
    browser.focus_space(work);
    assert!(browser.active_tab().is_none());
    browser.focus_space(browser.spaces().first());
    assert_eq!(browser.active_tab().map(Tab::id), Some(second));
    assert_ne!(Some(first), browser.active_tab().map(Tab::id));
}

#[test]
fn favourites_are_shared_by_every_space() {
    let (mut browser, work) = two_spaces();
    let tab = browser.open_tab("https://fav.example/").unwrap();
    browser.move_tab_to(tab, TabSection::Favourite, 0).unwrap();
    browser.focus_space(work);
    assert_eq!(urls(&browser), ["https://fav.example/"]);
}

#[test]
fn closing_the_last_tab_of_a_space_shows_the_blank_page_not_another_space() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    let only = browser.open_tab("https://work.example/").unwrap();
    browser.close_tab(only);
    assert!(browser.active_tab().is_none());
    assert_eq!(browser.active_space(), work);
}

#[test]
fn activating_a_tab_of_another_space_brings_its_space_forward() {
    let (mut browser, work) = two_spaces();
    let home = browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    browser.activate_tab(home);
    assert_eq!(browser.active_space(), browser.spaces().first());
    assert_eq!(browser.active_tab().map(Tab::id), Some(home));
}

#[test]
fn jumping_directly_to_another_spaces_tab_remembers_the_page_left_behind() {
    let (mut browser, work) = two_spaces();
    let home = browser.open_tab("home.example").unwrap();
    browser.focus_space(work);
    browser.open_tab("first.example").unwrap();
    let last = browser.open_tab("last.example").unwrap();
    browser.activate_tab(last);

    browser.activate_tab(home);
    assert_eq!(browser.active_space(), browser.spaces().first());
    browser.focus_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(last));
}

#[test]
fn tab_cycling_stays_in_the_space() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    let a = browser.open_tab("https://a.example/").unwrap();
    let b = browser.open_tab("https://b.example/").unwrap();
    assert_eq!(browser.tab_beside(a, 1), Some(b));
    assert_eq!(browser.tab_beside(b, 1), Some(a));
}

#[test]
fn moving_a_tab_to_another_space_leaves_its_old_one() {
    let (mut browser, work) = two_spaces();
    let a = browser.open_tab("https://a.example/").unwrap();
    let b = browser.open_tab("https://b.example/").unwrap();
    browser.activate_tab(a);
    assert!(browser.move_tab_to_space(a, work));
    assert_eq!(urls(&browser), ["https://b.example/"]);
    assert_eq!(browser.active_tab().map(Tab::id), Some(b));
    browser.focus_space(work);
    assert_eq!(urls(&browser), ["https://a.example/"]);
    assert!(!browser.move_tab_to_space(a, work));
}

#[test]
fn moving_several_tabs_shows_the_nearest_one_that_stays() {
    let (mut browser, work) = two_spaces();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| {
        browser
            .open_tab(&format!("https://{name}.example/"))
            .unwrap()
    });
    browser.activate_tab(a);
    browser.tab_mut(b).unwrap().asleep = true;
    assert!(browser.move_tabs_to_space(&[a, b, c], work).unwrap());
    assert_eq!(browser.active_tab().map(Tab::id), Some(d));
    assert!(
        browser.tab(b).unwrap().asleep,
        "a tab on its way out is never shown"
    );
    assert!(browser.move_tabs_to_space(&[d], work).unwrap());
    assert!(browser.active_tab().is_none());
    browser.focus_space(work);
    assert_eq!(
        urls(&browser),
        ["a", "b", "c", "d"].map(|name| format!("https://{name}.example/"))
    );
}

#[test]
fn asking_to_move_the_favourite_on_screen_keeps_it_there() {
    let (mut browser, work) = two_spaces();
    let favourite = browser.open_tab("https://a.example/").unwrap();
    browser.open_tab("https://b.example/").unwrap();
    browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    browser.activate_tab(favourite);
    assert!(!browser.move_tabs_to_space(&[favourite], work).unwrap());
    assert_eq!(browser.active_tab().map(Tab::id), Some(favourite));
}

#[test]
fn moving_the_active_split_pane_keeps_the_other_pane_on_screen() {
    let (mut browser, work) = two_spaces();
    let a = browser.open_tab("https://a.example/").unwrap();
    let b = browser.open_tab("https://b.example/").unwrap();
    browser.begin_split(a, 0);
    browser.place_split(b, 1);
    assert_eq!(browser.active_tab().map(Tab::id), Some(b));

    assert!(browser.move_tab_to_space(b, work));
    assert_eq!(browser.active_tab().map(Tab::id), Some(a));
    assert!(browser.displayed_split().is_none());
    assert_eq!(urls(&browser), ["https://a.example/"]);
    browser.focus_space(work);
    assert_eq!(urls(&browser), ["https://b.example/"]);
}

#[test]
fn deleting_a_space_moves_its_tabs_to_a_neighbour() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    browser.open_tab("https://work.example/").unwrap();
    let first = browser.spaces().first();
    assert_eq!(browser.delete_space(work), Some(first));
    assert_eq!(browser.active_space(), first);
    assert_eq!(
        urls(&browser),
        ["https://home.example/", "https://work.example/"]
    );
    assert_eq!(browser.delete_space(first), None);
}

#[test]
fn deleting_a_background_space_keeps_the_one_on_screen() {
    let (mut browser, work) = two_spaces();
    let home = browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(browser.spaces().first());
    browser.delete_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home));
    assert_eq!(browser.tabs().len(), 2);
}

#[test]
fn folders_travel_with_their_space() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    let a = browser.open_tab("https://a.example/").unwrap();
    let b = browser.open_tab("https://b.example/").unwrap();
    browser.create_folder(&[a, b], "Pair").unwrap();
    assert_eq!(browser.section_root(TabSection::Regular).len(), 1);
    browser.focus_space(browser.spaces().first());
    assert_eq!(browser.section_root(TabSection::Regular).len(), 1);
    assert_eq!(urls(&browser), ["https://home.example/"]);
    browser.focus_space(work);
    assert_eq!(browser.section_root(TabSection::Regular).len(), 1);
    assert_eq!(browser.folders().len(), 1);
}

#[test]
fn reordering_spaces_keeps_every_tab() {
    let (mut browser, work) = two_spaces();
    browser.open_tab("https://home.example/").unwrap();
    browser.focus_space(work);
    browser.open_tab("https://work.example/").unwrap();
    browser.move_space(work, 0);
    assert_eq!(browser.spaces().first(), work);
    assert_eq!(browser.tabs().len(), 2);
    assert_eq!(urls(&browser), ["https://work.example/"]);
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

/// A space of another profile allowing four panes, with one split of four on screen and another
/// parked, beside a space of Default, which allows two.
fn two_wide_splits() -> (Browser, elaris_session::spaces::SpaceId, [TabId; 8]) {
    let (mut browser, work, other) = space_of_other_profile();
    browser.set_split_view_limit(2);
    browser.set_other_split_limit(other, 4);
    browser.focus_space(work);
    let tabs = ["a", "b", "c", "d", "e", "f", "g", "h"]
        .map(|name| browser.open_tab(&format!("{name}.example")).unwrap());
    browser.activate_tab(tabs[0]);
    browser.split = Split::of(&tabs[..4], 0.5);
    browser
        .parked_splits
        .push(Split::of(&tabs[4..], 0.5).unwrap());
    assert!(browser.splits().all(|split| split.pane_count == 4));
    (browser, work, tabs)
}

fn assert_splits_trimmed(browser: &Browser, tabs: &[TabId]) {
    let panes: Vec<_> = browser.splits().map(|split| split.pane_count).collect();
    assert_eq!(panes, [2, 2]);
    assert!(tabs.iter().all(|tab| browser.tab(*tab).is_some()));
}

#[test]
fn reassigning_a_space_trims_its_shown_and_parked_splits() {
    let (mut browser, work, tabs) = two_wide_splits();
    browser.set_space_profile(work, ProfileId::DEFAULT);
    assert_splits_trimmed(&browser, &tabs);
    assert_eq!(browser.active_tab().map(Tab::id), Some(tabs[0]));

    // A space that is not on screen is trimmed too.
    let (mut browser, work, tabs) = two_wide_splits();
    browser.focus_space(browser.spaces().first());
    browser.set_space_profile(work, ProfileId::DEFAULT);
    assert_splits_trimmed(&browser, &tabs);
}

#[test]
fn deleting_a_space_trims_its_splits_to_its_neighbours_limit() {
    let (mut browser, work, tabs) = two_wide_splits();
    let [remembered, kept, excluded, ..] = tabs;
    let home = browser.spaces().first();
    browser.focus_space(home);
    assert!(browser.active_tab().is_none());
    assert_eq!(browser.remembered_tab(work), Some(remembered));
    for id in [kept, excluded] {
        browser.tab_mut(id).unwrap().close_view(false);
    }
    let (engine, _fake) = Engine::fake();
    browser.connect(engine);
    assert!(browser.tab(kept).unwrap().asleep);
    assert!(browser.tab(excluded).unwrap().asleep);

    assert_eq!(browser.delete_space(work), Some(home));
    assert_splits_trimmed(&browser, &tabs);
    assert_eq!(browser.active_tab().map(Tab::id), Some(remembered));
    assert_eq!(browser.visible_tabs(), [Some(remembered), Some(kept)]);
    assert!(!browser.tab(kept).unwrap().asleep);
    assert!(browser.tab(excluded).unwrap().asleep);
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
fn deleting_a_space_moves_its_tabs_to_a_neighbour_with_their_owners() {
    let (mut browser, work, other) = space_of_other_profile();
    let first = browser.spaces().first();
    let home = browser.open_tab("https://home.example/").unwrap();
    assert_eq!(browser.delete_space(first), Some(work));
    assert_eq!(browser.tab(home).unwrap().space(), work);
    assert_eq!(browser.tab(home).unwrap().profile(), ProfileId::DEFAULT);
    assert_eq!(browser.active_profile(), other);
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

#[test]
fn a_page_a_work_tab_opens_after_switching_away_lands_in_work() {
    let (mut browser, fake) = super::connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let work = browser.create_space("Work", None, None, other).unwrap();
    browser.focus_space(work);
    let source = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(browser.spaces().first());
    fake.updates
        .send(crate::engine::Update::NewTab(
            source,
            "https://work.example/next".into(),
            1,
            false,
        ))
        .unwrap();
    browser.poll();
    let opened = browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "https://work.example/next")
        .unwrap();
    assert_eq!(opened.space(), work);
    assert_eq!(opened.profile(), other);
    assert_ne!(
        browser.active_space(),
        work,
        "a background tab does not switch spaces"
    );
    assert!(
        browser.active_tab().is_none(),
        "the empty space on screen stays empty"
    );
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
fn separate_favourites_show_only_in_their_space_and_keep_it_across_toggles() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let [a, b] =
        ["https://a.example/", "https://b.example/"].map(|url| favourite(&mut browser, url));
    browser.open_tab("https://home.example/").unwrap();
    assert!(browser.set_separate_favourites(true));
    assert!(!browser.set_separate_favourites(true), "nothing changed");
    assert_eq!(
        favourites_shown(&browser),
        [a, b],
        "unplaced ones land here"
    );

    browser.focus_space(work);
    assert!(favourites_shown(&browser).is_empty());
    let c = favourite(&mut browser, "https://c.example/");
    let d = favourite(&mut browser, "https://d.example/");
    browser.move_tab_to(d, TabSection::Favourite, 0).unwrap();
    assert_eq!(favourites_shown(&browser), [d, c]);

    browser.set_separate_favourites(false);
    assert_eq!(favourites_shown(&browser).len(), 4, "every one is shared");
    browser.focus_space(home);
    assert_eq!(favourites_shown(&browser).len(), 4);

    browser.set_separate_favourites(true);
    assert_eq!(favourites_shown(&browser), [a, b]);
    browser.focus_space(work);
    assert_eq!(favourites_shown(&browser), [d, c]);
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
fn a_hidden_favourite_can_ask_on_screen_whether_it_may_close() {
    let mut browser = Browser::default();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let home = browser.active_space();
    let own = browser.open_tab("https://own.example/").unwrap();
    let hidden = favourite(&mut browser, "https://fav.example/");
    browser.activate_tab(own);
    browser.set_space_profile(home, other);
    browser.tab_mut(hidden).unwrap().awaiting_close = true;
    browser.activate_tab(hidden);
    assert_eq!(browser.active_tab().map(Tab::id), Some(hidden));

    browser.tab_mut(hidden).unwrap().awaiting_close = false;
    browser.reconcile_visible_selection();
    assert_eq!(browser.active_tab().map(Tab::id), Some(own));
}

#[test]
fn deleting_a_space_keeps_its_separate_favourites() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    browser.set_separate_favourites(true);
    browser.focus_space(work);
    let tab = favourite(&mut browser, "https://fav.example/");
    browser.delete_space(work);
    assert_eq!(browser.active_space(), home);
    assert_eq!(favourites_shown(&browser), [tab]);
    assert_eq!(browser.tab(tab).unwrap().favourite_space(), Some(home));
}

#[test]
fn activating_a_separate_favourite_brings_its_space_forward() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    browser.set_separate_favourites(true);
    let tab = favourite(&mut browser, "https://fav.example/");
    browser.activate_tab(tab);
    browser.focus_space(work);
    assert!(browser.active_tab().is_none());
    browser.activate_tab(tab);
    assert_eq!(browser.active_space(), home);

    // Its space shows it again on return, as it would any tab of its own.
    browser.open_tab("https://home.example/").unwrap();
    browser.activate_tab(tab);
    browser.focus_space(work);
    browser.focus_space(home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(tab));
}

#[test]
fn hiding_the_active_favourite_selects_a_tab_on_screen() {
    let (mut browser, work) = two_spaces();
    let tab = favourite(&mut browser, "https://fav.example/");
    browser.set_separate_favourites(true);
    browser.set_separate_favourites(false);
    browser.focus_space(work);
    let own = browser.open_tab("https://work.example/").unwrap();
    browser.activate_tab(tab);
    browser.set_separate_favourites(true);
    assert_eq!(browser.active_space(), work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(own));
}

#[test]
fn a_space_does_not_return_to_a_tab_that_became_a_favourite() {
    let (mut browser, work, _) = space_of_other_profile();
    let home = browser.spaces().first();
    let own = browser.open_tab("https://own.example/").unwrap();
    browser.focus_space(work);
    let tab = browser.open_tab("https://fav.example/").unwrap();
    browser.move_tab_to_space(tab, home);
    browser.focus_space(home);
    browser.activate_tab(tab);
    browser.focus_space(work);
    // Home remembers it, but as a favourite it shows only with its own profile's spaces.
    browser.move_tab_to(tab, TabSection::Favourite, 0).unwrap();
    browser.focus_space(home);
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(own));
}

#[test]
fn a_copy_of_a_favourite_opens_where_the_favourite_shows() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let tab = favourite(&mut browser, "https://fav.example/");
    browser.focus_space(work);
    let shared = browser.duplicate_tab(tab).unwrap();
    assert_eq!(browser.tab(shared).unwrap().space(), work);

    browser.focus_space(home);
    browser.set_separate_favourites(true);
    browser.focus_space(work);
    let copy = browser.duplicate_tab(tab).unwrap();
    assert_eq!(browser.tab(copy).unwrap().space(), home);
}

#[test]
fn a_split_waits_parked_while_one_of_its_panes_is_hidden() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let tab = favourite(&mut browser, "https://fav.example/");
    browser.set_separate_favourites(true);
    browser.set_separate_favourites(false);
    browser.focus_space(work);
    let own = browser.open_tab("https://work.example/").unwrap();
    browser.split = Split::of(&[own, tab], 0.5);
    browser.activate_tab(own);

    browser.set_separate_favourites(true);
    assert!(browser.split.is_none());
    assert_eq!(browser.parked_splits.len(), 1);
    browser.activate_tab(own);
    assert_eq!(browser.visible_tabs(), [Some(own), None]);
    browser.activate_tab(tab);
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.visible_tabs(), [Some(tab), None]);
    assert_eq!(browser.parked_splits.len(), 1);

    browser.set_separate_favourites(false);
    browser.focus_space(work);
    browser.activate_tab(own);
    assert_eq!(browser.visible_tabs(), [Some(own), Some(tab)]);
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

#[test]
fn moving_the_active_tab_away_never_shows_its_hidden_split_partner() {
    let (mut browser, office, other) = space_of_other_profile();
    let personal = browser.spaces().first();
    let own = browser.open_tab("https://own.example/").unwrap();
    let stays = browser.open_tab("https://stays.example/").unwrap();
    let reading = browser
        .create_space("Reading", None, None, ProfileId::DEFAULT)
        .unwrap();
    browser.focus_space(reading);
    browser.open_tab("https://reading.example/").unwrap();
    browser.focus_space(personal);
    let hidden = favourite(&mut browser, "https://fav.example/");
    browser.split = Split::of(&[own, hidden], 0.5);
    browser.activate_tab(own);
    browser.set_space_profile(personal, other);
    assert_eq!(browser.active_tab().map(Tab::id), Some(own));
    assert_eq!(browser.parked_splits.len(), 1);

    assert!(browser.move_tabs_to_space(&[own], office).unwrap());
    assert_eq!(browser.active_space(), personal);
    assert_eq!(browser.active_tab().map(Tab::id), Some(stays));

    // With nothing else to show, the space goes blank rather than leave the screen.
    assert!(browser.move_tabs_to_space(&[stays], office).unwrap());
    assert_eq!(browser.active_space(), personal);
    assert!(browser.active_tab().is_none());
    assert_eq!(
        browser.tab(hidden).unwrap().section(),
        TabSection::Favourite
    );
}

#[test]
fn moving_one_pane_takes_its_whole_split_as_it_was() {
    let (mut browser, fake) = super::connected();
    let other = crate::profiles::other_profile_id();
    browser.add_profile(other, None);
    let home = browser.active_space();
    let work = browser.create_space("Work", None, None, other).unwrap();
    browser.set_split_view_limit(3);
    browser.set_other_split_limit(other, 3);
    let [a, before, b, c, stays] = ["a", "before", "b", "c", "stays"]
        .map(|name| browser.open_tab(&format!("{name}.example")).unwrap());
    browser.move_tab_to(b, TabSection::Pinned, 0).unwrap();
    let mut split = Split::of(&[c, a, b], 0.5).unwrap();
    split.dividers[0] = 0.25;
    browser.split = Some(split);
    browser.activate_tab(a);
    browser.poll();
    super::sent(&fake);

    assert!(browser.move_tabs_to_space(&[c], work).unwrap());
    assert_eq!(browser.active_space(), home);
    assert!(browser.split.is_none());
    assert!(browser.parked_splits == [split]);
    let staying: Vec<_> = browser.space_tabs().map(Tab::id).collect();
    assert_eq!(staying, [before, stays]);
    assert_eq!(browser.active_tab().map(Tab::id), Some(before));
    for id in [a, b, c] {
        let tab = browser.tab(id).unwrap();
        assert_eq!(tab.space(), work);
        assert_eq!(tab.profile(), ProfileId::DEFAULT);
    }
    assert!(
        !super::sent(&fake).iter().any(|command| matches!(
            command,
            Command::Close(id) | Command::Open(id, ..) if [a, b, c].contains(id)
        )),
        "the live pages move as they are"
    );

    browser.focus_space(work);
    let moved: Vec<_> = browser.space_tabs().map(Tab::id).collect();
    assert_eq!(moved, [b, a, c], "the pinned tab stays pinned");
    assert_eq!(browser.active_tab().map(Tab::id), Some(a));
    assert!(browser.split == Some(split));
}

#[test]
fn a_parked_split_moves_whole_beside_the_other_tabs_asked_for() {
    let (mut browser, work) = two_spaces();
    let [a, b, c, shown] =
        ["a", "b", "c", "shown"].map(|name| browser.open_tab(&format!("{name}.example")).unwrap());
    browser.parked_splits.push(Split::of(&[c, b], 0.5).unwrap());
    browser.activate_tab(shown);

    assert!(browser.move_tabs_to_space(&[a, b], work).unwrap());
    assert_eq!(browser.active_tab().map(Tab::id), Some(shown));
    assert_eq!(browser.split_members(b), [c, b]);
    browser.focus_space(work);
    let moved: Vec<_> = browser.space_tabs().map(Tab::id).collect();
    assert_eq!(moved, [a, b, c]);
}

#[test]
fn a_split_moves_without_its_favourite() {
    let (mut browser, work) = two_spaces();
    let star = favourite(&mut browser, "https://star.example/");
    let [a, b] = ["a.example", "b.example"].map(|url| browser.open_tab(url).unwrap());
    browser.set_split_view_limit(3);
    browser.split = Split::of(&[a, star, b], 0.5);
    browser.activate_tab(a);

    assert!(browser.move_tabs_to_space(&[a], work).unwrap());
    assert_eq!(browser.active_tab().map(Tab::id), Some(star));
    assert_eq!(browser.split_members(star), [star]);
    assert_eq!(browser.split_members(a), [a, b]);
    assert_eq!(
        [a, b].map(|id| browser.tab(id).unwrap().space()),
        [work, work]
    );
}

#[test]
fn a_split_too_wide_for_a_space_stays_where_it_is() {
    let (mut browser, work, tabs) = two_wide_splits();
    let home = browser.spaces().first();
    let before: Vec<_> = browser.splits().copied().collect();
    assert!(matches!(
        browser.move_tabs_to_space(&[tabs[0]], home),
        Err(Error::SplitTooWide(2))
    ));
    assert!(browser.splits().copied().eq(before));
    assert!(
        tabs.iter()
            .all(|tab| browser.tab(*tab).unwrap().space() == work)
    );
    assert_eq!(browser.active_tab().map(Tab::id), Some(tabs[0]));
}

#[test]
fn moving_a_tab_out_of_the_split_picker_leaves_no_empty_pane_behind() {
    let (mut browser, work) = two_spaces();
    let [a, stays] = ["a.example", "stays.example"].map(|url| browser.open_tab(url).unwrap());
    browser.begin_split(a, 0);
    assert!(browser.move_tabs_to_space(&[a], work).unwrap());
    assert!(browser.split.is_none());
    assert_eq!(browser.active_tab().map(Tab::id), Some(stays));
}

#[test]
fn a_space_returns_to_its_shared_favourite_after_switching_spaces() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let empty = browser
        .create_space("Empty", None, None, ProfileId::DEFAULT)
        .unwrap();
    let _home_tab = browser.open_tab("https://home.example/").unwrap();
    let fav = favourite(&mut browser, "https://fav.example/");
    browser.focus_space(work);
    let work_tab = browser.open_tab("https://work.example/").unwrap();

    browser.focus_space(home);
    browser.activate_tab(fav);
    browser.focus_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(work_tab));

    browser.focus_space(home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(fav));

    // A direct jump to a tab in another space also remembers the shared favourite.
    browser.activate_tab(work_tab);
    assert_eq!(browser.active_space(), work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(work_tab));
    browser.focus_space(home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(fav));

    // An unvisited empty space still opens blank rather than adopting a shared favourite.
    browser.focus_space(empty);
    assert!(browser.active_tab().is_none());
    // Leaving an empty space on a shared favourite still brings it back on return.
    browser.activate_tab(fav);
    browser.focus_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(work_tab));
    browser.focus_space(empty);
    assert_eq!(browser.active_tab().map(Tab::id), Some(fav));
}

#[test]
fn a_space_falls_back_when_its_remembered_favourite_is_closed_or_removed() {
    // Closed while in another space.
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let home_tab = browser.open_tab("https://home.example/").unwrap();
    let fav = favourite(&mut browser, "https://fav.example/");
    browser.focus_space(work);
    let _work_tab = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(home);
    browser.activate_tab(fav);
    browser.focus_space(work);
    browser.close_tab(fav);
    browser.focus_space(home);
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home_tab));

    // Unfavourited (moved to Regular) while in another space.
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let home_tab = browser.open_tab("https://home.example/").unwrap();
    let fav = favourite(&mut browser, "https://fav.example/");
    browser.focus_space(work);
    let _work_tab = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(home);
    browser.activate_tab(fav);
    browser.focus_space(work);
    browser.move_tab_to(fav, TabSection::Regular, 0).unwrap();
    browser.focus_space(home);
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home_tab));

    // Separate favourites enabled while in another space so the favourite belongs there.
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    let home_tab = browser.open_tab("https://home.example/").unwrap();
    let fav = favourite(&mut browser, "https://fav.example/");
    browser.focus_space(work);
    let _work_tab = browser.open_tab("https://work.example/").unwrap();
    browser.focus_space(home);
    browser.activate_tab(fav);
    browser.focus_space(work);
    browser.set_separate_favourites(true);
    assert_eq!(browser.tab(fav).unwrap().favourite_space(), Some(work));
    browser.focus_space(home);
    assert_eq!(browser.active_space(), home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home_tab));
}

#[test]
fn separate_favourites_return_when_switching_back_and_fall_back_if_closed() {
    let (mut browser, work) = two_spaces();
    let home = browser.spaces().first();
    browser.set_separate_favourites(true);
    let home_tab = browser.open_tab("https://home.example/").unwrap();
    let home_fav = favourite(&mut browser, "https://home-fav.example/");
    browser.focus_space(work);
    let work_tab = browser.open_tab("https://work.example/").unwrap();
    let work_fav = favourite(&mut browser, "https://work-fav.example/");

    browser.focus_space(home);
    browser.activate_tab(home_fav);
    browser.focus_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(work_tab));
    browser.activate_tab(work_fav);
    browser.focus_space(home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home_fav));
    browser.focus_space(work);
    assert_eq!(browser.active_tab().map(Tab::id), Some(work_fav));

    // Removing the home favourite while away makes Home fall back to its own tab.
    browser.close_tab(home_fav);
    browser.focus_space(home);
    assert_eq!(browser.active_tab().map(Tab::id), Some(home_tab));
}

#[test]
fn remember_space_tab_accepts_a_shared_favourite_from_another_space() {
    let (mut browser, work) = two_spaces();
    let fav = favourite(&mut browser, "https://fav.example/");
    browser.remember_space_tab(work, fav);
    assert_eq!(browser.remembered_tab(work), Some(fav));
}
