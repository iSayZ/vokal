#!/usr/bin/env bash
# Produit dist/Vokal-<version>.dmg : glisser Vokal dans Applications.
set -euo pipefail
cd "$(dirname "$0")/.."
./packaging/build-app.sh

VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
DMG="dist/Vokal-$VERSION.dmg"
STAGE="$(mktemp -d)/Vokal"
mkdir -p "$STAGE"
cp -R dist/Vokal.app "$STAGE/"
ln -s /Applications "$STAGE/Applications"

rm -f "$DMG"
hdiutil create -quiet -volname "Vokal $VERSION" -srcfolder "$STAGE" \
  -fs HFS+ -format UDZO -imagekey zlib-level=9 "$DMG"
codesign --force -s "Vokal Dev" "$DMG" 2>/dev/null || true
echo "✓ $DMG ($(du -h "$DMG" | cut -f1))"
