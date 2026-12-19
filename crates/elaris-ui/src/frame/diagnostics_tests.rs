use super::*;

fn recorder() -> PerformanceRecorder {
    PerformanceRecorder {
        enabled: AtomicBool::new(false),
        paused: AtomicBool::new(false),
        gpu_diagnostics_enabled: AtomicBool::new(true),
        recording_generation: AtomicU64::new(0),
        capture_written: AtomicBool::new(false),
        state: Mutex::default(),
        capture_path: None,
    }
}

fn stamp(wall: u64) -> live_log::Stamp { live_log::Stamp { wall, cpu: None } }

fn frame(start: u64) -> Frame {
    Frame {
        entry: stamp(start),
        start: stamp(start + 100),
        acquired: stamp(start + 200),
        built: stamp(start + 400),
        uploaded: stamp(start + 500),
        encoded: stamp(start + 600),
        submitted: stamp(start + 700),
        presented: stamp(start + 900),
        phases: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        nodes: 17,
        shaped: 8,
        instances: 29,
        animating: true,
        why: 0,
        next: 0,
        poll_due: None,
        loop_due: None,
        loops: Vec::new(),
        damage: None,
        whole: None,
        change: None,
        looped: None,
        loop_why: None,
        loop_check: None,
        request_to_processing: None,
        invalidations: InvalidationSummary::default(),
        animations: AnimationMeasurements::default(),
    }
}

fn record(id: u64, start: u64) -> FrameRecord {
    frame_record(FrameId(id), &frame(start), Some(stamp(start + 800)), None, Some(120.0))
}

fn gpu_sample(counts: GpuResourceCounts) -> GpuResourceSample {
    GpuResourceSample {
        counts,
        estimated_bytes_supported: true,
        memory_allocation_count_supported: true,
    }
}

fn gpu_timing(
    render_pass: Option<Duration>,
    command_buffer: Option<Duration>,
) -> elaris_ui_media::native_surface::GpuTimingResult {
    elaris_ui_media::native_surface::GpuTimingResult { render_pass, command_buffer }
}

#[test]
fn frame_record_uses_monotonic_boundaries_and_keeps_cpu_missing() {
    let frame = frame(1_000);
    let record = frame_record(FrameId(7), &frame, Some(stamp(1_800)), None, Some(120.0));

    assert_eq!(record.frame_id.value(), 7);
    assert_eq!(record.started.as_nanos(), 1_000);
    assert_eq!(record.completed.as_nanos(), 1_900);
    assert_eq!(record.timings.total_wall, Some(Duration::from_nanos(900)));
    assert_eq!(record.timings.prebuild, Some(Duration::from_nanos(100)));
    assert_eq!(record.timings.acquire, Some(Duration::from_nanos(100)));
    assert_eq!(record.timings.update, Some(Duration::from_nanos(200)));
    assert_eq!(record.timings.render_prepare, Some(Duration::from_nanos(100)));
    assert_eq!(record.timings.encode, Some(Duration::from_nanos(100)));
    assert_eq!(record.timings.gpu_submit, Some(Duration::from_nanos(100)));
    assert_eq!(record.timings.present_path, Some(Duration::from_nanos(100)));
    assert_eq!(record.stages.layout.unwrap().wall, Duration::from_millis(3));
    assert_eq!(record.stages.paint.unwrap().wall, Duration::from_millis(5));
    assert_eq!(record.timings.total_cpu, None);
    assert_eq!(record.presentation.cpu_completed.unwrap().as_nanos(), 1_800);
    assert_eq!(record.refresh_interval, Some(Duration::from_secs_f64(1.0 / 120.0)));
    assert_eq!(record.cpu_over_budget, None);
    assert_eq!(record.counters.nodes, 17);
    assert_eq!(record.counters.shaped, 8);
    assert_eq!(record.counters.instances, 29);
    assert!(record.counters.animating);
}

#[test]
fn recorder_enable_disable_pause_resume_and_reset_work() {
    let recorder = recorder();
    let mut generation = recorder.recording_generation();
    assert!(!recorder.is_recording());
    assert!(!recorder.is_enabled());
    assert!(!recorder.is_paused());
    recorder.record_frame("main", FrameId(0), &frame(100), None, None, None);
    assert!(recorder.snapshot().windows.is_empty());

    recorder.enable();
    assert!(recorder.is_enabled());
    assert!(recorder.recording_generation() > generation);
    generation = recorder.recording_generation();
    recorder.record_frame("main", FrameId(1), &frame(200), None, None, None);
    recorder.pause();
    assert!(recorder.recording_generation() > generation);
    generation = recorder.recording_generation();
    assert!(!recorder.is_recording());
    assert!(recorder.is_enabled());
    assert!(recorder.is_paused());
    recorder.record_frame("main", FrameId(2), &frame(300), None, None, None);
    recorder.resume();
    assert!(recorder.recording_generation() > generation);
    generation = recorder.recording_generation();
    assert!(recorder.is_recording());
    assert!(!recorder.is_paused());
    recorder.record_frame("main", FrameId(3), &frame(400), None, None, None);
    let snapshot = recorder.snapshot();
    assert_eq!(snapshot.windows[0].frames.len(), 2);
    assert_eq!(snapshot.windows[0].frames[0].frame_id.value(), 1);
    assert_eq!(snapshot.windows[0].frames[1].frame_id.value(), 3);

    recorder.disable();
    assert!(!recorder.is_enabled());
    assert!(recorder.recording_generation() > generation);
    generation = recorder.recording_generation();
    recorder.record_frame("main", FrameId(4), &frame(500), None, None, None);
    assert_eq!(recorder.snapshot().windows[0].frames.len(), 2);
    recorder.clear();
    assert!(recorder.recording_generation() > generation);
    assert!(recorder.snapshot().windows.is_empty());
}

