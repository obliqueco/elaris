// SPDX-License-Identifier: GPL-3.0-only

//! The process-wide registry of Rune windows, their handles, privacy and profiles.

use super::AppState;
use super::extension_windows;
use super::is_mini_window;
use super::mini;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

pub(super) static WINDOW_REGISTRY: OnceLock<Mutex<HashMap<u64, elaris_ui::WindowHandle>>> =
    OnceLock::new();

thread_local! {
    static APP_HANDLES: RefCell<HashMap<u64, elaris_ui::AppHandle<AppState>>> = RefCell::new(HashMap::new());
}

pub(crate) struct PerformanceSource {
    pub(crate) browser_window_id: u64,
    pub(crate) enabled: bool,
    pub(crate) paused: bool,
    pub(crate) recording: bool,
    pub(crate) snapshot: Option<elaris_ui::performance::PerformanceSnapshot>,
}

pub(crate) fn register_app_handle(id: u64, handle: elaris_ui::AppHandle<AppState>) {
    let revision = option_env!("ELARIS_COMMIT").filter(|revision| !revision.is_empty());
    if let Some(revision) = revision {
        handle.performance().set_build_revision(revision);
    }
    super::quit::cancel();
    APP_HANDLES.with(|handles| {
        handles.borrow_mut().insert(id, handle);
    });
}

pub(super) fn app_handles() -> HashMap<u64, elaris_ui::AppHandle<AppState>> {
    APP_HANDLES.with_borrow(Clone::clone)
}

/// Rune sends a launch to the oldest listener, which can be a mini or private window.
#[cfg(target_os = "linux")]
fn ordinary_window_id() -> Option<u64> {
    APP_HANDLES.with_borrow(|handles| {
        handles
            .keys()
            .copied()
            .filter(|&id| !is_mini_window(id) && !is_private_window(id))
            .min()
    })
}

#[cfg(target_os = "linux")]
pub(super) fn ordinary_handle() -> Option<elaris_ui::AppHandle<AppState>> {
    let id = ordinary_window_id()?;
    APP_HANDLES.with_borrow(|handles| handles.get(&id).cloned())
}

#[cfg(target_os = "linux")]
pub(super) fn ordinary_native_window() -> Option<elaris_ui::WindowHandle> {
    native_window(ordinary_window_id()?)
}

pub(crate) fn with_performance_recorder<R>(
    id: u64,
    f: impl FnOnce(&elaris_ui::performance::PerformanceRecorder) -> R,
) -> Option<R> {
    APP_HANDLES.with(|handles| {
        handles
            .borrow()
            .get(&id)
            .map(|handle| f(handle.performance()))
    })
}

pub(crate) fn performance_sources(
    selected_window_id: Option<u64>,
    known_revision: Option<u64>,
) -> Vec<PerformanceSource> {
    APP_HANDLES.with(|handles| {
        let mut sources = handles
            .borrow()
            .iter()
            .map(|(&browser_window_id, handle)| {
                let recorder = handle.performance();
                PerformanceSource {
                    browser_window_id,
                    enabled: recorder.is_enabled(),
                    paused: recorder.is_paused(),
                    recording: recorder.is_recording(),
                    snapshot: (selected_window_id == Some(browser_window_id))
                        .then(|| match known_revision {
                            Some(revision) => recorder.snapshot_if_changed(revision),
                            None => Some(recorder.snapshot()),
                        })
                        .flatten(),
                }
            })
            .collect::<Vec<_>>();
        sources.sort_by_key(|source| source.browser_window_id);
        sources
    })
}

pub(crate) fn native_window(id: u64) -> Option<elaris_ui::WindowHandle> {
    WINDOW_REGISTRY.get()?.lock().ok()?.get(&id).cloned()
}

pub(crate) fn register_window(id: u64, handle: elaris_ui::WindowHandle) {
    WINDOW_REGISTRY
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .expect("window registry poisoned")
        .insert(id, handle);
}

/// The profile each window has selected: the one its settings and storage come from. It changes
/// when another space comes on screen with a different default profile.
static WINDOW_PROFILES: OnceLock<Mutex<HashMap<u64, elaris_core::context::ProfileId>>> =
    OnceLock::new();

