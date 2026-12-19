#!/usr/bin/env python3
"""Normalize a versioned Elaris UI capture or legacy frame-log JSONL file."""
from __future__ import annotations

import argparse
import json
import math
import platform
import subprocess
from datetime import datetime, timezone
from pathlib import Path
from statistics import median, variance
from typing import Any

SCHEMA_VERSION = 4
# Explicit allow-list: live frame logs can include source paths and wake call sites.
FRAME_FIELDS = {
    "window_id", "frame_id", "t", "inputs", "input", "wakes", "wake", "prebuild", "acquire", "build",
    "view", "commit", "layout", "text", "paint", "apply", "upload", "encode",
    "submit", "present", "gpu_render_pass", "gpu_execution", "total", "cpu", "build_cpu", "acquire_cpu", "encode_cpu",
    "submit_cpu", "present_cpu", "nodes", "shaped", "instances", "animating", "why",
    "next", "poll_due", "loop_due", "damage", "whole", "change", "looped", "loop_why",
    "missed", "loop_check", "render_prepare", "frame_interval", "refresh_interval", "target",
    "cpu_present_completed", "presented", "cpu_over_budget", "missed_deadline",
    "view_cpu", "commit_cpu", "layout_cpu", "text_cpu", "paint_cpu", "apply_cpu",
    "request_to_processing", "presentation_offset_ns", "observed_present_interval",
    "presentation_classification", "layer_targets", "invalidation_requests", "coalesced_requests",
    "invalidation_distinct_causes", "layout_requests", "paint_requests", "external_surface_requests",
    "invalidation_causes",
    "active_animation_tracks", "animation_tracks_started", "animation_tracks_retargeted",
    "animation_tracks_completed", "animation_tracks_cancelled", "animation_update",
    "animation_update_cpu", "animation_sources", "animation_source_association",
}
DURATION_FIELDS = (
    "total", "cpu", "frame_interval", "refresh_interval", "request_to_processing",
    "observed_present_interval", "prebuild", "acquire", "build",
    "view", "commit", "layout", "text", "paint", "apply", "render_prepare", "encode",
    "submit", "present", "gpu_render_pass", "gpu_execution", "view_cpu", "commit_cpu", "layout_cpu", "text_cpu", "paint_cpu", "apply_cpu",
    "animation_update", "animation_update_cpu",
)
REDRAW_REASONS = {
    "initial_window", "pointer_input", "keyboard_input", "reactive_state", "animation",
    "window_resize", "layout_invalidation", "paint_invalidation", "theme_change",
    "external_surface_update", "overlay_update", "explicit_request", "platform_request",
    "unclassified",
}
MOTION_SOURCES = {
    0: "unclassified", 1: "sidebar", 2: "tabs", 3: "hover", 4: "panels", 5: "split_view",
    6: "favourites", 7: "downloads", 8: "loading", 9: "animated_icons", 10: "viewport",
    11: "browser_chrome",
}
SCENARIOS = {
    "cold_start", "warm_start", "static_idle", "tab_open_close", "large_tab_collection",
    "tab_drag_reorder", "sidebar_resize", "sidebar_expand_collapse", "favourite_add_remove",
    "favourite_morph_reorder", "split_view_resize", "downloads_panel_transitions", "window_resize",
    "multiple_windows", "repeated_window_create_destroy", "diagnostics_disabled", "basic_recording",
    "gpu_resources_recording", "inspector_visible_active", "inspector_visible_paused",
    "inspector_closed_recording",
    "inspector_interaction",
    "native_control_scaling", "native_glass_independent", "native_glass_grouped",
    "native_mixed_content", "native_omnibox",
}
GPU_RESOURCE_COUNT_FIELDS = {
    "textures", "buffers", "render_pipelines", "compute_pipelines", "memory_allocations",
    "estimated_tracked_bytes",
}
LAYER_TARGET_FIELDS = {
    "live_targets", "estimated_tracked_bytes", "peak_live_targets", "peak_estimated_tracked_bytes",
    "allocations", "releases", "reuses",
    "allocations_since_previous_frame", "releases_since_previous_frame", "reuses_since_previous_frame",
}


def percentile(values: list[float], q: float) -> float | None:
    if not values:
        return None
    values = sorted(values)
    rank = min(max(math.ceil(len(values) * q), 1), len(values))
    return values[rank - 1]


