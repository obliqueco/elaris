// SPDX-License-Identifier: GPL-3.0-only

//! Refresh-rate-aware presentation calculations for the performance inspector.

use elaris_ui::performance::{FrameId, FrameRecord, Metric, MetricStatistics};

use super::{GraphMetric, State};

pub(super) const GRAPH_POINT_LIMIT: usize = 120;

fn graph_bucket_size(frame_count: usize) -> usize {
    frame_count.div_ceil(GRAPH_POINT_LIMIT).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GraphPoint {
    pub(super) frame_id: FrameId,
    pub(super) value_ms: Option<f64>,
    pub(super) target_ms: Option<f64>,
    pub(super) expensive: bool,
    pub(super) selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FrameGraph {
    pub(super) points: Vec<GraphPoint>,
    pub(super) scale_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PresentationStats {
    pub(super) samples: usize,
    pub(super) mean_ms: f64,
    pub(super) median_ms: f64,
    pub(super) p95_ms: f64,
    pub(super) p99_ms: f64,
}

pub(super) fn statistics(state: &State, metric: Metric) -> Option<&MetricStatistics> {
    state
        .selected_browser()?
        .snapshot
        .windows
        .first()?
        .statistics
        .iter()
        .find(|statistics| statistics.metric == metric)
}

pub(super) fn latest_frame(state: &State) -> Option<&FrameRecord> {
    state.frames().last()
}

pub(super) fn selected_frame(state: &State) -> Option<&FrameRecord> {
    let selected = state.selected_frame?;
    state
        .frames()
        .iter()
        .find(|frame| frame.frame_id == selected)
}

pub(super) fn frame_graph(state: &State, metric: GraphMetric) -> FrameGraph {
    graph(state.frames(), metric, state.selected_frame)
}

fn graph(frames: &[FrameRecord], metric: GraphMetric, selected: Option<FrameId>) -> FrameGraph {
    if frames.is_empty() {
        return FrameGraph {
            points: Vec::new(),
            scale_ms: None,
        };
    }

    let bucket_size = graph_bucket_size(frames.len());
    let points = frames
        .chunks(bucket_size)
        .map(|bucket| {
            let selected_in_bucket = bucket.iter().any(|frame| Some(frame.frame_id) == selected);
            let chosen = bucket
                .iter()
                .filter_map(|frame| metric_ms(frame, metric).map(|value| (frame, value)))
                .max_by(|(_, left), (_, right)| left.total_cmp(right));
            let frame = chosen.map_or_else(|| bucket[bucket.len() - 1], |(frame, _)| *frame);
            let value_ms = chosen.map(|(_, value)| value);
            let target_ms = frame
                .refresh_interval
                .map(|interval| interval.as_secs_f64() * 1000.0);
            let expensive = match (value_ms, target_ms) {
                (Some(value), Some(target)) => value > target,
                _ => false,
            } || frame.presentation.missed_deadline == Some(true)
                || (metric == GraphMetric::Cpu && frame.cpu_over_budget == Some(true));
            GraphPoint {
                frame_id: frame.frame_id,
                value_ms,
                target_ms,
                expensive,
                selected: selected_in_bucket,
            }
        })
        .collect::<Vec<_>>();

    let scale_ms = graph_scale(
        points
            .iter()
            .flat_map(|point| [point.value_ms, point.target_ms]),
    );
    FrameGraph { points, scale_ms }
}

fn graph_scale(values: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    values
        .into_iter()
        .flatten()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .max_by(f64::total_cmp)
        .map(|largest| {
            if largest == 0.0 {
                f64::EPSILON
            } else {
                largest * 1.12
            }
        })
}

fn metric_ms(frame: &FrameRecord, metric: GraphMetric) -> Option<f64> {
    let duration = match metric {
        GraphMetric::Cpu => frame.timings.total_cpu,
        GraphMetric::Wall => frame.timings.total_wall,
        // Keep GPU execution separate from CPU submission and render-pass duration.
        GraphMetric::GpuExecution => frame.gpu_execution,
        GraphMetric::GpuRenderPass => frame.gpu_render_pass,
    }?;
    Some(duration.as_secs_f64() * 1000.0)
}

pub(super) fn active_render_rate_fps(state: &State) -> Option<f64> {
    active_rate_fps(state.frames().windows(2).filter_map(|pair| {
        let previous = &pair[0];
        let current = &pair[1];
        Some((
            current.timings.frame_interval?,
            previous.animations.active_tracks > 0 && current.animations.active_tracks > 0,
        ))
    }))
}

fn active_rate_fps(
    intervals: impl IntoIterator<Item = (std::time::Duration, bool)>,
) -> Option<f64> {
    let active_intervals = intervals
        .into_iter()
        .filter_map(|(interval, active)| active.then_some(interval.as_secs_f64()))
        .filter(|seconds| *seconds > 0.0)
        .collect::<Vec<_>>();
    if active_intervals.is_empty() {
        return None;
    }
    let mean_interval = active_intervals.iter().sum::<f64>() / active_intervals.len() as f64;
    (mean_interval.is_finite() && mean_interval > 0.0).then_some(1.0 / mean_interval)
}

pub(super) fn presentation_stats(state: &State) -> Option<PresentationStats> {
    let mut lateness_ms = state
        .frames()
        .iter()
        .filter_map(|frame| {
            let target = frame.presentation.target?.as_nanos();
            let presented = frame.presentation.presented?.as_nanos();
            Some((presented as i128 - target as i128) as f64 / 1_000_000.0)
        })
        .collect::<Vec<_>>();
    if lateness_ms.is_empty() {
        return None;
    }
    lateness_ms.sort_by(f64::total_cmp);
    let mean_ms = lateness_ms.iter().sum::<f64>() / lateness_ms.len() as f64;
    let percentile = |q: f64| {
        let index = ((lateness_ms.len() as f64 * q).ceil() as usize)
            .saturating_sub(1)
            .min(lateness_ms.len() - 1);
        lateness_ms[index]
    };
    Some(PresentationStats {
        samples: lateness_ms.len(),
        mean_ms,
        median_ms: percentile(0.5),
        p95_ms: percentile(0.95),
        p99_ms: percentile(0.99),
    })
}

pub(super) fn duration_ms(duration: Option<std::time::Duration>) -> Option<f64> {
    duration.map(|duration| duration.as_secs_f64() * 1000.0)
}

pub(super) fn timestamp_offset_ms(
    timestamp: Option<elaris_ui::performance::FrameTimestamp>,
    started: u64,
) -> Option<f64> {
    let timestamp = timestamp?.as_nanos();
    Some((timestamp as i128 - started as i128) as f64 / 1_000_000.0)
}

pub(super) fn format_ms(value: Option<f64>) -> String {
    value.map_or_else(|| "Unavailable".to_owned(), |ms| format!("{ms:.2} ms"))
}

pub(super) fn format_signed_ms(value: Option<f64>) -> String {
    value.map_or_else(|| "Unavailable".to_owned(), |ms| format!("{ms:+.2} ms"))
}

pub(super) fn refresh_rate_hz(state: &State) -> Option<f64> {
    let interval = latest_frame(state)?.refresh_interval?;
    let seconds = interval.as_secs_f64();
    (seconds > 0.0).then_some(1.0 / seconds)
}

pub(super) fn frame_budget_ms(state: &State) -> Option<f64> {
    latest_frame(state)?
        .refresh_interval
        .map(|interval| interval.as_secs_f64() * 1000.0)
}

pub(super) fn frame_id_label(frame: &FrameRecord) -> String {
    format!("#{}", frame.frame_id.value())
}
