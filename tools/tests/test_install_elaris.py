# SPDX-License-Identifier: GPL-3.0-only
"""Offline regressions for the single-file Linux AppImage bootstrapper."""

import hashlib
import io
import os
from pathlib import Path
import stat
import struct
import sys
import subprocess
import tempfile
import types
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "packaging/linux/install-elaris.sh"
installer = types.ModuleType("installer")
source = SCRIPT.read_text(encoding="utf-8").split("<<'PYTHON'\n", 1)[1].rsplit("\nPYTHON\n", 1)[0]
exec(compile(source, str(SCRIPT), "exec"), installer.__dict__)


def appimage(machine=62):
    return b"\x7fELF\x02\x01\x01\x00AI\x02" + bytes(7) + struct.pack("<H", machine) + b"fixture"


def release(tag="v0.1.0-beta.2", arch="x86_64", blob=None, **overrides):
    blob = appimage() if blob is None else blob
    name = f"Elaris-{tag[1:]}-linux-{arch}.AppImage"
    return {
        "tag_name": tag, "draft": False, "immutable": True, "prerelease": tag.startswith("v0.") or "-beta." in tag,
        "assets": [
            {
                "name": name, "state": "uploaded", "size": len(blob),
                "digest": f"sha256:{hashlib.sha256(blob).hexdigest()}",
                "browser_download_url": f"{installer.DOWNLOAD}/{tag}/{name}",
            },
        ],
        **overrides,
    }


