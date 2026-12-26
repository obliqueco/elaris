"""Tests for the Ladybird patch conflict check."""

import tempfile
import unittest
from pathlib import Path
from unittest import mock

from elaris_cli import patches

PATCH = """\
--- a/Libraries/Lib/File.cpp
+++ b/Libraries/Lib/File.cpp
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
"""


class CheckPatchTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        root = Path(self.directory.name)
        self.engine = root / "engine"
        self.patch = root / "change.patch"
        self.patch.write_text(PATCH)
        (self.engine / "Libraries" / "Lib").mkdir(parents=True)
        self.engine_patch = mock.patch.object(patches, "ENGINE", self.engine)
        self.engine_patch.start()

    def tearDown(self) -> None:
        self.engine_patch.stop()
        self.directory.cleanup()

    def write_source(self, text: str) -> None:
        (self.engine / "Libraries" / "Lib" / "File.cpp").write_text(text)

    def test_targets(self) -> None:
        self.assertEqual(patches.targets(self.patch), ["Libraries/Lib/File.cpp"])

    def test_clean(self) -> None:
        self.write_source("one\ntwo\nthree\n")
        self.assertEqual(patches.check_patch(self.patch, None).status, "clean")

    def test_conflict(self) -> None:
        self.write_source("one\nchanged upstream\nthree\n")
        self.assertEqual(patches.check_patch(self.patch, None).status, "conflict")

    def test_missing_file(self) -> None:
        result = patches.check_patch(self.patch, None)
        self.assertEqual(result.status, "conflict")
        self.assertIn("no longer exists", result.detail)

    def test_dependency_changes_are_isolated_from_both_checkouts(self) -> None:
        root = self.engine.parent
        staging = root / "staged"
        registry = root / "registry"
        (self.engine / "Meta/Utils").mkdir(parents=True)
        (self.engine / "Meta/CMake/vcpkg/overlay-ports").mkdir(parents=True)
        (self.engine / "Meta/ladybird.py").touch()
        (self.engine / "vcpkg-configuration.json").touch()
        (registry / "ports/expat").mkdir(parents=True)
        original = "one\ntwo\nthree\n"
        (self.engine / "vcpkg.json").write_text(original)
        (registry / "ports/expat/portfile.cmake").write_text(original)
        (root / "native-dependencies.patch").write_text(PATCH.replace("Libraries/Lib/File.cpp", "vcpkg.json"))
        port_patch = root / "expat.patch"
        port_patch.write_text(PATCH.replace("Libraries/Lib/File.cpp", "expat/portfile.cmake"))
        with mock.patch.multiple(patches, PATCH_DIR=root, PORT_PATCHES=(port_patch,)):
            script = patches.stage_dependencies(staging, registry)
        self.assertEqual(script, staging / "Meta/ladybird.py")
        self.assertEqual((staging / "vcpkg.json").read_text(), "one\nTWO\nthree\n")
        port = "Meta/CMake/vcpkg/overlay-ports/expat/portfile.cmake"
        self.assertEqual((staging / port).read_text(), "one\nTWO\nthree\n")
        self.assertFalse((self.engine / port).exists())
        self.assertEqual((self.engine / "vcpkg.json").read_text(), original)
        self.assertEqual((registry / "ports/expat/portfile.cmake").read_text(), original)
        (registry / "ports/expat/portfile.cmake").write_text("extra\n" + original)
        with mock.patch.multiple(patches, PATCH_DIR=root, PORT_PATCHES=(port_patch,)):
            with self.assertRaisesRegex(SystemExit, "expat.patch.*offset"):
                patches.stage_dependencies(root / "offset", registry)

    def test_offset(self) -> None:
        self.write_source("zero\nzero\nzero\nzero\none\ntwo\nthree\n")
        self.assertEqual(patches.check_patch(self.patch, None).status, "fuzzy")

    def test_refresh_removes_offset(self) -> None:
        self.write_source("zero\nzero\nzero\nzero\none\ntwo\nthree\n")
        patches.refresh_patch(self.patch)
        self.assertNotIn("@@ -1,3", self.patch.read_text())
        self.assertEqual(patches.check_patch(self.patch, None).status, "clean")

    def test_refresh_merges_repeated_file(self) -> None:
        self.write_source("zero\none\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n")
        self.patch.write_text(PATCH.replace("-1,3 +1,3", "-2,3 +2,3") + PATCH.replace("-1,3 +1,3", "-8,3 +8,3")
                              .replace("one", "six").replace("two", "seven").replace("TWO", "SEVEN").replace("three", "eight"))
        patches.refresh_patch(self.patch)
        self.assertEqual(self.patch.read_text().count("+++ b/"), 1)
        self.assertEqual(patches.check_patch(self.patch, None).status, "clean")


if __name__ == "__main__":
    unittest.main()
