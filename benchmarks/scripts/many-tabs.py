#!/usr/bin/env python3
"""Measure Elaris with many real tabs open, on Linux under Hyprland.

The run restores a saved session of real sites into a fresh profile, loads every tab, then
measures each phase: idle, switching tabs, scrolling a heavy page, toggling the sidebar,
playing a video, and keeping it playing behind another tab. The window opens hidden on a
special workspace and keys go straight to it, so the screen, cursor and focus stay untouched.
Hyprland sends a hidden window no frame callbacks, and Elaris handles input only on a frame, so
for the run the window gets the `render_unfocused` rule and `misc:render_unfocused_fps` is
raised to 60. Both are put back at the end.

CPU comes from /proc tick counts sampled once a second, so it is the real use during each phase,
not ps's lifetime average. Memory is RSS and PSS from smaps_rollup at the end of each phase. PSS
splits shared pages between the processes that map them, so its sum does not double count.
"""

import argparse
import csv
import json
import os
import shlex
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

TICKS = os.sysconf("SC_CLK_TCK")
RULE = "elaris-perf-hidden"


def hyprctl(*args):
    return subprocess.run(
        ["hyprctl", *args], check=True, capture_output=True, text=True
    ).stdout


def lua(value):
    # Lua strings take UTF-8 bytes but not JSON's \uXXXX escapes.
    return json.dumps(value, ensure_ascii=False)


def available_mb():
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith("MemAvailable:"):
            return int(line.split()[1]) // 1024
    raise RuntimeError("no MemAvailable in /proc/meminfo")


def descendants(root):
    """Every process under `root`, at any depth."""
    parents = {}
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                stat = (entry / "stat").read_text()
            except OSError:
                continue
            parents[int(entry.name)] = int(stat.rsplit(")", 1)[1].split()[1])
    pids = [root]
    for pid in pids:
        pids.extend(child for child, parent in parents.items() if parent == pid)
    return pids[1:]


def group(pid, root):
    if pid == root:
        return "elaris"
    try:
        name = Path(f"/proc/{pid}/comm").read_text().strip()
    except OSError:
        return None
    return name if name.startswith("ladybird-") else "other"


def ticks(pid):
    try:
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    except OSError:
        return None
    return int(fields[11]) + int(fields[12])


