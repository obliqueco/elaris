// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, native_window};
use crate::engine::{Command, Engine, Owner};
use crate::tab::{Tab, TabId, TabSection};
use elaris::ladybird::{WindowAction, WindowReport, WindowRequest};
use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_ui::Tx;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Whose extensions a report or request is for: `None` for the ordinary container, private windows
/// included, else the container they were turned on for.
type Container = Option<ContextKey>;

thread_local! {
    /// The windows the extensions of each container may address, and whether each is private. A
    /// window can stay open after it stops being one of them.
    static PARTICIPANTS: RefCell<HashMap<(u64, Container), bool>> = RefCell::default();
}

pub(super) fn forget(id: u64) {
    PARTICIPANTS.with_borrow_mut(|windows| windows.retain(|(window, _), _| *window != id));
}

/// Whether some window can take `request`. One that names no window needs a participant that may
/// open what it asks for, since a private window opens only private ones.
fn routable(request: &WindowRequest) -> bool {
    PARTICIPANTS.with_borrow(|windows| {
        if request.window == 0 {
            windows.iter().any(|((_, container), private)| {
                *container == request.container && (!private || request.private)
            })
        } else {
            windows.contains_key(&(request.window, request.container))
        }
    })
}

/// Each window restored at launch holds a share until its reports are queued or it closes.
/// Keep a router for the last window even if it closes before connecting to the engine.
pub(super) struct Startup {
    router: OnceCell<Engine>,
    restore_on_ready: bool,
}

impl Drop for Startup {
    fn drop(&mut self) {
        if let Some(engine) = self.router.get() {
            engine.set_restoring_windows(false);
        }
    }
}

/// What extensions know of this window. Those of a container take part in it only while it has tabs
/// of that container, or uses the Default profile for the ordinary one, and tabs of any other are
/// nameless to them.
#[derive(Default)]
pub(super) struct Window {
    pub(super) startup: Option<Rc<Startup>>,
    restart_pending: bool,
    /// [`AppState::extension_router`] as of the last poll, which still says that the window is
    /// gone after its own handle is.
    engine: Option<Engine>,
    /// The last report for each container that takes part.
    last: Vec<WindowReport>,
    pub(super) opening: Option<(u64, Box<WindowRequest>)>,
    removing: Option<u64>,
    /// The request to move a tab to another window, the tab, and whether the move landed.
    moving: Option<(u64, TabId, bool)>,
    resizing: Vec<(u64, Option<u64>)>,
}

impl Window {
    pub(super) fn new(at_startup: bool) -> Self {
        Self {
            startup: at_startup.then(|| {
                Rc::new(Startup {
                    router: OnceCell::new(),
                    restore_on_ready: elaris_ui::tooling::headless_run()
                        .is_none_or(|run| run.runs_on_ready()),
                })
            }),
            ..Self::default()
        }
    }
}

fn container(tab: &Tab) -> Container {
    (!tab.default_context()).then(|| ContextKey::Persistent(tab.profile(), tab.container_id()))
}

/// Whether the extensions of `wanted` may know `tab` and change it.
fn known(tab: &Tab, wanted: Container) -> bool {
    tab.engine.opened && container(tab) == wanted
}

impl AppState {
    /// The handle that speaks for this window to extensions of every container, and takes what they
    /// ask. It holds no profile's lease, so it still works after the window stops using one.
    fn extension_router(&self) -> Option<Engine> {
        let engine = self.browser.engine().map(|engine| {
            engine
                .for_profile(ProfileId::DEFAULT, None)
                .owned_by(Owner {
                    private: self.browser.private,
                    ..Owner::DEFAULT
                })
                .application()
        });
        engine.or_else(|| self.extension_window.engine.clone())
    }

    /// The containers whose extensions may know of this window: those of its tabs, and the ordinary
    /// one while the window uses its profile.
    fn extension_containers(&self) -> Vec<Container> {
        let mut containers = Vec::new();
        if self.browser.extension_window_engine().is_some() {
            containers.push(None);
        }
        if self.browser.private || self.browser.engine_error().is_some() {
            return containers;
        }
        let tabs = self
            .browser
            .tabs()
            .iter()
            .filter(|tab| self.browser.extensions_run_in(tab))
            .map(container);
        // Its tab can still be on the way here.
        let opening = self
            .extension_window
            .opening
            .iter()
            .map(|(_, request)| request.container);
        for container in tabs.chain(opening).filter(Option::is_some) {
            if !containers.contains(&container) {
                containers.push(container);
            }
        }
        containers
    }

    /// What a report says of the window itself, whichever container it is for.
    fn describe_window(&self) -> WindowReport {
        let mut report = WindowReport {
            key: self.window_id,
            popup: self.is_mini(),
            focused: self.browser.window_focused(),
            private: self.browser.private,
            ..Default::default()
        };
        if let Some(p) = native_window(self.window_id).and_then(|w| w.placement()) {
            let logical = |value: f64| (value / p.scale).round() as i32;
            report.bounds = [
                logical(p.position.0.into()),
                logical(p.position.1.into()),
                logical(p.content_size.0.into()),
                logical(p.content_size.1.into()),
            ];
            report.state = if p.minimized {
                1
            } else if p.full_screen {
                3
            } else if p.maximized {
                2
            } else {
                0
            };
        }
        report.pinned = self
            .browser
            .shown_tabs()
            .partition_point(|tab| tab.section() != TabSection::Regular);
        report
    }

