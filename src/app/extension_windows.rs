// SPDX-License-Identifier: GPL-3.0-only

use super::{AppState, native_window};
use crate::engine::{Command, Engine};
use crate::tab::{Tab, TabId, TabSection};
use elaris::ladybird::{WindowAction, WindowReport, WindowRequest};
use elaris_core::context::ProfileId;
use elaris_ui::Tx;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// The windows extensions may address, and whether each is private. A window can stay open
    /// after it stops being one of them.
    static PARTICIPANTS: RefCell<HashMap<u64, bool>> = RefCell::default();
}

pub(super) fn forget(id: u64) {
    PARTICIPANTS.with_borrow_mut(|windows| windows.remove(&id));
}

/// Whether some window can take `request`. One that names no window needs a participant that may
/// open what it asks for, since a private window opens only private ones.
fn routable(request: &WindowRequest) -> bool {
    PARTICIPANTS.with_borrow(|windows| {
        if request.window == 0 {
            windows.values().any(|private| !private || request.private)
        } else {
            windows.contains_key(&request.window)
        }
    })
}

/// What extensions know of this window. They run only in the Default profile, so a window takes
/// part only while it uses that profile, and tabs of other profiles are nameless to them.
#[derive(Default)]
pub(super) struct Window {
    /// The Default profile's handle as of the last poll, which still says that the window is gone
    /// after it stops using that profile.
    engine: Option<Engine>,
    last: Option<WindowReport>,
    pub(super) opening: Option<(u64, Box<WindowRequest>)>,
    removing: Option<u64>,
    /// The request to move a tab to another window, the tab, and whether the move landed.
    moving: Option<(u64, TabId, bool)>,
    resizing: Vec<(u64, Option<u64>)>,
}

/// Whether extensions may know `tab` and change it.
fn known(tab: &Tab) -> bool {
    tab.engine.opened && tab.default_context()
}

impl AppState {
    fn send_to_extensions(&self, command: Command) {
        let engine = self.browser.extension_window_engine();
        if let Some(engine) = engine.or(self.extension_window.engine.as_ref()) {
            engine.application().send(command);
        }
    }

    fn report_window(&mut self, closing: bool, moved: Option<u64>) {
        let tabs = self.browser.shown_tabs();
        let active = self.browser.selection.active();
        let mut report = WindowReport {
            key: self.window_id,
            popup: self.is_mini(),
            focused: !closing && self.browser.window_focused(),
            closing,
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
        let ids = || {
            tabs.iter()
                .take(10_000)
                .map(|tab| if known(tab) { tab.id().raw() } else { 0 })
        };
        report.pinned = tabs.partition_point(|tab| tab.section() != TabSection::Regular);
        report.current = tabs
            .iter()
            .position(|tab| Some(tab.id()) == active && tab.default_context());
        if moved.is_none()
            && let Some(last) = &self.extension_window.last
            && last.bounds == report.bounds
            && last.state == report.state
            && last.focused == report.focused
            && last.closing == closing
            && last.pinned == report.pinned
            && last.current == report.current
            && ids().eq(last.tabs.iter().copied())
        {
            return;
        }
        report.tabs = ids().collect();
        self.extension_window.last = Some(report.clone());
        report.moved = moved;
        self.send_to_extensions(Command::ReportWindow(Box::new(report)));
    }

    pub(super) fn answer_window(&self, id: u64, result: Result<Option<u64>, &'static str>) {
        self.send_to_extensions(Command::WindowRequestDone(id, result));
    }

    pub(super) fn close_extension_window(&mut self) {
        if self
            .extension_window
            .last
            .as_ref()
            .is_some_and(|last| !last.closing)
        {
            self.report_window(true, None);
        }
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

    /// Tells extensions that a window which stopped using the Default profile is gone, and
    /// answers the requests no window can take.
    fn leave_extension_windows(&mut self) {
        forget(self.window_id);
        // This window may hold no Default handle, yet be the only one left to answer.
        if let Some(engine) = self.browser.engine() {
            let engine = engine.for_profile(ProfileId::DEFAULT, None).application();
            while let Some((id, _)) = engine.take_window_request(|request| !routable(request)) {
                engine.send(Command::WindowRequestDone(id, Err("Window not found")));
            }
        }
        if self.extension_window.engine.is_some() {
            self.close_extension_window();
            self.extension_window = Window::default();
        }
    }

    pub(super) fn poll_extension_windows(&mut self, restarted: bool, tx: &mut Tx) -> bool {
        if self.window_was_closed {
            return false;
        }
        if restarted {
            self.extension_window = Window::default();
        }
        let Some(engine) = self.browser.extension_window_engine().cloned() else {
            self.leave_extension_windows();
            return false;
        };
        self.extension_window.engine = Some(engine.clone());
        PARTICIPANTS
            .with_borrow_mut(|windows| windows.insert(self.window_id, self.browser.private));
        if !self.browser.engine_ready() {
            return false;
        }
        self.report_window(false, None);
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
            request.window == self.window_id
                || (request.window == 0 && (!self.browser.private || request.private))
                || !routable(request)
        }) {
            if !routable(&request) {
                self.answer_window(id, Err("Window not found"));
                continue;
            }
            changed = true;
            match request.kind {
                WindowAction::OpenWindow if request.tab.is_some() => {
                    let tab = self.extension_tab(request.tab.unwrap_or_default());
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
                    if self.browser.tabs().iter().any(|tab| !tab.default_context()) =>
                {
                    self.answer_window(id, Err("Window holds tabs of another profile"));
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
                    if let Ok(tab) = self.extension_tab(raw)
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
        let mut window = self
            .empty_window_in(ProfileId::DEFAULT)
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
        if request.urls.is_empty() {
            let url = self
                .browser
                .extension_new_tab_of(ProfileId::DEFAULT)
                .filter(|_| !request.private)
                .unwrap_or_else(|| "about:blank".into());
            window.browser.insert_tab(url, ProfileId::DEFAULT);
        } else {
            for url in &request.urls {
                window.browser.insert_tab(url.clone(), ProfileId::DEFAULT);
            }
        }
        Ok(window)
    }

    fn change_extension_window(&mut self, id: u64, request: &WindowRequest, tx: &mut Tx) {
        let (Some(window), Some(report)) =
            (native_window(self.window_id), &self.extension_window.last)
        else {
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

    fn extension_tab(&self, raw: u64) -> Result<TabId, &'static str> {
        self.browser
            .shown_tabs()
            .iter()
            .find(|tab| known(tab) && tab.id().raw() == raw)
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
                    let id = self.extension_tab(raw)?;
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
            let id = self.extension_tab(request.tab.ok_or("Missing tab")?)?;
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
        (root, state, home, away, fake)
    }

    fn sent(fake: &crate::engine::FakeEngine) -> Vec<Command> {
        fake.commands
            .try_iter()
            .filter(|c| matches!(c, Command::ReportWindow(_) | Command::WindowRequestDone(..)))
            .collect()
    }

    #[test]
    fn extensions_neither_see_nor_change_another_profiles_tab() {
        let (_root, mut state, _, away, fake) = mixed_window();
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
    fn a_popout_asked_for_from_another_profiles_space_opens_in_the_default_profile() {
        let (_root, state, ..) = mixed_window();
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
        let (_root, mut state, home, _, fake) = mixed_window();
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
        let (_root, mut state, home, _, fake) = mixed_window();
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
        source.switch_to_profile(work, &mut tx);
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
