// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use ExtensionManagement::*;
use elaris_core::context::ProfileId;
use elaris_ui::Key;

const CONTINUE: &str = "extension-warning-continue";
const CANCEL: &str = "extension-warning-cancel";

impl Page {
    fn acknowledged(&self) -> bool {
        self.runtime
            .state
            .app_setting(|settings| settings.extension_warning_acknowledged)
    }

    fn stage_request(&mut self, downloading: bool) {
        self.runtime
            .state
            .extensions_page
            .catalog
            .stage_request((self.tab, self.visit), downloading);
    }

    fn stage_package(&mut self) -> std::path::PathBuf {
        self.stage_request(true);
        let path = self.runtime.state.extensions_page.catalog.stage_package();
        self.frame();
        path
    }
}

fn review(request: u64) -> Result<ExtensionList, String> {
    Ok(ExtensionList {
        options_url: None,
        extensions: vec![],
        prompt: Some(ManagedPrompt {
            kind: ManagedPromptKind::Install,
            request,
            message: "Add “Page Notes”?\nVersion 0.9.2".into(),
        }),
    })
}

#[test]
fn first_package_waits_for_explicit_continue_before_review() {
    let mut page = Page::open();
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [List]);
    page.pick(&["notes.xpi", "reader.zip"]);
    let actions = page.sent();
    assert!(
        actions.is_empty(),
        "Sent before explicit Continue: {actions:?}"
    );
    assert!(!page.acknowledged());
    assert!(page.focused(CANCEL));
    assert!(page.runtime.elements().iter().any(|element| {
        element.text.as_deref().is_some_and(|message| {
            message.contains("Firefox extensions")
                && message.contains("Elaris cannot take responsibility")
        })
    }));
    page.press(CONTINUE);
    assert!(page.acknowledged());
    assert_eq!(page.sent(), [Install("notes.xpi".into())]);
    page.answer(review(1));
    assert!(page.sent().is_empty());
    page.runtime
        .state
        .answer_extension_prompt(page.tab, 1, false);
    assert_eq!(page.sent(), [Answer(1, false)]);
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [Install("reader.zip".into())]);
    page.answer(review(2));
    assert!(page.sent().is_empty());
    page.runtime
        .state
        .answer_extension_prompt(page.tab, 2, true);
    assert_eq!(page.sent(), [Answer(2, true)]);
    page.answer(list(vec![extension("reader", true)]));
    page.runtime.state.remove_extension("reader");
    assert_eq!(page.sent(), [Remove("reader".into())]);
    page.answer(list(vec![]));
    page.pick(&["more.xpi"]);
    assert_eq!(page.sent(), [Install("more.xpi".into())]);
}

#[test]
fn cancelling_the_warning_drops_the_whole_batch_and_warns_again() {
    let mut page = Page::open();
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [List]);
    page.pick(&[]);
    assert!(page.runtime.find(CONTINUE).is_none());
    for escape in [false, true] {
        page.pick(&["notes.xpi", "reader.zip"]);
        assert!(page.focused(CANCEL));
        if escape {
            page.key(Key::Escape);
        } else {
            page.press(CANCEL);
        }
        assert!(!page.acknowledged());
        assert!(page.runtime.find(CONTINUE).is_none());
        assert!(page.sent().is_empty());
    }
    page.pick(&["retry.xpi"]);
    page.press(CONTINUE);
    assert_eq!(page.sent(), [Install("retry.xpi".into())]);
}

#[test]
fn catalog_packages_wait_for_the_warning_and_are_released_on_cancel_or_after_review() {
    let mut page = Page::open();
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [List]);
    for escape in [true, false] {
        let path = page.stage_package();
        assert!(path.exists());
        assert!(page.focused(CANCEL));
        if escape {
            page.key(Key::Escape);
        } else {
            page.press(CANCEL);
        }
        assert!(page.sent().is_empty());
        assert!(!path.exists());
        assert!(!page.acknowledged());
    }
    let path = page.stage_package();
    assert!(page.sent().is_empty());
    page.press(CONTINUE);
    assert_eq!(page.sent(), [Install(path.clone())]);
    page.answer(review(3));
    assert!(path.exists());
    assert!(page.sent().is_empty());
    page.runtime
        .state
        .answer_extension_prompt(page.tab, 3, false);
    assert_eq!(page.sent(), [Answer(3, false)]);
    page.answer(list(vec![]));
    assert!(!path.exists());
    page.pick(&["local.zip"]);
    assert_eq!(page.sent(), [Install("local.zip".into())]);
}

#[test]
fn cancelling_a_file_batch_discards_its_pending_catalog_package_but_not_a_search() {
    for downloading in [true, false] {
        let mut page = Page::open();
        page.answer(list(vec![]));
        assert_eq!(page.sent(), [List]);
        page.stage_request(downloading);
        page.pick(&["local.zip"]);
        assert!(page.focused(CANCEL));
        let path = downloading.then(|| page.runtime.state.extensions_page.catalog.stage_package());
        page.runtime
            .update(|state, _| state.answer_extension_warning(page.tab, page.visit, false));
        page.frame();
        assert!(
            page.runtime.find(CONTINUE).is_none(),
            "Discarded download reopened the warning"
        );
        assert_eq!(
            page.runtime.state.extensions_page.catalog.busy(),
            !downloading
        );
        assert!(page.sent().is_empty());
        assert!(!page.acknowledged());
        if let Some(path) = path {
            assert!(!path.exists());
        }
    }
}

