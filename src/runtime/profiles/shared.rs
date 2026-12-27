// SPDX-License-Identifier: GPL-3.0-only

//! Settings, permissions and downloads that every window of one profile reads and writes.
//! Each profile owns its own instance, so a window reaches only its profile's state.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::Sharing;
use crate::app::bookmarks::{self, SharedBookmarks};
use crate::app::passport::{self, SharedPassport};
use crate::storage::{Preferences, Storage};
use elaris_core::address::SearchEngine;
use elaris_core::permissions::{PermissionKind, PermissionState, PermissionStore};
use elaris_core::settings::{Settings, SettingsChange};
use elaris_core::shared_settings::SettingsGroup;
use elaris_memory_saver::MemorySaver;

#[cfg(test)]
thread_local! {
    static THREAD_PROFILE: std::cell::RefCell<Arc<ProfileShared>> =
        std::cell::RefCell::new(ProfileShared::detached());
}

#[derive(Default)]
pub(crate) struct ProfileShared {
    pub(crate) shields: crate::shields::Service,
    /// The profile's own settings, without what `sharing` puts over them.
    settings: OnceLock<RwLock<Settings>>,
    sharing: Arc<Sharing>,
    permissions: OnceLock<RwLock<SharedPermissions>>,
    settings_revision: AtomicU64,
    permissions_revision: AtomicU64,
    saved_download_history: Mutex<Option<String>>,
    download_history_write_pending: AtomicBool,
    downloads: Arc<Mutex<elaris_core::downloads::DownloadList>>,
    sessions: Mutex<elaris_session::WindowSessions>,
    pub(crate) history_cleared: RwLock<std::collections::HashMap<u64, std::time::Instant>>,
    /// Whether this launch restores pages that need the default profile's saved session cookies.
    /// Any of its windows may be the one that starts the engine.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(crate) launch_restores_cookies: AtomicBool,
    bookmarks: OnceLock<SharedBookmarks>,
    passport: OnceLock<SharedPassport>,
}

impl ProfileShared {
    /// State whose `preferences` count over what the configuration file says.
    pub(super) fn starting_with(preferences: Preferences, sharing: Arc<Sharing>) -> Self {
        let Preferences {
            settings,
            permissions,
        } = preferences;
        Self {
            sharing,
            settings: settings.map_or_else(OnceLock::new, |settings| {
                OnceLock::from(RwLock::new(settings))
            }),
            permissions: permissions.map_or_else(OnceLock::new, |store| {
                OnceLock::from(RwLock::new(SharedPermissions::from(store)))
            }),
            ..Self::default()
        }
    }

    /// The profile's own settings and its site decisions as they are now.
    pub(super) fn preferences(&self) -> Preferences {
        let settings = self.settings.get().and_then(|shared| shared.read().ok());
        let permissions = self.permissions.get().and_then(|shared| shared.read().ok());
        Preferences {
            settings: settings.map(|settings| settings.clone()),
            permissions: permissions.map(|shared| shared.store.clone()),
        }
    }

    /// This profile's settings as its windows see them, shared ones included, with their revision.
    pub(crate) fn settings(&self, initial: Settings) -> (Settings, u64) {
        let own = self.settings.get_or_init(|| RwLock::new(initial));
        self.seen(&own.read().expect("shared settings poisoned"))
    }

    pub(crate) fn settings_since(&self, revision: u64) -> Option<(Settings, u64)> {
        if self.settings_revision() == revision {
            return None;
        }
        // Shared settings move the revision of a profile whose own nothing has read yet.
        let own = self
            .settings
            .get()?
            .read()
            .expect("shared settings poisoned");
        let (settings, current) = self.seen(&own);
        (current != revision).then_some((settings, current))
    }

    /// Both only grow, so the sum moves whenever either does.
    pub(crate) fn settings_revision(&self) -> u64 {
        self.settings_revision.load(Ordering::Acquire) + self.sharing.revision()
    }

    fn seen(&self, own: &Settings) -> (Settings, u64) {
        let shared = self.sharing.read();
        let mut settings = own.clone();
        shared.apply_to(&mut settings);
        (settings, self.settings_revision())
    }

    /// Reads this profile's own settings without copying them, so only for settings in no
    /// [`elaris_core::shared_settings::SettingsGroup`]. `read` runs with them locked, so it must
    /// not reach for them again. None before anything loaded them.
    pub(crate) fn read_settings<T>(&self, read: impl FnOnce(&Settings) -> T) -> Option<T> {
        let settings = self.settings.get()?;
        Some(read(&settings.read().expect("shared settings poisoned")))
    }

