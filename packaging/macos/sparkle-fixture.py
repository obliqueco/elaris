#!/usr/bin/env python3
"""Prepare disposable Sparkle update bundles and a signed localhost appcast."""

import argparse
import sys
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
import base64
import os
from pathlib import Path
import plistlib
import secrets
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET

import sparkle

ROOT = Path(__file__).resolve().parents[2]
NAME = "Elaris Sparkle Fixture.app"
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.elaris_cli.version import fixture_versions

CHANNEL, INSTALLED_VERSION, UPDATE_VERSION = fixture_versions()


def run(*command, **kwargs):
    subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def prepare(destination: Path, sdk: Path, port: int, probe: bool) -> None:
    destination.mkdir(mode=0o700)
    feed = destination / "feed"
    feed.mkdir()
    prefix = f"http://localhost:{port}/"
    with tempfile.TemporaryDirectory(prefix="elaris-sparkle-key-") as keys:
        key = Path(keys) / "test-ed25519"
        with os.fdopen(os.open(key, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as file:
            file.write(base64.b64encode(secrets.token_bytes(32)))
        # Only the public half is written into the fixture. DER encodings are obtained from
        # the platform crypto provider so the ephemeral key never enters command arguments.
        seed = base64.b64decode(key.read_bytes())
        private_der = bytes.fromhex("302e020100300506032b657004220420") + seed
        public_der = subprocess.check_output(
            ["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"], input=private_der,
        )
        public = base64.b64encode(public_der[-32:]).decode("ascii")
        installed = destination / "installed" / NAME
        updated = destination / "replacement" / NAME
        for app, version in [(installed, INSTALLED_VERSION), (updated, UPDATE_VERSION)]:
            env = dict(os.environ, ELARIS_CHANNEL=CHANNEL, ELARIS_SPARKLE_SDK=str(sdk),
                       ELARIS_SPARKLE_FIXTURE_VERSION=version,
                       CARGO_TARGET_DIR=str(ROOT / "target"))
            run("cargo", "build", "--locked", "--features", "sparkle-test-feed", env=env)
            contents = app / "Contents"
            binary = contents / "MacOS/elaris"
            binary.parent.mkdir(parents=True)
            shutil.copy2(ROOT / "target/debug/elaris", binary)
            info = plistlib.loads((ROOT / "packaging/macos/Info.plist").read_bytes())
            info.update(CFBundleExecutable="elaris", CFBundleName="Elaris Sparkle Fixture")
            (contents / "Info.plist").write_bytes(plistlib.dumps(info))
            sparkle.configure(app, sdk, version, prefix + "appcast.xml", public, True)
            run("codesign", "--force", "--sign", "-", app)
            run("codesign", "--verify", "--deep", "--strict", app)
        archive = feed / f"Elaris-{UPDATE_VERSION}.zip"
        run("ditto", "-c", "-k", "--keepParent", updated, archive)
        run(sdk / "bin/generate_appcast", "--ed-key-file", key,
            "--maximum-deltas", "0", "--download-url-prefix", prefix, "-o", feed / "appcast.xml", feed)
        run(sdk / "bin/sign_update", "--ed-key-file", key, "--verify", feed / "appcast.xml")
        enclosure = ET.parse(feed / "appcast.xml").find("./channel/item/enclosure")
        signature = enclosure.attrib["{http://www.andymatuschak.org/xml-namespaces/sparkle}edSignature"]
        run(sdk / "bin/sign_update", "--ed-key-file", key, "--verify", archive, signature)
        corrupted = Path(keys) / "corrupted.zip"
        shutil.copy2(archive, corrupted)
        with corrupted.open("ab") as file:
            file.write(b"corrupted")
        result = subprocess.run(
            [sdk / "bin/sign_update", "--ed-key-file", key, "--verify", corrupted, signature],
            capture_output=True,
        )
        if result.returncode == 0:
            raise RuntimeError("Sparkle unexpectedly accepted a modified archive")
        print("Sparkle rejected the modified archive.")
        if probe:
            mismatched = Path(keys) / NAME
            shutil.copytree(installed, mismatched, symlinks=True)
            mismatched_plist = mismatched / "Contents/Info.plist"
            metadata = plistlib.loads(mismatched_plist.read_bytes())
            metadata["CFBundleShortVersionString"] = UPDATE_VERSION
            mismatched_plist.write_bytes(plistlib.dumps(metadata))
            run("codesign", "--force", "--sign", "-", mismatched)
            mismatch = subprocess.run(
                [mismatched / "Contents/MacOS/elaris", "--sparkle-fixture-probe"],
                capture_output=True, text=True, timeout=10,
            )
            if mismatch.returncode != 1 or "stopped in Unsupported" not in mismatch.stderr:
                raise RuntimeError(f"Sparkle did not reject mismatched bundle metadata: {mismatch.stderr}")
            handler = partial(SimpleHTTPRequestHandler, directory=feed)
            with ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
                worker = Thread(target=server.serve_forever, daemon=True)
                worker.start()
                try:
                    executable = installed / "Contents/MacOS/elaris"
                    backup = Path(keys) / "original.zip"
                    shutil.copy2(archive, backup)
                    with archive.open("r+b") as file:
                        first = file.read(1)
                        file.seek(0)
                        file.write(bytes([first[0] ^ 1]))
                    result = subprocess.run(
                        [executable, "--sparkle-fixture-probe"], capture_output=True,
                        text=True, timeout=50,
                    )
                    if result.returncode != 1 or "Failed(Verification)" not in result.stderr:
                        raise RuntimeError(f"Unexpected native rejection result: {result.stderr}")
                    shutil.copy2(backup, archive)
                    run(executable, "--sparkle-fixture-probe", timeout=50)
                    info = plistlib.loads((installed / "Contents/Info.plist").read_bytes())
                    if info["CFBundleShortVersionString"] != INSTALLED_VERSION:
                        raise RuntimeError("The headless probe changed the installed fixture")
                finally:
                    server.shutdown()
                    worker.join()
            print("The native driver rejected a modified update, then verified and prepared the original.")

    print(f"Serve the feed in one terminal:\n  cd {str(feed)!r} && python3 -m http.server {port} --bind 127.0.0.1")
    print(f"Open the disposable older app in a second terminal:\n  open {str(installed)!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new directory for the fixture")
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--probe", action="store_true", help="verify and prepare once without opening windows")
    args = parser.parse_args()
    prepare(args.directory.resolve(), args.sdk.resolve(), args.port, args.probe)
