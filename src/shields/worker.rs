// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Arc, CString, ContentBlocking, Job, Mutex, ProfileLease, Published, manager::Manager, mpsc,
};
use elaris_core::context::ProfileId;
use std::time::Duration;

type State = Arc<Mutex<Published>>;

fn publish(state: &State, status: String, manager: Option<&Manager>, rules: Option<CString>) {
    let rules = rules.and_then(|rules| {
        let previous = state.lock().unwrap().rules.clone();
        (*previous != rules).then(|| Arc::new(rules))
    });
    let mut current = state.lock().unwrap();
    current.status = status;
    if let Some(manager) = manager {
        current.lists = manager.lists();
    }
    if let Some(rules) = rules {
        current.rules = rules;
    }
    current.revision += 1;
    drop(current);
    crate::engine::wake_all_windows();
}

fn install(manager: &mut Manager, config: &ContentBlocking, state: &State, failed: usize) {
    let mut rules = manager.cached(&config.lists, config.aggressive);
    let mut skipped = manager.skipped();
    if !config.custom_filters.trim().is_empty() {
        match elaris_core::shields::prepare_rules(&config.custom_filters) {
            Ok(manual) => {
                rules.push('\n');
                rules.push_str(&manual.rules);
                skipped += manual.skipped;
            }
            Err(_) => skipped += config.custom_filters.lines().count(),
        }
    }
    let mut status = if failed > 0 {
        format!("{failed} updates failed. Using saved copies where available.")
    } else if rules.trim().is_empty() {
        "No active rules".into()
    } else {
        format!(
            "{} rules · Updates daily",
            rules.lines().filter(|l| !l.is_empty()).count()
        )
    };
    if skipped != 0 {
        status.push_str(&format!(" · {skipped} unsupported lines skipped"));
    }
    publish(state, status, Some(manager), CString::new(rules).ok());
}

fn open(lease: &ProfileLease, private: bool) -> Result<Manager, String> {
    let paths = lease.paths();
    let root = paths.application_dir.join("Shields");
    if private {
        return Manager::read_only(&root);
    }
    let settings = paths.profile_dir.join("config/Settings.json");
    let lists = paths.profile_dir.join("data/ContentBlocking/Lists");
    Manager::open(
        &root,
        (lease.id() == ProfileId::DEFAULT).then_some((&settings, &lists)),
    )
}

pub(super) fn run(lease: Arc<ProfileLease>, receiver: mpsc::Receiver<Job>, state: State) {
    let mut pending = None;
    let mut current = None;
    let mut config = ContentBlocking::default();
    let mut read_only = true;
    loop {
        let next = pending
            .take()
            .map(Ok)
            .unwrap_or_else(|| receiver.recv_timeout(Duration::from_secs(3600)));
        let mut force = false;
        let mut rebuild = true;
        let mutation = match next {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                rebuild = false;
                None
            }
            Ok(Job::Configure(mut new, private)) => {
                if private && !read_only {
                    continue;
                }
                new.disabled_sites.clear();
                rebuild = current.is_none() || new != config || (read_only && !private);
                config = new;
                if current.is_none() || (read_only && !private) {
                    read_only = private;
                    match open(&lease, private) {
                        Ok(manager) => current = Some(manager),
                        Err(_) => {
                            current = None;
                            publish(&state, "Cannot open filter lists".into(), None, None);
                            continue;
                        }
                    }
                }
                None
            }
            Ok(Job::Refresh) => {
                force = true;
                rebuild = false;
                None
            }
            Ok(job) => Some(job),
        };
        let Some(manager) = current.as_mut() else {
            continue;
        };
        if let Some(job) = mutation {
            if read_only {
                continue;
            }
            publish(&state, "Updating filter lists…".into(), None, None);
            let result = match job {
                Job::Subscribe(url) => manager.subscribe(&url),
                Job::Import(name, rules) => manager.import(&name, &rules),
                Job::Remove(id) => manager.remove(&id),
                Job::Update(id) => manager.update(&id),
                _ => unreachable!(),
            };
            if let Err(error) = result {
                publish(&state, error, None, None);
                continue;
            }
        }
        if rebuild {
            install(manager, &config, &state, 0);
        }
        if !config.enabled || read_only {
            continue;
        }
        if force {
            publish(&state, "Checking for updates…".into(), None, None);
        }
        let mut closed = false;
        let result = manager.refresh(&config.lists, config.aggressive, force, || {
            match receiver.try_recv() {
                Ok(job) => pending = Some(job),
                Err(mpsc::TryRecvError::Disconnected) => closed = true,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            closed || pending.is_some()
        });
        if closed {
            break;
        }
        if result.changed || result.failed != 0 || force {
            install(manager, &config, &state, result.failed);
        }
    }
}
