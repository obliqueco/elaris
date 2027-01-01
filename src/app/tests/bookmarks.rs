// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::profiles::ProfileShared;
use crate::tab::TabSection;
use elaris_core::bookmarks::BookmarkId;
use elaris_core::settings::{BookmarksBar, TabLayout};
use elaris_session::internal::InternalPage;
use elaris_ui::Tx;
use std::sync::Arc;

pub(in crate::app) fn visit(state: &mut AppState, url: &str, title: &str) -> crate::tab::TabId {
    use crate::engine::TabUpdate;

    let id = state.browser.open_tab(url).unwrap();
    let tab = state.browser.tab_mut(id).unwrap();
    tab.update(TabUpdate::NavigationCommitted(url.into()));
    tab.update(TabUpdate::Title(title.into()));
    tab.update(TabUpdate::Loading(false));
    id
}

fn bookmark_on(state: &AppState) -> Option<BookmarkId> {
    let url = state.browser.active_tab()?.url.clone();
    state.bookmarks().find_url(&url).map(|bookmark| bookmark.id)
}

#[test]
fn displaying_bookmarks_only_loads_a_page_when_opened() {
    use crate::engine::{Command, Engine, ViewCommand};
    use elaris_core::settings::ToolbarItem;
    use elaris_ui::{Env, Runtime};

    let loads = ["manager", "bar", "menu"].map(|surface| {
        let page = if surface == "manager" {
            InternalPage::Bookmarks
        } else {
            InternalPage::NewTab
        };
        let mut state = AppState::new_in(&ProfileShared::detached(), Some(page.address()));
        if surface == "bar" {
            state.set_tab_layout(TabLayout::Horizontal);
            state.set_bookmarks_bar(BookmarksBar::Always);
        } else if surface == "menu" {
            state.settings.toolbar.end.insert(1, ToolbarItem::Bookmarks);
            state.bookmarks.sidebar_menu = true;
        }
        let url = "https://saved.test/";
        let id = state
            .bookmarks()
            .add_link(BookmarkId::BAR, "", url, 1)
            .unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.note_dark(false);
        state.browser.set_viewport([1280.0, 860.0]);
        let mut window = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::default());
        window.poll = Some(crate::app::poll);
        settle(&mut window);
        let count = || {
            fake.commands
                .try_iter()
                .filter(|command| matches!(command, Command::View(_, ViewCommand::Load(address)) if address == url))
                .count()
        };
        let displayed = count();
        window.update(|state, tx| state.open_bookmark(id, false, tx));
        settle(&mut window);
        (displayed, count())
    });
    assert_eq!(loads, [(0, 1); 3]);
}

#[test]
fn a_bookmark_that_cannot_join_the_favourites_leaves_no_tab_behind() {
    let mut state = AppState::new(Some("https://example.com/"));
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Docs", "https://docs.rs/", 0)
        .unwrap();
    let tab = state.browser.active_tab().unwrap().id();
    // Private windows keep no favourites.
    state.browser.private = true;
    state.add_bookmark_to_favourites(id);
    let tabs: Vec<_> = state.browser.tabs().iter().map(|tab| tab.id()).collect();
    assert_eq!(tabs, [tab]);
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert!(state.bookmarks.error.is_some());
}

#[test]
fn a_change_in_one_profile_is_not_seen_by_another() {
    let mut state = AppState::new_in(&ProfileShared::detached(), Some("https://example.com/"));
    let mut other = AppState::new_in(&ProfileShared::detached(), Some("https://example.org/"));
    other.poll_bookmarks();
    let before = other
        .bookmarks()
        .get(BookmarkId::BAR)
        .unwrap()
        .children()
        .len();
    state.bookmark_active_tab();
    assert!(!other.poll_bookmarks());
    assert_eq!(
        other
            .bookmarks()
            .get(BookmarkId::BAR)
            .unwrap()
            .children()
            .len(),
        before
    );
}

#[test]
fn bookmark_details_wait_for_the_document_at_the_saved_address() {
    use crate::engine::TabUpdate;

    let mut state = AppState::new(None);
    let url = "https://saved.test/";
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", url, 1)
        .unwrap();
    let tab = visit(&mut state, "https://previous.test/", "Previous page");
    state.browser.restore_favicon(tab, 1, 1, vec![7; 4]);
    state.browser.navigate(tab, url).unwrap();
    assert!(!state.poll_bookmark_details(true));
    assert!(
        state
            .bookmark_tab_icon(state.bookmarks().get(id).unwrap())
            .is_none()
    );
    let page = state.browser.tab_mut(tab).unwrap();
    page.update(TabUpdate::Loading(true));
    page.update(TabUpdate::NavigationCommitted(url.into()));
    assert!(!state.poll_bookmark_details(true));
    let page = state.browser.tab_mut(tab).unwrap();
    page.update(TabUpdate::Title("Saved page".into()));
    page.update(TabUpdate::Loading(false));
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    assert!(state.poll_bookmark_details(true));
    let tree = state.bookmarks();
    let saved = tree.get(id).unwrap();
    assert_eq!(saved.title, "Saved page");
    assert_eq!(saved.favicon.as_ref().unwrap().rgba.as_ref(), &[9; 4]);
}

