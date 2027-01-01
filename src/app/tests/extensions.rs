// SPDX-License-Identifier: GPL-3.0-only

mod first_install;
mod management;
mod private;
mod works_in;

use super::*;
use crate::engine::{Command, ExtensionTarget, Update};
use elaris::ladybird::{
    ExtensionList, ExtensionManagement, ExtensionPromptKind, InstalledExtension, ManagedPrompt,
    ManagedPromptKind,
};

fn extension(id: &str, enabled: bool) -> InstalledExtension {
    InstalledExtension {
        id: id.into(),
        name: format!("Extension {id}"),
        version: "1.0".into(),
        enabled,
        copyable: enabled,
        loaded: enabled,
        load_error: None,
        can_review: false,
        update_pending: false,
        removal_pending: false,
        has_options: true,
        private_browsing_allowed: false,
        private_browsing_refused: false,
        permissions: None,
    }
}

fn list(extensions: Vec<InstalledExtension>) -> Result<ExtensionList, String> {
    Ok(ExtensionList {
        options_url: None,
        extensions,
        prompt: None,
    })
}

struct Page {
    runtime: elaris_ui::Runtime<AppState>,
    fake: crate::engine::FakeEngine,
    engine: crate::engine::Engine,
    tab: crate::tab::TabId,
    visit: u64,
    time: f64,
}

impl Page {
    fn open() -> Self {
        Self::from_state(AppState::new(Some("elaris://extensions")))
    }

    fn after_warning() -> Self {
        let mut page = Self::open();
        page.runtime.state.save_app_setting(
            elaris_core::settings::SettingsChange::ExtensionWarningAcknowledged,
            |settings| settings.extension_warning_acknowledged = true,
        );
        page
    }

    fn from_state(mut state: AppState) -> Self {
        let tab = state.browser.active_tab().unwrap().id();
        let (engine, fake) = crate::engine::Engine::fake();
        state.browser.connect(engine.clone());
        let mut runtime = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            elaris_ui::Env::default(),
        );
        runtime.poll = Some(crate::app::poll);
        runtime.frame(0.0);
        let visit = runtime
            .state
            .browser
            .tab(tab)
            .unwrap()
            .extension_review
            .as_ref()
            .unwrap()
            .visit;
        Self {
            runtime,
            fake,
            engine,
            tab,
            visit,
            time: 0.0,
        }
    }

    fn frame(&mut self) {
        self.time += 0.016;
        self.runtime.frame(self.time);
    }

    /// The extension actions the page has sent since the last call.
    fn sent(&self) -> Vec<ExtensionManagement> {
        self.fake
            .commands
            .try_iter()
            .filter_map(|command| match command {
                Command::Extensions(tab, _, _, action) => {
                    assert_eq!(tab, self.tab);
                    Some(action)
                }
                _ => None,
            })
            .collect()
    }

    fn answer(&mut self, result: Result<ExtensionList, String>) {
        self.fake
            .updates
            .send(Update::Extensions(
                self.tab,
                self.engine.restarts(),
                ExtensionTarget::Visit(self.visit),
                result,
            ))
            .unwrap();
        self.frame();
    }

    fn pick(&mut self, paths: &[&str]) {
        self.runtime.update(AppState::choose_extension_to_install);
        assert!(self.runtime.file_dialog_multiple());
        self.runtime
            .resolve_file_dialog_files(Some(paths.iter().copied().map(Into::into).collect()))
            .unwrap();
        self.frame();
    }
}

#[test]
#[ignore = "queries Firefox Add-ons and downloads a public XPI"]
fn live_catalog_download_uses_the_existing_review_queue() {
    use ExtensionManagement::*;
    let mut page = Page::after_warning();
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [List]);
    let wait = |page: &mut Page| {
        let start = std::time::Instant::now();
        while page.runtime.state.extensions_page.catalog.busy() {
            assert!(start.elapsed().as_secs() < 55);
            std::thread::sleep(std::time::Duration::from_millis(30));
            page.frame();
        }
        assert_eq!(page.runtime.state.extensions_page.catalog.error, None);
    };
    page.runtime.state.discover_extensions();
    wait(&mut page);
    assert!(page.runtime.state.extensions_page.catalog.more);
    let start = std::time::Instant::now();
    while page
        .runtime
        .state
        .extensions_page
        .catalog
        .icon("uBlock0@raymondhill.net")
        .is_none()
    {
        assert!(
            start.elapsed().as_secs() < 15,
            "Mozilla’s icon did not load"
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
        page.frame();
    }
    page.frame();
    assert!(
        page.runtime
            .find("extension-art-uBlock0@raymondhill.net")
            .is_some()
    );
    if let Some(path) = std::env::var_os("ELARIS_DISCOVER_SHOT") {
        use elaris_ui::render::{Gpu, Offscreen, Renderer, write_png};
        let gpu = Gpu::headless();
        let mut renderer = Renderer::new(&gpu.device, elaris_ui::render::OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, 1280, 800);
        for _ in 0..40 {
            page.frame();
        }
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut page.runtime);
        write_png(
            std::path::Path::new(&path),
            1280,
            800,
            &target.read(&gpu.device),
        )
        .unwrap();
    }
    page.runtime.state.extensions_page.catalog.input = elaris_ui::TextEdit::new("uBlock Origin");
    page.runtime.state.search_extensions(false);
    wait(&mut page);
    page.runtime
        .state
        .download_extension("uBlock0@raymondhill.net");
    wait(&mut page);
    let commands = page.sent();
    let [Install(path)] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert!(std::fs::read(path).unwrap().starts_with(b"PK"));
    page.answer(Ok(ExtensionList {
        options_url: None,
        extensions: vec![],
        prompt: Some(ManagedPrompt {
            kind: ManagedPromptKind::Install,
            request: 123,
            message: "Add?".into(),
        }),
    }));
    assert!(path.exists());
    assert!(page.sent().is_empty());
    page.runtime
        .state
        .answer_extension_prompt(page.tab, 123, false);
    assert_eq!(page.sent(), [Answer(123, false)]);
    page.answer(list(vec![]));
    assert!(!path.exists());
}

#[test]
fn packages_wait_for_each_decision_and_notice_even_with_a_list_in_flight() {
    use ExtensionManagement::*;
    let mut page = Page::after_warning();
    page.runtime.update(AppState::choose_extension_to_install);
    page.runtime.resolve_file_dialog_files(None).unwrap();
    page.frame();
    page.pick(&["first.xpi", "bad.zip", "last.zip"]);
    assert_eq!(page.sent(), [List]);
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [Install("first.xpi".into())]);
    let prompt = |request| {
        Ok(ExtensionList {
            options_url: None,
            extensions: vec![],
            prompt: Some(ManagedPrompt {
                kind: ManagedPromptKind::Install,
                request,
                message: "Add?".into(),
            }),
        })
    };
    page.answer(prompt(7));
    page.answer(Err("refresh failed".into()));
    assert!(page.sent().is_empty());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, false));
    assert_eq!(page.sent(), [Answer(7, false)]);
    page.answer(list(vec![]));
    assert!(page.sent().is_empty());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 0, false));
    assert_eq!(page.sent(), [Install("bad.zip".into())]);
    page.answer(Err("invalid archive".into()));
    assert!(page.sent().is_empty());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 0, false));
    assert_eq!(page.sent(), [Install("last.zip".into())]);
    page.answer(prompt(9));
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
    assert!(page.sent().is_empty());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 9, true));
    assert_eq!(page.sent(), [Answer(9, true)]);
    page.answer(list(vec![extension("last", true)]));
    assert!(page.sent().is_empty());
}

