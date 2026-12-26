// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{Completion, GpuSurface};

fn counted_surface() -> (GpuSurface, Arc<AtomicU64>) {
    let gpu = GpuSurface::new();
    let wakes = Arc::new(AtomicU64::new(0));
    let counted = wakes.clone();
    gpu.on_completed(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    (gpu, wakes)
}

#[test]
fn feedback_reports_completion_and_ignores_old_views() {
    let gpu = GpuSurface::new();
    let old = gpu.linux();
    gpu.complete_bitmap(4);
    let feedback = gpu.feedback();
    assert!(!feedback.host_failed);
    assert_eq!(feedback.completed, 4);
    assert_eq!(feedback.buffer_ready, None);

    gpu.begin_view();
    let feedback = gpu.feedback();
    assert_eq!(feedback.completed, 0);
    assert!(!std::sync::Arc::ptr_eq(&old, &gpu.linux()));
}

#[test]
fn a_finished_bitmap_wakes_once_and_respects_outstanding_readers() {
    let (gpu, wakes) = counted_surface();
    let linux = gpu.linux();
    gpu.complete_bitmap(8);
    assert_eq!(gpu.completed(), 8);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    linux.completion.wayland_submitted(10);
    // Serial 9 was never held by either renderer and can be released now.
    assert_eq!(gpu.completed(), 9);
    assert_eq!(wakes.load(Ordering::Relaxed), 2);
    gpu.complete_bitmap(11);
    // Finishing the bitmap must not release the compositor's buffer at serial 10.
    assert_eq!(gpu.completed(), 9);
    assert_eq!(wakes.load(Ordering::Relaxed), 2);
    linux.completion.wayland_finished(10);
    assert_eq!(gpu.completed(), 11);
    gpu.complete_bitmap(11);
    assert_eq!(wakes.load(Ordering::Relaxed), 3);
}

#[test]
fn evicting_a_hidden_frame_waits_for_wayland_and_keeps_the_newest_frame() {
    let gpu = GpuSurface::new();
    let linux = gpu.linux();
    assert!(linux.completion.display(8));
    linux.completion.wayland_submitted(8);
    assert!(gpu.evict(10));
    assert_eq!(gpu.completed(), 7);
    linux.completion.wayland_finished(8);
    assert_eq!(gpu.completed(), 9);
    gpu.release_outdated(12);
    assert_eq!(gpu.completed(), 11);
    assert!(linux.completion.display(12));
}

#[test]
fn wayland_watermarks_are_inclusive_and_keep_newer_readers() {
    let completion = Completion::default();
    for serial in [3, 3, 5, u64::MAX] {
        completion.wayland_submitted(serial);
    }
    completion.wayland_finished(3);
    assert_eq!(completion.completed(), 4);
    completion.wayland_finished(2);
    assert_eq!(completion.completed(), 4);
    completion.wayland_finished(5);
    assert_eq!(completion.completed(), u64::MAX - 1);
    completion.wayland_finished(u64::MAX);
    assert_eq!(completion.completed(), u64::MAX);
}
