// SPDX-License-Identifier: GPL-3.0-only

//! The engine thread: starting it, its loop, and finishing it as the process exits.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::backend::{Backend, Interrupted};
use super::{
    Command, Engine, Notify, SessionCommand, SharedUpdates, Update, Wake, drain, drain_for_runtime,
};

use elaris_core::context::ContextKey;
use elaris_core::downloads::{DownloadId, Status, Update as DownloadUpdate};
use elaris_core::perf::{self, Stage};

/// How many times in a row the engine is restarted before it stays down.
const MAX_RESTARTS: u32 = 3;
/// How long to wait before each restart, so Ladybird's helper processes have gone.
const RESTART_DELAY: Duration = Duration::from_millis(750);
/// How long a run must last before a failure after it counts as a first one again.
const HEALTHY_RUN: Duration = Duration::from_secs(60);

/// Why a transfer or an action on one failed when no engine is left to carry it out.
const ENGINE_LOST: &str = "The web engine stopped";

/// The waker for the current backend, which a restart replaces.
type WakerSlot<B> = Arc<Mutex<Option<<B as Backend>::Waker>>>;

/// What the process needs to finish the engine as it exits, once the windows have gone and nothing
/// is seen to wait. Ladybird allows one application per process, so there is at most one engine.
struct Running {
    thread: JoinHandle<()>,
    commands: Sender<Command>,
    wake: Wake,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> i32;
    fn _exit(status: i32) -> !;
}

/// How long a quit waits for the engine. Ladybird can fail to stop when a helper process is already
/// wedged, and a quit must still end.
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);

impl Running {
    /// Stops the engine if the browser has not, and waits for its thread. Returns false if it is
    /// still running after `limit`.
    fn finish(self, limit: Duration) -> bool {
        // The browser may have queued a shutdown already. Repeating it is safe, and covers exits
        // that did not run its quit hook.
        request_shutdown(&self.commands, &self.wake);
        let (finished, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _ = self.thread.join();
            let _ = finished.send(());
        });
        receive.recv_timeout(limit).is_ok()
    }
}

/// Finishes the engine, then runs `last`. Ladybird writes the cookies and HSTS policies of its last
/// 30 seconds only as it stops, so every quit must come through here before the process ends. If the
/// engine does not stop in time, the process ends after `last`, as Ladybird's statics cannot be torn
/// down under it. Finishing again only runs `last`.
pub(super) fn finish(last: impl FnOnce()) {
    let running = RUNNING
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    let finished = running.is_none_or(|running| running.finish(FINISH_TIMEOUT));
    last();
    if !finished {
        eprintln!("Elaris: engine shutdown timed out; terminating");
        // SAFETY: `_exit` ends the process without running anything of this process's.
        unsafe { _exit(1) };
    }
}

/// Finishes the engine on an exit that did not, so its helper processes exit and no Ladybird code
/// is running when the process tears down Ladybird's statics. Exit handlers run in reverse order of
/// registration, so this runs before those, which Ladybird registered as it started, earlier than
/// this. A normal quit skips exit handlers and calls [`finish`] itself.
extern "C" fn finish_at_exit() {
    finish(|| {});
}

/// Wake the engine if startup has installed its waker. Otherwise the queued command is seen
/// before the engine's first wait.
fn wake(wake_handle: &Wake) {
    if let Some(wake) = wake_handle.get() {
        wake();
    }
}

/// Recheck every view when the shared Wayland buffer queue fails between frames.
#[cfg(target_os = "linux")]
pub(super) fn wake_running() {
    if let Some(running) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        wake(&running.wake);
    }
}

fn request_shutdown(commands: &Sender<Command>, wake_handle: &Wake) {
    if commands.send(Command::Shutdown).is_ok() {
        wake(wake_handle);
    }
}

