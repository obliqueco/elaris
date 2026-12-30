// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::time::{Duration, Instant};

use elaris_ui::{AppHandle, Tx, WindowHandle};

use super::{AppState, unregister_window};
use crate::platform::desktop_drag::{DetachTarget, Placement};
use crate::tab::TabId;

const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
const READY_POLL_INTERVAL: Duration = Duration::from_millis(32);

thread_local! {
    static PENDING: RefCell<Option<Detach>> = const { RefCell::new(None) };
}

struct Detach {
    source: u64,
    destination: u64,
    tab: TabId,
    /// The pane slots the released card stands for: a split's row brings the whole split.
    slots: Vec<Option<TabId>>,
    window: WindowHandle,
    app: AppHandle<AppState>,
    deadline: Instant,
    submitted: bool,
    extension: Option<(u64, Box<elaris::ladybird::WindowRequest>)>,
}

pub(crate) fn release(source: &AppState, tab: TabId, grouped: bool, target: DetachTarget) {
    if elaris_ui::is_headless()
        || source.browser.tab(tab).is_none()
        || super::transfer::in_progress()
        || PENDING.with_borrow(Option::is_some)
    {
        return;
    }
    let Some(destination) = source.new_window_for_detach() else {
        return;
    };
    let slots = if grouped {
        super::transfer::card_slots(&source.browser, source.tab_drag.card_members())
    } else {
        vec![Some(tab)]
    };
    begin(source, tab, destination, slots, target.placement, None);
}

pub(super) fn begin(
    source: &AppState,
    tab: TabId,
    mut destination: AppState,
    slots: Vec<Option<TabId>>,
    placement: Option<Placement>,
    extension: Option<(u64, Box<elaris::ladybird::WindowRequest>)>,
) {
    destination.pending_detach = true;
    let key = destination.window_id;
    let (window, app) = crate::queue_browser_window(destination, placement);
    PENDING.replace(Some(Detach {
        source: source.window_id,
        destination: key,
        tab,
        slots,
        window,
        app,
        deadline: Instant::now() + OPEN_TIMEOUT,
        submitted: false,
        extension,
    }));
}

pub(super) fn pending() -> bool {
    PENDING.with_borrow(Option::is_some)
}

pub(super) fn poll(state: &mut AppState, tx: &mut Tx) {
    PENDING.with_borrow_mut(|pending| {
        let Some(detach) = pending
            .as_mut()
            .filter(|detach| detach.source == state.window_id)
        else {
            return;
        };
        if detach.submitted {
            if !super::transfer::in_progress()
                && let Some(detach) = pending.take()
            {
                discard(state, detach);
            }
            return;
        }
        let error = detach.app.window_error().or_else(|| {
            (Instant::now() >= detach.deadline)
                .then(|| "the new window did not become ready".to_owned())
        });
        if let Some(error) = error {
            elaris_core::log::warn!("browser", "could not detach tab: {error}");
            if let Some(detach) = pending.take() {
                discard(state, detach);
            }
            return;
        }
        let (Some(tab), Some(tabs)) = (
            state.browser.tab(detach.tab),
            super::transfer::released_tabs(&state.browser, detach.tab, &detach.slots),
        ) else {
            if let Some(detach) = pending.take() {
                discard(state, detach);
            }
            return;
        };
        if detach.window.is_ready() {
            let section = tab.section();
            if state.request_tab_transfer(tabs, detach.destination, section, 0, None) {
                detach.submitted = true;
                return;
            }
        }
        tx.wake_after(READY_POLL_INTERVAL);
    });
}

pub(super) fn committed(state: &mut AppState, tabs: &[TabId]) {
    if PENDING.with_borrow(|pending| {
        pending.as_ref().is_some_and(|detach| {
            detach.destination == state.window_id && tabs.contains(&detach.tab)
        })
    }) {
        if let Some((id, request)) = PENDING.replace(None).and_then(|detach| detach.extension) {
            state.extension_window.opening = Some((id, request));
        }
        state.pending_detach = false;
    }
}

pub(crate) fn cancel(state: &mut AppState) -> bool {
    cancel_pending(state, false)
}

pub(super) fn closing(state: &mut AppState) {
    cancel_pending(state, true);
}

