#!/usr/bin/env python3
"""Run matched native integration workloads and aggregate existing frame captures."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
WORKLOADS = ("ordinary", "native", "mixed", "glass-independent", "glass-grouped")
SCENARIOS = {"ordinary": "native_control_scaling", "native": "native_control_scaling", "mixed": "native_mixed_content", "glass-independent": "native_glass_independent", "glass-grouped": "native_glass_grouped"}


def parse_args(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("workloads", nargs="*")
    p.add_argument("--count", type=int, default=10)
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--idle-seconds", type=int, default=60, help="idle duration in whole seconds (default: 60)")
    p.add_argument("--output", type=Path, default=ROOT / "target/native-bench")
    p.add_argument("--refresh-hz", type=float)
    args = p.parse_args(argv)
    if any(w not in WORKLOADS for w in args.workloads):
        p.error(f"workloads must be selected from: {', '.join(WORKLOADS)}")
    if args.count not in (1, 5, 10, 25, 50, 100) or args.runs < 1 or args.idle_seconds <= 0:
        p.error("count must be supported; runs and whole idle seconds must be positive")
    if sys.platform != "darwin" and any(w != "ordinary" for w in args.workloads or WORKLOADS):
        p.error("native controls and glass workloads require the macOS AppKit backend")
    return args


def aggregate(captures):
    result = {}
    for name, capture in captures.items():
        frames = capture.get("frames", [])
        # The capture converter preserves frame CPU durations as integer nanoseconds.
        phases = {}
        for phase in ("idle", "active"):
            phase_frames = [frame for frame in frames if frame.get("phase") == phase]
            times = sorted(ns / 1_000_000 for frame in phase_frames
                           if type(ns := frame.get("cpu")) is int and ns >= 0)
            def percentile(q):
                return times[min(len(times)-1, round((len(times)-1)*q))] if times else None
            gpu = [ns / 1_000_000 for frame in phase_frames if type(ns := frame.get("gpu_render_pass")) is int and ns >= 0]
            intervals = [ns / 1_000_000 for frame in phase_frames if type(ns := frame.get("observed_present_interval")) is int and ns >= 0]
            phases[phase] = {"frame_count": len(phase_frames), "cpu_sample_count": len(times), "cpu_frame_ms_p50": percentile(.5),
                             "cpu_frame_ms_p95": percentile(.95), "cpu_frame_ms_p99": percentile(.99)}
            phases[phase].update({"gpu_render_pass_ms_p50": percentile_values(gpu, .5),
                                  "presentation_interval_ms_p50": percentile_values(intervals, .5),
                                  "invalidation_requests": sum(int(frame.get("invalidation_requests") or 0) for frame in phase_frames)})
        result[name] = {"runs": len(frames), "phases": phases}
    by_workload = {}
    for name, item in result.items():
        workload = captures[name].get("metadata", {}).get("benchmark", {}).get("workload", name)
        by_workload.setdefault(workload, []).append(item["phases"]["active"]["cpu_frame_ms_p50"])
    for workload, medians in by_workload.items():
        usable = [value for value in medians if value is not None]
        result.setdefault("_run_to_run", {})[workload] = {
            "successful_runs": len(usable),
            "active_p50_mean_ms": statistics.mean(usable) if usable else None,
            "active_p50_stdev_ms": statistics.stdev(usable) if len(usable) > 1 else None,
        }
    return result


def capture_workload(binary, raw, workload, count, idle_seconds):
    # Give this process an empty destination. Only publish a capture it just wrote.
    with tempfile.TemporaryDirectory(dir=raw.parent.resolve()) as directory:
        fresh = Path(directory) / "capture.json"
        env = os.environ.copy()
        env.update(
            ELARIS_NATIVE_BENCH_WORKLOAD=workload,
            ELARIS_NATIVE_BENCH_COUNT=str(count),
            ELARIS_NATIVE_BENCH_AUTOMATED="1",
            ELARIS_NATIVE_BENCH_IDLE_SECONDS=str(idle_seconds),
            RUNE_PERF_CAPTURE=str(fresh),
        )
        proc = subprocess.Popen([str(binary)], cwd=ROOT, env=env)
        launched_ns = time.monotonic_ns()
        samples = []
        try:
            while proc.poll() is None:
                try:
                    out = subprocess.check_output(["ps", "-p", str(proc.pid), "-o", "rss=,pcpu="], text=True).split()
                    if len(out) == 2:
                        samples.append({"monotonic_ns": time.monotonic_ns(), "rss_kib": int(out[0]), "cpu_percent": float(out[1])})
                except subprocess.CalledProcessError:
                    pass
                time.sleep(1)
        finally:
            proc.wait()
        captured = fresh.is_file()
        elapsed_seconds = (time.monotonic_ns() - launched_ns) / 1_000_000_000
        if proc.returncode == 0 and captured:
            fresh.replace(raw)
        boundaries = {"warmup_end_ns": launched_ns + 1_500_000_000,
                      "idle_end_ns": launched_ns + int((1.5 + idle_seconds) * 1_000_000_000),
                      "active_end_ns": launched_ns + int((5.5 + idle_seconds) * 1_000_000_000),
                      "settling_end_ns": launched_ns + int((6.5 + idle_seconds) * 1_000_000_000)}
        return proc.returncode, captured, samples, boundaries, elapsed_seconds


def main(argv=None):
    args = parse_args(argv)
    workloads = args.workloads or list(WORKLOADS)
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    build = subprocess.run(["cargo", "build", "--locked", "--release", "-p", "elaris-ui", "--example", "native_integration_bench", "--features", "frame-profile"], cwd=ROOT)
    if build.returncode:
        return build.returncode
    binary = ROOT / "target/release/examples/native_integration_bench"
    failures, captures, process_samples = [], {}, {}
    for workload in workloads:
        for run in range(1, args.runs + 1):
            stem = f"{workload}-{args.count}-run{run}"
            raw, normalized = args.output / f"{stem}.raw.json", args.output / f"{stem}.json"
            process_path = args.output / f"{stem}.process.json"
            raw.unlink(missing_ok=True)
            normalized.unlink(missing_ok=True)
            process_path.unlink(missing_ok=True)
            returncode, captured, samples, boundaries, elapsed_seconds = capture_workload(binary, raw, workload, args.count, args.idle_seconds)
            expected_seconds = args.idle_seconds + 6.5
            if returncode or not captured or elapsed_seconds < expected_seconds - 2:
                failures.append(f"{stem}: process exit {returncode}; capture {'present' if captured else 'missing'}; runtime {elapsed_seconds:.1f}s (expected about {expected_seconds:.1f}s)")
                continue
            for sample in samples:
                sample["phase"] = phase_at(sample["monotonic_ns"], boundaries)
            idle_samples = [s for s in samples if s["phase"] == "idle"]
            process = {"samples": samples,
                "idle_cpu_percent_mean": statistics.mean(s["cpu_percent"] for s in idle_samples) if idle_samples else None,
                "idle_rss_kib_p95": percentile([s["rss_kib"] for s in idle_samples], .95)}
            process_path.write_text(json.dumps(process, indent=2) + "\n", encoding="utf-8")
            cmd = [sys.executable, str(ROOT / "tools/benchmarks/frame_capture.py"), str(raw), str(normalized), "--scenario", SCENARIOS[workload], "--build-configuration", "release", "--backend", "Metal" if sys.platform == "darwin" else "wgpu"]
            if args.refresh_hz: cmd += ["--display-refresh-hz", str(args.refresh_hz)]
            try:
                source = json.loads(raw.read_text(encoding="utf-8"))
                if not isinstance(source.get("frames"), list) or not source["frames"]:
                    raise ValueError("capture has no frames")
                metadata = source.setdefault("metadata", {})
                if not source["frames"] or type(source["frames"][0].get("t")) is not int:
                    raise ValueError("capture is missing monotonic frame timestamps")
                # Frame `t` uses Rust's host monotonic clock. Anchor the predeclared schedule
                # to its first frame instead of assuming Python and Rust clocks share an origin.
                frame_origin = source["frames"][0]["t"]
                metadata["benchmark"] = {"workload": workload, "count": args.count, "run": run,
                    "idle_seconds": args.idle_seconds, "build_revision": revision(),
                    "working_tree_dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()),
                    "executable_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                    "scheduled_phase_durations_seconds": {"warmup": 1.5, "idle": args.idle_seconds, "active": 4, "post_animation_settling": 1},
            "phases": ["warmup", "idle", "active", "post_animation_settling"], "observed_runtime_seconds": elapsed_seconds}
                frame_boundaries = classify_frames(source["frames"], frame_origin)
                metadata["benchmark"]["phase_boundaries_monotonic_ns"] = frame_boundaries
                raw.write_text(json.dumps(source, indent=2) + "\n", encoding="utf-8")
                subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True)
                converted = json.loads(normalized.read_text(encoding="utf-8"))
                converted["metadata"]["benchmark"] = metadata["benchmark"]
                for frame, original in zip(converted["frames"], source["frames"]):
                    frame["phase"] = original["phase"]
                validate_capture(converted, workload, args.count)
                normalized.write_text(json.dumps(converted, indent=2) + "\n", encoding="utf-8")
                captures[stem] = converted
                process_samples[stem] = process
            except (subprocess.CalledProcessError, json.JSONDecodeError, OSError, ValueError) as exc:
                normalized.unlink(missing_ok=True)
                failures.append(f"{stem}: normalization failed: {exc}")
    report = {"count": args.count, "requested_runs": args.runs, "successful_runs": len(captures), "failed_runs": len(failures), "git_revision": revision(), "display_refresh_hz": args.refresh_hz, "process_samples": process_samples, "results": aggregate(captures), "failures": failures, "limitations": ["CPU/GPU frame timings measure Elaris renderer work; AppKit, Metal driver, and WindowServer compositing costs are not isolated", "GPU/pass timing and presentation values depend on backend instrumentation", "native object lifecycle counts require host-side Instruments validation"]}
    (args.output / "summary.json").write_text(json.dumps(report, indent=2)+"\n")
    lines = ["# Native integration benchmark", "", f"Revision: `{report['git_revision']}` · controls: {args.count} · display refresh: {args.refresh_hz or 'unavailable'} Hz", f"Runs: {len(captures)} successful, {len(failures)} failed", ""]
    for name, result in report["results"].items():
        if name == "_run_to_run":
            continue
        idle, active = result["phases"]["idle"], result["phases"]["active"]
        workload = captures[name]["metadata"]["benchmark"]["workload"]
        process = report["process_samples"][name]
        run_stats = report["results"].get("_run_to_run", {}).get(workload, {})
        lines += [f"## {name}", "", f"Configuration: {args.count} controls; revision `{revision()}`.", f"Idle: process CPU {process.get('idle_cpu_percent_mean', 'unavailable')}%; RSS p95 {process.get('idle_rss_kib_p95', 'unavailable')} KiB; rendered frames {idle['frame_count']}; invalidations {idle['invalidation_requests']}.", f"Active Elaris renderer: CPU p50 {active['cpu_frame_ms_p50']} ms, p95 {active['cpu_frame_ms_p95']} ms, p99 {active['cpu_frame_ms_p99']} ms; GPU render pass p50 {active['gpu_render_pass_ms_p50']} ms; presentation interval p50 {active['presentation_interval_ms_p50']} ms.", f"Run variability: active p50 mean {run_stats.get('active_p50_mean_ms', 'unavailable')} ms, standard deviation {run_stats.get('active_p50_stdev_ms', 'unavailable')} ms.", ""]
    if failures: lines += ["Failures:"] + [f"- {failure}" for failure in failures]
    lines += ["Limitations: Elaris CPU/GPU render timings do not include AppKit, Metal driver, or WindowServer compositing costs. Unsupported GPU and presentation metrics remain unavailable."]
    (args.output / "summary.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Results: {args.output}\nCompleted {len(captures)} runs; failures {len(failures)}")
    return 1 if failures else 0

def revision():
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()

def percentile(values, q):
    if not values:
        return None
    values = sorted(values)
    return values[min(len(values) - 1, round((len(values) - 1) * q))]

def percentile_values(values, q):
    return percentile(values, q)

def phase_at(timestamp_ns, boundaries):
    if timestamp_ns < boundaries["warmup_end_ns"]: return "warmup"
    if timestamp_ns < boundaries["idle_end_ns"]: return "idle"
    if timestamp_ns < boundaries["active_end_ns"]: return "active"
    return "post_animation_settling"

def classify_frames(frames, origin_ns):
    animation_frames = [frame for frame in frames if
        any(type(frame.get(field)) is int and frame[field] > 0 for field in
            ("active_animation_tracks", "animation_tracks_started", "animation_tracks_retargeted",
             "animation_tracks_completed", "animation_tracks_cancelled"))]
    first_active = next((frame["t"] for frame in animation_frames if type(frame.get("t")) is int), None)
    last_active = next((frame["t"] for frame in reversed(animation_frames) if type(frame.get("t")) is int), None)
    boundaries = {"warmup_end_ns": origin_ns + 1_500_000_000,
                  "idle_end_ns": first_active,
                  "active_end_ns": last_active,
                  "settling_end_ns": None}
    for frame in frames:
        stamp = frame.get("t", 0)
        if first_active is None:
            frame["phase"] = "warmup" if stamp < boundaries["warmup_end_ns"] else "idle"
        elif stamp < boundaries["warmup_end_ns"]:
            frame["phase"] = "warmup"
        elif stamp < first_active:
            frame["phase"] = "idle"
        elif stamp <= last_active:
            frame["phase"] = "active"
        else:
            frame["phase"] = "post_animation_settling"
    boundaries["settling_end_ns"] = frames[-1].get("t") if frames else None
    return boundaries

def validate_capture(capture, workload, count):
    if not isinstance(capture, dict) or not isinstance(capture.get("frames"), list):
        raise ValueError("capture frames are missing")
    metadata = capture.get("metadata", {})
    benchmark = metadata.get("benchmark", {}) if isinstance(metadata, dict) else {}
    if not benchmark.get("build_revision") or benchmark.get("workload") != workload or benchmark.get("count") != count:
        raise ValueError("capture metadata does not match requested workload")
    if not benchmark.get("phase_boundaries_monotonic_ns") or benchmark.get("phases") != ["warmup", "idle", "active", "post_animation_settling"]:
        raise ValueError("capture phase metadata is incomplete")
    if benchmark.get("observed_runtime_seconds", 0) < benchmark.get("idle_seconds", 60) + 4.5:
        raise ValueError("benchmark exited before its requested measurement phases completed")
    active = [frame for frame in capture["frames"] if frame.get("phase") == "active" and type(frame.get("cpu")) is int]
    if not active:
        raise ValueError("capture has no active-phase CPU frame samples")

if __name__ == "__main__":
    raise SystemExit(main())
