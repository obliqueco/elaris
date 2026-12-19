import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from frame_capture import build_capture, percentile


class FrameCaptureTests(unittest.TestCase):
    def test_source_capture_revision_is_not_replaced_by_converter_checkout(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "capture.json"
            captured_revision = "a" * 40
            source.write_text(json.dumps({
                "schema_version": 4,
                "metadata": {"build_revision": captured_revision, "os": "macos"},
                "frames": [],
            }), encoding="utf-8")
            with patch("frame_capture.git_revision", return_value="b" * 40), patch(
                "frame_capture.git_dirty", return_value=False,
            ):
                capture = build_capture(source, "Metal", root)

        self.assertEqual(capture["metadata"]["build_revision"], captured_revision)
        self.assertIsNone(capture["metadata"]["working_tree_dirty"])
        self.assertEqual(capture["metadata"]["source_capture"]["build_revision"], captured_revision)

    def test_capture_filters_sensitive_fields_and_aggregates_durations(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "frames.jsonl"
            source.write_text(
                json.dumps({"t": 10, "total": 8_000_000, "layout": 2_000_000,
                            "layout_cpu": 750_000,
                            "url": "https://private.invalid", "asked": ["/Users/alice/file.rs:1"]})
                + "\n"
                + json.dumps({"end": True, "frames": 1, "footprint": 123})
                + "\n",
                encoding="utf-8",
            )
            capture = build_capture(source, "Metal", root, scenario="static_idle", build_configuration="release")

        self.assertEqual(capture["schema_version"], 4)
        self.assertEqual(len(capture["frames"]), 1)
        self.assertNotIn("url", capture["frames"][0])
        self.assertNotIn("asked", capture["frames"][0])
        self.assertEqual(capture["aggregates"]["total_ms"]["mean"], 8.0)
        self.assertEqual(capture["aggregates"]["layout_cpu_ms"]["mean"], 0.75)
        self.assertIsNone(capture["aggregates"]["paint_ms"]["p95"])
        self.assertEqual(capture["metadata"]["scenario"], "static_idle")
        self.assertEqual(capture["metadata"]["build_configuration"], "release")
        self.assertIn("working_tree_dirty", capture["metadata"])

    def test_aggregates_sample_variance_in_squared_milliseconds(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "frames.jsonl"
            source.write_text(
                json.dumps({"total": 1_000_000}) + "\n" + json.dumps({"total": 3_000_000}) + "\n",
                encoding="utf-8",
            )
            capture = build_capture(source, None, Path(tmp))

        aggregate = capture["aggregates"]["total_ms"]
        self.assertEqual(aggregate["sample_count"], 2)
        self.assertEqual(aggregate["mean"], 2.0)
        self.assertEqual(aggregate["sample_variance_ms2"], 2.0)

    def test_percentile_uses_nearest_rank(self):
        self.assertEqual(percentile([float(n) for n in range(1, 101)], 0.95), 95.0)

    def test_empty_capture_has_explicit_missing_samples(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "empty.jsonl"
            source.write_text("", encoding="utf-8")
            capture = build_capture(source, None, Path(tmp))

        self.assertEqual(capture["frames"], [])
        self.assertEqual(capture["aggregates"]["total_ms"]["sample_count"], 0)
        self.assertIsNone(capture["aggregates"]["total_ms"]["mean"])

    def test_reads_legacy_capture_and_preserves_explicit_unavailable_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "legacy.json"
            source.write_text(json.dumps({
                "schema_version": 1,
                "metadata": {"private": "ignored"},
                "frames": [{"window_id": 2, "frame_id": 8, "cpu": None,
                            "layout_cpu": None, "url": "https://private.invalid"}],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        self.assertEqual(capture["schema_version"], 4)
        self.assertIsNone(capture["frames"][0]["cpu"])
        self.assertIsNone(capture["frames"][0]["layout_cpu"])
        self.assertNotIn("url", capture["frames"][0])
        self.assertNotIn("private", json.dumps(capture))
        self.assertIsNone(capture["window_invalidation_statistics"]["2"]["total_requests"])

    def test_reads_schema_two_and_filters_nested_diagnostic_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "new.json"
            source.write_text(json.dumps({
                "schema_version": 2,
                "frames": [{"window_id": 2, "frame_id": 9, "t": 1000, "request_to_processing": None,
                            "animation_update": 1200,
                            "invalidation_requests": 2, "coalesced_requests": 1,
                            "layout_requests": 0, "paint_requests": 2,
                            "external_surface_requests": 0, "active_animation_tracks": 1,
                            "animation_source_association": "single_active_source",
                            "animation_sources": [
                                {"id": 2, "name": "tabs", "tracks_started": 1, "active_tracks": 1,
                                 "animation_redraw_requests_associated": 1, "tab_title": "private"},
                                {"id": 99, "name": "https://private.invalid", "active_tracks": 4},
                            ],
                            "invalidation_causes": [
                                {"reason": "pointer_input", "requests": 2},
                                {"reason": "alice-private-tab-title", "requests": 1},
                            ],
                            "presentation_classification": "late_within_refresh",
                            "title": "private tab"},
                           {"window_id": 2, "frame_id": 10, "t": 1_000_001_000,
                            "invalidation_requests": 1, "coalesced_requests": 0,
                            "layout_requests": 0, "paint_requests": 1,
                            "external_surface_requests": 0, "active_animation_tracks": 0,
                            "invalidation_causes": [{"reason": "animation", "requests": 1}]}],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        frame = capture["frames"][0]
        self.assertIsNone(frame["request_to_processing"])
        self.assertEqual(frame["animation_update"], 1200)
        self.assertEqual(frame["animation_sources"], [{
            "id": 2, "name": "tabs", "tracks_started": 1, "active_tracks": 1,
            "animation_redraw_requests_associated": 1,
        }])
        self.assertEqual(frame["invalidation_causes"], [{"reason": "pointer_input", "requests": 2}])
        self.assertEqual(frame["presentation_classification"], "late_within_refresh")
        self.assertNotIn("private", json.dumps(capture))
        stats = capture["window_invalidation_statistics"]["2"]
        self.assertEqual(stats["total_requests"], 3)
        self.assertEqual(stats["redraw_requests_per_second"], 3.0)
        self.assertEqual(stats["frames_with_active_tracks"], 1)
        self.assertEqual(stats["frames_without_active_tracks"], 1)
        pointer = next(cause for cause in stats["causes"] if cause["reason"] == "pointer_input")
        self.assertEqual(pointer["requests"], 2)
        self.assertEqual(pointer["requests_per_second"], 2.0)

    def test_animation_rate_counts_only_consecutive_active_frames(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "animation.json"
            source.write_text(json.dumps({
                "schema_version": 4,
                "frames": [
                    {"window_id": 1, "t": 0, "active_animation_tracks": 1},
                    {"window_id": 1, "t": 16_000_000, "active_animation_tracks": 0},
                    {"window_id": 1, "t": 32_000_000, "active_animation_tracks": 1},
                    {"window_id": 1, "t": 48_000_000, "active_animation_tracks": 1},
                ],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        stats = capture["window_invalidation_statistics"]["1"]
        self.assertAlmostEqual(stats["rendered_frames_per_second_during_animation"], 62.5)

    def test_reads_gpu_render_pass_timing_from_schema_three_and_keeps_missing_samples_unavailable(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "gpu.json"
            source.write_text(json.dumps({
                "schema_version": 3,
                "frames": [
                    {"window_id": 1, "frame_id": 4, "gpu_render_pass": 250_000, "url": "private"},
                    {"window_id": 1, "frame_id": 5, "gpu_render_pass": None},
                ],
            }), encoding="utf-8")
            capture = build_capture(source, "Metal", root)

        self.assertEqual(capture["frames"][0]["gpu_render_pass"], 250_000)
        self.assertIsNone(capture["frames"][1]["gpu_render_pass"])
        self.assertEqual(capture["aggregates"]["gpu_render_pass_ms"]["sample_count"], 1)
        self.assertEqual(capture["aggregates"]["gpu_render_pass_ms"]["mean"], 0.25)
        self.assertNotIn("url", json.dumps(capture))

    def test_schema_four_adds_command_buffer_gpu_timing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "gpu-execution.json"
            source.write_text(json.dumps({
                "schema_version": 4,
                "gpu_resources": {
                    "gpu_timing_supported": True,
                    "gpu_execution_timing_supported": True,
                },
                "frames": [{"window_id": 1, "frame_id": 2, "gpu_execution": 800_000, "credential": "private"}],
            }), encoding="utf-8")
            capture = build_capture(source, "Metal", root)

        self.assertEqual(capture["schema_version"], 4)
        self.assertEqual(capture["frames"][0]["gpu_execution"], 800_000)
        self.assertEqual(capture["aggregates"]["gpu_execution_ms"]["mean"], 0.8)
        self.assertIs(capture["gpu_resources"]["gpu_execution_timing_supported"], True)
        self.assertNotIn("credential", json.dumps(capture))

    def test_resource_counters_keep_the_allow_list_and_explicit_unavailable_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "resources.json"
            source.write_text(json.dumps({
                "schema_version": 3,
                "gpu_resources": {
                    "scope": "shared_wgpu_device", "supported": True,
                    "gpu_diagnostics_enabled": True,
                    "gpu_timing_supported": True,
                    "estimated_bytes_supported": False,
                    "memory_allocation_count_supported": False,
                    "current": {"textures": 10, "buffers": 4, "estimated_tracked_bytes": 4096, "device_name": "private"},
                    "peak": {"textures": 11}, "sampled_allocations": {"textures": 2},
                    "sampled_releases": None, "sample_count": 3, "private": "https://private.invalid",
                },
                "frames": [],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        self.assertEqual(capture["gpu_resources"]["scope"], "shared_wgpu_device")
        self.assertIs(capture["gpu_resources"]["gpu_diagnostics_enabled"], True)
        self.assertIs(capture["gpu_resources"]["gpu_timing_supported"], True)
        self.assertIs(capture["gpu_resources"]["estimated_bytes_supported"], False)
        self.assertIs(capture["gpu_resources"]["memory_allocation_count_supported"], False)
        self.assertEqual(capture["gpu_resources"]["current"], {
            "textures": 10, "buffers": 4,
        })
        self.assertIsNone(capture["gpu_resources"]["sampled_releases"])
        self.assertNotIn("private", json.dumps(capture))

    def test_presentation_summary_keeps_unavailable_and_deadline_values_separate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "presentation.json"
            source.write_text(json.dumps({
                "schema_version": 3,
                "metadata": {
                    "captured_at": "2026-12-03T10:00:00Z", "url": "private",
                    "rendering_backend": "https://private.invalid",
                },
                "frames": [
                    {"window_id": 1, "presentation_classification": "on_time",
                     "presentation_offset_ns": 0, "cpu_over_budget": False, "missed_deadline": False},
                    {"window_id": 1, "presentation_classification": "late_by_refresh",
                     "presentation_offset_ns": 20_000_000, "cpu_over_budget": True, "missed_deadline": True},
                    {"window_id": 1, "presentation_classification": ["private"],
                     "presentation_offset_ns": None, "cpu_over_budget": None, "missed_deadline": None},
                ],
            }), encoding="utf-8")
            capture = build_capture(source, "Metal", root, scenario="inspector_interaction")

        summary = capture["window_presentation_statistics"]["1"]
        self.assertEqual(summary["classifications"], {
            "on_time": 1, "late_within_refresh": 0, "late_by_refresh": 1, "unavailable": 1,
        })
        self.assertEqual(summary["target_lateness_ms"]["mean"], 10.0)
        self.assertEqual(summary["cpu_budget_overruns"], 1)
        self.assertEqual(summary["deadline_misses"], 1)
        self.assertEqual(capture["metadata"]["source_capture"]["captured_at"], "2026-12-03T10:00:00Z")
        self.assertNotIn("rendering_backend", capture["metadata"]["source_capture"])
        self.assertNotIn("private", json.dumps(capture))

    def test_per_window_layer_target_samples_are_allowlisted(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "layers.json"
            source.write_text(json.dumps({
                "schema_version": 3,
                "frames": [{"window_id": 1, "frame_id": 4, "layer_targets": {
                    "live_targets": 3, "estimated_tracked_bytes": 8192,
                    "peak_live_targets": 5, "peak_estimated_tracked_bytes": 16384,
                    "allocations": 9, "releases": 4, "reuses": 7,
                    "allocations_since_previous_frame": None,
                    "releases_since_previous_frame": False,
                    "surface_title": "private",
                }}],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        self.assertEqual(capture["frames"][0]["layer_targets"], {
            "live_targets": 3, "estimated_tracked_bytes": 8192,
            "peak_live_targets": 5, "peak_estimated_tracked_bytes": 16384,
            "allocations": 9, "releases": 4, "reuses": 7,
            "allocations_since_previous_frame": None,
        })
        self.assertNotIn("private", json.dumps(capture))

    def test_malformed_animation_sources_are_dropped_without_leaking_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / "malformed.json"
            source.write_text(json.dumps({
                "schema_version": 2,
                "frames": [
                    {"window_id": 1, "frame_id": 1,
                     "animation_sources": {"url": "https://private.invalid"}},
                    {"window_id": 1, "frame_id": 2, "animation_sources": None},
                    {"window_id": 1, "frame_id": 3,
                     "animation_sources": [
                         {"id": [2], "name": "private-list"},
                         {"id": {"private.invalid": 2}, "name": "private-dict"},
                         {"id": True, "name": "private-bool"},
                     ]},
                ],
            }), encoding="utf-8")
            capture = build_capture(source, None, root)

        self.assertNotIn("animation_sources", capture["frames"][0])
        self.assertIsNone(capture["frames"][1]["animation_sources"])
        self.assertEqual(capture["frames"][2]["animation_sources"], [])
        self.assertNotIn("private.invalid", json.dumps(capture))
        self.assertNotIn("private-list", json.dumps(capture))
        self.assertNotIn("private-dict", json.dumps(capture))
        self.assertNotIn("private-bool", json.dumps(capture))


if __name__ == "__main__":
    unittest.main()