#[test]
fn a_tab_of_another_profile_never_fills_in_this_profiles_bookmarks() {
    let mut state = AppState::new(Some("https://example.com/"));
    let (engine, _fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://docs.rs/", 0)
        .unwrap();
    let other = crate::profiles::other_profile_id();
    state.browser.add_profile(other, None);
    let work = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(work);
    let tab = visit(&mut state, "https://docs.rs/", "Other profile");
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    state.browser.focus_space(state.browser.spaces().first());
    assert!(!state.poll_bookmark_details(true));
    assert!(state.bookmarks().get(id).unwrap().title.is_empty());
    assert!(state.bookmarks().get(id).unwrap().favicon.is_none());
}

#[test]
fn private_windows_do_not_enrich_shared_bookmarks() {
    let mut state = AppState::new(Some("https://example.com/"));
    state.browser.private = true;
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://example.com/", 0)
        .unwrap();
    let tab = visit(&mut state, "https://example.com/", "Private page");
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    assert!(!state.poll_bookmark_details(true));
    assert!(
        state
            .bookmark_tab_icon(state.bookmarks().get(id).unwrap())
            .is_none()
    );
    assert!(state.bookmarks().get(id).unwrap().title.is_empty());
    assert!(state.bookmarks().get(id).unwrap().favicon.is_none());
}

#[test]
fn reload_bookmarks_replaces_the_shared_list_and_invalidates_open_editors() {
    use crate::storage::{Paths, Storage};
    use elaris_core::paths::Platform;
    use std::sync::Arc;

    let data = tempfile::tempdir().unwrap();
    let paths = Paths::resolve_with(
        Platform::MacOs,
        Some(data.path()),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let mut state = AppState::new(Some("https://example.com/"));
    let mut other = AppState::new(Some("elaris://bookmarks"));
    state.storage = Some(Arc::new(Storage::open(paths.clone()).unwrap()));
    other.bookmarks =
        crate::app::bookmarks::BookmarksState::with_list(state.bookmarks.shared_list());
    state.bookmark_active_tab();
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    let id = bookmark_on(&state).unwrap();
    other.edit_bookmark(id, BookmarkEditorOrigin::Page);

    std::fs::write(&paths.bookmarks_file, "[[bar]]\ntitle = [").unwrap();
    state.reload_bookmark_file(&mut Tx::default());
    assert!(state.bookmarks.error.is_some());
    assert_eq!(bookmark_on(&state), Some(id));

    let tab = state.browser.open_tab("https://unsaved.example/").unwrap();
    state.bookmark_tab(tab, false);
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert_eq!(state.bookmarks().bar().len(), 1);

    std::fs::write(
        &paths.bookmarks_file,
        "[[bar]]\ntitle = 'From my editor'\nurl = 'https://example.org/'\n",
    )
    .unwrap();
    state.reload_bookmark_file(&mut Tx::default());

    assert!(other.poll_bookmarks());
    assert!(other.bookmarks.editor.is_none());
    assert!(other.bookmarks().get(id).is_none());
    assert_eq!(other.bookmarks().bar()[0].label(), "From my editor");
}

#[test]
fn open_tab_details_fill_duplicate_bookmarks_without_overwriting_names_or_icons() {
    let mut state = AppState::new(None);
    let tab = visit(&mut state, "https://example.com/", "From tab");
    state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
    let saved_icon = elaris_core::bookmarks::Favicon::new(1, 1, &[7; 4]).unwrap();
    let (first, second, unrelated) = {
        let mut bookmarks = state.bookmarks();
        let first = bookmarks
            .add_link(BookmarkId::BAR, "", "https://example.com/", 0)
            .unwrap();
        bookmarks.fill_details("https://example.com/", None, Some(&saved_icon));
        (
            first,
            bookmarks
                .add_link(BookmarkId::OTHER, "Custom", "https://example.com/", 0)
                .unwrap(),
            bookmarks
                .add_link(BookmarkId::OTHER, "", "https://unrelated.example/", 0)
                .unwrap(),
        )
    };
    assert!(state.poll_bookmark_details(true));
    let bookmarks = state.bookmarks();
    assert_eq!(bookmarks.get(first).unwrap().title, "From tab");
    assert_eq!(bookmarks.get(second).unwrap().title, "Custom");
    assert_eq!(
        bookmarks.get(first).unwrap().favicon.as_ref(),
        Some(&saved_icon)
    );
    assert_eq!(
        bookmarks
            .get(second)
            .unwrap()
            .favicon
            .as_ref()
            .unwrap()
            .rgba
            .as_ref(),
        &[9; 4]
    );
    assert!(bookmarks.get(unrelated).unwrap().favicon.is_none());
}

/// An import goes into the bookmarks of the profile on screen when it was asked for; once the
/// space on screen browses with another profile, it is dropped rather than merged there.
#[test]
fn an_import_never_lands_in_a_profile_switched_to_while_it_read() {
    let dir = tempfile::tempdir().unwrap();
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let home = profiles
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let work = profiles.services(other).unwrap();
    for services in [&home, &work] {
        services
            .shared()
            .bookmarks(true)
            .apply_startup(Default::default());
    }
    let mut state = AppState::new_in(home.shared(), None);
    state._profile = Some(home.clone());
    state.adopt_window_profile();
    state.browser.add_profile(other, None);
    state.represented.insert(other, work.clone());
    let file = dir.path().join("bookmarks.html");
    std::fs::write(
        &file,
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n<DT><A HREF=\"https://docs.rs/\">Docs</A>\n</DL>\n",
    )
    .unwrap();
    let mut tx = Tx::default();
    let mut finish = |state: &mut AppState| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.bookmark_import.running.is_some() {
            state.poll_bookmark_import(&mut tx);
            assert!(
                std::time::Instant::now() < deadline,
                "the read never finished"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // Negative control: with the profile unchanged, the import lands.
    state.import_bookmark_file(file.clone(), state.window_profile());
    finish(&mut state);
    assert_eq!(state.bookmarks().links().count(), 1);

    state.import_bookmark_file(file, state.window_profile());
    let space = state
        .browser
        .create_space("Work", None, None, other)
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), other);
    finish(&mut state);
    assert!(state.bookmark_import.status.as_ref().unwrap().failed);
    assert_eq!(state.bookmarks().links().count(), 0);
}

/// A window of the default profile whose space also holds a tab of Work, which is on screen.
pub(in crate::app) fn with_a_work_tab(
    dir: &tempfile::TempDir,
) -> (
    AppState,
    crate::tab::TabId,
    Arc<crate::profiles::ProfileServices>,
) {
    let profiles =
        crate::profiles::Profiles::open(crate::storage::Paths::for_profile_root(dir.path()))
            .unwrap();
    let other = profiles.create("Work").unwrap();
    let home = profiles
        .services(elaris_core::context::ProfileId::DEFAULT)
        .unwrap();
    let work = profiles.services(other).unwrap();
    for services in [&home, &work] {
        services
            .shared()
            .bookmarks(true)
            .apply_startup(Default::default());
    }
    let mut state = AppState::new_in(home.shared(), Some("https://home.example/"));
    state.profile_directory = profiles.list().unwrap();
    state._profile = Some(home);
    state.adopt_window_profile();
    state.browser.add_profile(other, None);
    state.represented.insert(other, Arc::clone(&work));
    let space = state.browser.active_space();
    let tab = state
        .browser
        .restore_tab_into(
            "https://work.example/",
            "",
            true,
            TabSection::Regular,
            space,
            other,
        )
        .unwrap();
    state.activate(tab);
    (state, tab, work)
}

fn urls(bookmarks: &elaris_core::bookmarks::Bookmarks) -> Vec<String> {
    bookmarks
        .links()
        .filter_map(|link| link.url().map(str::to_owned))
        .collect()
}

#[test]
fn bookmarking_a_page_of_another_profile_saves_it_there_without_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let list = work.shared().bookmarks(true);
    let mut tx = Tx::default();
    state.bookmark_active_tab_with_toast(&mut tx);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(urls(&list.lock()), ["https://work.example/"]);
    assert!(urls(&state.bookmarks()).is_empty());
    assert!(state.bookmarks.editor.is_none());
    assert!(state.is_bookmarked(state.browser.tab(tab).unwrap()));

    // Asking again neither adds a second one nor opens an editor on the wrong list.
    state.bookmark_active_tab_with_toast(&mut tx);
    assert_eq!(list.lock().links().count(), 1);
    assert!(state.bookmarks.editor.is_none());

    // The window's own bookmark of the same page stays when the tab's is removed.
    state
        .change_bookmarks(|bookmarks| {
            bookmarks.add_link(BookmarkId::BAR, "Mine", "https://work.example/", 0)
        })
        .unwrap();
    state.remove_tab_bookmark(tab, "https://work.example/", &mut tx);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(urls(&list.lock()).is_empty());
    assert_eq!(urls(&state.bookmarks()), ["https://work.example/"]);
    assert!(!state.is_bookmarked(state.browser.tab(tab).unwrap()));
}

#[test]
fn a_page_whose_profile_is_not_open_is_never_bookmarked_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    state.represented.remove(&work.id());
    let mut tx = Tx::default();
    state.bookmark_active_tab_with_toast(&mut tx);
    state.remove_tab_bookmark(tab, "https://work.example/", &mut tx);
    assert!(urls(&state.bookmarks()).is_empty());
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
    assert!(state.bookmarks.editor.is_none());
    assert!(!state.is_bookmarked(state.browser.tab(tab).unwrap()));
}

