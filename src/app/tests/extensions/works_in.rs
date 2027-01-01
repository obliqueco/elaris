// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use elaris_core::context::{ContainerId, ProfileId};
use elaris_core::extension_access::ExtensionAccess;

const NOTES: &str = "notes@example.org";

struct Containers {
    page: Page,
    host: std::sync::Arc<crate::profiles::Profiles>,
    office: ContainerId,
    work: ProfileId,
    _root: tempfile::TempDir,
}

/// The Extensions page with a container in the default profile and a second profile.
fn containers() -> Containers {
    let root = tempfile::tempdir().unwrap();
    let paths = elaris_core::paths::Paths::for_profile_root(root.path());
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
    let office = lease.create_container("Office", "blue").unwrap();
    let mut page = Page::open();
    page.runtime.state.settings.containers_enabled = true;
    page.answer(list(vec![
        extension(NOTES, true),
        extension("other", true),
        extension("disabled", false),
    ]));
    page.frame();
    Containers {
        page,
        host,
        office,
        work,
        _root: root,
    }
}

impl Containers {
    fn close(self) {
        crate::app::unregister_window(self.page.runtime.state.window_id);
    }

    fn saved(&self) -> ExtensionAccess {
        let state = &self.page.runtime.state;
        state.app_setting(|settings| settings.extension_access.clone())
    }

