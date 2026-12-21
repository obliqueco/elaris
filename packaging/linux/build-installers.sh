#!/usr/bin/env bash
set -euo pipefail

version=$1
arch=$2
[[ "$arch" == "$(uname -m)" ]]
prefix=build/linux/Elaris
out=dist/installers
stem="Elaris-$version-linux-$arch"
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp bridge/tests/smoke.html "$work/"
export LIBGL_ALWAYS_SOFTWARE=1

python3 packaging/linux/make-deb.py "$prefix" "$version" "$arch" "$out"
sudo apt-get install -y "./$out/$stem.deb"
xvfb-run -a /usr/bin/elaris "file://$work/smoke.html" -- --snap "$work/deb.png"
test -s "$work/deb.png"
xvfb-run -a python3 packaging/linux/check-window.py /usr/bin/elaris "file://$work/smoke.html"

docker run --rm -v "$PWD:/src:ro" -v "$PWD/$out:/out" -w /src \
  -e SOURCE_DATE_EPOCH -e LIBGL_ALWAYS_SOFTWARE fedora:44 bash -euc '
    dnf -y install binutils python3 redhat-rpm-config rpm-build
    python3 packaging/linux/make-rpm.py build/linux/Elaris "$1" "$2" /out
    dnf -y install "/out/$3.rpm" xorg-x11-server-Xvfb xorg-x11-xauth mesa-vulkan-drivers xwininfo
    xvfb-run -a /usr/bin/elaris file:///src/bridge/tests/smoke.html -- --snap /tmp/rpm.png
    test -s /tmp/rpm.png
    xvfb-run -a python3 packaging/linux/check-window.py /usr/bin/elaris file:///src/bridge/tests/smoke.html
  ' bash "$version" "$arch" "$stem"

cd "$out"
for file in "$stem".{deb,rpm}; do
  sha256sum "$file" > "$file.sha256"
done
