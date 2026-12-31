// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::space_delete::EraseRefusal;
use crate::engine::{Engine, Update};
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::downloads::{Download, DownloadId, Request};
use elaris_core::paths::Paths;
use elaris_session::spaces::SpaceId;
use std::time::{Duration, Instant};

const HOME: ProfileId = ProfileId::DEFAULT;
const MAIL: &str = "https://mail.example/";

struct Desk {
    state: AppState,
    host: std::sync::Arc<crate::profiles::Profiles>,
    root: tempfile::TempDir,
    id: ContainerId,
    space: SpaceId,
}

impl Desk {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(Paths::for_profile_root(root.path())).unwrap();
        let id = host
            .services(HOME)
            .unwrap()
            .lease()
            .create_container("Campus", "blue")
            .unwrap();
        let mut state = AppState::new(Some("https://home.example/"));
        state
            .browser
            .rename_space(state.browser.active_space(), "Personal");
        let space = state
            .browser
            .create_space("University", None, None, HOME)
            .unwrap();
        state.browser.set_space_container(space, Some(id.raw()));
        state.browser.focus_space(space);
        Self {
            state,
            host,
            root,
            id,
            space,
        }
    }

    fn tab(&mut self) -> TabId {
        self.state
            .open_in_container(HOME, self.id, MAIL, &mut Tx::default());
        self.state.browser.active_tab().unwrap().id()
    }

    fn exists(&self) -> bool {
        self.host
            .services(HOME)
            .unwrap()
            .lease()
            .in_container(self.id)
            .is_ok()
    }

    fn ask(&mut self) -> String {
        ask(&mut self.state, self.space)
    }

    fn confirm(&mut self) {
        self.state.delete_space_confirmed(&mut Tx::default());
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        crate::app::unregister_window(self.state.window_id);
    }
}

fn ask(state: &mut AppState, space: SpaceId) -> String {
    let tx = &mut Tx::default();
    state.open_space_editor(Some(space), tx);
    state.ask_delete_space(tx);
    state
        .spaces_ui
        .editor
        .as_ref()
        .unwrap()
        .confirm
        .as_ref()
        .map(|confirm| match confirm {
            crate::app::space_actions::SpaceConfirm::Delete(delete) => delete.message(),
            _ => panic!("expected a delete confirmation"),
        })
        .unwrap()
}

fn erase(
    state: &mut AppState,
    profile: ProfileId,
    container: ContainerId,
) -> Result<(), EraseRefusal> {
    let (send, receive) = std::sync::mpsc::channel();
    state.erase_unused_site(
        profile,
        container,
        &mut Tx::default(),
        move |_, _, result| {
            send.send(result).unwrap();
        },
    );
    receive.try_recv().unwrap()
}

fn toast(state: &AppState) -> &str {
    &state.toasts.shown.last().unwrap().toast.message
}

#[test]
fn shared_containers_win_over_a_closer_neighbour() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    let first = state.browser.spaces().first();
    let reading = state
        .browser
        .create_space("Reading", None, None, HOME)
        .unwrap();
    state.browser.set_space_container(reading, Some(1));
    state.browser.focus_space(reading);
    let tab = state.browser.open_tab(MAIL).unwrap();
    assert!(ask(state, reading).contains("Its tab moves to “Personal”"));
    state.delete_space_confirmed(&mut Tx::default());
    assert_eq!(state.browser.tab(tab).unwrap().space(), first);
    assert_eq!(toast(state), "1 tab moved to “Personal”");
    assert_eq!(
        erase(state, HOME, ContainerId::DEFAULT),
        Err(EraseRefusal::Protected)
    );
}

