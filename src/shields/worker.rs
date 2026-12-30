// SPDX-License-Identifier: GPL-3.0-only

use super::{
    Arc, CString, ContentBlocking, Job, Mutex, ProfileLease, Published, Rules, manager::Manager,
    mpsc,
};
use elaris_core::context::ProfileId;
use std::time::Duration;

type State = Arc<Mutex<Published>>;

fn prepare_private(state: &State, base: &Rules) -> Option<(Arc<str>, super::Snapshot)> {
    let overlay = state.lock().unwrap().private.rules.clone();
    if overlay.is_empty() {
        return None;
    }
    let combined = [base.to_bytes(), overlay.as_bytes()].join(&b'\n');
    let rules = CString::new(combined).map_err(|_| "Invalid private filters");
    #[cfg(feature = "ladybird-bridge")]
    let rules = rules.map(Rules::private);
    Some((overlay, rules.map(Arc::new)))
}

// Only the worker replaces the base. A window can edit or clear the overlay
// during compilation, so keep the lock from the identity check through publication.
fn publish_rules(
    state: &State,
    base: Rules,
    mut private: Option<(Arc<str>, super::Snapshot)>,
) -> std::sync::MutexGuard<'_, Published> {
    let mut current = state.lock().unwrap();
    while !current.private.rules.is_empty() {
        if let Some((overlay, rules)) = private
            && Arc::ptr_eq(&overlay, &current.private.rules)
        {
            current.private.prepared = Some(rules);
            current.private.pending = false;
            break;
        }
        drop(current);
        private = prepare_private(state, &base);
        current = state.lock().unwrap();
    }
    current.rules = Some(Ok(Arc::new(base)));
    current
}

fn update_private(state: &State) {
    // A concurrent base publication may already have applied this edit.
    let current = state.lock().unwrap();
    if !current.private.pending {
        return;
    }
    let Some(Ok(base)) = current.rules.clone() else {
        return;
    };
    drop(current);
    let Some((overlay, rules)) = prepare_private(state, &base) else {
        return;
    };
    let mut current = state.lock().unwrap();
    if Arc::ptr_eq(&overlay, &current.private.rules) {
        current.private.prepared = Some(rules);
        current.private.pending = false;
        current.revision += 1;
        drop(current);
        crate::engine::wake_all_windows();
    }
}

pub(super) fn publish(
    state: &State,
    status: String,
    manager: Option<&Manager>,
    rules: Option<Rules>,
    configured: bool,
) {
    let mut current = match rules {
        Some(base) => {
            let private = prepare_private(state, &base);
            publish_rules(state, base, private)
        }
        None => state.lock().unwrap(),
    };
    if configured {
        current.configuring -= 1;
    }
    current.status = status;
    if let Some(manager) = manager {
        current.lists = manager.lists();
        current.loaded_ads.clone_from(&manager.loaded_ads);
    }
    if manager.is_none() && current.rules.is_none() {
        current.rules = Some(Err("Cannot open filter lists"));
    }
    current.revision += 1;
    drop(current);
    crate::engine::wake_all_windows();
}