def invalidation_statistics(frames: list[dict[str, Any]]) -> dict[str, Any]:
    windows: dict[str, list[dict[str, Any]]] = {}
    for frame in frames:
        key = str(frame.get("window_id", 0))
        windows.setdefault(key, []).append(frame)

    result = {}
    for window_id, rows in windows.items():
        rows.sort(key=lambda row: row.get("t", 0))
        timestamps = [row.get("t") for row in rows]
        timestamps_available = all(isinstance(at, int) for at in timestamps)
        elapsed_ns = max(timestamps) - min(timestamps) if timestamps_available and timestamps else 0
        elapsed_seconds = elapsed_ns / 1_000_000_000 if elapsed_ns > 0 else None

        def sum_field(field: str) -> int | None:
            values = [row.get(field) for row in rows]
            if not all(isinstance(value, int) for value in values):
                return None
            return sum(values)

        total_requests = sum_field("invalidation_requests")
        coalesced_requests = sum_field("coalesced_requests")
        layout_requests = sum_field("layout_requests")
        paint_requests = sum_field("paint_requests")
        external_requests = sum_field("external_surface_requests")

        active = [
            isinstance(row.get("active_animation_tracks"), int) and row["active_animation_tracks"] > 0
            for row in rows
        ]
        activity_available = all(isinstance(row.get("active_animation_tracks"), int) for row in rows)
        active_frames = sum(active) if activity_available else None
        idle_frames = len(rows) - active_frames if active_frames is not None else None
        active_requests = None
        idle_requests = None
        if activity_available and all(isinstance(row.get("invalidation_requests"), int) for row in rows):
            active_requests = sum(row["invalidation_requests"] for row, is_active in zip(rows, active) if is_active)
            idle_requests = sum(row["invalidation_requests"] for row, is_active in zip(rows, active) if not is_active)

        active_intervals = 0
        active_ns = 0
        if timestamps_available:
            for earlier, later, earlier_active, later_active in zip(rows, rows[1:], active, active[1:]):
                if earlier_active and later_active:
                    active_intervals += 1
                    active_ns += max(0, later["t"] - earlier["t"])
        active_fps = (
            active_intervals / (active_ns / 1_000_000_000)
            if activity_available and active_intervals and active_ns > 0 else None
        )

        causes = None
        if all(isinstance(row.get("invalidation_causes"), list) for row in rows):
            cause_counts = {reason: {"requests": 0, "frames": 0} for reason in sorted(REDRAW_REASONS)}
            for row in rows:
                seen = set()
                for cause in row["invalidation_causes"]:
                    if not isinstance(cause, dict):
                        continue
                    reason, requests = cause.get("reason"), cause.get("requests")
                    if not isinstance(reason, str) or reason not in REDRAW_REASONS or not isinstance(requests, int):
                        continue
                    cause_counts[reason]["requests"] += requests
                    seen.add(reason)
                for reason in seen:
                    cause_counts[reason]["frames"] += 1
            causes = [
                {
                    "reason": reason,
                    **counts,
                    "requests_per_second": counts["requests"] / elapsed_seconds if elapsed_seconds else None,
                }
                for reason, counts in cause_counts.items()
            ]

        result[window_id] = {
            "total_requests": total_requests,
            "coalesced_requests": coalesced_requests,
            "layout_requests": layout_requests,
            "paint_requests": paint_requests,
            "external_surface_requests": external_requests,
            "redraw_requests_per_second": total_requests / elapsed_seconds if total_requests is not None and elapsed_seconds else None,
            "frames_with_active_tracks": active_frames,
            "frames_without_active_tracks": idle_frames,
            "requests_on_frames_with_active_tracks": active_requests,
            "requests_on_frames_without_active_tracks": idle_requests,
            "rendered_frames_per_second_during_animation": active_fps,
            "causes": causes,
        }
    return result