#[test]
fn leaving_and_returning_cancels_queued_packages_and_declines_late_prompts() {
    use ExtensionManagement::*;
    let mut page = Page::after_warning();
    page.answer(list(vec![]));
    page.pick(&["first.xpi", "second.zip"]);
    assert_eq!(page.sent(), [List, Install("first.xpi".into())]);
    page.runtime.update(AppState::choose_extension_to_install);
    page.runtime.update(|state, _| {
        for url in ["elaris://settings", "elaris://extensions"] {
            state
                .browser
                .navigate_internal(
                    page.tab,
                    elaris_session::internal::InternalRoute::parse(url).unwrap(),
                )
                .unwrap();
        }
    });
    page.runtime
        .resolve_file_dialog_files(Some(vec!["late.zip".into()]))
        .unwrap();
    page.answer(Ok(ExtensionList {
        options_url: None,
        extensions: vec![],
        prompt: Some(ManagedPrompt {
            kind: ManagedPromptKind::Install,
            request: 42,
            message: "Add?".into(),
        }),
    }));
    assert_eq!(page.sent(), [List, Answer(42, false)]);
    page.answer(list(vec![]));
    assert!(page.sent().is_empty());
    assert!(
        page.runtime
            .state
            .browser
            .tab(page.tab)
            .unwrap()
            .extension_prompt
            .is_none()
    );
}

#[test]
fn returning_before_the_initial_list_arrives_requests_a_new_one() {
    let mut page = Page::open();
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    page.runtime.update(|state, _| {
        for url in ["elaris://settings", "elaris://extensions"] {
            state
                .browser
                .navigate_internal(
                    page.tab,
                    elaris_session::internal::InternalRoute::parse(url).unwrap(),
                )
                .unwrap();
        }
    });
    page.answer(list(vec![]));
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    assert!(page.runtime.state.extensions_page.list.is_none());
    page.visit = page
        .runtime
        .state
        .browser
        .tab(page.tab)
        .unwrap()
        .extension_review
        .as_ref()
        .unwrap()
        .visit;
    page.answer(list(vec![extension("new", true)]));
    assert_eq!(
        page.runtime.state.extensions_page.list.as_ref().unwrap()[0].id,
        "new"
    );
}

#[test]
fn a_replacement_registry_never_receives_old_answers_even_before_the_window_polls() {
    for accepted in [true, false] {
        let mut page = pending_install();
        page.engine.fake_restart();
        // The old prompt is still visible until the next UI frame.
        page.runtime
            .update(|state, _| state.answer_extension_prompt(page.tab, 7, accepted));
        page.frame();
        let mut applied = Vec::new();
        crate::engine::drain_for_runtime(&page.fake.commands, page.engine.restarts(), |command| {
            if let Command::Extensions(_, _, _, action) = command {
                applied.push(action);
            }
        });
        assert_eq!(applied, [ExtensionManagement::List]);
    }
}

#[test]
fn a_late_old_registry_prompt_cannot_decline_a_reused_request_number() {
    let mut page = Page::open();
    let _ = page.sent();
    page.engine.fake_restart();
    page.frame();
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    let prompt = || {
        Ok(ExtensionList {
            options_url: None,
            extensions: vec![],
            prompt: Some(ManagedPrompt {
                kind: ManagedPromptKind::Install,
                request: 1,
                message: "Add?".into(),
            }),
        })
    };
    page.fake
        .updates
        .send(Update::Extensions(
            page.tab,
            0,
            ExtensionTarget::Visit(page.visit),
            prompt(),
        ))
        .unwrap();
    page.visit = page
        .runtime
        .state
        .browser
        .tab(page.tab)
        .unwrap()
        .extension_review
        .as_ref()
        .unwrap()
        .visit;
    page.answer(prompt());
    assert!(page.sent().is_empty());
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 1, true));
    assert_eq!(page.sent(), [ExtensionManagement::Answer(1, true)]);
}

#[test]
fn terminal_failure_cancels_review_and_stays_visible_until_reconnect() {
    use ExtensionManagement::*;
    let mut page = Page::after_warning();
    page.answer(list(vec![]));
    page.pick(&["first.zip", "queued.xpi"]);
    assert_eq!(page.sent(), [List, Install("first.zip".into())]);
    page.fake
        .updates
        .send(Update::Failed("engine stopped".into()))
        .unwrap();
    page.frame();
    page.frame();
    assert!(page.sent().is_empty());
    let state = &page.runtime.state;
    assert_eq!(
        state.extensions_page.load_error.as_deref(),
        Some("engine stopped")
    );
    assert!(state.extensions_page.list.is_none());
    assert!(!state.extensions_manageable());
    assert!(
        state
            .browser
            .tab(page.tab)
            .unwrap()
            .extension_review
            .is_none()
    );
    assert!(
        !state
            .browser
            .manage_extensions(page.tab, ExtensionTarget::Visit(page.visit), List)
    );
    assert!(page.sent().is_empty());

    let (engine, fake) = crate::engine::Engine::fake();
    page.runtime
        .update(|state, _| state.browser.connect(engine));
    page.fake = fake;
    page.frame();
    assert_eq!(page.sent(), [List]);
    assert!(page.runtime.state.extensions_page.load_error.is_none());
}

#[test]
fn restart_clears_unanswered_requests_and_prompts_before_the_next_pick() {
    use ExtensionManagement::*;
    for showing_prompt in [false, true] {
        let mut page = Page::after_warning();
        page.answer(list(vec![]));
        page.pick(&["first.zip", "queued.xpi"]);
        assert_eq!(page.sent(), [List, Install("first.zip".into())]);
        if showing_prompt {
            page.answer(Ok(ExtensionList {
                options_url: None,
                extensions: vec![],
                prompt: Some(ManagedPrompt {
                    kind: ManagedPromptKind::Install,
                    request: 7,
                    message: "Add?".into(),
                }),
            }));
        }
        page.engine.fake_restart();
        page.frame();
        assert_eq!(page.sent(), [List]);
        let tab = page.runtime.state.browser.tab(page.tab).unwrap();
        assert!(tab.extension_prompt.is_none());
        page.visit = tab.extension_review.as_ref().unwrap().visit;
        page.runtime
            .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
        page.answer(list(vec![]));
        page.pick(&["fresh.xpi"]);
        assert_eq!(page.sent(), [Install("fresh.xpi".into())]);
    }
}

#[test]
fn legacy_extensions_keep_the_engine_review_decision() {
    let result: ExtensionList = serde_json::from_str(
        r#"{"extensions":[
            {"id":"a","name":"A","version":"1","enabled":true,"loaded":false,
             "load_error":"Review this extension before it can run.","can_review":true},
            {"id":"b","name":"B","version":"1","enabled":true,"loaded":false,
             "load_error":"Invalid signature."}
        ]}"#,
    )
    .unwrap();
    let mut page = Page::open();
    page.answer(Ok(result));
    let entries = page.runtime.state.extensions_page.list.as_ref().unwrap();
    assert!(entries[0].can_review);
    assert!(!entries[1].can_review);
    assert_eq!(entries[1].load_error.as_deref(), Some("Invalid signature."));
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    assert!(page.runtime.find("extension-review-b").is_none());
    let (x, y) = page.runtime.find("extension-review-a").unwrap();
    page.runtime.pointer_down(x, y);
    page.runtime.pointer_up(x, y);
    page.frame();
    assert_eq!(page.sent(), [ExtensionManagement::Review("a".into())]);
}

