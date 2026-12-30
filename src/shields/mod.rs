// SPDX-License-Identifier: GPL-3.0-only

mod manager;
mod worker;

use elaris::engine_api::CustomContentBlockerList;
use elaris_core::profiles::ProfileLease;
use elaris_core::settings::{AdSource, ContentBlocking};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Site {
    pub enabled: bool,
    pub excluded: bool,
    pub paused: bool,
    pub aggressive: bool,
    pub blocked: Option<u64>,
    /// The page did not load or its process ended, which the engine can't pin on a blocked request.
    pub failed: bool,
    pub logging: bool,
    pub log: Vec<String>,
    pub picker: bool,
    pub hidden: bool,
}

impl Site {
    /// Whether pausing Shields could fix a page that looks broken: it loaded, and Shields blocked
    /// something on it.
    pub fn suggests_pause(&self) -> bool {
        self.enabled
            && !self.excluded
            && !self.paused
            && !self.failed
            && self.blocked.is_some_and(|count| count > 0)
    }
}

impl std::fmt::Debug for Site {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Site")
            .field("enabled", &self.enabled)
            .field("blocked", &self.blocked)
            .field("logging", &self.logging)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    ToggleSite,
    TogglePause,
    ToggleLog,
    Pick,
    Restore,
    Settings,
}

#[cfg(feature = "ladybird-bridge")]
use elaris::ladybird::ShieldsRules as Rules;
#[cfg(not(feature = "ladybird-bridge"))]
type Rules = CString;

// The runtime keeps session settings across idle retirement. Reclaim prepared files
// when a service goes away without walking every profile on every engine tick.
#[cfg(feature = "ladybird-bridge")]
pub(crate) static RETIRED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[derive(Clone, Default)]
pub(crate) struct Owner(Option<std::sync::Weak<Lifetime>>);

impl PartialEq for Owner {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}
impl Eq for Owner {}

type Snapshot = Result<Arc<Rules>, &'static str>;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    pub enabled: bool,
    pub exceptions: Vec<String>,
    pub rules: Snapshot,
    pub owner: Owner,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: false,
            exceptions: Vec::new(),
            rules: Ok(Arc::default()),
            owner: Owner::default(),
        }
    }
}

impl Policy {
    #[cfg(feature = "ladybird-bridge")]
    pub(crate) fn release_if_retired(&mut self) {
        if self
            .owner
            .0
            .as_ref()
            .is_some_and(|owner| owner.strong_count() == 0)
        {
            self.rules = Err("Filter service retired");
            self.exceptions.clear();
        }
    }

    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub fn filters(&self) -> Result<&Rules, &'static str> {
        self.rules.as_deref().map_err(|error| *error)
    }
}

impl std::fmt::Debug for Policy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Policy")
            .field("enabled", &self.enabled)
            .field("exceptions", &self.exceptions.len())
            .field("ready", &self.rules.is_ok())
            .finish()
    }
}

pub(crate) enum Job {
    Configure(ContentBlocking, bool),
    Subscribe(String),
    Import(String, String),
    Remove(String),
    Update(String),
    Refresh,
    Private,
    #[cfg(test)]
    Barrier(mpsc::SyncSender<()>),
}

#[derive(Default)]
struct Published {
    configuring: usize,
    revision: u64,
    rules: Option<Snapshot>,
    lists: Vec<CustomContentBlockerList>,
    loaded_ads: BTreeMap<AdSource, usize>,
    status: String,
    pauses: [BTreeSet<String>; 2],
    private: PrivateFilters,
}

/// Filters added in private windows. They live only in memory, until the last one closes.
#[derive(Default)]
struct PrivateFilters {
    text: String,
    rules: Arc<str>,
    prepared: Option<Snapshot>,
    pending: bool,
}

#[derive(Default)]
pub(crate) struct Service {
    owner: Arc<Lifetime>,
    sender: OnceLock<mpsc::Sender<Job>>,
    state: Arc<Mutex<Published>>,
}

#[derive(Default)]
struct Lifetime;