#[test]
fn gpu_resource_samples_baseline_existing_allocations_and_skip_paused_gaps() {
    let recorder = recorder();
    recorder.enable();
    let initial = GpuResourceCounts {
        textures: 10,
        buffers: 4,
        render_pipelines: 3,
        compute_pipelines: 1,
        memory_allocations: 6,
        estimated_tracked_bytes: 1_000,
    };
    recorder.record_gpu_resources(Some(gpu_sample(initial)));
    let first = recorder.snapshot().gpu_resources;
    assert_eq!(first.current, Some(initial));
    assert_eq!(first.peak, Some(initial));
    assert_eq!(first.sampled_allocations, GpuResourceCounts::default(), "pre-capture resources are a baseline");

    let grown = GpuResourceCounts {
        textures: 12,
        buffers: 6,
        render_pipelines: 4,
        compute_pipelines: 1,
        memory_allocations: 7,
        estimated_tracked_bytes: 1_500,
    };
    recorder.record_gpu_resources(Some(gpu_sample(grown)));
    let after_growth = recorder.snapshot().gpu_resources;
    assert_eq!(after_growth.sampled_allocations.textures, 2);
    assert_eq!(after_growth.sampled_allocations.buffers, 2);
    assert_eq!(after_growth.sampled_allocations.render_pipelines, 1);
    assert_eq!(after_growth.sampled_allocations.estimated_tracked_bytes, 500);
    assert_eq!(after_growth.peak, Some(grown));

    let reduced = GpuResourceCounts { textures: 11, buffers: 5, estimated_tracked_bytes: 900, ..grown };
    recorder.record_gpu_resources(Some(gpu_sample(reduced)));
    let after_release = recorder.snapshot().gpu_resources;
    assert_eq!(after_release.sampled_releases.textures, 1);
    assert_eq!(after_release.sampled_releases.buffers, 1);
    assert_eq!(after_release.sampled_releases.estimated_tracked_bytes, 600);

    recorder.pause();
    recorder.record_gpu_resources(Some(gpu_sample(initial)));
    recorder.resume();
    recorder.record_gpu_resources(Some(gpu_sample(initial)));
    assert_eq!(recorder.snapshot().gpu_resources.sampled_releases.textures, 1, "pause gap is not counted");

    recorder.record_gpu_resources(None);
    let unsupported = recorder.snapshot().gpu_resources;
    assert_eq!(unsupported.supported, Some(false));
    assert_eq!(unsupported.current, None, "unsupported is not reported as zero");

    recorder.clear();
    assert_eq!(recorder.snapshot().gpu_resources, GpuResourceStatistics::default());
}

#[test]
fn unsupported_resource_bytes_and_allocation_counts_stay_unavailable() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_gpu_resources(Some(GpuResourceSample {
        counts: GpuResourceCounts { textures: 2, ..Default::default() },
        estimated_bytes_supported: false,
        memory_allocation_count_supported: false,
    }));

    let stats = recorder.snapshot().gpu_resources;
    assert_eq!(stats.supported, Some(true));
    assert_eq!(stats.estimated_bytes_supported, Some(false));
    assert_eq!(stats.memory_allocation_count_supported, Some(false));

    let capture = capture_json(&recorder.snapshot());
    assert_eq!(capture["gpu_resources"]["current"]["textures"], 2);
    assert!(capture["gpu_resources"]["current"]["estimated_tracked_bytes"].is_null());
    assert!(capture["gpu_resources"]["current"]["memory_allocations"].is_null());
}

