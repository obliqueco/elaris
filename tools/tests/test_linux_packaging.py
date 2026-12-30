import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools.elaris_cli import packaging


class LauncherIcons(unittest.TestCase):
    def test_reusing_a_prefix_refreshes_every_icon_when_the_channel_changes(self):
        with tempfile.TemporaryDirectory() as temp:
            prefix = Path(temp)
            for channel in ("stable", "dev", "beta", "canary", "alpha"):
                with self.subTest(channel=channel):
                    packaging._install_linux_icons(prefix, channel)
                    source = "icons-dev" if channel in ("dev", "canary") else "icons"
                    for size in ("16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512", "scalable"):
                        suffix = "svg" if size == "scalable" else "png"
                        icon = Path("hicolor", size, "apps", f"{packaging.APP_ID}.{suffix}")
                        self.assertEqual(
                            (prefix / "share/icons" / icon).read_bytes(),
                            (packaging.LINUX_ASSETS / source / icon).read_bytes(),
                        )


class RuntimeLoadedLibraries(unittest.TestCase):
    def test_bundled_ffmpeg_sonames_are_found_without_duplicates(self):
        with tempfile.TemporaryDirectory() as temp:
            lagom, vcpkg = Path(temp, "lagom"), Path(temp, "vcpkg")
            lagom.mkdir()
            vcpkg.mkdir()
            for name in (
                "libavcodec-ladybird.so",
                "libavcodec-ladybird.so.63",
                "libavcodec-ladybird.so.63.1.102",
                "libswresample-ladybird.so.6",
                "libavutil-ladybird.so.61",
                "libavif.so.16",
            ):
                Path(vcpkg, name).touch()
            Path(lagom, "libavutil-ladybird.so.61").touch()

            found = packaging._runtime_loaded_libraries([lagom, vcpkg])

            self.assertEqual(
                sorted(path.name for path in found),
                ["libavcodec-ladybird.so.63", "libavutil-ladybird.so.61", "libswresample-ladybird.so.6"],
            )
            self.assertIn(Path(lagom, "libavutil-ladybird.so.61"), found)


class SystemLibraries(unittest.TestCase):
    def test_fontconfig_is_left_to_the_system(self):
        with tempfile.TemporaryDirectory() as root:
            build, bundle = Path(root, "build"), Path(root, "lib")
            build.mkdir()
            for name in ("libfontconfig.so.1", "libfreetype.so.6"):
                Path(build, name).touch()
            binary = Path(root, "elaris")
            binary.touch()
            needed = {binary: ["libfontconfig.so.1", "libfreetype.so.6"]}
            originals = packaging._linux_search_directories, packaging._elf_needed
            packaging._linux_search_directories = lambda: [build]
            packaging._elf_needed = lambda path: needed.get(path, [])
            try:
                copied = packaging._copy_linux_libraries([binary], bundle)
            finally:
                packaging._linux_search_directories, packaging._elf_needed = originals

            self.assertEqual(copied, ["libfreetype.so.6"])
            self.assertFalse(Path(bundle, "libfontconfig.so.1").exists())


class AtomicRuntime(unittest.TestCase):
    def test_bundles_native_libatomic_when_a_transitive_dependency_needs_it(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            build, bundle = root / "build", root / "lib"
            build.mkdir()
            binary, dependency = root / "elaris", build / "libexample.so.1"
            binary.touch()
            dependency.touch()
            gcc_runtime = root / "gcc" / "libatomic.so.1"
            gcc_runtime.parent.mkdir()
            gcc_runtime.write_bytes(b"gcc runtime")
            (build / gcc_runtime.name).write_bytes(b"not the gcc runtime")
            needed = {binary: [dependency.name], bundle / dependency.name: [gcc_runtime.name]}
            with (
                patch.object(packaging, "_linux_search_directories", return_value=[build]),
                patch.object(packaging, "_elf_needed", side_effect=lambda path: needed.get(path, [])),
                patch.object(packaging, "_linux_atomic_runtime", return_value=gcc_runtime) as locate,
            ):
                copied = packaging._copy_linux_libraries([binary], bundle)

            self.assertEqual(copied, [dependency.name, gcc_runtime.name])
            self.assertEqual((bundle / gcc_runtime.name).read_bytes(), b"gcc runtime")
            locate.assert_called_once_with()

    def test_missing_runtime_fails_packaging_instead_of_leaving_it_to_the_host(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            binary = root / "elaris"
            binary.touch()
            with (
                patch.object(packaging, "_linux_search_directories", return_value=[]),
                patch.object(packaging, "_elf_needed", return_value=["libatomic.so.1"]),
                patch.object(packaging.shutil, "which", return_value=None),
                self.assertRaisesRegex(SystemExit, r"libatomic\.so\.1 is required for the bundle"),
            ):
                packaging._copy_linux_libraries([binary], root / "lib")

    def test_libatomic_license_and_notice_are_installed(self):
        with tempfile.TemporaryDirectory() as root:
            prefix = Path(root)
            packaging._write_linux_atomic_notice(prefix)
            notice_dir = prefix / "share" / "licenses" / "libatomic"
            self.assertIn("GNU GENERAL PUBLIC LICENSE", (notice_dir / "GPL-3.0.txt").read_text())
            self.assertIn("GCC RUNTIME LIBRARY EXCEPTION", (notice_dir / "NOTICE.txt").read_text())


if __name__ == "__main__":
    unittest.main()