    /// Tells the extensions of each container what changed in this window: only its own tabs have
    /// IDs, and only one of them can be current. A container with nothing left here, as all are when
    /// the window is `closing`, hears that the window is gone.
    fn report_window(&mut self, closing: bool, moved: Option<u64>) {
        let tabs_changed = self.browser.take_extension_tabs_changed();
        let Some(router) = self.extension_router() else {
            return;
        };
        let send = |report: WindowReport| {
            let engine = match report.container {
                Some(ContextKey::Persistent(profile, container)) => &router
                    .owned_by(Owner {
                        profile,
                        container,
                        private: false,
                    })
                    .application(),
                _ => &router,
            };
            engine.send(Command::ReportWindow(Box::new(report)));
        };
        let mut seen = std::mem::take(&mut self.extension_window.last);
        if !closing {
            let window = self.describe_window();
            let tabs = self.browser.shown_tabs();
            let current = self
                .browser
                .selection
                .active()
                .and_then(|id| self.browser.tab_slot(id));
            for wanted in self.extension_containers() {
                let ids = || {
                    tabs.iter().take(10_000).map(|tab| {
                        if known(tab, wanted) {
                            tab.id().raw()
                        } else {
                            0
                        }
                    })
                };
                let mut report = WindowReport {
                    container: wanted,
                    current: current
                        .filter(|&slot| tabs.get(slot).is_some_and(|tab| container(tab) == wanted)),
                    ..window.clone()
                };
                let last = seen.iter().position(|last| last.container == wanted);
                let mut unchanged = false;
                if let Some(mut last) = last.map(|index| seen.swap_remove(index))
                    && (!tabs_changed || ids().eq(last.tabs.iter().copied()))
                {
                    let tabs = std::mem::take(&mut last.tabs);
                    unchanged = last == report;
                    report.tabs = tabs;
                } else {
                    report.tabs = ids().collect();
                }
                let moved = moved.filter(|id| report.tabs.contains(id));
                if !unchanged || moved.is_some() {
                    send(WindowReport {
                        moved,
                        ..report.clone()
                    });
                }
                self.extension_window.last.push(report);
            }
        }
        for gone in seen {
            send(WindowReport {
                focused: false,
                closing: true,
                ..gone
            });
        }
    }

    pub(super) fn answer_window(&self, id: u64, result: Result<Option<u64>, &'static str>) {
        if let Some(router) = self.extension_router() {
            router.send(Command::WindowRequestDone(id, result));
        }
    }

    fn finish_extension_startup(&mut self, containers: &[Container]) {
        let window = &self.extension_window;
        if !window.restart_pending && window.startup.is_none() {
            return;
        }
        // Frame zero can poll before on_ready creates the other restored windows.
        if !self.restored_windows.is_empty()
            && window.startup.as_ref().is_some_and(|s| s.restore_on_ready)
        {
            return;
        }
        if containers.iter().any(|container| {
            self.startup_waits_for_shields(
                container.map_or(ProfileId::DEFAULT, ContextKey::profile),
            )
        }) {
            return;
        }
        self.finish_extension_window(false);
    }

    fn finish_extension_window(&mut self, closing: bool) {
        let startup = self.extension_window.startup.take();
        let router = self.extension_router();
        #[cfg(feature = "ladybird-bridge")]
        let router = router.or_else(|| self.shields.starting.as_ref().map(Engine::application));
        if let Some(router) = router {
            if let Some(startup) = &startup {
                startup.router.get_or_init(|| {
                    router.set_restoring_windows(true);
                    router.clone()
                });
            }
            if std::mem::take(&mut self.extension_window.restart_pending) || closing {
                router.finish_window_restart(self.window_id, closing);
            }
        }
    }

    pub(super) fn close_extension_window(&mut self) {
        self.end_extension_requests();
        self.finish_extension_window(true);
    }

    fn end_extension_requests(&mut self) {
        self.report_window(true, None);
        if let Some(id) = self.extension_window.removing.take() {
            self.answer_window(id, Ok(None));
        }
        if let Some((id, _)) = self.extension_window.opening.take() {
            self.answer_window(id, Err("Window closed before opening"));
        }
        self.settle_extension_move(true);
        for (id, _) in std::mem::take(&mut self.extension_window.resizing) {
            self.answer_window(id, Err("Window closed during resize"));
        }
    }

    pub(super) fn cancel_extension_close(&mut self) {
        if let Some(id) = self.extension_window.removing.take() {
            self.answer_window(id, Err("Window close cancelled"));
        }
    }

    /// Answers the pending move of a tab to another window once its outcome is known, or at once
    /// when this window is `closing`.
    fn settle_extension_move(&mut self, closing: bool) {
        let undecided = super::transfer::undecided(self.window_id);
        if undecided && !closing {
            return;
        }
        let Some((id, tab, landed)) = self.extension_window.moving.take() else {
            return;
        };
        // A closing window may not have taken note of its committed move yet. A missing tab
        // proves nothing: it may have closed, or reopened in another profile.
        let moved = landed || super::transfer::committed(self.window_id, tab);
        self.answer_window(id, moved.then_some(None).ok_or("Tab transfer failed"));
    }

    /// Notes that `tabs` landed in another window, for the answer to a pending move.
    pub(super) fn extension_move_landed(&mut self, tabs: &[TabId]) {
        if let Some((_, tab, landed)) = &mut self.extension_window.moving {
            *landed |= tabs.contains(tab);
        }
    }

    /// Tells extensions that a window with nothing left for them is gone, and answers the
    /// requests no window can take.
    fn leave_extension_windows(&mut self) {
        forget(self.window_id);
        // This window may be the only one left to answer.
        if let Some(engine) = self.extension_router() {
            while let Some((id, _)) = engine.take_window_request(|request| !routable(request)) {
                engine.send(Command::WindowRequestDone(id, Err("Window not found")));
            }
        }
        if self.extension_window.engine.is_some() {
            self.end_extension_requests();
            self.extension_window.engine = None;
        }
    }