#[test]
fn installed_switch_sends_one_enable_request_for_the_selected_extension() {
    let mut page = Page::open();
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    page.answer(list(vec![extension("a@x", true), extension("b@x", false)]));
    for _ in 0..20 {
        page.frame();
    }
    let ([x, y, w, h], _) = page
        .runtime
        .presented("page-switch-0-extension-enabled-b@x")
        .unwrap();
    assert_eq!([w, h], [44.0, 20.0]);
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    page.runtime.pointer_move(x, y);
    page.runtime.pointer_down(x, y);
    page.runtime.pointer_up(x, y);
    page.frame();
    assert_eq!(
        page.sent(),
        [ExtensionManagement::SetEnabled("b@x".into(), true)]
    );
}

#[test]
fn the_page_lists_the_extensions_when_it_opens_and_after_each_action() {
    let mut page = Page::open();
    assert_eq!(page.sent(), [ExtensionManagement::List]);
    // The engine has not answered yet, and the page is not shown asking again.
    page.frame();
    assert!(page.sent().is_empty());

    page.answer(list(vec![extension("a@x", true), extension("b@x", false)]));
    let shown = page.runtime.state.extensions_page.list.as_ref().unwrap();
    assert_eq!(shown.len(), 2);

    page.runtime
        .update(|state, _| state.set_extension_enabled("b@x", true));
    page.runtime
        .update(|state, _| state.remove_extension("a@x"));
    page.runtime
        .update(|state, _| state.open_extension_options("a@x"));
    assert_eq!(
        page.sent(),
        [
            ExtensionManagement::SetEnabled("b@x".into(), true),
            ExtensionManagement::Remove("a@x".into()),
            ExtensionManagement::Options("a@x".into()),
        ]
    );
    page.answer(list(vec![extension("b@x", true)]));
    assert_eq!(
        page.runtime
            .state
            .extensions_page
            .list
            .as_ref()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn engine_activation_selects_an_existing_tab() {
    let mut page = Page::open();
    page.runtime.update(|state, _| {
        let other = state.browser.open_tab("https://example.com").unwrap();
        state.activate(other);
    });
    page.frame();
    assert_ne!(
        page.runtime.state.browser.active_tab().unwrap().id(),
        page.tab
    );
    page.fake.updates.send(Update::Activate(page.tab)).unwrap();
    page.frame();
    assert_eq!(
        page.runtime.state.browser.active_tab().unwrap().id(),
        page.tab
    );
}

fn pending_install() -> Page {
    let mut page = Page::open();
    let _ = page.sent();
    page.answer(Ok(ExtensionList {
        options_url: None,
        extensions: vec![],
        prompt: Some(ManagedPrompt {
            kind: ManagedPromptKind::Install,
            request: 7,
            message: "Add “Fixture”?\nVersion 1".into(),
        }),
    }));
    page
}

#[test]
fn an_inactive_install_can_still_be_declined() {
    let mut page = pending_install();
    page.runtime.update(|state, _| {
        let other = state.browser.open_tab("https://example.com").unwrap();
        state.activate(other);
    });
    page.frame();
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, false));
    assert_eq!(page.sent(), [ExtensionManagement::Answer(7, false)]);
}

#[test]
fn navigating_to_the_web_declines_the_install() {
    let mut page = pending_install();
    page.runtime.update(|state, _| {
        state
            .browser
            .navigate(page.tab, "https://example.com")
            .unwrap();
    });
    assert_eq!(page.sent(), [ExtensionManagement::Answer(7, false)]);
    assert!(
        page.runtime
            .state
            .browser
            .tab(page.tab)
            .unwrap()
            .extension_prompt
            .is_none()
    );
}

#[test]
fn opening_another_internal_page_declines_the_install() {
    let mut page = pending_install();
    page.runtime.update(|state, _| {
        let settings = elaris_session::internal::InternalRoute::parse("elaris://settings").unwrap();
        state.browser.navigate_internal(page.tab, settings).unwrap();
    });
    assert_eq!(page.sent(), [ExtensionManagement::Answer(7, false)]);
    assert!(
        page.runtime
            .state
            .browser
            .tab(page.tab)
            .unwrap()
            .extension_prompt
            .is_none()
    );
}

#[test]
fn closing_the_tab_or_window_declines_the_install() {
    for window in [false, true] {
        let mut page = pending_install();
        page.runtime.update(|state, _| {
            if window {
                state.browser.close_window_views();
            } else {
                state.browser.close_tab(page.tab);
            }
        });
        assert_eq!(page.sent(), [ExtensionManagement::Answer(7, false)]);
    }
}

#[test]
fn an_install_is_asked_on_the_page_and_answered_through_the_engine() {
    let mut page = pending_install();
    let asked = page
        .runtime
        .state
        .browser
        .tab(page.tab)
        .unwrap()
        .extension_prompt
        .clone()
        .expect("the install is asked on the extensions tab");
    assert_eq!((asked.kind, asked.token), (ExtensionPromptKind::Install, 7));

    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
    assert_eq!(page.sent(), [ExtensionManagement::Answer(7, true)]);
    let tab = page.runtime.state.browser.tab(page.tab).unwrap();
    assert!(tab.extension_prompt.is_none());

    // A stale answer, or one for a token the page is not asking, does nothing.
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
    assert!(page.sent().is_empty());
}

fn website_extension(id: &str) -> InstalledExtension {
    let mut new = extension(id, true);
    new.permissions = Some(vec![elaris::ladybird::ExtensionPermissions {
        heading: "Websites".into(),
        lines: vec!["Something it can do".into()],
    }]);
    new
}

fn answer_install(
    page: &mut Page,
    before: Vec<InstalledExtension>,
    after: Result<ExtensionList, String>,
) {
    let [action]: [_; 1] = page.sent().try_into().unwrap();
    assert!(matches!(action, ExtensionManagement::Answer(7, _)));
    let (reply, installed) = crate::engine::manage_extensions(action, |action| match action {
        ExtensionManagement::List => list(before.clone()),
        ExtensionManagement::Answer(7, _) => after.clone(),
        _ => unreachable!(),
    });
    if let Some(name) = installed {
        let tabs = page
            .runtime
            .state
            .browser
            .tabs()
            .iter()
            .map(|tab| tab.id())
            .collect();
        page.fake
            .updates
            .send(Update::ExtensionInstalled(
                page.engine.generation(),
                name,
                tabs,
            ))
            .unwrap();
    }
    page.answer(reply);
}

fn install(page: &mut Page, heading: &str) {
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
    let mut new = website_extension("translate@x");
    new.name = "Simple Translate".into();
    new.permissions.as_mut().unwrap()[0].heading = heading.into();
    // A different window already installed this one, unknown to the page.
    let other = website_extension("earlier@x");
    answer_install(page, vec![other.clone()], list(vec![other, new]));
}

