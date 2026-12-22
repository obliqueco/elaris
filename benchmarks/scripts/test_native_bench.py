import importlib.util
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("native_bench", Path(__file__).with_name("native_bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)
converter = runpy.run_path(str(bench.ROOT / "tools/benchmarks/frame_capture.py"))

class NativeBenchTests(unittest.TestCase):
    def test_rejects_unsupported_count_and_defaults_idle(self):
        args = bench.parse_args(["ordinary"])
        self.assertEqual((args.count, args.runs, args.idle_seconds), (10, 3, 60))
        with self.assertRaises(SystemExit): bench.parse_args(["ordinary", "--count", "11"])

    def test_explicit_idle_seconds_match_the_child_environment(self):
        args = bench.parse_args(["ordinary", "--idle-seconds", "10"])
        with tempfile.TemporaryDirectory() as directory:
            raw = Path(directory) / "capture.json"
            proc = Mock(returncode=0)
            proc.poll.return_value = 0
            with patch.object(bench.subprocess, "Popen", return_value=proc) as launch:
                bench.capture_workload(Path("fake"), raw, "ordinary", 10, args.idle_seconds)
            self.assertEqual(launch.call_args.kwargs["env"]["ELARIS_NATIVE_BENCH_IDLE_SECONDS"], "10")

    def test_summary_keeps_each_successful_runs_samples(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            example = root / "target/release/examples/native_integration_bench"
            example.parent.mkdir(parents=True)
            example.write_bytes(b"example")
            output = root / "output"
            boundaries = {"warmup_end_ns": 0, "idle_end_ns": 2,
                          "active_end_ns": 4, "settling_end_ns": 6}

            def capture(_binary, raw, _workload, _count, _idle_seconds):
                run = int(raw.name.split("run")[1].split(".")[0])
                frames = [{"t": 0, "cpu": 1}, {"t": 12_000_000_000, "cpu": 2,
                           "animation_tracks_started": 1, "active_animation_tracks": 1}]
                raw.write_text(json.dumps({"frames": frames if run < 3 else []}))
                return 0, True, [{"monotonic_ns": 1, "cpu_percent": run, "rss_kib": run * 100}], boundaries, 17

            def run_command(cmd, **_):
                if cmd[0] != "cargo":
                    Path(cmd[3]).write_text(Path(cmd[2]).read_text())
                return Mock(returncode=0)

            with (patch.object(bench, "ROOT", root),
                  patch.object(bench, "capture_workload", side_effect=capture),
                  patch.object(bench, "revision", return_value="abc123"),
                  patch.object(bench.subprocess, "check_output", return_value=""),
                  patch.object(bench.subprocess, "run", side_effect=run_command)):
                self.assertEqual(bench.main(["ordinary", "--runs", "3", "--idle-seconds", "10",
                                             "--output", str(output)]), 1)

            report = json.loads((output / "summary.json").read_text())
            samples = report["process_samples"]
            self.assertEqual(set(samples), {"ordinary-10-run1", "ordinary-10-run2"})
            self.assertEqual(samples["ordinary-10-run1"]["idle_rss_kib_p95"], 100)
            self.assertEqual(samples["ordinary-10-run2"]["idle_cpu_percent_mean"], 2)
            markdown = (output / "summary.md").read_text()
            self.assertIn("Idle: process CPU 1%; RSS p95 100 KiB", markdown)
            self.assertIn("Idle: process CPU 2%; RSS p95 200 KiB", markdown)

    def test_converter_schema_nanoseconds_are_ms_and_phases_are_separate(self):
        with tempfile.TemporaryDirectory() as directory:
            raw = Path(directory) / "raw.json"
            raw.write_text(json.dumps({"schema_version": 4, "metadata": {"build_revision": "abc1234"},
                "frames": [{"t": 1_500_000_001, "cpu": 1_250_000}, {"t": 2_000_000_000, "cpu": 2_500_000, "active_animation_tracks": 1}]}), encoding="utf-8")
            normalized = converter["build_capture"](raw, "Metal", bench.ROOT, "native_control_scaling", "release")
        normalized["metadata"]["benchmark"] = {"build_revision": "abc1234", "workload": "ordinary", "count": 10,
            "phase_boundaries_monotonic_ns": {"warmup_end_ns": 1, "idle_end_ns": 2, "active_end_ns": 2}, "phases": ["warmup", "idle", "active", "post_animation_settling"],
            "idle_seconds": 60, "observed_runtime_seconds": 67}
        boundaries = bench.classify_frames(normalized["frames"], 0)
        normalized["metadata"]["benchmark"]["phase_boundaries_monotonic_ns"] = boundaries
        result = bench.aggregate({"r": normalized})["r"]["phases"]
        self.assertEqual(result["idle"]["cpu_frame_ms_p50"], 1.25)
        self.assertEqual(result["active"]["cpu_frame_ms_p50"], 2.5)
        self.assertEqual(result["idle"]["frame_count"], 1)

    def test_capture_validation_rejects_missing_metadata_or_active_phase(self):
        with self.assertRaises(ValueError): bench.validate_capture({"frames": []}, "ordinary", 10)
        valid = {"metadata": {"benchmark": {"build_revision": "abc", "workload": "ordinary", "count": 10}}, "frames": [{"phase": "idle", "cpu": 0}]}
        with self.assertRaises(ValueError): bench.validate_capture(valid, "ordinary", 10)

    def test_fresh_temp_capture_prevents_stale_reuse(self):
        with tempfile.TemporaryDirectory() as directory:
            raw = Path(directory) / "capture.json"
            raw.write_text("stale", encoding="utf-8")
            proc = Mock(returncode=0); proc.poll.return_value = 0
            def make_capture(*args, env, **kwargs):
                Path(env["RUNE_PERF_CAPTURE"]).write_text("fresh", encoding="utf-8"); return proc
            with patch.object(bench.subprocess, "Popen", side_effect=make_capture):
                code, captured, _, _, elapsed = bench.capture_workload(Path("fake"), raw, "ordinary", 10, 60)
            self.assertEqual((code, captured), (0, True))
            self.assertGreaterEqual(elapsed, 0)
            self.assertEqual(raw.read_text(encoding="utf-8"), "fresh")

if __name__ == "__main__": unittest.main()
