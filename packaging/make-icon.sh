#!/usr/bin/env bash
# Convertit un logo SVG 1024×1024 en assets/AppIcon.icns (toutes tailles macOS).
#   ./packaging/make-icon.sh assets/logo/a-onde-v.svg
# Nécessite resvg : cargo install resvg
set -euo pipefail
cd "$(dirname "$0")/.."
SVG="${1:?Usage: make-icon.sh logo.svg}"
RESVG="$(command -v resvg || echo "$HOME/.cargo/bin/resvg")"
SET="$(mktemp -d)/AppIcon.iconset"; mkdir -p "$SET"
for s in 16 32 128 256 512; do
  "$RESVG" -w $s       -h $s       "$SVG" "$SET/icon_${s}x${s}.png"
  "$RESVG" -w $((s*2)) -h $((s*2)) "$SVG" "$SET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$SET" -o assets/AppIcon.icns
cp "$SVG" assets/logo/vokal-logo.svg
"$RESVG" -w 1024 -h 1024 "$SVG" assets/logo/vokal-logo.png
echo "✓ assets/AppIcon.icns"
