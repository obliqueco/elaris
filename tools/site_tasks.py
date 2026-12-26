# SPDX-License-Identifier: GPL-3.0-only
"""Compare Elaris and stock Ladybird on local tasks or guided signed-out sites."""

import argparse
import base64
import json
import os
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import termios
import time
from collections.abc import Generator
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TASKS = {
    "navigation": ("https://github.com/rust-lang/rust", "Open README.md, then go Back to the file list."),
    "search": ("https://en.wikipedia.org/", "Search for Rust (programming language) and open that article."),
    "playback": ("https://www.youtube.com/watch?v=aqz-KE-bpKQ", "Play the main video for 5 seconds, pause and resume."),
}


def group_members(leader: int) -> set[int]:
    # The Hub is a grandchild. Ignore zombies, which can no longer touch the profile.
    rows = subprocess.check_output(["ps", "-A", "-o", "pid=,pgid=,stat="], text=True, timeout=2)
    return {
        int(pid)
        for pid, group, state in map(str.split, rows.splitlines())
        if int(group) == leader and not state.startswith("Z")
    }


def ui_running(pid: int) -> bool:
    # Keep the leader unreaped so its group ID cannot be reused before the last signal.
    if hasattr(os, "waitid"):
        return os.waitid(os.P_PID, pid, os.WEXITED | os.WNOHANG | os.WNOWAIT) is None
    return pid in group_members(pid)  # macOS before Python 3.13


def stop(process: subprocess.Popen) -> None:
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(process.pid, sig)
        except (ProcessLookupError, PermissionError):
            if group_members(process.pid):
                raise
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            if not group_members(process.pid):
                process.wait(timeout=2)
                return
            time.sleep(0.05)
    raise TimeoutError("Browser process group did not exit")


@contextmanager
def launch(name: str, binary: Path, url: str, *, local_only: bool = False) -> Generator[int, None, None]:
    root = Path(tempfile.mkdtemp()).resolve()
    process = None
    try:
        profile = root / "profile" if name == "elaris" else root
        env = os.environ.copy()
        args = [str(binary)]
        if name == "elaris":
            env.update(ELARIS_DATA_DIR=str(root), ELARIS_LADYBIRD_PROFILE_DIR=str(profile))
            if local_only:
                (root / "config.toml").write_text(
                    "[content_blocking]\nenabled = false\n"
                    "[updates]\nautomatic_checks = false\nautomatic_downloads = false\n"
                )
        else:
            # Never load Elaris's patched libraries into the reference browser.
            for key in ("LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH"):
                env.pop(key, None)
            args.extend(["--profile-path", str(root)])
        if local_only:
            # --test-mode also exposes JS internals and forces CPU painting.
            settings = profile / "config/Settings.json"
            settings.parent.mkdir(parents=True)
            settings.write_text(
                json.dumps({"backgroundNetworking": {"enabled": False}, "contentBlockers": {"enabled": False}})
            )
        process = subprocess.Popen(
            [*args, url],
            env=env,
            start_new_session=True,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
        )
        yield process.pid
    finally:
        if process is not None:
            try:
                stop(process)
            except (OSError, subprocess.SubprocessError) as error:
                raise SystemExit(f"Could not confirm shutdown; kept profile {root}: {error}") from error
        shutil.rmtree(root)


def local(name: str, binary: Path, timeout: int) -> dict[str, str]:
    video = (ROOT / "crates/elaris-ui/tests/fixtures/rgbw.mp4").read_bytes()
    page = (ROOT / "benchmarks/pages/site-tasks.html").read_bytes()
    pages = {
        "/": page.replace(b"$VIDEO", base64.b64encode(video)),
        "/article": b"<h1>Article</h1>",
        "/search?q=red+%26+blue": b"<h1>Result: red &amp; blue</h1>",
    }
    results: dict[str, str] = {}

    class Handler(BaseHTTPRequestHandler):
        timeout = 3

        def log_message(self, format: str, *args: object) -> None:
            pass

        def do_GET(self) -> None:
            if self.path not in pages:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(pages[self.path])

        def do_POST(self) -> None:
            task, _, status = self.path[1:].partition("/")
            if (
                self.headers.get("Origin") != origin
                or task not in TASKS
                or status not in ("pass", "fail", "inconclusive")
            ):
                self.send_error(400)
                return
            results.setdefault(task, status)
            self.send_response(204)
            self.end_headers()

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        server.timeout = 0.1
        with launch(name, binary, origin + "/", local_only=True) as pid:
            deadline = time.monotonic() + timeout
            while len(results) < len(TASKS) and time.monotonic() < deadline:
                if not ui_running(pid):
                    break
                server.handle_request()
            missing = "timeout" if ui_running(pid) else "inconclusive"
            return {task: results.get(task, missing) for task in TASKS}


def live(name: str, binary: Path, timeout: int) -> dict[str, str]:
    results = {}
    choices = ("pass", "fail", "consent", "inconclusive", "timeout")
    for task, (url, instruction) in TASKS.items():
        with launch(name, binary, url) as pid:
            termios.tcflush(sys.stdin, termios.TCIFLUSH)
            print(f"{name} / {task}: {instruction}", file=sys.stderr)
            print("Enter " + " / ".join(choices), file=sys.stderr)
            deadline = time.monotonic() + timeout
            results[task] = "timeout"
            while (remaining := deadline - time.monotonic()) > 0:
                ready, _, _ = select.select([sys.stdin], [], [], min(remaining, 0.2))
                # Read a terminal line without buffering input across prompts.
                answer = os.read(sys.stdin.fileno(), 4096) if ready else None
                if not ui_running(pid):
                    results[task] = "inconclusive"
                    break
                if time.monotonic() >= deadline:
                    break
                if answer is None:
                    continue
                if not answer:
                    raise SystemExit("Input closed during signed-out checks")
                choice = answer.decode(errors="replace").strip()
                if choice in choices:
                    results[task] = choice
                    break
                print("Enter " + " / ".join(choices), file=sys.stderr)
    return results


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("elaris", type=Path)
    parser.add_argument("ladybird", type=Path)
    parser.add_argument("--live", action="store_true", help="open public sites and ask for observations")
    parser.add_argument("--timeout", type=int, default=60, help="seconds per browser launch")
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if args.live and not sys.stdin.isatty():
        parser.error("--live requires an interactive terminal")
    for binary in (args.elaris, args.ladybird):
        if not binary.is_file() or not os.access(binary, os.X_OK):
            parser.error(f"not an executable: {binary}")
    if args.elaris.samefile(args.ladybird):
        parser.error("provide separate Elaris and stock Ladybird executables")
    check = live if args.live else local
    rows: dict[str, dict[str, str]] = {task: {} for task in TASKS}
    for name, binary in (("elaris", args.elaris), ("ladybird", args.ladybird)):
        for task, status in check(name, binary.resolve(), args.timeout).items():
            rows[task][name] = status
    print(json.dumps({"mode": check.__name__, "tasks": rows}, indent=2))
    statuses = {status for row in rows.values() for status in row.values()}
    return 1 if "fail" in statuses else 0 if statuses == {"pass"} else 2


if __name__ == "__main__":
    signal.signal(signal.SIGCHLD, signal.SIG_DFL)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    raise SystemExit(main())
