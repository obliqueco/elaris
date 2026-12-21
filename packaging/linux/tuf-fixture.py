#!/usr/bin/env python3
"""Generate a local TUF test repository using disposable, separate role keys."""

import argparse
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path
import os
import platform
import subprocess
import tempfile
import re
import shutil

from securesystemslib.signer import CryptoSigner
from tuf.api.metadata import MetaFile, Metadata, Root, Snapshot, TargetFile, Targets, Timestamp

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.elaris_cli.release_channel import release_channel
from tools.elaris_cli.version import fixture_versions

CHANNEL, INSTALLED_VERSION, UPDATE_VERSION = fixture_versions()
NAME = re.compile(r"Elaris-(?P<version>\d+\.\d+\.\d+(?:-(?:alpha|beta)\.\d+)?)-linux-(?P<arch>x86_64|aarch64)\.AppImage")


def trust():
    now = datetime.now(timezone.utc)
    keys = {role: CryptoSigner.generate_ed25519() for role in ("root", "targets", "snapshot", "timestamp")}
    root = Root(expires=now + timedelta(days=30), consistent_snapshot=True)
    for role, signer in keys.items():
        root.add_key(signer.public_key, role)
    wrapper = Metadata(root)
    wrapper.sign(keys["root"])
    return keys, wrapper.to_bytes()


def prepare(destination: Path, artifact: Path, signing=None) -> None:
    match = NAME.fullmatch(artifact.name)
    if not match:
        raise ValueError("Expected a versioned Elaris Linux AppImage")
    version, arch = match["version"], match["arch"]
    channel = release_channel(version)
    with artifact.open("rb") as file:
        header = file.read(20)
    if (not header.startswith(b"\x7fELF\x02\x01\x01") or header[8:11] != b"AI\x02"
            or int.from_bytes(header[18:20], "little") != {"x86_64": 62, "aarch64": 183}[arch]):
        raise ValueError("AppImage header does not match its filename")

    destination.mkdir(mode=0o700)
    metadata = destination / "metadata"
    metadata.mkdir()
    targets = destination / "targets"
    targets.mkdir()
    now = datetime.now(timezone.utc)
    keys, root_bytes = signing if signing is not None else trust()

    def signed(value, role):
        wrapper = Metadata(value)
        wrapper.sign(keys[role])
        return wrapper.to_bytes()

    (destination / "trusted-root.json").write_bytes(root_bytes)
    (metadata / "1.root.json").write_bytes(root_bytes)
    target = TargetFile.from_file(artifact.name, str(artifact), ["sha256"])
    target.unrecognized_fields["custom"] = {
        "version": version, "channel": channel, "architecture": arch, "platform": "linux",
    }
    target_bytes = signed(Targets(expires=now + timedelta(days=7), targets={artifact.name: target}), "targets")
    # Production repositories use TUF consistent snapshots: delegated metadata
    # is addressed by its signed version, while timestamp.json remains stable.
    (metadata / "1.targets.json").write_bytes(target_bytes)
    snapshot = Snapshot(expires=now + timedelta(days=7), meta={"targets.json": MetaFile.from_data(1, target_bytes, ["sha256"])})
    snapshot_bytes = signed(snapshot, "snapshot")
    (metadata / "1.snapshot.json").write_bytes(snapshot_bytes)
    snapshot_meta = MetaFile.from_data(1, snapshot_bytes, ["sha256"])
    for directory, version, expires in [
        (metadata, 2, now + timedelta(days=1)),
        (destination / "expired-timestamp", 3, now - timedelta(days=1)),
        (destination / "replayed-timestamp", 1, now + timedelta(days=1)),
    ]:
        directory.mkdir(exist_ok=True)
        timestamp = Timestamp(version=version, expires=expires, snapshot_meta=snapshot_meta)
        (directory / "timestamp.json").write_bytes(signed(timestamp, "timestamp"))
    unrelated = Metadata(Root(expires=now + timedelta(days=30)))
    unrelated_key = CryptoSigner.generate_ed25519()
    unrelated.signed.add_key(unrelated_key.public_key, "root")
    unrelated.sign(unrelated_key)
    (destination / "unrelated-root.json").write_bytes(unrelated.to_bytes())
    for stored in target.get_prefixed_paths():
        shutil.copyfile(artifact, targets / stored)
    corrupt = destination / "corrupt.AppImage"
    shutil.copyfile(artifact, corrupt)
    with corrupt.open("r+b") as file:
        first = file.read(1)
        file.seek(0)
        file.write(bytes([first[0] ^ 1]))


def build_fixture(destination: Path, prefix: Path, appimagetool: Path, port: int) -> None:
    arch = platform.machine()
    if platform.system() != "Linux" or arch not in {"x86_64", "aarch64"}:
        raise ValueError("The genuine AppImage fixture requires x86_64 or ARM64 Linux")
    destination.mkdir(mode=0o700)
    installed = destination / "installed"
    installed.mkdir()
    source = Path(__file__).resolve().parents[2]
    signing = trust()
    root = destination / "trusted-root.json"
    root.write_bytes(signing[1])
    with tempfile.TemporaryDirectory(prefix="elaris-appimage-fixture-") as work:
        prefix_copy = Path(work) / "prefix"
        shutil.copytree(prefix, prefix_copy, symlinks=True)
        for version, directory in [(INSTALLED_VERSION, installed), (UPDATE_VERSION, destination)]:
            env = dict(
                os.environ, ELARIS_CHANNEL=CHANNEL, ELARIS_LINUX_FIXTURE_VERSION=version,
                ELARIS_LINUX_TUF_ROOT=str(root),
                ELARIS_LINUX_TUF_REPOSITORY=f"http://127.0.0.1:{port}/",
                CARGO_TARGET_DIR=str(source / "target"),
            )
            subprocess.run(["cargo", "build", "--locked", "--features", "linux-updates-test-feed"],
                           cwd=source, env=env, check=True)
            binary = prefix_copy / "bin/elaris"
            if binary.is_symlink():
                binary.unlink()
            shutil.copy2(source / "target/debug/elaris", binary)
            output = directory / f"Elaris-{version}-linux-{arch}.AppImage"
            subprocess.run(["bash", source / "packaging/linux/make-appimage.sh",
                            prefix_copy, output, appimagetool], check=True)
    prepare(destination / "repository", output, signing)
    print(f"python3 -m http.server {port} --bind 127.0.0.1 --directory '{destination / 'repository'}'")
    executable = installed / f"Elaris-{INSTALLED_VERSION}-linux-{arch}.AppImage"
    print(f"ELARIS_DATA_DIR='{destination / 'profile'}' '{executable}'")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new directory for the test repository")
    parser.add_argument("artifact", nargs="?", type=Path, help="existing Type 2 AppImage update target")
    parser.add_argument("--prefix", type=Path, help="existing Elaris Linux prefix for a genuine two-version fixture")
    parser.add_argument("--appimagetool", type=Path)
    parser.add_argument("--port", type=int, default=18765)
    args = parser.parse_args()
    if args.prefix and args.appimagetool and args.artifact is None:
        build_fixture(args.directory.resolve(), args.prefix.resolve(), args.appimagetool.resolve(), args.port)
    elif args.artifact and args.prefix is None and args.appimagetool is None:
        prepare(args.directory, args.artifact)
    else:
        parser.error("supply either an existing AppImage or both --prefix and --appimagetool")