#[test]
fn an_editor_open_on_the_windows_bookmark_does_not_show_over_a_page_of_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, foreign, _work) = with_a_work_tab(&dir);
    let mine = state
        .browser
        .tabs()
        .iter()
        .find(|tab| tab.url == "https://home.example/")
        .unwrap()
        .id();
    state.activate(mine);
    state.bookmark_active_tab();
    assert!(state.address_bookmark_editor_open());
    state.activate(foreign);
    assert!(!state.address_bookmark_editor_open());
}

#[test]
fn bookmarking_all_tabs_leaves_out_those_of_other_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.bookmark_all_tabs(&mut Tx::default());
    assert_eq!(urls(&state.bookmarks()), ["https://home.example/"]);
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
}

#[test]
fn bookmarking_all_tabs_right_after_a_space_switch_saves_that_spaces_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    let home = state.shared.bookmarks(true);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.bookmark_all_tabs(&mut Tx::default());
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut Tx::default()));
    assert_eq!(
        urls(&work.shared().bookmarks(true).lock()),
        ["https://work.example/"]
    );
    assert!(urls(&home.lock()).is_empty());
}

/// A folder in the bar holding one link, and that link.
fn add_a_folder(state: &AppState) -> (BookmarkId, BookmarkId) {
    let mut bookmarks = state.bookmarks();
    let folder = bookmarks.add_folder(BookmarkId::BAR, "Docs", 0).unwrap();
    let link = bookmarks
        .add_link(folder, "Docs", "https://docs.example/", 0)
        .unwrap();
    (folder, link)
}