#[test]
fn legacy_review_and_notices_drain_before_the_first_package_warning() {
    let mut page = Page::open();
    page.answer(list(vec![extension("legacy", false)]));
    page.runtime.state.review_extension("legacy");
    page.runtime.state.retry_extensions();
    page.pick(&["notes.xpi"]);
    assert_eq!(page.sent(), [List, Review("legacy".into()), List]);
    assert!(page.runtime.find(CONTINUE).is_none());
    page.answer(review(4));
    page.answer(Err("List unavailable".into()));
    assert!(page.runtime.find(CONTINUE).is_none());
    page.runtime
        .state
        .answer_extension_prompt(page.tab, 4, true);
    assert_eq!(page.sent(), [Answer(4, true)]);
    page.answer(list(vec![]));
    assert!(page.runtime.find(CONTINUE).is_none());
    assert!(!page.acknowledged());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 0, false));
    page.frame();
    assert!(page.sent().is_empty());
    page.press(CONTINUE);
    assert_eq!(page.sent(), [Install("notes.xpi".into())]);
}

#[test]
fn a_stale_warning_cannot_continue_or_keep_a_download_alive() {
    for action in ["navigate", "close", "restart", "failure"] {
        let mut page = Page::open();
        page.answer(list(vec![]));
        assert_eq!(page.sent(), [List]);
        let path = page.stage_package();
        assert!(page.focused(CANCEL));
        match action {
            "navigate" => {
                for url in ["elaris://settings", "elaris://extensions"] {
                    let route = elaris_session::internal::InternalRoute::parse(url).unwrap();
                    page.runtime
                        .state
                        .browser
                        .navigate_internal(page.tab, route)
                        .unwrap();
                }
            }
            "close" => page.runtime.state.browser.close_tab(page.tab),
            "restart" => page.engine.fake_restart(),
            _ => page.runtime.state.browser.fail("engine stopped".into()),
        }
        page.runtime
            .state
            .answer_extension_warning(page.tab, page.visit, true);
        page.frame();
        assert!(!path.exists(), "{action}");
        assert!(!page.acknowledged(), "{action}");
        assert!(page.sent().iter().all(|action| matches!(action, List)));
    }
}

#[test]
fn a_hidden_warning_cannot_answer_a_web_permission_or_accept_a_stale_click() {
    use crate::engine::{TabUpdate, ViewCommand};
    use elaris::ladybird::{ExtensionCommand, ExtensionPrompt};
    let mut page = Page::open();
    page.answer(list(vec![]));
    let site = open_website(&mut page);
    page.pick(&["local.zip"]);
    assert!(page.focused(CANCEL));
    page.runtime.state.browser.activate_tab(site);
    page.runtime
        .state
        .answer_extension_warning(page.tab, page.visit, true);
    page.fake
        .updates
        .send(Update::Tab(
            site,
            TabUpdate::ExtensionPrompt(Some(ExtensionPrompt {
                token: 9,
                kind: ExtensionPromptKind::Permission,
                message: "Allow access?".into(),
            })),
        ))
        .unwrap();
    page.frame();
    assert!(page.runtime.find(CONTINUE).is_none());
    assert_eq!(page.sent(), [List]);
    page.key(Key::Escape);
    assert!(page.fake.commands.try_iter().any(|command| matches!(
        command, Command::View(id, ViewCommand::Extension(ExtensionCommand::Answer(9, false))) if id == site
    )));
    page.runtime.state.browser.activate_tab(page.tab);
    page.frame();
    assert!(!page.acknowledged());
    assert!(page.runtime.find(CONTINUE).is_some());
    page.runtime
        .state
        .answer_extension_warning(page.tab, page.visit + 1, true);
    assert!(!page.acknowledged());
    assert_eq!(page.sent(), [List]);
}

#[test]
fn a_default_tab_in_another_space_records_the_warning_for_all_windows() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, host, work) = default_page_in_a_work_space(root.path());
    crate::app::open_extensions(&mut state, &mut Tx::default());
    let mut page = Page::from_state(state);
    let mut other = Page::open();
    page.answer(list(vec![]));
    other.answer(list(vec![]));
    page.pick(&["notes.xpi"]);
    page.press(CONTINUE);
    assert_eq!(page.sent(), [List, Install("notes.xpi".into())]);
    assert!(page.acknowledged());
    assert!(!page.runtime.state.settings.extension_warning_acknowledged);
    other.runtime.state.set_archive_hours(48);
    other.pick(&["other.zip"]);
    assert_eq!(other.sent(), [List, Install("other.zip".into())]);
    for profile in [ProfileId::DEFAULT, work] {
        let services = host.services(profile).unwrap();
        services.storage().flush_on_close().unwrap();
        let loaded = elaris_core::config::load_or_create(&services.paths().config_file).unwrap();
        assert_eq!(
            loaded.settings.extension_warning_acknowledged,
            profile == ProfileId::DEFAULT
        );
    }
    crate::app::unregister_window(page.runtime.state.window_id);
    crate::app::unregister_window(other.runtime.state.window_id);
}

#[test]
fn a_disabled_manager_cannot_pick_or_acknowledge_a_package() {
    for private in [true, false] {
        let mut state = AppState::new(Some("elaris://extensions"));
        state.browser.private = private;
        let (engine, fake) = crate::engine::Engine::fake();
        if private {
            state.browser.connect(engine);
        }
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1080.0, 720.0),
            elaris_ui::Env::default(),
        );
        runtime.poll = Some(crate::app::poll);
        runtime.frame(0.0);
        runtime.update(AppState::choose_extension_to_install);
        assert!(runtime.file_dialog().is_none());
        assert!(runtime.find(CONTINUE).is_none());
        assert!(!runtime.state.settings.extension_warning_acknowledged);
        assert!(
            !fake
                .commands
                .try_iter()
                .any(|command| matches!(command, Command::Extensions(..)))
        );
    }
}
