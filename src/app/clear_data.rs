// SPDX-License-Identifier: GPL-3.0-only

//! Clearing browsing history and engine-held site data, cache and download records.

use std::collections::{BTreeSet, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Once};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use elaris::engine_api::BrowsingData;
use elaris_core::context::{ContainerId, ContextKey, ProfileId};
use elaris_core::profiles::ProfileLease;
use elaris_core::settings::{BrowsingDataKind, SettingsChange};
use elaris_ui::Tx;

use super::space_profiles::preferences;
use crate::engine::{Engine, SessionScope};
use crate::profiles::{ProfileServices, ProfileShared, Profiles};
use crate::storage::{DownloadClear, Storage};

const HISTORY_NOT_CLEARED: &str = "Could not clear browsing history.";
const DOWNLOADS_NOT_CLEARED: &str =
    "Could not clear the download history. Only All time clears a damaged one.";
const ENGINE_DATA_NOT_CLEARED: &str = "Could not clear all browsing data. Try again.";

fn clear_once(
    on_quit: &Once,
    selected: &BTreeSet<BrowsingDataKind>,
    unread: bool,
    clear: impl FnOnce(),
) {
    if unread || !selected.is_empty() {
        on_quit.call_once(clear);
    }
}

/// How far back Clear Browsing Data reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClearRange {
    LastHour,
    LastDay,
    LastWeek,
    #[default]
    AllTime,
}

impl ClearRange {
    pub(crate) const ALL: [Self; 4] =
        [Self::LastHour, Self::LastDay, Self::LastWeek, Self::AllTime];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::LastHour => "1 hour",
            Self::LastDay => "24 hours",
            Self::LastWeek => "7 days",
            Self::AllTime => "All time",
        }
    }

    /// The earliest time to clear from, or `None` for everything.
    fn since(self, now: SystemTime) -> Option<SystemTime> {
        const HOUR: u64 = 60 * 60;
        let seconds = match self {
            Self::LastHour => HOUR,
            Self::LastDay => 24 * HOUR,
            Self::LastWeek => 7 * 24 * HOUR,
            Self::AllTime => return None,
        };
        now.checked_sub(Duration::from_secs(seconds))
    }
}

/// The open Clear Browsing Data dialog and what it will remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClearDataDialog {
    /// The profile the dialog opened for, the only one it may clear.
    profile: ProfileId,
    pub(crate) range: ClearRange,
    pub(crate) history: bool,
    pub(crate) engine: BrowsingData,
}

impl Default for ClearDataDialog {
    fn default() -> Self {
        Self {
            profile: ProfileId::DEFAULT,
            range: ClearRange::default(),
            history: true,
            engine: BrowsingData {
                cache: true,
                site_data: true,
                download_history: false,
            },
        }
    }
}

impl ClearDataDialog {
    pub(crate) fn has_selection(&self) -> bool {
        BrowsingDataKind::ALL
            .into_iter()
            .any(|kind| self.selected(kind))
    }

    pub(crate) fn selected(&self, kind: BrowsingDataKind) -> bool {
        match kind {
            BrowsingDataKind::History => self.history,
            BrowsingDataKind::SiteData => self.engine.site_data,
            BrowsingDataKind::Cache => self.engine.cache,
            BrowsingDataKind::DownloadHistory => self.engine.download_history,
        }
    }

    pub(crate) fn toggle(&mut self, kind: BrowsingDataKind) {
        let value = match kind {
            BrowsingDataKind::History => &mut self.history,
            BrowsingDataKind::SiteData => &mut self.engine.site_data,
            BrowsingDataKind::Cache => &mut self.engine.cache,
            BrowsingDataKind::DownloadHistory => &mut self.engine.download_history,
        };
        *value = !*value;
    }
}

