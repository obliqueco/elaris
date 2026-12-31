// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::space_actions::SpaceConfirm;
use crate::browser::{folders::Node, split::Split};
use crate::tab::Tab;
use elaris_core::context::ProfileId;

pub(in crate::app) fn request(
    source: &AppState,
    destination: &AppState,
    tabs: &[TabId],
    index: usize,
) {
    request_into(source, destination, tabs, TabSection::Regular, index, None);
}

pub(in crate::app) fn request_into(
    source: &AppState,
    destination: &AppState,
    tabs: &[TabId],
    section: TabSection,
    index: usize,
    slot: Option<usize>,
) {
    TRANSFER.with_borrow_mut(|pending| {
        assert!(pending.is_none());
        *pending = Some(Transfer {
            source: source.window_id,
            destination: destination.window_id,
            tabs: tabs.to_vec(),
            section,
            index,
            window_index: false,
            slot,
            phase: Phase::Requested {
                runtime: Box::new(source.browser.transfer_buffer()),
                internal: false,
                profiles: tabs
                    .iter()
                    .filter_map(|tab| source.browser.tab(*tab).map(crate::tab::Tab::profile))
                    .collect(),
            },
        });
    });
}

/// The window's session as a move leaves it after rolling back: a move, even one undone, makes
/// a launch window the user's.
fn moved_from(window: &AppState) -> Session {
    let mut session = window.session_snapshot();
    session.launched = None;
    session
}

fn split_tabs(splits: &[Split]) -> Vec<Vec<TabId>> {
    splits.iter().map(|split| split.tabs().collect()).collect()
}

/// Opens an a|b|c split with a 0.3 ratio in `browser`, with b focused.
fn three_pane_split(browser: &mut Browser) -> [TabId; 3] {
    browser.split_view_limit = 3;
    let [a, b, c] =
        ["a.example", "b.example", "c.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    assert!(browser.add_split_pane(false));
    browser.place_split(c, 2);
    browser.split.as_mut().unwrap().dividers[0] = 0.3;
    browser.activate_tab(b);
    [a, b, c]
}

#[test]
fn a_missing_tab_fails_the_transfer_check_after_a_web_tab() {
    let mut browser = Browser::default();
    let web = browser.open_tab("a.example").unwrap();
    let settings = browser.open_tab("elaris://settings").unwrap();
    let missing = browser.open_tab("gone.example").unwrap();
    browser.close_tab(missing);
    assert_eq!(all_internal(&browser, &[web, missing]), None);
    assert_eq!(all_internal(&browser, &[settings]), Some(true));
    assert_eq!(all_internal(&browser, &[web, settings]), Some(false));
}

/// A destination window showing a space of a second profile.
fn window_in_other_profile() -> AppState {
    let mut window = AppState::new(Some("https://two.example/"));
    window.workers_started = true;
    let other = crate::profiles::other_profile_id();
    window.browser.add_profile(other, None);
    let space = window
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    window.browser.focus_space(space);
    window
}

#[test]
fn a_live_page_keeps_its_profile_moving_to_a_window_showing_another() {
    let mut source = AppState::new(Some("https://keep.example/"));
    let tab = source.browser.open_tab("https://one.example/page").unwrap();
    let mut destination = window_in_other_profile();
    request(&source, &destination, &[tab], 0);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    let moved = destination.browser.active_tab().unwrap();
    assert_eq!(moved.id(), tab, "the live view moved");
    assert_eq!(moved.profile(), ProfileId::DEFAULT);
    assert_ne!(destination.browser.active_profile(), ProfileId::DEFAULT);
    assert!(source.browser.tab(tab).is_none());
}

/// A source window holding one Work tab in a Default space, so only that tab keeps Work
/// open there, and a Default destination that does not hold Work yet. Keep the host alive
/// for the test.
pub(in crate::app) fn work_tab_between_default_windows() -> (
    std::sync::Arc<crate::profiles::Profiles>,
    tempfile::TempDir,
    ProfileId,
    AppState,
    AppState,
    TabId,
) {
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let mut source = AppState::new(Some("https://keep.example/"));
    assert_eq!(source.represent_profile(work.raw()), Some(work));
    let space = source.browser.spaces().first();
    let tab = source
        .browser
        .restore_tab_into(
            "https://work.example/",
            "Work",
            false,
            TabSection::Regular,
            space,
            work,
        )
        .unwrap();
    let mut destination = AppState::new(Some("https://two.example/"));
    destination.workers_started = true;
    assert!(!destination.represented.contains_key(&work));
    (host, root, work, source, destination, tab)
}

#[test]
fn both_windows_keep_a_moving_profile_until_the_move_commits() {
    let (_host, _root, work, mut source, mut destination, tab) = work_tab_between_default_windows();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(destination.represented.contains_key(&work));
    // Startup data finishing in the same poll retires unused profiles.
    destination.retire_unused_profiles();
    assert!(destination.represented.contains_key(&work));

    assert!(source.advance_tab_transfer(tx));
    assert!(source.browser.tab(tab).is_none());
    source.retire_unused_profiles();
    destination.retire_unused_profiles();
    assert!(source.represented.contains_key(&work));
    assert!(destination.represented.contains_key(&work));

    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(destination.browser.tab(tab).unwrap().profile(), work);
    assert!(source.advance_tab_transfer(tx));
    assert!(!in_progress());
    assert!(!source.represented.contains_key(&work));
    destination.advance_tab_transfer(tx);
    destination.retire_unused_profiles();
    assert!(destination.represented.contains_key(&work));
    assert!(
        destination
            .browser
            .profiles()
            .any(|profile| profile == work)
    );
}

#[test]
fn a_move_rolled_back_finds_its_profile_still_open_in_the_source() {
    let (_host, _root, work, mut source, mut destination, tab) = work_tab_between_default_windows();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    source.retire_unused_profiles();

    assert!(source.cancel_tab_transfer());
    assert!(!in_progress());
    assert_eq!(source.browser.tab(tab).unwrap().profile(), work);
    source.retire_unused_profiles();
    assert!(source.represented.contains_key(&work));
    assert!(source.browser.profiles().any(|profile| profile == work));
}

#[test]
fn a_move_cancelled_in_the_source_lets_the_destination_drop_its_profiles() {
    let (_host, _root, work, mut source, mut destination, tab) = work_tab_between_default_windows();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(destination.holds_transfer_profiles);
    assert!(destination.represented.contains_key(&work));

    assert!(source.cancel_tab_transfer());
    assert!(!in_progress());
    destination.advance_tab_transfer(tx);
    assert!(!destination.holds_transfer_profiles);
    assert!(!destination.represented.contains_key(&work));
    assert!(
        !destination
            .browser
            .profiles()
            .any(|profile| profile == work)
    );
}

#[test]
fn a_favourite_stays_when_the_window_shows_another_profile() {
    let mut source = AppState::new(Some("https://keep.example/"));
    let tab = source.browser.open_tab("https://one.example/").unwrap();
    let mut destination = window_in_other_profile();
    let destination_tabs = destination.browser.tabs().len();
    TRANSFER.with_borrow_mut(|pending| {
        *pending = Some(Transfer {
            source: source.window_id,
            destination: destination.window_id,
            tabs: vec![tab],
            section: TabSection::Favourite,
            index: 0,
            window_index: false,
            slot: None,
            phase: Phase::Requested {
                runtime: Box::new(source.browser.transfer_buffer()),
                internal: false,
                profiles: vec![ProfileId::DEFAULT],
            },
        });
    });

    assert!(destination.advance_tab_transfer(&mut Tx::default()));
    assert!(!in_progress());
    assert!(source.browser.tab(tab).is_some());
    assert_eq!(destination.browser.tabs().len(), destination_tabs);
}

#[test]
fn a_favourite_returns_when_the_destination_changes_profile_mid_move() {
    for extracted in [false, true] {
        let mut source = AppState::new(Some("https://keep.example/"));
        let tab = source.browser.open_tab("https://one.example/").unwrap();
        source
            .browser
            .move_tab_to(tab, TabSection::Favourite, 0)
            .unwrap();
        let before = moved_from(&source);
        let mut destination = window_in_other_profile();
        let other = destination.browser.active_space();
        let home = destination.browser.spaces().first();
        destination.browser.focus_space(home);
        assert_eq!(destination.browser.active_profile(), ProfileId::DEFAULT);
        let destination_tabs = destination.browser.tabs().len();
        request(&source, &destination, &[tab], 0);
        TRANSFER.with_borrow_mut(|pending| {
            pending.as_mut().unwrap().section = TabSection::Favourite;
        });

        let tx = &mut Tx::default();
        assert!(destination.advance_tab_transfer(tx));
        if extracted {
            assert!(source.advance_tab_transfer(tx));
            destination.browser.focus_space(other);
        } else {
            destination.browser.focus_space(other);
            assert!(source.advance_tab_transfer(tx));
        }
        assert!(source.browser.tab(tab).is_none(), "the move was under way");
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        assert!(!in_progress());
        assert_eq!(source.session_snapshot(), before, "{extracted}");
        assert_eq!(destination.browser.tabs().len(), destination_tabs);
        assert_eq!(destination.browser.active_space(), other);
    }
}

#[test]
fn a_live_page_moves_between_windows_showing_spaces_of_the_same_second_profile() {
    let mut source = window_in_other_profile();
    let tab = source.browser.open_tab("https://one.example/").unwrap();
    let mut destination = window_in_other_profile();
    request(&source, &destination, &[tab], 0);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(
        destination.browser.active_tab().unwrap().id(),
        tab,
        "the live view moved"
    );
    assert_eq!(
        destination.browser.tab(tab).unwrap().profile(),
        destination.browser.active_profile()
    );
}

#[test]
fn a_split_moves_to_another_window_whole_and_shown() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let [a, b, c] = three_pane_split(&mut source.browser);
    source.workers_started = true;
    for active in [a, c, b] {
        source.browser.activate_tab(active);
        request(
            &source,
            &destination,
            &moving_tabs(&source.browser, b, true),
            1,
        );

        let tx = &mut Tx::default();
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        let shown = destination.browser.displayed_split().unwrap();
        assert_eq!(shown.tabs().collect::<Vec<_>>(), [a, b, c]);
        assert_eq!(shown.dividers[0], 0.3);
        assert_eq!(destination.browser.active_tab().unwrap().id(), active);
        assert!(source.browser.split.is_none());
        assert!(source.browser.parked_splits.is_empty());
        assert!(
            [a, b, c]
                .iter()
                .all(|tab| source.browser.tab(*tab).is_none())
        );
        assert_eq!(source.browser.tabs().len(), 1);
        std::mem::swap(&mut source, &mut destination);
    }
}

