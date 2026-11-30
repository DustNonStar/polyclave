#!/bin/sh
# Sign a locally built polyclaved with a stable self-signed identity (macOS only).
#
# Why: `cargo build` gives the binary an ad-hoc signature whose identity changes
# on every rebuild, so macOS forgets each Keychain "Always Allow" (and folder
# access grant) and prompts again. Signing every build with the same local
# certificate and identifier keeps one grant valid across rebuilds.
#
# Usage: scripts/dev-sign-macos.sh [binary]   (default: target/debug/polyclaved)
# The first run creates the "Polyclave Local Dev" certificate in the login
# keychain; it never leaves this machine and is only used for local builds.
set -eu
name="Polyclave Local Dev"
ident="dev.polyclave.polyclaved"
bin="${1:-target/debug/polyclaved}"
keychain="$HOME/Library/Keychains/login.keychain-db"

[ "$(uname -s)" = Darwin ] || { echo "dev-sign: macOS only" >&2; exit 1; }
[ -f "$bin" ] || { echo "dev-sign: $bin not found; run cargo build first" >&2; exit 1; }

if ! security find-certificate -c "$name" "$keychain" >/dev/null 2>&1; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=$name" \
    -addext "basicConstraints=critical,CA:false" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=critical,codeSigning" \
    -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null
  pass=$(openssl rand -hex 16)
  openssl pkcs12 -export -legacy -inkey "$tmp/key.pem" -in "$tmp/cert.pem" \
    -name "$name" -passout "pass:$pass" -out "$tmp/id.p12" 2>/dev/null \
  || openssl pkcs12 -export -inkey "$tmp/key.pem" -in "$tmp/cert.pem" \
    -name "$name" -passout "pass:$pass" -out "$tmp/id.p12"
  security import "$tmp/id.p12" -k "$keychain" -P "$pass" -T /usr/bin/codesign >/dev/null
  echo "dev-sign: created \"$name\" in the login keychain"
fi

codesign --force --sign "$name" --identifier "$ident" "$bin"
codesign -dv "$bin" 2>&1 | grep -E '^(Identifier|Authority)='