class AppImageInstallerTests(unittest.TestCase):
    def test_shell_entrypoint(self):
        result = subprocess.run(["sh", SCRIPT, "--help"], check=True, capture_output=True, text=True)
        self.assertIn("--channel {stable,beta}", result.stdout)
        result = subprocess.run(["sh", SCRIPT, "--channel", "alpha"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)

    def test_immutable_channel_and_numerical_version_selection(self):
        releases = [
            release("v0.1.0-beta.2"), release("v0.1.0-beta.10"),
            release("v0.99.0-beta.1", draft=True), release("v3.0.0-beta.1", immutable=False),
            release("v1.0.0"), release("v1.1.0"),
            release("v99.0.0-alpha.1", prerelease=True), release("v99.0.0-canary.1", prerelease=True),
        ]
        self.assertEqual(installer.select_asset(releases, "beta", "x86_64")[0], "v0.1.0-beta.10")
        self.assertEqual(installer.select_asset(releases, "stable", "x86_64")[0], "v1.1.0")

    def test_default_picks_stable_once_available(self):
        beta = release("v0.2.0-beta.3")
        stable = release("v1.0.0")
        self.assertEqual(installer.select_asset([beta], "public", "x86_64")[0], "v0.2.0-beta.3")
        self.assertEqual(installer.select_asset([beta, stable], "public", "x86_64")[0], "v1.0.0")
        with self.assertRaises(installer.InstallError):
            installer.select_asset([beta, release("v1.0.0", assets=[])], "public", "x86_64")
        with patch.object(installer, "install") as install, patch.object(sys, "argv", ["install-elaris.sh"]):
            installer.main()
            install.assert_called_once_with("public")

    def test_bare_pre_one_version_is_beta_and_sorts_after_beta_ordinals(self):
        bare = release("v0.1.0")
        old = release("v0.1.0-beta.10")
        for entries in ([bare, old], [old, bare]):
            self.assertEqual(installer.select_asset(entries, "beta", "x86_64")[0], "v0.1.0")
            self.assertEqual(installer.select_asset(entries, "public", "x86_64")[0], "v0.1.0")
        with self.assertRaises(installer.InstallError):
            installer.select_asset([bare], "stable", "x86_64")
        with self.assertRaises(installer.InstallError):
            installer.select_asset([release("v0.1.0", prerelease=False)], "public", "x86_64")

    def test_release_contract_uses_v_in_tag_but_not_in_asset_basename(self):
        # Literal published-workflow naming, independent of the installer/fixture formatter.
        name = "Elaris-0.1.0-beta.4-linux-aarch64.AppImage"
        url = "https://github.com/obliqueco/elaris/releases/download/v0.1.0-beta.4/" + name
        entry = release("v0.1.0-beta.4", assets=[{
            "name": name, "browser_download_url": url, "state": "uploaded",
            "digest": "sha256:" + "a" * 64, "size": 163840,
        }])
        self.assertEqual(installer.select_asset([entry], "beta", "aarch64"), (
            "v0.1.0-beta.4", url, "a" * 64, 163840,
        ))

    def test_requires_unique_arch_asset_on_newest_eligible_release(self):
        for releases in (
            [release("v0.1.0-beta.3", arch="aarch64"), release()],
            [release(assets=[])],
            [release(assets=release()["assets"] * 2)],
        ):
            with self.subTest(releases=releases), self.assertRaises(installer.InstallError):
                installer.select_asset(releases, "beta", "x86_64")

    def test_rejects_missing_digest_and_noncanonical_url(self):
        for field, value in (
            ("digest", None), ("size", -1), ("state", "new"),
            ("browser_download_url", "https://github.com/other/repo/file"),
        ):
            entry = release()
            entry["assets"][0][field] = value
            with self.subTest(field=field), self.assertRaises(installer.InstallError):
                installer.select_asset([entry], "beta", "x86_64")

    def test_redirect_only_allows_the_first_hop_to_github_cdn(self):
        handler = installer.AssetRedirect()
        original = installer.Request(f"{installer.DOWNLOAD}/v0.2.0/something")
        cdn = "https://release-assets.githubusercontent.com/asset?temporary_token=abc"
        self.assertEqual(handler.redirect_request(original, None, 302, "", {}, cdn).full_url, cdn)
        for source, destination in (
            (original, "http://release-assets.githubusercontent.com/asset"),
            (original, "https://release-assets.githubusercontent.com:443/asset"),
            (original, "https://release-assets.githubusercontent.com.example.org/asset"),
            (installer.Request(installer.API), cdn), (installer.Request(cdn), cdn),
        ):
            with self.subTest(url=destination), self.assertRaises(installer.InstallError):
                handler.redirect_request(source, None, 302, "", {}, destination)

    def test_catalogue_paginates_and_bounds_response(self):
        pages = [b"[" + b",".join([b"{}"] * 100) + b"]", b'[{"page":2}]']
        with patch.object(installer, "open_url", side_effect=[io.BytesIO(p) for p in pages]) as get:
            self.assertEqual(list(installer.release_pages())[-1], {"page": 2})
        self.assertTrue(get.call_args_list[-1].args[0].endswith("&page=2"))
        with (
            patch.object(installer, "METADATA_LIMIT", 4),
            patch.object(installer, "open_url", return_value=io.BytesIO(b"[{},{}]")),
            self.assertRaisesRegex(installer.InstallError, "size limit"),
        ):
            list(installer.release_pages())

    @unittest.skipUnless(os.name == "posix", "requires Linux path semantics")
    def test_rejects_symlink_and_world_writable_install_directory(self):
        with tempfile.TemporaryDirectory() as d:
            home = Path(d)
            (home / ".local").symlink_to(home)
            with self.assertRaises(installer.InstallError):
                installer.safe_install_dir(home)
            (home / ".local").unlink()
            bad = home / ".local"
            bad.mkdir()
            bad.chmod(0o777)
            with self.assertRaises(installer.InstallError):
                installer.safe_install_dir(home)

    def run_install(self, directory, real_blob, published_blob=None, arch="x86_64"):
        info = release(arch=arch, blob=real_blob if published_blob is None else published_blob)
        with (
            patch.object(installer, "check_platform", return_value=arch),
            patch.object(installer.Path, "home", return_value=directory),
            patch.object(installer, "release_pages", return_value=[info]) as releases,
            patch.object(installer, "open_url", return_value=io.BytesIO(real_blob)),
            patch("builtins.print"),
        ):
            installer.install("beta")
        self.assertTrue(releases.called)

    @unittest.skipUnless(sys.platform == "linux", "uses Linux renameat2")
    def test_installs_both_architectures_as_regular_private_files_without_overwrite(self):
        for arch, machine in [("x86_64", 62), ("aarch64", 183)]:
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as d:
                home = Path(d)
                self.run_install(home, appimage(machine), arch=arch)
                target = home / ".local/opt/elaris/Elaris.AppImage"
                self.assertEqual(target.read_bytes(), appimage(machine))
                self.assertEqual(stat.S_IMODE(target.stat().st_mode), 0o700)
                self.assertEqual(target.resolve(), target)
                self.assertEqual(target.stat().st_nlink, 1)
                with self.assertRaisesRegex(installer.InstallError, "already exists"):
                    self.run_install(home, appimage(machine) + b"replacement", arch=arch)
                self.assertEqual(target.read_bytes(), appimage(machine))
                self.assertEqual(list(target.parent.iterdir()), [target])

    def test_hash_size_and_arch_mismatches_do_not_install(self):
        good = appimage()
        fixtures = [(good + b"bad", good), (good[:-1], good), (good[:-1] + b"x", good), (appimage(183), appimage(183))]
        for body, published in fixtures:
            with self.subTest(body=body), tempfile.TemporaryDirectory() as d:
                home = Path(d)
                with self.assertRaises(installer.InstallError):
                    self.run_install(home, body, published)
                self.assertEqual(list((home / ".local/opt/elaris").iterdir()), [])

    @unittest.skipUnless(sys.platform == "linux", "uses Linux renameat2")
    def test_racing_install_cannot_overwrite(self):
        with tempfile.TemporaryDirectory() as d:
            source_file, dest = Path(d) / "source", Path(d) / "dest"
            source_file.write_bytes(b"new")
            dest.write_bytes(b"existing")
            with self.assertRaisesRegex(installer.InstallError, "Another installation"):
                installer.install_file(source_file, dest)
            self.assertEqual(dest.read_bytes(), b"existing")
            self.assertEqual(source_file.read_bytes(), b"new")


if __name__ == "__main__":
    unittest.main()