#[test]
fn a_parked_split_keeps_its_focused_pane_when_it_moves() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let [a, b, c] = three_pane_split(&mut source.browser);
    source.browser.park_split();
    let other = source.browser.open_tab("d.example").unwrap();
    source.browser.activate_tab(other);
    request(&source, &destination, &[a, b, c], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(destination.browser.active_tab().unwrap().id(), b);
}

#[test]
fn panes_past_the_destination_limit_arrive_as_normal_tabs() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let other = destination.browser.active_tab().unwrap().id();
    let [a, b, c] = three_pane_split(&mut source.browser);
    request(
        &source,
        &destination,
        &moving_tabs(&source.browser, b, true),
        0,
    );

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(destination.browser.visible_tabs(), [Some(a), Some(b)]);
    assert_eq!(destination.browser.active_tab().unwrap().id(), b);
    assert!(!destination.browser.splits().any(|split| split.contains(c)));
    assert_eq!(
        destination
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        [a, b, c, other]
    );
}

#[test]
fn a_released_split_moves_only_while_it_still_holds_the_card() {
    let mut browser = Browser::default();
    let [a, b, c] = three_pane_split(&mut browser);
    let slots = card_slots(&browser, &[a, b, c]);
    assert_eq!(released_tabs(&browser, b, &slots), Some(vec![a, b, c]));
    assert_eq!(released_tabs(&browser, c, &[Some(c)]), Some(vec![c]));

    // A config reload lowers the limit after release: c leaves the split.
    browser.set_split_view_limit(2);
    assert_eq!(released_tabs(&browser, a, &slots), None);
}

#[test]
fn a_released_split_that_loses_its_open_picker_stays_put() {
    let mut browser = Browser::default();
    browser.split_view_limit = 3;
    let [a, b] = ["a.example", "b.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    assert!(browser.add_split_pane(false));
    let slots = card_slots(&browser, &[a, b]);
    assert_eq!(slots, [Some(a), Some(b), None]);
    assert_eq!(released_tabs(&browser, a, &slots), Some(vec![a, b]));

    // A config reload lowers the limit after release and closes the picker.
    browser.set_split_view_limit(2);
    assert_eq!(released_tabs(&browser, a, &slots), None);
}

#[test]
fn a_released_split_whose_panes_were_reordered_stays_put() {
    let mut browser = Browser::default();
    let [a, b, c] = three_pane_split(&mut browser);
    let slots = card_slots(&browser, &[a, b, c]);
    browser.swap_split_of(a);
    assert_eq!(released_tabs(&browser, a, &slots), None);
}

#[test]
fn a_deferred_pane_past_the_destination_limit_stays_unloaded() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let [a, b, c] = three_pane_split(&mut source.browser);
    source.browser.tab_mut(c).unwrap().engine.deferred_load = true;
    request(&source, &destination, &[a, b, c], 0);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(destination.browser.visible_tabs(), [Some(a), Some(b)]);
    assert!(destination.browser.tab(c).unwrap().engine.deferred_load);
}

