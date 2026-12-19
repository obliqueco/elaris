#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Run as a normal user with Arch's base-devel installed.
set -euo pipefail
source_dir=$(cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

[[ $(vercmp 0.1.0beta.1-1 0.1.0beta.10-1) == -1 ]]
[[ $(vercmp 0.1.0beta.10-1 0.1.0-1) == -1 ]]
export PYTHONDONTWRITEBYTECODE=1
python3 "$source_dir/test_prepare.py"

app=org.elarisbrowser.Elaris
prefix="$work/Elaris"
mkdir -p "$prefix"/{bin,lib,libexec,share/Lagom,share/applications,share/icons/hicolor/512x512/apps}
printf '#!/bin/sh\nprintf "Elaris fixture\\n"\n' > "$prefix/bin/elaris"
cp "$prefix/bin/elaris" "$prefix/libexec/ladybird-render"
chmod 755 "$prefix/bin/elaris" "$prefix/libexec/ladybird-render"
printf 'fixture data\n' > "$prefix/share/Lagom/fixture"
printf 'fixture icon\n' > "$prefix/share/icons/hicolor/512x512/apps/$app.png"
printf '[Desktop Entry]\nName=Elaris\nType=Application\nExec=elaris %%U\nIcon=%s\n' "$app" \
    > "$prefix/share/applications/$app.desktop"

tag=v0.1.0-beta.10
filename=Elaris-0.1.0-beta.10-linux-x86_64.tar.gz
tar -czf "$work/$filename" -C "$work" Elaris
digest=$(sha256sum "$work/$filename" | cut -d ' ' -f 1)
cat > "$work/releases.json" <<EOF
[[{"tag_name":"$tag","draft":false,"prerelease":true,"immutable":true,"assets":[
{"name":"$filename","state":"uploaded","digest":"sha256:$digest",
"browser_download_url":"https://github.com/elarisbrowser/elaris/releases/download/$tag/$filename"}
]}]]
EOF
python3 "$source_dir/prepare.py" "$tag" "$work/releases.json" "$work/output" --allow-initial-beta
cd "$work/output"
cp "$work/$filename" .
makepkg --printsrcinfo > .SRCINFO
grep -Fq 'pkgver = 0.1.0beta.10' .SRCINFO
grep -Fq "sha256sums_x86_64 = $digest" .SRCINFO
makepkg --verifysource

# The asset is synthetic; its dependencies are deliberately not installed.
# Check the package produced by makepkg, not an ad hoc reimplementation of package().
makepkg --nodeps --noconfirm
packages=(elaris-bin-*.pkg.tar*)
[[ ${#packages[@]} == 1 ]]
mkdir "$work/unpacked"
bsdtar -xf "${packages[0]}" -C "$work/unpacked"
root="$work/unpacked"
[[ $(readlink "$root/usr/bin/elaris") == ../lib/elaris/bin/elaris ]]
[[ $("$root/usr/bin/elaris") == 'Elaris fixture' ]]
[[ -x "$root/usr/lib/elaris/libexec/ladybird-render" ]]
test -f "$root/usr/lib/elaris/share/Lagom/fixture"
test -f "$root/usr/share/applications/$app.desktop"
test -f "$root/usr/share/icons/hicolor/512x512/apps/$app.png"