/// Clears what each profile used this run asks for by its own settings, in its own storage and its
/// own engine sessions. Call it once every window has gone.
pub(crate) fn clear_browsing_data_on_quit(profiles: &Profiles) {
    let (used, missed) = profiles.used();
    for (profile, error) in missed {
        elaris_core::log::warn!(
            "storage",
            "cannot open profile {} for quit cleanup: {error}",
            profile.raw()
        );
        if let Ok(lease) = profiles.registry().acquire(profile)
            && let Err(error) = Storage::mark_missed_quit_cleanup(lease.paths())
        {
            elaris_core::log::warn!("storage", "cannot mark missed quit cleanup: {error}");
        }
    }
    for services in used {
        // The reason is logged on load, and can quote the file.
        let unread = matches!(services.storage().take_config_load(), Some(Err(_)));
        let cleanup = QuitCleanup {
            profile: services.id(),
            selected: preferences(&services).0.clear_on_quit,
            storage: Arc::clone(services.storage()),
            lease: services.lease(),
        };
        clear_once(services.quit_cleanup(), &cleanup.selected, unread, || {
            let mut failures = Vec::new();
            if unread {
                failures.push("its settings could not be read".to_owned());
            }
            clear_profile_on_quit(profiles, &cleanup, failures);
        });
    }
}

fn clear_profile_on_quit(profiles: &Profiles, cleanup: &QuitCleanup, mut failures: Vec<String>) {
    let storage = &cleanup.storage;
    if let Err(error) = storage.mark_quit_cleanup_pending() {
        elaris_core::log::warn!("storage", "could not mark quit cleanup pending: {error}");
    }
    let engine_data = quit_engine_data(std::slice::from_ref(cleanup), &mut failures);
    if !engine_data.is_empty()
        && let Err(error) = Engine::clear_on_quit(engine_data)
    {
        failures.push(error);
    }
    failures.extend(clear_profiles_on_quit(std::slice::from_ref(cleanup)));
    // The default profile holds every window's saved tabs.
    if cleanup.selected.contains(&BrowsingDataKind::History)
        && let Err(error) = profiles
            .services(ProfileId::DEFAULT)
            .map_err(|error| error.to_string())
            .and_then(|home| clear_saved_history(home.storage(), home.shared(), cleanup.profile))
    {
        failures.push(format!("saved tabs: {error}"));
    }

    if failures.is_empty() {
        if let Err(error) = storage.mark_quit_cleanup_complete() {
            elaris_core::log::warn!("storage", "could not mark quit cleanup complete: {error}");
        }
    } else {
        elaris_core::log::warn!(
            "storage",
            "browsing data cleanup of profile {} on quit was incomplete: {}",
            cleanup.profile.raw(),
            failures.join("; ")
        );
    }
}

/// Takes `profile`'s browsing out of every window saved in `storage`. The windows in `shared` and
/// the cutoff that keeps its open pages out of later saves change only once the file is written.
fn clear_saved_history(
    storage: &Storage,
    shared: &ProfileShared,
    profile: ProfileId,
) -> Result<(), String> {
    let mut windows = shared.sessions();
    let mut staged = windows.clone();
    staged.clear_history(profile.raw());
    // Taken before the write, so a page reached during it still counts as new.
    let cutoff = std::time::Instant::now();
    // Recorded first: once the clear succeeds, losing the merged file must not bring the
    // pages back from the older ones.
    storage.ensure_session_writable()?;
    storage
        .record_history_cleared(profile.raw())
        .map_err(|error| format!("cannot record the history clear: {error}"))?;
    storage.commit_merged_session(&staged)?;
    shared
        .history_cleared
        .write()
        .expect("history cutoff lock poisoned")
        .insert(profile.raw(), cutoff);
    *windows = staged;
    Ok(())
}

impl super::AppState {
    /// Takes `profile`'s browsing out of every saved window.
    pub(super) fn clear_saved_history(&self, profile: ProfileId) -> Result<(), String> {
        let storage = self
            .session_storage()
            .ok_or("Session storage unavailable")?;
        clear_saved_history(&storage, &self.session_shared(), profile)
    }

