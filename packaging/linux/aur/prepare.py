#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Generate a pinned AUR recipe from the official public release list."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re

DIRECTORY = Path(__file__).resolve().parent
RELEASE_URL = "https://github.com/elarisbrowser/elaris/releases/download"
PART = r"(?:0|[1-9][0-9]*)"
TAG = re.compile(rf"v({PART}\.{PART}\.{PART})(?:-beta\.([1-9][0-9]*))?")
SHA256 = re.compile(r"sha256:([a-f0-9]{64})")


def recipe(tag: str, pages: list, allow_initial_beta: bool) -> str:
    version = TAG.fullmatch(tag)
    if version is None:
        raise ValueError("use a public beta or stable tag")
    if not isinstance(pages, list) or not all(isinstance(page, list) for page in pages):
        raise ValueError("use the paginated GitHub release list")
    releases = [
        release
        for page in pages
        for release in page
        if isinstance(release, dict) and release.get("draft") is False
    ]
    matches = [release for release in releases if release.get("tag_name") == tag]
    if len(matches) != 1 or matches[0].get("immutable") is not True:
        raise ValueError("tag must identify one published, immutable release")
    release = matches[0]
    core, beta = version.groups()
    if release.get("prerelease") is not (beta is not None):
        raise ValueError("release prerelease flag does not match its tag")
    if beta is not None:
        has_stable = any(
            candidate.get("prerelease") is False
            and (parsed := TAG.fullmatch(str(candidate.get("tag_name"))))
            and parsed[2] is None
            for candidate in releases
        )
        if not allow_initial_beta or has_stable:
            raise ValueError("beta is allowed only before the first stable release")

    filename = f"Elaris-{tag[1:]}-linux-x86_64.tar.gz"
    url = f"{RELEASE_URL}/{tag}/{filename}"
    assets = release.get("assets")
    if not isinstance(assets, list):
        raise ValueError("release asset list is missing")
    archives = [
        asset
        for asset in assets
        if isinstance(asset, dict) and asset.get("name") == filename
    ]
    if len(archives) != 1 or archives[0].get("browser_download_url") != url:
        raise ValueError("missing exact Linux x86-64 release tarball")
    archive = archives[0]
    digest = SHA256.fullmatch(str(archive.get("digest")))
    if archive.get("state") != "uploaded" or digest is None:
        raise ValueError("release tarball must be uploaded with a SHA-256 digest")

    arch_version = f"{core}beta.{beta}" if beta is not None else core
    return (
        (DIRECTORY / "PKGBUILD.in").read_text(encoding="utf-8")
        .replace("@VERSION@", arch_version)
        .replace("@SOURCE@", url)
        .replace("@SHA256@", digest[1])
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag", help="exact published release tag")
    parser.add_argument("releases", type=Path, help="full paginated JSON release list")
    parser.add_argument("output", type=Path, help="new output directory")
    parser.add_argument("--allow-initial-beta", action="store_true")
    args = parser.parse_args()
    try:
        pages = json.loads(args.releases.read_text(encoding="utf-8"))
        content = recipe(args.tag, pages, args.allow_initial_beta)
        args.output.mkdir()
        (args.output / "PKGBUILD").write_text(content, encoding="utf-8")
    except (OSError, ValueError) as error:
        parser.exit(1, f"prepare AUR: {error}\n")


if __name__ == "__main__":
    main()
