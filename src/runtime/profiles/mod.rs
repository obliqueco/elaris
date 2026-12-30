// SPDX-License-Identifier: GPL-3.0-only

//! Profile-owned services and the host that hands them out by identity.
//!
//! Nothing here picks a profile for its caller. A window, a background job or an internal page asks
//! for the services of the profile it belongs to and keeps the handle. The default profile stays
//! loaded for the life of the process. Any other profile loads on first use and retires its storage
//! worker when the last handle drops. The worker finishes its queued writes first. Until it has,
//! asking for the profile again hands back the same storage, and the profile cannot be deleted.

mod permission_answer;
mod shared;
mod sharing;

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError, Weak};
use std::time::Duration;

use elaris_core::context::ProfileId;
use elaris_core::profiles::{ProfileInfo, ProfileLease, ProfileRegistry, ProfileState};

use crate::storage::{Paths, Storage, UnsavedConfig};
pub(crate) use permission_answer::PermissionAnswer;
pub(crate) use shared::{FilterOutcome, ProfileShared};
pub(crate) use sharing::Sharing;

/// How long opening a profile waits for its old storage worker to exit. The worker has finished its
/// writes by then, so only its thread's last steps are left. Callers are on the UI thread.
const EXIT_WAIT: Duration = Duration::from_millis(100);

/// Everything one profile owns for as long as a window or job holds this handle.
pub(crate) struct ProfileServices {
    #[cfg(feature = "ladybird-bridge")]
    pub(crate) engine_root: std::path::PathBuf,
    open: Arc<OpenProfile>,
}

/// An open profile. Its handles share it, and its storage worker keeps it past the last of them
/// until every write queued by then has finished.
struct OpenProfile {
    // Declared before the storage, whose worker holds the lease too, so that a retired worker means
    // nothing here holds it either.
    lease: Arc<ProfileLease>,
    storage: Arc<Storage>,
    global_privacy_control: Arc<AtomicBool>,
    shared: Arc<ProfileShared>,
    unsaved: Arc<UnsavedConfig>,
    quit_cleanup: Once,
    quit_cleanup_notice: Once,
}

impl Drop for OpenProfile {
    fn drop(&mut self) {
        self.unsaved.remember(self.shared.preferences());
    }
}

impl Drop for ProfileServices {
    fn drop(&mut self) {
        let open = Arc::clone(&self.open);
        self.open.storage.hold_until_written(Box::new(open));
    }
}

impl ProfileServices {
    pub(crate) fn global_privacy_control(&self) -> bool {
        self.open.global_privacy_control.load(Ordering::Relaxed)
    }

    /// Runs the profile's cleanup as the browser quits, once.
    pub(crate) fn quit_cleanup(&self) -> &Once {
        &self.open.quit_cleanup
    }

    /// Tells the user of an unfinished earlier cleanup, once.
    pub(crate) fn quit_cleanup_notice(&self) -> &Once {
        &self.open.quit_cleanup_notice
    }

    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn id(&self) -> ProfileId {
        self.open.lease.id()
    }

    /// The lease that keeps this profile's storage from deletion. The engine holds it for as long
    /// as native sessions of the profile exist, which can be longer than any window does.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(crate) fn lease(&self) -> Arc<ProfileLease> {
        Arc::clone(&self.open.lease)
    }

    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn storage(&self) -> &Arc<Storage> {
        &self.open.storage
    }

    pub(crate) fn shared(&self) -> &Arc<ProfileShared> {
        &self.open.shared
    }

    pub(crate) fn paths(&self) -> &Paths {
        self.open.lease.paths()
    }
}

enum Slot {
    Resident(Arc<ProfileServices>),
    Loaded {
        services: Weak<ProfileServices>,
        /// Outlives `services` while the storage worker still has writes of theirs.
        open: Weak<OpenProfile>,
        /// Disconnects once the storage worker has finished its writes and released its lease.
        retired: Receiver<Infallible>,
        /// What the configuration file could not take, for the storage opened next.
        unsaved: Arc<UnsavedConfig>,
    },
}