#[test]
fn detaching_a_split_row_keeps_the_source_profile_and_split() {
    let mut source = AppState::new_in(
        &crate::profiles::ProfileShared::detached(),
        Some("keep.example"),
    );
    let mut destination = source.new_window_for_detach().unwrap();
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let [a, b, c] = three_pane_split(&mut source.browser);
    request(
        &source,
        &destination,
        &moving_tabs(&source.browser, a, true),
        0,
    );

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    let shown = destination.browser.displayed_split().unwrap();
    assert_eq!(shown.tabs().collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(shown.dividers[0], 0.3);
    assert_eq!(destination.browser.tabs().len(), 3);
    assert_eq!(destination.browser.active_tab().unwrap().id(), b);
}

#[test]
fn a_failed_split_move_leaves_both_windows_as_they_were() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let keep = source.browser.active_tab().unwrap().id();
    let [a, b, c] = three_pane_split(&mut source.browser);
    // Only a move that empties the source saves synchronously, so only it can fail here.
    source.browser.close_tab(keep);
    let destination_tabs: Vec<_> = destination.browser.tabs().iter().map(Tab::id).collect();
    let destination_active = destination.browser.active_tab().unwrap().id();
    let data =
        std::env::temp_dir().join(format!("elaris-failed-group-move-{}", std::process::id()));
    let session_file = data.join("session.json");
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: session_file.clone(),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    })
    .unwrap();
    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::create_dir(&session_file).unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    request(&source, &destination, &[a, b, c], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    let shown = source.browser.displayed_split().unwrap();
    assert_eq!(shown.tabs().collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(shown.dividers[0], 0.3);
    assert_eq!(source.browser.active_tab().unwrap().id(), b);
    assert_eq!(
        destination
            .browser
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<_>>(),
        destination_tabs
    );
    assert!(destination.browser.split.is_none());
    assert_eq!(
        destination.browser.active_tab().unwrap().id(),
        destination_active
    );
    drop(destination);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_failed_split_move_leaves_a_sleeping_pane_asleep() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let (engine, _fake) = crate::engine::Engine::fake();
    source.browser.connect(engine.clone());
    destination.browser.connect(engine);
    let keep = source.browser.active_tab().unwrap().id();
    let [a, b, c] = three_pane_split(&mut source.browser);
    source.browser.activate_tab(keep);
    source.browser.tab_mut(c).unwrap().asleep = true;
    let data = std::env::temp_dir().join(format!(
        "elaris-failed-sleeping-group-move-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&data).unwrap();
    let session_file = data.join("session.json");
    // A session that can't be read is never overwritten, so the move can't be saved.
    std::fs::write(&session_file, "not a session").unwrap();
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file,
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    })
    .unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    request(&source, &destination, &[a, b, c], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert_eq!(source.browser.active_tab().unwrap().id(), keep);
    assert!(source.browser.tab(c).unwrap().asleep);
    drop(destination);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_cancelled_split_move_puts_the_whole_parked_split_back() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let [a, b, c] = three_pane_split(&mut source.browser);
    source.browser.park_split();
    let other = source.browser.open_tab("d.example").unwrap();
    source.browser.activate_tab(other);
    let recent = source.browser.recent_tabs();
    request(&source, &destination, &[a, b, c], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.cancel_tab_transfer());
    assert!(source.browser.split.is_none());
    assert_eq!(split_tabs(&source.browser.parked_splits), [vec![a, b, c]]);
    assert_eq!(source.browser.parked_splits[0].dividers[0], 0.3);
    assert_eq!(source.browser.active_tab().unwrap().id(), other);
    // b stays the split's last-used pane, so it still leads the row.
    assert_eq!(source.browser.recent_tabs(), recent);
    assert!(destination.browser.tab(a).is_none());
}

#[test]
fn a_cancelled_split_move_keeps_the_open_pane_picker() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let browser = &mut source.browser;
    browser.split_view_limit = 3;
    let [a, b] = ["a.example", "b.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    assert!(browser.add_split_pane(false));
    request(&source, &destination, &[a, b], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.cancel_tab_transfer());
    assert_eq!(
        source.browser.split.unwrap().panes(),
        [Some(a), Some(b), None]
    );
}

#[test]
fn a_split_move_keeps_the_open_pane_picker() {
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    destination.browser.split_view_limit = 3;
    let browser = &mut source.browser;
    browser.split_view_limit = 3;
    let [a, b] = ["a.example", "b.example"].map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(a);
    browser.place_split(b, 1);
    assert!(browser.add_split_pane(false));
    request(&source, &destination, &[a, b], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert_eq!(
        destination.browser.displayed_split().unwrap().panes(),
        [Some(a), Some(b), None]
    );
}

#[test]
fn cancelled_handoff_puts_a_whole_parked_split_back() {
    let mut source = AppState::new(Some("one.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let browser = &mut source.browser;
    browser.split_view_limit = 3;
    let [a, b, c, other] = ["a.example", "b.example", "c.example", "d.example"]
        .map(|url| browser.open_tab(url).unwrap());
    browser.place_split(a, 0);
    browser.place_split(b, 1);
    assert!(browser.add_split_pane(false));
    browser.place_split(c, 2);
    browser.park_split();
    browser.activate_tab(other);
    request(&source, &destination, &[a], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.cancel_tab_transfer());
    assert!(source.browser.split.is_none());
    assert_eq!(split_tabs(&source.browser.parked_splits), [vec![a, b, c]]);
    assert_eq!(source.browser.active_tab().unwrap().id(), other);
}

#[test]
fn failed_merge_save_keeps_the_destination_splits() {
    let mut source = AppState::new(Some("one.example"));
    let moved = source.browser.active_tab().unwrap().id();
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let browser = &mut destination.browser;
    let [a, b, c, d] = ["a.example", "b.example", "c.example", "d.example"]
        .map(|url| browser.open_tab(url).unwrap());
    browser.activate_tab(c);
    browser.place_split(d, 1);
    browser.activate_tab(a);
    browser.place_split(b, 1);
    let before = section_index(&destination, c);
    let data =
        std::env::temp_dir().join(format!("elaris-failed-merge-splits-{}", std::process::id()));
    let session_file = data.join("session.json");
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: session_file.clone(),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    })
    .unwrap();
    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::create_dir(&session_file).unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    request(&source, &destination, &[moved], before);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.browser.tab(moved).is_none());
    assert_eq!(
        split_tabs(destination.browser.split.as_slice()),
        [vec![a, b]]
    );
    assert_eq!(split_tabs(&destination.browser.parked_splits), [vec![c, d]]);
    assert_eq!(destination.browser.active_tab().unwrap().id(), b);
    drop(destination);
    std::fs::remove_dir_all(data).unwrap();
}

fn section_index(state: &AppState, tab: TabId) -> usize {
    state
        .browser
        .section_tabs(TabSection::Regular)
        .position(|candidate| candidate.id() == tab)
        .unwrap()
}

#[test]
fn handoff_keeps_the_old_snapshot_until_both_new_owners_can_be_saved_together() {
    let _registry = crate::app::tests::session_registry_guard();
    let mut source = AppState::new(Some("one.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let (engine, fake) = crate::engine::Engine::fake();
    source.browser.connect(engine.clone());
    destination.browser.connect(engine);
    while fake.commands.try_recv().is_ok() {}
    let data = std::env::temp_dir().join(format!("elaris-transfer-session-{}", std::process::id()));
    let paths = crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: data.join("session.json"),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    };
    let storage = std::sync::Arc::new(crate::storage::Storage::open(paths).unwrap());
    source.storage = Some(storage.clone());
    destination.storage = Some(storage.clone());
    source.persist_session();
    destination.persist_session();
    storage.flush_on_close().unwrap();
    let prior = std::fs::read(data.join("session.json")).unwrap();
    let tab = source.browser.active_tab().unwrap().id();
    let surface = source.browser.tab(tab).unwrap().surface.clone();
    request(&source, &destination, &[tab], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.browser.tab(tab).is_none());
    assert!(destination.browser.tab(tab).is_none());
    source.persist_session_if_changed();
    destination.persist_session_if_changed();
    storage.flush_on_close().unwrap();
    assert_eq!(std::fs::read(data.join("session.json")).unwrap(), prior);

    assert!(destination.advance_tab_transfer(tx));
    assert!(!source.cancel_tab_transfer());
    assert!(in_progress());
    source.closing_tab_transfer();
    assert!(source.merged_away);
    assert!(!in_progress());
    source.persist_session();
    assert_eq!(destination.browser.active_tab().unwrap().id(), tab);
    assert_eq!(destination.browser.tab(tab).unwrap().surface, surface);
    assert!(fake.commands.try_iter().all(|command| !matches!(
        command,
        crate::engine::Command::Open(..) | crate::engine::Command::Close(_)
    )));
    storage.flush_on_close().unwrap();
    let json = std::fs::read_to_string(data.join("session.json")).unwrap();
    assert_eq!(json.matches("one.example").count(), 1);
    let sessions = source.shared.sessions();
    assert!(sessions.get(source.window_id).is_none());
    assert_eq!(
        sessions.get(destination.window_id),
        Some(&destination.session_snapshot())
    );
    drop(sessions);
    super::super::remove_window_session(&source.shared, source.window_id, &storage);
    super::super::remove_window_session(&destination.shared, destination.window_id, &storage);
    storage.flush_on_close().unwrap();
    drop(source);
    drop(destination);
    drop(storage);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn private_tab_handoff_keeps_both_windows_out_of_the_session_registry() {
    let _registry = crate::app::tests::session_registry_guard();
    let mut source = AppState::new(Some("https://example.com/"));
    let mut destination = AppState::new(Some("https://example.org/"));
    source.browser.private = true;
    destination.browser.private = true;
    destination.workers_started = true;
    let data = std::env::temp_dir().join(format!(
        "elaris-private-transfer-{}-{}",
        std::process::id(),
        destination.window_id
    ));
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: data.join("session.json"),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    })
    .unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    let tab = source.browser.active_tab().unwrap().id();
    request(&source, &destination, &[tab], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert_eq!(destination.browser.active_tab().unwrap().id(), tab);

    destination
        .storage
        .as_ref()
        .unwrap()
        .flush_on_close()
        .unwrap();
    assert!(!data.join("session.json").exists());
    {
        let registry = destination.shared.sessions();
        assert!(registry.get(source.window_id).is_none());
        assert!(registry.get(destination.window_id).is_none());
    }
    drop(destination);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn failed_merge_save_restores_tab_and_leaves_source_open() {
    let _registry = crate::app::tests::session_registry_guard();
    let mut source = AppState::new(Some("one.example"));
    let moved = source.browser.active_tab().unwrap().id();
    let moved_surface = source.browser.tab(moved).unwrap().surface.clone();
    let previous = moved_from(&source);
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let data = std::env::temp_dir().join(format!("elaris-failed-merge-{}", std::process::id()));
    let session_file = data.join("session.json");
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: session_file.clone(),
        download_history_file: session_file.with_file_name("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: session_file.with_file_name("passport.json"),
        config_file: data.join("config.toml"),
    })
    .unwrap();
    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::create_dir(&session_file).unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    request(&source, &destination, &[moved], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert_eq!(source.session_snapshot(), previous);
    assert_eq!(source.browser.active_tab().unwrap().id(), moved);
    assert_eq!(source.browser.tab(moved).unwrap().surface, moved_surface);
    assert!(destination.browser.tab(moved).is_none());
    assert!(!source.merged_away);
    assert!(
        session_file.is_dir(),
        "failed save must leave the blocking path intact"
    );
    drop(destination);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn rejected_session_save_restores_tab_when_source_still_has_tabs() {
    let mut source = AppState::new(Some("one.example"));
    let original = source.browser.active_tab().unwrap().id();
    let moved = source.browser.open_tab("another.example").unwrap();
    source.browser.activate_tab(moved);
    // A pinned tab away from its pinned page keeps that page when it comes back.
    source
        .browser
        .move_tab_to(moved, TabSection::Pinned, 0)
        .unwrap();
    source.browser.tab_mut(moved).unwrap().url = "https://another.example/away".into();
    let source_before = moved_from(&source);
    let moved_surface = source.browser.tab(moved).unwrap().surface.clone();

    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let destination_before = moved_from(&destination);
    let destination_active = destination.browser.active_tab().unwrap().id();

    let data = tempfile::tempdir().unwrap();
    let session_file = data.path().join("session.json");
    let unsupported_session = br#"{"format":255,"restore_on_launch":true,"windows":[]}"#;
    std::fs::write(&session_file, unsupported_session).unwrap();
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.path().to_owned(),
        profile_dir: data.path().join("profile"),
        history_file: data.path().join("history.sqlite"),
        session_file: session_file.clone(),
        download_history_file: data.path().join("downloads.json"),
        bookmarks_file: data.path().join("bookmarks.toml"),
        passport_file: data.path().join("passport.json"),
        config_file: data.path().join("config.toml"),
    })
    .unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));

    request(&source, &destination, &[moved], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.browser.tab(moved).is_none());
    assert!(source.browser.tab(original).is_some());

    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(!in_progress());
    assert_eq!(source.session_snapshot(), source_before);
    assert_eq!(source.browser.active_tab().unwrap().id(), moved);
    assert_eq!(source.browser.tab(moved).unwrap().surface, moved_surface);
    assert_ne!(
        source
            .browser
            .tab(moved)
            .unwrap()
            .pinned_page()
            .unwrap()
            .url,
        "https://another.example/away"
    );
    assert_eq!(destination.session_snapshot(), destination_before);
    assert_eq!(
        destination.browser.active_tab().unwrap().id(),
        destination_active
    );
    assert!(destination.browser.tab(moved).is_none());
    assert_eq!(std::fs::read(&session_file).unwrap(), unsupported_session);
}

#[test]
fn destination_closure_restores_the_original_owner_and_selection() {
    let mut source = AppState::new(Some("one.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let tab = source.browser.active_tab().unwrap().id();
    let previous = moved_from(&source);
    request(&source, &destination, &[tab], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    destination.closing_tab_transfer();
    assert!(source.tab_transfer_blocks_session());
    assert!(source.advance_tab_transfer(tx));
    assert_eq!(source.browser.active_tab().unwrap().id(), tab);
    assert_eq!(source.session_snapshot(), previous);
    assert!(!source.tab_transfer_blocks_session());
    assert!(destination.browser.tab(tab).is_none());
}
#[test]
fn invalidated_destination_index_rolls_back_the_handoff() {
    let mut source = AppState::new(Some("one.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let tab = source.browser.active_tab().unwrap().id();
    let previous = moved_from(&source);
    let destination_tab = destination.browser.active_tab().unwrap().id();
    request(&source, &destination, &[tab], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    destination.browser.close_tab(destination_tab);
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert_eq!(source.session_snapshot(), previous);
    assert!(destination.browser.tab(tab).is_none());
}
#[test]
fn escape_and_app_deactivation_rollback_a_pending_final_tab_transfer() {
    for escape in [true, false] {
        let mut source = AppState::new(Some("source.example"));
        let mut destination = AppState::new(Some("destination.example"));
        destination.workers_started = true;
        let tab = source.browser.active_tab().unwrap().id();
        let surface = source.browser.tab(tab).unwrap().surface.clone();
        let before = moved_from(&source);
        let tx = &mut Tx::default();
        request(&source, &destination, &[tab], 1);
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        if escape {
            assert!(crate::shortcuts::on_key(
                &mut source,
                &elaris_ui::KeyEvent {
                    key: elaris_ui::Key::Escape,
                    mods: elaris_ui::Mods::default(),
                },
                tx
            ));
        } else {
            super::super::lifecycle::cancel_deactivated_drag(&mut source, tx);
        }
        assert!(!in_progress());
        assert!(!source.merged_away);
        assert_eq!(source.session_snapshot(), before);
        assert_eq!(source.browser.tab(tab).unwrap().surface, surface);
        assert!(destination.browser.tab(tab).is_none());
        assert!(source.tab_drag.visual().is_none());
        assert!(!destination.advance_tab_transfer(tx));
    }
}

/// A window of `count` tabs, the first open on one.example.
fn window(count: usize) -> (AppState, Vec<TabId>) {
    let mut state = AppState::new(Some("one.example"));
    let mut tabs = vec![state.browser.active_tab().unwrap().id()];
    for index in 1..count {
        tabs.push(
            state
                .browser
                .open_tab(&format!("t{index}.example"))
                .unwrap(),
        );
    }
    (state, tabs)
}

fn splits_holding(state: &AppState, id: TabId) -> usize {
    state
        .browser
        .splits()
        .filter(|split| split.contains(id))
        .count()
}

#[test]
fn rollback_keeps_one_copy_of_a_split_parked_while_the_tab_was_away() {
    let (mut source, tabs) = window(4);
    source.browser.begin_split(tabs[0], 0);
    source.browser.place_split(tabs[1], 1);
    let mut moved = InTransit::extract(&mut source, &[tabs[3]]).unwrap();
    source.browser.begin_split(tabs[2], 0);
    moved.restore(&mut source);
    assert_eq!(splits_holding(&source, tabs[0]), 1);
    assert_eq!(splits_holding(&source, tabs[1]), 1);
}

#[test]
fn rollback_puts_a_tab_back_in_the_parked_split_it_left() {
    for members in [2, 3] {
        let (mut source, tabs) = window(4);
        source.browser.split_view_limit = 3;
        source.browser.begin_split(tabs[0], 0);
        for (side, &tab) in tabs.iter().enumerate().take(members).skip(1) {
            source.browser.place_split(tab, side);
        }
        source.activate(tabs[3]);
        source.browser.park_split();
        let mut moved = InTransit::extract(&mut source, &[tabs[0]]).unwrap();
        moved.restore(&mut source);
        assert_eq!(source.browser.parked_splits.len(), 1, "{members}");
        assert_eq!(source.browser.parked_splits[0].tabs().count(), members);
    }

    // A tab of the split that joined another one meanwhile keeps that split; the rest come back.
    let (mut source, tabs) = window(4);
    source.browser.split_view_limit = 3;
    source.browser.begin_split(tabs[0], 0);
    source.browser.place_split(tabs[1], 1);
    source.browser.place_split(tabs[2], 2);
    source.activate(tabs[3]);
    source.browser.park_split();
    let mut moved = InTransit::extract(&mut source, &[tabs[0]]).unwrap();
    source.browser.begin_split(tabs[1], 0);
    source.browser.place_split(tabs[3], 1);
    moved.restore(&mut source);
    assert_eq!(splits_holding(&source, tabs[0]), 1);
    assert_eq!(source.browser.split_members(tabs[0]), [tabs[0], tabs[2]]);
    assert_eq!(source.browser.split_members(tabs[1]), [tabs[1], tabs[3]]);
}

fn regular_order(state: &AppState) -> Vec<(TabId, bool)> {
    state
        .browser
        .section_tabs(TabSection::Regular)
        .map(|tab| (tab.id(), tab.folder().is_some()))
        .collect()
}

#[test]
fn rollback_puts_a_tab_back_in_the_middle_of_its_folder() {
    let (mut source, tabs) = window(4);
    source.browser.create_folder(&tabs[..3], "F").unwrap();
    let before = regular_order(&source);
    let mut moved = InTransit::extract(&mut source, &[tabs[1]]).unwrap();
    moved.restore(&mut source);
    assert_eq!(regular_order(&source), before);
}

#[test]
fn rollback_puts_a_split_back_in_the_middle_of_its_folder() {
    let (mut source, tabs) = window(5);
    source.browser.create_folder(&tabs[..4], "F").unwrap();
    source.browser.begin_split(tabs[1], 0);
    source.browser.place_split(tabs[2], 1);
    let before = regular_order(&source);
    let mut moved = InTransit::extract(&mut source, &[tabs[1], tabs[2]]).unwrap();
    moved.restore(&mut source);
    assert_eq!(regular_order(&source), before);
    assert_eq!(source.browser.split_members(tabs[1]), [tabs[1], tabs[2]]);
}

fn regular_root(state: &AppState) -> Vec<Node> {
    state.browser.section_root(TabSection::Regular).to_vec()
}

#[test]
fn a_drop_past_an_empty_top_level_folder_lands_past_it() {
    for members in [1, 2] {
        let (mut source, tabs) = window(3);
        if members == 2 {
            source.browser.begin_split(tabs[1], 0);
            source.browser.place_split(tabs[2], 1);
        }
        let moving = moving_tabs(&source.browser, tabs[1], members == 2);
        let mut destination = AppState::new(Some("x.example"));
        let x = destination.browser.active_tab().unwrap().id();
        let empty = destination
            .browser
            .create_empty_folder(TabSection::Regular, None, "E")
            .unwrap();
        let mut moved = InTransit::extract(&mut source, &moving).unwrap();
        moved
            .commit(
                &mut destination,
                source.window_id,
                &moving,
                TabSection::Regular,
                1,
                Some(2),
            )
            .unwrap();
        let mut expected = vec![Node::Tab(x), Node::Folder(empty)];
        expected.extend(moving.iter().map(|tab| Node::Tab(*tab)));
        assert_eq!(regular_root(&destination), expected, "{members}");
    }
}

#[test]
fn a_split_dropped_by_index_beside_a_folder_keeps_its_order() {
    let (mut source, tabs) = window(3);
    source.browser.begin_split(tabs[1], 0);
    source.browser.place_split(tabs[2], 1);
    let moving = moving_tabs(&source.browser, tabs[1], true);
    let mut destination = AppState::new(Some("a.example"));
    let a = destination.browser.active_tab().unwrap().id();
    let b = destination.browser.open_tab("https://b.example").unwrap();
    let folder = destination.browser.create_folder(&[a, b], "F").unwrap();
    let mut moved = InTransit::extract(&mut source, &moving).unwrap();
    moved
        .commit(
            &mut destination,
            source.window_id,
            &moving,
            TabSection::Regular,
            1,
            None,
        )
        .unwrap();
    let mut expected = vec![Node::Folder(folder)];
    expected.extend(moving.iter().map(|tab| Node::Tab(*tab)));
    assert_eq!(regular_root(&destination), expected);
}

#[test]
fn a_drop_between_empty_top_level_folders_keeps_its_slot() {
    let (mut source, tabs) = window(2);
    let mut destination = AppState::new(Some("x.example"));
    let x = destination.browser.active_tab().unwrap().id();
    let [first, second] = ["A", "B"].map(|name| {
        destination
            .browser
            .create_empty_folder(TabSection::Regular, None, name)
            .unwrap()
    });
    let mut moved = InTransit::extract(&mut source, &[tabs[1]]).unwrap();
    moved
        .commit(
            &mut destination,
            source.window_id,
            &[tabs[1]],
            TabSection::Regular,
            1,
            Some(2),
        )
        .unwrap();
    assert_eq!(
        regular_root(&destination),
        [
            Node::Tab(x),
            Node::Folder(first),
            Node::Tab(tabs[1]),
            Node::Folder(second)
        ]
    );
}

#[test]
fn rollback_puts_tabs_back_past_an_empty_top_level_folder() {
    for members in [1, 2] {
        let (mut source, tabs) = window(4);
        let empty = source
            .browser
            .create_empty_folder(TabSection::Regular, None, "E")
            .unwrap();
        if members == 2 {
            source.browser.begin_split(tabs[1], 0);
            source.browser.place_split(tabs[2], 1);
        }
        // Root: t0, E, t1, t2, t3. The moved tabs sit just past the empty folder.
        source.browser.move_folder(empty, None, 1);
        let before = regular_root(&source);
        let moving = moving_tabs(&source.browser, tabs[1], members == 2);
        let mut moved = InTransit::extract(&mut source, &moving).unwrap();
        moved.restore(&mut source);
        assert_eq!(regular_root(&source), before, "{members}");
    }
}

#[test]
fn a_failed_commit_beside_an_empty_folder_leaves_both_trees_as_they_were() {
    let (mut source, tabs) = window(3);
    let empty = source
        .browser
        .create_empty_folder(TabSection::Regular, None, "E")
        .unwrap();
    source.browser.move_folder(empty, None, 1);
    let source_before = regular_root(&source);
    let mut destination = AppState::new(Some("x.example"));
    destination
        .browser
        .create_empty_folder(TabSection::Regular, None, "D")
        .unwrap();
    let destination_before = regular_root(&destination);
    let mut moved = InTransit::extract(&mut source, &[tabs[1]]).unwrap();
    // An index past the destination's tabs fails the commit.
    assert!(
        moved
            .commit(
                &mut destination,
                source.window_id,
                &[tabs[1]],
                TabSection::Regular,
                9,
                Some(1),
            )
            .is_err()
    );
    assert_eq!(regular_root(&destination), destination_before);
    moved.restore(&mut source);
    assert_eq!(regular_root(&source), source_before);
}

#[test]
fn moving_the_last_tab_keeps_a_window_that_still_holds_folders() {
    let _registry = crate::app::tests::session_registry_guard();
    let mut source = AppState::new(Some("one.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    source
        .browser
        .create_empty_folder(TabSection::Regular, None, "Later")
        .unwrap();
    let data = std::env::temp_dir().join(format!("elaris-transfer-folders-{}", std::process::id()));
    let paths = crate::storage::Paths {
        application_dir: data.clone(),
        profile_dir: data.join("profile"),
        history_file: data.join("history.sqlite"),
        session_file: data.join("session.json"),
        download_history_file: data.join("downloads.json"),
        bookmarks_file: data.join("bookmarks.toml"),
        passport_file: data.join("passport.json"),
        config_file: data.join("config.toml"),
    };
    let storage = std::sync::Arc::new(crate::storage::Storage::open(paths.clone()).unwrap());
    source.storage = Some(storage.clone());
    destination.storage = Some(storage.clone());
    source.persist_session();
    destination.persist_session();
    let tab = source.browser.active_tab().unwrap().id();
    request(&source, &destination, &[tab], 1);

    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    source.closing_tab_transfer();
    assert!(!source.merged_away, "its folder keeps the window");
    assert!(source.browser.tabs().is_empty());
    storage.flush_on_close().unwrap();
    drop(storage);
    source.storage = None;
    destination.storage = None;

    let reopened = crate::storage::Storage::open(paths).unwrap();
    let sessions = reopened.take_sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    assert!(
        sessions
            .iter()
            .any(|session| session.tabs.is_empty() && session.folders.len() == 1),
        "the folder-only window is saved"
    );
    for id in [source.window_id, destination.window_id] {
        source.shared.sessions().remove(id);
    }
    drop(reopened);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_launch_window_that_took_in_a_tab_stays_the_users_after_closing_it() {
    let root = tempfile::tempdir().unwrap();
    let storage =
        crate::storage::Storage::open(crate::storage::Paths::for_profile_root(root.path()));
    let mut source = AppState::new(Some("https://keep.example/"));
    let tab = source.browser.open_tab("https://one.example/").unwrap();
    let mut destination = AppState::new(Some("https://link.example/"));
    destination.workers_started = true;
    destination.storage = Some(std::sync::Arc::new(storage.unwrap()));
    assert!(destination.session_snapshot().launched.is_some());
    request(&source, &destination, &[tab], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    source.advance_tab_transfer(tx);
    assert!(!in_progress());

    destination.browser.close_tab(tab);
    assert_eq!(destination.browser.tabs().len(), 1);
    assert_eq!(destination.session_snapshot().launched, None);
}

#[test]
fn a_launch_tab_moved_back_by_a_cancel_leaves_its_window_the_users() {
    let mut source = AppState::new(Some("https://link.example/"));
    let tab = source.browser.active_tab().unwrap().id();
    let mut destination = AppState::new(Some("https://two.example/"));
    destination.workers_started = true;
    request(&source, &destination, &[tab], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.cancel_tab_transfer());
    assert!(!in_progress());

    assert_eq!(source.browser.active_tab().unwrap().id(), tab);
    assert_eq!(source.session_snapshot().launched, None);
}

#[test]
fn rollback_keeps_the_space_a_shared_favourite_is_kept_in() {
    let (mut source, _) = window(2);
    let home = source.browser.active_space();
    let work = source
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    source.browser.focus_space(work);
    let tab = source.browser.open_tab("fav.example").unwrap();
    source
        .browser
        .move_tab_to(tab, TabSection::Favourite, 0)
        .unwrap();
    source.browser.set_separate_favourites(true);
    source.browser.set_separate_favourites(false);
    source.browser.focus_space(home);
    let mut moved = InTransit::extract(&mut source, &[tab]).unwrap();
    moved.restore(&mut source);
    let back = source.browser.tab(tab).unwrap();
    assert_eq!(back.section(), TabSection::Favourite);
    assert_eq!(back.favourite_space(), Some(work));
}

/// Adds a Work space showing one tab, then puts the first space back on screen.
fn add_work_space(state: &mut AppState) -> (elaris_session::spaces::SpaceId, TabId) {
    let home = state.browser.active_space();
    let work = state
        .browser
        .create_space("Work", None, None, ProfileId::DEFAULT)
        .unwrap();
    state.browser.focus_space(work);
    let tab = state.browser.open_tab("work.example").unwrap();
    state.browser.focus_space(home);
    (work, tab)
}

#[test]
fn rollback_returns_a_favourite_to_its_place_after_the_space_changed() {
    for separate in [true, false] {
        let (mut source, _) = window(1);
        let home = source.browser.active_space();
        source.browser.set_separate_favourites(true);
        let favourites = ["a.example", "b.example", "c.example"].map(|url| {
            let tab = source.browser.open_tab(url).unwrap();
            let end = source.browser.section_tabs(TabSection::Favourite).count();
            source
                .browser
                .move_tab_to(tab, TabSection::Favourite, end)
                .unwrap();
            tab
        });
        source.browser.set_separate_favourites(separate);
        let (work, other) = add_work_space(&mut source);
        let mut moved = InTransit::extract(&mut source, &[favourites[1]]).unwrap();
        source.browser.focus_space(work);
        moved.restore(&mut source);
        assert_eq!(source.browser.active_space(), work, "{separate}");
        assert_eq!(source.browser.active_tab().unwrap().id(), other);
        assert_eq!(
            source.browser.tab(favourites[1]).unwrap().favourite_space(),
            Some(home)
        );
        source.browser.focus_space(home);
        let order: Vec<_> = source
            .browser
            .section_tabs(TabSection::Favourite)
            .map(Tab::id)
            .collect();
        assert_eq!(order, favourites, "{separate}");
    }
}

#[test]
fn rollback_returns_a_tab_to_its_folder_after_the_space_changed() {
    let (mut source, tabs) = window(4);
    source.browser.create_folder(&tabs[..3], "F").unwrap();
    let home = source.browser.active_space();
    let (work, other) = add_work_space(&mut source);
    let before = regular_order(&source);
    let mut moved = InTransit::extract(&mut source, &[tabs[1]]).unwrap();
    source.browser.focus_space(work);
    moved.restore(&mut source);
    assert_eq!(regular_order(&source), [(other, false)]);
    source.browser.focus_space(home);
    assert_eq!(regular_order(&source), before);
}

#[test]
fn a_failed_write_undoes_a_move_from_a_window_that_keeps_tabs() {
    let (mut source, tabs) = window(3);
    let source_before = moved_from(&source);
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    let destination_before = moved_from(&destination);
    let data = tempfile::tempdir().unwrap();
    let session_file = data.path().join("session.json");
    let storage = crate::storage::Storage::open(crate::storage::Paths {
        application_dir: data.path().to_owned(),
        profile_dir: data.path().join("profile"),
        history_file: data.path().join("history.sqlite"),
        session_file: session_file.clone(),
        download_history_file: data.path().join("downloads.json"),
        bookmarks_file: data.path().join("bookmarks.toml"),
        passport_file: data.path().join("passport.json"),
        config_file: data.path().join("config.toml"),
    })
    .unwrap();
    // An existing directory prevents the worker from atomically replacing the session file.
    std::fs::create_dir(&session_file).unwrap();
    destination.storage = Some(std::sync::Arc::new(storage));
    request(&source, &destination, &[tabs[1]], 1);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(!in_progress());
    assert_eq!(source.session_snapshot(), source_before);
    assert_eq!(destination.session_snapshot(), destination_before);
    let registry = destination.shared.sessions();
    assert!(registry.get(source.window_id).is_none());
    assert!(registry.get(destination.window_id).is_none());
    drop(registry);
    drop(destination);
}

#[test]
fn a_page_opened_after_the_tab_left_is_saved_once_the_move_lands() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::storage::Paths::for_profile_root(root.path());
    let _host = crate::profiles::host(paths).unwrap();
    let mut source = AppState::new(Some("https://keep.example/"));
    let tab = source.browser.open_tab("https://moved.example/").unwrap();
    let mut destination = AppState::new(Some("https://two.example/"));
    destination.workers_started = true;
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));

    source.browser.open_tab("https://later.example/").unwrap();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(!in_progress());
    source.persist_session_if_changed();
    let sessions = source.session_shared();
    let sessions = sessions.sessions();
    let saved = sessions.get(source.window_id).unwrap();
    assert_eq!(*saved, source.session_snapshot());
    let urls: Vec<_> = saved.tabs.iter().map(|tab| tab.url.as_str()).collect();
    assert_eq!(urls, ["https://keep.example/", "https://later.example/"]);
}

#[test]
fn a_profile_is_not_deleted_while_a_tab_moves() {
    let (host, _root, work, mut source, mut destination, tab) = work_tab_between_default_windows();
    let unused = host.create("Unused").unwrap();
    source.persist_session();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));

    for state in [&mut source, &mut destination] {
        for profile in [unused, work] {
            assert_eq!(state.remove_profile(profile).unwrap_err().to_string(), WAIT);
            assert!(host.registry().get(profile).is_ok());
        }
    }
    let sessions = source.session_shared();
    let saved = sessions.sessions().get(source.window_id).cloned().unwrap();
    assert!(saved.uses_profile(work.raw()), "the moving tab stays saved");

    assert!(source.cancel_tab_transfer());
    source.remove_profile(unused).unwrap();
    assert!(host.registry().get(unused).is_err());
}

#[test]
fn a_space_keeps_its_profile_while_its_favourite_moves() {
    let (_host, _root, work, mut source, mut destination, _) = work_tab_between_default_windows();
    let home = source.browser.active_space();
    let space = source
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    source.browser.focus_space(space);
    let tab = source.browser.open_tab("https://pin.example/").unwrap();
    source
        .browser
        .move_tab_to(tab, TabSection::Favourite, 0)
        .unwrap();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));

    source.open_space_editor(Some(space), tx);
    source.pick_space_profile(Some(source.browser.space_profile(home)));
    source.save_space_editor(tx);
    let editor = source.spaces_ui.editor.as_ref().unwrap();
    assert_eq!(editor.error.as_deref(), Some(WAIT));
    source.ask_delete_space(tx);
    source.delete_space_confirmed(tx);
    let editor = source.spaces_ui.editor.as_ref().unwrap();
    assert_eq!(editor.error.as_deref(), Some(WAIT));
    assert_eq!(source.browser.space_profile(space), work);

    assert!(source.cancel_tab_transfer());
    assert_eq!(
        source.browser.tab(tab).unwrap().section(),
        TabSection::Favourite
    );
    source.ask_delete_space(tx);
    let editor = source.spaces_ui.editor.as_ref().unwrap();
    assert!(editor.error.is_none());
    assert!(matches!(
        editor.confirm,
        Some(SpaceConfirm::Favourites { .. })
    ));
    source.delete_space_confirmed(tx);
    assert!(source.browser.spaces().contains(home) && source.browser.spaces().contains(space));
}

/// A New Tab waiting for an extension's page gets it in whichever window holds the tab.
#[test]
fn a_waiting_new_tab_opens_the_extension_page_after_a_move_or_its_rollback() {
    const PAGE: &str = "moz-extension://sample/newtab.html";
    for rolled_back in [false, true] {
        let mut source = AppState::new(Some("keep.example"));
        let mut destination = AppState::new(Some("two.example"));
        destination.workers_started = true;
        let address = elaris_session::internal::InternalPage::NewTab.address();
        let tab = source.open_tab_in_front(address).unwrap();
        source.browser.rename_tab(tab, "Mine");
        let owner = if rolled_back {
            let mut moved = InTransit::extract(&mut source, &[tab]).unwrap();
            moved.restore(&mut source);
            &mut source
        } else {
            request(&source, &destination, &[tab], 0);
            let tx = &mut Tx::default();
            assert!(destination.advance_tab_transfer(tx));
            assert!(source.advance_tab_transfer(tx));
            assert!(destination.advance_tab_transfer(tx));
            assert!(source.advance_tab_transfer(tx));
            &mut destination
        };

        let (engine, fake) = crate::engine::Engine::fake();
        owner.browser.connect(engine);
        assert!(!owner.finish_pending_new_tab());
        fake.updates
            .send(crate::engine::Update::ExtensionBindings(
                elaris::ladybird::ExtensionBindings {
                    new_tab: Some(PAGE.into()),
                    ..Default::default()
                },
            ))
            .unwrap();
        owner.browser.poll();
        assert!(owner.finish_pending_new_tab());
        let shown = owner.browser.active_tab().unwrap();
        assert_eq!((shown.id(), shown.url.as_str()), (tab, PAGE));
        assert_eq!(shown.custom_title(), Some("Mine"));
        assert_eq!(
            shown.extension_page_wait,
            crate::tab::ExtensionPageWait::None
        );
    }
}

/// An engine that first named no New Tab page settles the wait of a tab on its way too.
#[test]
fn a_moved_new_tab_ignores_an_extension_installed_after_the_first_answer() {
    let bindings = |page: Option<&str>| {
        crate::engine::Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
            new_tab: page.map(Into::into),
            ..Default::default()
        })
    };
    let (engine, fake) = crate::engine::Engine::fake();
    let mut source = AppState::new(Some("keep.example"));
    let mut destination = AppState::new(Some("two.example"));
    destination.workers_started = true;
    source.browser.connect(engine.clone());
    destination.browser.connect(engine);
    let address = elaris_session::internal::InternalPage::NewTab.address();
    let tab = source.open_tab_in_front(address).unwrap();
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));

    fake.updates.send(bindings(None)).unwrap();
    source.browser.poll();
    fake.updates
        .send(bindings(Some("moz-extension://sample/newtab.html")))
        .unwrap();
    source.browser.poll();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));

    destination.browser.activate_tab(tab);
    assert!(!destination.finish_pending_new_tab());
    let shown = destination.browser.tab(tab).unwrap();
    assert!(shown.is_internal());
    assert_eq!(
        shown.extension_page_wait,
        crate::tab::ExtensionPageWait::None
    );
}