    /// The lists sent to the engine since the last call.
    fn applied(&self) -> Vec<ExtensionAccess> {
        let commands = self.page.fake.commands.try_iter();
        commands
            .filter_map(|command| match command {
                Command::SetExtensionAccess(access) => Some(access),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn each_container_has_a_switch_that_turns_one_extension_on_there() {
    let mut signed = containers();
    let labels = signed.page.runtime.state.containers();
    assert_eq!(labels[0].key(), (ProfileId::DEFAULT, ContainerId::DEFAULT));
    assert_eq!(
        labels[1..]
            .iter()
            .map(|container| (container.profile, container.container, container.label))
            .collect::<Vec<_>>(),
        [
            (ProfileId::DEFAULT, signed.office, "Office"),
            (signed.work, ContainerId::DEFAULT, "Work"),
        ]
    );
    let labels: Vec<_> = labels.iter().map(|site| site.key()).collect();
    signed
        .page
        .runtime
        .update(|state, _| state.toggle_extension_permissions(NOTES));
    signed.page.frame();
    let key = |(profile, container): (ProfileId, ContainerId)| {
        let (profile, container) = (profile.raw(), container.raw());
        format!("page-switch-0-extension-works-in-{NOTES}-{profile}-{container}")
    };
    signed
        .page
        .runtime
        .update(|_, tx| tx.scroll_into_view(key(labels[1])));
    signed.page.frame();
    signed.page.runtime.settle_all();
    assert!(signed.page.runtime.find(&key(labels[0])).is_none());
    signed.applied();

    let mut expected = ExtensionAccess::default();
    for on in [true, false] {
        expected.set(NOTES, ProfileId::DEFAULT, signed.office, on);
        signed.page.press(&key(labels[1]));
        assert_eq!(signed.saved(), expected);
        assert_eq!(signed.applied(), [expected.clone()]);
        let state = &signed.page.runtime.state;
        assert_eq!(state.extension_works_in(NOTES, labels[1]), on);
        assert!(!state.extension_works_in(NOTES, labels[2]));
        assert!(!state.extension_works_in("other", labels[1]));
    }
    signed.close();
}

#[test]
fn saving_an_unrelated_setting_cannot_restore_a_grant_revoked_in_another_window() {
    let mut signed = containers();
    let site = (ProfileId::DEFAULT, signed.office);
    let state = &mut signed.page.runtime.state;
    state.set_extension_works_in(NOTES, site, true);
    let mut other = AppState::new_window();
    assert!(other.extension_works_in(NOTES, site));
    state.set_extension_works_in(NOTES, site, false);

    other.set_archive_hours(48);
    state.sync_shared_settings();
    assert_eq!(state.settings.archive_hours, 48);
    assert!(!state.extension_works_in(NOTES, site));
    other.sync_shared_settings();
    assert!(!other.extension_works_in(NOTES, site));
    crate::app::unregister_window(other.window_id);
    signed.close();
}

#[test]
fn a_window_with_an_old_extension_list_cannot_grant_access_after_removal() {
    let mut signed = containers();
    let site = (ProfileId::DEFAULT, signed.office);
    let mut other = Page::open();
    let page = &mut signed.page;
    page.sent();
    page.runtime.state.retry_extensions();
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    other
        .fake
        .updates
        .send(Update::Extensions(
            other.tab,
            other.engine.restarts(),
            ExtensionTarget::Removal {
                id: NOTES.into(),
                visit: None,
            },
            list(Vec::new()),
        ))
        .unwrap();
    other.frame();

    // The switch can still be on screen before the next poll.
    page.runtime.state.set_extension_works_in(NOTES, site, true);
    assert!(!page.runtime.state.extension_works_in(NOTES, site));
    // The list requested before removal also still named the old installation.
    page.answer(list(vec![extension(NOTES, true)]));
    assert!(page.runtime.state.extensions_page.list.is_none());
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    page.answer(list(Vec::new()));
    assert!(
        page.runtime
            .state
            .extensions_page
            .list
            .as_ref()
            .unwrap()
            .is_empty()
    );
    page.runtime.state.set_extension_works_in(NOTES, site, true);
    assert!(!page.runtime.state.extension_works_in(NOTES, site));
    crate::app::unregister_window(other.runtime.state.window_id);
    signed.close();
}

#[test]
fn options_use_the_original_session_and_reuse_the_tab_in_the_requesting_window() {
    const URL: &str = "moz-extension://00000000-0000-4000-8000-000000000001/options.html";
    let mut signed = containers();
    let page = &mut signed.page;
    let browser = &mut page.runtime.state.browser;
    let space = browser.active_space();
    browser.set_space_container(space, Some(signed.office.raw()));
    let website = browser.open_tab("https://example.org/").unwrap();
    assert_eq!(browser.tab(website).unwrap().container_id(), signed.office);
    let other = browser.site(ProfileId::DEFAULT, signed.office).unwrap();
    browser.insert_tab(URL.into(), other);
    page.sent();
    page.press(&format!("extension-permissions-{NOTES}"));
    let mut opened = None;
    for _ in 0..2 {
        page.runtime
            .update(|_, tx| tx.scroll_into_view(format!("extension-options-{NOTES}")));
        page.frame();
        page.press(&format!("extension-options-{NOTES}"));
        assert_eq!(page.sent(), [ExtensionManagement::Options(NOTES.into())]);
        page.answer(Ok(ExtensionList {
            extensions: vec![extension(NOTES, true)],
            options_url: Some(URL.into()),
            prompt: None,
        }));
        page.frame();
        let browser = &mut page.runtime.state.browser;
        let options = browser.active_tab().unwrap();
        assert!(options.default_context());
        assert_eq!(options.space(), space);
        let id = options.id();
        assert_eq!(*opened.get_or_insert(id), id);
        assert_eq!(browser.tabs().len(), 4);
        browser.tab_mut(id).unwrap().url = format!("{URL}#advanced");
        browser.activate_tab(page.tab);
        page.frame();
        assert_eq!(page.sent(), [ExtensionManagement::List]);
        page.answer(list(vec![extension(NOTES, true)]));
    }
    // A Favourite stays hidden while no Space has its profile, so it can't be the tab shown.
    let hidden = opened.unwrap();
    let state = &mut page.runtime.state;
    state.represent_profile(signed.work.raw()).unwrap();
    let browser = &mut state.browser;
    let tab = browser.tab_mut(hidden).unwrap();
    tab.set_section(crate::tab::TabSection::Favourite);
    browser.set_space_profile(space, signed.work);
    assert_eq!(browser.home_space(browser.tab(hidden).unwrap()), None);
    page.runtime
        .update(|_, tx| tx.scroll_into_view(format!("extension-options-{NOTES}")));
    page.frame();
    page.press(&format!("extension-options-{NOTES}"));
    page.answer(Ok(ExtensionList {
        extensions: vec![extension(NOTES, true)],
        options_url: Some(URL.into()),
        prompt: None,
    }));
    let shown = page.runtime.state.browser.active_tab().unwrap();
    assert_ne!(shown.id(), hidden);
    assert_eq!((shown.url.as_str(), shown.space()), (URL, space));
    signed.close();
}

#[test]
fn another_container_shows_only_its_own_buttons_without_management_controls() {
    let mut signed = containers();
    let office = signed.page.runtime.state.containers()[1].key();
    signed.page.runtime.update(move |state, tx| {
        state.set_extension_works_in(NOTES, office, true);
        state.set_extension_pinned(NOTES, true);
        state.set_extension_pinned("other", true);
        state.open_in_container(office.0, office.1, "https://example.org/", tx);
        let tab = state.browser.active_tab().unwrap().id();
        // Another container's stale button must not survive a revocation.
        state.browser.tab_mut(tab).unwrap().extensions =
            Some(vec![button(7, NOTES), button(9, "other")]);
        state.site_permissions_open = true;
    });
    signed.page.frame();
    signed.page.runtime.settle_all();
    let ui = &signed.page.runtime;
    assert!(
        ui.find(&format!("toolbar-pinned-extension-{NOTES}"))
            .is_some()
    );
    assert!(ui.find("toolbar-pinned-extension-other").is_none());
    let site = crate::site_controls::SiteControlPresentation::from_state(&ui.state);
    assert!(!site.extension_controls);
    let buttons = site.extensions.unwrap();
    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].id, NOTES);
    signed.close();
}

#[test]
fn each_containers_sidebar_returns_with_its_tabs() {
    let mut signed = containers();
    let page = &mut signed.page;
    let state = &mut page.runtime.state;
    let office = state.containers()[1].key();
    state.set_extension_works_in(NOTES, office, true);
    let url = "https://example.org/";
    let ordinary = state.browser.open_tab(url).unwrap();
    state.browser.activate_tab(ordinary);
    page.fake
        .updates
        .send(Update::ExtensionSidebarOpen(ordinary, 1, NOTES.into()))
        .unwrap();
    state.browser.poll();
    let first = state.browser.shown_sidebar().unwrap().page.id();
    state.open_in_container(office.0, office.1, url, &mut Tx::default());
    let work = state.browser.active_tab().unwrap().id();
    assert!(state.browser.shown_sidebar().is_none());
    page.fake
        .updates
        .send(Update::ExtensionSidebarOpen(work, 2, NOTES.into()))
        .unwrap();
    state.browser.poll();
    let second = state.browser.shown_sidebar().unwrap().page.id();
    assert_ne!(first, second);
    for (tab, sidebar) in [(ordinary, first), (work, second)] {
        state.browser.activate_tab(tab);
        assert_eq!(state.browser.shown_sidebar().unwrap().page.id(), sidebar);
    }
    signed.close();
}

#[test]
fn removing_an_extension_on_the_page_forgets_grants_even_when_deletion_is_pending() {
    let mut signed = containers();
    let office = signed.page.runtime.state.containers()[1].key();
    signed.page.runtime.update(move |state, _| {
        state.set_extension_works_in(NOTES, office, true);
        state.set_extension_works_in("other", office, true);
        state.remove_extension(NOTES);
    });
    let (tab, generation, target) = signed
        .page
        .fake
        .commands
        .try_iter()
        .find_map(|command| match command {
            Command::Extensions(tab, generation, target, ExtensionManagement::Remove(id))
                if id == NOTES =>
            {
                Some((tab, generation, target))
            }
            _ => None,
        })
        .expect("remove notes");
    signed.applied();
    let mut removed = extension(NOTES, false);
    removed.removal_pending = true;
    signed
        .page
        .fake
        .updates
        .send(Update::Extensions(
            tab,
            generation,
            target,
            list(vec![removed, extension("other", false)]),
        ))
        .unwrap();
    signed.page.frame();
    assert!(
        signed
            .page
            .runtime
            .state
            .extensions_page
            .list
            .as_ref()
            .unwrap()[0]
            .removal_pending
    );
    let mut left = ExtensionAccess::default();
    left.set("other", ProfileId::DEFAULT, signed.office, true);
    assert_eq!(signed.saved(), left);
    assert_eq!(signed.applied(), [left]);
    signed.close();
}

#[test]
fn removing_an_extension_from_site_controls_forgets_where_it_works() {
    let mut signed = containers();
    let list: Vec<_> = signed
        .page
        .runtime
        .state
        .containers()
        .iter()
        .map(|site| site.key())
        .collect();
    signed.page.runtime.update(move |state, _| {
        for &container in &list[1..] {
            state.set_extension_works_in(NOTES, container, true);
        }
        state.set_extension_works_in("other", list[1], true);
    });
    let answer = Update::Extensions(
        signed.page.tab,
        signed.page.engine.restarts(),
        ExtensionTarget::Removal {
            id: NOTES.into(),
            visit: None,
        },
        super::list(vec![extension("other", true)]),
    );
    signed.page.fake.updates.send(answer).unwrap();
    signed.page.frame();
    let mut left = ExtensionAccess::default();
    left.set("other", ProfileId::DEFAULT, signed.office, true);
    assert_eq!(signed.saved(), left);
    assert_eq!(signed.applied().last(), Some(&left));
    signed.close();
}

#[test]
fn deleting_a_container_forgets_the_extensions_turned_on_there() {
    let mut signed = containers();
    let list: Vec<_> = signed
        .page
        .runtime
        .state
        .containers()
        .iter()
        .map(|site| site.key())
        .collect();
    let (office, work) = (signed.office, signed.work);
    signed.page.runtime.update(move |state, tx| {
        for &container in &list[1..] {
            state.set_extension_works_in(NOTES, container, true);
        }
        state.container_delete = Some((ProfileId::DEFAULT, office));
        state.delete_container(tx);
        assert_eq!(state.profile_error, None);
    });
    let mut left = ExtensionAccess::default();
    left.set(NOTES, work, ContainerId::DEFAULT, true);
    assert_eq!(signed.saved(), left);

    signed.page.runtime.update(move |state, tx| {
        state.container_delete = Some((work, ContainerId::DEFAULT));
        state.delete_container(tx);
        assert_eq!(state.profile_error, None);
    });
    assert_eq!(signed.saved(), ExtensionAccess::default());
    signed.page.frame();
    assert_eq!(signed.page.runtime.state.containers().len(), 1);
    assert_eq!(signed.host.list().unwrap().len(), 1);
    signed.close();
}

#[test]
fn a_new_container_copies_its_profiles_extensions_once() {
    let mut signed = containers();
    let home = ProfileId::DEFAULT;
    signed
        .page
        .fake
        .updates
        .send(Update::ExtensionBindings(
            elaris::ladybird::ExtensionBindings {
                enabled: Some(vec![NOTES.into(), "other".into()]),
                ..Default::default()
            },
        ))
        .unwrap();
    signed.page.frame();
    let work = signed.work;
    signed
        .page
        .runtime
        .state
        .represent_profile(work.raw())
        .unwrap();
    let state = &mut signed.page.runtime.state;
    state.set_extension_works_in(NOTES, (work, ContainerId::DEFAULT), true);
    state.set_extension_works_in("disabled", (work, ContainerId::DEFAULT), true);
    assert!(state.extension_works_in("disabled", (work, ContainerId::DEFAULT)));
    let mut create = |profile, name: &str, copy| {
        state.edit_container(profile, None);
        let editor = state.container_editor.as_mut().unwrap();
        assert!(editor.copy_extensions);
        editor.copy_extensions = copy;
        editor.name = elaris_ui::TextEdit::new(name);
        state.save_container(&mut elaris_ui::Tx::default());
        let lease = signed.host.services(profile).unwrap().lease();
        lease
            .containers()
            .unwrap()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
            .id
    };
    let school = create(work, "School", true);
    let personal = create(home, "Personal", true);
    let empty = create(home, "Empty", false);
    assert!(!state.extension_works_in(NOTES, (home, empty)));
    assert!(state.extension_works_in(NOTES, (work, school)));
    assert!(!state.extension_works_in("other", (work, school)));
    assert!(!state.extension_works_in("disabled", (work, school)));
    assert!(state.extension_works_in(NOTES, (home, personal)));
    assert!(!state.extension_works_in("disabled", (home, personal)));
    assert!(!state.extension_works_in(NOTES, (home, signed.office)));
    state.set_extension_works_in(NOTES, (work, school), false);
    assert!(state.extension_works_in(NOTES, (work, ContainerId::DEFAULT)));
    assert!(!state.extension_works_in(NOTES, (work, school)));
    signed.close();
}

#[test]
fn copying_extensions_waits_for_a_real_snapshot() {
    let mut signed = containers();
    let page = &mut signed.page;
    let profile = ProfileId::DEFAULT;
    page.runtime.state.edit_container(profile, None);
    page.runtime.state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("School");
    for restarting in [false, true] {
        if restarting {
            page.fake
                .updates
                .send(Update::ExtensionBindings(Default::default()))
                .unwrap();
            page.frame();
        }
        page.runtime.update(AppState::save_container);
        assert!(page.runtime.state.container_editor.is_some());
        assert!(page.runtime.state.profile_error.is_some());
        assert_eq!(page.runtime.state.containers_of(profile).unwrap().len(), 1);
    }
    page.fake
        .updates
        .send(Update::ExtensionBindings(
            elaris::ladybird::ExtensionBindings {
                enabled: Some(vec![]),
                ..Default::default()
            },
        ))
        .unwrap();
    page.frame();
    page.runtime.update(AppState::save_container);
    assert!(page.runtime.state.container_editor.is_none());
    assert!(page.runtime.state.profile_error.is_none());
    assert_eq!(page.runtime.state.containers_of(profile).unwrap().len(), 2);
    signed.close();
}

#[test]
fn copying_extensions_waits_for_fresh_bindings_after_removal_in_another_window() {
    let mut signed = containers();
    let page = &mut signed.page;
    let mut other = AppState::new_window();
    other.browser.connect(page.engine.for_browser());
    let bindings = |id: &str| {
        Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
            enabled: Some(vec![id.into()]),
            ..Default::default()
        })
    };
    page.fake.updates.send(bindings(NOTES)).unwrap();
    page.frame();
    let home = ProfileId::DEFAULT;
    other.edit_container(home, None);
    other.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("School");
    page.fake
        .updates
        .send(Update::Extensions(
            page.tab,
            page.engine.restarts(),
            ExtensionTarget::Removal {
                id: NOTES.into(),
                visit: None,
            },
            list(vec![extension("other", true)]),
        ))
        .unwrap();
    page.frame();
    let mut tx = Tx::default();
    other.save_container(&mut tx);
    assert!(other.container_editor.is_some());
    assert!(other.profile_error.is_some());