def thread_ticks(pid):
    """Name and CPU ticks per thread ID, so the UI process's cost can be split by thread."""
    threads = {}
    try:
        tasks = list(Path(f"/proc/{pid}/task").iterdir())
    except OSError:
        return threads
    for task in tasks:
        try:
            name = (task / "comm").read_text().strip()
            fields = (task / "stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        threads[task.name] = (name, int(fields[11]) + int(fields[12]))
    return threads


def differs(frame, other):
    """Whether two sparse window captures from `Run.grab` show different pictures."""
    changed = sum(
        1 for a, b in zip(frame, other) if max(abs(x - y) for x, y in zip(a, b)) > 40
    )
    return changed > len(other) // 200


def memory(pid):
    values = {}
    try:
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            key, _, rest = line.partition(":")
            if key in ("Rss", "Pss"):
                values[key.lower()] = int(rest.split()[0]) // 1024
    except OSError:
        return None
    return values


class Run:
    def __init__(self, args):
        self.args = args
        self.out = Path(args.out)
        self.pid = None
        self.address = None
        self.stable_id = None
        self.phases = {}
        self.samples = []
        self.unconfirmed = []

    # Setup and teardown

    def hide_windows(self, enabled):
        hyprctl(
            "eval",
            f'hl.window_rule({{ name = "{RULE}", enabled = {lua(enabled)}, '
            'match = { class = "^org\\\\.elarisbrowser\\\\.Elaris$" }, '
            'workspace = "special:agent silent", no_initial_focus = true, '
            "focus_on_activate = false, render_unfocused = true })",
        )

    def set_unfocused_fps(self, fps):
        hyprctl(
            "eval", f"hl.config({{ misc = {{ render_unfocused_fps = {int(fps)} }} }})"
        )

    def unfocused_fps(self):
        return int(hyprctl("getoption", "misc:render_unfocused_fps").split()[1])

    def write_profile(self, sites):
        data = self.out / "data"
        data.mkdir(parents=True)
        tabs = [{"url": url, "title": ""} for url in sites]
        session = {
            "format": 1,
            "restore_on_launch": True,
            "windows": [{"version": 5, "tabs": tabs, "active_tab": 0}],
        }
        (data / "session.json").write_text(json.dumps(session))
        (data / "config.toml").write_text(
            f'[general]\nconfirm_quit = false\n\n[performance]\nmemory_saver = "{self.args.memory_saver}"\n'
        )

    def special_shown(self):
        """The special workspaces open on a monitor, whose windows are visible."""
        return {
            monitor["specialWorkspace"]["name"]
            for monitor in json.loads(hyprctl("monitors", "-j"))
        }

    def launch(self):
        if "special:agent" in self.special_shown():
            raise RuntimeError("special:agent is open on a monitor; close it first")
        env = {
            "ELARIS_DATA_DIR": self.out / "data",
            "ELARIS_LADYBIRD_PROFILE_DIR": self.out / "ladybird",
            "LD_LIBRARY_PATH": self.args.library_path,
        }
        exports = " ".join(
            f"{key}={shlex.quote(str(value))}" for key, value in env.items()
        )
        pid_file = self.out / "pid"
        script = (
            f"echo $$ > {shlex.quote(str(pid_file))}; export {exports}; "
            f"exec {shlex.quote(self.args.binary)} > {shlex.quote(str(self.out / 'log'))} 2>&1"
        )
        command = f"setsid bash -c {shlex.quote(script)}"
        hyprctl(
            "dispatch",
            f'hl.dsp.exec_cmd({lua(command)}, {{ workspace = "special:agent silent", no_initial_focus = true }})',
        )
        for _ in range(100):
            if pid_file.exists() and pid_file.read_text().strip():
                self.pid = int(pid_file.read_text())
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("Elaris did not start")
        for _ in range(300):
            clients = json.loads(hyprctl("clients", "-j"))
            mine = [client for client in clients if client["pid"] == self.pid]
            if mine:
                self.address = mine[0]["address"]
                self.stable_id = mine[0]["stableId"]
                workspace = mine[0]["workspace"]["name"]
                if (
                    not workspace.startswith("special:")
                    or workspace in self.special_shown()
                ):
                    raise RuntimeError("Elaris window is visible; stopping")
                return
            time.sleep(0.1)
        raise RuntimeError("Elaris window did not appear")

    def stop(self):
        if self.pid is None:
            return
        helpers = descendants(self.pid)
        if self.address:
            try:
                hyprctl(
                    "dispatch",
                    f'hl.dsp.window.close({{ window = "address:{self.address}" }})',
                )
            except subprocess.CalledProcessError:
                pass
            time.sleep(2)
        for pid in [self.pid, *helpers]:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def grab(self, save=None):
        """The window's pixels as raw RGB bytes, sampled sparsely, or None. With `save`, the
        full capture is also written to `save`.ppm."""
        result = subprocess.run(
            ["grim", "-t", "ppm", "-T", str(self.stable_id), "-"],
            capture_output=True,
            check=False,
        )
        data = result.stdout
        if result.returncode or not data.startswith(b"P6"):
            return None
        if save:
            (self.out / f"{save}.ppm").write_bytes(data)
        # A binary PPM header is "P6", width, height and maxval, separated by whitespace.
        header_end = 0
        for _ in range(4):
            while data[header_end : header_end + 1].isspace():
                header_end += 1
            while not data[header_end : header_end + 1].isspace():
                header_end += 1
        pixels = data[header_end + 1 :]
        return [pixels[i : i + 3] for i in range(0, len(pixels) - 2, 3 * 509)]

    def first_frame_ms(self, name, settle=1.5, after=1.0):
        """Switches to the next tab and returns how long the window took to show its page.

        Screenshots are taken as fast as grim allows until `settle` seconds. The page is the
        screenshot taken `after` seconds later. The result is the time of the first screenshot
        that matches it, so it is only as fine as one screenshot, about 50 ms at this window
        size. It is "timeout" when none does, and None when grim captured nothing. The page is
        also saved as `name`.ppm, the very capture the times are matched against.
        """
        start = time.monotonic()
        self.next_tab()
        shots = []
        while time.monotonic() - start < settle:
            frame = self.grab()
            elapsed = time.monotonic() - start
            if frame and elapsed < settle:
                shots.append((elapsed, frame))
        time.sleep(after)
        page = self.grab(save=name)
        if not shots or not page:
            return None
        for elapsed, frame in shots:
            if not differs(frame, page):
                return round(elapsed * 1000)
        return "timeout"

    def playing(self):
        """Whether the window's picture changes within a second, as a playing video's does."""
        before = self.grab()
        time.sleep(1.0)
        after = self.grab()
        return before is not None and after is not None and differs(before, after)

    def confirm(self, phase, key, value):
        """Record a playback check in the phase's results. A failed check fails the run, since
        that phase's CPU may not be a playing video's."""
        self.phases[phase][key] = value
        if not value:
            print(f"{phase}: video not confirmed {key}", file=sys.stderr)
            self.unconfirmed.append(f"{phase}.{key}")

    def shot(self, name):
        """Capture the window alone, wherever it is, as proof that pages drew."""
        subprocess.run(
            ["grim", "-T", str(self.stable_id), str(self.out / f"{name}.png")],
            check=False,
        )

    # Input

    def key(self, key, mods=""):
        hyprctl(
            "dispatch",
            f'hl.dsp.send_shortcut({{ mods = {lua(mods)}, key = {lua(key)}, window = "address:{self.address}" }})',
        )

    def next_tab(self):
        self.key("bracketright", "CTRL SHIFT")

    # Measurement

    def check_memory(self):
        free = available_mb()
        if free < self.args.min_available:
            raise MemoryError(f"MemAvailable fell to {free} MB")
        return free

    def wait(self, seconds):
        """Sleep `seconds`, checking memory at least once a second."""
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            time.sleep(min(1.0, left))
            self.phases["lowest_available_mb"] = min(
                self.check_memory(), self.phases.get("lowest_available_mb", 1 << 30)
            )

    def processes(self):
        found = {}
        for pid in [self.pid, *descendants(self.pid)]:
            name = group(pid, self.pid)
            if name:
                found[pid] = name
        return found

    def sample(self, phase, seconds, action=None, every=1.0):
        """Run `action` every `every` seconds for `seconds`, and record CPU and memory."""
        cpu = {}
        busy = {}
        threads_before = thread_ticks(self.pid)
        start = time.monotonic()
        last_time = start
        last = {pid: ticks(pid) for pid in self.processes()}
        next_action = start
        while time.monotonic() - start < seconds:
            now = time.monotonic()
            if action and now >= next_action:
                action()
                next_action += every
            time.sleep(
                min(0.25, max(0.0, next_action - time.monotonic())) if action else 1.0
            )
            now = time.monotonic()
            # The phase's last pass always samples, so a short phase still measures CPU.
            if now - last_time < 1.0 and now - start < seconds:
                continue
            current = {
                pid: (name, ticks(pid)) for pid, name in self.processes().items()
            }
            for pid, (name, value) in current.items():
                if value is not None and last.get(pid) is not None:
                    busy[name] = busy.get(name, 0.0) + (value - last[pid]) / TICKS
                    percent = (value - last[pid]) / TICKS / (now - last_time) * 100
                    cpu.setdefault(name, []).append(
                        (round(now - start, 1), pid, percent)
                    )
                    self.samples.append(
                        (phase, round(now - start, 1), name, pid, round(percent, 2))
                    )
            last = {pid: value for pid, (_, value) in current.items()}
            last_time = now
            self.check_memory()
        threads_after = thread_ticks(self.pid)
        elapsed = time.monotonic() - start
        self.phases[phase] = self.summarize(cpu, elapsed, busy, last_time - start)
        # A thread started during the phase counts from zero. One that exited is lost.
        busy_threads = {}
        for tid, (name, value) in threads_after.items():
            before = threads_before.get(tid, (name, 0))[1]
            busy_threads[name] = busy_threads.get(name, 0) + value - before
        threads = {
            name: round(value / TICKS / elapsed * 100, 1)
            for name, value in busy_threads.items()
        }
        self.phases[phase]["elaris_threads"] = {
            name: value
            for name, value in sorted(threads.items(), key=lambda item: -item[1])
            if value >= 0.5
        }

    def summarize(self, cpu, seconds, busy=None, sampled=0.0):
        """Memory now, and each group's CPU: its peak second, and its average over the sampled
        part of the phase, `sampled` seconds in which it spent `busy` seconds of CPU."""
        by_second = {}
        for name, rows in cpu.items():
            for second, _, percent in rows:
                by_second.setdefault(name, {}).setdefault(second, 0.0)
                by_second[name][second] += percent
        groups = {}
        for pid, name in self.processes().items():
            usage = memory(pid)
            if usage is None:
                continue
            entry = groups.setdefault(name, {"count": 0, "rss_mb": 0, "pss_mb": 0})
            entry["count"] += 1
            entry["rss_mb"] += usage["rss"]
            entry["pss_mb"] += usage["pss"]
        for name, seconds_map in by_second.items():
            entry = groups.setdefault(name, {"count": 0, "rss_mb": 0, "pss_mb": 0})
            entry["cpu_avg"] = round(busy[name] / sampled * 100, 1)
            entry["cpu_max"] = round(max(seconds_map.values()), 1)
        total = {
            "rss_mb": sum(entry["rss_mb"] for entry in groups.values()),
            "pss_mb": sum(entry["pss_mb"] for entry in groups.values()),
            "cpu_avg": round(
                sum(entry.get("cpu_avg", 0) for entry in groups.values()), 1
            ),
            "count": sum(entry["count"] for entry in groups.values()),
        }
        return {
            "seconds": round(seconds),
            "available_mb": available_mb(),
            "loaded_titles": self.loaded_titles(),
            "groups": groups,
            "total": total,
        }

    def loaded_titles(self):
        try:
            session = json.loads((self.out / "data" / "session.json").read_text())
        except (OSError, ValueError):
            return None
        return sum(1 for tab in session["windows"][0]["tabs"] if tab["title"])

    # Phases

    def run(self, sites):
        args = self.args
        self.write_profile(sites)
        self.check_memory()
        self.launch()
        self.wait(args.load_wait)
        # Tab 1 loads at launch. Load the rest except the last (video) tab, one at a time.
        self.phases["loaded_tabs"] = 1
        for _ in range(len(sites) - 2):
            self.next_tab()
            self.phases["loaded_tabs"] += 1
            self.wait(args.load_wait)
        # Tab 1 has been hidden the longest. The first shot shows what switching back draws at once.
        self.key("1", "CTRL")
        time.sleep(0.2)
        self.shot("returned")
        time.sleep(2)
        self.shot("loaded")
        self.sample("settle", args.settle)
        self.sample("idle", args.idle)

        position = 0

        def switch():
            nonlocal position
            if position >= len(sites) - 2:
                self.key("1", "CTRL")
                position = 0
            else:
                self.next_tab()
                position += 1

        self.sample("switch", args.switch, switch, every=1.0)

        # Every tab but the last two shown has been hidden since the switch phase, so each of
        # these switches shows a tab whose frame the UI may have let go.
        self.key("1", "CTRL")
        time.sleep(3)
        times = [self.first_frame_ms(f"switch-{i}") for i in range(min(10, len(sites) - 2))]
        measured = sorted(value for value in times if isinstance(value, int))
        self.phases["first_frame_ms"] = {
            "each": times,
            "timeouts": times.count("timeout"),
            "median": statistics.median(measured) if measured else None,
            "max": measured[-1] if measured else None,
        }

        self.key("2", "CTRL")
        time.sleep(3)
        presses = 0

        def scroll():
            nonlocal presses
            self.key("Next" if presses % 40 < 20 else "Prior")
            presses += 1

        self.sample("scroll", args.scroll, scroll, every=0.25)
        self.sample("sidebar", args.sidebar, lambda: self.key("s", "CTRL"), every=1.0)

        self.key("9", "CTRL")
        self.wait(args.video_wait)
        playing = self.playing()
        self.sample("video", args.video)
        self.confirm("video", "playing", playing)
        self.shot("video")
        left = self.grab()

        # Its sound keeps playing behind another tab. Ladybird stops drawing the hidden video and
        # picks it up at the current time when the tab comes back.
        self.key("1", "CTRL")
        time.sleep(3)
        self.sample("video_bg", args.video)
        self.key("9", "CTRL")
        time.sleep(0.5)
        back = self.grab()
        self.shot("video_back")
        # A video that kept playing behind tab 1 comes back at a later frame, and still moving.
        self.confirm(
            "video_bg", "advanced", left is not None and back is not None and differs(left, back)
        )
        self.confirm("video_bg", "playing", self.playing())

    def write(self):
        with open(self.out / "samples.csv", "w", newline="") as file:
            writer = csv.writer(file)
            writer.writerow(["phase", "second", "group", "pid", "cpu_percent"])
            writer.writerows(self.samples)
        (self.out / "summary.json").write_text(json.dumps(self.phases, indent=2))


def main():
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--binary", required=True, help="the elaris executable")
    parser.add_argument(
        "--library-path", default="", help="LD_LIBRARY_PATH for the engine"
    )
    parser.add_argument(
        "--out", required=True, help="empty directory for the profile and results"
    )
    parser.add_argument("--sites", default=here.parent / "data" / "many-tabs-sites.txt")
    parser.add_argument(
        "--tabs",
        type=int,
        default=52,
        help="tabs to open; the video page is always last",
    )
    parser.add_argument(
        "--memory-saver", choices=("off", "balanced", "maximum"), default="balanced"
    )
    parser.add_argument(
        "--min-available", type=int, default=2048, help="stop below this many MB"
    )
    parser.add_argument(
        "--load-wait", type=float, default=8, help="seconds per tab while loading"
    )
    parser.add_argument("--settle", type=float, default=180)
    parser.add_argument("--idle", type=float, default=60)
    parser.add_argument("--switch", type=float, default=60)
    parser.add_argument("--scroll", type=float, default=30)
    parser.add_argument("--sidebar", type=float, default=20)
    parser.add_argument("--video-wait", type=float, default=20)
    parser.add_argument("--video", type=float, default=30)
    args = parser.parse_args()
    # Hyprland starts Elaris in its own working directory, so relative paths must not reach it.
    if "/" in args.binary:
        args.binary = os.path.abspath(args.binary)
    args.out = os.path.abspath(args.out)
    args.library_path = ":".join(
        os.path.abspath(entry) if entry else entry
        for entry in args.library_path.split(":")
    )

    lines = [line.strip() for line in Path(args.sites).read_text().splitlines()]
    sites = [line for line in lines if line and not line.startswith("#")]
    if not 3 <= args.tabs <= len(sites):
        parser.error(f"--tabs must be between 3 and {len(sites)}")
    sites = sites[: args.tabs - 1] + sites[-1:]
    if Path(args.out).exists():
        parser.error(f"{args.out} already exists")

    run = Run(args)
    fps = run.unfocused_fps()

    # SIGTERM unwinds through the cleanup below, which a second one must not interrupt.
    def terminate(signum, _frame):
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        sys.exit(128 + signum)

    signal.signal(signal.SIGTERM, terminate)
    # Each step undoes its own setup even when a later step or cleanup fails.
    try:
        run.hide_windows(True)
        try:
            run.set_unfocused_fps(60)
            try:
                try:
                    run.run(sites)
                except MemoryError as error:
                    run.phases["stopped"] = str(error)
                    run.phases["at_stop"] = run.summarize({}, 0)
                    print(f"stopped: {error}", file=sys.stderr)
                finally:
                    run.stop()
            finally:
                run.write()
        finally:
            run.set_unfocused_fps(fps)
    finally:
        run.hide_windows(False)
    for phase, result in run.phases.items():
        if isinstance(result, dict) and "total" in result:
            total = result["total"]
            print(
                f"{phase:8} cpu {total['cpu_avg']:6.1f}%  rss {total['rss_mb']:6} MB  "
                f"pss {total['pss_mb']:6} MB  procs {total['count']:3}  titles {result['loaded_titles']}"
            )
        else:
            print(f"{phase}: {result}")
    return 1 if "stopped" in run.phases or run.unconfirmed else 0


if __name__ == "__main__":
    sys.exit(main())
