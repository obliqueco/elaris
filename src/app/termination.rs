// SPDX-License-Identifier: GPL-3.0-only

//! Quit on SIGTERM through the normal session-saving path. The handler sets a flag and writes
//! a byte to a nonblocking pipe. A watcher blocks on the pipe and wakes the event loop.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);
static WRITE_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_sigterm(_: i32) {
    REQUESTED.store(true, Ordering::SeqCst);
    let fd = WRITE_FD.load(Ordering::Relaxed);
    // SAFETY: errno is thread-local. write is async-signal-safe and the descriptor is
    // nonblocking and kept open for the lifetime of the installed handler, or -1 without a
    // pipe, which write refuses with EBADF.
    unsafe {
        #[cfg(target_os = "linux")]
        let errno = libc::__errno_location();
        #[cfg(target_os = "macos")]
        let errno = libc::__error();
        let saved = *errno;
        let byte = 1_u8;
        while libc::write(fd, (&byte as *const u8).cast(), 1) < 0 && *errno == libc::EINTR {}
        // A full pipe already has a wake queued; the flag still records this signal.
        *errno = saved;
    }
}

fn wake_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [-1; 2];
    // SAFETY: pipe initializes both descriptors on success; OwnedFd then owns them.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) < 0 {
            return Err(io::Error::last_os_error());
        }
        let read = OwnedFd::from_raw_fd(fds[0]);
        let write = OwnedFd::from_raw_fd(fds[1]);
        for fd in [&read, &write] {
            if libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        if libc::fcntl(write.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((read, write))
    }
}

/// Routes SIGTERM to the app. `wake` must wake the event loop, so the next poll can see the request.
pub(crate) fn install(wake: impl Fn() + Send + 'static) {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(move || install_with(wake_pipe(), wake));
}

/// Without a pipe the handler still records the request, and a thread checks for it every
/// 250 ms to wake the event loop.
fn install_with(pipe: io::Result<(OwnedFd, OwnedFd)>, wake: impl Fn() + Send + 'static) {
    let pipe = pipe
        .inspect_err(|error| {
            elaris_core::log::warn!("lifecycle", "cannot wake on SIGTERM: {error}")
        })
        .ok();
    if let Some((_, write)) = &pipe {
        WRITE_FD.store(write.as_raw_fd(), Ordering::Relaxed);
    }
    // SAFETY: the handler uses only atomics and async-signal-safe operations. sigemptyset
    // initializes the mask; sigaction copies this structure before returning.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_sigterm as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) < 0 {
            WRITE_FD.store(-1, Ordering::Relaxed);
            elaris_core::log::warn!(
                "lifecycle",
                "cannot handle SIGTERM: {}",
                io::Error::last_os_error()
            );
            return;
        }
    }
    let Some((read, write)) = pipe else {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if REQUESTED.load(Ordering::SeqCst) {
                    wake();
                }
            }
        });
        return;
    };
    // The handler remains installed until exit, so neither descriptor may be reused.
    let _ = write.into_raw_fd();
    let read = read.into_raw_fd();
    std::thread::spawn(move || {
        let mut bytes = [0_u8; 64];
        loop {
            // SAFETY: the descriptor stays open and bytes is a writable buffer.
            let count = unsafe { libc::read(read, bytes.as_mut_ptr().cast(), bytes.len()) };
            if count > 0 {
                wake();
            } else if count == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
            {
                break;
            }
        }
    });
}

/// Whether a SIGTERM has arrived since the last call. Clears the request.
pub(crate) fn take_request() -> bool {
    REQUESTED.swap(false, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigterm_wakes_repeatedly() {
        const CHILD: &str = "ELARIS_SIGTERM_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "app::termination::tests::sigterm_wakes_repeatedly",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        install(move || send.send(()).unwrap());
        for _ in 0..3 {
            // SAFETY: this subprocess installed its SIGTERM handler above.
            assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
            receive
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
            assert!(take_request());
            assert!(!take_request());
        }
    }

    #[test]
    fn sigterm_still_wakes_without_a_wake_pipe() {
        const CHILD: &str = "ELARIS_SIGTERM_NO_PIPE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "app::termination::tests::sigterm_still_wakes_without_a_wake_pipe",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        install_with(Err(io::Error::from_raw_os_error(libc::EMFILE)), move || {
            let _ = send.send(());
        });
        // SAFETY: this subprocess installed its SIGTERM handler above.
        assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
        receive
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert!(take_request());
    }
}
