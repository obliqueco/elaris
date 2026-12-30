// SPDX-License-Identifier: GPL-3.0-only

//! Safe owner-thread wrappers for the optional Ladybird C ABI.

mod app;
mod callback;
mod ffi;
#[cfg_attr(windows, path = "../../platform/windows/shields.rs")]
mod shields;
mod view;

pub use app::{Ladybird, Waker, gpu_frames_supported, request_gpu_frames, set_presentation_device};
pub use shields::ShieldsRules;
pub use view::WebView;

pub fn display_address(url: &str, compact: bool) -> Option<String> {
    use std::ffi::{CStr, CString};
    let url = CString::new(url).ok()?;
    // SAFETY: Formatting uses no view or application state and borrows the URL only for this call.
    let address = unsafe { ffi::elaris_ladybird_display_address(url.as_ptr(), i32::from(compact)) };
    if address.is_null() {
        return None;
    }
    // SAFETY: The bridge returns a NUL-terminated allocation owned by this caller.
    unsafe {
        let result = CStr::from_ptr(address).to_str().ok().map(str::to_owned);
        ffi::elaris_ladybird_free_string(address);
        result
    }
}

/// Pair the next hosted resize with the UI thread's Core Animation transaction.
#[cfg(target_os = "macos")]
pub fn schedule_resize(view: u64, width: i32, height: i32, hz: f64) {
    // SAFETY: Only values cross the ABI. The bridge checks for the main thread.
    unsafe { ffi::elaris_ladybird_schedule_resize(view, width, height, hz) }
}