impl Slot {
    /// Whether nobody holds the profile but its storage worker has not finished.
    fn saving(&self) -> bool {
        match self {
            Self::Resident(_) => false,
            Self::Loaded {
                services, retired, ..
            } => services.strong_count() == 0 && retired.try_recv() == Err(TryRecvError::Empty),
        }
    }
}

fn still_saving() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "This profile is still saving. Try again in a moment.",
    )
}

pub(crate) struct Profiles {
    registry: ProfileRegistry,
    #[cfg_attr(test, allow(dead_code))]
    default_paths: Paths,
    sharing: Arc<Sharing>,
    slots: Mutex<HashMap<ProfileId, Slot>>,
    /// All profiles read the last confirmed choice. Only the default storage worker updates it.
    global_privacy_control: Arc<AtomicBool>,
}

impl Profiles {
    pub(crate) fn open(default_paths: Paths) -> io::Result<Self> {
        // A Ladybird override can live under profiles/. Creating it first would look
        // like existing storage with a missing registry on the first launch.
        let registry = ProfileRegistry::open(default_paths.clone())?;
        default_paths.create_directories()?;
        let sharing = Sharing::load(
            default_paths
                .config_file
                .with_file_name("shared-settings.toml"),
        );
        let profiles = Self {
            registry,
            default_paths,
            sharing: Arc::new(sharing),
            slots: Mutex::default(),
            global_privacy_control: Arc::default(),
        };
        profiles.share_by_default();
        Ok(profiles)
    }

    /// Has profiles share the browser's controls, starting from the default profile's, once there
    /// is more than one of them and nobody chose what they share.
    fn share_by_default(&self) {
        // A profile whose deletion or creation didn't finish can't be used, so it doesn't count.
        let usable = |all: Vec<ProfileInfo>| {
            let active = |profile: &&ProfileInfo| profile.state == ProfileState::Active;
            all.iter().filter(active).count()
        };
        if self.sharing.chosen() || !self.registry.list().is_ok_and(|all| usable(all) > 1) {
            return;
        }
        // Values standing in for a file that can't be read must not become everyone's.
        let Ok(saved) = elaris_core::config::load_or_create(&self.default_paths.config_file) else {
            return;
        };
        let resident = match self.slots().get(&ProfileId::DEFAULT) {
            Some(Slot::Resident(services)) => Some(Arc::clone(services)),
            _ => None,
        };
        // Changes its windows made count before they reach the file.
        let current = resident.and_then(|services| services.shared().preferences().settings);
        self.sharing
            .share_by_default(&current.unwrap_or(saved.settings));
    }