#[test]
fn disabling_gpu_diagnostics_keeps_basic_recording_and_drops_old_gpu_results() {
    let recorder = recorder();
    recorder.enable();
    let key = recorder
        .record_frame_with_key("main", FrameId(1), &frame(100), FrameCaptureMetadata::default())
        .unwrap();
    recorder.record_gpu_resources(Some(gpu_sample(GpuResourceCounts { textures: 2, ..Default::default() })));
    assert!(recorder.gpu_diagnostics_enabled());
    assert_eq!(recorder.snapshot().gpu_resources.supported, Some(true));

    recorder.set_gpu_diagnostics_enabled(false);
    assert!(recorder.is_recording(), "CPU recording continues independently");
    assert!(!recorder.snapshot().gpu_diagnostics_enabled);
    assert_eq!(recorder.snapshot().gpu_resources, GpuResourceStatistics::default());
    recorder.record_gpu_timing(key, gpu_timing(Some(Duration::from_millis(1)), Some(Duration::from_millis(2))));
    recorder.record_gpu_resources(Some(gpu_sample(GpuResourceCounts { textures: 5, ..Default::default() })));
    assert_eq!(recorder.snapshot().windows[0].frames[0].gpu_render_pass, None);
    assert_eq!(recorder.snapshot().gpu_resources, GpuResourceStatistics::default());

    recorder.record_frame("main", FrameId(2), &frame(200), None, None, None);
    recorder.set_gpu_diagnostics_enabled(true);
    recorder.record_gpu_resources(Some(gpu_sample(GpuResourceCounts { textures: 5, ..Default::default() })));
    assert!(recorder.snapshot().gpu_diagnostics_enabled);
    assert_eq!(recorder.snapshot().gpu_resources.supported, Some(true));
    assert_eq!(recorder.snapshot().gpu_resources.sampled_allocations, GpuResourceCounts::default());
}

#[test]
fn snapshots_can_skip_unchanged_history_copies() {
    let recorder = recorder();
    assert!(recorder.snapshot_if_changed(0).is_none());

    recorder.enable();
    recorder.record_frame("main", FrameId(1), &frame(100), None, None, None);
    let snapshot = recorder.snapshot_if_changed(0).unwrap();
    assert_eq!(snapshot.snapshot_revision, 1);
    assert!(recorder
        .snapshot_if_changed(snapshot.snapshot_revision)
        .is_none());

    recorder.record_frame("main", FrameId(2), &frame(200), None, None, None);
    let changed = recorder
        .snapshot_if_changed(snapshot.snapshot_revision)
        .unwrap();
    assert!(changed.snapshot_revision > snapshot.snapshot_revision);
    assert_eq!(changed.windows[0].frames.len(), 2);
}

#[test]
fn histories_are_independent_bounded_and_evict_oldest_frames() {
    let mut a = WindowHistory::new();
    let mut b = WindowHistory::new();
    for seq in 0..=FRAME_CAPACITY as u64 {
        a.push(record(seq, seq * 1_000));
    }
    b.push(record(0, 1));

    let recent = a.frames();
    assert_eq!(recent.len(), FRAME_CAPACITY);
    assert_eq!(recent[0].frame_id.value(), 1);
    assert_eq!(recent[FRAME_CAPACITY - 1].frame_id.value(), FRAME_CAPACITY as u64);
    assert_eq!(b.frames().len(), 1);
    assert_eq!(b.frames()[0].frame_id.value(), 0);
    assert_eq!(a.slots.capacity(), FRAME_CAPACITY);
}

#[test]
fn layer_target_peaks_survive_frame_eviction_and_reset_with_capture_generation() {
    let mut history = WindowHistory::new();
    let sample = |live_targets, bytes| LayerTargetStatistics {
        live_targets,
        estimated_tracked_bytes: bytes,
        ..Default::default()
    };
    let mut first = record(0, 1);
    first.recording_generation = 7;
    first.layer_targets = Some(sample(4, 4096));
    history.push(first);

    let mut second = record(1, 2);
    second.recording_generation = 7;
    second.layer_targets = Some(sample(1, 1024));
    history.push(second);
    assert_eq!(history.frames()[1].layer_targets.unwrap().peak_live_targets, 4);
    assert_eq!(history.frames()[1].layer_targets.unwrap().peak_estimated_tracked_bytes, 4096);

    for seq in 2..=FRAME_CAPACITY as u64 {
        let mut frame = record(seq, seq + 1);
        frame.recording_generation = 7;
        frame.layer_targets = Some(sample(2, 2048));
        history.push(frame);
    }
    assert!(history.frames().iter().all(|frame| {
        frame.layer_targets.is_some_and(|stats| {
            stats.peak_live_targets == 4 && stats.peak_estimated_tracked_bytes == 4096
        })
    }));

    let resumed_id = FRAME_CAPACITY as u64 + 1;
    let mut resumed = record(resumed_id, resumed_id + 1);
    resumed.recording_generation = 8;
    resumed.layer_targets = Some(sample(2, 2048));
    history.push(resumed);
    assert_eq!(
        history.frames().last().unwrap().layer_targets.unwrap().peak_live_targets,
        2,
    );
    assert_eq!(
        history.frames().last().unwrap().layer_targets.unwrap().peak_estimated_tracked_bytes,
        2048,
    );
}

#[test]
fn app_recorder_tracks_windows_separately_and_retains_closed_value_history() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_frame("first", FrameId(0), &frame(1), None, None, None);
    recorder.record_frame("second", FrameId(0), &frame(2), None, None, None);
    let before = recorder.snapshot();
    assert_eq!(before.windows.len(), 2);
    assert_ne!(before.windows[0].window_id, before.windows[1].window_id);
    assert_eq!(before.windows[0].frames.len(), 1);
    assert_eq!(before.windows[1].frames.len(), 1);

    let old_id = before.windows[0].window_id;
    recorder.close_window("first");
    recorder.record_frame("first", FrameId(0), &frame(3), None, None, None);
    let after = recorder.snapshot();
    assert_eq!(after.windows.len(), 3);
    assert!(after.windows.iter().any(|window| window.window_id == old_id));
    assert_eq!(recorder.recent_frames(old_id, 1).len(), 1);
}

