import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from tools.elaris_cli import bridge_tests
from tools.elaris_cli import release_engine as native

ROOT = Path(__file__).resolve().parents[2]
BRIDGE = ROOT / "bridge"


def includes(path: Path) -> list[str]:
    return re.findall(r'^\s*#\s*include\s+[<"]([^>"]+)[>"]', path.read_text(), re.MULTILINE)


class BridgeTestInputs(unittest.TestCase):
    def test_only_known_test_files_leave_the_runtime_key(self):
        for name in native.TEST_ONLY:
            self.assertTrue((ROOT / name).is_file(), name)
        self.assertLessEqual({path.relative_to(ROOT).as_posix() for path in bridge_tests.SOURCES.values()},
                             native.TEST_ONLY)
        for name in ("private_session.h", "dev_options.h", "engine_features.cpp", "new.html", "extension/new.h",
                     "download_smoke/new.inc"):
            self.assertNotIn(f"bridge/tests/{name}", native.TEST_ONLY)

    def test_native_sources_never_include_a_file_outside_the_key(self):
        for path in BRIDGE.rglob("*"):
            if path.suffix not in {".c", ".cpp", ".h", ".inc", ".mm"} or path.relative_to(ROOT).as_posix() in native.TEST_ONLY:
                continue
            for include in includes(path):
                target = (path.parent / include).resolve()
                if target.is_relative_to(ROOT):
                    self.assertNotIn(target.relative_to(ROOT).as_posix(), native.TEST_ONLY, path.name)

    def test_rebuilt_tests_need_no_ladybird_headers(self):
        # A restored runtime has no patched or generated Ladybird headers.
        for path in (ROOT / name for name in native.TEST_ONLY if name.endswith((".cpp", ".inc"))):
            for include in includes(path):
                local = (path.parent / include).is_file() or (BRIDGE / "include" / include).is_file()
                self.assertTrue(local or re.fullmatch(r"[a-z0-9_]+|(?:[a-z]+/)*[a-z0-9_]+\.h", include),
                                f"{path.name} includes {include}")

    def test_every_extension_file_outside_the_key_is_packed_again(self):
        prefix = "bridge/tests/extension/"
        self.assertLessEqual({name.removeprefix(prefix) for name in native.TEST_ONLY if name.startswith(prefix)},
                             set(bridge_tests.extension_files()))

    def test_failed_build_leaves_no_earlier_executable_or_fixture(self):
        with tempfile.TemporaryDirectory() as folder:
            build = Path(folder)
            outputs = [build / "elaris-fixture.xpi", *(build / "bin" / target for target in bridge_tests.SOURCES)]
            kept = build / "bin/elaris_ladybird_engine_features"
            kept.parent.mkdir()
            for path in (*outputs, kept):
                path.write_text("stale")
            (build / "compile_commands.json").write_text(json.dumps([
                {"file": str(source), "command": f"c++ -o test.o -c {source}"} for source in bridge_tests.SOURCES.values()
            ]))
            with patch.object(bridge_tests, "CPP_BUILD_DIR", build), patch.object(sys, "argv", ["bridge_tests"]), \
                 patch.object(sys, "platform", "darwin"), \
                 patch.object(bridge_tests, "vcpkg_triplet", return_value="triplet"), \
                 patch.object(bridge_tests.subprocess, "run", return_value=Mock(returncode=1)) as run:
                self.assertRaises(SystemExit, bridge_tests.main)
            self.assertEqual([path for path in outputs if path.exists()], [])
            self.assertTrue(kept.exists())
            pack = next(call.args[0] for call in run.call_args_list if call.args[0][0] == "cmake")
            self.assertEqual(pack[pack.index("--format=zip") + 1:], bridge_tests.extension_files())

    def test_command_keeps_the_full_builds_flags_and_links_the_restored_probes(self):
        source = bridge_tests.SOURCES["elaris_ladybird_smoke"]
        database = [
            {"file": "/other.cpp", "command": "c++ -o other.o -c /other.cpp"},
            {"file": str(source), "command": f"ccache clang++ -Werror -std=c++23 -o smoke.o -c {source}"},
        ]
        for platform, suffix in (("linux", "so"), ("darwin", "dylib")):
            with patch.object(bridge_tests.sys, "platform", platform), \
                 patch.object(bridge_tests, "vcpkg_triplet", return_value="triplet"):
                command = bridge_tests.build_command("elaris_ladybird_smoke", database)
            self.assertEqual(command[:4], ["ccache", "clang++", "-Werror", "-std=c++23"])
            self.assertNotIn("-c", command)
            self.assertEqual(command[command.index("-o") + 1],
                             str(bridge_tests.CPP_BUILD_DIR / "bin/elaris_ladybird_smoke"))
            self.assertIn(str(bridge_tests.CPP_BUILD_DIR / f"probes/libelaris_session_probes.{suffix}"), command)
            self.assertEqual(any("rpath-link" in part for part in command), platform == "linux")

    def test_workflows_always_relink_the_smoke_tests_and_never_cache_them(self):
        action = (ROOT / ".github/actions/bridge-runtime/action.yml").read_text()
        paths = action.split("RUNTIME_PATHS: |\n")[1].split("      run: |")[0].split()
        self.assertEqual([path for path in paths if "/bin" in path], [
            "build/cpp-ladybird/bin/Ladybird.app", "build/cpp-ladybird/bin/elaris_ladybird_engine_features",
        ])
        self.assertFalse([path for path in paths if path.endswith(".xpi")])
        # Only a workflow that rebuilds the tests on every hit may leave them out of its key.
        self.assertIn("$(python3 -m tools.elaris_cli.release_engine prepare --bridge-tests)", action)
        self.assertIn('"$(python3 -m tools.elaris_cli.release_engine prepare)"',
                      (ROOT / ".github/actions/release-engine/action.yml").read_text())
        # Pull requests may only read what main saved.
        self.assertRegex(action, r"event_name == 'push' && github\.ref == 'refs/heads/main'\n      uses: actions/cache@")
        self.assertRegex(action, r"event_name != 'push' \|\| github\.ref != 'refs/heads/main'\)\n      uses: actions/cache/restore@")
        for name in ("linux", "macos"):
            workflow = (ROOT / f".github/workflows/ladybird-bridge-{name}.yml").read_text()
            build = workflow.index("tools.elaris_cli.bridge_tests")
            step = workflow[workflow.rindex("- name:", 0, build):build]
            # A cold run must exercise the relink too, or it would first break on the next cache hit.
            self.assertEqual([line.strip() for line in step.splitlines() if "if:" in line],
                             ["if: inputs.native"] if name == "macos" else [])
            self.assertGreater(build, workflow.index("./elaris engine build"))
            self.assertLess(build, workflow.index("run: ctest" if name == "macos" else "ctest --test-dir"))


if __name__ == "__main__":
    unittest.main()
