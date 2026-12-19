#!/bin/bash
# Signs the debug binary with a stable local certificate so the macOS keychain
# keeps its "Always Allow" across rebuilds. An ad-hoc signature changes with every
# build, which is what makes the keychain ask again each time.
#
# The certificate lives in its own keychain (olifant-dev), never in the login keychain.
# Usage: scripts/sign-dev.sh [binary]   (default target/debug/olifant)
set -euo pipefail
BIN="${1:-target/debug/olifant}"
KC="$HOME/Library/Keychains/olifant-dev.keychain-db"
PW="olifant-dev"
NAME="Olifant Dev Signing"

if [ ! -f "$KC" ]; then
  tmp=$(mktemp -d)
  cat > "$tmp/ssl.cnf" <<CNF
[req]
distinguished_name=dn
x509_extensions=ext
prompt=no
[dn]
CN=$NAME
[ext]
basicConstraints=critical,CA:false
keyUsage=critical,digitalSignature
extendedKeyUsage=critical,codeSigning
CNF
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout "$tmp/k.pem" -out "$tmp/c.pem" -config "$tmp/ssl.cnf" 2>/dev/null
  openssl pkcs12 -export -legacy -inkey "$tmp/k.pem" -in "$tmp/c.pem" -out "$tmp/id.p12" -name "$NAME" -passout pass:"$PW" 2>/dev/null
  security create-keychain -p "$PW" "$KC"
  security set-keychain-settings "$KC"
  security unlock-keychain -p "$PW" "$KC"
  security import "$tmp/id.p12" -k "$KC" -P "$PW" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$PW" "$KC" >/dev/null
  rm -rf "$tmp"
fi
security unlock-keychain -p "$PW" "$KC"
codesign --force --keychain "$KC" --sign "$NAME" --identifier com.winfold.olifant.dev "$BIN"
codesign -dv "$BIN" 2>&1 | grep -E "Identifier|Authority|Signature" || true
