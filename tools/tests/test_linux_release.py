"""Linux release packaging and publication safeguards."""

import hashlib
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

from tools.release_assets import release_assets
from tools.elaris_cli.version import application_version

PACKAGER = Path(__file__).resolve().parents[2] / "packaging/linux/make-appimage.sh"
VERSION = f"v{application_version()}"


class LinuxReleaseTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, name, data=b"asset"):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path

    def stage_release(self, version=VERSION):
        mac = f"macos/Elaris-{version}-macos-arm64"
        for suffix in (".dmg", ".dmg.sha256", ".BUILD-INFO.txt"):
            self.write(mac + suffix)
        for arch in ("x86_64", "aarch64"):
            linux = f"linux/Elaris-{version}-linux-{arch}"
            self.write(linux + ".BUILD-INFO.txt")
            for suffix in (".tar.gz", ".AppImage", ".deb", ".rpm"):
                package = self.write(linux + suffix, arch.encode())
                digest = hashlib.sha256(package.read_bytes()).hexdigest()
                self.write(linux + suffix + ".sha256", f"{digest}  {package.name}\n".encode())

    def test_both_linux_architectures_are_required(self):
        self.stage_release()
        self.write("macos/SIGNING-INFO.txt", b"internal signing marker")
        assets = release_assets(self.root, VERSION)
        self.assertEqual(len(assets), 21)
        self.assertNotIn("SIGNING-INFO.txt", {path.name for path in assets})
        arm = next(path for path in assets if path.name.endswith("-aarch64.AppImage"))
        arm.unlink()
        with self.assertRaisesRegex(ValueError, "Missing, empty, or invalid"):
            release_assets(self.root, VERSION)

    def test_rejects_wrong_linux_checksum(self):
        self.stage_release()
        self.write(f"linux/Elaris-{VERSION}-linux-aarch64.AppImage", b"not the verified image")
        with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
            release_assets(self.root, VERSION)

    def test_rolling_canary_does_not_publish_package_manager_assets(self):
        version = "canary-20261221-abcdef0"
        self.stage_release(version)
        files = release_assets(self.root, version)
        self.assertEqual(len(files), 13)
        self.assertFalse(any(path.suffix in (".deb", ".rpm") for path in files))

    def test_each_installer_requires_matching_bytes_for_both_architectures(self):
        for arch in ("x86_64", "aarch64"):
            for suffix in ("deb", "rpm"):
                with self.subTest(arch=arch, suffix=suffix):
                    self.stage_release()
                    package = self.root / f"linux/Elaris-{VERSION}-linux-{arch}.{suffix}"
                    package.unlink()
                    with self.assertRaisesRegex(ValueError, "Missing"):
                        release_assets(self.root, VERSION)
                    package.write_bytes(b"changed")
                    with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
                        release_assets(self.root, VERSION)

    def test_packager_uses_the_native_architecture(self):
        prefix = self.root / "prefix"
        for directory in ("bin", "lib", "libexec"):
            (prefix / directory).mkdir(parents=True)
        self.write("prefix/share/applications/org.elarisbrowser.Elaris.desktop")
        self.write("prefix/share/icons/hicolor/512x512/apps/org.elarisbrowser.Elaris.png")
        fake_uname = self.write("bin/uname", b'#!/bin/sh\nprintf "%s\\n" "$TEST_MACHINE"\n')
        fake_uname.chmod(0o755)
        tool = self.write("appimagetool", b'''#!/usr/bin/env python3
import os
from pathlib import Path
import sys

header = bytearray(64)
header[:7] = b"\\x7fELF\\x02\\x01\\x01"
header[8:11] = b"AI\\x02"
header[18:20] = {"x86_64": 62, "aarch64": 183}[os.environ["ARCH"]].to_bytes(2, "little")
image = Path(sys.argv[3])
image.write_bytes(header)
image.chmod(0o755)
''')
        image = self.root / "test.AppImage"
        env = {**os.environ, "PATH": f"{fake_uname.parent}:{os.environ['PATH']}"}
        for machine in ("x86_64", "aarch64"):
            with self.subTest(machine=machine):
                executable = bytearray(64)
                executable[:7] = b"\x7fELF\x02\x01\x01"
                executable[18:20] = {"x86_64": 62, "aarch64": 183}[machine].to_bytes(2, "little")
                binary = prefix / "bin/elaris"
                binary.write_bytes(executable)
                binary.chmod(0o755)
                subprocess.run(
                    (str(PACKAGER), str(prefix), str(image), str(tool)),
                    check=True, env={**env, "TEST_MACHINE": machine},
                )
                image_header = image.read_bytes()[:20]
                self.assertEqual(image_header[8:11], b"AI\x02")
                self.assertEqual(int.from_bytes(image_header[18:20], "little"),
                                 {"x86_64": 62, "aarch64": 183}[machine])