#[cfg(feature = "ladybird-bridge")]
impl Drop for Lifetime {
    fn drop(&mut self) {
        RETIRED.store(true, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct Window {
    #[cfg(feature = "ladybird-bridge")]
    pub starting: Option<crate::engine::Engine>,
    pub next_poll: Option<Instant>,
    pub status: String,
    pub loaded_ads: BTreeMap<AdSource, usize>,
    revision: u64,
}

impl Window {
    /// Forgets what was read, for a window about to follow another profile's service.
    pub fn rebind(&mut self) {
        *self = Self {
            #[cfg(feature = "ladybird-bridge")]
            starting: self.starting.take(),
            ..Default::default()
        };
    }
}

impl Service {
    pub fn configure(&self, lease: Arc<ProfileLease>, config: &ContentBlocking, private: bool) {
        if private && self.sender.get().is_some() {
            return;
        }
        self.sender.get_or_init(|| {
            let (sender, receiver) = mpsc::channel();
            let state = Arc::clone(&self.state);
            if std::thread::Builder::new()
                .name("shields".into())
                .spawn(move || worker::run(lease, receiver, state))
                .is_err()
            {
                let mut state = self.state.lock().unwrap();
                state.status = "Cannot start the filter updater".into();
                state.rules = Some(Err("Cannot start the filter updater"));
                state.revision += 1;
            }
            sender
        });
        self.submit(Job::Configure(config.clone(), private));
    }

    pub fn started(&self) -> bool {
        self.sender.get().is_some()
    }

    /// Whether the saved filters, or a failure to read them, have been published.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub fn ready(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.configuring == 0 && state.rules.is_some()
    }

    /// A completed load can still be a failure. Keep the profile's first views
    /// pending until its policy can actually be installed.
    pub fn can_open(&self, enabled: bool) -> bool {
        if !self.started() {
            return true;
        }
        let state = self.state.lock().unwrap();
        state.configuring == 0
            && state
                .rules
                .as_ref()
                .is_some_and(|rules| !enabled || rules.is_ok())
    }

    /// A failed service can support a disabled session, but cannot turn it on.
    pub fn failure(&self) -> Option<&'static str> {
        let state = self.state.lock().unwrap();
        state.rules.as_ref()?.as_ref().err().copied()
    }

    pub fn submit(&self, job: Job) -> bool {
        let Some(sender) = self.sender.get() else {
            return false;
        };
        // Count under the publication lock so a slow first build can't release a window
        // while a newer list selection is already queued.
        if matches!(job, Job::Configure(..)) {
            let mut state = self.state.lock().unwrap();
            if sender.send(job).is_err() {
                return false;
            }
            state.configuring += 1;
            return true;
        }
        sender.send(job).is_ok()
    }

    pub fn paused(&self, private: bool, host: &str) -> bool {
        self.state.lock().unwrap().pauses[usize::from(private)].contains(host)
    }

    pub fn pause(&self, private: bool, host: String) {
        let mut state = self.state.lock().unwrap();
        let paused = &mut state.pauses[usize::from(private)];
        if !paused.remove(&host) {
            paused.insert(host);
        }
        state.revision += 1;
        drop(state);
        crate::engine::wake_all_windows();
    }

    pub fn private_filters(&self) -> String {
        self.state.lock().unwrap().private.text.clone()
    }

    pub fn private_filters_are(&self, text: &str) -> bool {
        self.state.lock().unwrap().private.text == text
    }

    /// Replaces the filters of private windows if they are still `original`.
    pub fn replace_private_filters(&self, original: &str, filters: &str) -> Result<(), String> {
        let rules = elaris_core::shields::prepare_rules(filters)?.rules;
        let mut state = self.state.lock().unwrap();
        if state.private.text != original {
            return Err("Filters changed. Review the current rules before trying again.".into());
        }
        let pending = !rules.is_empty() && self.started();
        if pending && !self.submit(Job::Private) {
            return Err("Cannot update private filters".into());
        }
        state.private.pending = pending;
        state.private.text = filters.to_owned();
        state.private.rules = rules.into();
        if state.private.rules.is_empty() {
            state.private.prepared = None;
        } else if !pending {
            // UI-only windows have no worker or saved lists.
            let source = CString::new(state.private.rules.as_bytes())
                .map_err(|_| "Invalid private filters")?;
            #[cfg(feature = "ladybird-bridge")]
            let source = Rules::from(source);
            state.private.prepared = Some(Ok(Arc::new(source)));
        }
        state.revision += 1;
        drop(state);
        crate::engine::wake_all_windows();
        Ok(())
    }

    pub fn clear_private(&self) {
        let mut state = self.state.lock().unwrap();
        state.pauses[1].clear();
        state.private = PrivateFilters::default();
    }

    pub fn policy(&self, config: &ContentBlocking, private: bool) -> Policy {
        let state = self.state.lock().unwrap();
        let mut rules = if self.sender.get().is_none() && state.rules.is_none() {
            Policy::default().rules
        } else {
            state
                .rules
                .clone()
                .unwrap_or(Err("Filter lists are not ready"))
        };
        if private
            && rules.is_ok()
            && let Some(prepared) = &state.private.prepared
        {
            rules = prepared.clone();
        }
        if !config.enabled && rules.is_err() {
            rules = Ok(Arc::default());
        }
        Policy {
            enabled: config.enabled,
            owner: Owner(Some(Arc::downgrade(&self.owner))),
            exceptions: config
                .disabled_sites
                .union(&state.pauses[usize::from(private)])
                .cloned()
                .collect(),
            rules,
        }
    }

    pub fn poll(&self, window: &mut Window, lists: &mut Vec<CustomContentBlockerList>) -> bool {
        let state = self.state.lock().unwrap();
        // A new window can poll the shared policy before its on-ready callback asks to
        // start the engine. An already published policy must satisfy that request too.
        #[cfg(feature = "ladybird-bridge")]
        let starting_with_policy = window.starting.is_some() && state.rules.is_some();
        #[cfg(not(feature = "ladybird-bridge"))]
        let starting_with_policy = false;
        if state.revision == window.revision && !starting_with_policy {
            return false;
        }
        window.revision = state.revision;
        window.status.clone_from(&state.status);
        window.loaded_ads.clone_from(&state.loaded_ads);
        lists.clone_from(&state.lists);
        true
    }
}

#[cfg(all(test, feature = "ladybird-bridge"))]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn starting_a_window_after_it_polled_the_policy_does_not_wait_for_another_revision() {
        let service = Service::default();
        let mut window = Window::default();
        let mut lists = Vec::new();
        // A window waiting on the first publication must not start with an empty policy.
        window.starting = Some(crate::engine::Engine::fake().0);
        assert!(!service.poll(&mut window, &mut lists));

