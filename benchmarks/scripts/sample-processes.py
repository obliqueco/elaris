#!/usr/bin/env python3
"""Sample an Elaris process and its descendants using macOS/Linux ps."""

import argparse
import csv
import math
import subprocess
import sys
import time
from pathlib import Path


def snapshot():
    output = subprocess.check_output(
        ["ps", "-ax", "-o", "pid=,ppid=,rss=,pcpu=,comm="], text=True
    )
    processes = {}
    children = {}
    for line in output.splitlines():
        pid, parent, rss, cpu, command = line.split(maxsplit=4)
        processes[int(pid)] = (int(rss), cpu, command)
        children.setdefault(int(parent), []).append(int(pid))
    return processes, children



def linux_memory(pid):
    """Return private resident and proportional set sizes in KiB, when readable."""
    try:
        contents = Path(f"/proc/{pid}/smaps_rollup").read_text()
    except OSError:
        # Helpers may exit between ps and this read, and ptrace policy can deny access.
        return None, None
    metrics = {}
    for line in contents.splitlines():
        key, _, value = line.partition(":")
        if key in ("Private_Clean", "Private_Dirty", "Pss"):
            metrics[key] = int(value.split()[0])
    clean, dirty = metrics.get("Private_Clean"), metrics.get("Private_Dirty")
    private = clean + dirty if clean is not None and dirty is not None else None
    return private, metrics.get("Pss")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int, help="Elaris PID, excluding the launcher")
    parser.add_argument("scenario", help="label for this measurement window")
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--interval", type=float, default=1)
    parser.add_argument(
        "--linux-memory-detail", action="store_true",
        help="append private resident and proportional set sizes from /proc (Linux only)",
    )
    args = parser.parse_args()
    if args.samples < 1 or not math.isfinite(args.interval) or args.interval <= 0:
        parser.error("samples and interval must be positive")

    if args.linux_memory_detail and sys.platform != "linux":
        parser.error("--linux-memory-detail requires Linux")
    writer = csv.writer(sys.stdout)
    columns = ["epoch", "scenario", "role", "pid", "rss_kib", "ps_cpu_percent", "command"]
    if args.linux_memory_detail:
        columns += ["private_resident_kib", "pss_kib"]
    writer.writerow(columns)
    for sample in range(args.samples):
        if sample:
            time.sleep(args.interval)
        stamp = f"{time.time():.3f}"
        processes, children = snapshot()
        if args.pid not in processes:
            parser.exit(1, f"Elaris process {args.pid} exited or was not found\n")
        pending = [args.pid]
        while pending:
            pid = pending.pop()
            role = "elaris" if pid == args.pid else "descendant"
            row = [stamp, args.scenario, role, pid, *processes[pid]]
            if args.linux_memory_detail:
                row.extend(linux_memory(pid))
            writer.writerow(row)
            pending.extend(children.get(pid, ()))
        sys.stdout.flush()


if __name__ == "__main__":
    main()
