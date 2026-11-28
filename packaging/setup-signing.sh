#!/usr/bin/env bash
# Crée (une seule fois) un certificat de signature auto-signé « Vokal Dev »
# dans le trousseau de session. Signer toujours avec la même identité permet
# à macOS de conserver les autorisations (micro, accessibilité) entre les builds.
set -euo pipefail
NAME="Vokal Dev"
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

if security find-certificate -c "$NAME" "$KEYCHAIN" >/dev/null 2>&1; then
  echo "✓ Le certificat « $NAME » existe déjà."
  exit 0
fi

TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/cert.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF

openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
  -keyout "$TMP/key.pem" -out "$TMP/cert.pem" -config "$TMP/cert.cnf" 2>/dev/null
# -legacy : format PKCS#12 lisible par le trousseau macOS (OpenSSL 3).
LEGACY=""; openssl pkcs12 -help 2>&1 | grep -q -- -legacy && LEGACY="-legacy"
openssl pkcs12 -export $LEGACY -out "$TMP/vokal.p12" -inkey "$TMP/key.pem" \
  -in "$TMP/cert.pem" -name "$NAME" -passout pass:vokal
security import "$TMP/vokal.p12" -k "$KEYCHAIN" -P vokal -T /usr/bin/codesign >/dev/null
echo "✓ Certificat « $NAME » créé dans le trousseau de session."