fn cancel_pending(state: &mut AppState, closing: bool) -> bool {
    let detach = PENDING.with_borrow_mut(|pending| {
        if pending.as_ref().is_some_and(|detach| {
            detach.source == state.window_id || detach.destination == state.window_id
        }) {
            pending.take()
        } else {
            None
        }
    });
    if let Some(detach) = detach {
        if !closing || detach.destination != state.window_id {
            discard(state, detach);
        } else if let Some((id, _)) = detach.extension {
            state.answer_window(id, Err("Window closed before tab transfer"));
        }
        state.cancel_tab_transfer();
        return true;
    }
    false
}

fn discard(state: &AppState, detach: Detach) {
    if let Some((id, _)) = detach.extension {
        state.answer_window(id, Err("Could not transfer tab to new window"));
    }
    // A cancelled destination no longer counts as a browser window during source teardown.
    unregister_window(detach.destination);
    detach.window.close();
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn detach_target(_: &AppState, _: &elaris_ui::Drag) -> Option<DetachTarget> {
    None
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn detach_target(source: &AppState, _drag: &elaris_ui::Drag) -> Option<DetachTarget> {
    let windows = super::WINDOW_REGISTRY.get()?.lock().ok()?;
    let window = windows.get(&source.window_id)?;
    #[cfg(target_os = "linux")]
    return crate::platform::desktop_drag::detach_target(
        window,
        windows.values(),
        _drag,
        source.browser.window_size(),
    );
    #[cfg(target_os = "macos")]
    return crate::platform::desktop_drag::placement(window, windows.values()).map(|placement| {
        DetachTarget {
            placement: Some(placement),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(source: &AppState, card: &[TabId], destination: AppState, deadline: Instant) -> u64 {
        let id = destination.window_id;
        let app = elaris_ui::App::new(crate::app_spec(AppState::new_window, false))
            .init(move || destination);
        let handle = app.handle();
        let window = elaris_ui::open_window(elaris_ui::WindowSpec::from_app(
            format!("detach-test-{id}"),
            app,
        ));
        super::super::register_window(id, window.clone());
        PENDING.replace(Some(Detach {
            source: source.window_id,
            destination: id,
            tab: card[0],
            slots: super::super::transfer::card_slots(&source.browser, card),
            window,
            app: handle,
            deadline,
            submitted: false,
            extension: None,
        }));
        id
    }

    #[test]
    fn native_creation_timeout_preserves_source_and_removes_destination() {
        let _registry = super::super::tests::session_registry_guard();
        let mut source = AppState::new(Some("one.example"));
        let before = source.session_snapshot();
        let tab = source.browser.active_tab().unwrap().id();
        let id = pending(&source, &[tab], AppState::new_window(), Instant::now());
        poll(&mut source, &mut Tx::default());
        assert!(PENDING.with_borrow(Option::is_none));
        assert_eq!(source.session_snapshot(), before);
        assert!(
            !super::super::WINDOW_REGISTRY
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .contains_key(&id)
        );
    }

    #[test]
    fn cancellation_before_readiness_keeps_the_original_tab() {
        let _registry = super::super::tests::session_registry_guard();
        let mut source = AppState::new(Some("one.example"));
        let id = source.browser.active_tab().unwrap().id();
        pending(
            &source,
            &[id],
            AppState::new_window(),
            Instant::now() + OPEN_TIMEOUT,
        );
        poll(&mut source, &mut Tx::default());
        assert!(PENDING.with_borrow(Option::is_some));
        assert!(cancel(&mut source));
        assert!(!cancel(&mut source));
        assert_eq!(source.browser.active_tab().unwrap().id(), id);
    }

    #[test]
    fn a_split_that_shrinks_before_the_window_opens_cancels_the_detach() {
        let _registry = super::super::tests::session_registry_guard();
        let mut source = AppState::new(Some("keep.example"));
        source.browser.set_split_view_limit(3);
        let [a, b, c] = ["a.example", "b.example", "c.example"]
            .map(|url| source.browser.open_tab(url).unwrap());
        source.browser.activate_tab(a);
        source.browser.place_split(b, 1);
        source.browser.place_split(c, 2);
        let id = pending(
            &source,
            &[a, b, c],
            AppState::new_window(),
            Instant::now() + OPEN_TIMEOUT,
        );
        // A config reload lowers the limit after release: c leaves the split.
        source.browser.set_split_view_limit(2);

        poll(&mut source, &mut Tx::default());
        assert!(PENDING.with_borrow(Option::is_none));
        assert!(
            [a, b, c]
                .iter()
                .all(|tab| source.browser.tab(*tab).is_some())
        );
        assert!(
            !super::super::WINDOW_REGISTRY
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .contains_key(&id)
        );
    }
}