/// The profile of every tab showing the link of [`add_a_folder`].
fn docs_profiles(state: &AppState) -> Vec<elaris_core::context::ProfileId> {
    state
        .browser
        .tabs()
        .iter()
        .filter(|tab| tab.url == "https://docs.example/")
        .map(crate::tab::Tab::profile)
        .collect()
}

#[test]
fn a_bookmark_never_shows_the_icon_of_a_page_of_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, foreign, _work) = with_a_work_tab(&dir);
    state
        .browser
        .tab_mut(foreign)
        .unwrap()
        .update(crate::engine::TabUpdate::NavigationCommitted(
            "https://work.example/".into(),
        ));
    state
        .browser
        .restore_favicon(foreign, 1, 1, vec![9, 9, 9, 9]);
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "", "https://work.example/", 0)
        .unwrap();
    let bookmark = state.bookmarks().get(id).unwrap().clone();
    assert!(state.bookmark_tab_icon(&bookmark).is_none());

    let own = visit(&mut state, "https://work.example/", "Home");
    state.browser.restore_favicon(own, 1, 1, vec![1, 2, 3, 255]);
    let shown = state
        .bookmark_tab_icon(&bookmark)
        .and_then(|pixels| pixels.with_rgba(|_, _, bytes| bytes.to_vec()));
    assert_eq!(shown, Some(vec![1, 2, 3, 255]));
}

#[test]
fn the_bookmarks_bar_follows_the_profile_of_the_space() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.stop_sharing();
    let home_space = state.browser.active_space();
    let work_space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    add_a_folder(&state);
    state.set_tab_layout(TabLayout::Horizontal);
    state.toggle_bookmarks_bar();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);

    state.browser.focus_space(work_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);
    assert!(state.bookmarks().bar().is_empty());

    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);
    assert_eq!(state.bookmarks().bar().len(), 1);
}

#[test]
fn toggling_the_bookmarks_bar_right_after_a_switch_changes_the_new_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _tab, work) = with_a_work_tab(&dir);
    state.stop_sharing();
    let home_space = state.browser.active_space();
    state.set_tab_layout(TabLayout::Horizontal);
    let work_space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(work_space);
    state.follow_space_profile();
    state.set_tab_layout(TabLayout::Horizontal);
    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);

    state.browser.focus_space(work_space);
    state.toggle_bookmarks_bar();
    assert_eq!(state.window_profile(), work.id());
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Always);

    state.browser.focus_space(home_space);
    state.follow_space_profile();
    assert_eq!(state.settings.bookmarks_bar, BookmarksBar::Hidden);
}

#[test]
fn a_bookmark_never_opens_in_a_page_of_another_profile() {
    use elaris_core::context::ProfileId;
    for new_tab in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut state, foreign, _work) = with_a_work_tab(&dir);
        let (_, link) = add_a_folder(&state);
        state.open_bookmark(link, new_tab, &mut Tx::default());
        assert_eq!(
            state.browser.tab(foreign).unwrap().url,
            "https://work.example/"
        );
        let active = state.browser.active_tab().unwrap();
        assert_eq!(active.url, "https://docs.example/");
        assert_eq!(active.profile(), ProfileId::DEFAULT);
        assert_eq!(state.browser.tabs().len(), 3);

        // The page it opened is the list's own, so the next one opens in place.
        state.open_bookmark(link, false, &mut Tx::default());
        assert_eq!(state.browser.tabs().len(), 3);
    }
}

#[test]
fn a_bookmark_opened_behind_a_page_of_another_profile_keeps_its_own() {
    use elaris_core::context::ProfileId;
    use elaris_ui::{Mods, PhysicalInput};
    for shift in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (state, foreign, _work) = with_a_work_tab(&dir);
        let (_, link) = add_a_folder(&state);
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1040.0, 640.0),
            elaris_ui::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.physical_input(PhysicalInput::Modifiers(Mods {
            cmd: true,
            shift,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            ..Mods::default()
        }));
        runtime.update(|state, tx| state.open_bookmark(link, false, tx));
        let state = &runtime.state;
        assert_eq!(docs_profiles(state), [ProfileId::DEFAULT]);
        assert_eq!(
            state.browser.tab(foreign).unwrap().url,
            "https://work.example/"
        );
        let active = state.browser.active_tab().unwrap().id();
        assert_eq!(active == foreign, !shift);
    }
}

#[test]
fn bookmarks_opened_right_after_a_space_switch_keep_the_profile_of_their_list() {
    use elaris_core::context::ProfileId;
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _foreign, work) = with_a_work_tab(&dir);
    let (folder, link) = add_a_folder(&state);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    assert_eq!(state.browser.active_profile(), work.id());

    state.open_bookmark_folder(folder);
    state.bookmarks.page.editing_multiple = true;
    state
        .bookmarks
        .page
        .select_row(link, elaris_ui::Mods::default());
    state.open_selected_bookmarks();
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 2]);
    state.open_bookmark(link, true, &mut Tx::default());
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 3]);
    state.add_bookmark_to_favourites(link);
    assert_eq!(docs_profiles(&state), [ProfileId::DEFAULT; 4]);
}