    /// The services of `id`, opened now if no one holds them. A deleted, fenced or unknown profile
    /// is an error and never falls back to another. A profile whose storage is still writing opens
    /// on that same storage, without waiting.
    pub(crate) fn services(&self, id: ProfileId) -> io::Result<Arc<ProfileServices>> {
        let mut slots = self.slots();
        match slots.get_mut(&id) {
            None => {}
            Some(Slot::Resident(services)) => return Ok(Arc::clone(services)),
            Some(Slot::Loaded {
                services,
                open,
                retired,
                ..
            }) => {
                if let Some(services) = services.upgrade() {
                    return Ok(services);
                }
                if let Some(open) = open.upgrade() {
                    let reopened = self.handle(open);
                    *services = Arc::downgrade(&reopened);
                    return Ok(reopened);
                }
                if retired.recv_timeout(EXIT_WAIT) == Err(RecvTimeoutError::Timeout) {
                    return Err(still_saving());
                }
            }
        }
        let unsaved = match slots.get(&id) {
            Some(Slot::Loaded { unsaved, .. }) => Arc::clone(unsaved),
            _ => Arc::default(),
        };
        let lease = self.registry.acquire(id)?;
        let paths = lease.paths().clone();
        let lease = Arc::new(lease);
        let (retiring, retired) = mpsc::channel();
        // Fields drop in order, so the lease is released before the slot hears of it.
        let held = (Arc::clone(&lease), retiring);
        let storage = Storage::open_holding(
            paths,
            Arc::clone(&unsaved),
            held,
            (id == ProfileId::DEFAULT).then(|| Arc::clone(&self.global_privacy_control)),
            Storage::last_history_clear(&self.default_paths, id),
        )?;
        let shared =
            ProfileShared::starting_with(unsaved.take_last_seen(), Arc::clone(&self.sharing));
        let services = self.handle(Arc::new(OpenProfile {
            lease,
            storage: Arc::new(storage),
            global_privacy_control: Arc::clone(&self.global_privacy_control),
            shared: Arc::new(shared),
            unsaved: Arc::clone(&unsaved),
            quit_cleanup: Once::new(),
            quit_cleanup_notice: Once::new(),
        }));
        let slot = if id == ProfileId::DEFAULT {
            Slot::Resident(Arc::clone(&services))
        } else {
            Slot::Loaded {
                services: Arc::downgrade(&services),
                open: Arc::downgrade(&services.open),
                retired,
                unsaved,
            }
        };
        slots.insert(id, slot);
        Ok(services)
    }

    fn handle(&self, open: Arc<OpenProfile>) -> Arc<ProfileServices> {
        Arc::new(ProfileServices {
            #[cfg(feature = "ladybird-bridge")]
            engine_root: self.default_paths.profile_dir.clone(),
            open,
        })
    }

    /// Whether `id` is closed but its last writes have not finished, which deleting it needs.
    pub(crate) fn saving(&self, id: ProfileId) -> bool {
        self.slots().get(&id).is_some_and(Slot::saving)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<ProfileId, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The services of every profile opened during this run, opened again if no one holds them
    /// now, and why each one that would not open failed. A profile deleted since is left out.
    pub(crate) fn used(&self) -> (Vec<Arc<ProfileServices>>, Vec<(ProfileId, io::Error)>) {
        let ids: Vec<ProfileId> = self.slots().keys().copied().collect();
        let mut failures = Vec::new();
        let used = ids
            .into_iter()
            .filter_map(|id| {
                self.services(id)
                    .map_err(|error| failures.push((id, error)))
                    .ok()
            })
            .collect();
        (used, failures)
    }

    pub(crate) fn registry(&self) -> &ProfileRegistry {
        &self.registry
    }

    /// Every profile, the default first.
    pub(crate) fn list(&self) -> io::Result<Vec<ProfileInfo>> {
        self.registry.list()
    }

    /// Makes a profile.
    pub(crate) fn create(&self, name: &str) -> io::Result<ProfileId> {
        let created = self.registry.create(name);
        if created.is_ok() {
            self.share_by_default();
        }
        directory_changed();
        created
    }

    pub(crate) fn imported_profile(&self, name: &str, source: &str) -> io::Result<ProfileId> {
        let id = self.registry.imported_profile(name, source)?;
        self.share_by_default();
        directory_changed();
        Ok(id)
    }

    /// Makes a profile, or changes `id`. When that works but the settings it shares can't be saved,
    /// [`Self::take_sharing_issue`] says why.
    pub(crate) fn save_details(
        &self,
        id: Option<ProfileId>,
        name: &str,
        color: Option<&str>,
        icon: Option<&str>,
    ) -> io::Result<()> {
        let changed = match id {
            Some(id) => self.registry.update_details(id, Some(name), color, icon),
            None => self.registry.create_styled(name, color, icon).map(|_| ()),
        };
        if changed.is_ok() {
            self.share_by_default();
        }
        directory_changed();
        changed
    }

    /// See [`Sharing::take_issue`].
    pub(crate) fn take_sharing_issue(&self) -> Option<String> {
        self.sharing.take_issue()
    }

    /// Deletes a profile once no window, session or job holds it. The registry refuses the default
    /// profile and one that is still leased. One still [`Self::saving`] is `WouldBlock`.
    pub(crate) fn delete(&self, id: ProfileId) -> io::Result<()> {
        if id == ProfileId::DEFAULT {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the default profile cannot be deleted",
            ));
        }
        let mut slots = self.slots();
        // Checked before the registry fences the profile, so a refusal leaves it usable.
        if slots.get(&id).is_some_and(Slot::saving) {
            return Err(still_saving());
        }
        let deleted = self.registry.delete(id);
        if deleted.is_ok() {
            slots.remove(&id);
            crate::engine::forget_deleted_profile(id);
        }
        drop(slots);
        directory_changed();
        deleted
    }
}

