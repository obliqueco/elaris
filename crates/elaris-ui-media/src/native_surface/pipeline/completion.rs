use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signal {
    /// Parked, waiting for a submission.
    Idle,
    /// A submission arrived while parked; the worker has not entered its poll loop yet.
    Pending,
    /// The worker is inside its poll loop; `rewake` marks a submission that arrived mid-poll.
    Polling { rewake: bool },
    /// Shutdown requested or the worker exited; never poll again.
    Stopped,
}

struct Shared {
    state: Mutex<Signal>,
    condvar: Condvar,
}

/// Coalesced wakeup handle for [`CompletionWorker`]. Holding a clone (for example inside a GPU
/// completion callback) never prevents [`CompletionWorker::stop`] from joining the thread.
#[derive(Clone)]
pub(crate) struct CompletionWake {
    shared: Arc<Shared>,
}

impl CompletionWake {
    pub(crate) fn wake(&self) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match *state {
            Signal::Idle => {
                *state = Signal::Pending;
                self.shared.condvar.notify_one();
            }
            Signal::Polling { ref mut rewake } => *rewake = true,
            Signal::Pending | Signal::Stopped => {}
        }
    }

    /// Waits until `CompletionWorker::stop` or worker exit has transitioned the signal to
    /// `Stopped`.
    #[cfg(test)]
    pub(crate) fn wait_stopped(&self) {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while *state != Signal::Stopped {
            state = self.shared.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Work a completion callback has to submit, parked until it may be. A callback runs on
/// whichever thread polls the device, usually the completion thread, and a submission from
/// there that lands while the window's thread configures a surface makes wgpu refuse the
/// configuration (`elaris_ui_gpu::configure`). So nothing is submitted from a callback directly: it
/// parks the work here and flushes, and what a configure kept back the completion thread
/// flushes once the configure is done.
pub(crate) struct Parked<T> {
    waiting: Mutex<Vec<T>>,
}

impl<T> Default for Parked<T> {
    fn default() -> Self {
        Self { waiting: Mutex::new(Vec::new()) }
    }
}

impl<T> Parked<T> {
    pub(crate) fn park(&self, work: T) {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).push(work);
    }

    /// Hands everything parked to `submit`, in the order it was parked, unless `gate` says a
    /// surface is being configured. True when nothing is left parked.
    pub(crate) fn flush(&self, gate: &elaris_ui_gpu::configure::Gate, submit: impl FnOnce(Vec<T>)) -> bool {
        if self.waiting.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return true;
        }
        gate.try_submit(|| {
            let work = std::mem::take(&mut *self.waiting.lock().unwrap_or_else(|e| e.into_inner()));
            if !work.is_empty() {
                submit(work);
            }
        })
        .is_some()
    }
}

/// A frame's timestamp resolve and the queue it goes to, held weakly: a renderer that is gone
/// resolves nothing.
pub(crate) type Resolve = (std::sync::Weak<wgpu::Queue>, wgpu::CommandBuffer);

impl Parked<Resolve> {
    /// Submits the parked resolves unless a surface is being configured; true when none is left.
    pub(crate) fn submit(&self) -> bool {
        self.flush(elaris_ui_gpu::configure::gate(), |resolves| {
            for (queue, resolve) in resolves {
                if let Some(queue) = queue.upgrade() {
                    queue.submit([resolve]);
                }
            }
        })
    }
}

/// Marks the worker `Stopped` on every thread exit path (normal stop, lost device, or panic
/// unwind) so no waiter can hang.
struct ExitGuard(Arc<Shared>);

impl Drop for ExitGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = Signal::Stopped;
        self.0.condvar.notify_all();
    }
}

/// Background thread that polls a `wgpu::Device` after video submissions so completion callbacks
/// fire even after the window goes idle, and stops cleanly before the device is torn down.
pub(crate) struct CompletionWorker {
    wake: CompletionWake,
    thread: Option<JoinHandle<()>>,
}

