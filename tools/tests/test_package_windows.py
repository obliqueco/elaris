# SPDX-License-Identifier: GPL-3.0-only
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import package_windows as package


class WindowsPackageTests(unittest.TestCase):
    def test_runtime_layout_and_missing_helper(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for file in [
                "target/release/elaris.exe", "LICENSE", "THIRD_PARTY_NOTICES.md",
                "cpp/bin/elaris_ladybird.dll", "cpp/share/Lagom/themes/Default.ini",
                "cpp/bin/ladybird.exe", "vcpkg/x64-windows/bin/codec.dll",
                *(f"cpp/bin/{name}.exe" for name in package.HELPERS | {"ladybird-screen"}),
            ]:
                path = root / file
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("fixture")
            with patch.multiple(package, ROOT=root, CPP_BUILD_DIR=root / "cpp", VCPKG_INSTALLED=root / "vcpkg"):
                output = root / "package"
                package.stage(output)
                for file in ("bin/elaris.exe", "bin/ladybird-render.exe", "bin/codec.dll",
                             "bin/elaris_ladybird.dll", "share/Lagom/themes/Default.ini", "LICENSE"):
                    self.assertTrue((output / file).is_file(), file)
                self.assertFalse((output / "bin/ladybird.exe").exists())
                (root / "cpp/bin/ladybird-render.exe").unlink()
                with self.assertRaises(FileNotFoundError):
                    package.stage(root / "missing")