fn toasts(page: &Page) -> Vec<(&str, Option<&str>)> {
    let shown = &page.runtime.state.toasts.shown;
    shown
        .iter()
        .map(|shown| (shown.toast.message.as_str(), shown.toast.detail.as_deref()))
        .collect()
}

fn open_background_page(page: &mut Page, url: &str) -> crate::tab::TabId {
    let tab = page.runtime.state.browser.open_tab(url).unwrap();
    page.runtime.state.browser.activate_tab(page.tab);
    page.frame();
    tab
}

fn open_website(page: &mut Page) -> crate::tab::TabId {
    let url = "https://example.com/";
    let tab = open_background_page(page, url);
    page.fake
        .updates
        .send(Update::Tab(
            tab,
            crate::engine::TabUpdate::NavigationCommitted(url.into()),
        ))
        .unwrap();
    page.frame();
    tab
}

#[test]
fn installing_with_a_website_open_suggests_reloading_it() {
    let mut page = pending_install();
    open_website(&mut page);
    install(&mut page, "Websites");
    let expected = [(
        "Simple Translate installed",
        Some("Reload open tabs to use it there"),
    )];
    assert_eq!(toasts(&page), expected);

    // Later lists do not repeat it.
    page.runtime.state.retry_extensions();
    page.answer(list(vec![extension("translate@x", true)]));
    assert_eq!(toasts(&page), expected);
}

#[test]
fn a_commit_before_polling_supersedes_only_earlier_installs_for_that_tab() {
    use crate::engine::TabUpdate;

    let mut page = Page::open();
    let reloaded = open_website(&mut page);
    let unchanged = open_website(&mut page);
    let first_load = open_background_page(&mut page, "https://example.com/");
    let generation = page.engine.generation();
    let send = |update| page.fake.updates.send(update).unwrap();
    let install = |name: &str, tabs| {
        send(Update::ExtensionInstalled(generation, name.into(), tabs));
    };
    install("Reader", vec![reloaded, first_load]);
    install("Translate", vec![reloaded, unchanged]);
    for tab in [reloaded, first_load] {
        send(Update::Tab(
            tab,
            TabUpdate::NavigationCommitted("https://example.com/".into()),
        ));
    }
    install("Later", vec![reloaded]);
    let url = "https://example.com/#section";
    send(Update::Tab(unchanged, TabUpdate::DocumentUrl(url.into())));
    send(Update::Tab(unchanged, TabUpdate::Navigation(url.into())));
    page.frame();
    let messages: Vec<_> = toasts(&page)
        .into_iter()
        .map(|(message, _)| message)
        .collect();
    assert_eq!(messages, ["Translate installed", "Later installed"]);
}

#[test]
fn installing_says_nothing_when_no_open_page_needs_a_reload() {
    let mut page = pending_install();
    install(&mut page, "Websites");
    assert!(toasts(&page).is_empty(), "no website is open");

    let mut page = pending_install();
    open_background_page(&mut page, "elaris://history");
    install(&mut page, "Websites");
    assert!(toasts(&page).is_empty(), "only Elaris pages are open");

    let mut page = pending_install();
    page.runtime
        .state
        .browser
        .restore_tab("https://example.com/", "Example", true)
        .unwrap();
    page.runtime.state.browser.activate_tab(page.tab);
    page.frame();
    install(&mut page, "Websites");
    assert!(toasts(&page).is_empty(), "the website is not loaded");

    let mut page = pending_install();
    open_website(&mut page);
    install(&mut page, "Other");
    assert!(toasts(&page).is_empty(), "it does not run on websites");
}

#[test]
fn an_open_view_without_a_committed_website_needs_no_reload() {
    let mut page = pending_install();
    let tab = open_background_page(&mut page, "https://example.com/");
    assert!(page.runtime.state.browser.tab(tab).unwrap().engine.opened);
    install(&mut page, "Websites");
    assert!(toasts(&page).is_empty());
}

#[test]
fn failed_or_crashed_websites_need_no_reload() {
    use crate::engine::TabUpdate;
    for failure in [
        TabUpdate::LoadError("Offline".into()),
        TabUpdate::Error("View failed".into()),
        TabUpdate::Crashed(Some(elaris::engine_api::Crash {
            url: "https://example.com/".into(),
            out_of_memory: false,
        })),
    ] {
        let mut page = pending_install();
        let tab = open_website(&mut page);
        page.runtime
            .state
            .browser
            .tab_mut(tab)
            .unwrap()
            .update(failure);
        install(&mut page, "Websites");
        assert!(toasts(&page).is_empty());
    }
}

#[test]
fn declining_or_failing_an_install_suggests_no_reload() {
    for accepted in [false, true] {
        let mut page = pending_install();
        open_website(&mut page);
        page.runtime
            .update(|state, _| state.answer_extension_prompt(page.tab, 7, accepted));
        let other = website_extension("other");
        answer_install(&mut page, vec![other.clone()], list(vec![other]));
        assert!(toasts(&page).is_empty());
    }
}

#[test]
fn stale_lists_failures_and_updates_do_not_announce_another_windows_install() {
    let other = website_extension("earlier@x");
    let old = website_extension("translate@x");
    let mut updated = old.clone();
    updated.version = "2.0".into();
    let mut notice = list(vec![other.clone(), old.clone()]).unwrap();
    notice.prompt = Some(ManagedPrompt {
        kind: ManagedPromptKind::Notice,
        request: 0,
        message: "Install failed".into(),
    });
    for reply in [
        Ok(notice),
        Err("Registry unavailable".into()),
        list(vec![other.clone(), updated]),
    ] {
        let mut page = pending_install();
        open_website(&mut page);
        page.runtime
            .update(|state, _| state.answer_extension_prompt(page.tab, 7, true));
        // An unrelated list can arrive while the answer is still pending.
        page.answer(list(vec![other.clone()]));
        answer_install(&mut page, vec![other.clone(), old.clone()], reply);
        assert!(toasts(&page).is_empty());
    }
}

