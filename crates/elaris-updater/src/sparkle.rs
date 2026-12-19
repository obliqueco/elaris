// SPDX-License-Identifier: GPL-3.0-only

//! Main-thread Sparkle driver and shared update state.

use crate::{Channel, Failure, Operation, Release, Service, State, Version};
use std::ffi::{CStr, CString, c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

type Event = extern "C" fn(c_int, *const c_char, u64) -> bool;

// In declaration order with the C event enum in native/sparkle.m.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Callback {
    Checking,
    Found,
    DownloadStarted,
    ExpectedSize,
    Data,
    Extracting,
    Preparing,
    Ready,
    Installing,
    UpToDate,
    Failed,
    ResumedReady,
    Finished,
}

impl Callback {
    fn from_ffi(kind: c_int) -> Option<Self> {
        use Callback::*;
        const TYPES: [Callback; 13] = [
            Checking,
            Found,
            DownloadStarted,
            ExpectedSize,
            Data,
            Extracting,
            Preparing,
            Ready,
            Installing,
            UpToDate,
            Failed,
            ResumedReady,
            Finished,
        ];
        TYPES.get(usize::try_from(kind).ok()?).copied()
    }
}

unsafe extern "C" {
    fn elaris_sparkle_start(event: Event, installed_version: *const c_char) -> bool;
    fn elaris_sparkle_check();
    fn elaris_sparkle_download();
    fn elaris_sparkle_install() -> bool;
    fn elaris_sparkle_preference(checks: bool) -> bool;
    fn elaris_sparkle_toggle(checks: bool);
}

struct Driver {
    service: Service,
    operation: Option<Operation>,
    received: u64,
    published: u64,
    last_check: Option<std::time::SystemTime>,
}

static DRIVER: OnceLock<Mutex<Driver>> = OnceLock::new();
static NOTIFY: OnceLock<fn()> = OnceLock::new();
static REVISION: AtomicU64 = AtomicU64::new(0);

pub fn start(version: &str, channel: &str, notify: fn()) {
    let (Ok(version), Some(channel)) = (version.parse::<Version>(), channel_from_name(channel))
    else {
        return;
    };
    if channel == Channel::Alpha && !cfg!(all(debug_assertions, feature = "sparkle-test-feed")) {
        return;
    }
    let Ok(bundle_version) = CString::new(version.to_string()) else {
        return;
    };
    let _ = NOTIFY.set(notify);
    if DRIVER
        .set(Mutex::new(Driver {
            service: Service::new(version, channel, true),
            operation: None,
            received: 0,
            published: 0,
            last_check: None,
        }))
        .is_err()
    {
        return;
    }
    // SAFETY: the bridge checks the main thread, invokes a static callback, and reads the
    // version string during this call.
    if !unsafe { elaris_sparkle_start(event, bundle_version.as_ptr()) } {
        let mut driver = lock().expect("registered driver");
        driver.service.state = State::Unsupported;
    }
    wake();
}

fn channel_from_name(channel: &str) -> Option<Channel> {
    match channel {
        "alpha" => Some(Channel::Alpha),
        "beta" => Some(Channel::Beta),
        "stable" => Some(Channel::Stable),
        _ => None,
    }
}

fn lock() -> Option<std::sync::MutexGuard<'static, Driver>> {
    DRIVER.get().map(|mutex| {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    })
}

pub fn state() -> State {
    lock().map_or(State::Unsupported, |driver| driver.service.state().clone())
}

pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub fn last_check() -> Option<std::time::SystemTime> {
    lock().and_then(|driver| driver.last_check)
}

pub fn preferences() -> (bool, bool) {
    // SAFETY: no address is passed and the bridge checks the main thread.
    unsafe {
        (
            elaris_sparkle_preference(true),
            elaris_sparkle_preference(false),
        )
    }
}

pub fn toggle(checks: bool) {
    // SAFETY: no address is passed and the bridge checks the main thread.
    unsafe { elaris_sparkle_toggle(checks) };
    wake();
}

pub fn activate() {
    match state() {
        State::Idle | State::UpToDate | State::Failed(_) => {
            // SAFETY: the bridge checks the main thread and whether a check can start.
            unsafe { elaris_sparkle_check() };
        }
        State::Available(_) => {
            if let Some(mut driver) = lock() {
                driver.begin_download(true);
            }
            // SAFETY: the bridge checks the main thread and consumes the outstanding reply once.
            unsafe { elaris_sparkle_download() };
            wake();
        }
        State::Ready(_) => install(false),
        _ => {}
    }
}

pub fn installation_pending() -> bool {
    lock().is_some_and(|driver| driver.service.state == State::Installing)
}