fn install(
    manager: &mut Manager,
    config: &ContentBlocking,
    state: &State,
    failed: usize,
    configured: bool,
) {
    manager.ad_sources.clone_from(&config.ad_sources);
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
    let previous = state.lock().unwrap().rules.clone();
    let changed = previous
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .is_none_or(|old| old.to_bytes() != rules.as_bytes());
    if changed {
        manager.prepare(CString::new(rules).expect("validated rules"), |rules| {
            publish(state, status, Some(manager), Some(rules), configured);
        });
    } else {
        publish(state, status, Some(manager), None, configured);
    }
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

fn finish_configuration(state: &State) {
    let mut current = state.lock().unwrap();
    current.configuring -= 1;
    current.revision += 1;
    drop(current);
    crate::engine::wake_all_windows();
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
        let configured = matches!(next, Ok(Job::Configure(..)));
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
                    finish_configuration(&state);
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
                            publish(&state, "Cannot open filter lists".into(), None, None, true);
                            continue;
                        }
                    }
                }
                None
            }
            #[cfg(test)]
            Ok(Job::Barrier(done)) => {
                let _ = done.send(());
                continue;
            }
            Ok(Job::Private) => {
                update_private(&state);
                continue;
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
            publish(&state, "Updating filter lists…".into(), None, None, false);
            let result = match job {
                Job::Subscribe(url) => manager.subscribe(&url),
                Job::Import(name, rules) => manager.import(&name, &rules),
                Job::Remove(id) => manager.remove(&id),
                Job::Update(id) => manager.update(&id),
                _ => unreachable!(),
            };
            if let Err(error) = result {
                publish(&state, error, None, None, false);
                continue;
            }
        }
        if rebuild {
            install(manager, &config, &state, 0, configured);
        } else if configured {
            finish_configuration(&state);
        }
        if !config.enabled || read_only {
            continue;
        }
        if force {
            publish(&state, "Checking for updates…".into(), None, None, false);
        }
        let mut closed = false;
        let result = manager.refresh(&config.lists, config.aggressive, force, || {
            match receiver.try_recv() {
                // A picker edit leaves the active subscription and its download intact.
                Ok(Job::Private) => update_private(&state),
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
            install(manager, &config, &state, result.failed, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shields::Service;

    #[test]
    fn shields_private_picker_cannot_mask_a_failed_base() {
        let service = Service::default();
        let mut config = ContentBlocking::default();
        service
            .replace_private_filters("", "news.example###ad")
            .unwrap();
        assert_eq!(
            service.policy(&config, true).filters().unwrap().to_bytes(),
            b"news.example###ad\n"
        );

        publish(&service.state, String::new(), None, None, false);
        assert!(service.policy(&config, true).filters().is_err());
        config.enabled = false;
        assert!(
            service
                .policy(&config, true)
                .filters()
                .unwrap()
                .to_bytes()
                .is_empty()
        );
    }

    #[test]
    fn shields_private_publication_tracks_concurrent_picker_edits() {
        let service = Service::default();
        let (sender, _receiver) = mpsc::channel();
        service.sender.set(sender).unwrap();
        let rules = |s: &str| {
            let source = CString::new(s).unwrap();
            #[cfg(feature = "ladybird-bridge")]
            let source = Rules::from(source);
            source
        };
        let base = rules("||new.example^");
        let first = "news.example###first";
        let last = "news.example###last";
        publish(
            &service.state,
            String::new(),
            None,
            Some(rules("||old.example^")),
            false,
        );
        service.replace_private_filters("", first).unwrap();
        update_private(&service.state);
        let prepared = prepare_private(&service.state, &base);
        service.replace_private_filters(first, last).unwrap();
        let commit = |prepared| {
            drop(publish_rules(
                &service.state,
                rules("||new.example^"),
                prepared,
            ));
        };
        let check = |expected: &str| {
            let config = ContentBlocking::default();
            let policy = |private| service.policy(&config, private);
            assert_eq!(policy(false).filters().unwrap().to_bytes(), base.to_bytes());
            assert_eq!(
                policy(true).filters().unwrap().to_bytes(),
                expected.as_bytes()
            );
        };
        commit(prepared);
        check("||new.example^\nnews.example###last\n");
        // The edit also queued a private update. Publication already compiled it.
        let private = || {
            service
                .policy(&ContentBlocking::default(), true)
                .rules
                .unwrap()
        };
        let published = private();
        update_private(&service.state);
        assert!(Arc::ptr_eq(&published, &private()));

        let prepared = prepare_private(&service.state, &base);
        service.replace_private_filters(last, "").unwrap();
        commit(prepared);
        check("||new.example^");

        let prepared = prepare_private(&service.state, &base);
        service.replace_private_filters("", first).unwrap();
        commit(prepared);
        check("||new.example^\nnews.example###first\n");

        let prepared = prepare_private(&service.state, &base);
        service.clear_private();
        commit(prepared);
        check("||new.example^");
    }
}
