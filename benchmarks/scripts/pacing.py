# SPDX-License-Identifier: GPL-3.0-only
"""Window motion diagnostics. All timestamps share the macOS host clock."""

from bisect import bisect_right
import math


def distribution(values):
    ordered = sorted(values)
    return [round(ordered[math.ceil(len(values) * p) - 1], 3) for p in (.5, .95, .99, 1)]


def stage_timing(frames, stage):
    """Wall and estimated off-CPU milliseconds for one logged main-thread stage."""
    elapsed = []
    off_cpu = []
    for frame in frames:
        wall = frame.get(stage)
        if wall is None:
            continue
        elapsed.append(wall / 1e6)
        cpu = frame.get(stage + "_cpu")
        if cpu is not None:
            # Clocks are sampled separately. Descheduling also counts as off-CPU.
            off_cpu.append(max(0, wall - cpu) / 1e6)
    return {name: distribution(values) for name, values in
            (("wall", elapsed), ("off_cpu", off_cpu)) if values}


def analyze(times, events, frames, hz=60):
    """Correlate motion gaps with input and host work without assuming one frame per event."""
    period = 1 / hz
    if len(times) < 2 or any(b <= a for a, b in zip(times, times[1:])):
        raise ValueError("Expected increasing window timestamps")
    if any(b < a for a, b in zip(events, events[1:])):
        raise ValueError("Input timestamps must be ordered")

    gaps = [(b - a) * 1000 for a, b in zip(times, times[1:])]
    holds = []
    fields = ("t", "inputs", "cpu", "total", "acquire", "build", "submit", "present", "why")
    for start, end in zip(times, times[1:]):
        if end - start <= 1.5 * period:
            continue
        # Keep a two-refresh lead-in. Input and encoding can precede a visible hold.
        since = start - 2 * period
        inputs = events[bisect_right(events, since):bisect_right(events, end)]
        nearby = [
            {key: frame.get(key) for key in fields}
            for frame in frames if since <= frame["t"] / 1e9 <= end
        ]
        holds.append(dict(start=start, end=end, gap_ms=(end - start) * 1000,
                         inputs=inputs, frames=nearby))

    return dict(refresh_hz=hz, intervals=len(gaps), motion_ms=distribution(gaps),
                input_ms=distribution([(b - a) * 1000 for a, b in zip(events, events[1:])])
                if len(events) > 1 else None,
                long_percent=100 * len(holds) / len(gaps), long_intervals=holds)


def check_paced(report, times, events, max_long_percent, max_gap_ms):
    """Reject inadequate input coverage separately from slow output."""
    if len(events) < 2 or report["input_ms"][-1] > 1500 / report["refresh_hz"]:
        return "Invalid trial: input delivery stalled"
    if times[0] - events[0] > max_gap_ms / 1000 or events[-1] - times[-1] > max_gap_ms / 1000:
        return "Motion failed to cover the input stream"
    if report["long_percent"] > max_long_percent:
        return "Long interval rate exceeded budget"
    if report["motion_ms"][-1] > max_gap_ms:
        return "Worst motion interval exceeded budget"
    return None