#[test]
fn an_extension_move_never_reopens_the_default_profile_in_the_destination() {
    let (_host, _root, work, source, mut destination, _) = work_tab_between_default_windows();
    let keep = source.browser.tabs()[0].id();
    assert_eq!(
        source.browser.tab(keep).unwrap().profile(),
        ProfileId::DEFAULT
    );
    destination.represent_profile(work.raw()).unwrap();
    let space = destination.browser.active_space();
    let first = destination.browser.active_tab().unwrap().id();
    destination.browser.set_space_profile(space, work);
    destination.follow_space_profile();
    destination
        .browser
        .open_tab("https://office.example/")
        .unwrap();
    destination.browser.close_tab(first);

    request(&source, &destination, &[keep], 0);
    TRANSFER.with_borrow_mut(|pending| pending.as_mut().unwrap().window_index = true);
    // The window stops using the profile between the request and its own turn.
    destination.browser.retire_unused_profiles(|_| false);
    let default = ProfileId::DEFAULT.raw();
    assert!(destination.browser.profile_by_raw(default).is_none());

    assert!(destination.advance_tab_transfer(&mut Tx::default()));
    assert!(!in_progress());
    assert!(destination.browser.profile_by_raw(default).is_none());
    assert!(destination.browser.tab(keep).is_none());
    assert!(source.browser.tab(keep).is_some());
}