    pub(crate) fn toggle_clear_on_quit(&mut self, kind: BrowsingDataKind) {
        self.sync_shared_settings();
        if !self.settings.clear_on_quit.remove(&kind) {
            self.settings.clear_on_quit.insert(kind);
        }
        self.save_setting(SettingsChange::ClearOnQuit(
            self.settings.clear_on_quit.clone(),
        ));
    }

    /// The profiles this window has open, and the default one, whose last cleanup did not finish.
    fn unfinished_quit_cleanups(&self) -> impl Iterator<Item = Arc<ProfileServices>> {
        self.home()
            .into_iter()
            .chain(self._profile.clone())
            .chain(self.represented.values().cloned())
            .filter(|services| services.storage().previous_quit_cleanup_incomplete())
    }

    pub(crate) fn previous_quit_cleanup_incomplete(&self) -> bool {
        self.unfinished_quit_cleanups().next().is_some()
    }

    pub(super) fn report_incomplete_quit_cleanup(&mut self, tx: &mut Tx) {
        let mut unreported = false;
        for services in self.unfinished_quit_cleanups() {
            services
                .quit_cleanup_notice()
                .call_once(|| unreported = true);
        }
        if unreported {
            self.toasts
                .show(tx, "The last browsing data cleanup may not have finished.");
        }
    }

    /// Whether a clear of the window's profile is still going. It takes one at a time, so a failure
    /// is always the last request's.
    pub(crate) fn clearing_data(&self) -> bool {
        let profile = self.window_profile();
        self.clear_data_answers
            .iter()
            .any(|answer| answer.profile == profile)
    }

    pub(crate) fn open_clear_data(&mut self) {
        self.clear_data = Some(ClearDataDialog {
            profile: self.window_profile(),
            ..Default::default()
        });
        if !self.clearing_data() {
            self.clear_data_failures.remove(&self.window_profile());
        }
    }

    /// What went wrong with the last clear of the window's profile.
    pub(crate) fn clear_data_failure(&self) -> Option<&str> {
        self.clear_data_failures
            .get(&self.window_profile())
            .map(String::as_str)
    }

    /// Keeps why a clear of `profile` failed for when the window shows that profile, and announces
    /// it now if it does not.
    fn fail_clear_data(&mut self, tx: &mut Tx, profile: ProfileId, message: &str) {
        if profile != self.window_profile() {
            self.toasts.show(tx, message);
        }
        self.clear_data_failures
            .entry(profile)
            .or_insert_with(|| message.to_owned());
    }

    pub(crate) fn update_clear_data(&mut self, update: impl FnOnce(&mut ClearDataDialog)) {
        if let Some(dialog) = &mut self.clear_data {
            update(dialog);
        }
    }

    /// Clears what the dialog selected and closes it. It stays open while an earlier clear of the
    /// profile is still going.
    pub(crate) fn confirm_clear_data(&mut self, tx: &mut Tx) {
        if self.clearing_data() {
            return;
        }
        let Some(dialog) = self.clear_data.take() else {
            return;
        };
        if !dialog.has_selection() {
            return;
        }
        // Everything here is saved data, which isn't a private window's to clear. The
        // engine refuses its part, so clearing the rest would only look complete.
        if self.browser.private {
            self.clear_data_failures.insert(
                dialog.profile,
                "Nothing was cleared. Private browsing data is cleared when the last private window closes. To clear saved data, use a regular window.".into(),
            );
            return;
        }
        // The space on screen can change profile before the window follows it.
        if [self.window_profile(), self.browser.active_profile()] != [dialog.profile; 2] {
            return;
        }
        let profile = dialog.profile;
        self.clear_data_failures.remove(&profile);
        let since = dialog.range.since(SystemTime::now());
        let storage = self.storage.clone();
        if dialog.engine.download_history {
            let answer = storage.as_ref().map(|storage| {
                storage.clear_download_history(DownloadClear {
                    downloads: self.browser.ordinary_downloads_of(profile),
                    since,
                })
            });
            // The list follows its saved history, and there is none.
            if answer.is_none() {
                self.browser.remove_finished_downloads(since);
            }
            self.await_clear(tx, profile, DOWNLOADS_NOT_CLEARED, answer);
        }
        if dialog.history {
            let answer = storage
                .filter(|_| since.is_some() || self.clear_saved_history(profile).is_ok())
                .map(|storage| storage.history().clear(since.map(unix_micros)));
            self.await_clear(tx, profile, HISTORY_NOT_CLEARED, answer);
            if self.history_page.owner == profile {
                self.restart_history_page(tx);
            }
        }
        if let Some(answer) = self.browser.clear_browsing_data(since, dialog.engine, None) {
            self.await_clear(tx, profile, ENGINE_DATA_NOT_CLEARED, Some(answer));
            if let Some(lease) = self.browser.profile_lease(profile) {
                match lease.container_leases() {
                    Ok(leases) => {
                        for lease in leases {
                            let answer = lease.ok().and_then(|lease| {
                                self.browser.clear_browsing_data(
                                    since,
                                    dialog.engine,
                                    Some(&Arc::new(lease)),
                                )
                            });
                            self.await_clear(tx, profile, ENGINE_DATA_NOT_CLEARED, answer);
                        }
                    }
                    Err(_) => self.fail_clear_data(tx, profile, ENGINE_DATA_NOT_CLEARED),
                }
            }
        }
    }