#[test]
fn original_containers_follow_the_tabs_to_the_neighbour() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    let first = state.browser.spaces().first();
    let old = state.browser.tabs()[0].id();
    state.browser.focus_space(first);
    let tab = state.browser.open_tab(MAIL).unwrap();
    assert!(ask(state, first).contains("2 tabs move to “University” and stay signed in"));
    state.delete_space_confirmed(&mut Tx::default());
    assert_eq!(toast(state), "2 tabs moved to “University”");
    for id in [old, tab] {
        let page = state.browser.tab(id).unwrap();
        assert_eq!(page.space(), desk.space);
        assert_eq!(page.container_id(), ContainerId::DEFAULT);
    }
    state.open_space_editor(Some(desk.space), &mut Tx::default());
    state.ask_delete_space(&mut Tx::default());
    state.delete_space_confirmed(&mut Tx::default());
    assert_eq!(state.browser.spaces().len(), 1);
    assert!(desk.exists());
}

#[test]
fn deleting_named_containers_closes_pins_and_forgets_only_their_history() {
    let mut desk = Desk::new();
    let home = desk.state.browser.spaces().first();
    desk.state.browser.focus_space(home);
    let unrelated = desk
        .state
        .browser
        .open_tab("https://keep.example/")
        .unwrap();
    desk.state.close(unrelated);
    let old = desk.tab();
    desk.state.close(old);
    desk.state.browser.focus_space(desk.space);
    let pin = desk.tab();
    desk.state
        .browser
        .move_tab_to(pin, TabSection::Pinned, 0)
        .unwrap();
    let tab = desk.tab();
    desk.state.persist_session();
    let paths = Paths::for_profile_root(desk.root.path());
    desk.state
        .session_storage()
        .unwrap()
        .flush_on_close()
        .unwrap();
    let disk = || elaris_session::read(&std::fs::read(&paths.session_file).unwrap()).unwrap();
    assert!(disk().windows[0].uses_container(1, desk.id.raw()));
    assert!(
        desk.ask()
            .contains("Its 2 tabs close and its logins and site data are erased.")
    );
    desk.confirm();
    assert!(!desk.exists());
    assert!(desk.state.browser.tab(pin).is_none() && desk.state.browser.tab(tab).is_none());
    assert_eq!(desk.state.recently_closed().len(), 1);
    assert!(desk.state.reopen_last_close(&mut Tx::default()));
    assert_eq!(active_url(&desk.state), "https://keep.example/");
    assert!(!desk.state.reopen_last_close(&mut Tx::default()));
    let saved = disk();
    assert!(!saved.catalog.uses_container(1, desk.id.raw()));
    assert!(
        !saved
            .windows
            .iter()
            .any(|window| window.uses_container(1, desk.id.raw()))
    );
}

#[test]
fn a_separate_space_erases_its_profile_after_teardown() {
    let mut desk = Desk::new();
    let work = desk.host.create("Client").unwrap();
    let state = &mut desk.state;
    state.represent_profile(work.raw()).unwrap();
    let space = state
        .browser
        .create_space("Client", None, None, work)
        .unwrap();
    state.browser.focus_space(space);
    state.follow_space_profile();
    let page = state.browser.open_tab(MAIL).unwrap();
    let message = ask(state, space);
    assert!(message.contains(
        "Its tab closes and its logins, site data, history, bookmarks and settings are erased."
    ));
    assert!(message.contains("Downloaded files and passkeys stay."));
    let tx = &mut Tx::default();
    state.delete_space_confirmed(tx);
    let start = Instant::now();
    while state.spaces_ui.erasing.is_some() && start.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
        state.poll_site_erase(tx);
    }
    assert!(state.browser.tab(page).is_none());
    assert!(desk.host.registry().get(work).is_err());
    assert!(desk.host.registry().get(HOME).is_ok());
    assert!(state.recently_closed().is_empty());
    let paths = Paths::for_profile_root(desk.root.path());
    let saved = elaris_session::read(&std::fs::read(paths.session_file).unwrap()).unwrap();
    assert!(
        !saved
            .windows
            .iter()
            .any(|window| window.uses_profile(work.raw()))
    );
    assert!(
        !saved
            .catalog
            .entries()
            .iter()
            .any(|entry| entry.profile == work.raw())
    );
}

