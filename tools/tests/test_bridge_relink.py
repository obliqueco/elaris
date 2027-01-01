import ctypes
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.elaris_cli import bridge_tests, release_engine


class BridgeCacheTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("cmake") and shutil.which("ninja"), "requires CMake and Ninja")
    def test_compositor_globs_do_not_force_a_dry_run_reconfigure(self):
        source = (Path(__file__).resolve().parents[2] / "bridge/CMakeLists.txt").read_text()
        discovery = source[source.index("function(elaris_watch_directories)"):source.index("elaris_stage_ladybird(")]
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            roots = ["Services/Compositor/Rust", "Libraries/LibWebView/Rust", "Libraries/LibWeb/Bindings/Rust"]
            for source in roots:
                (root / source / "src").mkdir(parents=True)
            (root / "Services/Compositor/Server.ipc").touch()
            (root / "CMakeLists.txt").write_text(
                "cmake_minimum_required(VERSION 3.22)\nproject(probe NONE)\n" + discovery
                + 'file(WRITE "${CMAKE_BINARY_DIR}/sources" "${compositor_sources};${webview_sources}")\n'
            )
            subprocess.run(["cmake", "-S", ".", "-B", "build", "-G", "Ninja"], cwd=root, check=True, capture_output=True)
            self.assertIn("Services/Compositor/Server.ipc", (root / "build/sources").read_text())

            def probe():
                return subprocess.check_output(["ninja", "-C", "build", "-n"], cwd=root, text=True)

            self.assertIn("no work to do", probe())
            for source in roots:
                with self.subTest(source=source):
                    file = root / source / "src/new.rs"
                    file.touch()
                    self.assertIn("Re-running CMake", probe())
                    subprocess.run(["ninja", "-C", "build"], cwd=root, check=True, capture_output=True)
                    self.assertIn(f"{source}/src/new.rs", (root / "build/sources").read_text())
                    file.unlink()
                    self.assertIn("Re-running CMake", probe())
                    subprocess.run(["ninja", "-C", "build"], cwd=root, check=True, capture_output=True)
                    self.assertIn("no work to do", probe())

    def test_only_an_implementation_edit_reuses_the_sdk(self):
        sources = {name: [0o644, "old"] for name in (
            "bridge/src/bridge.cpp", "bridge/src/extensions.inc", "bridge/src/bridge/dialogs.inc",
            "bridge/src/resize_macos.mm", "bridge/src/snapshot.h", "bridge/patches/peek.patch",
            "bridge/tests/private_session.h", "bridge/tests/engine_features.cpp", "bridge/CMakeLists.txt",
        )}

        def key(files, **inputs):
            return release_engine._bridge_key({"sources": files, **inputs}).rsplit("-", 1)

        original, implementation = key(sources)
        for name in sources:
            sdk, changed = key({**sources, name: [0o644, "new"]})
            if name.endswith((".inc", "bridge.cpp")):
                self.assertEqual(sdk, original, name)
                self.assertNotEqual(changed, implementation, name)
            else:
                self.assertNotEqual(sdk, original, name)
        self.assertNotEqual(key({**sources, "bridge/src/bridge/new.inc": [0o644, "new"]})[0], original)
        self.assertNotEqual(key({**sources, "bridge/src/bridge.cpp": [0o755, "old"]})[0], original)
        for field in ("pin", "flags", "workspace", "abi", "tools", "hsts_preload", "application_version"):
            self.assertNotEqual(key(sources, **{field: "changed"})[0], original, field)

    def test_implementation_is_private_to_the_rebuilt_translation_unit(self):
        bridge = bridge_tests.BRIDGE
        fragments = {bridge.parent / "extensions.inc", *(bridge.parent / "bridge").glob("*.inc")}
        includes = re.compile(r'^\s*#\s*include\s+[<"]([^>"]+)[>"]', re.MULTILINE)
        self.assertLessEqual(fragments, {bridge.parent / name for name in includes.findall(bridge.read_text())})
        for path in bridge.parent.parent.rglob("*"):
            if path.suffix not in {".cpp", ".mm", ".h", ".inc", ".c", ".cc"} or path in fragments | {bridge}:
                continue
            for name in includes.findall(path.read_text()):
                for root in (path.parent, bridge.parent):
                    self.assertNotIn((root / name).resolve(), fragments | {bridge}, path.name)

    @unittest.skipUnless(shutil.which("bash"), "requires bash")
    def test_runtime_uses_only_the_host_recipe_and_can_force_a_rebuild(self):
        action = (bridge_tests.ROOT / ".github/actions/bridge-runtime/action.yml").read_text()
        recipe = action.split("RECIPE: >-", 1)[1].split("RUNTIME_PATHS:", 1)[0]
        self.assertNotIn("ladybird-bridge-*", recipe)
        self.assertIn("runner.os == 'macOS' && '.github/workflows/ladybird-bridge-macos.yml' || "
                      "'.github/workflows/ladybird-bridge-linux.yml'", recipe)
        self.assertIn("github.run_attempt == '1' && github.event_name != 'workflow_dispatch'", action)
        script = textwrap.dedent(action.split("run: |", 1)[1].split("\n    - ", 1)[0])
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / "outputs"
            engine = "bridge-v1-" + "a" * 64 + "-" + "b" * 64
            for use_cache in ("false", "true"):
                output.write_text("")
                env = dict(os.environ, GITHUB_WORKSPACE=folder, GITHUB_ENV=str(Path(folder) / "env"),
                           GITHUB_OUTPUT=str(output), RECIPE="recipe", USE_CACHE=use_cache, RUNTIME_PATHS="lib")
                stub = f'python3() {{ if [[ "$1" == -m ]]; then echo {engine}; else echo py; fi; }}\n'
                subprocess.run(["bash", "-euc", stub + script], cwd=folder, check=True, env=env)
                if use_cache == "true":
                    self.assertIn(f"key=bridge-tests-recipe-py-{engine}\n", output.read_text())
                else:
                    self.assertEqual(output.read_text(), "")

    def test_both_workflows_rebuild_before_tests_and_lint_the_changed_sources(self):
        root = bridge_tests.ROOT / ".github"
        action = (root / "actions/bridge-runtime/action.yml").read_text()
        self.assertEqual(action.count("restore-keys: ${{ steps.inputs.outputs.prefix }}"), 2)
        self.assertIn('${engine%-*}-"', action)
        for platform in ("macos", "linux"):
            workflow = (root / f"workflows/ladybird-bridge-{platform}.yml").read_text()
            steps = [step for step in workflow.split("      - name: ") if "tools.elaris_cli.bridge_tests" in step]
            self.assertTrue(steps)
            for step in steps:
                self.assertIn("ELARIS_RELINK_BRIDGE: ${{ steps.runtime.outputs.relink }}", step)
        for mode in ("true", "false"):
            with patch.dict(os.environ, ELARIS_RELINK_BRIDGE=mode), patch.object(sys, "argv", ["bridge", "--tidy"]), \
                 patch.object(bridge_tests.cpp, "tidy_sources") as tidy:
                bridge_tests.main()
                self.assertEqual(bridge_tests.BRIDGE in tidy.call_args.args[0], mode == "true")

    def test_linux_leaves_registry_and_dependency_setup_to_the_engine_build(self):
        workflow = (bridge_tests.ROOT / ".github/workflows/ladybird-bridge-linux.yml").read_text()
        self.assertEqual(workflow.count("runuser -u elaris-builder -- ./elaris engine build"), 1)
        self.assertNotIn("ladybird.py vcpkg", workflow)
        self.assertNotIn("ladybird.py deps", workflow)

    @unittest.skipUnless(shutil.which("bash"), "requires bash")
    def test_partial_match_removes_old_libraries_and_unavailable_cache_builds_from_source(self):
        action = (bridge_tests.ROOT / ".github/actions/bridge-runtime/action.yml").read_text()
        script = textwrap.dedent(action.split("    - id: restored\n")[1].split("      run: |\n")[1])
        for match, restored, outputs in (("", False, []), ("false", False, []), ("true", True, ["hit=true"]),
                                         ("false", True, ["hit=true", "relink=true"])):
            with self.subTest(match=match, restored=restored), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                cpp = root / "build/cpp-ladybird"
                libs = [cpp / "lib/libelaris_ladybird.so", cpp / "probes/libelaris_session_probes.dylib"]
                for lib in libs:
                    lib.parent.mkdir(parents=True)
                    lib.touch()
                if restored:
                    (cpp / "build.ninja").touch()
                output = root / "outputs"
                output.touch()
                subprocess.run([shutil.which("bash") or "bash", "-euc", script], cwd=root, check=True,
                               env={**os.environ, "MATCH": match, "GITHUB_OUTPUT": str(output)})
                self.assertEqual(output.read_text().splitlines(), outputs)
                for lib in libs:
                    self.assertEqual(lib.exists(), "relink=true" not in outputs)