#[test]
fn leaving_the_install_page_keeps_only_the_reload_reminder() {
    for close in [false, true] {
        let mut page = pending_install();
        open_website(&mut page);
        page.runtime.update(|state, _| {
            state.answer_extension_prompt(page.tab, 7, true);
            if close {
                state.browser.close_tab(page.tab);
            } else {
                state
                    .browser
                    .navigate(page.tab, "https://example.org/")
                    .unwrap();
            }
        });
        answer_install(&mut page, vec![], list(vec![website_extension("reader")]));
        assert_eq!(toasts(&page)[0].0, "Extension reader installed");
        assert!(
            page.runtime
                .state
                .extensions_page
                .list
                .as_ref()
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn an_install_reaches_the_window_with_the_website_after_the_manager_polls() {
    let mut manager = pending_install();
    let mut other = AppState::new(Some("https://example.com/"));
    other.browser.connect(manager.engine.clone());
    let website = other.browser.active_tab().unwrap().id();
    other
        .browser
        .tab_mut(website)
        .unwrap()
        .update(crate::engine::TabUpdate::NavigationCommitted(
            "https://example.com/".into(),
        ));
    manager
        .fake
        .updates
        .send(Update::ExtensionInstalled(
            manager.engine.generation(),
            "Reader".into(),
            vec![website],
        ))
        .unwrap();
    manager.frame();
    assert!(toasts(&manager).is_empty());
    let container = manager.engine.owned_by(crate::engine::Owner {
        container: elaris_core::context::ContainerId::from_raw(2).unwrap(),
        ..crate::engine::Owner::DEFAULT
    });
    assert!(
        manager
            .engine
            .in_mode(true)
            .profile_updates(|| |id| id == website, true)
            .is_empty()
    );
    assert!(
        container
            .profile_updates(|| |id| id == website, false)
            .is_empty()
    );
    let mut polled = other.browser.poll();
    other.poll_extensions(&mut polled, &mut elaris_ui::Tx::default());
    assert_eq!(other.toasts.shown[0].toast.message, "Reader installed");
}

#[test]
fn a_notice_is_dismissed_without_asking_the_engine() {
    let mut page = Page::open();
    let _ = page.sent();
    page.answer(Ok(ExtensionList {
        options_url: None,
        extensions: vec![extension("a@x", true)],
        prompt: Some(ManagedPrompt {
            kind: ManagedPromptKind::Notice,
            request: 0,
            message: "Couldn’t install extension\n\nThe package is not valid.".into(),
        }),
    }));
    let tab = page.runtime.state.browser.tab(page.tab).unwrap();
    assert_eq!(
        tab.extension_prompt.as_ref().map(|prompt| prompt.kind),
        Some(ExtensionPromptKind::Notice)
    );
    page.runtime
        .update(|state, _| state.answer_extension_prompt(page.tab, 0, false));
    assert!(page.sent().is_empty());
    assert!(
        page.runtime
            .state
            .browser
            .tab(page.tab)
            .unwrap()
            .extension_prompt
            .is_none()
    );
}

#[test]
fn a_failed_action_is_a_notice_and_a_failed_listing_is_the_page() {
    let mut page = Page::open();
    let _ = page.sent();
    page.answer(Err("could not list".into()));
    assert_eq!(
        page.runtime.state.extensions_page.load_error.as_deref(),
        Some("could not list")
    );
    page.runtime.state.retry_extensions();
    page.answer(list(vec![extension("a@x", true)]));
    assert!(page.runtime.state.extensions_page.load_error.is_none());
    // A website can pin a new extension before the page refreshes its list.
    page.runtime.state.set_address_pin("b@x", "B", true);
    page.runtime.state.set_extension_enabled("a@x", false);
    page.answer(Err("busy".into()));
    assert!(page.runtime.state.is_extension_pinned("b@x"));
    let tab = page.runtime.state.browser.tab(page.tab).unwrap();
    assert!(tab.extension_prompt.as_ref().is_some_and(|prompt| {
        prompt.kind == ExtensionPromptKind::Notice && prompt.message.ends_with("busy")
    }));
    // The list the page already had stays.
    assert!(page.runtime.state.extensions_page.list.is_some());
}

#[test]
fn the_page_says_so_without_an_engine() {
    let mut runtime = elaris_ui::Runtime::new(
        AppState::new(Some("elaris://extensions")),
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    assert!(runtime.state.extensions_page.load_error.is_some());
    assert!(!runtime.state.extensions_manageable());
}

#[test]
fn work_manager_cannot_read_or_change_default_extensions() {
    for cached in [false, true] {
        let mut page = Page::open();
        assert_eq!(page.sent(), [ExtensionManagement::List]);
        if cached {
            page.answer(list(vec![extension("default", true)]));
        }
        let browser = &mut page.runtime.state.browser;
        let work = crate::profiles::other_profile_id();
        browser.add_profile(work, None);
        let id = browser
            .restore_tab_into(
                "elaris://extensions",
                "",
                false,
                crate::tab::TabSection::Regular,
                browser.active_space(),
                work,
            )
            .unwrap();
        browser.activate_tab(id);
        page.tab = id;
        page.frame();
        page.runtime.state.remove_extension("default");
        assert!(page.sent().is_empty());
        assert!(
            !page
                .runtime
                .elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("extension-default"))
        );
    }
}

#[test]
fn private_windows_do_not_manage_extensions() {
    let mut state = AppState::new(Some("elaris://extensions"));
    state.browser.private = true;
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine.in_mode(true));
    let mut runtime = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::default(),
    );
    runtime.poll = Some(crate::app::poll);
    runtime.frame(0.0);
    runtime.state.open_extension_options("example");
    assert_eq!(runtime.state.browser.tabs().len(), 1);
    assert!(
        !fake
            .commands
            .try_iter()
            .any(|command| matches!(command, Command::Extensions(..)))
    );
    assert!(
        runtime
            .state
            .extensions_page
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("regular tab using the original container"))
    );
}

#[test]
fn pinning_an_extension_puts_its_button_on_the_toolbar_and_unpinning_keeps_the_rest() {
    use elaris_core::settings::ToolbarItem;
    let mut state = AppState::new(Some("elaris://extensions"));
    state.extensions_page.list = Some(vec![extension("a", true), extension("b", true)]);
    assert!(!state.settings.toolbar.contains(ToolbarItem::Extensions));

    state.set_extension_pinned("b", true);
    state.set_extension_pinned("a", true);
    state.set_extension_pinned("missing", true);
    let names: Vec<_> = state
        .settings
        .pinned_extensions
        .iter()
        .map(|pin| pin.name.as_str())
        .collect();
    assert_eq!(names, ["Extension b", "Extension a"]);
    assert!(state.settings.toolbar.contains(ToolbarItem::Extensions));

    state.set_extension_pinned("b", false);
    assert!(!state.is_extension_pinned("b"));
    assert!(state.is_extension_pinned("a"));
}

/// A pin made with vertical tabs has no button in horizontal tabs once Extensions is off that bar.
#[test]
fn a_pin_without_a_button_in_this_layout_can_be_pinned_again() {
    use elaris_core::settings::{TabLayout, ToolbarItem};
    let mut state = AppState::new(Some("elaris://extensions"));
    state.extensions_page.list = Some(vec![extension("a", true)]);
    state.set_address_pin("a", "Extension a", true);
    assert!(state.extension_pin_shown("a"));
    state.set_tab_layout(TabLayout::Horizontal);
    state.edit_toolbar(|toolbar| {
        toolbar.remove(ToolbarItem::Extensions, None);
    });
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1280.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    window.frame(0.0);
    window.frame(1.0);
    const PIN: &str = "toolbar-pinned-extension-a";
    let button = |window: &elaris_ui::Runtime<AppState>, label: &str| {
        window
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some(label))
            .map(|element| element.rect)
    };
    assert!(window.presented(PIN).is_none());

    let [x, y, w, h] = button(&window, "Pin to toolbar: Extension a").expect("offers the pin");
    window.pointer_move(x + w / 2.0, y + h / 2.0);
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    window.frame(0.0);
    window.frame(1.0);
    assert!(window.presented(PIN).is_some());
    assert!(button(&window, "Unpin: Extension a").is_some());
    assert_eq!(window.state.pinned_extensions().len(), 1);
}

