// SPDX-License-Identifier: GPL-3.0-only

//! Application-wide Linux updates. Network and staging work run on one worker.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, mpsc};
use std::time::{Duration, SystemTime};

use elaris_updater::linux::{self, AvailableUpdate, Installation, PreparedUpdate, Trust};
use elaris_updater::{Channel, Service, State, Version};

const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug)]
enum Request {
    Check,
    Download,
}

fn should_download_after_check(
    automatic_downloads: bool,
    restart: bool,
    update_found: bool,
) -> bool {
    update_found && (automatic_downloads || restart)
}

fn enqueue_check(send: &mpsc::SyncSender<Request>, queued: &mut bool) {
    if !*queued && send.try_send(Request::Check).is_ok() {
        *queued = true;
    }
}

// Through the guard's one dereference: borrowing two of its fields at once is refused by the pinned compiler.
fn enqueue_check_of(shared: &mut Shared) {
    enqueue_check(&shared.send, &mut shared.check_queued);
}

fn take_approved<T>(approved: bool, staged: Option<T>) -> Option<T> {
    if approved {
        staged
    } else {
        drop(staged);
        None
    }
}

#[derive(Clone)]
struct RefreshContext {
    trust: Trust<'static>,
    datastore: std::path::PathBuf,
    installed: Version,
    channel: Channel,
}

struct Shared {
    service: Service,
    send: mpsc::SyncSender<Request>,
    checks: bool,
    downloads: bool,
    restart: bool,
    restart_revalidated: bool,
    check_queued: bool,
    approved: bool,
    last_check: Option<SystemTime>,
    prepared: Option<(Installation, PreparedUpdate)>,
    refresh: RefreshContext,
}

static UPDATER: OnceLock<Mutex<Shared>> = OnceLock::new();
static REVISION: AtomicU64 = AtomicU64::new(0);

fn lock() -> Option<MutexGuard<'static, Shared>> {
    UPDATER.get().map(|slot| {
        slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    })
}

#[cfg(elaris_linux_update_trust)]
fn trust() -> Option<Trust<'static>> {
    Some(Trust {
        root: include_bytes!(env!("ELARIS_LINUX_ROOT_PATH")),
        repository: env!("ELARIS_LINUX_REPOSITORY"),
    })
}

#[cfg(not(elaris_linux_update_trust))]
fn trust() -> Option<Trust<'static>> {
    None
}

pub(crate) fn start(checks: bool, downloads: bool) {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        if env!("ELARIS_CHANNEL") == "alpha"
            && !cfg!(all(debug_assertions, feature = "linux-updates-test-feed"))
        {
            return;
        }
        let Some(trust) = trust() else { return };
        let channel = match env!("ELARIS_CHANNEL") {
            "alpha" => Channel::Alpha,
            "beta" => Channel::Beta,
            "stable" => Channel::Stable,
            _ => return,
        };
        let Ok(version) = env!("ELARIS_BUILD_VERSION").parse::<Version>() else {
            return;
        };
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let Ok(installation) = Installation::discover() else {
                return;
            };
            let Ok(paths) = crate::storage::Paths::resolve() else {
                return;
            };
            let directory = paths.application_dir.join(format!(
                "updates-{}-{}",
                env!("ELARIS_CHANNEL"),
                std::env::consts::ARCH
            ));
            let _ = UPDATER.set(Mutex::new(Shared {
                service: Service::new(version.clone(), channel, true),
                send,
                checks,
                downloads,
                restart: false,
                restart_revalidated: false,
                check_queued: false,
                approved: false,
                last_check: None,
                prepared: None,
                refresh: RefreshContext {
                    trust,
                    datastore: directory.clone(),
                    installed: version.clone(),
                    channel,
                },
            }));
            wake();
            run_worker(installation, trust, &directory, version, channel, receive);
        });
    });
}