    pub(super) fn poll_extension_windows(&mut self, restarted: bool, tx: &mut Tx) -> bool {
        if self.window_was_closed {
            return false;
        }
        if restarted {
            self.extension_window = Window {
                startup: self.extension_window.startup.take(),
                restart_pending: true,
                ..Window::default()
            };
        }
        let containers = self.extension_containers();
        let Some(engine) = self.extension_router().filter(|_| !containers.is_empty()) else {
            self.leave_extension_windows();
            if self.browser.engine_ready() || self.browser.engine_error().is_some() {
                self.finish_extension_startup(&[]);
            }
            return false;
        };
        self.extension_window.engine = Some(engine.clone());
        forget(self.window_id);
        PARTICIPANTS.with_borrow_mut(|windows| {
            windows.extend(
                containers
                    .iter()
                    .map(|container| ((self.window_id, *container), self.browser.private)),
            );
        });
        if !self.browser.engine_ready() {
            return false;
        }
        self.report_window(false, None);
        self.finish_extension_startup(&containers);
        for (id, key) in std::mem::take(&mut self.extension_window.resizing) {
            self.answer_window(id, Ok(key));
        }
        self.settle_extension_move(false);
        let mut changed = false;
        if let Some((id, request)) = self.extension_window.opening.take() {
            self.change_extension_window(id, &request, tx);
            changed = true;
        }
        while let Some((id, request)) = engine.take_window_request(|request| {
            let ours = request.window == self.window_id
                || (request.window == 0 && (!self.browser.private || request.private));
            (ours && containers.contains(&request.container)) || !routable(request)
        }) {
            if !routable(&request) {
                self.answer_window(id, Err("Window not found"));
                continue;
            }
            changed = true;
            match request.kind {
                WindowAction::RemoveTab => {
                    // Ladybird rechecks the document and reports the close after this acknowledgement.
                    let result = request
                        .tab
                        .ok_or("Missing tab")
                        .and_then(|raw| self.extension_tab(raw, request.container))
                        .and_then(|tab| {
                            if self.browser.private != request.private
                                || super::transfer::involves(self.window_id)
                            {
                                return Err("Tab is no longer in this window");
                            }
                            if self.browser.tabs().len() == 1
                                && self.browser.any_unfinished_downloads()
                            {
                                return Err("Downloads are still active");
                            }
                            if self.browser.tab(tab).is_some_and(|tab| tab.awaiting_close) {
                                return Err("Tab is already closing");
                            }
                            Ok(None)
                        });
                    self.answer_window(id, result);
                }
                WindowAction::OpenWindow if request.tab.is_some() => {
                    let tab =
                        self.extension_tab(request.tab.unwrap_or_default(), request.container);
                    if super::detach::pending()
                        || super::transfer::in_progress()
                        || self.browser.private != request.private
                    {
                        self.answer_window(id, Err("Cannot detach this tab"));
                    } else if let Ok(tab) = tab
                        && let Ok(window) = self.new_extension_window(&request)
                    {
                        super::detach::begin(
                            self,
                            tab,
                            window,
                            vec![Some(tab)],
                            None,
                            Some((id, request)),
                        );
                        tx.wake_after(std::time::Duration::ZERO);
                    } else {
                        self.answer_window(id, Err("Could not create window for tab"));
                    }
                }
                WindowAction::OpenWindow => match self.new_extension_window(&request) {
                    Ok(mut window) => {
                        window.extension_window.opening = Some((id, request));
                        crate::queue_browser_window(window, None);
                    }
                    Err(error) => self.answer_window(id, Err(error)),
                },
                // A tab on its way may come back here, and would close without being asked.
                WindowAction::RemoveWindow if super::transfer::involves(self.window_id) => {
                    self.answer_window(id, Err("A tab is moving to or from this window"));
                }
                // Closing the window would also end pages the extension may not know of.
                WindowAction::RemoveWindow
                    if self
                        .browser
                        .tabs()
                        .iter()
                        .any(|tab| container(tab) != request.container) =>
                {
                    self.answer_window(id, Err("Window holds tabs of another container"));
                }
                WindowAction::RemoveWindow if self.extension_window.removing.is_none() => {
                    self.extension_window.removing = Some(id);
                    self.request_window_unload(false, tx);
                }
                WindowAction::RemoveWindow => self.answer_window(id, Err("Window already closing")),
                WindowAction::ChangeWindow => {
                    self.change_extension_window(id, &request, tx);
                }
                WindowAction::MoveTabs
                    if request.moves.len() == 1 && request.moves[0].1 != self.window_id =>
                {
                    let (raw, destination, index) = request.moves[0];
                    if let Ok(tab) = self.extension_tab(raw, request.container)
                        && self.request_extension_transfer(tab, destination, index)
                    {
                        self.extension_window.moving = Some((id, tab, false));
                    } else {
                        self.answer_window(id, Err("Could not transfer tab"));
                    }
                }
                _ => {
                    let result = self.change_extension_tabs(&request);
                    self.report_window(false, request.moves.last().map(|step| step.0));
                    self.answer_window(id, result.map(|()| None));
                }
            }
        }
        changed
    }