#[test]
fn statistics_use_available_samples_and_nearest_rank_percentiles() {
    let mut frames: Vec<_> = (1..=100).map(|n| {
        let mut frame = record(n, n * 1_000);
        frame.timings.total_wall = Some(Duration::from_millis(n));
        frame
    }).collect();
    let stats = statistics_for(Metric::TotalWall, &frames);
    assert_eq!(stats.sample_count, 100);
    assert_eq!(stats.mean_ms, Some(50.5));
    assert_eq!(stats.median_ms, Some(50.5));
    assert_eq!(stats.minimum_ms, Some(1.0));
    assert_eq!(stats.maximum_ms, Some(100.0));
    assert_eq!(stats.p95_ms, Some(95.0));
    assert_eq!(stats.p99_ms, Some(99.0));

    frames.iter_mut().for_each(|frame| frame.timings.total_cpu = None);
    let missing = statistics_for(Metric::TotalCpu, &frames);
    assert_eq!(missing.sample_count, 0);
    assert_eq!(missing.mean_ms, None);
    assert_eq!(missing.p95_ms, None);
    assert_eq!(statistics_for(Metric::LayoutCpu, &frames).sample_count, 0);
}

#[test]
fn presentation_feedback_marks_deadlines_only_with_real_timestamps() {
    let mut frame = record(11, 1);
    frame.presentation.target = Some(FrameTimestamp(1_000));
    frame.refresh_interval = Some(Duration::from_nanos(100));
    let mut history = WindowHistory::new();
    history.push(frame);
    history.update_presentation(FrameId(11), Some(FrameTimestamp(1_100)));
    let landed = history.frames()[0];
    assert_eq!(landed.presentation.missed_deadline, Some(true));
    assert_eq!(landed.presentation.classification, Some(PresentationClassification::LateOneOrMoreRefreshes));
    assert_eq!(landed.presentation.offset_from_target_ns, Some(100));
    history.update_presentation(FrameId(11), None);
    assert_eq!(history.frames()[0].presentation.missed_deadline, None);
    assert_eq!(history.frames()[0].presentation.classification, None);
    assert_eq!(history.frames()[0].presentation.offset_from_target_ns, None);
}

#[test]
fn presentation_classification_preserves_on_time_and_sub_refresh_feedback() {
    let mut frame = record(1, 1);
    frame.presentation.target = Some(FrameTimestamp(1_000));
    frame.refresh_interval = Some(Duration::from_nanos(100));
    let mut history = WindowHistory::new();
    history.push(frame);
    history.update_presentation(FrameId(1), Some(FrameTimestamp(1_000)));
    assert_eq!(history.frames()[0].presentation.classification, Some(PresentationClassification::OnTime));
    assert_eq!(history.frames()[0].presentation.missed_deadline, Some(false));
    history.update_presentation(FrameId(1), Some(FrameTimestamp(1_099)));
    assert_eq!(history.frames()[0].presentation.classification, Some(PresentationClassification::LateWithinRefresh));
    assert_eq!(history.frames()[0].presentation.missed_deadline, Some(false));
    history.update_presentation(FrameId(1), Some(FrameTimestamp(900)));
    assert_eq!(history.frames()[0].presentation.offset_from_target_ns, Some(-100));
    assert_eq!(history.frames()[0].presentation.classification, Some(PresentationClassification::OnTime));
    history.slots[0].as_mut().unwrap().refresh_interval = Some(Duration::from_nanos(50));
    history.update_presentation(FrameId(1), Some(FrameTimestamp(1_099)));
    assert_eq!(history.frames()[0].presentation.classification, Some(PresentationClassification::LateOneOrMoreRefreshes));
    history.slots[0].as_mut().unwrap().refresh_interval = Some(Duration::from_nanos(200));
    history.update_presentation(FrameId(1), Some(FrameTimestamp(1_099)));
    assert_eq!(history.frames()[0].presentation.classification, Some(PresentationClassification::LateWithinRefresh));
}

#[test]
fn presentation_interval_uses_feedback_order_and_frame_identity() {
    let mut history = WindowHistory::new();
    let mut first = record(10, 1);
    first.presentation.presented = Some(FrameTimestamp(2_000));
    let mut second = record(11, 2);
    second.presentation.presented = Some(FrameTimestamp(1_000));
    history.push(first);
    history.push(second);
    history.update_presentation(FrameId(11), Some(FrameTimestamp(3_000)));
    let frames = history.frames();
    assert_eq!(frames[1].presentation.observed_interval, Some(Duration::from_nanos(1_000)));
}

