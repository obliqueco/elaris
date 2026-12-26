#!/usr/bin/env python3
"""Validate a signed Sparkle feed and place it in a GitHub Pages site tree."""

import argparse
import base64
import hashlib
import json
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit
from xml.etree import ElementTree

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
from elaris_cli.release_channel import release_channel as classify_release

NS = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
PRODUCTION_ID = "org.elarisbrowser.Elaris"
LIMIT = 1024 * 1024
VERSION = re.compile(r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-(?:alpha|beta)\.[1-9]\d*)?")
NAME = re.compile(r"Elaris-(.+)-macos-arm64\.dmg")


def feed_entry(source, *, previous=False):
    if source.stat().st_size > LIMIT:
        raise ValueError("Oversized appcast")
    channels = ElementTree.parse(source).findall("./channel")
    if len(channels) != 1:
        raise ValueError("Expected exactly one Sparkle channel")
    identifiers = [node.text for node in channels[0].findall(NS + "bundleIdentifier")]
    if identifiers != [PRODUCTION_ID] and not (previous and not identifiers):
        raise ValueError("Expected the Elaris bundle identifier in the signed appcast")
    items = channels[0].findall("item")
    if len(items) != 1:
        raise ValueError("Expected exactly one item in the generated appcast")
    item = items[0]
    build = item.findtext(NS + "version")
    version = item.findtext(NS + "shortVersionString")
    enclosure = item.find("enclosure")
    if (
        not build or not re.fullmatch(r"\d+(?:\.\d+){2}", build)
        or not version or not VERSION.fullmatch(version) or enclosure is None
    ):
        raise ValueError("Invalid Sparkle build version, release version, or enclosure")
    return tuple(map(int, build.split("."))), version, enclosure.attrib


def validate_dmg_bundle(dmg, version, build, feed_url, public_key):
    with tempfile.TemporaryDirectory(prefix="elaris-dmg-check-") as directory:
        mount = Path(directory) / "mount"
        mount.mkdir()
        subprocess.run([
            "hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
            "-mountpoint", mount, dmg,
        ], check=True, stdout=subprocess.DEVNULL)
        try:
            app = mount / "Elaris.app"
            subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
            info_path = app / "Contents/Info.plist"
            with info_path.open("rb") as file:
                info = plistlib.load(file)
            if (
                info.get("CFBundleIdentifier") != PRODUCTION_ID
                or info.get("CFBundleShortVersionString") != version
                or info.get("CFBundleVersion") != ".".join(map(str, build))
                or info.get("ElarisVersion") != version
                or info.get("SUFeedURL") != feed_url
                or info.get("SUPublicEDKey") != public_key
                or info.get("SUVerifyUpdateBeforeExtraction") is not True
                or info.get("SURequireSignedFeed") is not True
                or info.get("SURequireFeedBundleIdentifier") is not True
                or info.get("SUAllowsPackageUpdates") is not False
                or info.get("SUSignedFeedFailureExpirationInterval") != 0
            ):
                raise ValueError("DMG bundle metadata differs from the signed update feed")
        finally:
            subprocess.run(["hdiutil", "detach", "-quiet", mount], check=True)


def verify_release_asset(tag, name, expected_digest, expected_size, repository):
    release = json.loads(subprocess.check_output([
        "gh", "api", f"repos/{repository}/releases/tags/{tag}"
    ], text=True))
    if release.get("draft") or not release.get("immutable"):
        raise ValueError("The target must be in a published immutable GitHub Release")
    asset = next((item for item in release.get("assets", []) if item.get("name") == name), None)
    if not asset or asset.get("digest") != expected_digest or asset.get("size") != expected_size:
        raise ValueError("GitHub Release asset digest or size differs from the signed appcast")


def validate_public_url(value):
    parsed = urlsplit(value)
    if (
        parsed.scheme != "https" or parsed.netloc != "obliqueco.github.io"
        or parsed.username or parsed.password or parsed.query or parsed.fragment
    ):
        raise ValueError("Expected the stable HTTPS Elaris GitHub Pages appcast URL")


def public_key_for_private_key(path):
    try:
        from cryptography.hazmat.primitives import serialization
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

        seed = base64.b64decode(path.read_text(encoding="ascii").strip(), validate=True)
        if len(seed) != 32:
            raise ValueError("Expected a 32-byte Sparkle Ed25519 private seed")
        public_key = Ed25519PrivateKey.from_private_bytes(seed).public_key()
        return base64.b64encode(public_key.public_bytes(
            serialization.Encoding.Raw, serialization.PublicFormat.Raw
        )).decode("ascii")
    except (ImportError, OSError, UnicodeError, ValueError) as error:
        raise ValueError("Unable to derive the Sparkle signing key's public half") from error