#[test]
fn a_private_window_opens_a_bookmark_in_place() {
    let mut state = AppState::new_private_window_with_url("https://secret.example/");
    let (_, link) = add_a_folder(&state);
    state.open_bookmark(link, false, &mut Tx::default());
    assert_eq!(state.browser.tabs().len(), 1);
    assert_eq!(
        state.browser.active_tab().unwrap().url,
        "https://docs.example/"
    );
}

/// Switching a space's profile reopens its pages signed out of the old account, so nothing the
/// old account's pages were called may reach the new profile, now or after a restart.
#[test]
fn a_page_reopened_in_another_profile_brings_no_title_or_icon_to_its_bookmarks() {
    const PAGE: &str = "https://docs.example/";
    const PIN: &str = "https://pin.example/";
    let root = tempfile::tempdir().unwrap();
    let host = crate::profiles::host(crate::storage::Paths::for_profile_root(root.path())).unwrap();
    let work = host.create("Work").unwrap();
    let services = host.services(work).unwrap();
    services
        .shared()
        .bookmarks(true)
        .apply_startup(Default::default());
    let mut state = AppState::new(Some("https://front.example/"));
    state.represent_profile(work.raw()).unwrap();
    let mut tx = Tx::default();
    let front = state.browser.active_tab().unwrap().id();
    for (url, section) in [(PAGE, TabSection::Regular), (PIN, TabSection::Pinned)] {
        let tab = state.browser.open_tab(url).unwrap();
        state.browser.restore_favicon(tab, 1, 1, vec![9; 4]);
        let page = state.browser.tab_mut(tab).unwrap();
        page.title = "Personal inbox".into();
        page.loading = false;
        page.engine.pending_load = None;
        state.browser.move_tab_to(tab, section, 0).unwrap();
        if section == TabSection::Pinned {
            state.browser.rename_tab(tab, "Mine");
        }
    }
    state.browser.activate_tab(front);
    state.browser.tab_mut(front).unwrap().engine.pending_load = None;
    let space = state.browser.active_space();
    state.open_space_editor(Some(space), &mut tx);
    state.pick_space_profile(Some(work));
    state.save_space_editor(&mut tx);
    state.answer_space_reload(true, &mut tx);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    let bookmarked = [PAGE, PIN].map(|url| {
        let mut bookmarks = state.bookmarks();
        bookmarks.add_link(BookmarkId::BAR, "", url, 0).unwrap()
    });

    let check = |state: &mut AppState, when: &str| {
        for (url, section, custom) in [
            (PAGE, TabSection::Regular, None),
            (PIN, TabSection::Pinned, Some("Mine")),
        ] {
            let tab = state.browser.tabs().iter().find(|tab| tab.url == url);
            let tab = tab.unwrap();
            assert_eq!((tab.profile(), tab.section()), (work, section), "{when}");
            assert_eq!(tab.custom_title(), custom, "{when}");
            assert_eq!(tab.title, "", "{when}");
            assert!(tab.favicon_data.is_none(), "{when}");
            let pinned = tab.pinned_page().map(|page| page.url.as_str());
            assert_eq!(pinned, custom.map(|_| PIN), "{when}");
        }
        state.poll_bookmark_details(true);
        for id in bookmarked {
            let bookmarks = state.bookmarks();
            let link = bookmarks.get(id).unwrap();
            assert_eq!(link.title, "", "{when}");
            assert!(link.favicon.is_none(), "{when}");
        }
    };
    check(&mut state, "after the switch");
    let saved = serde_json::to_string(&state.session_snapshot()).unwrap();
    assert!(!saved.contains("Personal inbox"));

    let mut restored = AppState::build_inner(None, false, work);
    restored.restore_session(&serde_json::from_str(&saved).unwrap());
    check(&mut restored, "after a restart");
    // A tab put back on its pinned page shows what that page was called.
    let pin = restored.browser.tabs().iter().find(|tab| tab.url == PIN);
    let pin = pin.unwrap().id();
    restored.browser.reset_to_pinned_page(pin, true).unwrap();
    check(&mut restored, "after a reset");
    crate::app::unregister_window(restored.window_id);
    crate::app::unregister_window(state.window_id);
}