#[test]
fn an_unpublished_space_edit_is_seen_before_erase() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    state.browser.set_space_container(desk.space, None);
    state.publish_spaces();
    state
        .browser
        .set_space_container(desk.space, Some(desk.id.raw()));
    assert_eq!(erase(state, HOME, desk.id), Err(EraseRefusal::Space));
    assert!(
        state
            .session_shared()
            .sessions()
            .catalog
            .uses_container(1, desk.id.raw())
    );
    assert!(desk.exists());
}

#[test]
fn a_catalog_entry_without_an_open_window_blocks_profile_erase() {
    let mut desk = Desk::new();
    let work = desk.host.create("Client").unwrap();
    let mut other = AppState::new_window();
    other.represent_profile(work.raw()).unwrap();
    other
        .browser
        .create_space("Client", None, None, work)
        .unwrap();
    other.publish_spaces();
    crate::app::unregister_window(other.window_id);
    drop(other);
    assert_eq!(
        erase(&mut desk.state, work, ContainerId::DEFAULT),
        Err(EraseRefusal::Space)
    );
    assert!(desk.host.registry().get(work).is_ok());
}

#[test]
fn another_windows_tab_keeps_the_container() {
    let mut desk = Desk::new();
    let tab = desk.tab();
    desk.state.persist_session();
    let mut other = AppState::new_window();
    other.open_in_container(HOME, desk.id, MAIL, &mut Tx::default());
    other.persist_session();
    assert!(desk.ask().contains("Data for “Campus” stays"));
    desk.confirm();
    assert!(desk.exists());
    assert!(desk.state.browser.tab(tab).is_some());
    assert!(toast(&desk.state).contains("Containers"));
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::Window)
    );
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_skipped_window_keeps_the_container() {
    let mut desk = Desk::new();
    let mut other = AppState::new_window();
    other.open_in_container(HOME, desk.id, MAIL, &mut Tx::default());
    desk.state
        .session_shared()
        .sessions()
        .guard_skipped([other.session_snapshot()]);
    crate::app::unregister_window(other.window_id);
    drop(other);
    assert!(desk.ask().contains("It has no tabs."));
    desk.confirm();
    assert!(desk.exists());
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::SavedWindow)
    );
}

#[test]
fn a_favourite_keeps_the_container() {
    let mut desk = Desk::new();
    let favourite = desk.tab();
    desk.state
        .browser
        .move_tab_to(favourite, TabSection::Favourite, 0)
        .unwrap();
    assert!(desk.ask().contains("still in use"));
    desk.confirm();
    assert!(desk.exists());
    assert_eq!(
        desk.state.browser.tab(favourite).unwrap().section(),
        TabSection::Favourite
    );
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::Window)
    );
}

#[test]
fn a_download_keeps_the_container() {
    let mut desk = Desk::new();
    desk.state
        .browser
        .share_downloads(HOME, desk.state.shared.downloads());
    let mut download = Download::pending(
        DownloadId::next().unwrap(),
        &Request::new(MAIL),
        MAIL.into(),
    );
    download.container = desk.id;
    desk.state.browser.seed_download(download);
    assert!(desk.ask().contains("still in use"));
    desk.confirm();
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::Download)
    );
    assert!(desk.exists());
}

#[test]
fn changing_the_site_while_the_dialog_is_open_invalidates_confirmation() {
    let mut desk = Desk::new();
    let tab = desk.tab();
    assert!(desk.ask().contains("erased"));
    desk.state.browser.set_space_container(desk.space, None);
    desk.confirm();
    assert!(desk.state.browser.tab(tab).is_some());
    assert!(desk.state.browser.spaces().contains(desk.space));
    assert!(desk.exists());
}