fn run_worker(
    installation: Installation,
    trust: Trust<'static>,
    directory: &Path,
    installed: Version,
    channel: Channel,
    receive: mpsc::Receiver<Request>,
) {
    let mut interval = Duration::from_secs(10);
    let mut available: Option<AvailableUpdate> = None;
    let mut installation = Some(installation);
    let mut download_pending = false;
    loop {
        let request = if download_pending {
            download_pending = false;
            Ok(Request::Download)
        } else {
            receive.recv_timeout(interval)
        };
        match request {
            event @ (Ok(Request::Check) | Err(mpsc::RecvTimeoutError::Timeout)) => {
                let Some(mut shared) = lock() else { return };
                if matches!(&event, Ok(Request::Check)) {
                    shared.check_queued = false;
                }
                if event.is_err() && !shared.checks {
                    interval = CHECK_INTERVAL;
                    continue;
                }
                let op = shared.service.check();
                if let Some(op) = op {
                    drop(shared);
                    wake();
                    let result = linux::check(trust, directory, &installed, channel);
                    let mut shared = lock().expect("running updater");
                    if result.is_ok() {
                        shared.last_check = Some(SystemTime::now());
                    }
                    if !result.as_ref().is_ok_and(Option::is_some) {
                        shared.restart = false;
                    }
                    shared.service.checked(
                        op,
                        result
                            .as_ref()
                            .map(|release| {
                                release.as_ref().map(|release| release.release().clone())
                            })
                            .map_err(|error| *error),
                    );
                    available = result.ok().flatten();
                    if should_download_after_check(
                        shared.downloads,
                        shared.restart,
                        available.is_some(),
                    ) {
                        download_pending = true;
                    }
                }
                interval = CHECK_INTERVAL;
            }
            Ok(Request::Download) => {
                let Some(update) = available.take() else {
                    continue;
                };
                let Some(mut shared) = lock() else { return };
                let restart = shared.restart;
                let Some(op) = shared.service.download(restart) else {
                    continue;
                };
                let installation_for_update = shared
                    .prepared
                    .take()
                    .map(|(installation, _)| installation)
                    .or_else(|| installation.take());
                let Some(installation_for_update) = installation_for_update else {
                    shared
                        .service
                        .download_failed(op, elaris_updater::Failure::Installation);
                    shared.restart = false;
                    drop(shared);
                    wake();
                    continue;
                };
                drop(shared);
                wake();
                let total = update.release().size;
                let result = update.prepare(
                    &installation_for_update,
                    &AtomicBool::new(false),
                    |bytes| {
                        if let Some(mut shared) = lock() {
                            shared.service.progress(op, bytes);
                            if Some(bytes) == total {
                                shared.service.downloaded(op);
                            }
                        }
                        wake();
                    },
                    || {
                        if let Some(mut shared) = lock() {
                            shared.service.verified(op, Ok(()));
                        }
                        wake();
                    },
                );
                let mut shared = lock().expect("running updater");
                match result {
                    Ok(prepared) => {
                        shared.service.prepared(op, Ok(()));
                        shared.prepared = Some((installation_for_update, prepared));
                    }
                    Err(error) => {
                        installation = Some(installation_for_update);
                        shared.restart = false;
                        match shared.service.state() {
                            State::Verifying(_) => shared.service.verified(op, Err(error)),
                            State::Preparing(_) => shared.service.prepared(op, Err(error)),
                            _ => shared.service.download_failed(op, error),
                        }
                    }
                }
                drop(shared);
                wake();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

pub(crate) fn state() -> State {
    lock().map_or(State::Unsupported, |shared| shared.service.state().clone())
}

pub(crate) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub(crate) fn last_check() -> Option<SystemTime> {
    lock().and_then(|shared| shared.last_check)
}

pub(crate) fn preferences() -> (bool, bool) {
    lock().map_or((false, false), |shared| (shared.checks, shared.downloads))
}

pub(crate) fn toggle(checks: bool) {
    if let Some(mut shared) = lock() {
        if checks {
            shared.checks = !shared.checks;
        } else {
            shared.downloads = !shared.downloads;
            if shared.downloads && matches!(shared.service.state(), State::Available(_)) {
                let _ = shared.send.try_send(Request::Download);
            }
        }
    }
    wake();
}

pub(crate) fn activate() {
    let Some(mut shared) = lock() else { return };
    match shared.service.state() {
        State::Available(_) => {
            shared.restart = true;
            shared.restart_revalidated = false;
            let _ = shared.send.try_send(Request::Download);
        }
        State::Ready(_) => {
            shared.restart = true;
            shared.restart_revalidated = false;
        }
        State::Failed(_) => {
            shared.restart = true;
            enqueue_check_of(&mut shared);
        }
        State::Idle | State::UpToDate => {
            enqueue_check_of(&mut shared);
        }
        _ => return,
    }
    drop(shared);
    wake();
}

pub(crate) fn request_restart() -> bool {
    let Some(mut shared) = lock() else {
        return false;
    };
    if !shared.restart || !matches!(shared.service.state(), State::Ready(_)) {
        return false;
    }
    if shared.restart_revalidated {
        shared.restart_revalidated = false;
        return std::mem::take(&mut shared.restart);
    }
    let Some(operation) = shared.service.refresh_prepared() else {
        return false;
    };
    let refresh = shared.refresh.clone();
    drop(shared);

    let thread = std::thread::Builder::new()
        .name("elaris-update-revalidate".to_owned())
        .spawn(move || refresh_staged_update(operation, refresh));
    if thread.is_err() {
        complete_prepared_refresh(operation, Err(elaris_updater::Failure::Check));
    }
    wake();
    false
}

fn refresh_staged_update(operation: elaris_updater::Operation, refresh: RefreshContext) {
    let result = linux::check(
        refresh.trust,
        &refresh.datastore,
        &refresh.installed,
        refresh.channel,
    )
    .and_then(|update| update.ok_or(elaris_updater::Failure::Verification));
    let result = result.and_then(|update| {
        let mut shared = lock().ok_or(elaris_updater::Failure::Installation)?;
        shared
            .prepared
            .as_mut()
            .map(|(_, prepared)| prepared.refresh_metadata(update))
            .unwrap_or(Err(elaris_updater::Failure::Installation))
    });
    complete_prepared_refresh(operation, result);
}

fn complete_prepared_refresh(
    operation: elaris_updater::Operation,
    result: Result<(), elaris_updater::Failure>,
) {
    if let Some(mut shared) = lock() {
        if result.is_err() {
            shared.restart = false;
            shared.restart_revalidated = false;
        } else {
            shared.restart_revalidated = true;
        }
        shared.service.prepared(operation, result);
    }
    wake();
}

pub(crate) fn approve_restart() -> bool {
    let Some(mut shared) = lock() else {
        return false;
    };
    if shared.service.install().is_none() {
        return false;
    }
    shared.approved = true;
    true
}

pub(crate) fn cancel_install() {
    if let Some(mut shared) = lock() {
        shared.approved = false;
        shared.restart_revalidated = false;
    }
}

pub(crate) fn finish() {
    let prepared = lock().and_then(|mut shared| {
        let staged = shared.prepared.take();
        take_approved(shared.approved, staged)
    });
    if let Some((installation, prepared)) = prepared {
        match linux::replace_after_shutdown(&installation, prepared) {
            Ok(installed) => {
                if installed.durability_warning() {
                    elaris_core::log::error!(
                        "lifecycle",
                        "update was installed, but filesystem sync failed; keeping the previous image for recovery."
                    );
                }
                // Relaunching has effects, so it runs whether or not the message prints.
                let relaunch = installed.relaunch();
                elaris_core::log::error!("lifecycle", "update relaunch failed: {relaunch}");
            }
            Err(error) => {
                elaris_core::log::error!("lifecycle", "update could not be installed: {error:?}");
                let relaunch = installation.relaunch();
                elaris_core::log::error!("lifecycle", "relaunch failed: {relaunch}");
            }
        }
    }
}

fn wake() {
    REVISION.fetch_add(1, Ordering::Release);
    crate::engine::wake_all_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_retry_downloads_even_when_another_check_is_queued() {
        let (send, _receive) = mpsc::sync_channel(1);
        let mut queued = false;
        enqueue_check(&send, &mut queued);
        enqueue_check(&send, &mut queued);
        assert!(queued);
        assert!(should_download_after_check(false, true, true));
        assert!(!should_download_after_check(false, true, false));
        assert!(!should_download_after_check(false, false, true));
    }

    #[test]
    fn unapproved_quit_drops_staged_update_files() {
        let stage = tempfile::tempdir().unwrap();
        let path = stage.path().to_owned();
        let staged = take_approved(false, Some(stage));
        assert!(staged.is_none());
        assert!(!path.exists());
    }
}

thread_local! {
    static QUIT_WINDOWS: std::cell::RefCell<std::collections::HashMap<u64, elaris_ui::AppHandle<super::AppState>>> = Default::default();
    static QUIT_PENDING: std::cell::RefCell<Option<std::collections::HashSet<u64>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn register_window(id: u64, handle: elaris_ui::AppHandle<super::AppState>) {
    cancel_preflight();
    QUIT_WINDOWS.with(|windows| windows.borrow_mut().insert(id, handle));
}

pub(crate) fn unregister_window(id: u64) {
    QUIT_WINDOWS.with(|windows| windows.borrow_mut().remove(&id));
    if QUIT_PENDING.with(|pending| {
        pending
            .borrow()
            .as_ref()
            .is_some_and(|ids| ids.contains(&id))
    }) {
        cancel_preflight();
    }
}

pub(super) fn preflight_restart() {
    if QUIT_PENDING.with(|pending| pending.borrow().is_some()) {
        return;
    }
    let windows = QUIT_WINDOWS.with(|windows| windows.borrow().clone());
    if windows.is_empty() {
        return;
    }
    QUIT_PENDING.with(|pending| *pending.borrow_mut() = Some(windows.keys().copied().collect()));
    for handle in windows.into_values() {
        handle.update(|state, tx| {
            if QUIT_PENDING.with(|pending| pending.borrow().is_some()) {
                state.request_quit_close(tx);
            }
        });
    }
}

pub(super) fn window_approved(id: u64, tx: &mut elaris_ui::Tx) {
    let finished = QUIT_PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        let Some(windows) = pending.as_mut() else {
            return false;
        };
        let finished = windows.remove(&id) && windows.is_empty();
        if finished {
            *pending = None;
        }
        finished
    });
    if finished && approve_restart() {
        tx.quit();
    }
}

pub(super) fn cancel_preflight() {
    QUIT_PENDING.with(|pending| *pending.borrow_mut() = None);
}