pub(super) fn start<B: Backend>(
    notify: Notify,
    startup: super::backend::Startup,
) -> Result<Engine, String> {
    let (commands, received) = channel();
    let (sender, updates) = channel();
    let wake = Wake::default();
    let updates = Arc::new(SharedUpdates {
        tab_memory: Default::default(),
        extension_icons: Mutex::default(),
        extension_bindings: Mutex::default(),
        first_new_tab: std::sync::OnceLock::new(),
        pending: Mutex::new(super::PendingUpdates::new(updates)),
        restarts: Mutex::default(),
        failure: Mutex::default(),
        forgetting: Mutex::default(),
        deleted: Mutex::default(),
        interrupted: startup.interrupted.clone(),
    });
    let thread = {
        let wake = Arc::clone(&wake);
        let updates = Arc::clone(&updates);
        std::thread::Builder::new()
            .name("elaris-engine".to_owned())
            .spawn(move || run::<B>(&received, &sender, &updates, &wake, notify, startup))
            .map_err(|e| format!("cannot start the engine thread: {e}"))?
    };
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running {
        thread,
        commands: commands.clone(),
        wake: Arc::clone(&wake),
    });
    static AT_EXIT: Once = Once::new();
    // SAFETY: `finish_at_exit` is a plain function that stays valid for the process.
    AT_EXIT.call_once(|| unsafe {
        atexit(finish_at_exit);
    });
    Ok(Engine {
        commands,
        waiting_for_shields: false,
        owner: super::Owner::DEFAULT,
        lease: None,
        ownership: Default::default(),
        application: false,
        generation: Arc::default(),
        updates,
        wake,
    })
}

/// The engine thread: starts the backend, runs its work as it comes, between commands, and closes
/// every view gracefully however it stops. When the backend fails or the thread panics, it starts
/// Ladybird again, up to [`MAX_RESTARTS`] times in a row, and counts each in `shared` for the
/// windows to open their tabs again. Past that it reports the failure and stops.
fn run<B: Backend>(
    commands: &Receiver<Command>,
    updates: &Sender<Update>,
    shared: &SharedUpdates,
    wake: &Wake,
    notify: Notify,
    mut startup: super::backend::Startup,
) {
    let transfers = Transfers::default();
    let report = |mut update| {
        shared.tab_memory.reported(&mut update);
        transfers.reported(&update);
        let tab = super::update_tab(&update);
        if updates.send(update).is_ok() {
            notify(tab);
        }
    };
    let slot = WakerSlot::<B>::default();
    let mut failures = 0;
    let mut restarting = false;
    loop {
        let started = Instant::now();
        let failure = match crate::startup_perf::measure_once("ladybird_runtime_start", || {
            start_runtime::<B>(&startup)
        }) {
            Ok((mut runtime, download_directory_error)) => {
                crate::startup_perf::mark_once("ladybird_runtime_ready");
                elaris_core::log::info!(
                    "engine",
                    "web engine ready in {:?}{}",
                    started.elapsed(),
                    if restarting { " after a restart" } else { "" }
                );
                if let Some(error) = download_directory_error {
                    report(Update::DownloadDirectoryFailed(error, ContextKey::DEFAULT));
                }
                if restarting {
                    if !begin_generation(commands, shared, &report) {
                        runtime.close();
                        return;
                    }
                    report(Update::ExtensionIcon(None));
                    report(Update::ExtensionBindings(Default::default()));
                }
                startup.options.restore_session_cookies = true;
                // Read here, as a lock taken among the arguments would be held while it serves.
                let generation = shared.restarts().count;
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    serve(
                        &mut runtime,
                        commands,
                        generation,
                        &transfers,
                        &slot,
                        wake,
                        &report,
                    )
                }));
                #[cfg(target_os = "macos")]
                crate::platform::macos::dock_tag::queue_progress(Default::default());
                // Closing lets go of the profiles, and one may be deleted from then on, which
                // forgets only what is already noted.
                if !matches!(outcome, Ok(Ok(()))) {
                    shared.backend_stopped();
                    transfers.fail(&startup.interrupted, &report);
                }
                // A panic can leave the backend half-closed, so closing it must not take the thread down.
                let _ = catch_unwind(AssertUnwindSafe(|| runtime.close()));
                match outcome {
                    Ok(Ok(())) => return,
                    Ok(Err(error)) => error,
                    Err(panic) => format!("the web engine panicked: {}", panic_message(&*panic)),
                }
            }
            Err(error) => {
                shared.backend_stopped();
                error
            }
        };
        // A failed launch counts too: what was queued for it is dropped while waiting to try again.
        restarting = true;
        transfers.fail(&startup.interrupted, &report);
        if started.elapsed() >= HEALTHY_RUN {
            failures = 0;
        }
        failures += 1;
        elaris_core::log::error!(
            "engine",
            "the web engine stopped ({failures} in a row, {MAX_RESTARTS} restarts allowed): {failure}"
        );
        if failures > MAX_RESTARTS || !pause(commands, RESTART_DELAY, &report) {
            drain(commands, |command| {
                if let Some(failed) = refusal(&command) {
                    report(failed);
                }
            });
            report(Update::Failed(failure));
            return;
        }
        elaris_core::log::info!("engine", "restarting the web engine in {RESTART_DELAY:?}");
    }
}

