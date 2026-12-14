#!/bin/sh
# Bump the AUR PKGBUILD to a release and refresh .SRCINFO.
#
# Usage: update.sh [version] [tarball]
#   version defaults to the version in Cargo.toml (without the v prefix).
#   tarball: use a local Linux release archive instead of downloading the
#            published .sha256 asset (also copied here so makepkg builds it
#            without network access).
set -eu

DIR=$(cd "$(dirname "$0")" && pwd)
cd "$DIR"

VERSION=${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' ../../Cargo.toml | head -n 1)}
[ -n "$VERSION" ] || {
  echo "cannot determine version" >&2
  exit 1
}
case "$VERSION" in
  *[!0-9A-Za-z._-]*)
    echo "invalid version: $VERSION" >&2
    exit 1
    ;;
esac

URL="https://github.com/Jexelus/zapret-hub"
ASSET="zapret-hub-${VERSION}-linux-x86_64.tar.gz"
if [ -n "${2:-}" ]; then
  [ -f "$2" ] || {
    echo "tarball not found: $2" >&2
    exit 1
  }
  src=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
  [ "$src" = "$DIR/$ASSET" ] || cp "$2" "$ASSET"
  TARBALL_SHA=$(sha256sum "$ASSET" | awk '{print $1}')
else
  SUMS=$(curl -fsSL "${URL}/releases/download/v${VERSION}/${ASSET}.sha256")
  TARBALL_SHA=$(printf '%s\n' "$SUMS" | awk '{print $1}')
  [ -n "$TARBALL_SHA" ] || {
    echo "cannot read the release checksum for ${ASSET}" >&2
    exit 1
  }
fi

sed -i "s/^pkgver=.*/pkgver=${VERSION}/" PKGBUILD
sed -i "s/^pkgrel=.*/pkgrel=1/" PKGBUILD

cp ../../LICENSE LICENSE
LICENSE_SHA=$(sha256sum LICENSE | awk '{print $1}')
DESKTOP_SHA=$(sha256sum zapret-hub.desktop | awk '{print $1}')
SVG_SHA=$(sha256sum zapret-hub.svg | awk '{print $1}')
sed -i "/^sha256sums=(/,+3c\\
sha256sums=('${TARBALL_SHA}'\\
            '${LICENSE_SHA}'\\
            '${DESKTOP_SHA}'\\
            '${SVG_SHA}')" PKGBUILD

makepkg --printsrcinfo > .SRCINFO
echo "zapret-hub-bin ${VERSION}-1 -> .SRCINFO"
