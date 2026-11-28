#!/usr/bin/env bash
# Compile Vokal en release et produit dist/Vokal.app signée.
#   ./packaging/build-app.sh            → dist/Vokal.app
#   ./packaging/build-app.sh --install  → copie aussi dans /Applications
# Signature : certificat local « Vokal Dev » par défaut ; VOKAL_IDENTITY permet
# d'en choisir un autre (ex. « Developer ID Application: … » pour distribuer).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

VERSION="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
APP="dist/Vokal.app"
IDENTITY="${VOKAL_IDENTITY:-Vokal Dev}"

cargo build --release

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/vokal "$APP/Contents/MacOS/vokal"
sed "s/__VERSION__/$VERSION/g" packaging/Info.plist > "$APP/Contents/Info.plist"
[ -f assets/AppIcon.icns ] && cp assets/AppIcon.icns "$APP/Contents/Resources/" || true

if security find-certificate -c "$IDENTITY" >/dev/null 2>&1; then
  # Horodatage Apple : exigé pour la notarisation (Developer ID).
  TS=""; [[ "$IDENTITY" == Developer\ ID* ]] && TS="--timestamp"
  codesign --force --deep --options runtime $TS \
    --entitlements packaging/Vokal.entitlements -s "$IDENTITY" "$APP"
  echo "✓ Signée avec « $IDENTITY »"
else
  echo "⚠ Certificat absent : signature ad hoc (lance packaging/setup-signing.sh)."
  codesign --force --deep --options runtime \
    --entitlements packaging/Vokal.entitlements -s - "$APP"
fi

if [ "${1:-}" = "--install" ]; then
  pkill -x vokal 2>/dev/null || true
  rm -rf /Applications/Vokal.app && cp -R "$APP" /Applications/
  echo "✓ Installée dans /Applications/Vokal.app"
fi
echo "✓ $APP (v$VERSION)"