/// The transfers the running engine took on and has not finished, with the last it said of each.
#[derive(Default)]
struct Transfers(RefCell<BTreeMap<DownloadId, (ContextKey, Option<DownloadUpdate>)>>);

impl Transfers {
    /// Notes a transfer the engine is about to be asked for.
    fn asked(&self, command: &Command) {
        if let Some(Update::DownloadStartFailed(id, _, key)) = refusal(command) {
            self.0.borrow_mut().insert(id, (key, None));
        }
    }

    fn reported(&self, update: &Update) {
        match update {
            Update::Download(id, update, key) if update.status.is_active() => {
                let known = (*key, Some(update.clone()));
                self.0.borrow_mut().insert(*id, known);
            }
            Update::Download(id, ..) | Update::DownloadStartFailed(id, ..) => {
                self.0.borrow_mut().remove(id);
            }
            Update::PrivateDownloadsForgotten(profile) => {
                let forgotten = ContextKey::Private(*profile);
                self.0.borrow_mut().retain(|_, (key, _)| *key != forgotten);
            }
            _ => {}
        }
    }

    /// Fails what the engine that has just gone left unfinished, which nothing else reports, and
    /// notes in `interrupted` what the next one may resume.
    fn fail(&self, interrupted: &Interrupted, report: &impl Fn(Update)) {
        for (id, (key, last)) in self.0.take() {
            report(match last {
                Some(last) => {
                    interrupted.insert(key, id, &last);
                    let failed = DownloadUpdate {
                        status: Status::Failed,
                        error: Some(ENGINE_LOST.to_owned()),
                        retrying: false,
                        announced: false,
                        ..last
                    };
                    Update::Download(id, failed, key)
                }
                None => Update::DownloadStartFailed(id, ENGINE_LOST.to_owned(), key),
            });
        }
    }
}

/// What to report of a download command dropped before an engine read it, to the context that sent
/// it. Nothing for any other command: a window sends settings and opens its views again.
fn refusal(command: &Command) -> Option<Update> {
    let error = || ENGINE_LOST.to_owned();
    match command {
        Command::StartDownload(id, _) => Some(Update::DownloadStartFailed(
            *id,
            error(),
            ContextKey::DEFAULT,
        )),
        Command::DownloadAction(id, _, key) => {
            Some(Update::DownloadActionFailed(*id, error(), *key))
        }
        Command::InSession(scope, SessionCommand::Start(id, _)) => {
            Some(Update::DownloadStartFailed(*id, error(), scope.key))
        }
        Command::InSession(scope, SessionCommand::Action(id, _)) => {
            Some(Update::DownloadActionFailed(*id, error(), scope.key))
        }
        _ => None,
    }
}

/// Drops whatever is queued, which names views the old backend had, and counts the restart, both
/// before another command can be queued. The windows open their views again once they see the count
/// change. Reports the restart, after the downloads it dropped and before the new engine reports
/// anything. Returns false if the browser shut the engine down meanwhile.
fn begin_generation(
    commands: &Receiver<Command>,
    shared: &SharedUpdates,
    report: &impl Fn(Update),
) -> bool {
    let mut failed = Vec::new();
    let restarted = {
        let mut restarts = shared.restarts();
        if !drain(commands, |command| failed.extend(refusal(&command))) {
            return false;
        }
        restarts.begin()
    };
    shared.tab_memory.reset();
    failed.into_iter().for_each(report);
    report(Update::Restarted(restarted));
    true
}