#[test]
#[ignore = "Synthetic bookmark edit and changed-poll timings, run with --nocapture"]
fn bookmark_collection_cost() {
    use crate::storage::{Paths, Storage};
    use elaris_core::bookmarks::Favicon;
    use std::time::Instant;

    for count in [20, 10_000] {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
        let mut state = AppState::new(Some("https://unrelated.test/"));
        state.set_tab_layout(TabLayout::Horizontal);
        state.set_bookmarks_bar(BookmarksBar::Always);
        let mut tree = storage.take_bookmarks().unwrap();
        for i in 0..count {
            tree.add_link(
                BookmarkId::BAR,
                "Saved page",
                &format!("https://example.test/{i}"),
                0,
            )
            .unwrap();
        }
        let icon = Favicon::new(16, 16, &[7; 1024]).unwrap();
        tree.fill_details_from(|_| Some((None, Some(&icon))));
        let id = tree.bar()[0].id;
        for i in 0..2 {
            tree.add_link(
                BookmarkId::BAR,
                "",
                &format!("https://offscreen.test/{i}"),
                0,
            )
            .unwrap();
        }
        storage.save_bookmarks(tree.encode_toml()).unwrap();
        state.bookmarks.shared_list().apply_startup(tree);
        state.storage = Some(storage.clone());
        let mut edits = Vec::new();
        for i in 0..5 {
            let start = Instant::now();
            state
                .change_bookmarks(|tree| tree.edit(id, &format!("Edited {i}"), None))
                .unwrap();
            edits.push(start.elapsed());
            storage.flush_on_close().unwrap();
            crate::app::poll(&mut state, i as f64, &mut Tx::default());
        }
        edits.sort_unstable();
        assert_eq!(
            std::fs::read_to_string(storage.bookmarks_path()).unwrap(),
            state.bookmarks().encode_toml()
        );
        state.poll_bookmark_details(true);
        let start = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(state.poll_bookmark_details(true));
        }
        let polls = start.elapsed();
        eprintln!(
            "{count} links: median edit return {:?}, 100 changed polls {polls:?}",
            edits[2]
        );
    }
}

#[test]
fn switching_profiles_while_a_bookmark_is_saving_keeps_the_edit_with_its_owner() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let personal = state.bookmarks.shared_list();
    let resume = work.storage().stall();
    let mut tx = Tx::default();
    state.bookmark_tab_with_toast(tab, true, &mut tx);
    assert!(urls(&work.shared().bookmarks(true).lock()).is_empty());
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    drop(resume);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(state.bookmarks.editor.is_none());
    assert_eq!(urls(&state.bookmarks()), ["https://work.example/"]);
    assert!(urls(&personal.lock()).is_empty());
}

#[test]
fn changing_a_link_in_another_window_refreshes_which_tab_details_can_help() {
    let shared = ProfileShared::detached();
    let mut reading = AppState::new_in(&shared, None);
    let mut editing = AppState::new_in(&shared, None);
    let tab = visit(&mut reading, "https://reading.test/", "From tab");
    let id = editing
        .change_bookmarks(|tree| tree.add_link(BookmarkId::BAR, "", "https://elsewhere.test/", 1))
        .unwrap();
    reading.poll_bookmarks();
    assert!(!reading.poll_bookmark_details(false));
    editing
        .change_bookmarks(|tree| tree.edit(id, "", Some("https://reading.test/")))
        .unwrap();
    reading.poll_bookmarks();
    assert!(reading.poll_bookmark_details(false));
    assert_eq!(reading.bookmarks().get(id).unwrap().title, "From tab");
    assert!(!reading.poll_bookmark_details(false));
    reading.browser.restore_favicon(tab, 1, 1, vec![3; 4]);
    assert!(reading.poll_bookmark_details(true));
    assert!(!reading.bookmarks().get(id).unwrap().missing_details());
}

#[test]
fn a_stalled_bookmark_save_does_not_block_another_profile_or_hide_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, tab, work) = with_a_work_tab(&dir);
    let home = state.browser.active_space();
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    // Let the worker read the original file before simulating an external edit.
    work.storage().flush_on_close().unwrap();
    let resume = work.storage().stall();
    let mut tx = Tx::default();
    state.bookmark_tab_with_toast(tab, true, &mut tx);
    std::fs::write(work.storage().bookmarks_path(), "# changed on disk\n").unwrap();
    state.browser.focus_space(home);
    state.follow_space_profile();
    state.add_bookmark_folder(BookmarkId::BAR, &mut tx);
    state.storage.as_ref().unwrap().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert_eq!(state.bookmarks().bar()[0].title, "New Folder");
    drop(resume);
    work.storage().flush_on_close().unwrap();
    assert!(state.poll_bookmark_edit(&mut tx));
    assert!(
        state
            .toasts
            .shown
            .last()
            .unwrap()
            .toast
            .message
            .contains("changed on disk")
    );
    assert!(state.bookmarks.error.is_none());
    assert!(work.shared().bookmarks(true).lock().bar().is_empty());
}

fn stored_bookmarks(state: &mut AppState, dir: &tempfile::TempDir) -> Arc<crate::storage::Storage> {
    use crate::storage::{Paths, Storage};
    let storage = Arc::new(Storage::open(Paths::for_profile_root(dir.path())).unwrap());
    state
        .bookmarks
        .shared_list()
        .apply_startup(storage.take_bookmarks().unwrap());
    state.storage = Some(storage.clone());
    storage
}

#[test]
fn bookmark_rows_follow_a_profile_switch_with_identical_ids() {
    use elaris_ui::{Env, Runtime};

    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, work) = with_a_work_tab(&dir);
    let space = state
        .browser
        .create_space("Work", None, None, work.id())
        .unwrap();
    let home_id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Home", "https://home.test/", 1)
        .unwrap();
    let work_id = work
        .shared()
        .bookmarks(true)
        .lock()
        .add_link(BookmarkId::BAR, "Work", "https://work.test/", 1)
        .unwrap();
    assert_eq!(home_id, work_id);
    crate::app::open_bookmarks(&mut state, &mut Tx::default());
    let mut window = Runtime::new(state, crate::ui::view, (1280.0, 860.0), Env::default());
    settle(&mut window);
    let row = format!("bookmarks-row-{}", home_id.get());
    let label = |window: &Runtime<AppState>| {
        window
            .elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some(row.as_str()))
            .and_then(|item| item.label)
    };
    assert_eq!(label(&window).as_deref(), Some("Home"));

    window.update(|state, tx| {
        state.browser.focus_space(space);
        state.follow_space_profile();
        crate::app::open_bookmarks(state, tx);
    });
    settle(&mut window);
    assert_eq!(window.state.window_profile(), work.id());
    assert_eq!(label(&window).as_deref(), Some("Work"));
}

