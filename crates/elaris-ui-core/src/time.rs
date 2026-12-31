//! Clocks. [`LocalTime`] reads an instant off the user's wall clock.
pub use std::time::Instant;
/// The system's wall clock.
pub use std::time::{SystemTime, UNIX_EPOCH};

mod local;

pub use local::LocalTime;

/// Current monotonic instant: `std::time::Instant::now()`.
#[inline]
#[allow(clippy::disallowed_methods)]
pub fn now() -> Instant {
    Instant::now()
}

/// Current wall-clock instant: `std::time::SystemTime::now()`.
#[inline]
#[allow(clippy::disallowed_methods)]
pub fn system_now() -> SystemTime {
    SystemTime::now()
}

/// The same moment on winit's clock, for `ControlFlow::WaitUntil`.
#[doc(hidden)]
pub fn for_winit(at: Instant) -> Instant {
    at
}