/// Starts the backend, turning a panic while it starts into an error.
fn start_runtime<B: Backend>(
    startup: &super::backend::Startup,
) -> Result<(B, Option<String>), String> {
    catch_unwind(AssertUnwindSafe(|| B::launch(startup))).unwrap_or_else(|panic| {
        Err(format!(
            "the web engine panicked while starting: {}",
            panic_message(&*panic)
        ))
    })
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown cause")
}

/// Waits `delay` for a restart, reporting false if the browser shut the engine down meanwhile.
fn pause(commands: &Receiver<Command>, delay: Duration, report: &impl Fn(Update)) -> bool {
    std::thread::sleep(delay);
    drain(commands, |command| {
        if let Some(failed) = refusal(&command) {
            report(failed);
        }
    })
}

/// Applies commands and runs the backend until the browser shuts it down or the backend fails.
fn serve<B: Backend>(
    runtime: &mut B,
    commands: &Receiver<Command>,
    generation: u64,
    transfers: &Transfers,
    slot: &WakerSlot<B>,
    wake: &Wake,
    report: &impl Fn(Update),
) -> Result<(), String> {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(runtime.waker()?);
    // The wake handle is set once and reaches whichever backend is running.
    if wake.get().is_none() {
        let slot = Arc::clone(slot);
        let _ = wake.set(Box::new(move || {
            if let Some(waker) = &*slot.lock().unwrap_or_else(|e| e.into_inner()) {
                B::wake(waker);
            }
        }));
    }
    #[cfg(target_os = "macos")]
    let mut progress = elaris_core::downloads::PublicProgress::default();
    loop {
        // A shutdown or a closed channel stops the loop before another blocking wait.
        let running = drain_for_runtime(commands, generation, |command| {
            transfers.asked(&command);
            if let Some(update) = runtime.apply(command) {
                report(update);
            }
        });
        if !running {
            return Ok(());
        }
        runtime.wait()?;
        let events = perf::time(Stage::Pump, || runtime.handle_events());
        #[cfg(target_os = "macos")]
        if events
            .iter()
            .any(|event| matches!(event, Update::Download(..)))
        {
            let next = runtime.public_download_progress();
            if next != progress {
                progress = next;
                crate::platform::macos::dock_tag::queue_progress(progress);
            }
        }
        super::report_runtime_events(events, report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use elaris_core::downloads::Request;

    fn transfer(status: Status) -> DownloadUpdate {
        DownloadUpdate {
            filename: "big.iso".into(),
            source_url: "https://example.com/big.iso".into(),
            destination: Some("/downloads/big.iso".into()),
            status,
            bytes_downloaded: 1,
            total_bytes: None,
            error: None,
            private: false,
            can_resume: true,
            retrying: true,
            announced: true,
            native_id: 1,
        }
    }

    /// What [`Flaky`] saw and does, kept per thread because a backend is made from nothing.
    #[derive(Default)]
    struct Script {
        engine: Option<Engine>,
        restored_cookies: Vec<bool>,
        waits: u32,
        announced: Option<DownloadId>,
        asked: Option<DownloadId>,
    }

    thread_local! {
        static SCRIPT: RefCell<Script> = RefCell::default();
    }

    /// A backend whose first launch fails, whose second dies with two transfers unfinished, and
    /// whose third is shut down.
    struct Flaky;

    impl Backend for Flaky {
        type Waker = ();
        fn wake((): &()) {}

        fn launch(
            startup: &crate::engine::backend::Startup,
        ) -> Result<(Self, Option<String>), String> {
            SCRIPT.with_borrow_mut(|script| {
                script
                    .restored_cookies
                    .push(startup.options.restore_session_cookies);
                match script.restored_cookies.len() {
                    1 => Err("no launch".to_owned()),
                    _ => Ok((Self, None)),
                }
            })
        }

        fn waker(&mut self) -> Result<(), String> {
            Ok(())
        }

        fn apply(&mut self, _: Command) -> Option<Update> {
            None
        }

        fn wait(&mut self) -> Result<(), String> {
            SCRIPT.with_borrow_mut(|script| {
                let engine = script.engine.as_ref().unwrap();
                script.waits += 1;
                match script.waits {
                    1 => {
                        engine.notice_restart();
                        let request = Request::new("https://example.com/asked.zip");
                        engine.send(Command::StartDownload(script.asked.unwrap(), request));
                    }
                    2 => {}
                    3 => return Err("died".to_owned()),
                    _ => engine.shut_down(),
                }
                Ok(())
            })
        }

        fn handle_events(&mut self) -> Vec<Update> {
            SCRIPT.with_borrow(|script| match script.waits {
                1 => vec![Update::Download(
                    script.announced.unwrap(),
                    transfer(Status::Downloading),
                    ContextKey::DEFAULT,
                )],
                _ => Vec::new(),
            })
        }

        #[cfg(target_os = "macos")]
        fn public_download_progress(&self) -> elaris_core::downloads::PublicProgress {
            Default::default()
        }

        /// The failed one's profile is deleted as soon as closing lets go of it.
        fn close(self) {
            SCRIPT.with_borrow(|script| {
                if script.waits == 3 {
                    let updates = &script.engine.as_ref().unwrap().updates;
                    updates
                        .interrupted
                        .forget_profile(ContextKey::DEFAULT.profile());
                }
            });
        }
    }

    /// A launch that fails is an attempt like any other: windows open their tabs again after it,
    /// and no download is left waiting for an engine that is gone.
    #[test]
    fn every_failed_attempt_starts_a_generation_and_fails_its_downloads() {
        let (engine, fake) = Engine::fake();
        let [queued, announced, asked] = [(); 3].map(|()| DownloadId::next().unwrap());
        engine.send(Command::StartDownload(
            queued,
            Request::new("https://example.com/queued.zip"),
        ));
        SCRIPT.set(Script {
            engine: Some(engine.clone()),
            announced: Some(announced),
            asked: Some(asked),
            ..Default::default()
        });
        let startup = crate::engine::backend::Startup {
            profile: Default::default(),
            download_directory: None,
            options: Default::default(),
            cookie_sessions: Default::default(),
            interrupted: engine.updates.interrupted.clone(),
        };
        let (updates, received) = channel();
        run::<Flaky>(
            &fake.commands,
            &updates,
            &engine.updates,
            &Wake::default(),
            |_| {},
            startup,
        );

        // Only a launch that worked makes the next one keep the session's cookies.
        let cookies = SCRIPT.with_borrow(|script| script.restored_cookies.clone());
        assert_eq!(cookies, [false, false, true]);
        assert_eq!(engine.restarts(), 2);
        let restored = DownloadUpdate {
            status: Status::Paused,
            ..transfer(Status::Downloading)
        };
        assert_eq!(
            engine
                .updates
                .interrupted
                .take(ContextKey::DEFAULT, &restored),
            None,
            "a profile deleted while the engine closes leaves nothing to resume"
        );
        let told: Vec<String> = received
            .try_iter()
            .filter_map(|update| match update {
                Update::Restarted(count) => Some(format!("restart {count}")),
                Update::DownloadStartFailed(id, ..) => Some(format!("start {}", id.get())),
                Update::Download(id, update, _) => {
                    assert_eq!(update.error.is_some(), update.status == Status::Failed);
                    Some(format!("{:?} {}", update.status, id.get()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            told,
            [
                format!("start {}", queued.get()),
                "restart 1".to_owned(),
                format!("Downloading {}", announced.get()),
                format!("Failed {}", announced.get()),
                format!("start {}", asked.get()),
                "restart 2".to_owned(),
            ]
        );
    }

    /// Nothing of a private session its profile has forgotten is kept, or told of again when the
    /// engine fails. Every other context's transfers are.
    #[test]
    fn forgotten_private_transfers_are_not_failed_with_the_engine() {
        use elaris_core::context::{ContainerId, ProfileId};

        let work = crate::profiles::other_profile_id();
        let keys = [
            ContextKey::Private(work),
            ContextKey::Private(ProfileId::DEFAULT),
            ContextKey::Persistent(work, ContainerId::DEFAULT),
        ];
        let ids = keys.map(|_| DownloadId::next().unwrap());
        let transfers = Transfers::default();
        for (id, key) in ids.into_iter().zip(keys) {
            transfers.reported(&Update::Download(id, transfer(Status::Downloading), key));
        }
        transfers.reported(&Update::PrivateDownloadsForgotten(work));
        assert!(!transfers.0.borrow().contains_key(&ids[0]));

        let told = RefCell::new(Vec::new());
        transfers.fail(&Interrupted::default(), &|update| {
            told.borrow_mut().push(update)
        });
        let failed: Vec<_> = told
            .borrow()
            .iter()
            .map(|update| match update {
                Update::Download(id, update, key) if update.status == Status::Failed => (*id, *key),
                _ => panic!("only failed transfers are told of"),
            })
            .collect();
        assert_eq!(failed, [(ids[1], keys[1]), (ids[2], keys[2])]);
    }

    /// Only the transfer that ended with the engine gets its identifier back: its session, number,
    /// address and file all have to match, and it is given back once.
    #[test]
    fn a_transfer_the_engine_restores_keeps_its_identifier() {
        use elaris_core::context::{ContainerId, ProfileId};

        let work =
            ContextKey::Persistent(crate::profiles::other_profile_id(), ContainerId::DEFAULT);
        let private = ContextKey::Private(ProfileId::DEFAULT);
        let numbered = |native_id| DownloadUpdate {
            native_id,
            ..transfer(Status::Downloading)
        };
        let restored = |native_id| DownloadUpdate {
            status: Status::Paused,
            ..numbered(native_id)
        };
        let ids = [(); 6].map(|()| DownloadId::next().unwrap());
        let transfers = Transfers::default();
        for (id, update, key) in [
            (ids[0], numbered(1), ContextKey::DEFAULT),
            (ids[1], numbered(1), work),
            (ids[2], numbered(2), ContextKey::DEFAULT),
            (ids[3], numbered(3), ContextKey::DEFAULT),
            (
                ids[4],
                DownloadUpdate {
                    private: true,
                    ..numbered(4)
                },
                private,
            ),
            (
                ids[5],
                DownloadUpdate {
                    can_resume: false,
                    ..numbered(5)
                },
                ContextKey::DEFAULT,
            ),
        ] {
            transfers.reported(&Update::Download(id, update, key));
        }
        let interrupted = Interrupted::default();
        transfers.fail(&interrupted, &|_| {});

        let take = |key, update: DownloadUpdate| interrupted.take(key, &update);
        assert_eq!(take(work, restored(1)), Some(ids[1]));
        assert_eq!(take(ContextKey::DEFAULT, restored(1)), Some(ids[0]));
        assert_eq!(take(ContextKey::DEFAULT, restored(1)), None);
        // A number given to another transfer is not waited for any more.
        let other = DownloadUpdate {
            source_url: "https://example.com/other.iso".into(),
            ..restored(2)
        };
        assert_eq!(take(ContextKey::DEFAULT, other), None);
        assert_eq!(take(ContextKey::DEFAULT, restored(2)), None);
        interrupted.forget(ContextKey::DEFAULT, 3);
        assert_eq!(take(ContextKey::DEFAULT, restored(3)), None);
        assert_eq!(take(private, restored(4)), None);
        assert_eq!(take(ContextKey::DEFAULT, restored(5)), None);
    }

    /// A transfer whose session did not bring it back is not waited for once that session has
    /// reported, while another profile's still is.
    #[test]
    fn an_unmatched_transfer_is_forgotten_with_its_own_session_only() {
        use elaris_core::context::ContainerId;

        let work =
            ContextKey::Persistent(crate::profiles::other_profile_id(), ContainerId::DEFAULT);
        let restored = DownloadUpdate {
            status: Status::Paused,
            ..transfer(Status::Downloading)
        };
        let ids = [(); 2].map(|()| DownloadId::next().unwrap());
        let interrupted = Interrupted::default();
        for (key, id) in [ContextKey::DEFAULT, work].into_iter().zip(ids) {
            interrupted.insert(key, id, &transfer(Status::Downloading));
        }
        interrupted.settle(ContextKey::DEFAULT);
        assert_eq!(interrupted.take(ContextKey::DEFAULT, &restored), None);
        assert_eq!(interrupted.take(work, &restored), Some(ids[1]));
    }

    /// The sessions of a deleted profile never open again, so nothing else would drop the
    /// address and path of what they were downloading.
    #[test]
    fn a_deleted_profiles_interrupted_transfers_are_forgotten_in_every_container() {
        use elaris_core::context::ContainerId;

        let work = crate::profiles::other_profile_id();
        let interrupted = Interrupted::default();
        let keys = [
            ContextKey::Persistent(work, ContainerId::DEFAULT),
            ContextKey::Persistent(work, ContainerId::from_raw(2).unwrap()),
            ContextKey::DEFAULT,
        ];
        let ids = keys.map(|_| DownloadId::next().unwrap());
        for (key, id) in keys.into_iter().zip(ids) {
            interrupted.insert(key, id, &transfer(Status::Downloading));
        }
        interrupted.forget_profile(work);
        let restored = DownloadUpdate {
            status: Status::Paused,
            ..transfer(Status::Downloading)
        };
        assert_eq!(
            keys.map(|key| interrupted.take(key, &restored)),
            [None, None, Some(ids[2])]
        );
    }

    #[test]
    fn a_restart_answers_the_downloads_it_drops_to_their_own_context() {
        let (engine, fake) = Engine::fake();
        let ids = [(); 2].map(|()| DownloadId::next().unwrap());
        let private = engine.in_mode(true);
        engine.send(Command::StartDownload(
            ids[0],
            Request::new("https://example.com/a.zip"),
        ));
        private.send(Command::DownloadAction(
            ids[1],
            crate::engine::DownloadAction::Cancel,
            private.context(),
        ));
        let told = RefCell::new(Vec::new());
        let report = |update| told.borrow_mut().push(update);
        assert!(begin_generation(&fake.commands, &engine.updates, &report));
        assert!(matches!(
            &told.borrow()[..],
            [
                Update::DownloadStartFailed(start, _, ContextKey::DEFAULT),
                Update::DownloadActionFailed(action, _, ContextKey::Private(_)),
                Update::Restarted(1),
            ] if [*start, *action] == ids
        ));
    }

    #[test]
    fn shutdown_wakes_a_waiting_engine_and_joins_cleanly() {
        let (commands, received) = channel();
        let wake: Wake = Arc::new(std::sync::OnceLock::new());
        let woke = Arc::new(AtomicBool::new(false));
        let wake_flag = Arc::clone(&woke);
        assert!(
            wake.set(Box::new(move || wake_flag.store(true, Ordering::SeqCst)))
                .is_ok()
        );

        let thread = std::thread::spawn(move || {
            received.recv_timeout(Duration::from_secs(1)).unwrap();
            !drain(&received, |_| {})
        });
        request_shutdown(&commands, &wake);
        assert!(woke.load(Ordering::SeqCst));
        assert!(!thread.join().unwrap());
    }

    #[test]
    fn no_view_command_from_before_a_restart_reaches_the_new_engine() {
        use crate::engine::{Surface, ViewCommand};
        use crate::tab::TabId;

        let (engine, fake) = Engine::fake();
        let window = engine.for_browser();
        let tab = TabId::next();
        window.open(tab, Surface::default(), false, 60.0.into());

        let sending = Arc::new(AtomicBool::new(true));
        let sender = {
            let (window, sending) = (window.clone(), Arc::clone(&sending));
            std::thread::spawn(move || {
                while sending.load(Ordering::SeqCst) {
                    window.send(Command::View(tab, ViewCommand::Reload));
                    window.open(tab, Surface::default(), false, 60.0.into());
                }
            })
        };
        std::thread::sleep(Duration::from_millis(5));
        assert!(begin_generation(&fake.commands, &engine.updates, &|_| {}));
        std::thread::sleep(Duration::from_millis(5));
        sending.store(false, Ordering::SeqCst);
        sender.join().unwrap();
        assert!(fake.commands.try_recv().is_err());

        // Settings still reach it, and views once the window has noticed.
        window.send(Command::ColorScheme(true));
        assert!(matches!(
            fake.commands.try_recv(),
            Ok(Command::ColorScheme(true))
        ));
        assert!(window.notice_restart());
        assert!(!window.notice_restart());
        window.open(tab, Surface::default(), false, 60.0.into());
        assert!(matches!(fake.commands.try_recv(), Ok(Command::Open(..))));
        // Another window's handle has not noticed.
        assert!(!engine.try_send(Command::View(tab, ViewCommand::Reload)));
    }

    /// The request may still be queued as the engine fails, or be read and never answered.
    #[test]
    fn a_restart_settles_the_private_downloads_asked_to_be_forgotten() {
        use elaris_core::context::{ContextKey, ProfileId};
        use elaris_core::downloads::DownloadId;

        for read in [false, true] {
            let (engine, fake) = Engine::fake();
            let private = engine.in_mode(true);
            let report = |update| fake.updates.send(update).unwrap();
            let transfer = || {
                report(Update::DownloadStartFailed(
                    DownloadId::next().unwrap(),
                    "failed".into(),
                    ContextKey::Private(ProfileId::DEFAULT),
                ));
            };
            private.forget_private_downloads();
            if read {
                assert_eq!(fake.commands.try_iter().count(), 1);
            }
            transfer();
            assert!(begin_generation(&fake.commands, &engine.updates, &report));
            transfer();
            assert!(private.notice_restart());
            assert_eq!(
                private.updates_for(Vec::new, true).len(),
                1,
                "only the new engine's is listed (command read: {read})"
            );

            // One asked of the new engine still waits for its answer.
            private.forget_private_downloads();
            transfer();
            assert!(private.updates_for(Vec::new, true).is_empty());
            report(Update::PrivateDownloadsForgotten(ProfileId::DEFAULT));
            transfer();
            assert_eq!(private.updates_for(Vec::new, true).len(), 1);
        }
    }

    /// The window can ask the restarted engine to forget before anyone reads that it restarted.
    #[test]
    fn a_restart_leaves_later_requests_to_forget_waiting() {
        let (engine, fake) = Engine::fake();
        let private = engine.in_mode(true);
        private.forget_private_downloads();
        let late = std::cell::Cell::new(None);
        let hold = |update| late.set(Some(update));
        assert!(begin_generation(&fake.commands, &engine.updates, &hold));
        assert!(private.notice_restart());
        private.forget_private_downloads();
        fake.updates.send(late.take().unwrap()).unwrap();
        assert!(private.updates_for(Vec::new, true).is_empty());
        assert_eq!(
            engine.updates.forgetting().values().collect::<Vec<_>>(),
            [&vec![private.generation()]]
        );
    }

    #[test]
    fn finishing_waits_for_what_the_engine_saves_as_it_stops() {
        let (commands, received) = channel();
        let saved = Arc::new(AtomicBool::new(false));
        let saving = Arc::clone(&saved);
        let thread = std::thread::spawn(move || {
            assert!(matches!(received.recv(), Ok(Command::Shutdown)));
            std::thread::sleep(Duration::from_millis(50));
            saving.store(true, Ordering::SeqCst);
        });
        let running = Running {
            thread,
            commands,
            wake: Wake::default(),
        };
        assert!(running.finish(Duration::from_secs(10)));
        assert!(saved.load(Ordering::SeqCst));
    }

    #[test]
    fn finishing_gives_up_on_an_engine_that_does_not_stop() {
        let (commands, _received) = channel();
        let (release, wedged) = channel::<()>();
        let running = Running {
            thread: std::thread::spawn(move || {
                let _ = wedged.recv();
            }),
            commands,
            wake: Wake::default(),
        };
        assert!(!running.finish(Duration::from_millis(20)));
        drop(release);
    }

    #[test]
    fn shutdown_before_waker_installation_stays_queued() {
        let (commands, received) = channel();
        let wake: Wake = Arc::new(std::sync::OnceLock::new());
        request_shutdown(&commands, &wake);
        assert!(matches!(received.try_recv(), Ok(Command::Shutdown)));
    }
}