#[test]
fn invalidation_summaries_keep_distinct_causes_and_coalesced_counts() {
    let mut summary = InvalidationSummary::default();
    summary.record(RedrawReason::PointerInput, false);
    summary.record(RedrawReason::PointerInput, true);
    summary.record(RedrawReason::WindowResize, true);
    summary.record(RedrawReason::ExternalSurfaceUpdate, false);
    assert_eq!(summary.total_requests, 4);
    assert_eq!(summary.coalesced_requests, 2);
    assert_eq!(summary.distinct_causes(), 3);
    assert_eq!(summary.requests_for(RedrawReason::PointerInput), 2);
    assert_eq!(summary.layout_requests, 1);
    assert_eq!(summary.paint_requests, 3);
    assert_eq!(summary.external_surface_requests, 1);
}

#[test]
fn window_snapshot_aggregates_invalidation_rates_and_active_track_frames() {
    let recorder = recorder();
    recorder.enable();
    for id in 1..=3 {
        let mut sample = frame(id * 1_000_000_000);
        sample.animations.active_tracks = u32::from(id != 2);
        sample.invalidations.record(RedrawReason::PointerInput, id == 2);
        if id == 3 { sample.invalidations.record(RedrawReason::Animation, false); }
        recorder.record_frame("main", FrameId(id), &sample, None, None, None);
    }
    let snapshot = recorder.snapshot();
    let window = &snapshot.windows[0];
    assert_eq!(window.invalidation_statistics.total_requests, 4);
    assert_eq!(window.invalidation_statistics.coalesced_requests, 1);
    assert_eq!(window.invalidation_statistics.redraw_requests_per_second, Some(2.0));
    assert_eq!(window.invalidation_statistics.frames_with_active_tracks, 2);
    assert_eq!(window.invalidation_statistics.frames_without_active_tracks, 1);
    assert_eq!(window.invalidation_statistics.requests_on_frames_with_active_tracks, 3);
    assert_eq!(window.invalidation_statistics.requests_on_frames_without_active_tracks, 1);
    let pointer = window.invalidation_statistics.causes.iter().find(|cause| cause.reason == RedrawReason::PointerInput).unwrap();
    assert_eq!(pointer.requests, 3);
    assert_eq!(pointer.frames, 3);
    assert_eq!(pointer.requests_per_second, Some(1.5));
    assert_eq!(window.invalidation_statistics.rendered_frames_per_second_during_animation, None);
    let mut frames = window.frames.clone();
    for frame in &mut frames { frame.timings.total_cpu = Some(Duration::from_millis(2)); }
    assert_eq!(statistics_for(Metric::TotalCpuAnimating, &frames).sample_count, 2);
    assert_eq!(statistics_for(Metric::TotalCpuIdle, &frames).sample_count, 1);
}

#[test]
fn animation_fps_excludes_idle_gaps_between_bursts() {
    let recorder = recorder();
    recorder.enable();
    for (id, started, active) in [
        (0, 0_u64, true),
        (1, 100_000_000, true),
        (2, 60_000_000_000, false),
        (3, 60_100_000_000, true),
        (4, 60_200_000_000, true),
    ] {
        let mut sample = frame(started);
        sample.animations.active_tracks = u32::from(active);
        recorder.record_frame("main", FrameId(id), &sample, None, None, None);
    }

    let snapshot = recorder.snapshot();
    assert_eq!(snapshot.windows[0].invalidation_statistics.rendered_frames_per_second_during_animation, Some(10.0));
}

#[test]
fn recording_pause_does_not_join_animation_or_request_rates() {
    use RedrawReason::PointerInput;

    let recorder = recorder();
    recorder.enable();
    for (id, started) in [(0, 0_u64), (1, 100_000_000)] {
        let mut sample = frame(started);
        sample.animations.active_tracks = 1;
        sample.invalidations.record(PointerInput, false);
        recorder.record_frame("main", FrameId(id), &sample, None, None, None);
    }

    recorder.pause();
    recorder.resume();
    for (id, started) in [(2, 60_000_000_000), (3, 60_100_000_000)] {
        let mut sample = frame(started);
        sample.animations.active_tracks = 1;
        sample.invalidations.record(PointerInput, false);
        recorder.record_frame("main", FrameId(id), &sample, None, None, None);
    }

    let snapshot = recorder.snapshot();
    let window = &snapshot.windows[0];
    assert_eq!(window.invalidation_statistics.rendered_frames_per_second_during_animation, Some(10.0));
    assert_eq!(window.invalidation_statistics.redraw_requests_per_second, Some(20.0));
    assert_eq!(window.frames[1].timings.frame_interval, Some(Duration::from_millis(100)));
    assert_eq!(window.frames[2].timings.frame_interval, None);
    assert_eq!(window.frames[3].timings.frame_interval, Some(Duration::from_millis(100)));
}

#[test]
fn recorder_correlates_platform_presentation_with_frame_sequence() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_frame("main", FrameId(42), &frame(100), Some(stamp(800)), None, None);
    recorder.record_presentation("main", 42, Some(crate::time::now()));
    let snapshot = recorder.snapshot();
    assert!(snapshot.windows[0].frames[0].presentation.presented.is_some());
}

