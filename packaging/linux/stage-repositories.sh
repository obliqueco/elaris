#!/usr/bin/env bash
set -euo pipefail

version=$2
key=$3
site=$(realpath -m "$4")
channel=$(python3 tools/elaris_cli/release_channel.py --public "$version")
[[ "$key" =~ ^[0-9A-F]{40}$ ]]
cd "$1"
GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'rm -rf "$GNUPGHOME"' EXIT
gpg --batch --import elaris.asc
gpg --batch --export "$key" > "$GNUPGHOME/trusted.gpg"
test -s "$GNUPGHOME/trusted.gpg"
gpgv --keyring "$GNUPGHOME/trusted.gpg" InRelease
grep -Fxq " $(sha256sum Packages.gz | cut -d' ' -f1) $(stat -c %s Packages.gz) Packages.gz" \
  <(tr -s ' ' < InRelease)
for arch in x86_64 aarch64; do
  gzip -dc Packages.gz | grep -Fx "Filename: ./Elaris-$version-linux-$arch.deb"
done
python3 - <<'PY'
import re
import tarfile
with tarfile.open("elaris-repodata.tar.gz") as archive:
    for entry in archive:
        if entry.isdir() and entry.name == "repodata":
            continue
        if not entry.isfile() or not re.fullmatch(r"repodata/[a-zA-Z0-9][a-zA-Z0-9._-]*", entry.name):
            raise SystemExit("Unexpected RPM repository entry")
        archive.extract(entry, filter="data")
PY
gpgv --keyring "$GNUPGHOME/trusted.gpg" repodata/repomd.xml.asc repodata/repomd.xml
python3 - <<'PY'
import hashlib
import pathlib
import xml.etree.ElementTree as ET
for item in ET.parse("repodata/repomd.xml").findall("{*}data"):
    path = pathlib.Path(item.find("{*}location").attrib["href"])
    checksum = item.find("{*}checksum")
    if path.parent != pathlib.Path("repodata") or hashlib.sha256(path.read_bytes()).hexdigest() != checksum.text:
        raise SystemExit("Invalid RPM metadata")
PY
channels=(beta)
if [[ "$channel" == stable ]]; then channels+=(stable); fi
mkdir -p "$site"
gpg --batch --armor --export "$key" > "$site/elaris.asc"
for feed in "${channels[@]}"; do
  dest="$site/$feed"
  if [[ -f "$dest/version" ]]; then
    previous=$(cat "$dest/version")
    dpkg --compare-versions "${version/-/\~}" ge "${previous/-/\~}"
  fi
  mkdir -p "$dest"
  rm -rf "$dest/repodata"
  cp -R repodata "$dest/"
  printf 'https://github.com/obliqueco/elaris/releases/download/v%s/\n' "$version" > "$dest/apt.txt"
  printf '%s\n' "$version" > "$dest/version"
done