/// The narrowest toolbar has room for one pin, so it scrolls to the one just added.
#[test]
fn pinning_in_a_crowded_toolbar_shows_the_new_button_and_keeps_the_order() {
    use elaris_core::settings::{TabLayout, ToolbarItem};
    let mut state = AppState::new(Some("elaris://extensions"));
    state.extensions_page.list = Some(vec![extension("a", true), extension("b", true)]);
    state.set_address_pin("a", "Extension a", true);
    state.set_address_pin("b", "Extension b", true);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_compact_tabs(true);
    state.settings.hide_idle_downloads_button = false;
    state.edit_toolbar(|toolbar| {
        use ToolbarItem::*;
        toolbar.start = vec![Back, Forward, Reload];
        toolbar.end = vec![
            NewTab, Spacer, Downloads, Bookmarks, Spacer, Settings, History, Spacer, Spaces,
            Spacer, Menu,
        ];
    });
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (crate::ui::theme::WINDOW_MIN_SIZE.0, 800.0),
        elaris_ui::Env::new(false, 1.0),
    );
    window.frame(0.0);
    window.frame(1.0);
    let label = "Pin to toolbar: Extension b";
    let [x, y, w, h] = window
        .elements()
        .into_iter()
        .find(|element| element.label.as_deref() == Some(label))
        .expect("offers the pin")
        .rect;
    window.pointer_move(x + w / 2.0, y + h / 2.0);
    window.pointer_down(x + w / 2.0, y + h / 2.0);
    window.pointer_up(x + w / 2.0, y + h / 2.0);
    window.frame(0.0);
    window.frame(1.0);

    let [left, _, room, _] = window.presented("horizontal-extension-pins").unwrap().0;
    assert_eq!(room, crate::ui::theme::ICON_BUTTON, "room for one pin");
    let inside = |id: &str| {
        let key = format!("toolbar-pinned-extension-{id}");
        window
            .presented(&key)
            .is_some_and(|([x, _, w, _], _)| x >= left - 0.5 && x + w <= left + room + 0.5)
    };
    assert!(inside("b"));
    assert!(!inside("a"));
    let pins = window.state.pinned_extensions();
    let order: Vec<_> = pins.iter().map(|pin| pin.id.as_str()).collect();
    assert_eq!(order, ["a", "b"]);
}

/// The Extensions menu names the bar that holds the pin.
#[test]
fn the_extensions_menu_unpins_from_where_the_pin_shows() {
    use elaris_core::settings::{AddressBarPosition, TabLayout};
    for (horizontal, address_pin, place) in [
        (false, true, "address bar"),
        (false, false, "toolbar"),
        (true, true, "toolbar"),
    ] {
        crate::profiles::ProfileShared::reset_test_windows();
        let mut state = AppState::new(Some("https://example.com/"));
        state.set_address_bar(AddressBarPosition::Toolbar);
        state.set_toolbar_pin("a", "Extension a", true);
        if address_pin {
            state.set_address_pin("a", "Extension a", true);
        }
        if horizontal {
            state.set_tab_layout(TabLayout::Horizontal);
        } else {
            state.sidebar.collapsed = true;
        }
        let website = state.browser.active_tab().unwrap().id();
        state.browser.tab_mut(website).unwrap().extensions = Some(vec![button(7, "a")]);
        let mut window = elaris_ui::Runtime::new(
            state,
            crate::ui::view,
            (1280.0, 800.0),
            elaris_ui::Env::new(false, 1.0),
        );
        window.frame(0.0);
        window.frame(1.0);
        let [x, y, w, h] = window.presented("manage-extensions").unwrap().0;
        window.pointer_move(x + w / 2.0, y + h / 2.0);
        window.pointer_down(x + w / 2.0, y + h / 2.0);
        window.pointer_up(x + w / 2.0, y + h / 2.0);
        window.frame(0.0);
        window.frame(1.0);
        let label = window
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("extensions-pin-a"))
            .expect("lists the extension")
            .label
            .expect("has a label");
        assert!(
            label.starts_with("Unpin ") && label.ends_with(&format!(" from {place}")),
            "horizontal={horizontal} address_pin={address_pin}: {label}"
        );
    }
}

/// A toolbar pin has its button in the sidebar's row, or in the toolbar a hidden sidebar leaves.
#[test]
fn a_toolbar_pin_shown_with_vertical_tabs_is_unpinned_rather_than_moved() {
    use elaris_core::settings::{AddressBarPosition, ToolbarItem};
    for hidden in [false, true] {
        let mut page = Page::open();
        page.answer(list(vec![extension("a", true)]));
        page.runtime.update(|state, _| {
            state.set_extension_pinned("a", true);
            if hidden {
                state.edit_toolbar(|toolbar| {
                    toolbar.remove(ToolbarItem::Extensions, None);
                });
                state.set_address_bar(AddressBarPosition::Toolbar);
                state.sidebar.collapsed = true;
            }
        });
        for _ in 0..3 {
            page.time += 1.0;
            page.frame();
        }
        assert_eq!(page.runtime.state.collapsed_bar(), hidden);
        assert!(
            page.runtime
                .presented("toolbar-pinned-extension-a")
                .is_some(),
            "hidden={hidden}"
        );
        let [x, y, w, h] = page
            .runtime
            .elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some("Unpin: Extension a"))
            .expect("offers to unpin")
            .rect;
        page.runtime.pointer_move(x + w / 2.0, y + h / 2.0);
        page.runtime.pointer_down(x + w / 2.0, y + h / 2.0);
        page.runtime.pointer_up(x + w / 2.0, y + h / 2.0);
        page.frame();
        assert!(!page.runtime.state.is_extension_pinned("a"));
    }
}

#[test]
fn the_pinned_filter_lists_the_extensions_the_page_offers_to_unpin() {
    use elaris_core::settings::{TabLayout, ToolbarItem};
    let mut page = Page::open();
    page.answer(list(vec![extension("a", true), extension("b", false)]));
    page.runtime.update(|state, _| {
        state.set_extension_pinned("a", true);
        state.set_extension_pinned("b", true);
        state.set_tab_layout(TabLayout::Horizontal);
        state.extensions_page.filter = crate::app::extensions::ExtensionFilter::Pinned;
    });
    let listed = |page: &Page| {
        let elements = page.runtime.elements();
        ["extension-a", "extension-b"].map(|key| {
            elements
                .iter()
                .any(|element| !element.exiting && element.key.as_deref() == Some(key))
        })
    };
    page.frame();
    assert_eq!(listed(&page), [true, true]);

    page.runtime.update(|state, _| {
        state.edit_toolbar(|toolbar| {
            toolbar.remove(ToolbarItem::Extensions, None);
        });
    });
    page.frame();
    assert_eq!(listed(&page), [false, true]);
}

#[test]
fn a_removed_extension_loses_its_pin() {
    let mut state = AppState::new(Some("elaris://extensions"));
    state.extensions_page.list = Some(vec![extension("a", true), extension("b", true)]);
    state.set_extension_pinned("a", true);
    state.set_extension_pinned("b", true);
    state.extensions_page.list = Some(vec![extension("b", true)]);
    state.sync_pinned_extensions();
    assert!(!state.is_extension_pinned("a"));
    assert!(state.is_extension_pinned("b"));
}