#[test]
fn delayed_gpu_results_match_their_frame_when_completions_arrive_out_of_order() {
    let recorder = recorder();
    recorder.enable();
    let first = recorder.record_frame_with_key(
        "main", FrameId(10), &frame(100), FrameCaptureMetadata {
            layer_targets: Some(LayerTargetStatistics {
                live_targets: 2,
                estimated_tracked_bytes: 2048,
                allocations: 3,
                releases: 1,
                reuses: 4,
                ..Default::default()
            }),
            ..Default::default()
        },
    ).unwrap();
    let second = recorder.record_frame_with_key(
        "main", FrameId(11), &frame(200), FrameCaptureMetadata {
            layer_targets: Some(LayerTargetStatistics {
                live_targets: 3,
                estimated_tracked_bytes: 3072,
                allocations: 4,
                releases: 2,
                reuses: 9,
                ..Default::default()
            }),
            ..Default::default()
        },
    ).unwrap();

    recorder.record_gpu_timing(second, gpu_timing(Some(Duration::from_micros(700)), Some(Duration::from_micros(900))));
    recorder.record_gpu_timing(first, gpu_timing(Some(Duration::from_micros(300)), Some(Duration::from_micros(500))));

    let frames = &recorder.snapshot().windows[0].frames;
    assert_eq!(frames[0].gpu_render_pass, Some(Duration::from_micros(300)));
    assert_eq!(frames[1].gpu_render_pass, Some(Duration::from_micros(700)));
    assert_eq!(frames[0].gpu_execution, Some(Duration::from_micros(500)));
    assert_eq!(frames[1].gpu_execution, Some(Duration::from_micros(900)));
    assert_eq!(frames[0].layer_targets.unwrap().live_targets, 2);
    assert_eq!(frames[0].layer_targets.unwrap().estimated_tracked_bytes, 2048);
    assert_eq!(frames[0].layer_targets.unwrap().allocations_since_previous_frame, None);
    assert_eq!(frames[1].layer_targets.unwrap().allocations_since_previous_frame, Some(1));
    assert_eq!(frames[1].layer_targets.unwrap().releases_since_previous_frame, Some(1));
    assert_eq!(frames[1].layer_targets.unwrap().reuses_since_previous_frame, Some(5));
}

#[test]
fn gpu_results_that_complete_before_frame_insertion_are_correlated_in_order() {
    let recorder = recorder();
    recorder.enable();
    let first = recorder.reserve_gpu_frame_key("main", FrameId(10)).unwrap();
    let second = recorder.reserve_gpu_frame_key("main", FrameId(11)).unwrap();

    // A later submission can complete first while both CPU records are still being finalized.
    recorder.record_gpu_timing(second, gpu_timing(Some(Duration::from_micros(700)), Some(Duration::from_micros(900))));
    recorder.record_gpu_timing(first, gpu_timing(Some(Duration::from_micros(300)), Some(Duration::from_micros(500))));
    recorder.record_frame_with_reserved_key("main", FrameId(10), &frame(100), FrameCaptureMetadata::default(), Some(first));
    recorder.record_frame_with_reserved_key("main", FrameId(11), &frame(200), FrameCaptureMetadata::default(), Some(second));

    let frames = &recorder.snapshot().windows[0].frames;
    assert_eq!(frames[0].gpu_render_pass, Some(Duration::from_micros(300)));
    assert_eq!(frames[1].gpu_render_pass, Some(Duration::from_micros(700)));
    assert_eq!(frames[0].gpu_execution, Some(Duration::from_micros(500)));
    assert_eq!(frames[1].gpu_execution, Some(Duration::from_micros(900)));
}

#[test]
fn reserved_gpu_frame_keys_do_not_cross_a_capture_reset() {
    let recorder = recorder();
    recorder.enable();
    let old = recorder.reserve_gpu_frame_key("main", FrameId(1)).unwrap();
    recorder.clear();
    recorder.enable();
    recorder.record_gpu_timing(old, gpu_timing(Some(Duration::from_millis(1)), Some(Duration::from_millis(2))));
    assert!(recorder.record_frame_with_reserved_key(
        "main", FrameId(1), &frame(200), FrameCaptureMetadata::default(), Some(old),
    ).is_none());
    assert!(recorder.snapshot().windows.is_empty());
}

