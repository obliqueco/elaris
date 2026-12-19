# SPDX-License-Identifier: GPL-3.0-only

import tempfile
import unittest
from pathlib import Path
from unittest import mock

from elaris_cli import cpp


class ConfigureStampTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.build = Path(directory.name)
        for patch in (
            mock.patch.object(cpp, "CPP_BUILD_DIR", self.build),
            mock.patch.object(cpp, "CONFIGURE_STAMP", self.build / "stamp"),
            mock.patch.object(cpp, "configure_fingerprint", side_effect=lambda command: "|".join(command)),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def test_matching_stamp_with_a_generated_build_is_current(self) -> None:
        (self.build / "build.ninja").write_text("")
        (self.build / "stamp").write_text("cmake|-DX=1")
        self.assertTrue(cpp.configure_is_current(["cmake", "-DX=1"]))

    def test_changed_arguments_reconfigure(self) -> None:
        (self.build / "build.ninja").write_text("")
        (self.build / "stamp").write_text("cmake|-DX=1")
        self.assertFalse(cpp.configure_is_current(["cmake", "-DX=2"]))

    def test_missing_build_files_reconfigure(self) -> None:
        (self.build / "stamp").write_text("cmake")
        self.assertFalse(cpp.configure_is_current(["cmake"]))


if __name__ == "__main__":
    unittest.main()


class ConfigureFingerprintTests(unittest.TestCase):
    """Each input that should make CMake run again changes the fingerprint, and nothing else does."""

    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "bridge" / "patches").mkdir(parents=True)
        self.patch_file = self.root / "bridge" / "patches" / "0001.patch"
        self.patch_file.write_text("one")
        self.bridge = [self.root / "bridge" / "a.cpp"]
        self.pin = "160000 commit aaaa\tvendor/ladybird\n"
        self.identity = "clang 22"
        for patch in (
            mock.patch.object(cpp, "ROOT", self.root),
            mock.patch.object(cpp, "bridge_files", side_effect=lambda: list(self.bridge)),
            mock.patch.object(cpp, "toolchain_identity", side_effect=lambda: self.identity),
            mock.patch.object(
                cpp.subprocess, "run", side_effect=lambda *a, **k: mock.Mock(stdout=self.pin)
            ),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def fingerprint(self, command=("cmake",)) -> str:
        return cpp.configure_fingerprint(list(command))

    def test_unchanged_inputs_give_the_same_fingerprint(self) -> None:
        self.assertEqual(self.fingerprint(), self.fingerprint())

    def test_each_input_changes_it(self) -> None:
        base = self.fingerprint()
        changes = {
            "command": lambda: self.fingerprint(("cmake", "-DX=1")),
            "patch contents": lambda: self.patch_file.write_text("two") or self.fingerprint(),
            "new patch": lambda: (self.patch_file.with_name("0002.patch").write_text("x"), self.fingerprint())[1],
            "bridge file list": lambda: self.bridge.append(self.root / "bridge" / "b.cpp") or self.fingerprint(),
            "ladybird pin": lambda: setattr(self, "pin", "160000 commit bbbb\tvendor/ladybird\n") or self.fingerprint(),
            "toolchain": lambda: setattr(self, "identity", "clang 23") or self.fingerprint(),
        }
        seen = {base}
        for name, change in changes.items():
            value = change()
            self.assertNotIn(value, seen, f"{name} did not change the fingerprint")
            seen.add(value)
