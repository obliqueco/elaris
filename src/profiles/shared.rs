// SPDX-License-Identifier: GPL-3.0-only

//! Settings, permissions and downloads that every window of one profile reads and writes.
//! Each profile owns its own instance, so a window reaches only its profile's state.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::app::bookmarks::{self, SharedBookmarks};
use crate::app::passport::{self, SharedPassport};
use crate::storage::Storage;
use elaris_core::permissions::PermissionStore;
use elaris_core::settings::Settings;

#[cfg(test)]
thread_local! {
    static THREAD_PROFILE: std::cell::RefCell<Arc<ProfileShared>> =
        std::cell::RefCell::new(ProfileShared::detached());
}

#[derive(Default)]
pub(crate) struct ProfileShared {
    settings: OnceLock<RwLock<Settings>>,
    permissions: OnceLock<RwLock<PermissionStore>>,
    settings_revision: AtomicU64,
    permissions_revision: AtomicU64,
    saved_download_history: Mutex<Option<String>>,
    download_history_write_pending: AtomicBool,
    downloads: Arc<Mutex<elaris_core::downloads::DownloadList>>,
    sessions: Mutex<elaris_session::WindowSessions>,
    bookmarks: OnceLock<SharedBookmarks>,
    passport: OnceLock<SharedPassport>,
}

impl ProfileShared {
    /// This profile's settings as the first window sees them, with their revision.
    pub(crate) fn settings(&self, initial: Settings) -> (Settings, u64) {
        let shared = self.settings.get_or_init(|| RwLock::new(initial));
        let settings = shared.read().expect("shared settings poisoned");
        (
            settings.clone(),
            self.settings_revision.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn settings_since(&self, revision: u64) -> Option<(Settings, u64)> {
        if self.settings_revision.load(Ordering::Acquire) == revision {
            return None;
        }
        self.settings
            .get()
            .expect("shared settings initialized before windows")
            .read()
            .map(|settings| {
                let current = self.settings_revision.load(Ordering::Relaxed);
                (current != revision).then(|| (settings.clone(), current))
            })
            .expect("shared settings poisoned")
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn confirm_quit(&self) -> bool {
        self.settings
            .get()
            .and_then(|settings| settings.read().ok())
            .is_none_or(|settings| settings.confirm_quit)
    }

    pub(crate) fn publish_settings(&self, settings: &Settings) {
        let mut shared = self
            .settings
            .get_or_init(|| RwLock::new(settings.clone()))
            .write()
            .expect("shared settings poisoned");
        if *shared != *settings {
            *shared = settings.clone();
            self.settings_revision.fetch_add(1, Ordering::Release);
            drop(shared);
            crate::engine::wake_all_windows();
        }
    }

    /// Shared state for a window in a unit test: no storage, an editable Passport of its own.
    #[cfg(test)]
    pub(crate) fn detached() -> Arc<Self> {
        let shared = Self::default();
        let _ = shared.passport.set(passport::editable_unsaved_shared());
        Arc::new(shared)
    }

    /// The profile a window built without one belongs to in a unit test: one shared by the windows
    /// of this test's thread, so tests running in parallel never share a profile.
    #[cfg(test)]
    pub(crate) fn for_test_window() -> Arc<Self> {
        THREAD_PROFILE.with(|profile| Arc::clone(&profile.borrow()))
    }

    /// Starts this thread's windows on a profile with no sessions or settings of earlier tests.
    #[cfg(test)]
    pub(crate) fn reset_test_windows() {
        THREAD_PROFILE.with(|profile| *profile.borrow_mut() = Self::detached());
    }

    /// The sessions of this profile's open windows, which are what its session file records.
    pub(crate) fn sessions(&self) -> std::sync::MutexGuard<'_, elaris_session::WindowSessions> {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// This profile's bookmarks, loading until its storage has read them.
    pub(crate) fn bookmarks(&self, has_storage: bool) -> SharedBookmarks {
        Arc::clone(
            self.bookmarks
                .get_or_init(|| bookmarks::new_list(has_storage)),
        )
    }

    /// This profile's Passport, loading until its storage has read or created it.
    pub(crate) fn passport(&self, has_storage: bool) -> SharedPassport {
        Arc::clone(
            self.passport
                .get_or_init(|| passport::new_shared(has_storage)),
        )
    }

    /// The profile's download list, seeded once with the history kept from earlier runs.
    pub(crate) fn downloads(&self) -> Arc<Mutex<elaris_core::downloads::DownloadList>> {
        Arc::clone(&self.downloads)
    }

    /// Adds persisted entries without replacing downloads started while the storage worker was
    /// loading the history. Returns whether a pre-load change needs to be persisted now.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn apply_startup_download_history(
        &self,
        history: Vec<elaris_core::downloads::Download>,
    ) -> bool {
        let mut downloads = self
            .downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        downloads.prepend_history(history);
        self.download_history_write_pending
            .swap(false, Ordering::AcqRel)
    }

    /// Saves the download history when the finished, non-private downloads changed.
    pub(crate) fn persist_download_history(
        &self,
        storage: &Storage,
        browser: &crate::browser::Browser,
    ) {
        if !storage.startup_data_applied() {
            self.download_history_write_pending
                .store(true, Ordering::Release);
            return;
        }
        let encoded = browser.encoded_download_history();
        let mut saved = self
            .saved_download_history
            .lock()
            .expect("download history guard poisoned");
        if saved.as_deref() == Some(encoded.as_str()) {
            return;
        }
        if let Err(error) = storage.save_download_history(encoded.clone()) {
            elaris_core::log::error!("storage", "cannot save download history: {error}");
            return;
        }
        *saved = Some(encoded);
    }

    pub(crate) fn permissions(&self, initial: PermissionStore) -> (PermissionStore, u64) {
        let shared = self.permissions.get_or_init(|| RwLock::new(initial));
        let permissions = shared.read().expect("shared permissions poisoned");
        (
            permissions.clone(),
            self.permissions_revision.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn permissions_since(&self, revision: u64) -> Option<(PermissionStore, u64)> {
        if self.permissions_revision.load(Ordering::Acquire) == revision {
            return None;
        }
        self.permissions
            .get()
            .expect("shared permissions initialized before windows")
            .read()
            .map(|permissions| {
                let current = self.permissions_revision.load(Ordering::Relaxed);
                (current != revision).then(|| (permissions.clone(), current))
            })
            .expect("shared permissions poisoned")
    }

    pub(crate) fn publish_permissions(&self, permissions: &PermissionStore) {
        let mut shared = self
            .permissions
            .get_or_init(|| RwLock::new(permissions.clone()))
            .write()
            .expect("shared permissions poisoned");
        if *shared != *permissions {
            *shared = permissions.clone();
            self.permissions_revision.fetch_add(1, Ordering::Release);
            drop(shared);
            crate::engine::wake_all_windows();
        }
    }
}