def presentation_statistics(frames: list[dict[str, Any]]) -> dict[str, Any]:
    windows: dict[str, list[dict[str, Any]]] = {}
    for frame in frames:
        windows.setdefault(str(frame.get("window_id", 0)), []).append(frame)

    result = {}
    classes = ("on_time", "late_within_refresh", "late_by_refresh")
    for window_id, rows in windows.items():
        counts = {name: 0 for name in classes}
        counts["unavailable"] = 0
        offsets = []
        for row in rows:
            classification = row.get("presentation_classification")
            if isinstance(classification, str) and classification in counts:
                counts[classification] += 1
            else:
                counts["unavailable"] += 1
            offset = row.get("presentation_offset_ns")
            if isinstance(offset, int) and not isinstance(offset, bool):
                offsets.append(offset / 1_000_000)
        offsets.sort()

        def percentile_value(q: float) -> float | None:
            if not offsets:
                return None
            return offsets[min(max(math.ceil(len(offsets) * q), 1), len(offsets)) - 1]

        result[window_id] = {
            "sample_count": len(rows),
            "classifications": counts,
            "target_lateness_ms": {
                "sample_count": len(offsets),
                "mean": sum(offsets) / len(offsets) if offsets else None,
                "median": median(offsets) if offsets else None,
                "p95": percentile_value(0.95),
                "p99": percentile_value(0.99),
                "min": min(offsets) if offsets else None,
                "max": max(offsets) if offsets else None,
                "sample_variance_ms2": variance(offsets) if len(offsets) > 1 else None,
            },
            "cpu_budget_overruns": sum(row.get("cpu_over_budget") is True for row in rows),
            "deadline_misses": sum(row.get("missed_deadline") is True for row in rows),
        }
    return result


def source_capture_metadata(path: Path) -> dict[str, Any]:
    try:
        capture = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    if not isinstance(capture, dict) or not isinstance(capture.get("metadata"), dict):
        return {}
    metadata = capture["metadata"]
    result: dict[str, Any] = {}
    captured_at = metadata.get("captured_at")
    if isinstance(captured_at, str):
        try:
            parsed = datetime.fromisoformat(captured_at.replace("Z", "+00:00"))
        except ValueError:
            pass
        else:
            if parsed.tzinfo is not None:
                result["captured_at"] = captured_at
    revision = metadata.get("build_revision")
    if isinstance(revision, str) and 7 <= len(revision) <= 40 and all(
        character in "0123456789abcdefABCDEF" for character in revision
    ):
        result["build_revision"] = revision
    os_name = metadata.get("os")
    if isinstance(os_name, str) and os_name in {"macos", "linux", "windows", "ios", "android", "wasm", "unknown"}:
        result["os"] = os_name
    backend = metadata.get("rendering_backend")
    if isinstance(backend, str) and backend in {"noop", "vulkan", "metal", "dx12", "gl", "webgpu"}:
        result["rendering_backend"] = backend
    working_tree_dirty = metadata.get("working_tree_dirty")
    if isinstance(working_tree_dirty, bool):
        result["working_tree_dirty"] = working_tree_dirty
    return result


def git_revision(cwd: Path) -> str | None:
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=cwd, text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def git_dirty(cwd: Path) -> bool | None:
    try:
        return bool(subprocess.check_output(
            ["git", "status", "--porcelain"], cwd=cwd, text=True, stderr=subprocess.DEVNULL
        ).strip())
    except (OSError, subprocess.CalledProcessError):
        return None