pub fn termination_cancelled() {
    let Some(mut driver) = lock() else { return };
    if driver.service.state == State::Installing
        && let Some(release) = driver.service.installed_candidate.take()
    {
        driver.service.state = State::Ready(release);
        drop(driver);
        wake();
    }
}

pub fn install(consent_required: bool) {
    let Some(mut driver) = lock() else { return };
    if consent_required && !driver.service.restart_requested() {
        return;
    }
    let Some(operation) = driver.service.install() else {
        return;
    };
    driver.operation = Some(operation);
    drop(driver);
    // SAFETY: main thread and outstanding reply or retry handler are checked by the bridge.
    if unsafe { elaris_sparkle_install() } {
        wake();
    } else {
        termination_cancelled();
    }
}

extern "C" fn event(kind: c_int, version: *const c_char, amount: u64) -> bool {
    let Some(mut driver) = lock() else {
        return false;
    };
    let Some(kind) = Callback::from_ffi(kind) else {
        return false;
    };
    let version = if kind == Callback::Found && !version.is_null() {
        // SAFETY: only Found supplies a pointer, to an NSString UTF-8 representation valid
        // throughout the synchronous callback. The data is parsed before returning.
        unsafe { CStr::from_ptr(version) }
            .to_str()
            .ok()
            .and_then(|value| value.parse().ok())
    } else {
        None
    };
    let (accepted, changed) = driver.handle(kind, version, amount);
    drop(driver);
    if changed {
        wake();
    }
    accepted
}

impl Driver {
    fn begin_download(&mut self, restart: bool) {
        if let Some(operation) = self.service.download(restart) {
            self.operation = Some(operation);
            self.received = 0;
            self.published = 0;
        }
    }

    fn handle(&mut self, kind: Callback, version: Option<Version>, amount: u64) -> (bool, bool) {
        if kind == Callback::Checking {
            if self.service.state == State::Checking {
                return (true, false);
            }
            let Some(operation) = self.service.check() else {
                return (false, false);
            };
            self.operation = Some(operation);
            return (true, true);
        }
        let Some(op) = self.operation else {
            return (false, false);
        };
        match kind {
            Callback::Found => {
                let release_channel = version.as_ref().and_then(Channel::classify);
                self.service.checked(
                    op,
                    Ok(version
                        .zip(release_channel)
                        .map(|(version, channel)| Release {
                            version,
                            channel,
                            size: (amount != 0).then_some(amount),
                            notes: String::new(),
                        })),
                );
                self.last_check = Some(std::time::SystemTime::now());
                return (matches!(self.service.state, State::Available(_)), true);
            }
            Callback::DownloadStarted => self.begin_download(false),
            Callback::ExpectedSize => {
                if let State::Downloading { release, .. } = &mut self.service.state {
                    release.size = (amount != 0).then_some(amount);
                }
            }
            Callback::Data => {
                self.received = self.received.saturating_add(amount);
                if let State::Downloading { release, .. } = &self.service.state {
                    let step = release.size.map_or(u64::MAX, |size| (size / 100).max(1));
                    if self.received.saturating_sub(self.published) >= step {
                        self.service.progress(op, self.received);
                        self.published = self.received;
                        return (true, true);
                    }
                }
                return (true, false);
            }
            Callback::Extracting => self.service.downloaded(op),
            Callback::Preparing => self.service.verified(op, Ok(())),
            Callback::Ready => {
                self.service.verified(op, Ok(()));
                self.service.prepared(op, Ok(()));
            }
            Callback::Installing => {}
            Callback::UpToDate => {
                self.last_check = Some(std::time::SystemTime::now());
                self.service.checked(op, Ok(None));
            }
            Callback::Failed => {
                let failure = match self.service.state {
                    State::Downloading { .. } => Failure::Download,
                    State::Verifying(_) => Failure::Verification,
                    State::Preparing(_) | State::Ready(_) | State::Installing => {
                        Failure::Installation
                    }
                    State::Failed(_) => return (true, false),
                    _ => Failure::Check,
                };
                self.service.restart_requested = false;
                self.service.installed_candidate = None;
                self.service.state = State::Failed(failure);
                self.operation = None;
            }
            Callback::ResumedReady => {
                if let State::Available(release) = &self.service.state {
                    self.service.state = State::Ready(release.clone());
                }
            }
            Callback::Finished => {
                if self.service.state == State::Checking {
                    self.service.checked(op, Ok(None));
                }
            }
            Callback::Checking => unreachable!("checking handled before the operation is read"),
        }
        (true, true)
    }
}

