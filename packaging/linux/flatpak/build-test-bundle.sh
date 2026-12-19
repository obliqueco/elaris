#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Build a local Flatpak test bundle from a trusted, already-built Linux prefix.
set -euo pipefail

if [[ $# != 2 ]]; then
  echo "Usage: $0 <linux-prefix> <output.flatpak>" >&2
  exit 2
fi

assets="$(cd -- "$(dirname -- "$0")" && pwd)"
prefix="$(realpath -e -- "$1")"
out="$(realpath -m -- "$2")"
arch="$(uname -m)"
id=org.elarisbrowser.Elaris
runtime=org.freedesktop.Platform
sdk=org.freedesktop.Sdk
runtime_version=26.08

case "$arch" in
  x86_64|aarch64) ;;
  *) echo "Unsupported Flatpak architecture: $arch" >&2; exit 1 ;;
esac

if [[ ! -d "$prefix" || "$2" != *.flatpak || -e "$2" || -L "$2" ]]; then
  echo "Expected a Linux prefix and a new .flatpak output file." >&2
  exit 1
fi

unexpected="$(find "$prefix" -mindepth 1 \( ! -type d ! -type f -o -perm /7000 \) -print -quit)"
if [[ -n "$unexpected" ]]; then
  printf 'Unexpected file or mode in Linux prefix: %s\n' "$unexpected" >&2
  exit 1
fi

for path in bin/elaris libexec/ladybird-render; do
  if [[ ! -f "$prefix/$path" || ! -x "$prefix/$path" ]]; then
    printf 'Missing executable in Linux prefix: %s\n' "$path" >&2
    exit 1
  fi
done
for path in lib share/Lagom; do
  if [[ ! -d "$prefix/$path" || -z "$(find "$prefix/$path" -type f -print -quit)" ]]; then
    printf 'Missing runtime content in Linux prefix: %s\n' "$path" >&2
    exit 1
  fi
done

python3 "$assets/../verify-architecture.py" "$arch" "$prefix"
python3 "$assets/../check-glibc-baseline.py" "$prefix" 2.39
work="$(mktemp -d -- "$(dirname -- "$out")/.elaris-flatpak.XXXXXXXX")"
trap 'rm -rf -- "$work"' EXIT

build="$work/build"
flatpak build-init --arch="$arch" "$build" "$id" "$sdk" "$runtime" "$runtime_version"
cp -a -- "$prefix/bin" "$prefix/lib" "$prefix/libexec" "$build/files/"
mkdir -p -- "$build/files/share"
cp -a -- "$prefix/share/Lagom" "$build/files/share/"
if [[ -d "$prefix/share/licenses" ]]; then
  cp -a -- "$prefix/share/licenses" "$build/files/share/"
fi
install -Dm644 -- "$prefix/share/applications/$id.desktop" "$build/files/share/applications/$id.desktop"
install -Dm644 -- "$prefix/share/icons/hicolor/512x512/apps/$id.png" \
  "$build/files/share/icons/hicolor/512x512/apps/$id.png"
install -Dm644 -- "$assets/$id.metainfo.xml" "$build/files/share/metainfo/$id.metainfo.xml"
install -Dm644 -- "$assets/../../../LICENSE" "$build/files/share/licenses/$id/LICENSE"
install -Dm644 -- "$assets/../../../THIRD_PARTY_NOTICES.md" \
  "$build/files/share/licenses/$id/THIRD_PARTY_NOTICES.md"

# The browser writes directly to Downloads today; do not grant access to the rest of the home.
flatpak build-finish --command=elaris \
  --share=network --share=ipc --socket=wayland --socket=fallback-x11 \
  --socket=pulseaudio --device=dri --filesystem=xdg-download \
  --env=ELARIS_LADYBIRD_RESOURCE_DIR=/app/share/Lagom "$build"
flatpak build-export --arch="$arch" "$work/repo" "$build" test
flatpak build-bundle --arch="$arch" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$work/Elaris.flatpak" "$id" test
ln -T -- "$work/Elaris.flatpak" "$out"
printf '%s\n' "$out"