def load_frames(path: Path) -> list[dict[str, Any]]:
    text = path.read_text(encoding="utf-8")
    try:
        capture = json.loads(text)
    except json.JSONDecodeError:
        capture = None
    if isinstance(capture, dict) and isinstance(capture.get("frames"), list):
        version = capture.get("schema_version")
        if version not in (1, 2, 3, 4):
            raise ValueError(f"unsupported capture schema version: {version!r}")
        rows = capture["frames"]
    else:
        rows = [json.loads(line) for line in text.splitlines() if line.strip()]
    frames = []
    for row in rows:
        if not isinstance(row, dict) or row.get("end"):
            continue
        safe = {key: row[key] for key in FRAME_FIELDS if key in row}
        if isinstance(safe.get("invalidation_causes"), list):
            safe["invalidation_causes"] = [
                {"reason": cause["reason"], "requests": cause["requests"]}
                for cause in safe["invalidation_causes"]
                if isinstance(cause, dict)
                and isinstance(cause.get("reason"), str)
                and cause.get("reason") in REDRAW_REASONS
                and isinstance(cause.get("requests"), int)
            ]
        if safe.get("presentation_classification") is not None and (
            not isinstance(safe["presentation_classification"], str)
            or safe["presentation_classification"] not in {"on_time", "late_within_refresh", "late_by_refresh"}
        ):
            safe["presentation_classification"] = None
        if safe.get("animation_source_association") not in {
            "no_active_source", "single_active_source", "multiple_active_sources",
        }:
            safe.pop("animation_source_association", None)
        if "layer_targets" in safe and safe["layer_targets"] is not None:
            raw_layer_targets = safe["layer_targets"]
            if not isinstance(raw_layer_targets, dict):
                safe.pop("layer_targets")
            else:
                safe["layer_targets"] = {
                    field: value
                    for field in LAYER_TARGET_FIELDS
                    if field in raw_layer_targets
                    and ((value := raw_layer_targets[field]) is None
                         or (isinstance(value, int) and not isinstance(value, bool) and value >= 0))
                }
        if "animation_sources" in safe and safe["animation_sources"] is not None and not isinstance(safe["animation_sources"], list):
            safe.pop("animation_sources")
        if isinstance(safe.get("animation_sources"), list):
            sources = []
            for source in safe["animation_sources"]:
                if not isinstance(source, dict):
                    continue
                source_id = source.get("id")
                if not isinstance(source_id, int) or isinstance(source_id, bool) or source_id not in MOTION_SOURCES:
                    continue
                item = {"id": source_id, "name": MOTION_SOURCES[source_id]}
                for field in (
                    "tracks_started", "tracks_retargeted", "tracks_completed", "tracks_cancelled",
                    "active_tracks", "hidden_active_tracks", "animation_redraw_requests_associated",
                ):
                    value = source.get(field)
                    if isinstance(value, int) and not isinstance(value, bool) and value >= 0:
                        item[field] = value
                sources.append(item)
            safe["animation_sources"] = sources
        frames.append(safe)
    return frames


def load_gpu_resources(path: Path) -> dict[str, Any] | None:
    try:
        capture = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(capture, dict) or capture.get("schema_version") not in (1, 2, 3, 4):
        return None
    raw = capture.get("gpu_resources")
    if not isinstance(raw, dict):
        return None

    def counts(value: Any) -> dict[str, int] | None:
        if not isinstance(value, dict):
            return None
        return {
            field: count
            for field in GPU_RESOURCE_COUNT_FIELDS
            if not (field == "estimated_tracked_bytes" and raw.get("estimated_bytes_supported") is False)
            and not (field == "memory_allocations" and raw.get("memory_allocation_count_supported") is False)
            if isinstance((count := value.get(field)), int) and not isinstance(count, bool) and count >= 0
        }

    supported = raw.get("supported")
    sample_count = raw.get("sample_count")
    return {
        "scope": "shared_wgpu_device" if raw.get("scope") == "shared_wgpu_device" else None,
        "gpu_diagnostics_enabled": raw.get("gpu_diagnostics_enabled") if isinstance(raw.get("gpu_diagnostics_enabled"), bool) else None,
        "gpu_timing_supported": raw.get("gpu_timing_supported") if isinstance(raw.get("gpu_timing_supported"), bool) else None,
        "gpu_execution_timing_supported": raw.get("gpu_execution_timing_supported")
        if isinstance(raw.get("gpu_execution_timing_supported"), bool) else None,
        "supported": supported if isinstance(supported, bool) else None,
        "estimated_bytes_supported": raw.get("estimated_bytes_supported") if isinstance(raw.get("estimated_bytes_supported"), bool) else None,
        "memory_allocation_count_supported": raw.get("memory_allocation_count_supported") if isinstance(raw.get("memory_allocation_count_supported"), bool) else None,
        "current": counts(raw.get("current")),
        "peak": counts(raw.get("peak")),
        "sampled_allocations": counts(raw.get("sampled_allocations")),
        "sampled_releases": counts(raw.get("sampled_releases")),
        "sample_count": sample_count if isinstance(sample_count, int) and not isinstance(sample_count, bool) and sample_count >= 0 else None,
    }


