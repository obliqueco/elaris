"""Tests for skipping Ladybird's dependency build when its inputs have not changed."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from elaris_cli import common, engine


class LadybirdPathsTests(unittest.TestCase):
    def test_normalize_existing_git_pointer(self) -> None:
        with tempfile.TemporaryDirectory() as directory, mock.patch.dict(os.environ):
            root = Path(directory)
            pointer = root / ".git"
            pointer.write_text("gitdir: " + "../" * 100 + "modules/vendor/ladybird\n")
            if os.name == "nt":
                subprocess.run(["attrib", "+h", str(pointer)], check=True)
            git_dir = root / "modules" / "vendor" / "ladybird"
            result = mock.Mock(returncode=0, stdout=str(git_dir))
            with mock.patch.object(common, "ENGINE", root), mock.patch.object(subprocess, "run", return_value=result):
                common.prepare_ladybird_paths()
            self.assertEqual(pointer.read_bytes(), f"gitdir: {git_dir.as_posix()}\n".encode())


class DependenciesAreCurrentTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        root = Path(self.directory.name)
        self.stamp = root / "elaris-dependencies.stamp"
        self.vcpkg = root / "vcpkg_installed"
        patches = [
            mock.patch.object(engine, "DEPENDENCIES_STAMP", self.stamp),
            mock.patch.object(engine, "VCPKG_INSTALLED", self.vcpkg),
            mock.patch.object(engine, "vcpkg_triplet", return_value="x64-test"),
            mock.patch.object(engine, "dependencies_fingerprint", return_value="abc"),
            mock.patch.object(engine, "toolchain_fingerprint", return_value="clang1"),
        ]
        for patch in patches:
            patch.start()
            self.addCleanup(patch.stop)

    def tearDown(self) -> None:
        self.directory.cleanup()

    def test_missing_stamp_means_rebuild(self) -> None:
        (self.vcpkg / "x64-test").mkdir(parents=True)
        self.assertFalse(engine.dependencies_are_current())

    def test_matching_stamp_with_installed_packages_skips_rebuild(self) -> None:
        (self.vcpkg / "x64-test").mkdir(parents=True)
        self.stamp.write_text("abc\nclang1\n")
        self.assertTrue(engine.dependencies_are_current())

    def test_changed_toolchain_means_rebuild(self) -> None:
        (self.vcpkg / "x64-test").mkdir(parents=True)
        self.stamp.write_text("abc\nclang0\n")
        self.assertFalse(engine.dependencies_are_current())

    def test_stamp_from_before_toolchains_were_recorded_is_kept_and_upgraded(self) -> None:
        (self.vcpkg / "x64-test").mkdir(parents=True)
        self.stamp.write_text("abc")
        self.assertTrue(engine.dependencies_are_current())
        self.assertEqual(self.stamp.read_text(), "abc\nclang1\n")

    def test_changed_fingerprint_means_rebuild(self) -> None:
        (self.vcpkg / "x64-test").mkdir(parents=True)
        self.stamp.write_text("older")
        self.assertFalse(engine.dependencies_are_current())

    def test_missing_vcpkg_packages_means_rebuild(self) -> None:
        self.stamp.write_text("abc")
        self.assertFalse(engine.dependencies_are_current())


class ToolchainIdentityTests(unittest.TestCase):
    def test_environment_that_selects_the_toolchain_changes_the_identity(self) -> None:
        with mock.patch.dict(os.environ, {"CMAKE_PREFIX_PATH": "/qt/6.10"}):
            first = common.toolchain_identity()
        with mock.patch.dict(os.environ, {"CMAKE_PREFIX_PATH": "/qt/6.11"}):
            second = common.toolchain_identity()
        self.assertNotEqual(first, second)

    def test_missing_tools_are_skipped(self) -> None:
        with mock.patch.object(common.shutil, "which", return_value=None), mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(common.toolchain_identity(), "")


if __name__ == "__main__":
    unittest.main()