def reject_update_symlinks(site):
    updates = site / "updates"
    if updates.is_symlink() or (updates.exists() and any(path.is_symlink() for path in updates.rglob("*"))):
        raise ValueError("The Pages update tree cannot contain symlinks")


def publish(site, feed, dmg, sdk, key, public_key, feed_url, bundle_public_key, bundle_feed_url,
            channel, repository):
    reject_update_symlinks(site)
    if len(base64.b64decode(public_key, validate=True)) != 32:
        raise ValueError("Expected the configured 32-byte Sparkle public key")
    if public_key_for_private_key(key) != public_key:
        raise ValueError("Sparkle signing key does not match the configured public key")
    verifier = sdk / "bin/sign_update"

    def verify(path, signature=None):
        argv = [verifier, "--ed-key-file", key, "--verify", path]
        if signature is not None:
            argv.append(signature)
        subprocess.run(argv, check=True)

    verify(feed)
    build, version, enclosure = feed_entry(feed)
    match = NAME.fullmatch(enclosure.get("url", "").rsplit("/", 1)[-1])
    if not match or match[1] != version or not VERSION.fullmatch(version):
        raise ValueError("Appcast and DMG release versions differ")
    release_channel = classify_release(version)
    if channel == "stable" and release_channel != "stable":
        raise ValueError("Stable feed cannot contain a prerelease")
    if channel == "beta" and release_channel == "alpha":
        raise ValueError("Beta feed cannot contain an alpha release")

    if not dmg.is_file() or dmg.name != f"Elaris-{version}-macos-arm64.dmg":
        raise ValueError("The exact versioned macOS DMG is required")
    if repository != "obliqueco/elaris":
        raise ValueError("Unexpected GitHub Release repository")
    expected_feed_url = (
        f"https://obliqueco.github.io/elaris/updates/macos/arm64/{channel}/appcast.xml"
    )
    if feed_url != expected_feed_url:
        raise ValueError("Unexpected Sparkle feed URL")
    validate_public_url(feed_url)
    expected_url = f"https://github.com/{repository}/releases/download/v{version}/{dmg.name}"
    if enclosure.get("url") != expected_url or int(enclosure.get("length", "0")) != dmg.stat().st_size:
        raise ValueError("Unexpected enclosure URL or length")
    verify(dmg, enclosure[NS + "edSignature"])
    if bundle_feed_url != (
        f"https://obliqueco.github.io/elaris/updates/macos/arm64/{release_channel}/appcast.xml"
    ):
        raise ValueError("DMG embeds an unexpected release-channel feed")
    if len(base64.b64decode(bundle_public_key, validate=True)) != 32:
        raise ValueError("Expected the DMG's configured 32-byte Sparkle public key")
    validate_dmg_bundle(dmg, version, build, bundle_feed_url, bundle_public_key)
    subprocess.run(["xcrun", "stapler", "validate", dmg], check=True)
    subprocess.run([
        "spctl", "--assess", "--type", "open", "--context", "context:primary-signature", dmg
    ], check=True)
    hasher = hashlib.sha256()
    with dmg.open("rb") as file:
        for block in iter(lambda: file.read(1024 * 1024), b""):
            hasher.update(block)
    digest = hasher.hexdigest()
    verify_release_asset(
        f"v{version}", dmg.name, f"sha256:{digest}", dmg.stat().st_size, repository
    )

    destination = site / "updates/macos/arm64" / channel / "appcast.xml"
    if destination.exists():
        verify(destination)
        old_build, old_version, _ = feed_entry(destination, previous=True)
        if build <= old_build:
            raise ValueError(f"Refusing to replace appcast {old_version} with {version}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary = destination.with_name(".appcast.xml.tmp")
    temporary.write_bytes(feed.read_bytes())
    temporary.replace(destination)
    (site / ".nojekyll").touch(exist_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--feed", required=True, type=Path)
    parser.add_argument("--dmg", required=True, type=Path)
    parser.add_argument("--sdk", required=True, type=Path)
    parser.add_argument("--key", required=True, type=Path)
    parser.add_argument("--public-key", required=True)
    parser.add_argument("--feed-url", required=True)
    parser.add_argument("--bundle-public-key", required=True)
    parser.add_argument("--bundle-feed-url", required=True)
    parser.add_argument("--channel", choices=["beta", "stable"], required=True)
    parser.add_argument("--site", required=True, type=Path)
    parser.add_argument("--repository", default="obliqueco/elaris")
    args = parser.parse_args()
    publish(
        args.site, args.feed, args.dmg, args.sdk, args.key, args.public_key,
        args.feed_url, args.bundle_public_key, args.bundle_feed_url,
        args.channel, args.repository,
    )
    print(f"Verified and staged the {args.channel} Sparkle appcast for {args.feed_url}")


if __name__ == "__main__":
    main()
