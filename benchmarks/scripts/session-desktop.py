#!/usr/bin/env python3
"""Run after ./elaris engine build --tests. Requires an interactive desktop."""
# Opens a second profile through the engine's own session path (registry, lease, bind, retire).

import argparse
import ctypes
import json
import os
import runpy
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIB = ROOT / "build/cpp-ladybird/lib"
TARGET = ROOT / "target/session-bench"
SAMPLER = runpy.run_path(str(ROOT / "benchmarks/scripts/sample-processes.py"))
CASES = {"fresh": 0, "warm": 0, "one": 1, "dormant": 1, "shared": 2, "separate": 2, "containers": 3}
EXTRA = {"separate": "BENCH_SECOND", "dormant": "BENCH_DORMANT", "containers": "BENCH_CONTAINERS"}
PAGE = b"""<!doctype html><style>
body { margin-inline: 0; }
@keyframes slide {to {transform: translateX(300px)}}
div {background: navy; width: 100px; height: 100px; animation: slide .5s linear infinite alternate}
</style><div></div><script>fetch('/ready'+location.pathname)</script>"""


def build():
    # Never modify the checkout or overwrite the runtime application.
    with tempfile.TemporaryDirectory() as src:
        with subprocess.Popen(["git", "archive", "HEAD"], stdout=subprocess.PIPE) as archive:
            subprocess.run(["tar", "-xf", "-"], stdin=archive.stdout, cwd=src, check=True)
            if archive.wait():
                raise RuntimeError("git archive failed")
        subprocess.run(["patch", "-p1", "-i", ROOT / "benchmarks/data/session-desktop.diff"],
                       cwd=src, check=True)
        env = dict(os.environ, ELARIS_LADYBIRD_LIB_DIR=str(LIB), ELARIS_SESSION_PROBES="1",
                   CARGO_TARGET_DIR=str(TARGET))
        subprocess.run(["cargo", "build", "--locked", "--profile", "bench-session", "--features", "ladybird-bridge",
                        "-p", "elaris", "--bin", "elaris"], cwd=src, env=env, check=True)


def memory(pid):
    processes, children = SAMPLER["snapshot"]()
    tree = [pid]
    for parent in tree:
        tree.extend(children.get(parent, []))
    rss = sum(processes[p][0] for p in tree)
    sample = {"processes": len(tree), "rss_mib": rss / 1024}
    if sys.platform == "darwin":
        usage = ctypes.CDLL("/usr/lib/libproc.dylib").proc_pid_rusage
        info = (ctypes.c_uint64 * 12)()  # rusage_info_v0
        footprint = 0
        for child in tree:
            if usage(child, 0, info):
                return sample
            footprint += info[9]
        sample["footprint_mib"] = footprint / 2**20
    else:
        pss = [SAMPLER["linux_memory"](p)[1] for p in tree]
        if None not in pss:
            sample["pss_mib"] = sum(pss) / 1024
    return sample


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.server.events[self.path] = time.time_ns() // 1000
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        if self.path.startswith("/tab"):
            self.wfile.write(PAGE)


def measure(server, root, case):
    data = root / "data"
    data.mkdir(exist_ok=True)
    origin = f"http://127.0.0.1:{server.server_port}"
    tabs = [f"/tab{i}" for i in range(CASES[case])]
    if tabs:
        windows = [dict(version=5, tabs=[dict(title="fixture", url=origin + tab)], active_tab=0)
                   for tab in tabs]
        (data / "session.json").write_text(json.dumps(dict(format=1, restore_on_launch=True,
                                                          windows=windows)))
    env = dict(os.environ, HOME=str(root), ELARIS_DATA_DIR=str(data),
               ELARIS_LADYBIRD_PROFILE_DIR=str(root / "engine"),
               ELARIS_DOWNLOAD_DIR=str(root / "downloads"),
               ELARIS_LADYBIRD_RESOURCE_DIR=str(ROOT / "vendor/ladybird/Base/res"))
    for key in ("BENCH_SECOND", "BENCH_DORMANT", "BENCH_CONTAINERS"):
        env.pop(key, None)
    if case in EXTRA:
        env[EXTRA[case]] = "1"
    if sys.platform == "linux":
        env["LD_LIBRARY_PATH"] = f"{LIB}:{LIB.parent}/probes:" + env.get("LD_LIBRARY_PATH", "")
    server.events = {}
    log = root / "samples"
    with log.open("w") as output:
        start = time.time_ns() // 1000
        proc = subprocess.Popen([TARGET / "bench-session/elaris"], env=env, stderr=output, stdout=output)
        try:
            time.sleep(3)
            result = memory(proc.pid)
            if case in EXTRA:
                time.sleep(4)
                result.update({"after_" + k: v for k, v in memory(proc.pid).items()})
        finally:
            proc.terminate()
            proc.wait(timeout=10)
    frames = []
    for line in log.read_text(errors="replace").splitlines():
        if line.startswith("sample "):
            _, key, value = line.split()
            if key == "frame":
                frames.append(int(value))
            else:
                result[key + "_ms"] = int(value) / 1000
    if not frames or case in EXTRA and "close_ms" not in result:
        raise RuntimeError(log.read_text(errors="replace")[-1500:])
    result["first_draw_ms"] = (frames[0] - start) / 1000
    if tabs:
        ready = max(server.events["/ready" + tab] for tab in tabs)
        result["launch_ready_ms"] = (ready - start) / 1000
        result["request_ready_ms"] = max(server.events["/ready" + t] - server.events[t] for t in tabs) / 1000
        draws = [f for f in frames if ready <= f <= ready + 1_500_000]
        result["draws"] = len(draws)
        if len(draws) > 2:
            gaps = [(b - a) / 1000 for a, b in zip(draws, draws[1:])]
            result["p95_draw_gap_ms"] = statistics.quantiles(gaps, n=20, method="inclusive")[-1]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--reuse", action="store_true", help="reuse a previously built benchmark binary")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    os.chdir(ROOT)
    if not args.reuse:
        build()
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        samples = {case: [] for case in CASES}
        for _ in range(args.runs):
            with tempfile.TemporaryDirectory() as tmp:
                for case in CASES:
                    profile = "idle" if not CASES[case] else case
                    root = Path(tmp).resolve() / profile
                    root.mkdir(exist_ok=True)
                    row = measure(server, root, case)
                    samples[case].append(row)
                    print(json.dumps({case: row}), flush=True)
        server.shutdown()
    for case, rows in samples.items():
        summary = {}
        for key in set.intersection(*(set(row) for row in rows)):
            values = [row[key] for row in rows]
            summary[key] = [round(v, 2) for v in (statistics.median(values), min(values), max(values))]
        print(json.dumps({"case": case, "median_min_max": summary}, sort_keys=True))


if __name__ == "__main__":
    main()
