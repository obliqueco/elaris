#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Download this file before running it. Python is used for strict JSON/HTTPS parsing.
if ! command -v python3 >/dev/null 2>&1; then
    printf '%s\n' 'Elaris installer needs Python 3.' >&2
    exit 1
fi

exec python3 -I - "$@" <<'PYTHON'
import argparse
import ctypes
import errno
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import stat
import struct
import sys
import tempfile
from urllib.error import URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

REPOSITORY = "obliqueco/elaris"
API = f"https://api.github.com/repos/{REPOSITORY}/releases"
DOWNLOAD = f"https://github.com/{REPOSITORY}/releases/download"
ASSET_HOST = "release-assets.githubusercontent.com"
TAG = re.compile(r"v(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})(?:-beta\.([1-9][0-9]{0,8}))?")
DIGEST = re.compile(r"sha256:[0-9a-f]{64}")
MACHINE = {"x86_64": 62, "aarch64": 183}
METADATA_LIMIT = 8 * 1024 * 1024
ASSET_LIMIT = 2 * 1024 * 1024 * 1024


class InstallError(Exception):
    pass


class AssetRedirect(HTTPRedirectHandler):
    """Accept one HTTPS hop to GitHub's asset CDN, and no API redirects."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        old, new = urlsplit(req.full_url), urlsplit(newurl)
        if not (
            old.netloc == "github.com"
            and new.scheme == "https"
            and new.netloc == ASSET_HOST
            and not new.fragment
        ):
            raise InstallError("Unexpected redirect from GitHub.")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def open_url(url, metadata=False):
    headers = {"User-Agent": "Elaris-Linux-installer/1"}
    if metadata:
        headers["Accept"] = "application/vnd.github+json"
    return build_opener(AssetRedirect()).open(Request(url, headers=headers), timeout=60)


def release_pages():
    for page in range(1, 11):
        with open_url(f"{API}?per_page=100&page={page}", metadata=True) as response:
            payload = response.read(METADATA_LIMIT + 1)
        if len(payload) > METADATA_LIMIT:
            raise InstallError("GitHub release metadata exceeds the size limit.")
        releases = json.loads(payload)
        if not isinstance(releases, list) or len(releases) > 100:
            raise InstallError("Unexpected GitHub release metadata.")
        yield from releases
        if len(releases) < 100:
            return
    raise InstallError("GitHub release catalogue exceeds the page limit.")


def select_asset(releases, channel, arch):
    candidates = []
    for release in releases:
        if not isinstance(release, dict):
            raise InstallError("Unexpected release record.")
        if release.get("draft") is not False or release.get("immutable") is not True:
            continue
        tag = release.get("tag_name")
        match = TAG.fullmatch(tag) if isinstance(tag, str) else None
        if not match:
            continue
        major, minor, patch, ordinal = match.groups()
        beta = major == "0" or ordinal is not None
        if release.get("prerelease") is not beta:
            continue
        if channel != "public" and channel != ("beta" if beta else "stable"):
            continue
        # For the same numeric core, a bare version sorts after any beta.N.
        key = (not beta, int(major), int(minor), int(patch), ordinal is None, int(ordinal or 0))
        candidates.append((key, tag, release))
    if not candidates:
        label = "" if channel == "public" else f" {channel}"
        raise InstallError(f"No public immutable Elaris{label} release is available.")
    # Stable always wins for a fresh install once any stable release exists.
    _, tag, release = max(candidates, key=lambda row: row[0])
    assets = release.get("assets")
    if not isinstance(assets, list):
        raise InstallError(f"{tag} has no release asset list.")
    # The Git tag has a leading v; the release workflow's asset name does not.
    filename = f"Elaris-{tag[1:]}-linux-{arch}.AppImage"
    url = f"{DOWNLOAD}/{tag}/{filename}"
    matches = [asset for asset in assets if isinstance(asset, dict) and asset.get("name") == filename]
    if len(matches) != 1:
        raise InstallError(f"{tag} has no unique {arch} AppImage.")
    asset = matches[0]
    digest, size = asset.get("digest"), asset.get("size")
    if (
        asset.get("state") != "uploaded"
        or asset.get("browser_download_url") != url
        or not isinstance(digest, str)
        or not DIGEST.fullmatch(digest)
        or type(size) is not int
        or not 20 <= size <= ASSET_LIMIT
    ):
        raise InstallError(f"{tag} has incomplete or invalid {arch} AppImage metadata.")
    return tag, url, digest[len("sha256:"):], size


def check_platform():
    if sys.platform != "linux" or os.geteuid() == 0:
        raise InstallError("Run this installer as a regular user on Linux, without sudo.")
    arch = platform.machine()
    if arch not in MACHINE or struct.calcsize("P") != 8:
        raise InstallError("Elaris supports only 64-bit x86-64 and ARM64 Linux.")
    try:
        glibc = os.confstr("CS_GNU_LIBC_VERSION")
    except (OSError, ValueError):
        glibc = None
    version = re.fullmatch(r"glibc ([0-9]+)\.([0-9]+)", glibc or "")
    if not version or tuple(map(int, version.groups())) < (2, 39):
        raise InstallError("Elaris needs glibc 2.39 or newer.")
    try:
        has_fuse = stat.S_ISCHR(os.stat("/dev/fuse").st_mode) and os.access(
            "/dev/fuse", os.R_OK | os.W_OK
        )
    except OSError:
        has_fuse = False
    if not has_fuse:
        raise InstallError("Enable access to /dev/fuse; AppImage extraction mode cannot auto-update.")
    return arch


def safe_install_dir(home):
    home = home.resolve(strict=True)
    directory = home
    for component in ("", ".local", "opt", "elaris"):
        if component:
            directory /= component
            directory.mkdir(mode=0o700, exist_ok=True)
        metadata = directory.lstat()
        if (
            not stat.S_ISDIR(metadata.st_mode)
            or metadata.st_uid != os.geteuid()
            or metadata.st_mode & 0o7022
            or metadata.st_mode & 0o300 != 0o300
        ):
            raise InstallError(f"Install path is not a safe user-owned directory: {directory}")
    return directory


def download(url, path, digest, size, arch):
    hashed = hashlib.sha256()
    written = 0
    with open_url(url) as response, path.open("xb") as output:
        while chunk := response.read(1024 * 1024):
            written += len(chunk)
            if written > size:
                raise InstallError("AppImage length exceeds GitHub's release metadata.")
            output.write(chunk)
            hashed.update(chunk)
        if written != size or hashed.hexdigest() != digest:
            raise InstallError("AppImage length or SHA-256 does not match GitHub's release metadata.")
        output.flush()
        os.fsync(output.fileno())
    with path.open("rb") as image:
        header = image.read(20)
    if (
        header[:7] != b"\x7fELF\x02\x01\x01"
        or header[8:11] != b"AI\x02"
        or struct.unpack_from("<H", header, 18)[0] != MACHINE[arch]
    ):
        raise InstallError("Downloaded file is not a Type 2 AppImage for this architecture.")
    path.chmod(0o700)


def install_file(image, target):
    # Same-filesystem atomic rename, refusing to overwrite even if another install races.
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
    rename.restype = ctypes.c_int
    at_fdcwd, rename_noreplace = -100, 1
    if rename(at_fdcwd, os.fsencode(image), at_fdcwd, os.fsencode(target), rename_noreplace) != 0:
        error = ctypes.get_errno()
        if error == errno.EEXIST:
            raise InstallError("Another installation already created the AppImage.")
        raise OSError(error, os.strerror(error), target)


def install(channel):
    arch = check_platform()
    directory = safe_install_dir(Path.home())
    target = directory / "Elaris.AppImage"
    if os.path.lexists(target):
        raise InstallError(f"{target} already exists. Use Elaris's in-app updater; this installer will not replace it.")
    tag, url, digest, size = select_asset(release_pages(), channel, arch)
    with tempfile.TemporaryDirectory(prefix=".install-", dir=directory) as staging:
        image = Path(staging) / "download.AppImage"
        download(url, image, digest, size, arch)
        install_file(image, target)
    print(f"Elaris {tag} installed. Launch: {target}")


def main():
    parser = argparse.ArgumentParser(prog="install-elaris.sh", description="Install the official Elaris AppImage.")
    parser.add_argument("--channel", choices=("stable", "beta"),
                        help="override the default: stable if available, otherwise public beta")
    args = parser.parse_args()
    try:
        install(args.channel or "public")
    except URLError:
        parser.exit(1, "Elaris: Could not download from GitHub. Check connectivity or API limits.\n")
    except (InstallError, OSError, ValueError) as error:
        parser.exit(1, f"Elaris: {error}\n")


if __name__ == "__main__":
    main()
PYTHON
