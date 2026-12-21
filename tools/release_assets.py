#!/usr/bin/env python3
"""Validate the release asset set and print only the paths intended for publication."""

import argparse
import hashlib
import re
import sys
from pathlib import Path

LINUX_ARCHES = ("x86_64", "aarch64")


def release_assets(directory: Path, version: str) -> list[Path]:
    if not re.fullmatch(r"[A-Za-z0-9._-]+", version):
        raise ValueError("Invalid release version")

    dmg = directory / "macos" / f"Elaris-{version}-macos-arm64.dmg"
    # Notarization and the DMG checksum are checked by the macOS verifier.
    files = [dmg, dmg.with_suffix(".dmg.sha256"), dmg.with_suffix(".BUILD-INFO.txt")]
    linux_packages = []
    suffixes = [".tar.gz", ".AppImage"]
    if not re.fullmatch(r"canary-\d{8}-[0-9a-f]{7}", version):
        suffixes.extend((".deb", ".rpm"))
    for arch in LINUX_ARCHES:
        stem = directory / "linux" / f"Elaris-{version}-linux-{arch}"
        files.append(stem.with_name(stem.name + ".BUILD-INFO.txt"))
        for suffix in suffixes:
            package = stem.with_name(stem.name + suffix)
            checksum = package.with_name(package.name + ".sha256")
            linux_packages.append((package, checksum))
            files.extend((package, checksum))

    for path in files:
        if path.is_symlink() or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Missing, empty, or invalid release file: {path}")

    for package, checksum in linux_packages:
        digest, separator, filename = checksum.read_text().rstrip("\n").partition("  ")
        if not separator or filename != package.name or not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise ValueError(f"Invalid checksum file: {checksum}")
        actual = hashlib.sha256()
        with package.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                actual.update(block)
        if actual.hexdigest() != digest:
            raise ValueError(f"Checksum mismatch: {package}")
    return files


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("version")
    args = parser.parse_args()
    try:
        print(*release_assets(args.directory, args.version), sep="\n")
    except (OSError, ValueError) as error:
        print(f"Release asset validation failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
