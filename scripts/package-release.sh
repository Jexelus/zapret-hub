#!/bin/sh
# Package a release tarball with the binary and the bundled engines.
#
# Usage: package-release.sh <version> [output-dir] [binary]
#   package-release.sh 0.1.0 dist target/release/zapret-hub

set -eu

VERSION=${1:?usage: package-release.sh <version> [output-dir] [binary]}
OUT=${2:-dist}
BIN=${3:-target/release/zapret-hub}

case "$VERSION" in
  *[!0-9A-Za-z._-]*)
    echo "invalid version: $VERSION" >&2
    exit 1
    ;;
esac

NAME="zapret-hub-${VERSION}-linux-x86_64"
STAGE="$OUT/$NAME"

[ -x "$BIN" ] || {
  echo "release binary not found: $BIN" >&2
  exit 1
}
[ -d engines ] || {
  echo "engines/ not found; run from the repository root" >&2
  exit 1
}

rm -rf "$STAGE" "$OUT/$NAME.tar.gz" "$OUT/$NAME.tar.gz.sha256"
mkdir -p "$STAGE"

cp "$BIN" "$STAGE/zapret-hub"
chmod 755 "$STAGE/zapret-hub"
cp -a engines "$STAGE/engines"
cp README.md README.en.md "$STAGE/"
[ -f LICENSE ] && cp LICENSE "$STAGE/"

tar -czf "$OUT/$NAME.tar.gz" -C "$OUT" "$NAME"
(
  cd "$OUT"
  sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256"
)

echo "$OUT/$NAME.tar.gz"
