import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import check_ui_lints
from cli import parser
from elaris_cli import common, cpp, engine, project, shots


class NativeBuildTests(unittest.TestCase):
    def test_windows_reuse_requires_the_full_runtime(self):
        from elaris_cli import release_engine

        with tempfile.TemporaryDirectory() as directory, patch.object(engine, "CPP_BUILD_DIR", Path(directory)):
            root = Path(directory)
            for name in release_engine.HELPERS | {"ladybird", "ladybird-screen"}:
                binary = root / "bin" / f"{name}.exe"
                binary.parent.mkdir(exist_ok=True)
                binary.write_bytes(b"MZ")
            for name in ("lib/elaris_ladybird.lib", "bin/elaris_ladybird.dll", "share/Lagom/themes/Default.ini"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
            self.assertTrue(engine._runtime_files_present("x64-windows"))
            (root / "bin/ladybird-render.exe").unlink()
            self.assertFalse(engine._runtime_files_present("x64-windows"))

    def test_windows_bridge_links_import_library_and_loads_runtime_dlls(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            lib = root / "lib"
            lib.mkdir()
            (lib / "elaris_ladybird.lib").touch()
            bins = root / "vcpkg" / "x64-windows" / "bin"
            bins.mkdir(parents=True)
            with (
                patch.object(sys, "platform", "win32"),
                patch.object(project, "BRIDGE_LIB_DIRS", (lib,)),
                patch.object(project, "VCPKG_INSTALLED", root / "vcpkg"),
                patch.object(project, "vcpkg_triplet", return_value="x64-windows"),
                patch.dict(os.environ, {"PATH": "original"}, clear=True),
            ):
                project._configure_bridge_environment(project.bridge_lib_dir())
                self.assertEqual(os.environ["ELARIS_LADYBIRD_LIB_DIR"], str(lib))
                self.assertEqual(os.environ["PATH"], os.pathsep.join([str(root / "bin"), str(bins), "original"]))

    def test_debug_tools_are_scoped_and_respect_caller_settings(self):
        with patch.dict(os.environ, {"ELARIS_JOBS": "2"}, clear=True), patch.object(sys, "platform", "linux"), \
             patch.object(common, "command_path", side_effect=lambda name: name):
            with common.cargo_environment("debug"):
                self.assertEqual(os.environ["CARGO_BUILD_JOBS"], "2")
                self.assertEqual(os.environ["RUSTC_WRAPPER"], "sccache")
                self.assertIn("-fuse-ld=mold", os.environ["RUSTFLAGS"])
            self.assertEqual(dict(os.environ), {"ELARIS_JOBS": "2"})
            os.environ.update(CARGO_BUILD_JOBS="7", RUSTC_WRAPPER="", RUSTFLAGS="-g")
            with common.cargo_environment("debug"):
                self.assertEqual(os.environ["CARGO_BUILD_JOBS"], "7")
                self.assertEqual(os.environ["RUSTC_WRAPPER"], "")
                self.assertEqual(os.environ["RUSTFLAGS"], "-g")

    def test_plain_build_skips_only_current_native_runtime(self):
        args = parser().parse_args(["build"])
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ), \
             patch.object(project, "sync_workspace_lockfile"), patch.object(project, "_configure_bridge_environment"), \
             patch.object(project, "bridge_lib_dir"), \
             patch.object(project, "_build_stamp", return_value=Path(folder) / "stamp"), \
             patch.object(engine, "local_runtime_is_current", side_effect=[True, False]), \
             patch.object(engine, "build_for_elaris") as native, patch.object(project, "run_step") as cargo:
            project.build(args)
            native.assert_not_called()
            cargo.assert_called_once()
            project.build(args)
            native.assert_called_once()
            project.build(parser().parse_args(["build", "--ladybird"]))
            self.assertEqual(native.call_count, 2)

    def test_fast_build_reuses_runtime_or_stops_before_compilation(self):
        args = parser().parse_args(["build", "--fast"])
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ), \
             patch.object(project, "sync_workspace_lockfile"), \
             patch.object(project, "_build_stamp", return_value=Path(folder) / "stamp"), \
             patch.object(engine, "local_runtime_is_current", return_value=False), \
             patch.object(project.dev_engine, "resolve", return_value=None) as resolve, \
             patch.object(engine, "build_for_elaris") as native, patch.object(project, "run_step") as cargo:
            os.environ.pop("ELARIS_LADYBIRD_LIB_DIR", None)
            with self.assertRaisesRegex(SystemExit, "setup --build"):
                project.build(args)
            cargo.assert_not_called()
            resolve.return_value = Path(folder)
            project.build(args)
            self.assertIn("--features", cargo.call_args.args)
            native.assert_not_called()

    def test_cmake_inputs_with_preserved_timestamps_invalidate_configuration(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "bridge/patches").mkdir(parents=True)
            with patch.multiple(cpp, ROOT=root, bridge_files=lambda: [], toolchain_identity=lambda: "clang"), \
                 patch.object(cpp.subprocess, "run", return_value=Mock(stdout="pin")):
                for filename in ("CMakeLists.txt", "Peek.cmake", "patches/one.patch"):
                    with self.subTest(filename=filename):
                        path = root / "bridge" / filename
                        path.write_text("one")
                        timestamp = path.stat().st_mtime_ns
                        before = cpp.configure_fingerprint(["cmake"])
                        path.write_text("two")
                        os.utime(path, ns=(timestamp, timestamp))
                        self.assertNotEqual(cpp.configure_fingerprint(["cmake"]), before)
                before = cpp.configure_fingerprint(["cmake"])
                path.rename(path.with_name("two.patch"))
                self.assertNotEqual(cpp.configure_fingerprint(["cmake"]), before)

    def test_explicit_jobs_override_environment_and_auto_detection(self):
        with patch.dict(os.environ, ELARIS_JOBS="3"), patch.object(engine, "_default_jobs") as detect:
            self.assertEqual(engine._jobs("7"), "7")
            self.assertEqual(engine._jobs(None), "3")
            for value in ("0", "-1", "many"):
                self.assertRaises(SystemExit, engine._jobs, value)
            detect.assert_not_called()

    def test_native_jobs_respect_processor_memory_and_container_limits(self):
        with patch.object(os, "cpu_count", return_value=16), \
             patch.object(os, "sched_getaffinity", return_value=set(range(14)), create=True), \
             patch.object(os, "sysconf", create=True) as sysconf, patch.object(sys, "platform", "darwin"):
            for gib, expected in ((1, 1), (24, 8), (64, 12)):
                sysconf.side_effect = [gib * 1024**2 // 4, 4096]
                self.assertEqual(engine._default_jobs(), expected)
            sysconf.side_effect = OSError()
            self.assertEqual(engine._default_jobs(), 4)
            with patch.object(sys, "platform", "linux"), patch.object(engine, "_linux_available_memory"), \
                 patch.object(engine, "_linux_limits") as limits:
                for cpus, gib, expected in ((2, 24, 2), (16, 6, 2), (0, 24, 1)):
                    sysconf.side_effect = [24 * 1024**2 // 4, 4096]
                    limits.return_value = (cpus, gib * 1024**3)
                    self.assertEqual(engine._default_jobs(), expected)

    def test_linux_memory_excludes_busy_pages_and_counts_reclaimable_cache(self):
        with tempfile.TemporaryDirectory() as folder:
            meminfo = Path(folder) / "meminfo"
            meminfo.write_text("MemFree: 100 kB\nMemAvailable: 4096 kB\n")
            self.assertEqual(engine._linux_available_memory(8192 * 1024, meminfo), 4096 * 1024)
            self.assertEqual(engine._linux_available_memory(2048 * 1024, meminfo), 2048 * 1024)
            meminfo.write_text("MemFree: 100 kB\n")
            self.assertEqual(engine._linux_available_memory(8192 * 1024, meminfo), 8192 * 1024)

    def test_linux_jobs_follow_parent_limits_and_allow_unrestricted_hosts(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            proc = root / "membership"
            proc.write_text("0::/user.slice/session.scope\n")
            session = root / "user.slice/session.scope"
            session.mkdir(parents=True)
            (root / "cgroup.controllers").write_text("cpu memory")
            (session / "memory.max").write_text("max")
            (session / "cpu.max").write_text("max 100000")
            self.assertEqual(engine._linux_limits(16, 24, root, proc), (16, 24))
            (session.parent / "cpu.max").write_text("250000 100000")
            (session.parent / "memory.max").write_text("12")
            self.assertEqual(engine._linux_limits(16, 24, root, proc), (2, 12))
            (session / "memory.max").write_text("6")
            self.assertEqual(engine._linux_limits(16, 24, root, proc), (2, 6))
            (session / "cpu.max").write_text("50000 100000")
            self.assertEqual(engine._linux_limits(16, 24, root, proc), (0, 6))
            (root / "cgroup.controllers").unlink()
            (root / "memory").mkdir()
            (root / "memory/memory.limit_in_bytes").write_text("9")
            self.assertEqual(engine._linux_limits(16, 24, root, proc), (4, 9))

    def test_old_stamp_migrates_but_read_only_probes_never_write(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            stamp = root / "stamp"
            (root / "triplet").mkdir()
            patches = root / "bridge/patches"
            patches.mkdir(parents=True)
            change = patches / "one.patch"
            change.write_text("before")
            manifest = root / "vcpkg.json"
            manifest.write_text("{}")
            with patch.multiple(engine, DEPENDENCIES_STAMP=stamp, ROOT=root, ENGINE=root, VCPKG_INSTALLED=root), \
                 patch.object(engine, "patches", PATCH_DIR=patches, PORT_PATCHES=()), \
                 patch.object(engine, "vcpkg_triplet", return_value="triplet"), \
                 patch.object(engine, "toolchain_fingerprint", return_value="toolchain"), \
                 patch.object(engine.subprocess, "run", return_value=Mock(stdout="pin")), \
                 patch.multiple(cpp, ROOT=root, bridge_files=lambda: [], toolchain_identity=lambda: "toolchain"):
                old = f"{engine.dependencies_fingerprint(legacy=True)}\ntoolchain\n"
                stamp.write_text(old)
                self.assertTrue(engine.dependencies_are_current(upgrade=False))
                self.assertEqual(stamp.read_text(), old)
                self.assertTrue(engine.dependencies_are_current())
                self.assertNotEqual(stamp.read_text(), old)
                before = cpp.configure_fingerprint(["cmake"])
                change.write_text("after")
                self.assertTrue(engine.dependencies_are_current())
                self.assertNotEqual(cpp.configure_fingerprint(["cmake"]), before)
                (patches / "native-dependencies.patch").write_text("update a port")
                self.assertFalse(engine.dependencies_are_current())
                engine.write_dependencies_stamp()
                manifest.write_text('{"dependencies": ["new"]}')
                self.assertFalse(engine.dependencies_are_current())
                engine.write_dependencies_stamp()
                overlay = root / "Meta/CMake/vcpkg/overlay-ports/expat/portfile.cmake"
                overlay.parent.mkdir(parents=True)
                overlay.write_text("update the upstream overlay")
                self.assertFalse(engine.dependencies_are_current())

    def test_one_registry_bootstrap_before_building_dependencies(self):
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, VCPKG_ROOT=folder), \
             patch.multiple(engine, BUILD_DIR=Path(folder), DEPENDENCIES_STAMP=Mock(), patches=Mock()), \
             patch.object(engine, "dependencies"), \
             patch.object(engine, "write_dependencies_stamp") as save, patch.object(engine, "run_step") as run:
            with patch.object(engine, "vcpkg_triplet", return_value="x64-windows"):
                engine.build_dependencies("3")
            self.assertEqual([call.args[-5:] for call in run.call_args_list], [
                ("vcpkg", "--preset", "Release", "--jobs", "3"),
            ])
            save.assert_not_called()
            run.reset_mock()
            with patch.object(engine, "vcpkg_triplet", return_value="x64-linux-dynamic"):
                engine.build_dependencies("3")
            self.assertEqual([call.args[-5:] for call in run.call_args_list], [
                ("vcpkg", "--preset", "Release", "--jobs", "3"),
                ("deps", "--preset", "Release", "--jobs", "3"),
            ])
            save.assert_called_once()


class PreviewBuildTests(unittest.TestCase):
    def test_build_limits_jobs_without_changing_the_stamp_or_release_channel(self):
        paths = {"SDKROOT": "/sdk", "CPATH": "/include", "LIBRARY_PATH": "/lib"}
        for release, caller, injected, expected in (
            (False, {}, True, {}),
            (False, {"ELARIS_CHANNEL": "canary"}, False, {**paths, "ELARIS_CHANNEL": "canary"}),
            (True, {}, True, {**paths, "ELARIS_CHANNEL": "beta"}),
        ):
            profile = "release" if release else "debug"
            args = parser().parse_args(["build", "--ui", *(["--release"] if release else [])])
            with self.subTest(release=release, caller=caller), tempfile.TemporaryDirectory() as folder, \
                 patch.dict(os.environ, {**paths, **caller}, clear=True), \
                 patch.object(project, "ROOT", Path(folder)), patch.object(common, "_XCRUN_DEFAULTS", injected), \
                 patch.object(engine, "_default_jobs", return_value=3), patch.object(common, "command_path", return_value=None), \
                 patch.object(project.packaging, "macos_release_channel", return_value="beta"), \
                 patch.object(project, "sync_workspace_lockfile"), \
                 patch.object(project, "run_step", side_effect=lambda *_: self.assertEqual(dict(os.environ), {**expected, "CARGO_BUILD_JOBS": "3"})):
                executable = project._executable(profile)
                executable.parent.mkdir(parents=True)
                executable.touch()
                project.build(args)
                self.assertEqual(project._build_stamp(True, profile).read_text(), expected.get("ELARIS_CHANNEL", "dev"))
                self.assertTrue(project._run_artifacts_are_current(True, profile))
                self.assertEqual({key: os.environ[key] for key in paths}, paths)

    def test_screenshots_share_the_test_build_and_restore_the_sdk_even_on_failure(self):
        def capture(*_):
            self.assertNotIn("SDKROOT", os.environ)
            self.assertIn("ELARIS_SETTINGS_SHOTS", os.environ)
            raise SystemExit(1)

        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, SDKROOT="/sdk"), \
             patch.object(common, "_XCRUN_DEFAULTS", True), patch.object(shots, "run_step", side_effect=capture):
            with self.assertRaises(SystemExit):
                shots.shots(parser().parse_args(["shots", "--out", folder]))
            self.assertEqual(os.environ["SDKROOT"], "/sdk")

    def test_shares_intermediates_but_not_the_executable(self):
        args = parser().parse_args(["run", "--linux-ui", "--jobs", "2", "example.com"])
        for env in ({}, {"CARGO_TARGET_DIR": "custom dir"}, {"CARGO_BUILD_BUILD_DIR": "/tmp/shared"}):
            with patch.dict(os.environ, env, clear=True), patch.object(project, "sync_workspace_lockfile"), \
                 patch.object(project, "run") as run:
                project.launch(args)
                command = run.call_args.args
                target = project._target_dir()
                self.assertEqual(command[command.index("--target-dir") + 1], str(target / "linux-ui"))
                config = command[command.index("--config") + 1]
                self.assertEqual(config, "build.build-dir=" + json.dumps(env.get("CARGO_BUILD_BUILD_DIR", str(target)),
                                                                         ensure_ascii=False))
                self.assertEqual(command[-4:], ("--jobs", "2", "--", "example.com"))


class ClippyBuildTests(unittest.TestCase):
    def test_ratchet_isolates_build_script_packages_without_changing_lints_or_features(self):
        packages = ["elaris-ui-gpu", "elaris-ui-motion"]
        with tempfile.TemporaryDirectory() as folder, patch.object(check_ui_lints, "ROOT", Path(folder)), \
             patch.object(check_ui_lints, "framework_packages", return_value=packages), \
             patch.object(check_ui_lints.subprocess, "run", return_value=Mock(returncode=0, stdout="")) as run:
            script = Path(folder) / "crates/elaris-ui-gpu/build.rs"
            script.parent.mkdir(parents=True)
            script.touch()
            self.assertEqual(check_ui_lints.measure(), {name: {} for name in packages})
        command = run.call_args.args[0]
        self.assertNotIn("--features", command)
        self.assertEqual([command[i + 1] for i, arg in enumerate(command) if arg == "-p"], packages)
        self.assertEqual([command[i + 1] for i, arg in enumerate(command) if arg == "--config"],
                         ["profile.dev.package.elaris-ui-gpu.debug=0"])
        self.assertEqual(command[command.index("--") + 1:], [f"-Wclippy::{lint}" for lint in check_ui_lints.LINTS])
