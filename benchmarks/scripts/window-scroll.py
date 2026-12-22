#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Run one isolated Elaris release scroll trial and keep the raw measurements."""

import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import time

from pacing import analyze, check_paced, distribution, stage_timing


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--probe", default="/tmp/window-motion")
    parser.add_argument("--split", action="store_true")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--url")
    source.add_argument("--input", choices=["wheel", "burst", "paced", "paced-warm"],
                        help="paced-warm sends one extra wheel event 350 ms before timing")
    parser.add_argument("--check-pacing", action="store_true",
                        help="Check a 60 Hz paced trial against tail budgets")
    parser.add_argument("--max-long-percent", type=float, default=2.0)
    parser.add_argument("--max-gap-ms", type=float, default=50.0)
    args = parser.parse_args()
    if args.check_pacing and args.input not in ("paced", "paced-warm"):
        parser.error("--check-pacing requires --input paced or paced-warm")
    if args.input and args.split:
        parser.error("Input measurements require a single pane")
    root = args.output.resolve()
    data = root / "data"
    root.mkdir()
    data.mkdir()
    fixture = Path(__file__).resolve().parents[1] / "pages" / "scroll.html"
    if args.input:
        # Keep the same alternating rows but remove the autonomous scroll loop.
        rows, marker, _ = fixture.read_text().partition("let step =")
        if not marker:
            raise SystemExit("Check the scroll fixture before running input measurements")
        fixture = root / "manual.html"
        fixture.write_text(rows + "</script>")
    window = dict(version=5, active_tab=0, favourites=[], tabs=[
        dict(url=args.url or fixture.as_uri(), title="Scrolling", favicon=None)
        for _ in range(20 if args.split else 1)
    ])
    if args.split:
        window["split"] = dict(left=0, right=1, ratio=5000)
    session = dict(format=1, restore_on_launch=True, windows=[window])
    (data / "session.json").write_text(json.dumps(session))
    env = dict(os.environ, ELARIS_DATA_DIR=str(data),
               ELARIS_LADYBIRD_PROFILE_DIR=str(root / "profile"),
               RUNE_FRAME_LOG=str(root / "frames.jsonl"))
    with (root / "browser.log").open("w") as log:
        browser = subprocess.Popen([args.binary], env=env, stdout=log, stderr=log)
        try:
            time.sleep(5)
            with (root / "motion.txt").open("w") as motion:
                command = [args.probe, str(browser.pid), "9"]
                if args.input:
                    command.append(args.input)
                with subprocess.Popen(command, stdout=motion) as probe:
                    cpu = []
                    for _ in range(10):
                        cpu.append(float(subprocess.check_output(
                            ["ps", "-p", str(browser.pid), "-o", "%cpu="])))
                        time.sleep(1)
                    if probe.wait():
                        raise SystemExit("Window capture failed")
            time.sleep(3)
        finally:
            browser.terminate()
            browser.wait(timeout=10)
    (root / "cpu.json").write_text(json.dumps(cpu))
    lines = (root / "motion.txt").read_text().splitlines()
    times = [float(line) for line in lines if not line.startswith("wheel ")]
    events = [float(line.split()[1]) for line in lines if line.startswith("wheel ")]
    if len(times) < 2 or (args.input and not events):
        raise SystemExit("No motion or missing input")
    start, end = (events[0] - .01, events[-1] + .15) if events else (times[0], times[-1])
    frames = root / "frames.jsonl"
    active = []
    if frames.exists():
        with frames.open("rb") as stream:
            # Termination can leave an incomplete final record.
            records = [json.loads(line) for line in stream if line.endswith(b"\n")]
        active = [frame for frame in records if start < frame["t"] / 1e9 < end]
        print("Rune frames", len(active), "view builds", sum(bool(f["view"]) for f in active))
        for field in ("cpu", "build", "total"):
            values = [frame[field] / 1e6 for frame in active if frame.get(field) is not None]
            if values:
                print(field, "p50/p95/p99/max ms", distribution(values))
        for stage in ("acquire", "submit", "present"):
            for metric, values in stage_timing(active, stage).items():
                print(stage, metric, "p50/p95/p99/max ms", values)
    if args.input == "wheel":
        responses = [[t for t in times if start < t < end]
                     for start, end in zip(events, events[1:] + [events[-1] + .19])]
        if any(len(matches) != 1 for matches in responses):
            raise SystemExit("Ambiguous responses. Inspect motion.txt before inferring latency")
        delays = [(match[0] - start) * 1000 for match, start in zip(responses, events)]
        print("wheel samples", len(delays), "p50/p95/p99/max ms", distribution(delays))
        return
    if events:
        times = [t for t in times if t > events[0]]
        if len(times) < 2:
            raise SystemExit("Too few motion samples after input")
    report = analyze(times, events, active)
    (root / "pacing.json").write_text(json.dumps(report, indent=2))
    print("intervals", report["intervals"], "p50/p95/p99/max ms", report["motion_ms"],
          "over 25 ms", len(report["long_intervals"]),
          "median parent CPU %", statistics.median(cpu))
    if args.check_pacing:
        failure = check_paced(report, times, events, args.max_long_percent, args.max_gap_ms)
        if failure:
            raise SystemExit(failure)


if __name__ == "__main__":
    main()
