#!/bin/bash
# build-packages.sh <version> <x64|arm64> <binary> <output-dir>
#
# Builds jeobts-linux-<arch>.deb and jeobts-linux-<arch>.tar.gz.
set -euo pipefail

version=$1 arch=$2 binary=$3 out=$4
# The oldest glibc a release may need: Ubuntu 22.04, Debian 12 and newer.
max_glibc=2.35
repo=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$arch" in
  x64) deb_arch=amd64 ;;
  arm64) deb_arch=arm64 ;;
  *) echo "unknown architecture $arch" >&2 && exit 1 ;;
esac

glibc=$(objdump -T "$binary" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n 1)
echo "$binary needs glibc $glibc or newer"
if [ "$(printf '%s\n' "$glibc" "$max_glibc" | sort -V | tail -n 1)" != "$max_glibc" ]; then
  echo "error: releases must run on glibc $max_glibc; build on an older base image" >&2
  exit 1
fi

# .deb: installs to /usr/bin
deb="$work/deb"
install -Dm755 "$binary" "$deb/usr/bin/jbs"
ln -s jbs "$deb/usr/bin/jb"
ln -s jbs "$deb/usr/bin/jeobts"
install -Dm644 "$repo/LICENSE" "$deb/usr/share/doc/jeobts/copyright"
install -Dm644 "$repo/NOTICE" "$deb/usr/share/doc/jeobts/NOTICE"
mkdir -p "$deb/DEBIAN"
cat >"$deb/DEBIAN/control" <<CONTROL
Package: jeobts
Version: $version
Architecture: $deb_arch
Maintainer: akillness <akillness@users.noreply.github.com>
Section: utils
Priority: optional
Depends: libc6 (>= $glibc), libgcc-s1
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Homepage: https://github.com/akillness/jeo-bot
Description: JeoBts multi-bot secretary for the terminal and the browser
 Installs the jbs command, with jb and jeobts as aliases.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "$out/jeobts-linux-$arch.deb"

# .tar.gz: one folder to copy anywhere
folder="jeobts-$version-linux-$arch"
mkdir "$work/$folder"
install -m755 "$binary" "$work/$folder/jbs"
ln -s jbs "$work/$folder/jb"
ln -s jbs "$work/$folder/jeobts"
cp "$repo/LICENSE" "$repo/NOTICE" "$work/$folder/"
tar --owner=0 --group=0 -C "$work" -czf "$out/jeobts-linux-$arch.tar.gz" "$folder"
echo "built $out/jeobts-linux-$arch.deb and .tar.gz"