#[test]
fn a_new_catalog_user_while_the_dialog_is_open_invalidates_confirmation() {
    let mut desk = Desk::new();
    let tab = desk.tab();
    desk.ask();
    let mut other = AppState::new_window();
    let space = other
        .browser
        .create_space("Other", None, None, HOME)
        .unwrap();
    other
        .browser
        .set_space_container(space, Some(desk.id.raw()));
    other.publish_spaces();
    desk.confirm();
    assert!(desk.state.browser.tab(tab).is_some());
    assert!(desk.exists());
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_cancelled_leave_or_changed_tabs_cancel_the_whole_delete() {
    for changed in [false, true] {
        let mut desk = Desk::new();
        let tab = desk.tab();
        let (engine, fake) = Engine::fake();
        desk.state.browser.connect(engine);
        desk.state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        desk.ask();
        desk.confirm();
        assert!(desk.state.browser.tab(tab).unwrap().awaiting_close);
        if changed {
            desk.state.browser.open_tab("https://new.example/").unwrap();
        } else {
            desk.state.page_prompt_answered(tab, true);
        }
        fake.updates.send(Update::CloseDecision(tab, true)).unwrap();
        let polled = desk.state.browser.poll();
        desk.state.poll_tab_close(&polled, &mut Tx::default());
        assert!(desk.state.browser.tab(tab).is_some());
        assert!(desk.state.browser.spaces().contains(desk.space));
        assert!(desk.exists());
    }
}

#[test]
fn a_busy_engine_leaves_an_extra_container_until_the_lease_drops() {
    let mut desk = Desk::new();
    desk.tab();
    let lease = desk
        .host
        .services(HOME)
        .unwrap()
        .lease()
        .in_container(desk.id)
        .unwrap();
    desk.ask();
    desk.confirm();
    assert!(desk.state.spaces_ui.erasing.is_some());
    assert!(!desk.state.browser.spaces().contains(desk.space));
    let paths = Paths::for_profile_root(desk.root.path());
    let saved = elaris_session::read(&std::fs::read(paths.session_file).unwrap()).unwrap();
    assert!(!saved.catalog.uses_container(1, desk.id.raw()));
    assert!(
        !saved
            .windows
            .iter()
            .any(|session| session.uses_container(1, desk.id.raw()))
    );
    assert!(desk.exists());
    drop(lease);
    std::thread::sleep(Duration::from_millis(50));
    desk.state.poll_site_erase(&mut Tx::default());
    assert!(!desk.exists());
}

#[test]
fn a_new_user_during_teardown_blocks_the_retry() {
    let mut desk = Desk::new();
    let lease = desk
        .host
        .services(HOME)
        .unwrap()
        .lease()
        .in_container(desk.id)
        .unwrap();
    assert!(
        desk.ask()
            .contains("It has no tabs. Its logins and site data are erased.")
    );
    desk.confirm();
    drop(lease);
    desk.tab();
    std::thread::sleep(Duration::from_millis(50));
    desk.state.poll_site_erase(&mut Tx::default());
    assert!(desk.exists());
    assert!(desk.state.spaces_ui.erasing.is_none());
    assert!(toast(&desk.state).contains("Containers"));
}

#[test]
fn a_failed_session_commit_keeps_the_container() {
    let mut desk = Desk::new();
    desk.tab();
    desk.ask();
    desk.state.session_storage().unwrap().hold_session_file();
    desk.confirm();
    assert!(desk.exists());
    assert!(desk.state.spaces_ui.erasing.is_none());
    assert!(toast(&desk.state).contains("Could not erase “Campus”"));
}

#[test]
fn a_fenced_container_is_hidden_even_when_removing_its_files_fails() {
    let mut desk = Desk::new();
    let tab = desk.tab();
    desk.state.close(tab);
    desk.state.browser.set_space_container(desk.space, None);
    desk.state.persist_session();
    desk.state.container_delete = Some((HOME, desk.id));
    let marker = Paths::for_profile_root(desk.root.path())
        .application_dir
        .join("profiles/default/containers")
        .join(desk.id.raw().to_string())
        .join(".elaris-profile-owner");
    let owner = std::fs::read(&marker).unwrap();
    std::fs::write(&marker, b"unverified").unwrap();
    desk.state.delete_container(&mut Tx::default());
    assert!(desk.state.recently_closed().is_empty());
    assert_eq!(
        toast(&desk.state),
        "Elaris will finish erasing “Campus” next time it starts."
    );
    assert!(!desk.exists());
    assert!(
        desk.state
            .containers()
            .iter()
            .all(|s| s.container != desk.id)
    );
    std::fs::write(&marker, owner).unwrap();
    assert!(
        desk.host
            .services(HOME)
            .unwrap()
            .lease()
            .containers()
            .unwrap()
            .is_empty()
    );
    assert!(!marker.exists());
}

#[test]
fn a_late_delete_answer_cannot_replace_a_reload_question() {
    use crate::app::space_actions::SpaceConfirm;
    let mut desk = Desk::new();
    desk.tab();
    let state = &mut desk.state;
    let tx = &mut Tx::default();
    state.open_space_editor(Some(desk.space), tx);
    state.pick_space_container(ContainerId::DEFAULT);
    state.save_space_editor(tx);
    state.ask_delete_space(tx);
    state.delete_space_confirmed(tx);
    assert!(matches!(
        state.spaces_ui.editor.as_ref().unwrap().confirm,
        Some(SpaceConfirm::Reload)
    ));
    assert!(state.browser.spaces().contains(desk.space));
}

#[test]
fn a_space_deleted_in_another_window_cannot_be_edited() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    state.persist_session();
    let mut other = AppState::new_window();
    let tx = &mut Tx::default();
    state.open_space_editor(Some(desk.space), tx);
    state.spaces_ui.editor.as_mut().unwrap().name.text = "New name".into();
    other
        .browser
        .delete_space(other.browser.active_space())
        .unwrap();
    other.persist_session();
    state.save_space_editor(tx);
    assert_eq!(
        state.spaces_ui.editor.as_ref().unwrap().error.as_deref(),
        Some("This Space was deleted in another window.")
    );
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_new_space_cannot_share_another_spaces_old_containers() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    state.persist_session();
    let mut other = AppState::new_window();
    let tx = &mut Tx::default();
    state.open_space_editor(None, tx);
    state.spaces_ui.editor.as_mut().unwrap().name.text = "Reading".into();
    other
        .browser
        .set_space_container(other.browser.active_space(), None);
    other.publish_spaces();
    state.save_space_editor(tx);
    assert!(state.spaces_ui.editor.as_ref().unwrap().error.is_some());
    assert_eq!(state.browser.spaces().len(), 2);
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_changed_space_stops_a_reload_while_pages_are_deciding() {
    let mut desk = Desk::new();
    let state = &mut desk.state;
    state.persist_session();
    let mut other = AppState::new_window();
    let home = state.browser.spaces().first();
    state.browser.focus_space(home);
    let tab = state.browser.active_tab().unwrap().id();
    let (engine, fake) = Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
    let tx = &mut Tx::default();
    state.open_space_editor(Some(home), tx);
    state.pick_space_container(desk.id);
    state.save_space_editor(tx);
    state.answer_space_reload(true, tx);
    assert!(state.browser.tab(tab).unwrap().awaiting_close);

    other
        .browser
        .set_space_container(other.browser.spaces().first(), Some(desk.id.raw()));
    other.publish_spaces();
    fake.updates.send(Update::CloseDecision(tab, true)).unwrap();
    let polled = state.browser.poll();
    state.poll_tab_close(&polled, tx);
    assert!(state.address_error.is_some());
    assert_eq!(state.browser.active_tab().unwrap().id(), tab);
    assert_eq!(
        state.browser.space_container_key(home),
        Some((HOME, ContainerId::DEFAULT))
    );
    crate::app::unregister_window(other.window_id);
}

#[test]
fn recovery_offer_protects_a_container_until_dismissed() {
    let mut desk = Desk::new();
    desk.tab();
    let saved = desk.state.session_snapshot();
    desk.state.browser.set_space_container(desk.space, None);
    let tab = desk.state.browser.active_tab().unwrap().id();
    desk.state.browser.close_tab(tab);
    desk.state.persist_session();
    desk.state.recoverable_windows.push(saved);
    desk.state.offer_session_recovery(&mut Tx::default());
    let offer = desk.state.toasts.shown.last().unwrap().id;
    let mut other = AppState::new_window();
    other.container_delete = Some((HOME, desk.id));
    other.delete_container(&mut Tx::default());
    assert_eq!(
        other.profile_error,
        Some(EraseRefusal::SavedWindow.to_string())
    );
    assert!(other.toasts.shown.is_empty());
    assert!(desk.exists());
    desk.state.toasts.dismiss(offer);
    assert_eq!(erase(&mut other, HOME, desk.id), Ok(()));
    assert!(!desk.exists());
    crate::app::unregister_window(other.window_id);
}

#[test]
fn a_failed_registry_write_leaves_a_usable_extra_container() {
    let mut desk = Desk::new();
    desk.tab();
    desk.ask();
    // Make the registry's atomic replacement fail before its deletion fence is published.
    let block = Paths::for_profile_root(desk.root.path())
        .application_dir
        .join("profiles/default/containers")
        .join(format!(".registry-{}.tmp", std::process::id()));
    std::fs::create_dir(&block).unwrap();
    desk.confirm();
    assert!(!desk.state.browser.spaces().contains(desk.space));
    assert!(desk.exists());
    assert!(toast(&desk.state).contains("Could not erase “Campus”"));
    let tab = desk.tab();
    assert_eq!(desk.state.browser.tab(tab).unwrap().container_id(), desk.id);
}

#[test]
fn separate_data_is_kept_when_another_container_shares_its_directory() {
    let mut desk = Desk::new();
    let work = desk.host.create("Clients").unwrap();
    let extra = desk
        .host
        .services(work)
        .unwrap()
        .lease()
        .create_container("Mail", "blue")
        .unwrap();
    let state = &mut desk.state;
    state.represent_profile(work.raw()).unwrap();
    let space = state
        .browser
        .create_space("Clients", None, None, work)
        .unwrap();
    assert!(ask(state, space).contains("still in use"));
    state.delete_space_confirmed(&mut Tx::default());
    assert_eq!(
        erase(state, work, ContainerId::DEFAULT),
        Err(EraseRefusal::OtherContainers)
    );
    assert!(
        desk.host
            .registry()
            .acquire(work)
            .unwrap()
            .in_container(extra)
            .is_ok()
    );
}

#[test]
fn a_shared_named_site_is_never_erased_or_changed() {
    let mut desk = Desk::new();
    let tab = desk.tab();
    let other = desk
        .state
        .browser
        .create_space("Library", None, None, HOME)
        .unwrap();
    desk.state
        .browser
        .set_space_container(other, Some(desk.id.raw()));
    assert!(desk.ask().contains("Its tab moves to “Library”"));
    desk.confirm();
    assert!(desk.exists());
    let page = desk.state.browser.tab(tab).unwrap();
    assert_eq!((page.space(), page.container_id()), (other, desk.id));
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::Space)
    );
}