    /// Waits for the `answer` to one part of a clear of `profile`, or fails it when it could not be
    /// asked for.
    fn await_clear(
        &mut self,
        tx: &mut Tx,
        profile: ProfileId,
        failure: &'static str,
        answer: Option<Receiver<Result<(), String>>>,
    ) {
        match answer {
            Some(answer) => self.clear_data_answers.push(ClearAnswer {
                profile,
                failure,
                answer,
            }),
            None => self.fail_clear_data(tx, profile, failure),
        }
    }

    /// Reads how the clears went, reporting whether there is something new to show.
    pub(super) fn poll_clear_data(&mut self, tx: &mut Tx) -> bool {
        let mut answered = false;
        if let Some(result) = self.cache_clear_answer.as_ref().and_then(clear_result) {
            self.cache_clear_answer = None;
            let message = match result {
                Ok(()) => "Cache cleared",
                Err(_) => "Could not clear the cache",
            };
            self.toasts.show(tx, message);
            answered = true;
        }
        let mut settled = Vec::new();
        self.clear_data_answers.retain(|part| {
            let Some(result) = clear_result(&part.answer) else {
                return true;
            };
            settled.push((part.profile, result.err().map(|_| part.failure)));
            false
        });
        for &(profile, failure) in &settled {
            if let Some(failure) = failure {
                self.fail_clear_data(tx, profile, failure);
            }
        }
        // Only the last part to answer finishes a clear, and one failed part fails all of it.
        let finished: HashSet<_> = settled.iter().map(|(profile, _)| *profile).collect();
        for profile in finished {
            let going = self
                .clear_data_answers
                .iter()
                .any(|part| part.profile == profile);
            if !going && !self.clear_data_failures.contains_key(&profile) {
                self.toasts.show(tx, "Browsing data cleared");
            }
        }
        answered || !settled.is_empty()
    }
}

/// One part of a profile's Clear Browsing Data request, still waited for: its saved history, its
/// saved downloads or what the engine holds.
pub(super) struct ClearAnswer {
    profile: ProfileId,
    /// What to say when the part fails.
    failure: &'static str,
    answer: Receiver<Result<(), String>>,
}

/// How a clear went, or `None` while it is still going.
fn clear_result(answer: &Receiver<Result<(), String>>) -> Option<Result<(), String>> {
    match answer.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("nothing is left to answer".to_owned())),
    }
}

/// One profile's cleanup at quit: what its settings ask for, its storage and its lease.
struct QuitCleanup {
    profile: ProfileId,
    selected: BTreeSet<BrowsingDataKind>,
    storage: Arc<Storage>,
    lease: Arc<ProfileLease>,
}

