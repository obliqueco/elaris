# SPDX-License-Identifier: GPL-3.0-only

import json
import os
import runpy
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import Mock, patch

from gpu_retention import snapshot


@unittest.skipUnless(sys.platform == "linux", "requires procfs and pidfds")
class LaunchTests(unittest.TestCase):
    def test_exec_handoff_and_stale_pid(self) -> None:
        harness = runpy.run_path(str(Path(__file__).with_name("many-tabs.py")))
        tmp = tempfile.TemporaryDirectory(prefix="launch test ")
        self.addCleanup(tmp.cleanup)
        args = Namespace(
            out=tmp.name, binary="/bin/cat", library_path="", gpu_retention=True
        )
        run = harness["Run"](args)
        children = []

        def dispatch(action: str, command: str) -> str:
            if action == "monitors":
                return "[]"
            if action == "dispatch":
                shell, _ = json.JSONDecoder().raw_decode(
                    command.removeprefix("hl.dsp.exec_cmd(")
                )
                child = subprocess.Popen(
                    shlex.split(shell.replace("$$", "$")), stdin=subprocess.PIPE
                )
                children.append(child)
                self.addCleanup(child.wait, timeout=5)
                self.addCleanup(child.kill)
                assert child.stdin is not None
                self.addCleanup(child.stdin.close)
                return ""
            self.assertEqual(action, "clients")
            pid = children[0].pid
            if not Path(f"/proc/{pid}/exe").samefile("/bin/cat"):
                return "[]"
            client = {
                "pid": pid,
                "address": "test",
                "stableId": "abc",
                "workspace": {"name": "special:agent"},
            }
            return json.dumps([client])

        with patch.dict(run.launch.__globals__, hyprctl=dispatch):
            run.launch()
            child = children[0]
            self.assertEqual(run.pid, child.pid)
            self.assertIn(
                "ELARIS_LOG=off,engine=info", (run.out / "launch.sh").read_text()
            )
            with patch.object(signal, "pidfd_send_signal") as send:
                harness["kill_if_current"](run.pid, run.start_tick - 1)
                send.assert_not_called()
            run.start_tick -= 1
            with patch.dict(run.key.__globals__, hyprctl=Mock()) as env:
                with self.assertRaises(RuntimeError):
                    run.key("w", "CTRL")
                env["hyprctl"].assert_not_called()
            run.start_tick += 1
            run.stable_id = None
            run.stop()
            self.assertEqual(child.wait(timeout=5), -signal.SIGKILL)

    @unittest.skipUnless(shutil.which("lua"), "requires Lua")
    def test_shortcuts_and_close_require_the_same_hidden_window(self) -> None:
        harness = runpy.run_path(str(Path(__file__).with_name("many-tabs.py")))
        run = harness["Run"](Namespace(out="."))
        run.pid, run.start_tick, run.stable_id = 42, 1, "abc"
        run.running = Mock(return_value=True)

        def evaluate(action: str, code: str) -> str:
            self.assertEqual(action, "eval")
            # Run the actual dispatcher against a changing compositor view.
            script = """
                local ws = { name = "special:agent", visible = false }
                local w = { pid = 42, mapped = true, workspace = ws, stable_id = "abc" }
                local function target(s) return s == "stableid:" .. w.stable_id and w end
                local function dispatch(args) assert(target(args.window)); print("sent") end
                hl = { get_window = target, dispatch = dispatch,
                       dsp = { send_shortcut = assert, window = { close = assert } } }
            """
            result = subprocess.run(
                ["lua", "-"],
                input=script + change + "\n" + code,
                text=True,
                capture_output=True,
                check=False,
            )
            self.assertEqual(result.stdout, "" if change else "sent\n")
            return "rejected" if result.returncode else "ok"

        with patch.dict(
            run.key.__globals__,
            hyprctl=evaluate,
            descendants=Mock(return_value={}),
            kill_if_current=Mock(),
            time=Mock(),
        ):
            for change in (
                "",
                'w.stable_id = "def"',
                "w.pid = 43",
                'ws.name = "special:other"',
                "ws.visible = true",
            ):
                with self.subTest(change=change):
                    if change:
                        with self.assertRaises(RuntimeError):
                            run.key("w", "CTRL")
                    else:
                        run.key("w", "CTRL")
                    run.stop()


class RetentionTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.proc = Path(tmp.name)
        for pid in (1, 2):
            root = self.proc / str(pid)
            (root / "fd").mkdir(parents=True)
            (root / "fdinfo").mkdir()
            (root / "smaps_rollup").write_text(f"Rss: 2000 kB\nPss: {700 + pid} kB\n")

    def fd(self, pid: int, fd: int, target: str, info: str) -> None:
        root = self.proc / str(pid)
        (root / "fd" / str(fd)).symlink_to(target)
        (root / "fdinfo" / str(fd)).write_text(info)

    def test_shared_objects_and_device_local_client_ids(self) -> None:
        drm = (
            "drm-driver: amdgpu\ndrm-client-id: 13\ndrm-total-cycles-gfx: 543\n"
            "drm-total-vram: 2 MiB\ndrm-shared-vram: 512\ndrm-resident-vram: 3 KiB\n"
            "drm-memory-vram: 3 KiB\ndrm-memory-gtt: 0\n"
        )
        for pid in (1, 2):
            self.fd(pid, 3, "/dmabuf:frame", "ino: 42\nsize: 4096\n")
            self.fd(pid, 4, "/dev/dri/renderD128", drm + "drm-pdev: 0000:01:00.0\n")
        self.fd(1, 5, "/dmabuf:", "ino: 43\nsize: 4096\n")
        self.fd(2, 6, "/dev/dri/card2", drm + "drm-pdev: 0000:02:00.0\n")
        self.fd(2, 7, "/memfd:unrelated", "ino: 44\nsize: 512\n")
        row = snapshot([1, 2], self.proc)
        self.assertEqual(row["unavailable"], [])
        self.assertEqual(row["tree_pss_kib"], 1403)
        self.assertEqual(row["dmabuf_bytes"], 8192)
        self.assertEqual(
            row["dmabuf_by_inode"][42], {"size_bytes": 4096, "pids": [1, 2]}
        )
        self.assertEqual(row["dmabuf_by_inode"][43]["pids"], [1])
        self.assertEqual(len(row["drm_clients"]), 2)
        client = row["drm_clients"]["0000:01:00.0/13"]
        self.assertEqual(client["pids"], [1, 2])
        self.assertEqual(
            client["bytes"],
            {
                "drm-total-vram": 2 * 1024**2,
                "drm-shared-vram": 512,
                "drm-resident-vram": 3072,
                "drm-resident-gtt": 0,
            },
        )

    def test_partial_tree_and_missing_counters_do_not_report_zero(self) -> None:
        self.fd(1, 3, "/dmabuf:", "ino: 42\nsize: 4096\n")
        self.fd(2, 4, "/dmabuf:", "ino: 43\n")
        self.fd(2, 5, "/dev/dri/card0", "drm-client-id: 8\n")
        self.fd(2, 6, "/dev/dri/card1", "drm-resident-vram: 512\n")
        row = snapshot([1, 2, 3], self.proc)
        self.assertIsNone(row["tree_pss_kib"])
        self.assertIsNone(row["dmabuf_bytes"])
        self.assertEqual(row["dmabuf_by_inode"][42]["size_bytes"], 4096)
        self.assertIsNone(row["drm_clients"]["global/8"]["bytes"])
        self.assertIn("3: Pss", row["unavailable"])
        self.assertIn("2: DRM client or memory on fd 6", row["unavailable"])
        self.assertIn("2: DMA-BUF inode or size on fd 4", row["unavailable"])

    def test_no_gpu_evidence_does_not_invalidate_measured_zero_pss(self) -> None:
        (self.proc / "1/smaps_rollup").write_text("Pss: 0 kB\n")
        row = snapshot([1], self.proc)
        self.assertEqual(row["tree_pss_kib"], 0)
        self.assertIsNone(row["dmabuf_bytes"])
        self.assertIn("no DMA-BUF sizes observed", row["unavailable"])
        self.assertIn("no DRM clients observed", row["unavailable"])

    def test_unvisited_tabs_cannot_count_as_hidden(self) -> None:
        harness = runpy.run_path(str(Path(__file__).with_name("many-tabs.py")))
        run = harness["Run"](Namespace(out=self.proc, memory_saver="off"))
        run.pid = os.getpid()
        run.wait = Mock()
        idle = (Path(__file__).resolve().parents[1] / "pages/idle.html").as_uri()
        run.write_profile(harness["idle_sites"](2))
        self.assertTrue((run.out / "data/setup.started").is_file())
        self.assertFalse((run.out / "data/setup.pending").exists())
        path = self.proc / "data" / "session.json"
        session = json.loads(path.read_text())
        self.assertTrue(session["restore_on_launch"])
        tabs = session["windows"][0]["tabs"]
        self.assertEqual(tabs, [{"url": f"{idle}#{i}", "title": ""} for i in (1, 2)])
        tabs[0]["title"] = "Idle"
        path.write_text(json.dumps(session))
        with self.assertRaisesRegex(RuntimeError, "expected 2 loaded"):
            run.retention_phase("hidden", 2, 2)

    def test_engine_failure_invalidates_loaded_titles(self) -> None:
        harness = runpy.run_path(str(Path(__file__).with_name("many-tabs.py")))
        run = harness["Run"](
            Namespace(out=self.proc, gpu_retention=True, memory_saver="off")
        )
        run.pid = os.getpid()
        run.running = Mock(return_value=True)
        run.wait = Mock()
        run.write_profile(harness["idle_sites"](2))
        path = self.proc / "data/session.json"
        session = json.loads(path.read_text())
        for tab in session["windows"][0]["tabs"]:
            tab["title"] = "Idle"
        path.write_text(json.dumps(session))
        log = self.proc / "log"
        log.write_bytes(b"\xff\n[   0.012] INFO  engine: web engine ready in 12ms\n")
        run.check_engine()
        for message in (
            "the page process of tab TabId(1) crashed",
            "the page process of tab TabId(2) was ended for using too much memory",
            "the web engine stopped (1 in a row, 3 restarts allowed): private",
            "restarting the web engine in 1s",
            "web engine ready in 12ms after a restart",
        ):
            with self.subTest(message=message):
                log.write_text(f"private\n[   1.000] WARN  engine: {message}\n")
                with self.assertRaisesRegex(RuntimeError, "engine") as error:
                    run.retention_phase("hidden", 2, 2)
                self.assertNotIn("private", str(error.exception))
                self.assertEqual((self.proc / "gpu-retention.jsonl").read_text(), "")

    def test_lost_last_tab_shortcut_cannot_close_first_tab(self) -> None:
        harness = runpy.run_path(str(Path(__file__).with_name("many-tabs.py")))
        run = harness["Run"](Namespace(out=self.proc, memory_saver="off", load_wait=0))
        run.wait = Mock()
        run.key = Mock()
        run.retention_phase = Mock()
        run.write_profile(harness["idle_sites"](2))
        path = self.proc / "data/session.json"
        session = json.loads(path.read_text())
        window = session["windows"][0]
        for tab in window["tabs"]:
            tab["title"] = "Idle"
        path.write_text(json.dumps(session))
        with self.assertRaisesRegex(RuntimeError, "tab 2 active"):
            run.retention(2)
        run.key.assert_called_with("9", "CTRL")
        window["active_tab"] = 1
        path.write_text(json.dumps(session))
        run.check_idle_tabs("closing", 2, 2, active=1)
        window["active_tab"] = 0
        window["tabs"].pop(0)
        path.write_text(json.dumps(session))
        with self.assertRaisesRegex(RuntimeError, "closed"):
            run.check_idle_tabs("closed", 1, 1)


if __name__ == "__main__":
    unittest.main()
