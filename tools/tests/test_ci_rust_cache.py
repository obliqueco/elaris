import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import ci_rust_cache as cache
from tools.check_ui_source import tomllib


class RustPathCacheTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name).resolve()
        self.source = root / "lib.rs"
        self.source.write_text("one")
        self.files = [self.source]
        for mocked in (
            patch.object(cache, "STAMP", root / "timestamps"),
            patch.object(cache.subprocess, "check_output", return_value=b""),
        ):
            mocked.start()
            self.addCleanup(mocked.stop)

    def test_only_identical_inputs_can_restore_their_own_times(self):
        original = self.source.stat().st_mtime_ns
        key = cache.identity(self.files)
        cache.STAMP.write_text(json.dumps([key, [original]]))
        later = original + 1_000_000_000
        os.utime(self.source, ns=(later, later))
        cache.restore(cache.identity(self.files), self.files)
        self.assertEqual(self.source.stat().st_mtime_ns, original)
        self.source.write_text("two")
        os.utime(self.source, ns=(later, later))
        with self.assertRaises(ValueError):
            cache.restore(cache.identity(self.files), self.files)
        self.assertEqual(self.source.stat().st_mtime_ns, later)
        self.assertEqual(self.source.read_text(), "two")

    def test_mac_restores_the_watched_swiftui_directory_only_with_its_exact_sources(self):
        directory = self.source.parent / "swiftui"
        directory.mkdir()
        source = directory / "Host.swift"
        source.write_text("original")
        with patch.object(cache, "SWIFTUI", directory), patch.object(cache, "tracked", side_effect=lambda _: [source]), \
             patch.object(sys, "platform", "darwin"):
            files = cache.dependency_inputs()
            self.assertEqual(files, [source, directory])
            key = cache.identity(files)
            original = [path.stat().st_mtime_ns for path in files]
            cache.STAMP.write_text(json.dumps([key, original]))
            later = max(original) + 1_000_000_000
            for path in files:
                os.utime(path, ns=(later, later))
            cache.restore(cache.identity(files), files)
            self.assertEqual([path.stat().st_mtime_ns for path in files], original)
            extra = directory / "Added.swift"
            extra.write_text("additional")
            with self.assertRaises(ValueError):
                cache.identity(files)
            self.assertNotEqual(cache.identity([source, extra, directory]), key)
            with patch.object(sys, "platform", "linux"):
                self.assertEqual(cache.dependency_inputs(), [source])

    def test_names_permissions_toolchain_job_and_profile_are_inputs(self):
        key = cache.identity(self.files)
        for field in ("GITHUB_JOB", "RUNNER_ARCH", "ImageVersion", "RUSTFLAGS", "CARGO_PROFILE_DEV_DEBUG"):
            with self.subTest(field=field), patch.dict(os.environ, {field: "changed"}):
                self.assertNotEqual(cache.identity(self.files), key)
        with patch.object(cache.subprocess, "check_output", return_value=b"new toolchain"):
            self.assertNotEqual(cache.identity(self.files), key)
        self.source.chmod(self.source.stat().st_mode ^ 0o100)
        self.assertNotEqual(cache.identity(self.files), key)
        self.source.chmod(self.source.stat().st_mode ^ 0o100)
        renamed = self.source.rename(self.source.with_name("renamed.rs"))
        self.assertNotEqual(cache.identity([renamed]), key)
        self.source.symlink_to(renamed)
        self.assertRaises(ValueError, cache.identity, self.files)

    def test_retention_groups_only_matching_build_environments(self):
        with patch.dict(os.environ, GITHUB_JOB="windows", RUNNER_OS="Windows", RUNNER_ARCH="X64"):
            key = cache.identity(self.files)
            self.assertRegex(key, r"^rust-path-v2-windows-Windows-X64-[0-9a-f]{16}-[0-9a-f]{64}$")
            self.source.write_text("changed")
            other = cache.identity(self.files)
            self.assertNotEqual(key, other)
            self.assertEqual(key.rsplit("-", 1)[0], other.rsplit("-", 1)[0])
            with patch.object(cache.subprocess, "check_output", return_value=b"new toolchain"):
                self.assertNotEqual(key.rsplit("-", 1)[0], cache.identity(self.files).rsplit("-", 1)[0])

    def test_invalid_snapshot_never_sets_a_timestamp(self):
        original = self.source.stat().st_mtime_ns
        for times in ([], [0], [original + 1], ["not a time"], [True], [original, original]):
            with self.subTest(times=times):
                cache.STAMP.write_text(json.dumps(["key", times]))
                self.assertRaises(ValueError, cache.restore, "key", self.files)
                self.assertEqual(self.source.stat().st_mtime_ns, original)

    def test_restore_without_symlink_support_rechecks_the_paths(self):
        timestamp = self.source.stat().st_mtime_ns
        cache.STAMP.write_text(json.dumps(["key", [timestamp]]))
        later = timestamp + 1_000_000_000
        os.utime(self.source, ns=(later, later))
        with patch.object(os, "supports_follow_symlinks", set()), patch.object(os, "utime", wraps=os.utime) as utime:
            cache.restore("key", self.files)
            self.assertTrue(utime.call_args.kwargs.get("follow_symlinks", True))
        self.assertEqual(self.source.stat().st_mtime_ns, timestamp)
        self.source.unlink()
        self.source.symlink_to(cache.STAMP)
        with patch.object(os, "supports_follow_symlinks", set()), self.assertRaises(ValueError):
            cache.restore("key", self.files)

    def test_only_ci_can_restore_and_dirty_worktrees_opt_out(self):
        with patch.object(sys, "argv", ["cache", "restore"]), patch.object(cache, "restore") as restore, \
             patch.dict(os.environ, {}, clear=True):
            cache.main()
            os.environ.update(GITHUB_ACTIONS="true", GITHUB_WORKSPACE=str(Path.cwd()))
            with patch.object(cache.subprocess, "check_output", return_value=b" M changed"):
                cache.main()
            restore.assert_not_called()

    def test_cache_contains_dependency_artifacts_not_browser_or_test_binaries(self):
        paths = list(cache.outputs([Path("crates/elaris-ui/Cargo.toml"), Path("vendor/tiny-skia-path/Cargo.toml")]))
        self.assertIn("target/debug/.fingerprint/rune-tiny-skia-path-*", paths)
        self.assertIn("target/debug/deps/libtiny_skia_path-*.r*", paths)
        self.assertIn("target/debug/deps/libelaris_ui-*.r*", paths)
        for executable in ("elaris", "deps/elaris-abc", "deps/elaris_ui-abc", "deps/libelaris-abc.rlib"):
            self.assertFalse(any((Path("target/debug") / executable).match(pattern) for pattern in paths))
        with self.assertRaises(ValueError):
            list(cache.outputs([Path("vendor/*/Cargo.toml")]))

    def test_registry_crates_using_vendored_patches_travel_with_the_patches(self):
        root = Path(__file__).resolve().parents[2]
        patched = tomllib.loads((root / "Cargo.toml").read_text())["patch"]["crates-io"]
        packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
        paths = set(cache.outputs([]))
        for package in packages:
            if "source" in package and any(dep.split()[0] in patched for dep in package.get("dependencies", [])):
                name = package["name"]
                self.assertIn(f"target/debug/.fingerprint/{name}-*", paths)
                self.assertIn(f"target/debug/deps/lib{name.replace('-', '_')}-*.r*", paths)

    def test_actions_restore_exact_keys_after_registry_and_only_main_saves(self):
        github = Path(__file__).resolve().parents[2] / ".github"
        action = (github / "actions/rust-path-cache/action.yml").read_text()
        self.assertIn("github.event_name != 'workflow_dispatch' && github.run_attempt == '1'", action)
        self.assertIn("inputs.restore-only != 'true' && github.event_name == 'push' && github.ref == 'refs/heads/main'\n      uses: actions/cache@", action)
        self.assertIn("github.event_name == 'pull_request' || inputs.restore-only == 'true')\n      uses: actions/cache/restore@", action)
        self.assertNotIn("restore-keys:", action)
        workflow = (github / "workflows/ci.yml").read_text()
        for job, command in (("check", "cargo check --locked"), ("browser-tests", "cargo test --locked")):
            steps = workflow.split(f"\n  {job}:\n", 1)[1].split("\n  linux-updater:", 1)[0]
            overlay = steps.index("uses: ./.github/actions/rust-path-cache")
            self.assertLess(steps.index("uses: Swatinem/rust-cache@"), overlay)
            self.assertLess(overlay, steps.index(command))
        windows = (github / "workflows/ladybird-bridge-windows.yml").read_text()
        overlay = windows.index("uses: ./.github/actions/rust-path-cache")
        self.assertLess(windows.index("uses: Swatinem/rust-cache@"), overlay)
        self.assertLess(windows.index("sync_workspace_lockfile()"), overlay)
        self.assertLess(overlay, windows.index("cargo clippy"))