def build_capture(
    path: Path,
    backend: str | None,
    cwd: Path,
    scenario: str | None = None,
    build_configuration: str | None = None,
    ladybird_revision: str | None = None,
    display_refresh_hz: float | None = None,
) -> dict[str, Any]:
    if scenario is not None and scenario not in SCENARIOS:
        raise ValueError(f"unknown benchmark scenario: {scenario!r}")
    if build_configuration not in (None, "debug", "release"):
        raise ValueError(f"unknown build configuration: {build_configuration!r}")
    if ladybird_revision is not None and (
        len(ladybird_revision) < 7 or len(ladybird_revision) > 40
        or any(character not in "0123456789abcdefABCDEF" for character in ladybird_revision)
    ):
        raise ValueError("Ladybird revision must be a Git commit hash")
    if display_refresh_hz is not None and (not math.isfinite(display_refresh_hz) or display_refresh_hz <= 0):
        raise ValueError("display refresh rate must be finite and positive")

    frames = load_frames(path)
    metrics = {}
    for field in DURATION_FIELDS:
        values = [float(frame[field]) / 1_000_000 for frame in frames if isinstance(frame.get(field), (int, float))]
        metrics[field + "_ms"] = {
            "sample_count": len(values),
            "mean": sum(values) / len(values) if values else None,
            "median": median(values) if values else None,
            "p95": percentile(values, 0.95),
            "p99": percentile(values, 0.99),
            "sample_variance_ms2": variance(values) if len(values) > 1 else None,
            "min": min(values) if values else None,
            "max": max(values) if values else None,
        }
    source_metadata = source_capture_metadata(path)
    source_revision = source_metadata.get("build_revision")
    if source_revision is not None:
        build_revision = source_revision
        working_tree_dirty = source_metadata.get("working_tree_dirty")
    else:
        build_revision = git_revision(cwd)
        working_tree_dirty = git_dirty(cwd)
    return {
        "schema_version": SCHEMA_VERSION,
        "metadata": {
            "converted_at": datetime.now(timezone.utc).isoformat(),
            "build_revision": build_revision,
            "working_tree_dirty": working_tree_dirty,
            "os": platform.platform(),
            "rendering_backend": backend,
            "scenario": scenario,
            "build_configuration": build_configuration,
            "ladybird_revision": ladybird_revision,
            "display_refresh_hz": display_refresh_hz,
            "source_capture": source_metadata,
        },
        "frames": frames,
        "gpu_resources": load_gpu_resources(path),
        "aggregates": metrics,
        "window_invalidation_statistics": invalidation_statistics(frames),
        "window_presentation_statistics": presentation_statistics(frames),
        "limitations": [
            "CPU phase durations come from Elaris UI frame instrumentation.",
            "GPU render-pass time is reported only when a backend timestamp query completed; it is never inferred from CPU submit duration or presented as total command-buffer time.",
            "GPU resource values are shared-device backend counters. Sampled allocation/release counts are net differences between frames and may miss shorter churn; tracked bytes are not physical residency.",
            "Presentation classifications require matching target, refresh interval, and platform feedback; late feedback alone does not prove a visible dropped frame.",
            "Schema v1, v2, v3, and v4 captures and current frame logs are accepted; output uses schema v4 and retains unavailable values as null.",
            "The capture omits source paths, wake call sites, component paths, URLs, page content, and input text.",
        ],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path, help="versioned JSON capture or legacy JSONL frame log")
    parser.add_argument("output", type=Path)
    parser.add_argument("--backend", help="Rendering backend label, for example Metal or wgpu")
    parser.add_argument("--scenario", choices=sorted(SCENARIOS), help="Benchmark scenario for this capture")
    parser.add_argument("--build-configuration", choices=("debug", "release"))
    parser.add_argument("--ladybird-revision", help="Pinned Ladybird Git commit hash")
    parser.add_argument("--display-refresh-hz", type=float, help="Physical display refresh rate used for the run")
    parser.add_argument("--repo", type=Path, default=Path.cwd(), help="Repository root used for build revision")
    args = parser.parse_args()
    capture = build_capture(
        args.capture, args.backend, args.repo, args.scenario, args.build_configuration,
        args.ladybird_revision, args.display_refresh_hz,
    )
    args.output.write_text(json.dumps(capture, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {len(capture['frames'])} frames to {args.output}")


if __name__ == "__main__":
    main()
