"""Read the application version from the workspace package metadata."""

from __future__ import annotations

import re
import subprocess
from pathlib import Path
from typing import Optional

from ..release_channel import release_channel
from .common import ROOT


def application_version(manifest_path: Optional[Path] = None) -> str:
    """Return the version declared in `[workspace.package]`."""
    manifest = (manifest_path or ROOT / "Cargo.toml").read_text(encoding="utf-8")
    workspace = re.search(r"(?ms)^\[workspace\.package\]\s*$(.*?)(?=^\[|\Z)", manifest)
    if workspace is None:
        raise RuntimeError("Cargo.toml is missing [workspace.package]")
    version = re.search(r'^version\s*=\s*"([^\"]+)"\s*$', workspace.group(1), re.MULTILINE)
    if version is None:
        raise RuntimeError("[workspace.package] is missing version")
    return version.group(1)


def sync_workspace_lockfile() -> None:
    """Refresh Cargo's workspace package entries when the application version changes."""
    lockfile = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    package = re.search(
        r'(?ms)^\[\[package\]\]\s*name\s*=\s*"elaris"\s*version\s*=\s*"([^\"]+)"',
        lockfile,
    )
    if package is None:
        raise RuntimeError("Cargo.lock is missing the elaris package")
    if package.group(1) != application_version():
        subprocess.run(["cargo", "update", "--workspace"], cwd=ROOT, check=True)


def fixture_versions() -> tuple[str, str, str]:
    """Exercise the current version with an adjacent build on its own channel."""
    version = application_version()
    match = re.fullmatch(r"(\d+\.\d+\.)(\d+)(?:-(alpha|beta)\.([1-9]\d*))?", version)
    if not match:
        raise ValueError(f"Unsupported release version: {version}")
    base, patch, channel, ordinal = match.groups()
    prefix = f"{base}{patch}-{channel}." if channel else base
    number = int(ordinal or patch)
    first = max(1 if channel else 0, number - 1)
    return release_channel(version), f"{prefix}{first}", f"{prefix}{first + 1}"