impl QuitCleanup {
    /// The engine data this profile clears, in the engine's own session for the default profile
    /// and in its native session for any other. None when it clears nothing there.
    fn engine_data(&self) -> Option<(Option<SessionScope>, BrowsingData)> {
        let data = BrowsingData {
            cache: self.selected.contains(&BrowsingDataKind::Cache),
            site_data: self.selected.contains(&BrowsingDataKind::SiteData),
            download_history: self.selected.contains(&BrowsingDataKind::DownloadHistory),
        };
        if data == BrowsingData::default() {
            return None;
        }
        if self.profile == ProfileId::DEFAULT {
            return Some((None, data));
        }
        let scope = SessionScope {
            key: ContextKey::Persistent(self.profile, ContainerId::DEFAULT),
            lease: Arc::clone(&self.lease),
        };
        Some((Some(scope), data))
    }
}

/// The engine data to clear at quit in each profile's own session and in those of its containers.
/// A container that cannot be opened joins `failures`.
fn quit_engine_data(
    profiles: &[QuitCleanup],
    failures: &mut Vec<String>,
) -> Vec<(Option<SessionScope>, BrowsingData)> {
    let mut engine_data = Vec::new();
    for profile in profiles {
        let Some((scope, data)) = profile.engine_data() else {
            continue;
        };
        engine_data.push((scope, data));
        match profile.lease.container_leases() {
            Ok(leases) => {
                for lease in leases {
                    let lease = match lease {
                        Ok(lease) => lease,
                        Err(error) => {
                            failures.push(format!("could not clear a container: {error}"));
                            continue;
                        }
                    };
                    let key = ContextKey::Persistent(profile.profile, lease.container_id());
                    engine_data.push((
                        Some(SessionScope {
                            key,
                            lease: Arc::new(lease),
                        }),
                        data,
                    ));
                }
            }
            Err(error) => failures.push(format!("could not clear containers: {error}")),
        }
    }
    engine_data
}

/// Clears each profile's saved history and download records that its own settings ask for.
/// The errors, one per profile that failed.
fn clear_profiles_on_quit(profiles: &[QuitCleanup]) -> Vec<String> {
    profiles
        .iter()
        .filter_map(|profile| {
            let history = profile.selected.contains(&BrowsingDataKind::History);
            let downloads = profile
                .selected
                .contains(&BrowsingDataKind::DownloadHistory);
            (history || downloads)
                .then(|| profile.storage.clear_on_quit(history, downloads).err())
                .flatten()
        })
        .collect()
}