#[test]
fn delayed_gpu_results_are_discarded_after_capture_reset_window_close_or_eviction() {
    let reset_recorder = recorder();
    reset_recorder.enable();
    let reset_key = reset_recorder.record_frame_with_key("main", FrameId(1), &frame(100), FrameCaptureMetadata::default()).unwrap();
    reset_recorder.clear();
    reset_recorder.enable();
    let live_key = reset_recorder.record_frame_with_key("main", FrameId(2), &frame(200), FrameCaptureMetadata::default()).unwrap();
    reset_recorder.record_gpu_timing(reset_key, gpu_timing(Some(Duration::from_millis(1)), Some(Duration::from_millis(2))));
    assert_eq!(reset_recorder.snapshot().windows[0].frames[0].gpu_render_pass, None);

    reset_recorder.close_window("main");
    reset_recorder.record_gpu_timing(live_key, gpu_timing(Some(Duration::from_millis(2)), Some(Duration::from_millis(3))));
    assert_eq!(reset_recorder.snapshot().windows[0].frames[0].gpu_render_pass, None);

    let evicted_recorder = recorder();
    evicted_recorder.enable();
    let evicted_key = evicted_recorder
        .record_frame_with_key("main", FrameId(0), &frame(100), FrameCaptureMetadata::default())
        .unwrap();
    for id in 1..=FRAME_CAPACITY as u64 {
        evicted_recorder.record_frame("main", FrameId(id), &frame(100 + id), None, None, None);
    }
    evicted_recorder.record_gpu_timing(evicted_key, gpu_timing(Some(Duration::from_millis(3)), Some(Duration::from_millis(4))));
    let frames = &evicted_recorder.snapshot().windows[0].frames;
    assert_eq!(frames.len(), FRAME_CAPACITY);
    assert!(frames.iter().all(|record| record.gpu_render_pass.is_none() && record.gpu_execution.is_none()));
}

#[test]
fn a_long_idle_interval_is_not_reported_as_a_missed_deadline() {
    let mut history = WindowHistory::new();
    history.push(record(1, 1_000));
    history.push(record(2, 60_000_001_000));
    let later = history.frames()[1];
    assert_eq!(later.timings.frame_interval, Some(Duration::from_secs(60)));
    assert_eq!(later.presentation.missed_deadline, None);
}

#[test]
fn snapshots_are_value_consistent_after_the_recorder_changes() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_frame("main", FrameId(0), &frame(100), None, None, None);
    let snapshot = recorder.snapshot();
    recorder.clear();
    assert_eq!(snapshot.windows[0].frames.len(), 1);
    assert!(recorder.snapshot().windows.is_empty());
}

#[test]
fn capture_serialization_is_versioned_and_privacy_filtered() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_frame("https://private.example/title-secret", FrameId(8), &frame(100), None, None, None);
    let snapshot = recorder.snapshot();
    let capture = capture_json(&snapshot);
    let encoded = serde_json::to_string(&capture).unwrap();
    assert_eq!(capture["schema_version"], 4);
    assert_eq!(capture["frames"][0]["window_id"], snapshot.windows[0].window_id.value());
    assert_eq!(capture["frames"][0]["frame_id"], 8);
    assert_eq!(capture["window_invalidation_statistics"]["1"]["total_requests"], 0);
    assert!(capture["frames"][0]["cpu"].is_null());
    assert!(capture["frames"][0]["layout_cpu"].is_null());
    assert!(!encoded.contains("private.example"));
    assert!(!encoded.contains("title-secret"));
    assert!(!encoded.contains("url"));
    assert!(!encoded.contains("recording_generation"));
    assert!(capture["aggregates"]["cpu_ms"]["mean"].is_null());
    let captured_at = capture["metadata"]["captured_at"].as_str().unwrap();
    assert_eq!(captured_at.len(), 24);
    assert!(captured_at.ends_with('Z'));
}

#[test]
fn capture_serializes_only_static_animation_source_identifiers() {
    let recorder = recorder();
    recorder.enable();
    let mut record = frame(100);
    record.invalidations.record(RedrawReason::Animation, false);
    let source = &mut record.animations.sources[elaris_ui_motion::MotionSource::Tabs as usize];
    source.tracks_started = 1;
    source.active_tracks = 1;
    source.hidden_active_tracks = 1;
    recorder.record_frame("private-title", FrameId(3), &record, None, None, None);

    let capture = capture_json(&recorder.snapshot());
    let source = &capture["frames"][0]["animation_sources"][0];
    assert_eq!(source["id"], 2);
    assert_eq!(source["name"], "tabs");
    assert_eq!(source["tracks_started"], 1);
    assert_eq!(source["hidden_active_tracks"], 1);
    assert_eq!(source["animation_redraw_requests_associated"], 1);
    assert_eq!(capture["frames"][0]["animation_source_association"], "single_active_source");
    assert!(!serde_json::to_string(&capture).unwrap().contains("private-title"));
}