        // A window may observe an existing profile's policy before its on-ready callback.
        window.starting = None;
        worker::publish(
            &service.state,
            String::new(),
            None,
            Some(Rules::default()),
            false,
        );
        assert!(service.poll(&mut window, &mut lists));
        assert!(!service.poll(&mut window, &mut lists));
        window.starting = Some(crate::engine::Engine::fake().0);
        assert!(service.poll(&mut window, &mut lists));
        // Consuming the start request must not keep producing change notifications.
        window.starting = None;
        assert!(!service.poll(&mut window, &mut lists));
    }

    #[test]
    fn first_load_waits_for_changes_queued_during_compilation() {
        let service = Service::default();
        let (sender, _receiver) = mpsc::channel();
        service.sender.set(sender).unwrap();
        for aggressive in [false, true] {
            let config = ContentBlocking {
                aggressive,
                ..Default::default()
            };
            assert!(service.submit(Job::Configure(config, false)));
        }
        for ready in [false, true] {
            worker::publish(
                &service.state,
                String::new(),
                None,
                Some(Rules::default()),
                true,
            );
            assert_eq!(service.ready(), ready);
        }
    }

    #[test]
    fn policies_never_wait_on_the_worker() {
        let service = Service::default();
        let _ = service.sender.set(mpsc::channel().0);
        service.pause(false, "paused.example".into());
        let early = service.policy(&ContentBlocking::default(), false);
        assert!(!service.ready());
        assert!(early.filters().is_err());

        let publish = |text: &str| {
            worker::publish(
                &service.state,
                String::new(),
                None,
                Some(CString::new(text).unwrap().into()),
                false,
            );
        };
        publish("||ads.example^");
        assert!(service.ready());
        let first = service.policy(&ContentBlocking::default(), false);
        publish("||other.example^");
        assert_eq!(first.filters().unwrap().to_bytes(), b"||ads.example^");
        let updated = service.policy(&ContentBlocking::default(), false);
        assert_eq!(updated.filters().unwrap().to_bytes(), b"||other.example^");
    }

    #[test]
    fn only_disabled_shields_can_open_after_a_failed_first_publication() {
        let service = Service::default();
        let _ = service.sender.set(mpsc::channel().0);
        worker::publish(
            &service.state,
            "Cannot open filter lists".into(),
            None,
            None,
            false,
        );
        assert!(service.ready());
        let disabled = ContentBlocking {
            enabled: false,
            ..Default::default()
        };
        assert!(service.policy(&disabled, false).filters().is_ok());
        assert!(
            service
                .policy(&ContentBlocking::default(), false)
                .filters()
                .is_err()
        );
    }

    #[test]
    fn retired_profiles_release_the_saved_snapshot_and_require_a_new_policy() {
        let service = Service::default();
        let mut policy = service.policy(&ContentBlocking::default(), false);
        let saved = Arc::downgrade(policy.rules.as_ref().unwrap());
        policy.release_if_retired();
        assert!(saved.upgrade().is_some());
        drop(service);
        policy.release_if_retired();
        assert!(saved.upgrade().is_none());
        assert!(policy.filters().is_err());
    }

    #[test]
    fn policy_combines_saved_exceptions_with_temporary_pauses() {
        let service = Service::default();
        service.state.lock().unwrap().rules =
            Some(Ok(Arc::new(CString::new("||ads.example^").unwrap().into())));
        service.pause(false, "paused.example".into());

        let config = ContentBlocking {
            enabled: true,
            aggressive: false,
            disabled_sites: BTreeSet::from(["excluded.example".into()]),
            lists: BTreeSet::new(),
            ad_sources: BTreeSet::new(),
            custom_filters: String::new(),
        };
        let policy = service.policy(&config, false);

        assert!(policy.enabled);
        assert_eq!(
            policy.exceptions,
            vec!["excluded.example".to_owned(), "paused.example".to_owned()]
        );
        assert_eq!(policy.filters().unwrap().to_bytes(), b"||ads.example^");
    }
}