#[test]
fn bookmark_input_does_not_delay_a_save_error_or_undo_during_scrolling() {
    for conflict in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut runtime, _fake) = super::page_undo::window();
        runtime.poll = Some(|state, _, tx| state.poll_bookmark_edit(tx));
        let storage = stored_bookmarks(&mut runtime.state, &dir);
        let id = runtime
            .state
            .bookmarks()
            .add_link(BookmarkId::BAR, "Saved", "https://saved.test/", 1)
            .unwrap();
        storage
            .save_bookmarks(runtime.state.bookmarks().encode_toml())
            .unwrap();
        let resume = storage.stall();
        runtime.update(|state, tx| state.remove_bookmark_with_toast(id, tx));
        if conflict {
            std::fs::write(storage.bookmarks_path(), "# external edit\n").unwrap();
        }
        drop(resume);
        storage.flush_on_close().unwrap();
        runtime.wheel_xy(800.0, 400.0, 0.0, -32.0);
        runtime.frame(0.0);
        let toast = &runtime.state.toasts.shown.last().unwrap().toast;
        if conflict {
            assert!(toast.message.contains("changed on disk"));
        } else {
            assert_eq!(toast.action.as_ref().unwrap().label, "Undo");
        }
        assert_eq!(runtime.state.bookmarks().get(id).is_some(), conflict);
    }
}

fn open_stored_bookmark(
    runtime: &mut elaris_ui::Runtime<AppState>,
    dir: &tempfile::TempDir,
) -> Arc<crate::storage::Storage> {
    runtime.set_on_key_capture(Some(crate::shortcuts::capture));
    runtime.poll = Some(|state, _, tx| state.poll_bookmarks() | state.poll_bookmark_edit(tx));
    runtime.state.set_tab_layout(TabLayout::Horizontal);
    let storage = stored_bookmarks(&mut runtime.state, dir);
    let url = active_url(&runtime.state).to_owned();
    let id = runtime
        .state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Saved", &url, 1)
        .unwrap();
    storage
        .save_bookmarks(runtime.state.bookmarks().encode_toml())
        .unwrap();
    runtime.update(|_, tx| tx.focus("bookmark-star", true));
    settle(runtime);
    runtime.update(|state, tx| {
        state.edit_bookmark(id, BookmarkEditorOrigin::Address);
        tx.focus(crate::ui::BOOKMARK_EDITOR_TITLE, true);
    });
    settle(runtime);
    storage
}

fn bookmark_shortcut(runtime: &mut elaris_ui::Runtime<AppState>) {
    runtime.key(elaris_ui::KeyEvent {
        key: elaris_ui::Key::Command('d'),
        mods: super::page_undo::primary(false),
    });
    runtime.frame(0.0);
}