/// A window in a space of "Work" with the default profile's page on screen, and the host that keeps
/// both profiles.
fn default_page_in_a_work_space(
    root: &std::path::Path,
) -> (
    AppState,
    std::sync::Arc<crate::profiles::Profiles>,
    elaris_core::context::ProfileId,
) {
    use elaris_core::context::ProfileId;
    let paths = elaris_core::paths::Paths::for_profile_root(root);
    let host = crate::profiles::host(paths).unwrap();
    let work = host.create("Work").unwrap();
    let mut state = AppState::new(None);
    state.represent_profile(work.raw()).unwrap();
    let office = state
        .browser
        .create_space("Office", None, None, work)
        .unwrap();
    state.browser.focus_space(office);
    state.follow_space_profile();
    assert_eq!(state.window_profile(), work);
    let page = state
        .browser
        .restore_tab_into(
            "https://personal.example/",
            "",
            false,
            TabSection::Regular,
            office,
            ProfileId::DEFAULT,
        )
        .unwrap();
    state.browser.activate_tab(page);
    assert!(state.extension_controls_allowed());
    (state, host, work)
}

#[test]
fn pins_are_the_default_profiles_in_a_space_of_another() {
    use elaris_core::context::ProfileId;
    let root = tempfile::tempdir().unwrap();
    let (mut state, host, work) = default_page_in_a_work_space(root.path());
    let pinned = |profile: ProfileId| {
        let services = host.services(profile).unwrap();
        let (settings, _) = services.shared().settings(Default::default());
        settings.pinned_extensions.is_pinned("a")
    };

    state.set_address_pin("a", "Extension a", true);
    assert!(state.is_extension_pinned("a"));
    assert!(pinned(ProfileId::DEFAULT));
    assert!(!pinned(work));
    let site = crate::site_controls::SiteControlPresentation::from_state(&state);
    assert!(site.pins.is_pinned("a"));

    // The engine lists the default profile's extensions, so a removed one loses its pin here too.
    state.extensions_page.list = Some(vec![extension("b", true)]);
    state.sync_pinned_extensions();
    assert!(!state.is_extension_pinned("a"));
    assert!(!pinned(ProfileId::DEFAULT));
    crate::app::unregister_window(state.window_id);
}

#[test]
fn a_popup_opens_from_its_address_pin_in_a_space_of_another_profile() {
    let root = tempfile::tempdir().unwrap();
    let (mut state, _host, _work) = default_page_in_a_work_space(root.path());
    let page = state.browser.active_tab().unwrap().id();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(page).unwrap().extensions = Some(vec![button(7, "a")]);
    state.set_address_pin("a", "Same", true);
    assert!(!state.settings.pinned_extensions.is_pinned("a"));
    state.run_toolbar_extension("a", 7, true);
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1080.0, 720.0),
        elaris_ui::Env::default(),
    );
    window.poll = Some(crate::app::poll);
    fake.updates
        .send(Update::ExtensionPopup(page, 73, "Same".into()))
        .unwrap();
    window.frame(0.0);
    window.frame(1.0);
    assert!(window.state.browser.extension_popup().is_some());
    assert_eq!(window.state.extension_popup_pin(), Some("a"));
    crate::app::unregister_window(window.state.window_id);
}

