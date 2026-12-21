from importlib.util import module_from_spec, spec_from_file_location
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[2] / "packaging/linux/make-rpm.py"
spec = spec_from_file_location("make_rpm", SCRIPT)
make_rpm = module_from_spec(spec)
sys.path.insert(0, str(SCRIPT.parent))
try:
    spec.loader.exec_module(make_rpm)
finally:
    sys.path.pop(0)


class RpmMetadata(unittest.TestCase):
    def test_versions(self):
        self.assertEqual(make_rpm.rpm_version("0.1.0-beta.2"), "0.1.0~beta.2")
        self.assertEqual(make_rpm.rpm_version("0.1.0-alpha.10"), "0.1.0~alpha.10")
        self.assertEqual(make_rpm.rpm_version("0.1.0"), "0.1.0")
        for version in ("v0.1.0", "0.01.0", "0.1.0-beta.0", "0.1.0-canary", "0.1.0\nBuildRequires: evil"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                make_rpm.rpm_version(version)

    def test_filter_only_includes_exact_symbols_exported_from_bundled_libraries(self):
        with TemporaryDirectory() as directory:
            private = Path(directory)
            (private / "lib").mkdir()
            (private / "lib/fixture.so.1").write_bytes(b"\x7fELF")
            (private / "lib/NOTICE").write_text("not an ELF")
            capabilities = "fixture.so.1()(64bit)\nfixture.so.1(VER_1.0)(64bit)\n"
            with patch.object(make_rpm.subprocess, "check_output", return_value=capabilities) as generator:
                filters = make_rpm.private_requires_filter(private, Path("/elfdeps"))
            self.assertEqual(generator.call_count, 1)
            self.assertEqual(filters, r"%global __requires_exclude ^(fixture[.]so[.]1[(][)][(]64bit[)]|fixture[.]so[.]1[(]VER_1[.]0[)][(]64bit[)])$" + "\n")


@unittest.skipUnless(
    platform.system() == "Linux" and platform.machine() in make_rpm.ARCHES and os.geteuid() == 0
    and all(shutil.which(tool) for tool in ("rpm", "rpmbuild", "cc", "readelf")),
    "requires native Fedora packaging tools, compiler, and root in an isolated test container",
)
class PackageIntegration(unittest.TestCase):
    def test_build_install_upgrade_and_remove(self):
        with TemporaryDirectory(prefix="elaris-rpm-test-") as directory:
            work = Path(directory)
            prefix = work / "prefix"
            for subdir in ("bin", "lib", "libexec", "share/Lagom", "share/applications"):
                (prefix / subdir).mkdir(parents=True)
            app = make_rpm.APPLICATION
            shutil.copy2(SCRIPT.parent / f"{app}.desktop", prefix / "share/applications")
            shutil.copytree(SCRIPT.parent / "icons", prefix / "share/icons")
            lib = prefix / "lib/libelaris-rpm-fixture.so.1"
            source = work / "fixture.c"
            source.write_text("int value(void) { return 42; }\n")
            versions = work / "versions"
            versions.write_text("ELARIS_FIXTURE_1.0 { global: value; local: *; };\n")
            subprocess.run(["cc", "-shared", "-fPIC", f"-Wl,--version-script={versions}",
                            f"-Wl,-soname,{lib.name}", "-o", lib, source], check=True)
            source.write_text("#include <stdio.h>\nextern int value(void);\n"
                              "int main(void) { puts(\"runtime ok\"); return value() != 42; }\n")
            executable = prefix / "bin/elaris"
            subprocess.run(["cc", "-Wl,-rpath,$ORIGIN/../lib", "-o", executable, source, lib], check=True)
            shutil.copy2(executable, prefix / "libexec/ladybird-render")

            root = work / "install"
            profile = root / "home/test/.config/elaris/config.toml"
            profile.parent.mkdir(parents=True)
            profile.write_text("keep_me = true\n")
            rpm = ["rpm", "--root", root]
            subprocess.run([*rpm, "--initdb"], check=True)
            for version in ("0.1.0-beta.2", "0.1.0-beta.10", "0.1.0"):
                resource = prefix / "share/Lagom/version"
                resource.write_text(version)
                distribution = work / "dist"
                architecture = platform.machine()
                subprocess.run([sys.executable, SCRIPT, prefix, version, architecture, distribution], check=True)
                package = distribution / f"Elaris-{version}-linux-{architecture}.rpm"

                def query(*flags):
                    return subprocess.check_output(["rpm", "-qp", *flags, package], text=True)

                self.assertEqual(query("--qf", "%{VERSION}-%{RELEASE}.%{ARCH}"),
                                 f"{make_rpm.rpm_version(version)}-1.{architecture}")
                requirements = query("--requires")
                self.assertIn("libc.so.6(", requirements)
                self.assertIn("vulkan-loader", requirements)
                self.assertNotIn(lib.name, requirements)
                self.assertNotIn(lib.name, query("--provides"))
                self.assertIn("/usr/share/licenses/elaris/LICENSE", query("--list"))
                self.assertIn("/usr/bin/elaris root:root\n", query("--qf", "[%{FILENAMES} %{FILEUSERNAME}:%{FILEGROUPNAME}\n]"))
                # This is an isolated RPM transaction, not the browser's real runtime dep closure.
                subprocess.run([*rpm, "--upgrade", "--nodeps", package], check=True)
                installed = root / "usr/bin/elaris"
                self.assertTrue(installed.is_symlink())
                self.assertEqual(subprocess.check_output([installed], text=True), "runtime ok\n")
                private = installed.resolve().parents[1]
                self.assertEqual((private / "share/Lagom/version").read_text(), version)
                subprocess.run([private / "libexec/ladybird-render"], check=True)
            subprocess.run([*rpm, "--erase", "--nodeps", "elaris"], check=True)
            self.assertFalse((root / "usr/bin/elaris").is_symlink())
            self.assertEqual(profile.read_text(), "keep_me = true\n")


if __name__ == "__main__":
    unittest.main()