#[test]
fn deleting_down_to_one_space_closes_only_the_space_menus() {
    use crate::shortcuts::{Shortcut, dispatch};

    let mut state = AppState::new(Some(MAIL));
    for (menu, remaining) in [
        ("space-actions", None),
        ("toolbar-spaces", None),
        ("toolbar-menu", Some("toolbar-menu")),
    ] {
        let work = state
            .browser
            .create_space("Work", None, None, HOME)
            .unwrap();
        state.browser.focus_space(work);
        if menu == "space-actions" {
            state.spaces_ui.menu_open = true;
        } else {
            state.open_keyed_dropdown(menu);
        }

        let tx = &mut Tx::default();
        dispatch(&mut state, Shortcut::EditSpace, tx);
        state.ask_delete_space(tx);
        state.delete_space_confirmed(tx);

        assert_eq!(state.browser.spaces().len(), 1);
        assert!(!state.spaces_ui.menu_open);
        assert_eq!(state.open_dropdown, remaining);
    }
    crate::app::unregister_window(state.window_id);
}

#[test]
fn the_dialog_focuses_keep_and_requires_a_live_confirmation() {
    let mut state = AppState::new(Some("https://home.example/"));
    let id = state
        .browser
        .create_space("Reading", None, None, HOME)
        .unwrap();
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        crate::ui::WINDOW_MIN_SIZE,
        elaris_ui::Env::default(),
    );
    runtime.update(|state, tx| {
        state.open_space_editor(Some(id), tx);
        state.ask_delete_space(tx);
    });
    settle(&mut runtime);
    assert_eq!(runtime.presented_focus_key(), Some("space-cancel"));
    runtime.update(|state, tx| {
        state.cancel_delete_space();
        state.delete_space_confirmed(tx);
    });
    assert!(runtime.state.browser.spaces().contains(id));
    crate::app::unregister_window(runtime.state.window_id);
}

