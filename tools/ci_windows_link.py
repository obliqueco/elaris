# SPDX-License-Identifier: GPL-3.0-only
"""Reuse the Windows import library for link checks. No cached code is launched."""

from __future__ import annotations

import hashlib
import os
import subprocess
import tempfile
import zipfile
from pathlib import Path

from tools.elaris_cli import dev_artifact, dev_engine, release_engine
from tools.elaris_cli.common import CPP_BUILD_DIR, ROOT
from tools.elaris_cli.version import application_version

WORKFLOW = ".github/workflows/ci.yml"
LIBRARY = CPP_BUILD_DIR / "lib/elaris_ladybird.lib"
MAX_LIBRARY = 16 * 1024 * 1024
INPUTS = (
    "vendor/ladybird", ".gitmodules", "bridge", "src/platform/windows", ".cargo", "rust-toolchain.toml",
    "tools/elaris_cli", "tools/cli.py", "tools/ci_windows_link.py", "elaris", ".github/fetch-engine.sh",
    WORKFLOW, ".github/workflows/ladybird-bridge-windows.yml",
)


def identity() -> str:
    # The runner image supplies VS and the SDK. The workflow pins LLVM. The import library
    # describes DLL exports only, so it contains neither CPU-specific code nor the live HSTS list.
    image = [os.environ.get(field) for field in ("ImageOS", "ImageVersion", "RUNNER_ARCH")]
    if not all(image) or image[-1] != "X64":
        raise ValueError("unknown Windows toolchain")
    tree = subprocess.check_output(["git", "ls-tree", "-rz", "HEAD", "--", *INPUTS], cwd=ROOT).split(b"\0")
    if f"160000 commit {release_engine.AUDITED_PIN}\tvendor/ladybird".encode() not in tree:
        raise ValueError("unaudited Ladybird pin")
    digest = hashlib.sha256(release_engine._json([image, application_version(ROOT / "Cargo.toml")]))
    for entry in tree:
        path = entry.partition(b"\t")[2]
        if path == b"tools/elaris_cli/adopt_rune.py" or (path.startswith(b"src/platform/windows/") and path.endswith(b".rs")):
            continue
        digest.update(entry + b"\0")
    return f"windows-link-{digest.hexdigest()}"


def restore(name: str) -> bool:
    for artifact, run, _ in dev_artifact.candidates(name, WORKFLOW, target=None):
        if run["event"] != "push" or artifact["size_in_bytes"] > MAX_LIBRARY:
            continue
        LIBRARY.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=LIBRARY.parent) as directory:
            path = Path(directory) / "link.zip"
            dev_artifact.download(artifact, path)
            with zipfile.ZipFile(path) as archive:
                if archive.namelist() != [LIBRARY.name] or archive.getinfo(LIBRARY.name).file_size > MAX_LIBRARY:
                    raise ValueError("unexpected Windows link archive")
                data = archive.read(LIBRARY.name)
            if not data.startswith(b"!<arch>\n"):
                raise ValueError("invalid Windows import library")
            staged = Path(directory) / LIBRARY.name
            staged.write_bytes(data)
            staged.replace(LIBRARY)
            print(f"Using the Windows import library from main run {run['id']}.")
            return True
    return False


def main() -> None:
    try:
        name = identity()
        with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
            print(f"name={name}", file=output)
            if os.environ.get("ALLOW_REUSE") == "true" and restore(name):
                print("hit=true", file=output)
                return
    except dev_engine.MISS as error:
        print(f"Windows import library unavailable ({type(error).__name__}).")
    print("Building Ladybird from source.")


if __name__ == "__main__":
    main()
