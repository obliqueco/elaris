pub(crate) mod capture;
pub(crate) mod clock;
pub(crate) mod compositor;
#[cfg(all(feature = "frame-profile", not(target_arch = "wasm32")))]
pub(crate) mod diagnostics;
pub(crate) mod encoded;
pub(crate) mod host_clock;
pub(crate) mod host_step;
pub(crate) mod invalidation;
#[cfg(feature = "frame-profile")]
pub(crate) mod live_log;
pub(crate) mod present_time;
pub(crate) mod presented;
#[cfg(target_os = "macos")]
pub(crate) mod present_worker;
pub(crate) mod profile;
pub(crate) mod stage;
pub(crate) mod surface_stats;
