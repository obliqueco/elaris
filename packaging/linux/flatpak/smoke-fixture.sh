#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Exercise export, installation and the actual Flatpak entry point with a minimal native ELF.
set -euo pipefail

assets="$(cd -- "$(dirname -- "$0")" && pwd)"
id=org.elarisbrowser.Elaris
work="$(mktemp -d)"
cleanup() {
  rm -rf -- "$work"
}
trap cleanup EXIT

# Use a disposable per-user installation. Nothing is removed from the caller's normal Flatpak store.
export FLATPAK_USER_DIR="$work/flatpak"
prefix="$work/prefix"
install -d -- "$prefix/bin" "$prefix/lib" "$prefix/libexec" "$prefix/share/Lagom" \
  "$prefix/share/licenses" "$prefix/share/applications" \
  "$prefix/share/icons/hicolor/512x512/apps"
cat > "$work/main.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv)
{
    const char *resources = getenv("ELARIS_LADYBIRD_RESOURCE_DIR");
    if (argc != 2 || strcmp(argv[1], "flatpak-fixture") != 0
        || resources == NULL || strcmp(resources, "/app/share/Lagom") != 0
        || access("/.flatpak-info", R_OK) != 0
        || access("/app/share/Lagom/fixture", R_OK) != 0
        || access("/app/lib/fixture", R_OK) != 0
        || access("/app/libexec/ladybird-render", X_OK) != 0
        || access("/app/share/licenses/org.elarisbrowser.Elaris/LICENSE", R_OK) != 0)
        return 1;
    puts("Elaris Flatpak fixture OK");
    return 0;
}
C
cc -Wall -Wextra -Werror "$work/main.c" -o "$prefix/bin/elaris"
cp -- "$prefix/bin/elaris" "$prefix/libexec/ladybird-render"
touch -- "$prefix/lib/fixture" "$prefix/share/Lagom/fixture" "$prefix/share/licenses/fixture"
cp -- "$assets/../$id.desktop" "$prefix/share/applications/$id.desktop"
cp -- "$assets/../icons/hicolor/512x512/apps/$id.png" \
  "$prefix/share/icons/hicolor/512x512/apps/$id.png"

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y --noninteractive flathub org.freedesktop.Sdk//26.08 org.freedesktop.Platform//26.08
"$assets/build-test-bundle.sh" "$prefix" "$work/Elaris.flatpak"
flatpak install --user -y --noninteractive "$work/Elaris.flatpak"
flatpak run --user --branch=test "$id" flatpak-fixture
