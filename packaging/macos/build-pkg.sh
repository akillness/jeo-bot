#!/bin/bash
# build-pkg.sh <version> <arm64-binary> <x64-binary> <output.pkg>
#
# Builds the universal macOS installer: /usr/local/bin/jbs plus the jb and jeobts links.
# Set INSTALLER_IDENTITY to a "Developer ID Installer" name to sign it; otherwise it is unsigned.
set -euo pipefail

version=$1 arm64=$2 x64=$3 out=$4
id=io.github.akillness.jeobts
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

bin="$work/root/usr/local/bin"
mkdir -p "$bin"
lipo -create "$arm64" "$x64" -output "$bin/jbs"
chmod 755 "$bin/jbs"
ln -s jbs "$bin/jb"
ln -s jbs "$bin/jeobts"

pkgbuild --quiet --root "$work/root" --identifier "$id" --version "$version" \
  --ownership recommended "$work/jbs.pkg"

sed -e "s/@VERSION@/$version/" -e "s/@ID@/$id/" "$here/distribution.xml" >"$work/distribution.xml"
sign=()
if [ -n "${INSTALLER_IDENTITY:-}" ]; then
  sign=(--sign "$INSTALLER_IDENTITY" --timestamp)
fi
productbuild --quiet --distribution "$work/distribution.xml" --package-path "$work" \
  ${sign[@]+"${sign[@]}"} "$out"
echo "built $out"
