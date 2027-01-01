# SPDX-License-Identifier: GPL-3.0-only
import hashlib
import io
import os
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from tools import ci_windows_link as link
from tools.elaris_cli import dev_artifact as artifacts


class WindowsLinkTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.output = self.root / "outputs"
        for mock in (
            patch.object(link, "ROOT", self.root),
            patch.object(link, "LIBRARY", self.root / "lib" / link.LIBRARY.name),
            patch.dict(os.environ, ImageOS="win25", ImageVersion="1", RUNNER_ARCH="X64",
                       GITHUB_OUTPUT=str(self.output), ALLOW_REUSE="true"),
        ):
            mock.start()
            self.addCleanup(mock.stop)

    def test_key_tracks_native_sources_and_runner_but_excludes_rust_edits(self) -> None:
        def git(*args: str) -> None:
            subprocess.run(["git", *args], cwd=self.root, check=True)

        def change(path: str, contents: str = "changed") -> str:
            file = self.root / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(contents)
            git("add", path)
            git("-c", "user.email=test@example.org", "-c", "user.name=Test", "commit", "--no-gpg-sign", "-qm", "fixture")
            return link.identity()

        git("init", "-q")
        git("update-index", "--add", "--cacheinfo", "160000", link.release_engine.AUDITED_PIN, "vendor/ladybird")
        key = change("Cargo.toml", '[workspace.package]\nversion = "1.0.0"')
        for path in ("src/platform/windows/mod.rs", "src/engine/runtime.rs", "Cargo.lock", "tools/elaris_cli/adopt_rune.py"):
            self.assertEqual(change(path), key, path)
        for path in ("bridge/src/bridge.cpp", "bridge/patches/native-dependencies.patch",
                     "src/platform/windows/ladybird_sessions.cpp", "src/platform/windows/ladybird_sessions.h",
                     ".github/workflows/ladybird-bridge-windows.yml", "tools/elaris_cli/cpp.py"):
            new = change(path)
            self.assertNotEqual(new, key, path)
            key = new
        self.assertNotEqual(key, change("Cargo.toml", '[workspace.package]\nversion = "1.1.0"'))
        key = link.identity()
        with patch.dict(os.environ, ImageVersion="2"):
            self.assertNotEqual(key, link.identity())
        for field in ("ImageOS", "ImageVersion", "RUNNER_ARCH"):
            with patch.dict(os.environ, {field: ""}), self.assertRaises(ValueError):
                link.identity()
        with patch.object(link.release_engine, "AUDITED_PIN", "0" * 40), self.assertRaises(ValueError):
            link.identity()

    def test_only_a_verified_successful_main_push_can_supply_the_import_library(self) -> None:
        library = b"!<arch>\nfixture"
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w") as bundle:
            bundle.writestr(link.LIBRARY.name, library)
        data = archive.getvalue()
        repo = artifacts.REPOSITORY_ID
        source = {"id": 7, "head_sha": "a" * 40, "head_branch": "main", "repository_id": repo, "head_repository_id": repo}
        run = {
            "id": 7, "head_sha": source["head_sha"], "head_branch": "main", "path": link.WORKFLOW,
            "repository": {"id": repo}, "head_repository": {"id": repo}, "event": "push",
            "status": "completed", "conclusion": "success", "run_attempt": 1,
        }
        item = {
            "id": 5, "name": "fixture", "expired": False, "size_in_bytes": len(data), "workflow_run": source,
            "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
        }

        def api(endpoint: str, *, output=None):
            if endpoint == "artifacts?name=fixture&per_page=10":
                return {"artifacts": [item]}
            if endpoint == "runs/7":
                return run
            self.assertEqual(endpoint, "artifacts/5/zip")
            assert output is not None
            output.write(data)

        with patch.object(link, "identity", return_value="fixture"), patch.object(artifacts, "_api", side_effect=api) as get:
            with patch.dict(os.environ, ALLOW_REUSE="false"):
                link.main()
                get.assert_not_called()
                self.assertEqual(self.output.read_text(), "name=fixture\n")
            for target, edit in (
                (item, {"expired": True}), (source, {"head_repository_id": 42}), (run, {"head_sha": "b" * 40}),
                (run, {"head_branch": "topic"}), (run, {"path": "wrong.yml"}), (run, {"event": "pull_request"}),
                (run, {"event": "workflow_dispatch"}), (run, {"conclusion": "failure"}), (run, {"run_attempt": 2}),
                (item, {"digest": "sha256:" + "0" * 64}), (item, {"size_in_bytes": len(data) + 1}),
            ):
                with self.subTest(edit=edit), patch.dict(target, edit):
                    link.main()
                    self.assertFalse(link.LIBRARY.exists())
                    self.assertNotIn("hit=true", self.output.read_text())
            link.main()
            self.assertIn("hit=true", self.output.read_text())
            self.assertEqual(link.LIBRARY.read_bytes(), library)

    def test_corrupt_wrong_or_missing_bundles_fall_back_without_installing(self) -> None:
        with patch.object(link, "identity", return_value="fixture"):
            with patch.object(artifacts, "_api", side_effect=subprocess.TimeoutExpired("gh", 15)):
                link.main()
            with patch.object(artifacts, "_api", return_value={"artifacts": []}):
                link.main()
            for entries in ({"../other": b"bad"}, {link.LIBRARY.name: b"bad"},
                            {link.LIBRARY.name: b"!<arch>\nfixture", "unwanted.dll": b"bad"}, {}):
                def download(_, path: Path, files=entries) -> None:
                    if not files:
                        path.write_bytes(b"corrupt")
                        return
                    with zipfile.ZipFile(path, "w") as archive:
                        for name, data in files.items():
                            archive.writestr(name, data)

                with patch.object(artifacts, "candidates", return_value=[({"size_in_bytes": 24}, {"event": "push"}, {"1"})]), \
                     patch.object(artifacts, "download", side_effect=download):
                    link.main()
                    self.assertFalse(link.LIBRARY.exists())
            self.assertNotIn("hit=true", self.output.read_text())