fn wake() {
    REVISION.fetch_add(1, Ordering::Release);
    if let Some(notify) = NOTIFY.get() {
        notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn driver() -> Driver {
        Driver {
            service: Service::new("0.1.0-alpha.5".parse().unwrap(), Channel::Alpha, true),
            operation: None,
            received: 0,
            published: 0,
            last_check: None,
        }
    }

    fn available(driver: &mut Driver, size: u64) {
        assert_eq!(driver.handle(Callback::Checking, None, 0), (true, true));
        assert_eq!(driver.handle(Callback::Checking, None, 0), (true, false));
        assert_eq!(
            driver.handle(
                Callback::Found,
                Some("0.1.0-alpha.6".parse().unwrap()),
                size
            ),
            (true, true)
        );
    }

    #[test]
    fn native_progress_and_restart_consent() {
        for user_requested in [false, true] {
            let mut driver = driver();
            available(&mut driver, 0);
            if user_requested {
                driver.begin_download(true);
            }
            driver.handle(Callback::DownloadStarted, None, 0);
            assert_eq!(driver.handle(Callback::Data, None, 100), (true, false));
            assert!(
                matches!(driver.service.state(), State::Downloading { release, .. } if release.size.is_none())
            );
            driver.handle(Callback::ExpectedSize, None, 1000);
            assert_eq!(driver.handle(Callback::Data, None, 100), (true, true));
            assert!(matches!(
                driver.service.state(),
                State::Downloading { bytes: 200, .. }
            ));
            driver.handle(Callback::Extracting, None, 0);
            assert!(matches!(driver.service.state(), State::Verifying(_)));
            driver.handle(Callback::Preparing, None, 0);
            assert!(matches!(driver.service.state(), State::Preparing(_)));
            driver.handle(Callback::Ready, None, 0);
            assert!(matches!(driver.service.state(), State::Ready(_)));
            assert_eq!(driver.service.restart_requested(), user_requested);
        }
    }

    #[test]
    fn native_rejection_clears_consent_and_allows_retry() {
        let mut driver = driver();
        available(&mut driver, 1000);
        driver.begin_download(true);
        driver.handle(Callback::Extracting, None, 0);
        driver.handle(Callback::Failed, None, 0);
        assert_eq!(
            driver.service.state(),
            &State::Failed(Failure::Verification)
        );
        assert!(!driver.service.restart_requested());
        assert_eq!(driver.handle(Callback::Ready, None, 0), (false, false));
        available(&mut driver, 1000);
    }

    #[test]
    fn cross_channel_item_never_enters_download() {
        let mut driver = driver();
        driver.handle(Callback::Checking, None, 0);
        assert_eq!(
            driver.handle(Callback::Found, Some("0.1.0-beta.1".parse().unwrap()), 100),
            (false, true)
        );
        assert!(!matches!(driver.service.state(), State::Available(_)));
    }
}

#[cfg(feature = "sparkle-test-feed")]
pub fn fixture_probe(version: &str, channel: &str) -> bool {
    unsafe extern "C" {
        fn elaris_sparkle_fixture_init();
        fn elaris_sparkle_fixture_pump();
        fn elaris_sparkle_fixture_discard();
        fn elaris_sparkle_fixture_busy() -> bool;
    }

    // SAFETY: this fixture runs on the main thread with no windows.
    unsafe { elaris_sparkle_fixture_init() };
    start(version, channel, || {});
    // SAFETY: the fixture entry point calls this on the process main thread.
    unsafe { elaris_sparkle_check() };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    loop {
        match state() {
            State::Ready(_) => {
                // SAFETY: main-thread bridge consumes the fixture's pending reply.
                unsafe { elaris_sparkle_fixture_discard() };
                // The response is queued by Sparkle. Keep the host alive until the update
                // session ends so process termination cannot race the cancellation.
                while unsafe { elaris_sparkle_fixture_busy() } {
                    if std::time::Instant::now() >= deadline {
                        eprintln!("Sparkle fixture cancellation did not finish");
                        return false;
                    }
                    unsafe { elaris_sparkle_fixture_pump() };
                }
                for _ in 0..10 {
                    unsafe { elaris_sparkle_fixture_pump() };
                }
                return true;
            }
            State::Available(_) => {
                if let Some(mut driver) = lock() {
                    driver.begin_download(false);
                }
                // SAFETY: main-thread bridge consumes the fixture's pending offer.
                unsafe { elaris_sparkle_download() };
            }
            State::Failed(_) | State::Unsupported | State::UpToDate => {
                eprintln!("Sparkle fixture probe stopped in {:?}", state());
                return false;
            }
            _ => {}
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("Sparkle fixture probe timed out in {:?}", state());
            return false;
        }
        // SAFETY: the fixture entry point is on the main thread and never creates app windows.
        unsafe { elaris_sparkle_fixture_pump() };
    }
}
