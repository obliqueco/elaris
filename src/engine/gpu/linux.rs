// SPDX-License-Identifier: GPL-3.0-only

use std::sync::atomic::Ordering;

use super::{GpuSurface, Linux};
use crate::engine::wayland;

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "ladybird-bridge"))]
pub(in crate::engine) struct Feedback {
    pub completed: u64,
    pub host_failed: bool,
    pub rune_failed: bool,
    pub buffer_ready: Option<bool>,
    #[cfg(feature = "ladybird-bridge")]
    pub refresh: Option<wayland::Refresh>,
}

impl Linux {
    fn host_failed(&self) -> bool {
        self.page
            .get()
            .and_then(Option::as_ref)
            .is_some_and(|page| page.failed())
    }

    fn accepts_frames(&self) -> bool {
        !self.refused.load(Ordering::Acquire) && !self.host_failed()
    }
}

impl GpuSurface {
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(in crate::engine) fn feedback(&self) -> Feedback {
        let linux = self.linux();
        let host_failed = linux.host_failed() && !linux.refused.swap(true, Ordering::AcqRel);
        if host_failed {
            self.set_hosted(false);
        }
        let completed = linux.completion.completed();
        let rune_failed = linux.rune_failed.load(Ordering::Acquire)
            && linux.rune_failed.swap(false, Ordering::AcqRel);
        let page = linux.page.get().and_then(Option::as_ref);
        let buffer_ready = page.and_then(|page| {
            let pending = *linux
                .pending_buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.map(|key| !page.buffer_pending(key))
        });
        Feedback {
            completed,
            host_failed,
            rune_failed,
            buffer_ready,
            #[cfg(feature = "ladybird-bridge")]
            refresh: page.and_then(|page| page.take_refresh()),
        }
    }

    /// Whether a subsurface shows the frames now, so a frame Rune could not import hides nothing.
    /// Until the compositor makes its first buffer, Rune shows the page.
    #[cfg(any(test, feature = "ladybird-bridge"))]
    pub(in crate::engine) fn subsurface_shown(&self) -> bool {
        if !wayland::available() {
            return false;
        }
        let linux = self.linux();
        linux.accepts_frames() && linux.attached.load(Ordering::Acquire)
    }

    /// Whether the frames can show in a subsurface of their own (Wayland).
    pub(crate) fn can_host(&self) -> bool {
        wayland::available() && self.linux().accepts_frames()
    }

    /// Shows the frames in the tab's own subsurface, or goes back to handing them to Rune. Rune
    /// shows whichever the window draws next. Always wakes all windows, even if already
    /// unhosted, so they see changes to bitmap or refusal state. Engine thread only.
    #[cfg_attr(not(feature = "ladybird-bridge"), allow(dead_code))]
    pub(in crate::engine) fn set_hosted(&self, hosted: bool) {
        let linux = self.linux();
        if !hosted {
            *linux
                .pending_buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        let page = (hosted && wayland::available() && linux.accepts_frames())
            .then(|| Self::page(&linux))
            .flatten();
        let handle = page.as_ref().and_then(wayland::PageSurface::handle);
        if handle.is_none()
            && let Some(Some(page)) = linux.page.get()
        {
            page.release();
        }
        linux.hosted.store(handle.is_some(), Ordering::Release);
        if handle.is_none() && linux.attached.swap(false, Ordering::AcqRel) {
            self.native.set_wayland_surface(None);
        }
        crate::engine::wake_all_windows();
    }
}