@unittest.skipUnless(sys.platform in ("darwin", "linux") and all(shutil.which(tool) for tool in ("cmake", "ninja", "c++")),
                     "requires a native CMake toolchain")
class BridgeRelinkTests(unittest.TestCase):
    def test_relinks_both_variants_without_rebuilding_other_objects_or_accepting_old_libraries(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            build = root / "build"
            bridge = root / "bridge/src/bridge.cpp"
            bridge.parent.mkdir(parents=True)
            bridge.write_text('extern int helper();\nextern "C" int value() { return helper(); }\n')
            helper = root / "helper.cpp"
            helper.write_text("int helper() { return 10; }\n")
            (root / "CMakeLists.txt").write_text("""
cmake_minimum_required(VERSION 3.20)
project(bridge LANGUAGES CXX)
add_library(elaris_ladybird SHARED bridge/src/bridge.cpp helper.cpp)
add_library(elaris_session_probes SHARED bridge/src/bridge.cpp helper.cpp)
target_compile_definitions(elaris_session_probes PRIVATE ELARIS_BUILD_SMOKE_TESTS)
set_target_properties(elaris_ladybird PROPERTIES LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/lib")
set_target_properties(elaris_session_probes PROPERTIES LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/probes")
""")
            subprocess.run(["cmake", "-S", str(root), "-B", str(build), "-G", "Ninja",
                            "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"], check=True, capture_output=True)
            subprocess.run(["cmake", "--build", str(build)], check=True, capture_output=True)
            database = json.loads((build / "compile_commands.json").read_text())
            helper.unlink()
            bridge.write_text("""
extern int helper();
extern "C" int value() {
#ifdef ELARIS_BUILD_SMOKE_TESTS
    return helper() + 2;
#else
    return helper() + 1;
#endif
}
""")
            suffix = "dylib" if sys.platform == "darwin" else "so"
            libraries = [build / f"lib/libelaris_ladybird.{suffix}", build / f"probes/libelaris_session_probes.{suffix}"]
            with patch.multiple(bridge_tests, BRIDGE=bridge, CPP_BUILD_DIR=build):
                bridge_tests.rebuild_bridge(database)
                self.assertEqual([ctypes.CDLL(str(path)).value() for path in libraries], [11, 12])
                with self.assertRaises(ValueError):
                    bridge_tests.rebuild_bridge([])
                self.assertFalse(any(path.exists() for path in libraries))