static DIRECTORY_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Changes whenever a profile is made, renamed, restyled or deleted, in any window. Windows keep
/// the revision they last read and read the directory again when it moves.
pub(crate) fn directory_revision() -> u64 {
    DIRECTORY_REVISION.load(std::sync::atomic::Ordering::Acquire)
}

fn directory_changed() {
    DIRECTORY_REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
    crate::engine::wake_all_windows();
}

#[cfg(any(not(test), target_os = "macos"))]
static HOST: std::sync::OnceLock<Result<Profiles, String>> = std::sync::OnceLock::new();

/// The process's profiles, opened beside the default profile's paths on first use. This holds every
/// profile. It does not say which one is current, and nothing may ask it that.
#[cfg(not(test))]
pub(crate) fn host(default_paths: Paths) -> io::Result<&'static Profiles> {
    match HOST.get_or_init(|| Profiles::open(default_paths.clone()).map_err(|e| e.to_string())) {
        Ok(profiles) if profiles.default_paths == default_paths => Ok(profiles),
        Ok(_) => Err(io::Error::other(
            "profiles already bound to different storage paths",
        )),
        Err(error) => Err(io::Error::other(error.clone())),
    }
}

/// The profiles of this process once a window has opened them, else none.
#[cfg(not(test))]
pub(crate) fn opened() -> Option<&'static Profiles> {
    HOST.get().and_then(|host| host.as_ref().ok())
}

#[cfg(test)]
thread_local! {
    static TEST_HOST: std::cell::RefCell<Weak<Profiles>> = const { std::cell::RefCell::new(Weak::new()) };
}

/// Dropping the test's last host simulates a cold launch without sharing state across tests.
#[cfg(test)]
pub(crate) fn host(paths: Paths) -> io::Result<Arc<Profiles>> {
    let profiles = Arc::new(Profiles::open(paths)?);
    TEST_HOST.with_borrow_mut(|host| *host = Arc::downgrade(&profiles));
    Ok(profiles)
}

#[cfg(test)]
pub(crate) fn opened() -> Option<Arc<Profiles>> {
    TEST_HOST.with_borrow(Weak::upgrade)
}

/// The default profile's quit confirmation, which is application behaviour until configuration is
/// split into application and profile settings. Answers yes before the host exists.
#[cfg(target_os = "macos")]
pub(crate) fn quit_confirmation_enabled() -> bool {
    let Some(Ok(profiles)) = HOST.get() else {
        return true;
    };
    match profiles.slots().get(&ProfileId::DEFAULT) {
        Some(Slot::Resident(services)) => services.shared().confirm_quit(),
        _ => true,
    }
}

/// A profile id other than the default, for tests that need a second profile without a host.
#[cfg(test)]
pub(crate) fn other_profile_id() -> ProfileId {
    let dir = tempfile::tempdir().unwrap();
    let profiles = Profiles::open(Paths::for_profile_root(dir.path())).unwrap();
    profiles.registry().create("Other").unwrap()
}

#[cfg(test)]
pub(crate) mod tests;
