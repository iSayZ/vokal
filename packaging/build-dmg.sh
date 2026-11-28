#!/usr/bin/env bash
# Produit dist/Vokal-<version>.dmg : glisser Vokal dans Applications.
#
# Si un certificat « Developer ID Application » est installé, l'app et le DMG
# sont signés avec, puis envoyés à Apple pour notarisation : le DMG s'ouvre
# alors sur n'importe quel Mac sans alerte de sécurité. Prérequis (une fois) :
#   xcrun notarytool store-credentials vokal-notary \
#     --apple-id <ton Apple ID> --team-id <TEAMID> --password <mot de passe d'app>
# Sinon : signature avec le certificat local « Vokal Dev » (usage perso).
set -euo pipefail
cd "$(dirname "$0")/.."

NOTARY_PROFILE="${VOKAL_NOTARY_PROFILE:-vokal-notary}"
DEVID="$(security find-identity -v -p codesigning | grep -o '"Developer ID Application: [^"]*"' | head -1 | tr -d '"' || true)"
if [ -n "$DEVID" ]; then
  export VOKAL_IDENTITY="$DEVID"
  echo "→ Signature pour distribution : $DEVID"
fi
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

if [ -z "$DEVID" ]; then
  codesign --force -s "Vokal Dev" "$DMG" 2>/dev/null || true
  echo "✓ $DMG ($(du -h "$DMG" | cut -f1)) — signé « Vokal Dev » (alerte de sécurité sur un autre Mac)"
  exit 0
fi

codesign --force --timestamp -s "$DEVID" "$DMG"
echo "→ Notarisation par Apple (quelques minutes)…"
if xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait; then
  xcrun stapler staple "$DMG"
  spctl -a -t open --context context:primary-signature -v "$DMG"
  echo "✓ $DMG ($(du -h "$DMG" | cut -f1)) — signé et notarisé par Apple"
else
  echo "⚠ Notarisation impossible : vérifie le profil « $NOTARY_PROFILE » (voir l'en-tête du script)."
  exit 1
fi