    page.fake.updates.send(bindings("other")).unwrap();
    page.frame();
    other.save_container(&mut tx);
    assert!(other.container_editor.is_none());
    let school = other
        .containers_of(home)
        .unwrap()
        .iter()
        .find(|c| c.name == "School")
        .unwrap()
        .id;
    assert!(!other.extension_works_in(NOTES, (home, school)));
    assert!(other.extension_works_in("other", (home, school)));
    crate::app::unregister_window(other.window_id);
    signed.close();
}

#[test]
fn copying_extensions_ignores_intermediate_bindings_after_two_removals() {
    let mut signed = containers();
    let page = &mut signed.page;
    for (id, remaining) in [("other", vec![extension(NOTES, true)]), (NOTES, vec![])] {
        page.fake
            .updates
            .send(Update::Extensions(
                page.tab,
                page.engine.restarts(),
                ExtensionTarget::Removal {
                    id: id.into(),
                    visit: None,
                },
                list(remaining),
            ))
            .unwrap();
    }
    let first = Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
        enabled: Some(vec![NOTES.into()]),
        normal: vec!["Alt+Shift+Y".into()],
        ..Default::default()
    });
    let last = Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
        enabled: Some(vec![]),
        ..Default::default()
    });
    let mut answers = Vec::new();
    crate::engine::report_runtime_events(vec![first, last], |update| {
        page.fake.updates.send(update).unwrap();
        page.frame();
        answers.push((
            page.engine.enabled_extensions(),
            page.engine.has_extension_shortcut("Alt+Shift+Y"),
        ));
    });
    assert_eq!(answers, [(None, true), (Some(vec![]), false)]);
    signed.close();
}