#[test]
fn another_window_publishes_its_pending_edit_before_container_removal() {
    let mut desk = Desk::new();
    desk.state.browser.set_space_container(desk.space, None);
    desk.state.persist_session();
    let mut other = AppState::new_window();
    let space = other.browser.active_space();
    other
        .browser
        .set_space_container(space, Some(desk.id.raw()));
    let shared = desk.state.session_shared();
    assert!(!shared.sessions().catalog.uses_container(1, desk.id.raw()));
    other.publish_for_site_check(HOME, desk.id).unwrap();
    assert!(shared.sessions().catalog.uses_container(1, desk.id.raw()));
    assert_eq!(
        erase(&mut desk.state, HOME, desk.id),
        Err(EraseRefusal::Space)
    );
    assert!(desk.exists());
    crate::app::unregister_window(other.window_id);
}

#[test]
fn live_tabs_left_out_by_a_history_clear_still_guard_their_container() {
    let mut desk = Desk::new();
    desk.state.browser.set_space_container(desk.space, None);
    desk.state.persist_session();
    let mut other = AppState::new_window();
    other.open_in_container(HOME, desk.id, MAIL, &mut Tx::default());
    other.clear_saved_history(HOME).unwrap();
    assert!(!other.session_snapshot().uses_container(1, desk.id.raw()));
    assert_eq!(
        other.publish_for_site_check(HOME, desk.id),
        Err(EraseRefusal::Window)
    );
    assert!(desk.exists());
    crate::app::unregister_window(other.window_id);
}

#[test]
fn deleting_an_empty_shared_space_does_not_move_any_tabs() {
    let mut desk = Desk::new();
    desk.state.browser.set_space_container(desk.space, Some(1));
    assert!(desk.ask().contains("It has no tabs. Nothing is erased."));
    desk.confirm();
    assert_eq!(toast(&desk.state), "Deleted “University”. No tabs moved");
    let last = desk.state.browser.active_space();
    let tx = &mut Tx::default();
    desk.state.open_space_editor(Some(last), tx);
    desk.state.ask_delete_space(tx);
    assert!(
        desk.state
            .spaces_ui
            .editor
            .as_ref()
            .unwrap()
            .confirm
            .is_none()
    );
    desk.state.delete_space_confirmed(tx);
    assert!(desk.state.browser.spaces().contains(last));
}