pub(super) fn note_window_profile(id: u64, profile: elaris_core::context::ProfileId) {
    WINDOW_PROFILES
        .get_or_init(Default::default)
        .lock()
        .expect("window profile registry poisoned")
        .insert(id, profile);
}

/// How many ordinary windows of `profile`, or of any profile, are open: not private, not mini, and
/// showing a native window.
fn ordinary_windows(profile: Option<elaris_core::context::ProfileId>) -> usize {
    let (Some(windows), Some(owners)) = (WINDOW_REGISTRY.get(), WINDOW_PROFILES.get()) else {
        return 0;
    };
    let owners = owners.lock().expect("window profile registry poisoned");
    let windows = windows.lock().expect("window registry poisoned");
    windows
        .keys()
        .filter(|&&id| {
            owners
                .get(&id)
                .is_some_and(|owner| profile.is_none_or(|profile| *owner == profile))
                && !is_mini_window(id)
                && !is_private_window(id)
        })
        .count()
}

/// How many ordinary windows of `profile` are open.
#[cfg(target_os = "linux")]
pub(crate) fn open_windows_of(profile: elaris_core::context::ProfileId) -> usize {
    ordinary_windows(Some(profile))
}

/// How many ordinary windows of any profile are open.
pub(crate) fn open_ordinary_windows() -> usize {
    ordinary_windows(None)
}

static PRIVATE_WINDOWS: OnceLock<Mutex<HashSet<u64>>> = OnceLock::new();

pub(super) fn mark_private_window(id: u64) {
    PRIVATE_WINDOWS
        .get_or_init(Default::default)
        .lock()
        .expect("private window registry poisoned")
        .insert(id);
}

/// How many private windows of `profile` are open. A private window keeps its profile for good.
pub(crate) fn private_windows_of(profile: elaris_core::context::ProfileId) -> usize {
    WINDOW_PROFILES.get().map_or(0, |owners| {
        owners
            .lock()
            .expect("window profile registry poisoned")
            .iter()
            .filter(|&(&id, owner)| *owner == profile && is_private_window(id))
            .count()
    })
}

/// Tabs only move between windows of the same kind, since a page cannot change session.
pub(crate) fn is_private_window(id: u64) -> bool {
    PRIVATE_WINDOWS.get().is_some_and(|windows| {
        windows
            .lock()
            .expect("private window registry poisoned")
            .contains(&id)
    })
}

pub(crate) fn unregister_window(id: u64) {
    mini::forget(id);
    extension_windows::forget(id);
    if let Some(owners) = WINDOW_PROFILES.get() {
        owners
            .lock()
            .expect("window profile registry poisoned")
            .remove(&id);
    }
    super::quit::window_closed(id);
    APP_HANDLES.with(|handles| {
        handles.borrow_mut().remove(&id);
    });
    if let Some(windows) = PRIVATE_WINDOWS.get() {
        windows
            .lock()
            .expect("private window registry poisoned")
            .remove(&id);
    }
    if let Some(registry) = WINDOW_REGISTRY.get() {
        registry
            .lock()
            .expect("window registry poisoned")
            .remove(&id);
    }
}

/// How many full browser windows are open. Mini windows are not part of the saved layout.
#[cfg(target_os = "linux")]
pub(crate) fn open_window_count() -> usize {
    WINDOW_REGISTRY.get().map_or(0, |registry| {
        registry
            .lock()
            .expect("window registry poisoned")
            .keys()
            .filter(|&&id| !is_mini_window(id))
            .count()
    })
}

pub(crate) fn reopen_or_create_window() {
    let existing = WINDOW_REGISTRY.get().and_then(|registry| {
        registry
            .lock()
            .expect("window registry poisoned")
            .iter()
            .find(|&(&id, _)| !is_mini_window(id))
            .map(|(_, handle)| handle.clone())
    });
    if let Some(handle) = existing {
        handle.open();
    } else {
        crate::open_browser_window();
    }
}
