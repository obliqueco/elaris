#!/usr/bin/env bash
set -euo pipefail

cd "$1"
version=$2
key=$3
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta)\.[0-9]+)?$ ]]
[[ "$key" =~ ^[0-9A-F]{40}$ ]]
base="https://github.com/obliqueco/elaris/releases/download/v$version/"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gpg --batch --armor --export "$key" > elaris.asc
test -s elaris.asc
rpm --dbpath "$work/db" --import elaris.asc
upstream=${version/-/\~}
mkdir "$work/apt" "$work/rpm"
for arch in x86_64 aarch64; do
  stem="Elaris-$version-linux-$arch"
  deb_arch=amd64
  if [[ "$arch" == aarch64 ]]; then deb_arch=arm64; fi
  [[ "$(dpkg-deb -f "$stem.deb" Package)" == elaris ]]
  [[ "$(dpkg-deb -f "$stem.deb" Architecture)" == "$deb_arch" ]]
  [[ "$(dpkg-deb -f "$stem.deb" Version)" == "$upstream-1" ]]
  [[ "$(rpm -qp --qf '%{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}' "$stem.rpm")" == "elaris-$upstream-1.$arch" ]]
  rpmsign --define "_gpg_name $key" --define "__gpg /usr/bin/gpg" --addsign "$stem.rpm"
  rpm --dbpath "$work/db" -Kv "$stem.rpm" | grep 'Signature.*: OK'
  sha256sum "$stem.rpm" > "$stem.rpm.sha256"
  cp "$stem.deb" "$work/apt/"
  cp "$stem.rpm" "$work/rpm/"
done

(
  cd "$work/apt"
  apt-ftparchive packages . > Packages
  gzip -nk Packages
  apt-ftparchive release . > ../Release
)
cp "$work/apt/Packages.gz" .
gpg --batch -u "$key" --clearsign -o InRelease "$work/Release"
gpg --verify InRelease
createrepo_c --baseurl "$base" "$work/rpm"
gpg --batch -u "$key" --armor --detach-sign "$work/rpm/repodata/repomd.xml"
tar -C "$work/rpm" -czf elaris-repodata.tar.gz repodata
