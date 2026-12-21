#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Layout and validation shared by the native Linux packages."""

from __future__ import annotations

import shutil
import stat
import subprocess
import sys
from pathlib import Path

ASSETS = Path(__file__).resolve().parent
ROOT = ASSETS.parents[1]
APPLICATION = "org.elarisbrowser.Elaris"


def validate_prefix(prefix: Path, arch: str) -> None:
    # The release builder creates regular files; do not follow links into the build host
    # or pass through special files or privileged modes.
    for path in prefix.rglob("*"):
        mode = path.lstat().st_mode
        if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)) or mode & 0o7000:
            raise ValueError(f"unexpected file or mode in Linux prefix: {path.relative_to(prefix)}")
    for name in ("bin/elaris", "libexec/ladybird-render"):
        path = prefix / name
        if not path.is_file() or not path.stat().st_mode & stat.S_IXUSR:
            raise ValueError(f"missing executable in Linux prefix: {name}")
    for name in ("lib", "share/Lagom", "share/icons/hicolor"):
        path = prefix / name
        if not path.is_dir() or not any(path.iterdir()):
            raise ValueError(f"missing runtime content in Linux prefix: {name}")

    for name in (
        f"share/applications/{APPLICATION}.desktop",
        f"share/icons/hicolor/512x512/apps/{APPLICATION}.png",
    ):
        if not (prefix / name).is_file():
            raise ValueError(f"missing desktop integration in Linux prefix: {name}")

    for script, args in (
        ("verify-architecture.py", (arch, prefix)),
        ("check-glibc-baseline.py", (prefix, "2.39")),
    ):
        subprocess.run([sys.executable, ASSETS / script, *args], check=True)


def stage_prefix(prefix: Path, package: Path, lib_dir: str = "lib") -> Path:
    private = package / f"usr/{lib_dir}/elaris"
    private.mkdir(parents=True)
    for directory in ("bin", "lib", "libexec", "share/Lagom", "share/licenses"):
        source = prefix / directory
        if source.exists():
            shutil.copytree(source, private / directory)

    launcher = package / "usr/bin/elaris"
    launcher.parent.mkdir()
    launcher.symlink_to(f"../{lib_dir}/elaris/bin/elaris")
    desktop = package / f"usr/share/applications/{APPLICATION}.desktop"
    desktop.parent.mkdir(parents=True)
    shutil.copy2(prefix / f"share/applications/{APPLICATION}.desktop", desktop)
    icons = prefix / "share/icons/hicolor"
    for icon in sorted(icons.glob(f"*/apps/{APPLICATION}.*")):
        if icon.suffix in (".png", ".svg"):
            destination = package / "usr/share/icons/hicolor" / icon.relative_to(icons)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(icon, destination)
    docs = package / "usr/share/doc/elaris"
    docs.mkdir(parents=True)
    shutil.copy2(ROOT / "LICENSE", docs / "copyright")
    shutil.copy2(ROOT / "THIRD_PARTY_NOTICES.md", docs / "THIRD_PARTY_NOTICES.md")

    # Package-owned content should be readable by all users and writable only by root.
    package.chmod(0o755)
    for path in package.rglob("*"):
        if not path.is_symlink():
            path.chmod(0o755 if path.is_dir() or path.stat().st_mode & 0o111 else 0o644)
    return private