/// Another window can take a pin away after this one drew it. The button still belongs to the
/// extension it was drawn for, never to the one that took its place.
#[test]
fn a_pin_removed_in_another_window_never_runs_its_neighbour() {
    use elaris::ladybird::ExtensionCommand;
    use elaris_core::context::ProfileId;
    use elaris_core::settings::{Settings, TabLayout};
    let root = tempfile::tempdir().unwrap();
    let (mut state, host, _work) = default_page_in_a_work_space(root.path());
    let page = state.browser.active_tab().unwrap().id();
    let (engine, fake) = crate::engine::Engine::fake();
    state.browser.connect(engine);
    state.browser.tab_mut(page).unwrap().extensions = Some(vec![button(7, "a"), button(8, "b")]);
    state.set_tab_layout(TabLayout::Horizontal);
    state.set_toolbar_pin("a", "Extension a", true);
    state.set_toolbar_pin("b", "Extension b", true);
    let mut window = elaris_ui::Runtime::new(
        state,
        crate::ui::view,
        (1080.0, 720.0),
        elaris_ui::Env::default(),
    );
    window.frame(0.0);
    window.frame(1.0);
    let press = |window: &mut elaris_ui::Runtime<AppState>, id: &str| {
        let key = format!("toolbar-pinned-extension-{id}");
        let [x, y, w, h] = window.presented(&key).unwrap().0;
        window.pointer_move(x + w / 2.0, y + h / 2.0);
        window.pointer_down(x + w / 2.0, y + h / 2.0);
        window.pointer_up(x + w / 2.0, y + h / 2.0);
        // The release only queues the press; the next frame runs its handler.
        window.frame(0.0);
        fake.commands
            .try_iter()
            .filter_map(|command| match command {
                Command::View(_, crate::engine::ViewCommand::Extension(run)) => Some(run),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(press(&mut window, "a"), [ExtensionCommand::Click(7)]);
    window.frame(1.0);

    // No frame runs in between, so the button pressed is still the one drawn for the lost pin.
    let home = host.services(ProfileId::DEFAULT).unwrap();
    let (mut settings, _) = home.shared().settings(Settings::default());
    assert!(settings.pinned_extensions.set_pinned("a", "", false));
    home.shared().publish_settings(&settings);
    assert!(press(&mut window, "a").is_empty());

    window.frame(2.0);
    window.frame(3.0);
    assert!(window.presented("toolbar-pinned-extension-a").is_none());
    assert_eq!(press(&mut window, "b"), [ExtensionCommand::Click(8)]);
    crate::app::unregister_window(window.state.window_id);
}

/// Every render asks for app-wide settings, and the default profile's can hold megabytes of rules.
#[test]
fn app_settings_are_read_in_place_from_a_space_of_another_profile() {
    use elaris_core::context::ProfileId;
    use elaris_core::settings::Settings;
    let root = tempfile::tempdir().unwrap();
    let (state, host, _work) = default_page_in_a_work_space(root.path());
    let read = state.app_setting(std::ptr::from_ref::<Settings>);
    let home = host.services(ProfileId::DEFAULT).unwrap();
    let shared = home.shared().read_settings(std::ptr::from_ref::<Settings>);
    assert_eq!(Some(read), shared);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn managing_extensions_from_a_default_page_opens_its_own_tab_in_a_space_of_another() {
    use elaris_core::context::ProfileId;
    use elaris_session::internal::InternalPage;
    let root = tempfile::tempdir().unwrap();
    let (mut state, _host, work) = default_page_in_a_work_space(root.path());
    let page = state.browser.active_tab().unwrap().id();
    let space = state.browser.active_space();
    let mut tx = Tx::default();
    // The space's own Extensions tab can manage nothing.
    let restricted = state
        .browser
        .open_tab(InternalPage::Extensions.address())
        .unwrap();
    assert_eq!(state.browser.tab(restricted).unwrap().profile(), work);
    state.browser.activate_tab(page);

    crate::app::open_extensions(&mut state, &mut tx);
    let opened = state.browser.active_tab().unwrap();
    assert_eq!(opened.profile(), ProfileId::DEFAULT);
    assert_eq!(opened.space(), space);
    let opened = opened.id();
    let tabs = state.browser.tabs().len();
    state.browser.activate_tab(page);
    crate::app::open_extensions(&mut state, &mut tx);
    assert_eq!(state.browser.active_tab().unwrap().id(), opened);
    assert_eq!(state.browser.tabs().len(), tabs);
    crate::app::unregister_window(state.window_id);
}

#[test]
fn installed_icon_is_available_before_a_website_or_pin_exists() {
    let mut page = Page::open();
    page.answer(list(vec![extension("a@x", true)]));
    page.fake
        .updates
        .send(Update::ExtensionIcon(Some(
            elaris::ladybird::ExtensionButton {
                id: "a@x".into(),
                serial: 42,
                enabled: false,
                name: String::new(),
                icon: Some(elaris::engine_api::Favicon {
                    width: 1,
                    height: 1,
                    rgba: vec![0, 32, 255, 255],
                }),
            },
        )))
        .unwrap();
    page.frame();
    assert!(page.runtime.find("extension-icon-a@x").is_some());
    let state = &page.runtime.state;
    let site = crate::site_controls::SiteControlPresentation::from_state(state);
    let buttons = site.extensions.unwrap();
    assert_eq!(
        buttons[0].icon.as_ref().unwrap().signature(),
        state.pinned_extension_icon("a@x").unwrap().signature()
    );
    page.fake.updates.send(Update::ExtensionIcon(None)).unwrap();
    page.frame();
    assert!(page.runtime.state.pinned_extension_icon("a@x").is_none());
}

#[test]
fn inactive_pin_is_neutral_without_changing_the_live_icon() {
    let mut state = AppState::new(Some("https://example.org/"));
    let website = state.browser.active_tab().unwrap().id();
    let mut action = button(42, "a");
    let rgba = vec![0, 64, 245, 212];
    std::sync::Arc::get_mut(&mut action).unwrap().icon =
        Some(elaris_ui::Pixels::from_rgba(1, 1, rgba.clone()));
    state.browser.tab_mut(website).unwrap().extensions = Some(vec![action]);
    state.set_address_pin("a", "Example", true);
    let settings = state.browser.open_tab("elaris://settings").unwrap();
    state.browser.activate_tab(settings);
    let neutral = state.inactive_extension_icon("a").unwrap().rgba();
    assert_eq!(neutral, [neutral[0], neutral[0], neutral[0], 212]);
    state.browser.activate_tab(website);
    let (_, live) = state.pinned_extension_target("a").unwrap();
    assert_eq!(live.icon.as_ref().unwrap().rgba(), rgba);
}

#[test]
fn details_keep_removal_and_options_out_of_the_collapsed_row() {
    let mut page = Page::open();
    page.answer(list(vec![extension("a", true)]));
    assert!(page.runtime.find("extension-remove-a").is_none());
    assert!(page.runtime.find("extension-options-a").is_none());
    let (x, y) = page.runtime.find("extension-permissions-a").unwrap();
    page.runtime.pointer_move(x, y);
    page.runtime.pointer_down(x, y);
    page.runtime.pointer_up(x, y);
    page.frame();
    assert!(page.runtime.find("extension-permissions-list-a").is_some());
    assert!(page.runtime.find("extension-remove-a").is_some());
    assert!(page.runtime.find("extension-options-a").is_some());
}

#[test]
fn extensions_page_pins_to_the_address_bar_without_adding_a_toolbar_item() {
    use elaris_core::settings::ToolbarItem;
    let mut page = Page::open();
    page.answer(list(vec![extension("a@x", true)]));
    for expected in [true, false] {
        let [x, y, w, h] = page
            .runtime
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("extension-pin-a@x"))
            .unwrap()
            .rect;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        page.runtime.pointer_move(x, y);
        page.runtime.pointer_down(x, y);
        page.runtime.pointer_up(x, y);
        page.frame();
        let settings = &page.runtime.state.settings;
        assert_eq!(settings.pinned_extensions.in_address_bar("a@x"), expected);
        assert_eq!(settings.pinned_extensions.is_pinned("a@x"), expected);
        assert!(!settings.toolbar.contains(ToolbarItem::Extensions));
    }
}

#[test]
fn a_disabled_pinned_extension_can_be_unpinned_from_the_page() {
    let mut page = Page::open();
    page.answer(list(vec![extension("a@x", false)]));
    page.runtime
        .update(|state, _| state.set_extension_pinned("a@x", true));
    page.frame();
    assert!(page.runtime.find("extension-pin-a@x").is_some());
}

fn button(serial: u64, id: &str) -> std::sync::Arc<crate::tab::TabExtensionButton> {
    std::sync::Arc::new(crate::tab::TabExtensionButton {
        serial,
        id: id.into(),
        name: "Same".into(),
        enabled: true,
        icon: None,
    })
}

#[test]
fn a_pinned_button_is_found_by_extension_id_on_the_active_website_tab_only() {
    let mut state = AppState::new(Some("https://example.com/"));
    let website = state.browser.active_tab().unwrap().id();
    let mut twin = extension("b", true);
    twin.name = "Extension a".into();
    state.extensions_page.list = Some(vec![extension("a", true), twin]);
    state.browser.tab_mut(website).unwrap().extensions = Some(vec![button(7, "b"), button(8, "a")]);
    state.set_extension_pinned("a", true);

    // Two extensions share a name; the pin still reaches its own button.
    let target = state.pinned_extension_target("a").expect("a's button");
    assert_eq!((target.0, target.1.serial), (website, 8));

    state.browser.tab_mut(website).unwrap().extensions = Some(vec![button(7, "b")]);
    assert!(state.pinned_extension_target("a").is_none());

    // A background website tab's buttons are not pressed from an Elaris page.
    state.browser.tab_mut(website).unwrap().extensions = Some(vec![button(8, "a")]);
    state.browser.open_tab("elaris://extensions").unwrap();
    let settings_tab = state.browser.tabs().last().unwrap().id();
    state.browser.activate_tab(settings_tab);
    assert!(state.pinned_extension_target("a").is_none());
}

#[test]
fn managing_extensions_never_lands_on_a_containers_page_that_can_manage_nothing() {
    use elaris_core::context::ProfileId;
    use elaris_session::internal::InternalPage;
    let root = tempfile::tempdir().unwrap();
    let (mut state, host, _work) = default_page_in_a_work_space(root.path());
    let page = state.browser.active_tab().unwrap().id();
    let space = state.browser.active_space();
    let mail = host
        .services(ProfileId::DEFAULT)
        .unwrap()
        .lease()
        .create_container("Mail", "blue")
        .unwrap();
    let site = state.browser.site(ProfileId::DEFAULT, mail).unwrap();
    let restricted = state
        .browser
        .restore_tab_into(
            InternalPage::Extensions.address(),
            "",
            false,
            TabSection::Regular,
            space,
            site,
        )
        .unwrap();
    let mut tx = Tx::default();
    let mut opened = Vec::new();
    for _ in 0..2 {
        state.browser.activate_tab(page);
        assert!(state.extension_controls_allowed());
        crate::app::open_extensions(&mut state, &mut tx);
        let tab = state.browser.active_tab().unwrap();
        assert_ne!(tab.id(), restricted);
        assert!(tab.default_context());
        opened.push(tab.id());
    }
    // The eligible page is found behind the other one, not opened again.
    assert_eq!(opened[0], opened[1]);
    crate::app::unregister_window(state.window_id);
}