#[test]
fn a_move_from_or_to_a_mini_window_saves_only_the_ordinary_one() {
    let _registry = crate::app::tests::session_registry_guard();
    let root = tempfile::tempdir().unwrap();
    let _host =
        crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    for to_mini in [false, true] {
        let mut source = AppState::new(Some("https://keep.example/"));
        let tab = source.browser.open_tab("https://moved.example/").unwrap();
        let mut destination = AppState::new(Some("https://two.example/"));
        destination.workers_started = true;
        if to_mini {
            destination.make_mini();
        } else {
            source.make_mini();
        }
        request(&source, &destination, &[tab], 1);
        let tx = &mut Tx::default();
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        assert!(destination.advance_tab_transfer(tx));
        assert!(source.advance_tab_transfer(tx));
        assert!(!in_progress());

        let (mini, ordinary, expected) = if to_mini {
            (&destination, &source, vec!["https://keep.example/"])
        } else {
            let both = vec!["https://moved.example/", "https://two.example/"];
            (&source, &destination, both)
        };
        ordinary
            .session_storage()
            .unwrap()
            .flush_on_close()
            .unwrap();
        let shared = ordinary.session_shared();
        let sessions = shared.sessions();
        assert!(sessions.get(mini.window_id).is_none(), "{to_mini}");
        let saved = sessions.get(ordinary.window_id).unwrap();
        let mut urls: Vec<_> = saved.tabs.iter().map(|tab| tab.url.as_str()).collect();
        urls.sort_unstable();
        assert_eq!(urls, expected, "{to_mini}");
        drop(sessions);
        for id in [mini.window_id, ordinary.window_id] {
            crate::app::unregister_window(id);
        }
    }
}

#[test]
fn a_mini_window_stays_open_until_its_last_tabs_move_is_settled() {
    let mut source = AppState::new(Some("https://popup.example/"));
    source.make_mini();
    let tab = source.browser.active_tab().unwrap().id();
    let mut destination = AppState::new(Some("https://two.example/"));
    destination.workers_started = true;
    request(&source, &destination, &[tab], 0);
    let tx = &mut Tx::default();
    assert!(destination.advance_tab_transfer(tx));
    assert!(source.advance_tab_transfer(tx));
    assert!(source.browser.tabs().is_empty());
    assert!(!crate::app::mini::out_of_pages(&source));

    assert!(source.cancel_tab_transfer());
    assert!(source.browser.tab(tab).is_some());
    source.browser.close_tab(tab);
    assert!(crate::app::mini::out_of_pages(&source));
    crate::app::unregister_window(source.window_id);
}