impl CompletionWorker {
    /// Polls `device` after each wakeup, and submits the resolves a surface configure kept
    /// back (`Parked`) once it may: while one is still parked the device counts as busy, so the
    /// worker comes back for it instead of going idle.
    pub(crate) fn spawn(device: wgpu::Device, resolves: Arc<Parked<Resolve>>) -> Self {
        Self::spawn_with(move || {
            let submitted = resolves.submit();
            let status = elaris_ui_gpu::health::poll(&device, wgpu::PollType::Poll)?;
            Ok(if submitted { status } else { wgpu::PollStatus::Poll })
        })
    }

    pub(crate) fn spawn_with(
        mut poll: impl FnMut() -> Result<wgpu::PollStatus, elaris_ui_gpu::health::PollFailed> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(Signal::Idle), condvar: Condvar::new() });
        let worker_shared = shared.clone();
        let spawned = std::thread::Builder::new().name("rune-video-completion".into()).spawn(move || {
            // Declared first so `poll` (and the `wgpu::Device` it owns) drops before
            // `ExitGuard::drop` transitions to `Stopped` and notifies waiters.
            let _exit = ExitGuard(worker_shared.clone());
            run_loop(&worker_shared, &mut poll);
            drop(poll);
        });
        Self::from_spawn_result(shared, spawned)
    }

    #[cfg(test)]
    pub(crate) fn from_spawn_result_for_test(spawned: std::io::Result<JoinHandle<()>>) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(Signal::Idle), condvar: Condvar::new() });
        Self::from_spawn_result(shared, spawned)
    }

    fn from_spawn_result(shared: Arc<Shared>, spawned: std::io::Result<JoinHandle<()>>) -> Self {
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(err) => {
                static LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("rune: couldn't spawn video completion thread: {err}");
                }
                *shared.state.lock().unwrap_or_else(|e| e.into_inner()) = Signal::Stopped;
                None
            }
        };
        Self { wake: CompletionWake { shared }, thread }
    }

    pub(crate) fn wake(&self) {
        self.wake.wake();
    }

    pub(crate) fn waker(&self) -> CompletionWake {
        self.wake.clone()
    }

    /// Waits until the worker has taken a pending wakeup and entered its polling loop (or
    /// stopped).
    #[cfg(test)]
    pub(crate) fn wait_polling(&self) {
        let mut state = self.wake.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while *state == Signal::Pending {
            state = self.wake.shared.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Signals the worker to stop and joins it so no poll can race device teardown.
    /// Idempotent, unwind-safe, and safe if dropped from a callback running on the worker thread
    /// itself (in which case it signals stop without self-joining).
    pub(crate) fn stop(&mut self) {
        {
            let mut state = self.wake.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            *state = Signal::Stopped;
            self.wake.shared.condvar.notify_all();
        }
        if let Some(handle) = self.thread.take()
            && handle.thread().id() != std::thread::current().id()
        {
            handle.join().ok();
        }
    }
}

impl Drop for CompletionWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_loop(shared: &Shared, poll: &mut impl FnMut() -> Result<wgpu::PollStatus, elaris_ui_gpu::health::PollFailed>) {
    // Nonblocking poll releases wgpu's snatch lock before sleeping. A fence wait here
    // would keep that read lock and serialize queue.present's write lock behind GPU work.
    // Wakeups are coalesced; the final frame still completes after the window goes idle.
    // A lost device's work never finishes: the worker stops rather than poll it forever.
    loop {
        {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            while *state == Signal::Idle {
                state = shared.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            match *state {
                Signal::Stopped => return,
                Signal::Pending => {
                    *state = Signal::Polling { rewake: false };
                    shared.condvar.notify_all();
                }
                Signal::Polling { .. } | Signal::Idle => unreachable!(),
            }
        }
        loop {
            match poll() {
                Ok(wgpu::PollStatus::QueueEmpty) => {
                    let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    match *state {
                        Signal::Stopped => return,
                        Signal::Polling { rewake: true } => *state = Signal::Polling { rewake: false },
                        Signal::Polling { rewake: false } => {
                            *state = Signal::Idle;
                            break;
                        }
                        Signal::Idle | Signal::Pending => unreachable!(),
                    }
                }
                Ok(_) => {
                    let state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    if *state == Signal::Stopped {
                        return;
                    }
                    let (mut state, _) = shared
                        .condvar
                        .wait_timeout_while(state, Duration::from_millis(1), |s| *s != Signal::Stopped)
                        .unwrap_or_else(|e| e.into_inner());
                    if *state == Signal::Stopped {
                        return;
                    }
                    if let Signal::Polling { rewake } = &mut *state {
                        *rewake = false;
                    }
                }
                Err(_) => return,
            }
        }
    }
}

/// Callback invoked once a queued GPU wait finishes (or fails).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) type OnRead = Box<dyn FnOnce(Result<(), String>) + Send>;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum QueueState<T> {
    /// Worker is running and accepts queued items.
    Running(VecDeque<T>),
    /// Shutdown requested; no more items are accepted and the worker is finishing up.
    Stopping,
    /// Worker has released its closure, device, and queued items and is exiting.
    Stopped,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct ReadShared<T> {
    state: Mutex<QueueState<T>>,
    condvar: Condvar,
    reads: Arc<Mutex<ReadCallbacks>>,
}

#[derive(Default)]
struct ReadCallbacks {
    pending: Vec<Arc<Mutex<Option<OnRead>>>>,
    failure: Option<String>,
}

impl ReadCallbacks {
    fn register(&mut self, callback: OnRead) -> Result<Arc<Mutex<Option<OnRead>>>, (OnRead, String)> {
        if let Some(error) = &self.failure {
            return Err((callback, error.clone()));
        }
        self.pending.retain(|pending| pending.lock().unwrap_or_else(|e| e.into_inner()).is_some());
        let pending = Arc::new(Mutex::new(Some(callback)));
        self.pending.push(pending.clone());
        Ok(pending)
    }
}

fn fail_reads(reads: &Mutex<ReadCallbacks>, error: String, stop: impl FnOnce()) {
    let callbacks = {
        let mut reads = reads.lock().unwrap_or_else(|e| e.into_inner());
        reads.failure = Some(error.clone());
        let callbacks: Vec<_> = reads
            .pending
            .drain(..)
            .filter_map(|pending| pending.lock().unwrap_or_else(|e| e.into_inner()).take())
            .collect();
        // Claim every callback before teardown dispatches queue success callbacks. Keep
        // registration locked until the device can no longer read a newly failed frame.
        stop();
        callbacks
    };
    for callback in callbacks {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(Err(error.clone())))).ok();
    }
}