    /// `seen`, this profile's settings as windows see them, with the search engines a space of this
    /// profile can choose. While search is shared those are the profile's own, then the shared
    /// ones, so the key a space saved finds the profile's own first.
    pub(crate) fn with_space_engines<'a>(&self, seen: Cow<'a, Settings>) -> Cow<'a, Settings> {
        if !self.sharing.shares(SettingsGroup::Search) {
            return seen;
        }
        let own = self.read_settings(|own| own.custom_search_engines.clone());
        let Some(mut engines) =
            own.filter(|own| !own.is_empty() && *own != seen.custom_search_engines)
        else {
            return seen;
        };
        let mut settings = seen.into_owned();
        if let SearchEngine::Custom(index) = &mut settings.search_engine {
            *index += engines.len();
        }
        engines.append(&mut settings.custom_search_engines);
        settings.custom_search_engines = engines;
        Cow::Owned(settings)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn confirm_quit(&self) -> bool {
        self.settings
            .get()
            .and_then(|settings| settings.read().ok())
            .is_none_or(|settings| settings.confirm_quit)
    }

    /// Whether favourites are separate by space. None before anything read this profile's
    /// settings.
    pub(crate) fn separate_favourites(&self) -> Option<bool> {
        let settings = self.settings.get()?.read().ok()?;
        Some(settings.separate_favourites)
    }

    /// After how many hours idle tabs are archived, 0 for never. None before anything read this
    /// profile's settings.
    pub(crate) fn archive_hours(&self) -> Option<u16> {
        let settings = self.settings.get()?.read().ok()?;
        Some(settings.archive_hours)
    }

    /// Whether this profile asks its search engine for suggestions, by the shared setting while
    /// profiles share it. None before anything read this profile's settings.
    pub(crate) fn search_suggestions(&self) -> Option<bool> {
        let shared = self.sharing.read().search_suggestions();
        shared.or_else(|| self.read_settings(|own| own.search_suggestions))
    }

    /// The Memory Saver mode of this profile's tabs, the shared one while profiles share it. None
    /// before anything read this profile's settings.
    pub(crate) fn memory_saver(&self) -> Option<MemorySaver> {
        let shared = self.sharing.read().memory_saver();
        shared.or_else(|| self.read_settings(|own| own.memory_saver))
    }

    pub(crate) fn sharing(&self) -> &Arc<Sharing> {
        &self.sharing
    }

    /// Makes `settings`, as a window sees them, this profile's own. What is shared stays as it was,
    /// both here and for every profile.
    pub(crate) fn publish_settings(&self, settings: &Settings) {
        self.set_own_settings(settings, |own| {
            self.sharing.read().without_shared(settings, own)
        });
    }

    /// Makes `settings`, as the configuration file has them, this profile's own, the ones shared
    /// settings cover included.
    pub(crate) fn load_settings(&self, settings: &Settings) {
        self.set_own_settings(settings, |_| settings.clone());
    }

    fn set_own_settings(&self, initial: &Settings, next: impl FnOnce(&Settings) -> Settings) {
        let mut own = self
            .settings
            .get_or_init(|| RwLock::new(initial.clone()))
            .write()
            .expect("shared settings poisoned");
        let next = next(&own);
        if *own != next {
            *own = next;
            self.settings_revision.fetch_add(1, Ordering::Release);
            drop(own);
            crate::engine::wake_all_windows();
        }
    }

    /// Publishes and saves `change`, which `settings` already holds: for every profile when they
    /// share it, or else for this one.
    pub(crate) fn save_setting(
        &self,
        settings: &Settings,
        change: SettingsChange,
        storage: Option<&Storage>,
    ) -> Result<(), String> {
        if change
            .group()
            .is_some_and(|group| self.sharing.update(group, settings))
        {
            return self.save_sharing(storage);
        }
        self.publish_settings(settings);
        storage.map_or(Ok(()), |storage| storage.save_setting(change))
    }

    pub(crate) fn save_sharing(&self, storage: Option<&Storage>) -> Result<(), String> {
        storage.map_or(Ok(()), |storage| {
            storage.save_sharing(Arc::clone(&self.sharing))
        })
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

    /// Whether a download history write waits for the launch data to load.
    pub(crate) fn download_history_write_pending(&self) -> bool {
        self.download_history_write_pending.load(Ordering::Acquire)
    }

    /// Saves the download history when the finished, non-private downloads changed.
    pub(crate) fn persist_download_history(
        &self,
        storage: &Storage,
        downloads: impl FnOnce() -> Vec<elaris_core::downloads::Download>,
    ) {
        if !storage.startup_data_applied() {
            self.download_history_write_pending
                .store(true, Ordering::Release);
            return;
        }
        let downloads = downloads();
        let encoded = match elaris_core::download_history::encode(&downloads) {
            Ok(encoded) => encoded,
            Err(error) => {
                elaris_core::log::error!("storage", "cannot encode download history: {error}");
                return;
            }
        };
        let mut saved = self
            .saved_download_history
            .lock()
            .expect("download history guard poisoned");
        if saved.as_deref() == Some(encoded.as_str()) {
            return;
        }
        if let Err(error) = storage.save_download_history(downloads) {
            elaris_core::log::error!("storage", "cannot save download history: {error}");
            return;
        }
        *saved = Some(encoded);
    }

    pub(crate) fn permissions(&self, initial: PermissionStore) -> (PermissionStore, u64) {
        let shared = self.permissions.get_or_init(|| RwLock::new(initial.into()));
        let permissions = shared.read().expect("shared permissions poisoned");
        (
            permissions.store.clone(),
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
                (current != revision).then(|| (permissions.store.clone(), current))
            })
            .expect("shared permissions poisoned")
    }

    /// Replaces every decision, as a reloaded configuration does, and returns those it replaced.
    /// None, and nothing replaced, unless `current` holds. It is asked with the decisions locked,
    /// so an answer the engine keeps meanwhile is either seen by it or made after this.
    pub(crate) fn publish_permissions(
        &self,
        permissions: &PermissionStore,
        current: impl FnOnce() -> bool,
    ) -> Option<PermissionStore> {
        self.edit_permissions(|shared| {
            current().then(|| std::mem::replace(&mut shared.store, permissions.clone()))
        })
    }

    /// Applies the user's own change of `kinds` for `origin` to the decisions as they are now, and
    /// returns them all. A prompt's answer still on its way to the engine yields to it, even when
    /// the change leaves the site as undecided as it was.
    pub(crate) fn decide_permissions(
        &self,
        origin: &str,
        kinds: &[PermissionKind],
        change: impl FnOnce(&mut PermissionStore),
    ) -> PermissionStore {
        self.edit_permissions(|shared| {
            for &kind in kinds {
                *shared.changes.entry((origin.to_owned(), kind)).or_default() += 1;
            }
            change(&mut shared.store);
            shared.store.clone()
        })
    }

    /// The decision about `kind` for `origin`, read without copying the others. None before
    /// anything loaded them.
    pub(crate) fn permission_state(
        &self,
        origin: &str,
        kind: PermissionKind,
    ) -> Option<PermissionState> {
        let shared = self.permissions.get()?.read();
        let shared = shared.expect("shared permissions poisoned");
        Some(shared.store.state(origin, kind))
    }

    /// How often the user changed `kind` for `origin` themselves.
    pub(super) fn permission_changes(&self, origin: &str, kind: PermissionKind) -> u64 {
        self.permissions.get().map_or(0, |shared| {
            let shared = shared.read().expect("shared permissions poisoned");
            shared.changes_of(origin, kind)
        })
    }

    /// Runs `edit` on the permissions with their lock held, then tells the windows if any changed.
    pub(super) fn edit_permissions<R>(&self, edit: impl FnOnce(&mut SharedPermissions) -> R) -> R {
        let mut shared = self
            .permissions
            .get_or_init(RwLock::default)
            .write()
            .expect("shared permissions poisoned");
        let before = shared.store.clone();
        let result = edit(&mut shared);
        if shared.store != before {
            self.permissions_revision.fetch_add(1, Ordering::Release);
            drop(shared);
            crate::engine::wake_all_windows();
        }
        result
    }
}

/// A profile's site decisions.
#[derive(Default)]
pub(super) struct SharedPermissions {
    pub(super) store: PermissionStore,
    /// How often the user changed each decision themselves, for answers given before a change.
    changes: BTreeMap<(String, PermissionKind), u64>,
}

impl SharedPermissions {
    pub(super) fn changes_of(&self, origin: &str, kind: PermissionKind) -> u64 {
        let changes = self.changes.get(&(origin.to_owned(), kind));
        changes.copied().unwrap_or_default()
    }
}

impl From<PermissionStore> for SharedPermissions {
    fn from(store: PermissionStore) -> Self {
        Self {
            store,
            ..Self::default()
        }
    }
}