fn unix_micros(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
        .min(i64::MAX as u128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_clears_healthy_containers_beside_a_damaged_one() {
        use elaris_core::paths::Paths;
        let root = tempfile::tempdir().unwrap();
        let host = crate::profiles::Profiles::open(Paths::for_profile_root(root.path())).unwrap();
        let services = host.services(ProfileId::DEFAULT).unwrap();
        let lease = services.lease();
        let [damaged, healthy] =
            ["Clients", "Mail"].map(|name| lease.create_container(name, "blue").unwrap());
        crate::app::tests::damage_container(&lease, damaged);
        let mut failures = Vec::new();
        let engine_data = quit_engine_data(
            &[QuitCleanup {
                profile: ProfileId::DEFAULT,
                selected: BTreeSet::from([BrowsingDataKind::SiteData]),
                storage: Arc::clone(services.storage()),
                lease: Arc::clone(&lease),
            }],
            &mut failures,
        );
        let cleared: Vec<_> = engine_data
            .iter()
            .map(|(scope, _)| scope.as_ref().map(|scope| scope.key))
            .collect();
        assert_eq!(
            cleared,
            [
                None,
                Some(ContextKey::Persistent(ProfileId::DEFAULT, healthy))
            ]
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
    }

    #[test]
    fn quitting_clears_each_profiles_history_only_when_its_own_settings_ask() {
        use elaris_core::history::History;
        use elaris_core::paths::{Paths, Platform};
        let open = |dir: &tempfile::TempDir| {
            let paths = Paths::resolve_with(
                Platform::MacOs,
                Some(dir.path()),
                None,
                None,
                None,
                None,
                false,
            )
            .unwrap();
            History::open(&paths.history_file)
                .unwrap()
                .record_visit("https://example.test/", "Example")
                .unwrap();
            (Arc::new(Storage::open(paths.clone()).unwrap()), paths)
        };
        let (personal, work) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let ((personal, personal_paths), (work, work_paths)) = (open(&personal), open(&work));
        let host = tempfile::tempdir().unwrap();
        let host = Profiles::open(Paths::for_profile_root(host.path())).unwrap();
        let lease = host.services(ProfileId::DEFAULT).unwrap().lease();
        let cleanup = |selected, storage| QuitCleanup {
            profile: ProfileId::DEFAULT,
            selected,
            storage,
            lease: Arc::clone(&lease),
        };
        let failures = clear_profiles_on_quit(&[
            cleanup(BTreeSet::new(), personal),
            cleanup(BTreeSet::from([BrowsingDataKind::History]), work),
        ]);
        assert!(failures.is_empty(), "{failures:?}");
        let visits = |paths: &Paths| {
            History::open(&paths.history_file)
                .unwrap()
                .search("Example", 10)
                .unwrap()
                .len()
        };
        assert_eq!(visits(&personal_paths), 1, "Personal did not ask");
        assert_eq!(visits(&work_paths), 0, "Work asked");
    }

    #[test]
    fn each_profile_clears_engine_data_in_its_own_session() {
        let dir = tempfile::tempdir().unwrap();
        let profiles = crate::profiles::Profiles::open(
            elaris_core::paths::Paths::for_profile_root(dir.path()),
        )
        .unwrap();
        let work = profiles.registry().create("Work").unwrap();
        let services = profiles.services(work).unwrap();
        let cleanup = |profile, selected: &[BrowsingDataKind]| QuitCleanup {
            profile,
            selected: selected.iter().copied().collect(),
            storage: Arc::clone(services.storage()),
            lease: services.lease(),
        };
        assert!(
            cleanup(ProfileId::DEFAULT, &[BrowsingDataKind::History])
                .engine_data()
                .is_none()
        );
        let (scope, data) = cleanup(work, &[BrowsingDataKind::SiteData])
            .engine_data()
            .unwrap();
        assert_eq!(
            scope.unwrap().key,
            ContextKey::Persistent(work, ContainerId::DEFAULT)
        );
        assert!(data.site_data && !data.cache);
        let (scope, data) = cleanup(ProfileId::DEFAULT, &[BrowsingDataKind::Cache])
            .engine_data()
            .unwrap();
        assert!(scope.is_none() && data.cache && !data.site_data);
    }

    #[test]
    fn window_quit_hooks_clear_once_and_only_when_opted_in() {
        let on_quit = Once::new();
        let mut passes = 0;
        clear_once(&on_quit, &BTreeSet::new(), false, || passes += 1);
        assert_eq!(passes, 0);
        let selected = BTreeSet::from([BrowsingDataKind::History]);
        for _ in 0..3 {
            clear_once(&on_quit, &selected, false, || passes += 1);
        }
        assert_eq!(passes, 1);
        let unread = Once::new();
        clear_once(&unread, &BTreeSet::new(), true, || passes += 1);
        assert_eq!(
            passes, 2,
            "a profile whose choices are unknown still runs and marks cleanup"
        );
    }

    #[test]
    fn ranges_reach_back_from_now_and_all_time_has_no_start() {
        let now = UNIX_EPOCH + Duration::from_secs(30 * 24 * 60 * 60);
        assert_eq!(
            ClearRange::LastHour.since(now),
            Some(now - Duration::from_secs(3600))
        );
        assert_eq!(
            ClearRange::LastWeek.since(now),
            Some(now - Duration::from_secs(7 * 24 * 3600))
        );
        assert_eq!(ClearRange::AllTime.since(now), None);
    }

    #[test]
    fn the_dialog_needs_something_selected() {
        let mut dialog = ClearDataDialog::default();
        assert!(dialog.has_selection());
        dialog.history = false;
        dialog.engine = BrowsingData::default();
        assert!(!dialog.has_selection());
    }
}