    fn new_extension_window(&self, request: &WindowRequest) -> Result<Self, &'static str> {
        if self.browser.private && !request.private {
            return Err("Cannot open an ordinary window from this private session");
        }
        let (profile, container) = match request.container {
            Some(ContextKey::Persistent(profile, container)) if !request.private => {
                (profile, container)
            }
            Some(_) => return Err("Cannot open a private window from this container"),
            None => (ProfileId::DEFAULT, ContainerId::DEFAULT),
        };
        let mut window = self
            .empty_window_in(profile)
            .ok_or("Could not open a related window")?;
        if request.private && !window.browser.private {
            window.make_private();
        }
        if request.popup {
            window.make_mini();
        }
        if request.tab.is_some() {
            return Ok(window);
        }
        let Some(site) = window.browser.site(profile, container) else {
            super::unregister_window(window.window_id);
            return Err("Could not open this container");
        };
        if request.urls.is_empty() {
            let url = self
                .browser
                .extension_new_tab_in(profile, container)
                .filter(|_| !request.private)
                .unwrap_or_else(|| "about:blank".into());
            window.browser.insert_tab(url, site);
        } else {
            for url in &request.urls {
                window.browser.insert_tab(url.clone(), site.clone());
            }
        }
        Ok(window)
    }

    fn change_extension_window(&mut self, id: u64, request: &WindowRequest, tx: &mut Tx) {
        let (Some(window), Some(report)) = (
            native_window(self.window_id),
            self.extension_window.last.first(),
        ) else {
            self.answer_window(id, Err("Window not found"));
            return;
        };
        let [x, y, width, height] = report.bounds;
        if request.width.is_some() || request.height.is_some() {
            window.resize((
                request.width.unwrap_or(width).max(1) as f32,
                request.height.unwrap_or(height).max(1) as f32,
            ));
        }
        if request.left.is_some() || request.top.is_some() {
            window.set_logical_position((
                request.left.unwrap_or(x).into(),
                request.top.unwrap_or(y).into(),
            ));
        }
        if let Some(state) = request.state
            && state != report.state
        {
            if report.state == 3 || state == 3 {
                tx.set_full_screen(state == 3);
            }
            if state == 1 {
                tx.minimize();
            } else if state == 2 || (state == 0 && report.state == 2) {
                tx.toggle_maximized();
            } else if report.state == 1 {
                window.show();
            }
        }
        if request.focused == Some(true) {
            window.focus();
        }
        if request.attention {
            window.flash(true);
        }
        let key = (request.kind == WindowAction::OpenWindow).then_some(self.window_id);
        self.extension_window.resizing.push((id, key));
        tx.wake_after(std::time::Duration::from_millis(32));
    }

    fn extension_tab(&self, raw: u64, container: Container) -> Result<TabId, &'static str> {
        self.browser
            .shown_tabs()
            .iter()
            .find(|tab| known(tab, container) && tab.id().raw() == raw)
            .map(Tab::id)
            .ok_or("Tab not found")
    }

    fn change_extension_tabs(&mut self, request: &WindowRequest) -> Result<(), &'static str> {
        if request.kind == WindowAction::MoveTabs {
            let moves = request
                .moves
                .iter()
                .map(|&(raw, window, index)| {
                    if window != self.window_id {
                        return Err("Cannot move tabs across windows");
                    }
                    let id = self.extension_tab(raw, request.container)?;
                    let tab = self.browser.tab(id).ok_or("Tab not found")?;
                    let section = tab.section();
                    let range = section.range(self.browser.shown_tabs(), Tab::section);
                    if !range.contains(&index) || tab.folder().is_some() {
                        return Err("Cannot move a tab outside its section or folder");
                    }
                    Ok((id, section, index - range.start))
                })
                .collect::<Result<Vec<_>, _>>()?;
            for (id, section, index) in moves {
                self.browser
                    .move_tab_to(id, section, index)
                    .map_err(|_| "Could not move tab")?;
            }
        } else {
            let id = self.extension_tab(request.tab.ok_or("Missing tab")?, request.container)?;
            if request.kind == WindowAction::ActivateTab {
                self.browser.dismiss_peek();
                self.activate(id);
            } else {
                let section = if request.pinned {
                    TabSection::Pinned
                } else {
                    TabSection::Regular
                };
                let index = if request.pinned {
                    self.browser.section_tabs(section).count()
                } else {
                    0
                };
                self.browser
                    .move_tab_to(id, section, index)
                    .map_err(|_| "Could not change pinned state")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, Update};

    fn request(kind: WindowAction) -> WindowRequest {
        WindowRequest {
            kind,
            session: 0,
            container: None,
            window: 0,
            tab: None,
            moves: vec![],
            pinned: false,
            private: false,
            popup: false,
            urls: vec![],
            focused: None,
            attention: false,
            state: None,
            left: None,
            top: None,
            width: None,
            height: None,
        }
    }

    fn startup_reports(fake: &crate::engine::FakeEngine) -> Vec<Command> {
        fake.commands
            .try_iter()
            .filter(|command| {
                matches!(
                    command,
                    Command::ReportWindow(_) | Command::ExtensionWindowsReady
                )
            })
            .collect()
    }

    #[test]
    fn headless_without_on_ready_keeps_saved_windows_without_waiting_for_them() {
        for failed in [false, true] {
            let mut first = AppState::new(Some("https://first.example"));
            first.restored_windows = vec![first.session_snapshot()];
            Rc::get_mut(first.extension_window.startup.as_mut().unwrap())
                .unwrap()
                .restore_on_ready = false;
            let (engine, fake) = Engine::fake();
            first.browser.connect(engine);
            if failed {
                first.browser.fail("Engine unavailable".into());
            }
            first.poll_extension_windows(false, &mut Tx::default());
            let reports = startup_reports(&fake);
            if failed {
                assert_eq!(reports, [Command::ExtensionWindowsReady]);
            } else {
                assert!(matches!(
                    reports.as_slice(),
                    [Command::ReportWindow(_), Command::ExtensionWindowsReady]
                ));
            }
            assert_eq!(first.restored_windows.len(), 1);
            first.close_extension_window();
            super::super::unregister_window(first.window_id);
        }
    }

    #[test]
    fn startup_queries_wait_for_each_restored_window_but_not_for_page_loads() {
        let (engine, fake) = Engine::fake();
        let mut first = AppState::new(Some("elaris://settings"));
        let mut saved = AppState::new(Some("https://active.example"));
        saved
            .browser
            .restore_tab("later.example", "Later", true)
            .unwrap();
        let mut other = first
            .new_window_from_session(saved.session_snapshot())
            .unwrap();
        let active = other.browser.active_tab().unwrap().id();
        let poll = |window: &mut AppState| {
            let restarted = window.browser.poll().engine_restarted;
            window.poll_extension_windows(restarted, &mut Tx::default());
            fake.commands
                .try_iter()
                .filter(|command| {
                    matches!(
                        command,
                        Command::Open(..)
                            | Command::ReportWindow(_)
                            | Command::ExtensionWindowsReady
                    )
                })
                .collect::<Vec<_>>()
        };
        first.browser.connect(engine.clone());
        assert!(matches!(poll(&mut first).as_slice(), [Command::ReportWindow(r)] if r.tabs == [0]));
        assert!(poll(&mut other).is_empty());
        other.browser.connect(engine);
        assert!(matches!(poll(&mut other).as_slice(),
            [Command::Open(id, ..), Command::ReportWindow(r), Command::ExtensionWindowsReady]
                if *id == active && r.tabs == [active.raw(), 0]));
        assert!(poll(&mut first).is_empty());
        first.close_extension_window();
        other.close_extension_window();
        super::super::unregister_window(other.window_id);
        super::super::unregister_window(first.window_id);
    }

    #[test]
    fn startup_finishes_even_when_no_window_participates_in_extensions() {
        let (_root, _host, mut state, home, _, fake) = mixed_window();
        let personal = state.browser.tab(home).unwrap().space();
        state.browser.close_tab(home);
        state.browser.delete_space(personal);
        state.browser.retire_unused_profiles(|_| false);
        assert!(state.extension_containers().is_empty());
        fake.commands.try_iter().for_each(drop);
        state.poll_extension_windows(false, &mut Tx::default());
        assert_eq!(
            fake.commands.try_iter().collect::<Vec<_>>(),
            [Command::ExtensionWindowsReady]
        );
        state.close_extension_window();
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn startup_waits_for_the_last_restored_window_to_report_or_close() {
        for close in [false, true] {
            let mut first = AppState::new(Some("https://first.example"));
            first.restored_windows = vec![first.session_snapshot()];
            let (engine, fake) = Engine::fake();
            first.browser.connect(engine.clone());
            let mut tx = Tx::default();
            first.poll_extension_windows(false, &mut tx);
            let session = first.take_restored_windows().pop().unwrap();
            let mut second = first.new_window_from_session(session).unwrap();
            second.poll_extension_windows(false, &mut tx);
            first.poll_extension_windows(false, &mut tx);
            first.poll_extension_windows(false, &mut tx);
            let reports = || startup_reports(&fake);
            assert!(
                matches!(reports().as_slice(), [Command::ReportWindow(window)] if window.key == first.window_id)
            );
            if close {
                second.close_extension_window();
                assert_eq!(reports(), [Command::ExtensionWindowsReady]);
            } else {
                second.browser.connect(engine);
                second.poll_extension_windows(false, &mut tx);
                assert!(
                    matches!(reports().as_slice(), [Command::ReportWindow(window), Command::ExtensionWindowsReady] if window.key == second.window_id)
                );
            }
            first.close_extension_window();
            second.close_extension_window();
            assert!(!reports().contains(&Command::ExtensionWindowsReady));
            super::super::unregister_window(first.window_id);
            super::super::unregister_window(second.window_id);
        }
    }

    #[test]
    fn restart_during_restore_waits_for_both_the_new_report_and_the_last_launch_share() {
        for close_first in [false, true] {
            let mut first = AppState::new(Some("https://first.example"));
            let mut second = first
                .new_window_from_session(first.session_snapshot())
                .unwrap();
            let (engine, fake) = Engine::fake();
            first.browser.connect(engine.clone());
            let mut tx = Tx::default();
            first.poll_extension_windows(false, &mut tx);
            assert!(matches!(
                startup_reports(&fake).as_slice(),
                [Command::ReportWindow(_)]
            ));
            engine.fake_restart();
            if close_first {
                // Dropping the last launch share cannot release the new engine.
                second.close_extension_window();
                assert!(startup_reports(&fake).is_empty());
            }
            assert!(first.browser.poll().engine_restarted);
            first.poll_extension_windows(true, &mut tx);
            if !close_first {
                assert!(matches!(
                    startup_reports(&fake).as_slice(),
                    [Command::ReportWindow(_)]
                ));
                // Like start_shared, a late connection starts on the current generation.
                assert!(engine.notice_restart());
                second.browser.connect(engine);
                second.poll_extension_windows(false, &mut tx);
            }
            let last = if close_first {
                first.window_id
            } else {
                second.window_id
            };
            assert!(
                matches!(startup_reports(&fake).as_slice(), [Command::ReportWindow(r), Command::ExtensionWindowsReady] if r.key == last)
            );
            first.close_extension_window();
            second.close_extension_window();
            assert!(!startup_reports(&fake).contains(&Command::ExtensionWindowsReady));
            super::super::unregister_window(first.window_id);
            super::super::unregister_window(second.window_id);
        }
    }

    #[test]
    fn restart_waits_for_every_window_even_before_its_first_poll() {
        for close in [false, true] {
            let mut first = AppState::new(Some("https://first.example"));
            let mut second = first
                .new_window_from_session(first.session_snapshot())
                .unwrap();
            let (engine, fake) = Engine::fake();
            let mut tx = Tx::default();
            for window in [&mut first, &mut second] {
                window.browser.connect(engine.clone());
                window.poll_extension_windows(false, &mut tx);
            }
            let ready = || {
                fake.commands
                    .try_iter()
                    .filter(|command| matches!(command, Command::ExtensionWindowsReady))
                    .count()
            };
            assert_eq!(ready(), 1);
            engine.fake_restart();
            assert!(first.browser.poll().engine_restarted);
            first.poll_extension_windows(true, &mut tx);
            first.poll_extension_windows(false, &mut tx);
            assert_eq!(ready(), 0);
            if close {
                second.close_extension_window();
            } else {
                // The first window's report no longer counts if the engine dies again.
                engine.fake_restart();
                assert!(second.browser.poll().engine_restarted);
                second.poll_extension_windows(true, &mut tx);
                assert_eq!(ready(), 0);
                assert!(first.browser.poll().engine_restarted);
                first.poll_extension_windows(true, &mut tx);
            }
            assert_eq!(ready(), 1);
            first.close_extension_window();
            second.close_extension_window();
            assert_eq!(ready(), 0);
            super::super::unregister_window(first.window_id);
            super::super::unregister_window(second.window_id);
        }
    }

    #[test]
    fn extension_popout_preserves_the_engine_url_and_profile_without_restoring_tabs() {
        let source = AppState::new(Some("https://example.org"));
        let mut request = request(WindowAction::OpenWindow);
        request.popup = true;
        request.urls.push(
            "moz-extension://00000000-0000-4000-8000-000000000001/popout.html#settings".into(),
        );
        let window = source.new_extension_window(&request).unwrap();
        assert!(window.is_mini());
        assert!(std::sync::Arc::ptr_eq(&source.shared, &window.shared));
        assert_eq!(window.browser.tabs().len(), 1);
        assert_eq!(window.browser.active_tab().unwrap().url, request.urls[0]);
        super::super::unregister_window(window.window_id);
    }

    #[test]
    fn extension_window_remove_waits_for_the_page_and_rejects_a_cancelled_close() {
        let mut state = AppState::new(Some("https://example.org"));
        let tab = state.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.tab_mut(tab).unwrap().engine.pending_load = None;
        let mut remove = request(WindowAction::RemoveWindow);
        remove.window = state.window_id;
        fake.updates
            .send(Update::WindowRequest(17, Box::new(remove)))
            .unwrap();
        let mut tx = Tx::default();
        state.browser.poll();
        assert!(state.poll_extension_windows(false, &mut tx));
        let sent = fake.commands.try_iter().collect::<Vec<_>>();
        assert!(sent.contains(&Command::PreflightClose(tab)));
        assert!(
            !sent
                .iter()
                .any(|c| matches!(c, Command::WindowRequestDone(..)))
        );
        fake.updates
            .send(Update::CloseDecision(tab, false))
            .unwrap();
        let polled = state.browser.poll();
        state.poll_tab_close(&polled, &mut tx);
        assert!(
            fake.commands
                .try_iter()
                .any(|c| matches!(c, Command::WindowRequestDone(17, Err(_))))
        );
        assert!(state.browser.tab(tab).is_some());
    }

    fn check_report(state: &mut AppState, fake: &crate::engine::FakeEngine, tabs: &[u64]) {
        state.browser.poll();
        state.report_window(false, None);
        state.report_window(false, None);
        let commands = sent(fake);
        let [Command::ReportWindow(report)] = commands.as_slice() else {
            panic!("{commands:?}");
        };
        assert_eq!(report.current, Some(0));
        assert_eq!(report.tabs, tabs);
    }

    #[test]
    fn a_shared_favourite_stays_current_while_the_reported_tab_list_changes() {
        let mut state = AppState::new(Some("https://shared.example"));
        let shared = state.browser.active_tab().unwrap().id();
        state
            .browser
            .move_tab_to(shared, TabSection::Favourite, 0)
            .unwrap();
        let home = state.browser.active_space();
        let empty = state
            .browser
            .create_space("Empty", None, None, ProfileId::DEFAULT)
            .unwrap();
        let local = state.browser.open_tab("home.example").unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        check_report(&mut state, &fake, &[shared.raw(), local.raw()]);
        state.browser.enter_space(empty);
        assert_eq!(state.browser.tabs()[1].id(), local);
        check_report(&mut state, &fake, &[shared.raw()]);
        state.browser.enter_space(home);
        check_report(&mut state, &fake, &[shared.raw(), local.raw()]);
    }

    #[test]
    fn extension_ids_follow_background_views_without_a_selection_change() {
        let mut state = AppState::new(Some("https://active.example"));
        let active = state.browser.active_tab().unwrap().id();
        let later = state
            .browser
            .restore_tab("later.example", "Later", true)
            .unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let check =
            |state: &mut AppState, second| check_report(state, &fake, &[active.raw(), second]);
        check(&mut state, 0);
        state.browser.activate_tab(later);
        state.browser.activate_tab(active);
        check(&mut state, later.raw());
        let settings = elaris_session::internal::InternalRoute::parse("elaris://settings").unwrap();
        state.browser.navigate_internal(later, settings).unwrap();
        check(&mut state, 0);
        state.browser.navigate(later, "again.example").unwrap();
        check(&mut state, later.raw());
        state.browser.engine().unwrap().fake_restart();
        check(&mut state, 0);
    }

    #[test]
    fn replacing_a_transferred_page_in_another_profile_hides_its_id() {
        let mut source = AppState::new(Some("https://source.example"));
        let mut target = AppState::new(Some("https://target.example"));
        let first = target.browser.active_tab().unwrap().id();
        let moved = source.browser.active_tab().unwrap().id();
        let (engine, fake) = Engine::fake();
        source.browser.connect(engine.clone());
        target.browser.connect(engine);
        check_report(&mut target, &fake, &[first.raw()]);
        source
            .browser
            .hand_over_tab(&mut target.browser, moved, TabSection::Regular, 1)
            .unwrap();
        check_report(&mut target, &fake, &[first.raw(), moved.raw()]);
        let other = crate::profiles::other_profile_id();
        target.browser.add_profile(other, None);
        let space = target.browser.active_space();
        target
            .browser
            .reopen_space_tabs(space, other, &[first, moved])
            .unwrap();
        target.browser.poll();
        target.report_window(false, None);
        let commands = sent(&fake);
        assert!(
            matches!(commands.as_slice(), [Command::ReportWindow(report)]
            if report.current.is_none() && report.tabs == [0, 0])
        );
    }

    #[test]
    fn extension_tab_removal_waits_for_engine_confirmation() {
        let mut state = AppState::new(Some("https://example.org"));
        let tab = state.browser.open_tab("https://example.net").unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        let mut remove = request(WindowAction::RemoveTab);
        remove.window = state.window_id;
        remove.tab = Some(tab.raw());
        fake.updates
            .send(Update::WindowRequest(1, Box::new(remove)))
            .unwrap();
        state.browser.poll();
        assert!(state.poll_extension_windows(false, &mut tx));
        assert!(
            fake.commands
                .try_iter()
                .any(|command| matches!(command, Command::WindowRequestDone(1, Ok(None))))
        );
        assert!(state.browser.tab(tab).is_some());
        fake.updates.send(Update::PopupClosed(tab)).unwrap();
        state.browser.poll();
        assert!(state.browser.tab(tab).is_none());
    }

    #[test]
    fn extension_requests_report_tab_changes_before_answering_once() {
        let mut state = AppState::new(Some("https://example.org"));
        let second = state.browser.open_tab("https://example.net").unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        fake.commands.try_iter().for_each(drop);
        for (id, kind) in [
            (1, WindowAction::ActivateTab),
            (2, WindowAction::MoveTabs),
            (3, WindowAction::SetTabPinned),
        ] {
            let mut request = request(kind);
            request.window = state.window_id;
            request.tab = Some(second.raw());
            request.pinned = true;
            if kind == WindowAction::MoveTabs {
                request.moves.push((second.raw(), state.window_id, 0));
            }
            fake.updates
                .send(Update::WindowRequest(id, Box::new(request)))
                .unwrap();
            state.browser.poll();
            assert!(state.poll_extension_windows(false, &mut tx));
            assert!(!state.poll_extension_windows(false, &mut tx));
            let sent = fake
                .commands
                .try_iter()
                .filter(|c| matches!(c, Command::ReportWindow(_) | Command::WindowRequestDone(..)))
                .collect::<Vec<_>>();
            assert!(
                matches!(sent.as_slice(), [Command::ReportWindow(_), Command::WindowRequestDone(done, Ok(None))] if *done == id),
                "{sent:?}"
            );
        }
        assert_eq!(state.browser.selection.active(), Some(second));
        assert_eq!(state.browser.tabs()[0].id(), second);
        assert_eq!(state.browser.tabs()[0].section(), TabSection::Pinned);
        state.close_extension_window();
        state.close_extension_window();
        assert_eq!(
            fake.commands
                .try_iter()
                .filter(|c| matches!(c, Command::ReportWindow(report) if report.closing))
                .count(),
            1
        );
    }

    /// A window with a tab of the Default profile, and a tab of Work in a space on screen.
    fn mixed_window() -> (
        tempfile::TempDir,
        std::sync::Arc<crate::profiles::Profiles>,
        AppState,
        TabId,
        TabId,
        crate::engine::FakeEngine,
    ) {
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::host(elaris_core::paths::Paths::for_profile_root(root.path()))
            .unwrap();
        let work = host.create("Work").unwrap();
        let mut state = AppState::new(Some("https://home.example"));
        let home = state.browser.active_tab().unwrap().id();
        state.represent_profile(work.raw()).unwrap();
        let space = state
            .browser
            .create_space("Work", None, None, work)
            .unwrap();
        let (engine, fake) = Engine::fake();
        state.browser.connect(engine);
        state.browser.focus_space(space);
        let away = state.browser.open_tab("https://work.example").unwrap();
        assert_eq!(state.browser.tab(away).unwrap().profile(), work);
        // Opening a related window looks up its profile through the process host.
        (root, host, state, home, away, fake)
    }

    fn sent(fake: &crate::engine::FakeEngine) -> Vec<Command> {
        fake.commands
            .try_iter()
            .filter(|c| matches!(c, Command::ReportWindow(_) | Command::WindowRequestDone(..)))
            .collect()
    }

    #[test]
    fn extensions_neither_see_nor_change_another_profiles_tab() {
        let (_root, _host, mut state, _, away, fake) = mixed_window();
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        let [Command::ReportWindow(report)] = commands.as_slice() else {
            panic!("{commands:?}");
        };
        assert!(!report.tabs.contains(&away.raw()));
        assert_eq!(report.current, None);

        // Asked while the Work space is on screen, a request is still answered.
        let mut activate = request(WindowAction::ActivateTab);
        activate.window = state.window_id;
        activate.tab = Some(away.raw());
        let mut remove = request(WindowAction::RemoveWindow);
        remove.window = state.window_id;
        for (id, request) in [(1, activate), (2, remove)] {
            fake.updates
                .send(Update::WindowRequest(id, Box::new(request)))
                .unwrap();
        }
        state.browser.poll();
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(
                commands.as_slice(),
                [
                    Command::WindowRequestDone(1, Err(_)),
                    Command::WindowRequestDone(2, Err(_))
                ]
            ),
            "{commands:?}"
        );
        assert!(state.browser.tab(away).is_some());
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn extensions_of_a_container_see_and_change_only_its_own_tabs() {
        PARTICIPANTS.with_borrow_mut(HashMap::clear);
        let (_root, _host, mut state, home, away, fake) = mixed_window();
        let work = state.browser.tab(away).unwrap().profile();
        let key = Some(ContextKey::Persistent(work, ContainerId::DEFAULT));
        let access = &mut state.browser.extension_access;
        assert!(access.set("notes@example.org", work, ContainerId::DEFAULT, true));
        for id in [home, away] {
            state.browser.tab_mut(id).unwrap().engine.opened = true;
        }
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        let reports: Vec<_> = sent(&fake)
            .into_iter()
            .map(|command| match command {
                Command::ReportWindow(report) => report,
                other => panic!("{other:?}"),
            })
            .collect();
        let of = |container| {
            let mut own = reports
                .iter()
                .filter(|report| report.container == container);
            let report = own.next().unwrap();
            assert!(own.next().is_none());
            report
        };
        assert_eq!(reports.len(), 2);
        let shared = state
            .browser
            .shown_tabs()
            .iter()
            .any(|tab| tab.id() == home);
        assert!(of(key).tabs.contains(&away.raw()));
        assert!(of(key).current.is_some());
        assert!(!of(key).tabs.contains(&home.raw()));
        assert!(!of(None).tabs.contains(&away.raw()));
        assert_eq!(of(None).tabs.contains(&home.raw()), shared);
        assert_eq!(of(None).current, None);

        // Each may name only its own tabs, though both ask of the same window.
        assert_eq!(state.extension_tab(away.raw(), key), Ok(away));
        assert!(state.extension_tab(away.raw(), None).is_err());
        assert!(state.extension_tab(home.raw(), key).is_err());

        // Closing the window would close tabs that the extension may not know of.
        let mut remove = request(WindowAction::RemoveWindow);
        remove.window = state.window_id;
        remove.container = key;
        fake.updates
            .send(Update::WindowRequest(1, Box::new(remove)))
            .unwrap();
        state.browser.poll();
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(commands.as_slice(), [Command::WindowRequestDone(1, Err(_))]),
            "{commands:?}"
        );

        // Turned off again, the window is gone for them and only for them.
        state.browser.extension_access = Default::default();
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(
                commands.as_slice(),
                [Command::ReportWindow(report)] if report.closing && report.container == key
            ),
            "{commands:?}"
        );
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn a_window_opened_for_a_container_uses_that_container() {
        let (_root, _host, state, _, away, _) = mixed_window();
        let work = state.browser.tab(away).unwrap().profile();
        let mut popout = request(WindowAction::OpenWindow);
        popout.container = Some(ContextKey::Persistent(work, ContainerId::DEFAULT));
        popout.urls.push("https://example.org/popout".into());
        let window = state.new_extension_window(&popout).unwrap();
        assert_eq!(window.browser.active_tab().unwrap().profile(), work);
        popout.private = true;
        assert!(state.new_extension_window(&popout).is_err());
        super::super::unregister_window(window.window_id);
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn a_popout_asked_for_from_another_profiles_space_opens_in_the_default_profile() {
        let (_root, _host, state, ..) = mixed_window();
        let mut popout = request(WindowAction::OpenWindow);
        popout.urls.push("https://example.org/popout".into());
        let window = state.new_extension_window(&popout).unwrap();
        assert_eq!(
            window.browser.active_tab().unwrap().profile(),
            ProfileId::DEFAULT
        );
        super::super::unregister_window(window.window_id);
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn a_window_that_stops_using_the_default_profile_closes_for_extensions() {
        let (_root, _host, mut state, home, _, fake) = mixed_window();
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        let personal = state.browser.tab(home).unwrap().space();
        state.browser.close_tab(home);
        state.browser.delete_space(personal);
        state.browser.retire_unused_profiles(|_| false);
        assert!(state.browser.extension_window_engine().is_none());
        sent(&fake);

        let mut focus = request(WindowAction::ChangeWindow);
        focus.window = state.window_id;
        fake.updates
            .send(Update::WindowRequest(5, Box::new(focus)))
            .unwrap();
        state.browser.poll();
        state.poll_extension_windows(false, &mut tx);
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(
                commands.as_slice(),
                [Command::WindowRequestDone(5, Err(_)), Command::ReportWindow(report)]
                    if report.closing
            ),
            "{commands:?}"
        );
        super::super::unregister_window(state.window_id);
    }

    fn ask(fake: &crate::engine::FakeEngine, id: u64, kind: WindowAction, window: u64) {
        let mut request = request(kind);
        request.window = window;
        fake.updates
            .send(Update::WindowRequest(id, Box::new(request)))
            .unwrap();
    }

    #[test]
    fn a_window_that_left_still_answers_late_requests_for_it() {
        PARTICIPANTS.with_borrow_mut(HashMap::clear);
        let (_root, _host, mut state, home, _, fake) = mixed_window();
        let mut tx = Tx::default();
        state.poll_extension_windows(false, &mut tx);
        let personal = state.browser.tab(home).unwrap().space();
        state.browser.close_tab(home);
        state.browser.delete_space(personal);
        state.browser.retire_unused_profiles(|_| false);
        state.poll_extension_windows(false, &mut tx);
        sent(&fake);

        ask(&fake, 6, WindowAction::ChangeWindow, state.window_id);
        state.browser.poll();
        state.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(
                commands.as_slice(),
                [Command::WindowRequestDone(6, Err("Window not found"))]
            ),
            "{commands:?}"
        );
        super::super::unregister_window(state.window_id);
    }

    #[test]
    fn an_ordinary_popout_is_refused_only_when_no_ordinary_window_can_open_it() {
        PARTICIPANTS.with_borrow_mut(HashMap::clear);
        let (engine, fake) = Engine::fake();
        let mut private = AppState::new_private_window();
        private.browser.connect(engine.clone());
        let mut tx = Tx::default();
        private.poll_extension_windows(false, &mut tx);
        sent(&fake);
        ask(&fake, 1, WindowAction::OpenWindow, 0);
        private.browser.poll();
        private.poll_extension_windows(false, &mut tx);
        let commands = sent(&fake);
        assert!(
            matches!(commands.as_slice(), [Command::WindowRequestDone(1, Err(_))]),
            "{commands:?}"
        );

        let mut ordinary = AppState::new(Some("https://example.org"));
        ordinary.browser.connect(engine);
        ordinary.poll_extension_windows(false, &mut tx);
        sent(&fake);
        ask(&fake, 2, WindowAction::OpenWindow, 0);
        private.browser.poll();
        private.poll_extension_windows(false, &mut tx);
        assert!(sent(&fake).is_empty(), "the ordinary window takes it");
        super::super::unregister_window(private.window_id);
        super::super::unregister_window(ordinary.window_id);
    }

    #[test]
    fn a_window_whose_tab_is_on_its_way_refuses_to_be_removed() {
        use super::super::transfer::tests::{request, work_tab_between_default_windows};
        let (_host, _root, _, mut source, mut destination, tab) =
            work_tab_between_default_windows();
        let (engine, fake) = Engine::fake();
        source.browser.connect(engine.clone());
        destination.browser.connect(engine);
        request(&source, &destination, &[tab], 0);
        let mut tx = Tx::default();
        assert!(destination.advance_tab_transfer(&mut tx));
        assert!(source.advance_tab_transfer(&mut tx));
        assert!(source.browser.tab(tab).is_none());

        ask(&fake, 8, WindowAction::RemoveWindow, source.window_id);
        source.browser.poll();
        source.poll_extension_windows(false, &mut tx);
        let commands = fake.commands.try_iter().collect::<Vec<_>>();
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, Command::WindowRequestDone(8, Err(_)))),
            "{commands:?}"
        );
        assert!(
            !commands
                .iter()
                .any(|c| matches!(c, Command::PreflightClose(_)))
        );
        assert!(source.extension_window.removing.is_none());
        assert!(source.cancel_tab_transfer());
        assert!(source.browser.tab(tab).is_some());
        super::super::unregister_window(source.window_id);
        super::super::unregister_window(destination.window_id);
    }

    #[test]
    fn a_committed_move_succeeds_though_it_took_the_last_default_tab() {
        use super::super::transfer::tests::{request, work_tab_between_default_windows};
        let (_host, _root, work, mut source, mut destination, _) =
            work_tab_between_default_windows();
        let (engine, fake) = Engine::fake();
        source.browser.connect(engine.clone());
        destination.browser.connect(engine);
        let last = source.browser.tabs()[0].id();
        assert_eq!(
            source.browser.tab(last).unwrap().profile(),
            ProfileId::DEFAULT
        );
        let space = source.browser.active_space();
        source.browser.set_space_profile(space, work);
        source.follow_space_profile();
        let mut tx = Tx::default();
        source.poll_extension_windows(false, &mut tx);

        request(&source, &destination, &[last], 0);
        source.extension_window.moving = Some((9, last, false));
        assert!(destination.advance_tab_transfer(&mut tx));
        assert!(source.advance_tab_transfer(&mut tx));
        sent(&fake);
        source.poll_extension_windows(false, &mut tx);
        assert!(
            !sent(&fake)
                .iter()
                .any(|c| matches!(c, Command::WindowRequestDone(..))),
            "the move can still fail"
        );
        assert!(destination.advance_tab_transfer(&mut tx));
        assert!(source.advance_tab_transfer(&mut tx));
        assert!(source.browser.extension_window_engine().is_none());

        source.poll_extension_windows(false, &mut tx);
        let answers = sent(&fake)
            .into_iter()
            .filter(|c| matches!(c, Command::WindowRequestDone(..)))
            .collect::<Vec<_>>();
        assert!(
            matches!(
                answers.as_slice(),
                [Command::WindowRequestDone(9, Ok(None))]
            ),
            "{answers:?}"
        );
        super::super::unregister_window(source.window_id);
        super::super::unregister_window(destination.window_id);
    }

    #[test]
    fn a_move_cancelled_by_a_profile_change_fails_though_its_tab_is_gone() {
        use super::super::transfer::{
            in_progress,
            tests::{request, work_tab_between_default_windows},
        };
        let (_host, _root, work, mut source, mut destination, _) =
            work_tab_between_default_windows();
        let (engine, fake) = Engine::fake();
        source.browser.connect(engine.clone());
        destination.browser.connect(engine);
        let tab = source.browser.tabs()[0].id();
        let mut tx = Tx::default();
        source.poll_extension_windows(false, &mut tx);

        request(&source, &destination, &[tab], 0);
        source.extension_window.moving = Some((9, tab, false));
        assert!(destination.advance_tab_transfer(&mut tx));
        source.open_space_editor(Some(source.browser.active_space()), &mut tx);
        source.pick_space_profile(Some(work));
        source.save_space_editor(&mut tx);
        source.answer_space_reload(true, &mut tx);
        assert!(source.browser.tab(tab).is_none(), "reopened as a new tab");
        assert!(source.advance_tab_transfer(&mut tx));
        assert!(!in_progress());
        assert!(destination.browser.tab(tab).is_none());

        sent(&fake);
        source.poll_extension_windows(false, &mut tx);
        let answers = sent(&fake)
            .into_iter()
            .filter(|c| matches!(c, Command::WindowRequestDone(..)))
            .collect::<Vec<_>>();
        assert!(
            matches!(answers.as_slice(), [Command::WindowRequestDone(9, Err(_))]),
            "{answers:?}"
        );
        super::super::unregister_window(source.window_id);
        super::super::unregister_window(destination.window_id);
    }
}