fn click_bookmark_done(runtime: &mut elaris_ui::Runtime<AppState>) {
    let [x, y, w, h] = runtime
        .elements()
        .into_iter()
        .find(|element| element.role == "button" && element.label.as_deref() == Some("Done"))
        .unwrap()
        .rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    runtime.pointer_move(x, y);
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

#[test]
fn bookmark_shortcut_reopens_the_saved_draft_before_done_dismisses() {
    let dir = tempfile::tempdir().unwrap();
    let (mut runtime, _fake) = super::page_undo::window();
    let storage = open_stored_bookmark(&mut runtime, &dir);
    let id = bookmark_on(&runtime.state).unwrap();
    let resume = storage.stall();
    click_bookmark_done(&mut runtime);
    drop(resume);
    storage.flush_on_close().unwrap();
    bookmark_shortcut(&mut runtime);
    settle(&mut runtime);
    let state = &runtime.state;
    assert_eq!(
        state.toasts.shown.last().unwrap().toast.message,
        "Bookmark saved"
    );
    assert_eq!(state.bookmarks.editor.as_ref().unwrap().id, id);
    assert_eq!(
        runtime.presented_focus_key(),
        Some(crate::ui::BOOKMARK_EDITOR_TITLE)
    );
}

#[test]
fn sidebar_bookmarks_stay_visible_through_navigation_and_layout_changes() {
    use elaris_ui::{Env, Key, KeyEvent, Mods, Runtime};
    let state = AppState::new_in(&ProfileShared::detached(), Some("https://start.test/"));
    let id = state
        .bookmarks()
        .add_link(BookmarkId::BAR, "Docs", "https://docs.test/", 0)
        .unwrap();
    let mut ui = Runtime::new(state, crate::ui::view, (1000., 640.), Env::default());
    ui.on_key = Some(crate::shortcuts::on_key);
    settle(&mut ui);
    assert!(ui.presented("bookmarks-bar").is_none());
    ui.key(KeyEvent {
        key: Key::Command('b'),
        mods: Mods {
            cmd: true,
            alt: true,
            shift: true,
            ..Default::default()
        },
    });
    settle(&mut ui);
    let bar = ui.presented("bookmarks-bar").unwrap().0;
    let lead = ui.presented("header-lead").unwrap().0;
    assert!(bar[0] >= lead[0] + lead[2]);
    assert!((bar[1] + bar[3] / 2. - lead[1] - lead[3] / 2.).abs() < 1.);
    let ([x, y, w, h], _) = ui.presented(&format!("bookmark-{}", id.get())).unwrap();
    ui.pointer_down(x + w / 2., y + h / 2.);
    ui.pointer_up(x + w / 2., y + h / 2.);
    settle(&mut ui);
    assert_eq!(active_url(&ui.state), "https://docs.test/");
    for layout in [TabLayout::Horizontal, TabLayout::Vertical] {
        ui.update(|state, _| state.set_tab_layout(layout));
        settle(&mut ui);
        assert!(ui.presented("bookmarks-bar").is_some());
    }
    ui.update(|state, _| state.set_bookmarks_bar(BookmarksBar::NewTab));
    settle(&mut ui);
    assert!(ui.presented("bookmarks-bar").is_none());
    ui.update(|state, _| {
        let tab = state
            .browser
            .open_tab(InternalPage::NewTab.address())
            .unwrap();
        state.browser.activate_tab(tab);
    });
    settle(&mut ui);
    assert!(ui.presented("bookmarks-bar").is_some());
}

#[test]
fn sidebar_bookmarks_fit_above_the_page() {
    use elaris_core::settings::{AddressBarPosition, SidebarSide};
    use elaris_ui::{Env, Runtime};
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for address in AddressBarPosition::ALL {
            for (collapsed, keep_toolbar) in [(false, true), (true, true), (true, false)] {
                let mut state =
                    AppState::new_in(&ProfileShared::detached(), Some("https://start.test/"));
                state.settings.collapsed_toolbar = keep_toolbar;
                state.settings.sidebar_side = side;
                state.settings.address_bar = address;
                state.sidebar.collapsed = collapsed;
                state.set_bookmarks_bar(BookmarksBar::Always);
                let mut ui = Runtime::new(
                    state,
                    crate::ui::view,
                    crate::ui::WINDOW_MIN_SIZE,
                    Env::default(),
                );
                settle(&mut ui);
                let [x, y, w, h] = ui.presented("bookmarks-bar").unwrap().0;
                let [left, top] = crate::ui::viewport::page_origin(&ui.state);
                assert!(
                    x >= 0.
                        && w > 0.
                        && x + w <= crate::ui::WINDOW_MIN_SIZE.0 + 1.
                        && y + h <= top + 1.,
                    "{side:?} {address:?} collapsed={collapsed} bar={:?} page={:?}",
                    [x, y, w, h],
                    [left, top]
                );
            }
        }
    }
}

#[test]
fn sidebar_bookmarks_survive_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::storage::Paths::for_profile_root(root.path());
    for restart in [false, true] {
        let _host = crate::profiles::host(paths.clone()).unwrap();
        let mut state = AppState::new(Some("https://start.test/"));
        assert!(!state.horizontal_tabs());
        assert_eq!(state.bookmarks_bar_visible(), restart);
        if !restart {
            state.toggle_bookmarks_bar();
            state.storage.as_ref().unwrap().flush_on_close().unwrap();
        }
        crate::app::unregister_window(state.window_id);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sidebar_bookmarks_keep_window_controls_on_the_right_without_hover() {
    use elaris_core::settings::{AddressBarPosition, SidebarSide};
    use elaris_ui::{Env, Runtime};

    let system_frame =
        crate::app::LinuxDecorations::current() == crate::app::LinuxDecorations::System;
    for side in [SidebarSide::Left, SidebarSide::Right] {
        for address in AddressBarPosition::ALL {
            let mut state =
                AppState::new_in(&ProfileShared::detached(), Some("https://start.test/"));
            state.settings.sidebar_side = side;
            state.settings.address_bar = address;
            state.set_bookmarks_bar(BookmarksBar::Always);
            let mut ui = Runtime::new(state, crate::ui::view, (1100., 680.), Env::default());
            settle(&mut ui);
            if system_frame {
                assert!(ui.presented("bookmarks-bar-all").is_some());
                assert!(ui.presented("close-window").is_none());
                continue;
            }
            let rects = |ui: &Runtime<AppState>| {
                [
                    "bookmarks-bar-all",
                    "minimize-window",
                    "maximize-window",
                    "close-window",
                ]
                .map(|key| {
                    ui.presented(key)
                        .unwrap_or_else(|| panic!("missing {key} for {side:?} {address:?}"))
                        .0
                })
            };
            let initial = rects(&ui);
            assert!(initial[3][0] > 1000.);
            if address != AddressBarPosition::Toolbar {
                assert!(initial[0][0] + initial[0][2] <= initial[1][0]);
                assert!(
                    (initial[0][1] + initial[0][3] / 2. - initial[3][1] - initial[3][3] / 2.).abs()
                        < 1.
                );
            }
            for y in [3., 180.] {
                ui.pointer_move(980., y);
                settle(&mut ui);
                assert_eq!(rects(&ui), initial);
            }
        }
    }
}