#[test]
fn write_capture_emits_parseable_local_json() {
    let recorder = recorder();
    recorder.enable();
    let revision = "0123456789abcdef0123456789abcdef01234567";
    recorder.set_build_revision(revision);
    recorder.record_gpu_timing_supported(
        elaris_ui_media::native_surface::GpuTimingCapabilities { render_pass: true, command_buffer: false },
        "Metal",
    );
    recorder.record_frame("main", FrameId(0), &frame(100), None, None, None);
    static NEXT_FILE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "elaris-performance-{}-{}.json",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed),
    ));
    recorder.write_capture(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let capture: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(capture["schema_version"], 4);
    assert_eq!(capture["frames"].as_array().unwrap().len(), 1);
    assert_eq!(capture["metadata"]["build_revision"], revision);
    assert_eq!(capture["metadata"]["rendering_backend"], "Metal");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn configured_capture_is_written_once_on_shutdown() {
    let path = std::env::temp_dir().join(format!(
        "elaris-performance-shutdown-{}.json",
        std::process::id(),
    ));
    let recorder = PerformanceRecorder {
        enabled: AtomicBool::new(true),
        paused: AtomicBool::new(false),
        gpu_diagnostics_enabled: AtomicBool::new(true),
        recording_generation: AtomicU64::new(0),
        capture_written: AtomicBool::new(false),
        state: Mutex::default(),
        capture_path: Some(path.clone()),
    };
    recorder.record_frame("main", FrameId(0), &frame(100), None, None, None);
    recorder.write_configured_capture().unwrap();
    recorder.record_frame("main", FrameId(1), &frame(200), None, None, None);
    recorder.write_configured_capture().unwrap();

    let capture: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(capture["frames"].as_array().unwrap().len(), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn ring_buffer_bytes_are_fixed_and_match_snapshot_reporting() {
    let recorder = recorder();
    recorder.enable();
    recorder.record_frame("main", FrameId(0), &frame(100), None, None, None);
    let snapshot = recorder.snapshot();
    assert_eq!(frame_record_size_bytes(), std::mem::size_of::<Option<FrameRecord>>() * FRAME_CAPACITY);
    assert_eq!(snapshot.retained_frame_bytes, frame_record_size_bytes());
    assert_eq!(snapshot.windows[0].retained_frame_bytes, frame_record_size_bytes());
}

#[test]
#[ignore = "manual recorder overhead sample"]
fn recorder_overhead_sample() {
    const FRAMES: u64 = 30_000;
    let sample = frame(1_000);
    let mut detailed_sample = frame(1_000);
    for (reason, coalesced) in [
        (RedrawReason::PointerInput, false),
        (RedrawReason::PointerInput, true),
        (RedrawReason::Animation, true),
        (RedrawReason::LayoutInvalidation, false),
        (RedrawReason::ExternalSurfaceUpdate, false),
    ] {
        detailed_sample.invalidations.record(reason, coalesced);
    }
    detailed_sample.animations = AnimationMeasurements {
        active_tracks: 3,
        tracks_started: 1,
        tracks_retargeted: 2,
        update: Some(StageTiming { wall: Duration::from_micros(25), cpu: Some(Duration::from_micros(20)) }),
        ..AnimationMeasurements::default()
    };
    let disabled = recorder();
    let before = crate::tooling::test_alloc::allocs();
    let start = crate::time::now();
    for id in 0..FRAMES {
        disabled.record_frame("main", FrameId(id), &sample, None, None, None);
    }
    let disabled_elapsed = start.elapsed();
    let disabled_allocs = crate::tooling::test_alloc::allocs() - before;

    let basic = recorder();
    basic.enable();
    basic.record_frame("main", FrameId(0), &sample, None, None, None);
    let before = crate::tooling::test_alloc::allocs();
    let start = crate::time::now();
    for id in 1..=FRAMES {
        basic.record_frame("main", FrameId(id), &sample, None, None, None);
    }
    let basic_elapsed = start.elapsed();
    let basic_allocs = crate::tooling::test_alloc::allocs() - before;

    let detailed = recorder();
    detailed.enable();
    detailed.record_frame("main", FrameId(0), &detailed_sample, None, None, None);
    let before = crate::tooling::test_alloc::allocs();
    let start = crate::time::now();
    for id in 1..=FRAMES {
        detailed.record_frame("main", FrameId(id), &detailed_sample, None, None, None);
    }
    let detailed_elapsed = start.elapsed();
    let detailed_allocs = crate::tooling::test_alloc::allocs() - before;

    let sampled = recorder();
    sampled.enable();
    sampled.record_frame("main", FrameId(0), &detailed_sample, None, None, None);
    let before = crate::tooling::test_alloc::allocs();
    let start = crate::time::now();
    for id in 1..=FRAMES {
        sampled.record_frame("main", FrameId(id), &detailed_sample, None, None, None);
        if id % 60 == 0 { let _ = sampled.snapshot(); }
    }
    let sampled_elapsed = start.elapsed();
    let sampled_allocs = crate::tooling::test_alloc::allocs() - before;

    eprintln!(
        "recorder overhead ({FRAMES} frames): disabled {:.1} ns/frame, {disabled_allocs} allocs; basic {:.1} ns/frame, {basic_allocs} allocs; invalidation+animation {:.1} ns/frame, {detailed_allocs} allocs; snapshot/60 {:.1} ns/frame, {sampled_allocs} allocs; slots/window {} B, slots/16 windows {} B",
        disabled_elapsed.as_nanos() as f64 / FRAMES as f64,
        basic_elapsed.as_nanos() as f64 / FRAMES as f64,
        detailed_elapsed.as_nanos() as f64 / FRAMES as f64,
        sampled_elapsed.as_nanos() as f64 / FRAMES as f64,
        frame_record_size_bytes(),
        frame_record_size_bytes() * WINDOW_CAPACITY,
    );
}