/// Marks a [`ReadWorker`] `Stopped` on every thread exit path (normal stop, lost device, or
/// panic unwind) after its closure, device, and any queued items have been dropped.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct ReadExitGuard<T>(Arc<ReadShared<T>>);

impl<T> Drop for ReadExitGuard<T> {
    fn drop(&mut self) {
        let pending = {
            let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
            match std::mem::replace(&mut *state, QueueState::Stopping) {
                QueueState::Running(queue) => queue,
                QueueState::Stopping | QueueState::Stopped => VecDeque::new(),
            }
        };
        // Drop any unpolled items outside the lock; catch panics so unwinding from a worker
        // panic cannot double-panic and abort the process.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(pending))).ok();
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = QueueState::Stopped;
        self.0.condvar.notify_all();
    }
}

/// Test-only probe for observing a [`ReadWorker`]'s shutdown transitions after the worker has
/// been moved to another thread to drop.
#[cfg(test)]
pub(crate) struct ReadStopProbe<T>(Arc<ReadShared<T>>);

#[cfg(test)]
impl<T> ReadStopProbe<T> {
    /// Waits until `ReadWorker::stop` or worker exit has moved the queue out of `Running`.
    pub(crate) fn wait_stopping(&self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        while matches!(*state, QueueState::Running(_)) {
            state = self.0.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Waits until the worker has transitioned to `Stopped` (after releasing its closure, device,
    /// and queued items).
    pub(crate) fn wait_stopped(&self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        while !matches!(*state, QueueState::Stopped) {
            state = self.0.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Background thread that processes queued GPU waits in FIFO order and stops and joins cleanly
/// before its `wgpu::Device` is torn down.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct ReadWorker<T: Send + 'static> {
    shared: Arc<ReadShared<T>>,
    thread: Option<JoinHandle<()>>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl<T: Send + 'static> ReadWorker<T> {
    #[cfg(test)]
    pub(crate) fn spawn(name: &str, run: impl FnMut(T) -> ControlFlow<()> + Send + 'static) -> std::io::Result<Self> {
        let mut run = run;
        Self::spawn_controlled(name, move |item, _| run(item))
    }

    fn spawn_controlled(
        name: &str,
        run: impl FnMut(T, &ReadShared<T>) -> ControlFlow<()> + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(ReadShared {
            state: Mutex::new(QueueState::Running(VecDeque::new())),
            condvar: Condvar::new(),
            reads: Arc::default(),
        });
        let worker_shared = shared.clone();
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
            // Declared first so `run` (and any `wgpu::Device` it owns) drops before
            // `ReadExitGuard::drop` transitions to `Stopped` and notifies waiters, on both
            // normal exit and panic unwind.
            let _exit = ReadExitGuard(worker_shared.clone());
            let mut run = run;
            run_queue(&worker_shared, &mut run);
            drop(run);
        })?;
        Ok(Self { shared, thread: Some(thread) })
    }

    pub(crate) fn send(&self, item: T) -> Result<(), T> {
        let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match &mut *state {
            QueueState::Running(queue) => {
                queue.push_back(item);
                self.shared.condvar.notify_one();
                Ok(())
            }
            QueueState::Stopping | QueueState::Stopped => Err(item),
        }
    }

    /// Returns a test-only probe for observing this worker's shutdown transitions after it has
    /// been moved to another thread to drop.
    #[cfg(test)]
    pub(crate) fn stop_probe(&self) -> ReadStopProbe<T> {
        ReadStopProbe(self.shared.clone())
    }

    /// Waits until the worker has transitioned to `Stopped` (after releasing its closure and
    /// device).
    #[cfg(test)]
    pub(crate) fn wait_stopped(&self) {
        self.stop_probe().wait_stopped();
    }

    /// Signals the worker to stop, discards unpolled items, and joins the thread so no wait can
    /// race device teardown. Idempotent, unwind-safe, and safe if dropped from a callback running
    /// on the worker thread itself (in which case it signals stop without self-joining).
    pub(crate) fn stop(&mut self) {
        let pending = {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            let prev = match *state {
                QueueState::Stopped => QueueState::Stopped,
                QueueState::Running(_) | QueueState::Stopping => std::mem::replace(&mut *state, QueueState::Stopping),
            };
            self.shared.condvar.notify_all();
            prev
        };
        if let Some(handle) = self.thread.take()
            && handle.thread().id() != std::thread::current().id()
        {
            handle.join().ok();
        }
        // Drop any unpolled items outside the lock and after joining; catch panics so caller
        // unwinding cannot double-panic.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(pending))).ok();
    }
}

impl<T: Send + 'static> Drop for ReadWorker<T> {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl ReadWorker<(wgpu::SubmissionIndex, OnRead)> {
    /// The queue owns the reader until completion or device teardown; the worker only polls.
    pub(crate) fn read(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        submission: wgpu::SubmissionIndex,
        on_read: OnRead,
    ) {
        let pending = self.shared.reads.lock().unwrap_or_else(|e| e.into_inner()).register(on_read);
        let pending = match pending {
            Ok(pending) => pending,
            Err((callback, error)) => {
                callback(Err(error));
                return;
            }
        };
        let completed = pending.clone();
        queue.on_submitted_work_done(move || finish_read(&completed, Ok(())));
        let device = device.clone();
        let reads = self.shared.reads.clone();
        self.send((
            submission,
            Box::new(move |result| match result {
                Ok(()) => finish_read(&pending, Ok(())),
                Err(error) => fail_reads(&reads, error, || device.destroy()),
            }),
        ))
        .ok();
    }

    /// Spawns a worker named `name` that waits on `device` for each queued submission (up to
    /// `timeout`) and calls its `OnRead` callback, exiting if the device is lost.
    pub(crate) fn spawn_device(name: &str, device: wgpu::Device, timeout: Duration) -> std::io::Result<Self> {
        Self::spawn_controlled(name, move |(submission, f): (wgpu::SubmissionIndex, OnRead), shared| {
            let done = loop {
                let done = elaris_ui_gpu::health::poll(
                    &device,
                    wgpu::PollType::Wait { submission_index: Some(submission.clone()), timeout: Some(timeout) },
                );
                if matches!(done, Err(elaris_ui_gpu::health::PollFailed::Wait(wgpu::PollError::Timeout))) {
                    if !matches!(*shared.state.lock().unwrap_or_else(|e| e.into_inner()), QueueState::Running(_)) {
                        return ControlFlow::Break(());
                    }
                    continue;
                }
                break done;
            };
            let lost = matches!(done, Err(elaris_ui_gpu::health::PollFailed::Lost));
            f(done.map(|_| ()).map_err(|e| format!("wait for the dmabuf copy: {e}")));
            if lost { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        })
    }
}

fn finish_read(pending: &Mutex<Option<OnRead>>, result: Result<(), String>) {
    let callback = pending.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(callback) = callback {
        callback(result);
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn run_queue<T>(shared: &ReadShared<T>, run: &mut impl FnMut(T, &ReadShared<T>) -> ControlFlow<()>) {
    loop {
        let item = {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match &mut *state {
                    QueueState::Stopping | QueueState::Stopped => return,
                    QueueState::Running(queue) => {
                        if let Some(item) = queue.pop_front() {
                            break item;
                        }
                        state = shared.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
                    }
                }
            }
        };
        if run(item, shared).is_break() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_surface::gpu_tests::Gpu;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn stopped_read_worker_keeps_submitted_reader_until_queue_completion() {
        let Some(gpu) = Gpu::headless_wgpu() else { return };
        let mut worker = ReadWorker::spawn_device("test-stopped-read", gpu.device.clone(), Duration::ZERO).unwrap();
        worker.stop();
        let encoder = gpu.device.create_command_encoder(&Default::default());
        let submission = gpu.queue.submit([encoder.finish()]);
        let read = Arc::new(AtomicBool::new(false));
        let completed = read.clone();
        worker.read(
            &gpu.device,
            &gpu.queue,
            submission,
            Box::new(move |result| {
                assert!(result.is_ok());
                completed.store(true, Ordering::SeqCst);
            }),
        );
        assert!(!read.load(Ordering::SeqCst));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(read.load(Ordering::SeqCst));
    }

    #[test]
    fn lost_read_calls_every_callback_even_if_one_panics() {
        let reads = Mutex::new(ReadCallbacks::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let pending: Vec<_> = (0..3)
            .map(|id| {
                let tx = tx.clone();
                let callback: OnRead = Box::new(move |result| {
                    tx.send((id, result)).unwrap();
                    if id == 0 {
                        panic!("read callback panicked");
                    }
                });
                reads.lock().unwrap().register(callback).ok().unwrap()
            })
            .collect();
        fail_reads(&reads, "device lost".into(), || {
            for pending in &pending {
                finish_read(pending, Ok(()));
            }
        });
        for id in 0..3 {
            assert_eq!(rx.try_recv().unwrap(), (id, Err("device lost".into())));
        }
        for pending in &pending {
            finish_read(pending, Ok(()));
        }
        fail_reads(&reads, "device lost again".into(), || {});
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn lost_read_fails_all_outstanding_callbacks_before_teardown_dispatches_success() {
        let stopped = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let reads = Mutex::new(ReadCallbacks::default());
        let pending: Vec<_> = (0..3)
            .map(|id| {
                let observed = stopped.clone();
                let tx = tx.clone();
                let callback: OnRead = Box::new(move |result| {
                    assert!(observed.load(Ordering::SeqCst));
                    tx.send((id, result)).unwrap();
                });
                reads.lock().unwrap().register(callback).ok().unwrap()
            })
            .collect();
        // One completed submission, one being polled, and one still queued.
        stopped.store(true, Ordering::SeqCst);
        finish_read(&pending[0], Ok(()));
        stopped.store(false, Ordering::SeqCst);
        fail_reads(&reads, "device lost".into(), || {
            stopped.store(true, Ordering::SeqCst);
            for pending in &pending {
                finish_read(pending, Ok(()));
            }
        });
        assert_eq!(rx.try_recv().unwrap(), (0, Ok(())));
        assert_eq!(rx.try_recv().unwrap(), (1, Err("device lost".into())));
        assert_eq!(rx.try_recv().unwrap(), (2, Err("device lost".into())));
        assert!(reads.lock().unwrap().register(Box::new(|_| {})).is_err());
        assert!(rx.try_recv().is_err());
    }
}
