// SPDX-License-Identifier: GPL-3.0-only

//! Safe owner-thread wrappers for the optional Ladybird C ABI.

mod app;
mod callback;
mod ffi;
mod view;

pub use app::{Ladybird, Waker, gpu_frames_supported, request_gpu_frames, set_presentation_device};
pub use view::WebView;

/// Pair the next hosted resize with the UI thread's Core Animation transaction.
#[cfg(target_os = "macos")]
pub fn schedule_resize(view: u64, width: i32, height: i32, hz: f64) {
    // SAFETY: Only values cross the ABI. The bridge checks for the main thread.
    unsafe { ffi::elaris_ladybird_schedule_resize(view, width, height, hz) }
}