#[test]
fn copying_extensions_after_engine_failure_requires_opting_out() {
    let mut signed = containers();
    let page = &mut signed.page;
    let bindings = || {
        Update::ExtensionBindings(elaris::ladybird::ExtensionBindings {
            enabled: Some(vec![NOTES.into()]),
            ..Default::default()
        })
    };
    page.fake.updates.send(bindings()).unwrap();
    page.frame();
    assert_eq!(page.engine.enabled_extensions(), Some(vec![NOTES.into()]));
    let home = ProfileId::DEFAULT;
    page.runtime.state.edit_container(home, None);
    page.runtime.state.container_editor.as_mut().unwrap().name = elaris_ui::TextEdit::new("School");
    page.fake
        .updates
        .send(Update::Failed("stopped".into()))
        .unwrap();
    page.fake.updates.send(bindings()).unwrap();
    assert_eq!(page.engine.enabled_extensions(), None);
    page.frame();
    // A replacement can report before this window has recovered from the failure.
    page.engine.fake_restart();
    page.fake
        .updates
        .send(Update::Restarted(page.engine.restarts()))
        .unwrap();
    page.fake.updates.send(bindings()).unwrap();
    assert_eq!(page.engine.enabled_extensions(), Some(vec![NOTES.into()]));
    let state = &mut page.runtime.state;
    assert_eq!(state.browser.engine_error(), Some("stopped"));
    let mut tx = Tx::default();
    state.save_container(&mut tx);
    assert!(state.profile_error.is_some());
    assert_eq!(state.container_editor.as_ref().unwrap().name.text, "School");
    assert_eq!(state.containers_of(home).unwrap().len(), 1);
    state.container_editor.as_mut().unwrap().copy_extensions = false;
    state.save_container(&mut tx);
    assert!(state.container_editor.is_none());
    assert_eq!(state.containers_of(home).unwrap().len(), 2);
    assert_eq!(signed.saved(), ExtensionAccess::default());
    signed.close();
}
